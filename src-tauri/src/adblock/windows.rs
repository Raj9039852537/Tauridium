//! WebView2 request interception and element hiding for service webviews.

use super::{engine, hidden, root, Adblock};
use std::{cell::RefCell, rc::Rc};
use tauri::{AppHandle, Manager, Webview};
use webview2_com::{
    take_pwstr, DOMContentLoadedEventHandler, ExecuteScriptCompletedHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationStartingEventHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
};
use windows::core::{Interface, HSTRING, PWSTR};

fn resource_type(context: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> u16 {
    match context {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => engine::SUBDOCUMENT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => engine::STYLESHEET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => engine::IMAGE,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => engine::MEDIA,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => engine::FONT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => engine::SCRIPT,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
        | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => engine::XHR,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => engine::WEBSOCKET,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => engine::PING,
        _ => engine::OTHER,
    }
}

fn source(core: &ICoreWebView2) -> String {
    let mut value = PWSTR::null();
    // SAFETY: WebView2 allocates the string; `take_pwstr` frees it.
    unsafe {
        core.Source(&mut value)
            .map(|()| take_pwstr(value))
            .unwrap_or_default()
    }
}

fn without_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

fn hide_script(css: &str) -> Option<String> {
    let css = serde_json::to_string(css).ok()?;
    // A constructed stylesheet is not subject to the page's style-src policy.
    Some(format!(
        "(()=>{{try{{const s=new CSSStyleSheet();s.replaceSync({css});\
         document.adoptedStyleSheets=[...document.adoptedStyleSheets,s];}}catch(_){{}}}})()"
    ))
}

const PICKER: &str = include_str!("picker.js");
const MESSAGE_PREFIX: &str = "tauridium-veil:";

fn host_of(url: &str) -> Option<String> {
    let url = tauri::Url::parse(url).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.host_str().map(str::to_owned))?
}

fn execute(core: &ICoreWebView2, script: &str) -> windows::core::Result<()> {
    // SAFETY: Called on the WebView2 UI thread with a live webview.
    unsafe {
        core.ExecuteScript(
            &HSTRING::from(script),
            &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))),
        )
    }
}

fn hidden_css(app: &AppHandle, url: &str) -> String {
    let (Some(host), Ok(root)) = (host_of(url), root(app)) else {
        return String::new();
    };
    app.state::<Adblock>()
        .sites(&root, |sites| hidden::css(sites, &host))
}

fn apply_script(css: &str) -> Option<String> {
    let css = serde_json::to_string(css).ok()?;
    Some(format!(
        "{PICKER}\nwindow.__officeVeil && window.__officeVeil.apply({css});"
    ))
}

/// Refresh hidden elements in every open service after the list changed.
pub(crate) fn reapply(app: &AppHandle) {
    for (label, webview) in app.webviews() {
        if !label.starts_with("svc-") {
            continue;
        }
        let app = app.clone();
        let _ = webview.with_webview(move |platform| {
            // SAFETY: Tauri runs this on the UI thread that owns the controller.
            if let Ok(core) = unsafe { platform.controller().CoreWebView2() } {
                if let Some(script) = apply_script(&hidden_css(&app, &source(&core))) {
                    let _ = execute(&core, &script);
                }
            }
        });
    }
}

pub(crate) fn start_picker(app: &AppHandle, service_id: &str) -> Result<(), String> {
    let webview = app
        .get_webview(&crate::browser::label(app, service_id))
        .ok_or("Open the service first")?;
    app.state::<Adblock>()
        .picking
        .lock()
        .unwrap()
        .insert(service_id.to_owned());
    let script = format!("{PICKER}\nwindow.__officeVeil && window.__officeVeil.on();");
    webview
        .with_webview(move |platform| {
            // SAFETY: Tauri runs this on the UI thread that owns the controller.
            let result = unsafe { platform.controller().CoreWebView2() }
                .and_then(|core| execute(&core, &script));
            if let Err(error) = result {
                eprintln!("Unable to start the element picker: {error}");
            }
        })
        .map_err(|error| error.to_string())
}

/// A picker message. `url` is the address WebView2 reports, never the page's claim.
fn picker_message(app: &AppHandle, core: &ICoreWebView2, service_id: &str, message: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(message) else {
        return;
    };
    let state = app.state::<Adblock>();
    if value["type"] == "veilOff" {
        state.picking.lock().unwrap().remove(service_id);
        return;
    }
    if value["type"] != "veilHide" || !state.picking.lock().unwrap().contains(service_id) {
        return;
    }
    let url = source(core);
    let (Some(host), Ok(root)) = (host_of(&url), root(app)) else {
        return;
    };
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
    let element = hidden::Element {
        selector: text("selector"),
        label: text("label"),
        print: text("print"),
    };
    let saved = state.sites(&root, |sites| {
        if !hidden::add(sites, &host, element) {
            return Ok(());
        }
        hidden::save(&root, sites)
    });
    if let Err(error) = saved {
        eprintln!("{error}");
    }
    if let Some(script) = apply_script(&hidden_css(app, &url)) {
        let _ = execute(core, &script);
    }
}

fn install(
    app: AppHandle,
    core: ICoreWebView2,
    env: ICoreWebView2Environment,
    service_id: String,
) -> windows::core::Result<()> {
    let mut token = 0i64;
    // The address of the top-level navigation in flight, which must never be blocked.
    let navigating = Rc::new(RefCell::new(String::new()));
    // SAFETY: Called on the WebView2 UI thread with live COM interfaces; every
    // handler is released together with its webview.
    unsafe {
        match core.cast::<ICoreWebView2_22>() {
            // Also sees requests made by service and shared workers.
            Ok(core) => core.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &HSTRING::from("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?,
            Err(_) => core.AddWebResourceRequestedFilter(
                &HSTRING::from("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            )?,
        }

        let started = Rc::clone(&navigating);
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    *started.borrow_mut() = without_fragment(&take_pwstr(uri)).to_owned();
                }
                Ok(())
            })),
            &mut token,
        )?;

        let blocker_app = app.clone();
        let blocker_id = service_id.clone();
        core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |wv, args| {
                let (Some(wv), Some(args)) = (wv, args) else {
                    return Ok(());
                };
                let state = blocker_app.state::<Adblock>();
                let Some(matcher) = state.engine_for(&blocker_id) else {
                    return Ok(());
                };
                let mut uri = PWSTR::null();
                args.Request()?.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                args.ResourceContext(&mut context)?;
                if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT
                    && without_fragment(&uri) == navigating.borrow().as_str()
                {
                    return Ok(());
                }
                if matcher.should_block(&uri, &source(&wv), resource_type(context)) {
                    let response = env.CreateWebResourceResponse(
                        None,
                        403,
                        &HSTRING::from("Blocked by Tauridium"),
                        &HSTRING::new(),
                    )?;
                    args.SetResponse(&response)?;
                    state.count_blocked();
                }
                Ok(())
            })),
            &mut token,
        )?;

        let message_app = app.clone();
        let message_id = service_id.clone();
        core.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |wv, args| {
                let (Some(wv), Some(args)) = (wv, args) else {
                    return Ok(());
                };
                let mut message = PWSTR::null();
                // Fails for non-string messages, which are not ours.
                if args.TryGetWebMessageAsString(&mut message).is_ok() {
                    let message = take_pwstr(message);
                    if let Some(body) = message.strip_prefix(MESSAGE_PREFIX) {
                        if body.len() <= 16 * 1024 {
                            picker_message(&message_app, &wv, &message_id, body);
                        }
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;

        core.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(
            &DOMContentLoadedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv) = wv else {
                    return Ok(());
                };
                let url = source(&wv);
                // Elements the user hid stay hidden even with blocking off.
                let chosen = hidden_css(&app, &url);
                if let Some(script) = (!chosen.is_empty())
                    .then(|| apply_script(&chosen))
                    .flatten()
                {
                    execute(&wv, &script)?;
                }
                let Some(matcher) = app.state::<Adblock>().engine_for(&service_id) else {
                    return Ok(());
                };
                let css = matcher.cosmetic_css(&source(&wv));
                if let Some(script) = (!css.is_empty()).then(|| hide_script(&css)).flatten() {
                    wv.ExecuteScript(
                        &HSTRING::from(script),
                        &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))),
                    )?;
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// Queue the hooks. Anything queued on this webview afterwards, including the
/// first real navigation, runs with blocking in place.
pub(crate) fn attach(webview: &Webview, service_id: &str) -> tauri::Result<()> {
    let app = webview.app_handle().clone();
    let service_id = service_id.to_owned();
    webview.with_webview(move |platform| {
        // SAFETY: Tauri runs this on the UI thread that owns the controller.
        let installed = unsafe { platform.controller().CoreWebView2() }
            .and_then(|core| install(app, core, platform.environment(), service_id));
        if let Err(error) = installed {
            eprintln!("Unable to enable content blocking: {error}");
        }
    })
}
