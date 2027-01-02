//! Registration of userscripts in service webviews and the message bridge.

use super::{file, injection, network, parse, Userscripts, MESSAGE_PREFIX};
use std::{cell::RefCell, collections::HashMap};
use tauri::{AppHandle, Manager, Url, Webview};
use webview2_com::{
    take_pwstr, AddScriptToExecuteOnDocumentCreatedCompletedHandler, ExecuteScriptCompletedHandler,
    Microsoft::Web::WebView2::Win32::ICoreWebView2, WebMessageReceivedEventHandler,
};
use windows::core::{HSTRING, PWSTR};

const MAX_MESSAGE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Default)]
struct Registered {
    generation: u64,
    ids: Vec<String>,
}

thread_local! {
    // Script registrations per webview label. Only the UI thread touches them.
    static REGISTERED: RefCell<HashMap<String, Registered>> = RefCell::new(HashMap::new());
}

fn remove(core: &ICoreWebView2, id: &str) {
    // SAFETY: Called on the WebView2 UI thread with a live webview.
    if let Err(error) = unsafe { core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id)) } {
        eprintln!("Unable to remove a userscript: {error}");
    }
}

/// Replace this webview's registrations with the currently enabled scripts.
fn register(app: &AppHandle, core: &ICoreWebView2, label: &str) {
    let (generation, old) = REGISTERED.with_borrow_mut(|all| {
        let entry = all.entry(label.to_owned()).or_default();
        entry.generation += 1;
        (entry.generation, std::mem::take(&mut entry.ids))
    });
    for id in old {
        remove(core, &id);
    }
    let Ok(path) = file(app) else {
        return;
    };
    let state = app.state::<Userscripts>();
    for script in state.snapshot(&path).into_iter().filter(|s| s.enabled) {
        let (Ok(meta), Ok(token)) = (parse(&script.source), state.token(&script.id)) else {
            continue;
        };
        let code = injection(&script, &meta, &token, &format!("__gm_{token}"));
        let (label, owner) = (label.to_owned(), core.clone());
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
            move |result, id| {
                result?;
                let current = REGISTERED.with_borrow_mut(|all| {
                    all.get_mut(&label)
                        .filter(|entry| entry.generation == generation)
                        .map(|entry| entry.ids.push(id.clone()))
                });
                // The list changed while this registration was in flight.
                if current.is_none() {
                    remove(&owner, &id);
                }
                Ok(())
            },
        ));
        // SAFETY: Called on the WebView2 UI thread with a live webview.
        if let Err(error) =
            unsafe { core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(code), &handler) }
        {
            eprintln!("Unable to add the userscript {}: {error}", meta.name);
        }
    }
}

fn reply(app: &AppHandle, label: &str, function: &str, value: &serde_json::Value) {
    let Some(webview) = app.get_webview(label) else {
        return;
    };
    // `function` comes back from our own script; keep it an identifier anyway.
    if !function
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return;
    }
    let script = format!("window[\"{function}\"]&&window[\"{function}\"]({value});");
    let _ = webview.with_webview(move |platform| {
        // SAFETY: Tauri runs this on the UI thread that owns the controller.
        let result = unsafe { platform.controller().CoreWebView2() }.and_then(|core| unsafe {
            core.ExecuteScript(
                &HSTRING::from(script),
                &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))),
            )
        });
        if let Err(error) = result {
            eprintln!("Unable to answer a userscript: {error}");
        }
    });
}

/// `url` is the address WebView2 reports, never the page's claim.
fn message(app: &AppHandle, label: &str, url: &str, body: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return;
    };
    let (Ok(path), Ok(page)) = (file(app), Url::parse(url)) else {
        return;
    };
    let token = value["token"].as_str().unwrap_or_default();
    let state = app.state::<Userscripts>();
    let Some((script, meta)) = state.authorise(&path, token, url) else {
        return;
    };
    match value["op"].as_str() {
        Some("set") => {
            let Some(key) = value["key"].as_str() else {
                return;
            };
            let stored = value["value"].as_str().map(str::to_owned);
            match state.set_value(&path, &script.id, key.to_owned(), stored) {
                // Later page loads must see the new value.
                Ok(()) => super::refresh(app),
                Err(error) => eprintln!("{error}"),
            }
        }
        Some("xhr") => {
            let Ok(request) = serde_json::from_value::<network::Request>(value) else {
                return;
            };
            let (app, label) = (app.clone(), label.to_owned());
            let function = request.reply.clone();
            tauri::async_runtime::spawn(async move {
                let result = network::run(meta, page, request).await;
                reply(&app, &label, &function, &result);
            });
        }
        _ => {}
    }
}

fn install(app: AppHandle, core: ICoreWebView2, label: String) -> windows::core::Result<()> {
    REGISTERED.with_borrow_mut(|all| all.remove(&label));
    register(&app, &core, &label);
    let mut token = 0i64;
    // SAFETY: Called on the WebView2 UI thread; the handler is released with the webview.
    unsafe {
        core.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |wv, args| {
                let (Some(wv), Some(args)) = (wv, args) else {
                    return Ok(());
                };
                let mut text = PWSTR::null();
                // Fails for non-string messages, which are not ours.
                if args.TryGetWebMessageAsString(&mut text).is_ok() {
                    let text = take_pwstr(text);
                    if let Some(body) = text.strip_prefix(MESSAGE_PREFIX) {
                        if body.len() <= MAX_MESSAGE_BYTES {
                            let mut source = PWSTR::null();
                            wv.Source(&mut source)?;
                            message(&app, &label, &take_pwstr(source), body);
                        }
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// Queue the registrations ahead of the first real navigation.
pub(crate) fn attach(webview: &Webview) -> tauri::Result<()> {
    let app = webview.app_handle().clone();
    let label = webview.label().to_owned();
    webview.with_webview(move |platform| {
        // SAFETY: Tauri runs this on the UI thread that owns the controller.
        let installed = unsafe { platform.controller().CoreWebView2() }.and_then(|core| {
            // Wry turns the status bar off; it shows a link's address on hover.
            // SAFETY: Same UI-thread access as above.
            if let Err(error) =
                unsafe { core.Settings().and_then(|s| s.SetIsStatusBarEnabled(true)) }
            {
                eprintln!("Unable to enable the link status bar: {error}");
            }
            if let Some(service) = crate::browser::service_of(&label) {
                if let Err(error) =
                    crate::services::context_menu::install(app.clone(), service.to_owned(), &core)
                {
                    eprintln!("Unable to extend the page menu: {error}");
                }
            }
            install(app, core, label)
        });
        if let Err(error) = installed {
            eprintln!("Unable to enable userscripts: {error}");
        }
    })
}

pub(crate) fn refresh(app: &AppHandle) {
    for (label, webview) in app.webviews() {
        if !label.starts_with("svc-") {
            continue;
        }
        let app = app.clone();
        let _ = webview.with_webview(move |platform| {
            // SAFETY: Tauri runs this on the UI thread that owns the controller.
            if let Ok(core) = unsafe { platform.controller().CoreWebView2() } {
                register(&app, &core, &label);
            }
        });
    }
}
