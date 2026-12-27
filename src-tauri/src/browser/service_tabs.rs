//! Tabs inside an ordinary service. The first tab (key 0) is the service's own
//! page: it keeps the plain `svc-{id}` webview, its badges and suspension, and
//! cannot be closed. Extra tabs share the service's session and last until the
//! service is unloaded or the application exits.

use super::{is_browser, require_shell, tab_label, tabs::Tabs, Browser};
use crate::{require_known_service, AppState};
use tauri::{AppHandle, Emitter, EventTarget, Manager, State, Url, Webview};

/// Height of the tab strip above a service that has extra tabs, and of the
/// address bar below it that every tab but the service's own page has.
const STRIP_HEIGHT: f64 = 34.0;
const ADDRESS_HEIGHT: f64 = 44.0;

fn read<T>(app: &AppHandle, service_id: &str, read: impl FnOnce(&Tabs) -> T) -> T {
    let state = app.state::<Browser>();
    let map = state.service_tabs.lock().unwrap();
    match map.get(service_id) {
        Some(tabs) => read(tabs),
        None => read(&Tabs::default()),
    }
}

fn edit<T>(app: &AppHandle, service_id: &str, edit: impl FnOnce(&mut Tabs) -> T) -> T {
    let state = app.state::<Browser>();
    let mut map = state.service_tabs.lock().unwrap();
    edit(map.entry(service_id.to_owned()).or_default())
}

fn announce(app: &AppHandle, event: &str, service_id: &str) {
    let _ = app.emit_to(EventTarget::webview("main"), event, service_id);
}

pub(crate) fn label(app: &AppHandle, service_id: &str) -> String {
    match read(app, service_id, |tabs| tabs.active) {
        0 => format!("svc-{service_id}"),
        key => tab_label(service_id, key),
    }
}

/// The extra tab to create a webview for. `None` means the service's own page.
pub(crate) fn active_extra(app: &AppHandle, service_id: &str) -> Option<(u32, String)> {
    read(app, service_id, |tabs| {
        let tab = tabs.current();
        (tab.key != 0).then_some((tab.key, tab.url))
    })
}

pub(crate) fn has_extra(app: &AppHandle, service_id: &str) -> bool {
    read(app, service_id, |tabs| tabs.tabs.len() > 1)
}

pub(crate) fn strip_height(app: &AppHandle, service_id: &str) -> f64 {
    if !has_extra(app, service_id) {
        0.0
    } else if read(app, service_id, |tabs| tabs.active) == 0 {
        STRIP_HEIGHT
    } else {
        STRIP_HEIGHT + ADDRESS_HEIGHT
    }
}

/// Open a link beside the current tab and show it.
pub(crate) fn open(app: &AppHandle, service_id: &str, url: &Url) {
    match edit(app, service_id, |tabs| tabs.push(url.as_str())) {
        Ok(_) => announce(app, "service-tabs-opened", service_id),
        Err(error) => eprintln!("{error}"),
    }
}

/// Show a bookmark in its own tab, creating the tab on first use. Choosing the
/// bookmark of the visible tab goes back to the bookmarked address.
pub(super) fn open_bookmark(
    app: &AppHandle,
    service_id: &str,
    id: &str,
    title: &str,
    url: &Url,
) -> Result<(), String> {
    let again = edit(app, service_id, |tabs| -> Result<bool, String> {
        match tabs.of_bookmark(id) {
            Some(key) => {
                let again = tabs.active == key;
                tabs.select(key);
                Ok(again)
            }
            None => {
                tabs.push(url.as_str())?;
                tabs.mark(id, title);
                Ok(false)
            }
        }
    })?;
    if again {
        if let Some(page) = app.get_webview(&label(app, service_id)) {
            page.navigate(url.clone())
                .map_err(|error| format!("Unable to open the bookmark: {error}"))?;
        }
    }
    announce(app, "service-tabs-opened", service_id);
    Ok(())
}

pub(crate) fn visited(app: &AppHandle, service_id: &str, key: u32, url: &Url) {
    if matches!(url.scheme(), "http" | "https")
        && edit(app, service_id, |tabs| tabs.visit(key, url.as_str()))
    {
        announce(app, "service-tabs-updated", service_id);
    }
}

pub(crate) fn titled(app: &AppHandle, service_id: &str, key: u32, title: &str) {
    let changed = edit(app, service_id, |tabs| {
        // Bookmark tabs keep the name the user gave them.
        let named = tabs
            .tabs
            .iter()
            .any(|tab| tab.key == key && tab.bookmark.is_some());
        !named && tabs.retitle(key, title)
    });
    if changed {
        announce(app, "service-tabs-updated", service_id);
    }
}

/// The service was unloaded; its extra tabs go with it.
pub(crate) fn reset(app: &AppHandle, service_id: &str) {
    app.state::<Browser>()
        .service_tabs
        .lock()
        .unwrap()
        .remove(service_id);
}

fn require_service(
    app: &AppHandle,
    webview: &Webview,
    state: &AppState,
    service_id: &str,
) -> Result<(), String> {
    require_shell(webview)?;
    require_known_service(state, service_id)?;
    if is_browser(app, service_id) {
        return Err("The browser page manages its own tabs".into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn get_service_tabs(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    service_id: String,
) -> Result<Tabs, String> {
    require_service(&app, &webview, &state, &service_id)?;
    // Pages change their address without a load, so note where the tab is now.
    if let Some((key, _)) = active_extra(&app, &service_id) {
        if let Some(url) = app
            .get_webview(&tab_label(&service_id, key))
            .and_then(|page| page.url().ok())
        {
            visited(&app, &service_id, key, &url);
        }
    }
    Ok(read(&app, &service_id, Tabs::clone))
}

/// Load what was typed in the address bar into the visible extra tab.
#[tauri::command]
pub(crate) async fn service_tab_open(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    service_id: String,
    input: String,
) -> Result<(), String> {
    require_service(&app, &webview, &state, &service_id)?;
    let url = super::address(&input).ok_or("Type an address or a search")?;
    let (key, _) =
        active_extra(&app, &service_id).ok_or("The service's own page has no address bar")?;
    edit(&app, &service_id, Tabs::unmark);
    match app.get_webview(&tab_label(&service_id, key)) {
        Some(page) => page
            .navigate(url)
            .map_err(|error| format!("Unable to open the page: {error}")),
        // Creation picks the address up.
        None => {
            visited(&app, &service_id, key, &url);
            Ok(())
        }
    }
}

#[tauri::command]
pub(crate) async fn service_tab_nav(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    service_id: String,
    action: String,
) -> Result<(), String> {
    require_service(&app, &webview, &state, &service_id)?;
    let script = match action.as_str() {
        "back" => "history.back()",
        "forward" => "history.forward()",
        "reload" => "location.reload()",
        _ => return Err("Unknown tab action".into()),
    };
    let (key, _) =
        active_extra(&app, &service_id).ok_or("The service's own page has no address bar")?;
    app.get_webview(&tab_label(&service_id, key))
        .ok_or("The tab has not loaded yet")?
        .eval(script)
        .map_err(|error| error.to_string())
}

/// Change tabs. The application window then shows the service again, which
/// creates or reveals the active tab's webview.
#[tauri::command]
pub(crate) async fn service_tab(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    service_id: String,
    action: String,
    key: Option<u32>,
) -> Result<Tabs, String> {
    require_service(&app, &webview, &state, &service_id)?;
    let closed = edit(&app, &service_id, |tabs| {
        let key = key.unwrap_or(tabs.active);
        match action.as_str() {
            "select" => {
                tabs.select(key);
            }
            "close" => return Ok((key != 0 && tabs.close(key)).then_some(key)),
            "reopen" => {
                tabs.reopen()?;
            }
            "next" => tabs.step(1),
            "previous" => tabs.step(-1),
            _ => return Err(String::from("Unknown tab action")),
        }
        Ok(None)
    })?;
    if let Some(key) = closed {
        if let Some(page) = app.get_webview(&tab_label(&service_id, key)) {
            page.close()
                .map_err(|error| format!("Unable to close the tab: {error}"))?;
        }
    }
    Ok(read(&app, &service_id, Tabs::clone))
}
