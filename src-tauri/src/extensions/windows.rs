//! Bring a service's WebView2 profile in line with the extension registry.
//!
//! Everything is callback driven: the UI thread is never blocked or re-entered.

use super::{root, Extension, Extensions, Registry};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::{AppHandle, Manager, Url, Webview, WebviewUrl, WebviewWindowBuilder};
use webview2_com::{
    take_pwstr, BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler,
    Microsoft::Web::WebView2::Win32::*, ProfileAddBrowserExtensionCompletedHandler,
    ProfileGetBrowserExtensionsCompletedHandler,
};
use windows::core::{Interface, BOOL, HSTRING, PWSTR};

/// Longest a service's first page waits for extensions.
const LOAD_TIMEOUT: Duration = Duration::from_secs(8);
const ADDED_SETTLE: Duration = Duration::from_millis(2000);
const STARTUP_SETTLE: Duration = Duration::from_millis(600);

type Done = Box<dyn FnOnce() + Send>;

/// Runs the continuation once, when the last pending operation is dropped or
/// the timeout fires, whichever comes first.
#[derive(Clone)]
struct Latch(Arc<Mutex<Option<Done>>>);

impl Latch {
    fn fire(&self) {
        let done = self.0.lock().unwrap().take();
        if let Some(done) = done {
            done();
        }
    }
}

struct Pending(Latch);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.fire();
    }
}

fn text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut value = PWSTR::null();
    read(&mut value)
        .map(|()| take_pwstr(value))
        .unwrap_or_default()
}

fn add(
    app: &AppHandle,
    profile: &ICoreWebView2Profile7,
    profile_path: &str,
    dir: PathBuf,
    extension: &Extension,
    pending: Arc<Pending>,
) {
    let completed_app = app.clone();
    let folder = extension.id.clone();
    let profile_path = profile_path.to_owned();
    let handler =
        ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |result, added| {
            let _pending = pending;
            let state = completed_app.state::<Extensions>();
            let outcome = result.and_then(|()| {
                added.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
            });
            let outcome = match outcome {
                Ok(added) => {
                    if let Ok(root) = root(&completed_app) {
                        state.mark_held(&root, &profile_path, &folder);
                    }
                    // SAFETY: COM getter on the interface WebView2 just returned.
                    Ok(text(|value| unsafe { added.Id(value) }))
                }
                Err(error) => Err(format!("WebView2 could not load it: {error}")),
            };
            if let Ok(root) = root(&completed_app) {
                state.loaded(&root, &folder, outcome);
            }
            Ok(())
        }));
    // SAFETY: Called on the UI thread with a live profile.
    if let Err(error) =
        unsafe { profile.AddBrowserExtension(&HSTRING::from(dir.as_os_str()), &handler) }
    {
        if let Ok(root) = root(app) {
            app.state::<Extensions>().loaded(
                &root,
                &extension.id,
                Err(format!("WebView2 could not load it: {error}")),
            );
        }
    }
}

fn reconcile(
    app: AppHandle,
    profile: ICoreWebView2Profile7,
    registry: Registry,
    pending: Arc<Pending>,
    added: Arc<AtomicBool>,
) -> windows::core::Result<()> {
    let listing_profile = profile.clone();
    let handler =
        ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |result, list| {
            result?;
            let profile = listing_profile;
            let mut present = Vec::new();
            if let Some(list) = list {
                let mut count = 0u32;
                // SAFETY: COM calls on the list WebView2 just returned.
                unsafe {
                    list.Count(&mut count)?;
                    for index in 0..count {
                        let item = list.GetValueAtIndex(index)?;
                        let id = text(|value| item.Id(value));
                        present.push((id, item));
                    }
                }
            }
            // Only extensions Tauridium added are touched; WebView2 has its own.
            for (id, item) in &present {
                let retired = registry.retired.values().any(|r| r == id);
                let disabled = registry
                    .extensions
                    .iter()
                    .any(|e| !e.enabled && e.native_id.as_ref() == Some(id));
                // SAFETY: COM calls on a live extension interface.
                unsafe {
                    if retired {
                        let pending = Arc::clone(&pending);
                        item.Remove(&BrowserExtensionRemoveCompletedHandler::create(Box::new(
                            move |_| {
                                let _pending = pending;
                                Ok(())
                            },
                        )))?;
                    } else if disabled {
                        let pending = Arc::clone(&pending);
                        item.Enable(
                            false,
                            &BrowserExtensionEnableCompletedHandler::create(Box::new(move |_| {
                                let _pending = pending;
                                Ok(())
                            })),
                        )?;
                    }
                }
            }
            let profile_path = profile
                .cast::<ICoreWebView2Profile>()
                // SAFETY: COM getter on a live profile.
                .map(|base| text(|value| unsafe { base.ProfilePath(value) }))?;
            let root = root(&app)
                .map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            let state = app.state::<Extensions>();
            for extension in registry.extensions.iter().filter(|e| e.enabled) {
                let existing = present
                    .iter()
                    .find(|(id, _)| Some(id) == extension.native_id.as_ref());
                match existing {
                    // Adding again would restart it in services sharing this profile.
                    Some((_, item)) if state.holds(&root, &profile_path, &extension.id) => {
                        let mut enabled = BOOL::default();
                        let pending = Arc::clone(&pending);
                        // SAFETY: COM calls on a live extension interface.
                        unsafe {
                            item.IsEnabled(&mut enabled)?;
                            if !enabled.as_bool() {
                                item.Enable(
                                    true,
                                    &BrowserExtensionEnableCompletedHandler::create(Box::new(
                                        move |_| {
                                            let _pending = pending;
                                            Ok(())
                                        },
                                    )),
                                )?;
                            }
                        }
                    }
                    _ => {
                        added.store(true, Ordering::Relaxed);
                        add(
                            &app,
                            &profile,
                            &profile_path,
                            root.join(&extension.id),
                            extension,
                            Arc::clone(&pending),
                        )
                    }
                }
            }
            Ok(())
        }));
    // SAFETY: Called on the UI thread with a live profile.
    unsafe { profile.GetBrowserExtensions(&handler) }
}

fn profile(core: ICoreWebView2) -> windows::core::Result<ICoreWebView2Profile7> {
    // SAFETY: COM getter on a live webview.
    unsafe { core.cast::<ICoreWebView2_13>()?.Profile()?.cast() }
}

/// Load the registry into this webview's profile, then run `done` on the UI
/// thread. `done` runs even when extensions fail, so a service always opens.
pub(crate) fn prepare(webview: &Webview, done: impl FnOnce() + Send + 'static) {
    let app = webview.app_handle().clone();
    let added = Arc::new(AtomicBool::new(false));
    let registry = match root(&app) {
        Ok(root) => app.state::<Extensions>().snapshot(&root),
        Err(_) => Registry::default(),
    };
    let idle = registry.extensions.is_empty() && registry.retired.is_empty();
    let settle_app = app.clone();
    let just_added = Arc::clone(&added);
    let settled = move || {
        // Extension background pages start after the load call returns. A page
        // opened before they listen gets no content scripts until a reload.
        let pause = if just_added.load(Ordering::Relaxed) {
            ADDED_SETTLE
        } else if idle {
            Duration::ZERO
        } else {
            STARTUP_SETTLE
        };
        if pause.is_zero() {
            return done();
        }
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(pause).await;
            let _ = settle_app.run_on_main_thread(done);
        });
    };
    let latch = Latch(Arc::new(Mutex::new(Some(Box::new(settled) as Done))));
    let queued = latch.clone();
    let queued_app = app.clone();
    let scheduled = webview.with_webview(move |platform| {
        let pending = Arc::new(Pending(queued));
        if idle {
            return;
        }
        // SAFETY: Tauri runs this on the UI thread that owns the controller.
        let result = unsafe { platform.controller().CoreWebView2() }
            .and_then(profile)
            .and_then(|profile| reconcile(queued_app, profile, registry, pending, added));
        if let Err(error) = result {
            // An older WebView2 Runtime has no extension support.
            eprintln!("Unable to load extensions: {error}");
        }
    });
    if scheduled.is_err() {
        latch.fire();
    } else if !idle {
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(LOAD_TIMEOUT).await;
            let _ = app.run_on_main_thread(move || latch.fire());
        });
    }
}

const PAGE_PREFIX: &str = "extension-page-";

pub(crate) fn close_pages(app: &AppHandle) {
    for (label, window) in app.webview_windows() {
        if label.starts_with(PAGE_PREFIX) {
            let _ = window.destroy();
        }
    }
}

/// Show an extension's own page in a separate, unprivileged window that shares
/// the profile of an open service.
/// The environment is handed back to Tauri, which only uses it on the UI thread.
struct Environment(ICoreWebView2Environment);
// SAFETY: The pointer is moved, never called, outside the UI thread.
unsafe impl Send for Environment {}

fn service_environment(app: &AppHandle, service_id: &str) -> Result<Environment, String> {
    let service = app
        .get_webview(&crate::browser::label(app, service_id))
        .ok_or("Open a service first, then try again")?;
    let (sender, receiver) = std::sync::mpsc::channel();
    service
        .with_webview(move |platform| {
            let _ = sender.send(Environment(platform.environment()));
        })
        .map_err(|error| error.to_string())?;
    receiver
        .recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "The service did not respond".into())
}

pub(crate) fn open_page(
    app: &AppHandle,
    service_id: &str,
    name: &str,
    native_id: &str,
    page: &str,
) -> Result<(), String> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let (directory, relax_tracking) = crate::services::open_service_profile(app, service_id)?;
    let target = Url::parse(&format!("chrome-extension://{native_id}/{page}"))
        .map_err(|error| error.to_string())?;
    close_pages(app);
    // A closing window keeps its label briefly, so every window gets a new one.
    let label = format!("{PAGE_PREFIX}{}", SEQUENCE.fetch_add(1, Ordering::Relaxed));
    let extension_id = native_id.to_owned();
    // WebView2 rejects a second environment on a profile folder unless every
    // option matches (0x8007139F), so use the service's own environment.
    let environment = service_environment(app, service_id)?;
    let placeholder = Url::parse("about:blank").map_err(|error| error.to_string())?;
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::External(placeholder))
        .title(name)
        .inner_size(960.0, 720.0)
        .data_directory(directory)
        .browser_extensions_enabled(true)
        .with_environment(environment.0)
        .on_navigation(move |url| match url.scheme() {
            "chrome-extension" => url.host_str() == Some(extension_id.as_str()),
            _ => crate::ipc_security::service_navigation_allowed(url),
        });
    if relax_tracking {
        builder = builder.additional_browser_args("--tauridium-relax-tracking-prevention");
    }
    let window = builder
        .build()
        .map_err(|error| format!("Unable to open the extension page: {error}"))?;
    let address = HSTRING::from(target.as_str());
    window
        .with_webview(move |platform| {
            // SAFETY: Tauri runs this on the UI thread that owns the controller.
            let result = unsafe {
                platform
                    .controller()
                    .CoreWebView2()
                    .and_then(|core| core.Navigate(&address))
            };
            if let Err(error) = result {
                eprintln!("Unable to show the extension page: {error}");
            }
        })
        .map_err(|error| error.to_string())
}
