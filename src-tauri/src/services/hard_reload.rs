//! Reload the visible page of a service without using the HTTP cache.

use crate::{browser, require_known_service, AppState};
use tauri::{AppHandle, Manager, State, Webview};

/// Windows: empty the profile's HTTP cache, then reload ignoring it. Other
/// platforms have no such call in the web view wrapper and reload normally.
fn reload(page: &Webview) -> Result<(), String> {
    #[cfg(windows)]
    {
        use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
        use windows::core::w;
        page.with_webview(|platform| {
            // SAFETY: Tauri runs this on the UI thread that owns the controller.
            let Ok(core) = (unsafe { platform.controller().CoreWebView2() }) else {
                return;
            };
            let later = core.clone();
            let cleared =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, _| {
                    let done =
                        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
                    // SAFETY: Still on the UI thread, which delivers this callback.
                    let _ = unsafe {
                        later.CallDevToolsProtocolMethod(
                            w!("Page.reload"),
                            w!("{\"ignoreCache\":true}"),
                            &done,
                        )
                    };
                    Ok(())
                }));
            // SAFETY: Same thread as above; the handler outlives the call.
            let _ = unsafe {
                core.CallDevToolsProtocolMethod(w!("Network.clearBrowserCache"), w!("{}"), &cleared)
            };
        })
        .map_err(|error| format!("Unable to reload: {error}"))
    }
    #[cfg(not(windows))]
    page.reload()
        .map_err(|error| format!("Unable to reload: {error}"))
}

/// Returns whether the service had a page to reload; the caller starts the
/// service normally when it had not.
#[tauri::command]
pub(crate) async fn hard_reload_service(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    service_id: String,
) -> Result<bool, String> {
    browser::require_shell(&webview)?;
    require_known_service(&state, &service_id)?;
    let Some(page) = app.get_webview(&browser::label(&app, &service_id)) else {
        return Ok(false);
    };
    reload(&page)?;
    Ok(true)
}
