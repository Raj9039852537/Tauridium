//! WebView2 request interception and element hiding for service webviews.

use super::{engine, Adblock};
use std::{cell::RefCell, rc::Rc};
use tauri::{AppHandle, Manager, Webview};
use webview2_com::{
    take_pwstr, DOMContentLoadedEventHandler, ExecuteScriptCompletedHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationStartingEventHandler,
    WebResourceRequestedEventHandler,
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

        core.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(
            &DOMContentLoadedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv) = wv else {
                    return Ok(());
                };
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
