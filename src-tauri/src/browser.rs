//! The built-in "Browser" page: one ordinary isolated service that starts blank,
//! can visit any website and can receive links clicked in other services.

use crate::{
    ipc_security::service_navigation_allowed, private_file, recipes, require_known_service,
    save_local_profile, AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Emitter, EventTarget, Manager, State, Url, Webview};

/// Height of the address bar the application window draws above the page.
pub(crate) const BAR_HEIGHT: f64 = 44.0;
const BLANK: &str = "about:blank";
const SEARCH: &str = "https://duckduckgo.com/";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Settings {
    pub service_id: Option<String>,
    /// Services whose new-window links open in the browser page.
    pub link_services: BTreeSet<String>,
}

#[derive(Default)]
pub(crate) struct Browser {
    settings: Mutex<Option<Settings>>,
    /// Page to show when the webview is next created. Kept for this run only.
    page: Mutex<Option<Url>>,
}

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join("browser.json"))
        .map_err(|error| error.to_string())
}

pub(crate) fn settings(app: &AppHandle) -> Settings {
    app.state::<Browser>()
        .settings
        .lock()
        .unwrap()
        .get_or_insert_with(|| {
            file(app)
                .ok()
                .and_then(|path| std::fs::read(path).ok())
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default()
        })
        .clone()
}

fn change(app: &AppHandle, edit: impl FnOnce(&mut Settings)) -> Result<(), String> {
    let mut next = settings(app);
    edit(&mut next);
    let path = file(app)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(&next).map_err(|error| error.to_string())?;
    private_file::write(&path, &bytes)
        .map_err(|error| format!("Unable to save browser settings: {error}"))?;
    *app.state::<Browser>().settings.lock().unwrap() = Some(next);
    Ok(())
}

pub(crate) fn is_browser(app: &AppHandle, service_id: &str) -> bool {
    settings(app).service_id.as_deref() == Some(service_id)
}

/// Space to leave above a service webview.
pub(crate) fn bar_height(app: &AppHandle, service_id: &str) -> f64 {
    if is_browser(app, service_id) {
        BAR_HEIGHT
    } else {
        0.0
    }
}

pub(crate) fn start_page(app: &AppHandle) -> Url {
    app.state::<Browser>()
        .page
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_else(|| Url::parse(BLANK).expect("known blank URL"))
}

/// Remember where the browser is, so recreating its webview returns there.
pub(crate) fn visited(app: &AppHandle, url: &Url) {
    if matches!(url.scheme(), "http" | "https") {
        *app.state::<Browser>().page.lock().unwrap() = Some(url.clone());
    }
}

/// What typing `input` in the address bar should load: an address, or a search.
pub(crate) fn address(input: &str) -> Option<Url> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    let lower = input.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Url::parse(input).ok().filter(service_navigation_allowed);
    }
    let host = input.split(['/', '?', '#']).next().unwrap_or_default();
    let name = host.split(':').next().unwrap_or_default();
    let looks_like_host = !input.contains(char::is_whitespace)
        && (name == "localhost" || name.contains('.') && !name.ends_with('.'));
    if looks_like_host {
        // Local servers rarely have certificates.
        let local = name == "localhost" || name.parse::<std::net::Ipv4Addr>().is_ok();
        let scheme = if local { "http" } else { "https" };
        if let Ok(url) = Url::parse(&format!("{scheme}://{input}")) {
            return Some(url).filter(service_navigation_allowed);
        }
    }
    let mut search = Url::parse(SEARCH).ok()?;
    search.query_pairs_mut().append_pair("q", input);
    Some(search)
}

fn webview_of(app: &AppHandle) -> Option<Webview> {
    let id = settings(app).service_id?;
    app.get_webview(&format!("svc-{id}"))
}

fn go(app: &AppHandle, url: Url) -> Result<(), String> {
    *app.state::<Browser>().page.lock().unwrap() = Some(url.clone());
    match webview_of(app) {
        Some(webview) => webview
            .navigate(url)
            .map_err(|error| format!("Unable to open the page: {error}")),
        // Creation picks the page up.
        None => Ok(()),
    }
}

/// Route a link from another service. Returns false if that service did not ask.
pub(crate) fn take_link(app: &AppHandle, from_service: &str, url: &Url) -> bool {
    let settings = settings(app);
    if !matches!(url.scheme(), "http" | "https")
        || !settings.link_services.contains(from_service)
        || settings.service_id.as_deref() == Some(from_service)
    {
        return false;
    }
    if let Err(error) = go(app, url.clone()) {
        eprintln!("{error}");
    }
    // The application window brings the browser page to the front.
    let _ = app.emit_to(EventTarget::webview("main"), "open-in-browser", ());
    true
}

/// Drop settings that refer to a deleted service.
pub(crate) fn forget(app: &AppHandle, service_id: &str) {
    let result = change(app, |settings| {
        settings.link_services.remove(service_id);
        if settings.service_id.as_deref() == Some(service_id) {
            settings.service_id = None;
            *app.state::<Browser>().page.lock().unwrap() = None;
        }
    });
    if let Err(error) = result {
        eprintln!("{error}");
    }
}

fn require_shell(webview: &Webview) -> Result<(), String> {
    (webview.label() == "main")
        .then_some(())
        .ok_or_else(|| "Only the application window may control the browser".into())
}

#[tauri::command]
pub(crate) fn get_browser_settings(app: AppHandle, webview: Webview) -> Result<Settings, String> {
    require_shell(&webview)?;
    Ok(settings(&app))
}

/// The browser's service id, creating the service on first use.
#[tauri::command]
pub(crate) async fn ensure_browser(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
) -> Result<String, String> {
    require_shell(&webview)?;
    if let Some(id) = settings(&app).service_id {
        // A profile that no longer has the service gets a new one.
        if require_known_service(&state, &id).is_ok() {
            return Ok(id);
        }
    }
    let id = {
        let mut profile = state.local_profile.lock().unwrap();
        let mut next = profile.clone();
        let service = next.create_service(
            "Browser".into(),
            "custom-website".into(),
            recipes::local_icon_url(&app, "custom-website"),
            true,
        )?;
        let id = service
            .get("id")
            .and_then(Value::as_str)
            .ok_or("Created browser service has no id")?
            .to_owned();
        // The address only satisfies the service format; the page starts blank.
        next.update_service(
            &id,
            &json!({ "customUrl": SEARCH, "isHibernationEnabled": false }),
        )?;
        save_local_profile(&app, &next)?;
        *profile = next;
        id
    };
    state.known_services.lock().unwrap().insert(id.clone());
    change(&app, |settings| settings.service_id = Some(id.clone()))?;
    Ok(id)
}

#[tauri::command]
pub(crate) fn browser_open(app: AppHandle, webview: Webview, input: String) -> Result<(), String> {
    require_shell(&webview)?;
    go(&app, address(&input).ok_or("Type an address or a search")?)
}

#[tauri::command]
pub(crate) fn browser_history(
    app: AppHandle,
    webview: Webview,
    action: String,
) -> Result<(), String> {
    require_shell(&webview)?;
    let script = match action.as_str() {
        "back" => "history.back()",
        "forward" => "history.forward()",
        "reload" => "location.reload()",
        _ => return Err("Unknown browser action".into()),
    };
    webview_of(&app)
        .ok_or("Open the browser first")?
        .eval(script)
        .map_err(|error| error.to_string())
}

/// The address on screen; empty on the blank page.
#[tauri::command]
pub(crate) async fn browser_location(app: AppHandle, webview: Webview) -> Result<String, String> {
    require_shell(&webview)?;
    let Some(page) = webview_of(&app) else {
        return Ok(String::new());
    };
    let url = page.url().map_err(|error| error.to_string())?;
    visited(&app, &url);
    Ok(if url.as_str() == BLANK {
        String::new()
    } else {
        url.to_string()
    })
}

#[tauri::command]
pub(crate) fn set_open_in_browser(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    service_id: String,
    enabled: bool,
) -> Result<Settings, String> {
    require_shell(&webview)?;
    require_known_service(&state, &service_id)?;
    change(&app, |settings| {
        if enabled {
            settings.link_services.insert(service_id);
        } else {
            settings.link_services.remove(&service_id);
        }
    })?;
    Ok(settings(&app))
}

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn reads_addresses_and_searches() {
        let to = |input| {
            address(input)
                .map(|url| url.to_string())
                .unwrap_or_default()
        };
        assert_eq!(to("example.com/a"), "https://example.com/a");
        assert_eq!(to("HTTP://Example.com"), "http://example.com/");
        assert_eq!(to("localhost:5001/x"), "http://localhost:5001/x");
        assert_eq!(to("127.0.0.1:8000"), "http://127.0.0.1:8000/");
        assert_eq!(to("rust traits"), "https://duckduckgo.com/?q=rust+traits");
        assert_eq!(to("hello"), "https://duckduckgo.com/?q=hello");
        assert!(to("javascript:alert(1)").starts_with("https://duckduckgo.com/"));
        assert_eq!(to("https://tauri.localhost/"), "");
        assert_eq!(to("  "), "");
    }
}
