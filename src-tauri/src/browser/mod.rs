//! The built-in "Browser" page: one ordinary isolated service that starts blank,
//! can visit any website and can receive links clicked in other services.
//! Every tab is a webview of that service, labelled `svc-{id}:{tab}`.

// Only Windows registers Tauridium as a browser.
#[cfg(any(windows, test))]
mod default;
mod history;
pub(crate) mod service_tabs;
mod tabs;

use crate::{
    ipc_security::service_navigation_allowed, private_file, recipes, require_known_service,
    save_local_profile, AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Emitter, EventTarget, Manager, State, Url, Webview};

/// Height of the tab strip and address bar drawn above the page.
pub(crate) const BAR_HEIGHT: f64 = 78.0;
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
    tabs: Mutex<Option<tabs::Tabs>>,
    service_tabs: Mutex<std::collections::HashMap<String, tabs::Tabs>>,
    history: Mutex<Option<history::History>>,
    /// Links from other apps, waiting for a signed-in application window.
    external: Mutex<Vec<Url>>,
    /// Extra room below the address bar while suggestions are listed.
    panel: Mutex<f64>,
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
        BAR_HEIGHT + *app.state::<Browser>().panel.lock().unwrap()
    } else {
        service_tabs::strip_height(app, service_id)
    }
}

fn tabs_file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(file(app)?.with_file_name("browser-tabs.json"))
}

fn read_tabs<T>(app: &AppHandle, read: impl FnOnce(&mut tabs::Tabs) -> T) -> T {
    let state = app.state::<Browser>();
    let mut slot = state.tabs.lock().unwrap();
    read(slot.get_or_insert_with(|| {
        tabs_file(app)
            .ok()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<tabs::Tabs>(&bytes).ok())
            .unwrap_or_default()
            .repaired()
    }))
}

/// Change the tab list and save it.
fn edit_tabs<T>(app: &AppHandle, edit: impl FnOnce(&mut tabs::Tabs) -> T) -> T {
    let (result, snapshot) = read_tabs(app, |tabs| {
        let result = edit(tabs);
        (result, tabs.clone())
    });
    let saved = tabs_file(app).and_then(|path| {
        let bytes = serde_json::to_vec_pretty(&snapshot).map_err(|error| error.to_string())?;
        private_file::write(&path, &bytes).map_err(|error| error.to_string())
    });
    if let Err(error) = saved {
        eprintln!("Unable to save browser tabs: {error}");
    }
    result
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

fn history_file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(file(app)?.with_file_name("browser-history.json"))
}

fn with_history<T>(app: &AppHandle, run: impl FnOnce(&mut history::History) -> T) -> T {
    let state = app.state::<Browser>();
    let mut slot = state.history.lock().unwrap();
    run(slot.get_or_insert_with(|| {
        history::History(
            history_file(app)
                .ok()
                .and_then(|path| std::fs::read(path).ok())
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default(),
        )
    }))
}

/// Change the history and save it.
fn edit_history(app: &AppHandle, edit: impl FnOnce(&mut history::History)) -> Result<(), String> {
    with_history(app, |history| {
        edit(history);
        let bytes = serde_json::to_vec(&history.0).map_err(|error| error.to_string())?;
        private_file::write(&history_file(app)?, &bytes)
            .map_err(|error| format!("Unable to save browsing history: {error}"))
    })
}

fn report(result: Result<(), String>) {
    if let Err(error) = result {
        eprintln!("{error}");
    }
}

fn page_url(value: &str) -> Url {
    Url::parse(value)
        .ok()
        .filter(service_navigation_allowed)
        .unwrap_or_else(|| Url::parse(BLANK).expect("known blank URL"))
}

/// The tab to create a webview for, and the address it should load.
pub(crate) fn active_tab(app: &AppHandle) -> (u32, Url) {
    let tab = read_tabs(app, |tabs| tabs.current());
    (tab.key, page_url(&tab.url))
}

pub(crate) fn tab_label(service_id: &str, key: u32) -> String {
    format!("svc-{service_id}:{key}")
}

/// The service a webview label belongs to.
pub(crate) fn service_of(label: &str) -> Option<&str> {
    label.strip_prefix("svc-")?.split(':').next()
}

/// The webview that represents a service on screen.
pub(crate) fn label(app: &AppHandle, service_id: &str) -> String {
    if is_browser(app, service_id) {
        tab_label(service_id, read_tabs(app, |tabs| tabs.active))
    } else {
        service_tabs::label(app, service_id)
    }
}

/// Every open webview of a service: one, or one per browser tab.
pub(crate) fn labels(app: &AppHandle, service_id: &str) -> Vec<String> {
    app.webviews()
        .into_keys()
        .filter(|label| service_of(label) == Some(service_id))
        .collect()
}

/// A tab showed `url`, either by loading it or through the page's own history.
pub(crate) fn visited(app: &AppHandle, key: u32, url: &Url) {
    if matches!(url.scheme(), "http" | "https") {
        let changed = read_tabs(app, |tabs| {
            tabs.tabs
                .iter()
                .any(|tab| tab.key == key && tab.url != url.as_str())
        });
        if changed {
            edit_tabs(app, |tabs| tabs.visit(key, url.as_str()));
            report(edit_history(app, |history| {
                history.record(url.as_str(), now())
            }));
        }
    }
}

pub(crate) fn titled(app: &AppHandle, key: u32, title: &str) {
    let url = edit_tabs(app, |tabs| {
        tabs.retitle(key, title);
        tabs.tabs
            .iter()
            .find(|tab| tab.key == key)
            .map(|tab| tab.url.clone())
    });
    if let Some(url) = url {
        if with_history(app, |history| history.retitle(&url, title)) {
            report(edit_history(app, |_| {}));
        }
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
    app.get_webview(&label(app, &id))
}

fn go(app: &AppHandle, url: Url) -> Result<(), String> {
    edit_tabs(app, tabs::Tabs::unmark);
    match webview_of(app) {
        // The page load records the visit.
        Some(webview) => webview
            .navigate(url)
            .map_err(|error| format!("Unable to open the page: {error}")),
        // Creation picks the address up.
        None => {
            let key = read_tabs(app, |tabs| tabs.active);
            visited(app, key, &url);
            Ok(())
        }
    }
}

/// Open a link in its own tab and bring the browser page to the front.
pub(crate) fn open_in_tab(app: &AppHandle, url: &Url) {
    // The address is already in the tab when it loads, so count the visit here.
    report(edit_history(app, |history| {
        history.record(url.as_str(), now())
    }));
    match edit_tabs(app, |tabs| tabs.open(url.as_str())) {
        // A blank tab was reused; its webview, if any, must load the address.
        Ok(true) => {
            if let Some(webview) = webview_of(app) {
                if let Err(error) = webview.navigate(url.clone()) {
                    eprintln!("Unable to open the page: {error}");
                }
            }
        }
        Ok(false) => {}
        Err(error) => eprintln!("{error}"),
    }
    let _ = app.emit_to(EventTarget::webview("main"), "open-in-browser", ());
}

/// Show a bookmark of `service_id` in its own tab.
pub(crate) fn open_bookmark(
    app: &AppHandle,
    service_id: &str,
    id: &str,
    title: &str,
    url: &Url,
) -> Result<(), String> {
    if !is_browser(app, service_id) {
        return service_tabs::open_bookmark(app, service_id, id, title, url);
    }
    // Whether the existing webview of the target tab has to load the address.
    let load = edit_tabs(app, |tabs| -> Result<bool, String> {
        match tabs.of_bookmark(id) {
            Some(key) => {
                let again = tabs.active == key;
                tabs.select(key);
                Ok(again)
            }
            None => {
                let reused = tabs.open(url.as_str())?;
                tabs.mark(id, title);
                Ok(reused)
            }
        }
    })?;
    report(edit_history(app, |history| {
        history.record(url.as_str(), now())
    }));
    if load {
        if let Some(page) = webview_of(app) {
            page.navigate(url.clone())
                .map_err(|error| format!("Unable to open the bookmark: {error}"))?;
        }
    }
    Ok(())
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
    open_in_tab(app, url);
    true
}

/// Drop settings that refer to a deleted service.
pub(crate) fn forget(app: &AppHandle, service_id: &str) {
    let result = change(app, |settings| {
        settings.link_services.remove(service_id);
        if settings.service_id.as_deref() == Some(service_id) {
            settings.service_id = None;
        }
    });
    if let Err(error) = result {
        eprintln!("{error}");
    }
}

pub(crate) fn require_shell(webview: &Webview) -> Result<(), String> {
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
pub(crate) fn browser_nav(app: AppHandle, webview: Webview, action: String) -> Result<(), String> {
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

/// The tab list, after noting where the visible tab has navigated to.
#[tauri::command]
pub(crate) async fn browser_state(app: AppHandle, webview: Webview) -> Result<tabs::Tabs, String> {
    require_shell(&webview)?;
    if let Some(page) = webview_of(&app) {
        let key = read_tabs(&app, |tabs| tabs.active);
        if let Ok(url) = page.url() {
            // Ignore an answer that belongs to a tab switched away from.
            if page.label().ends_with(&format!(":{key}")) {
                visited(&app, key, &url);
            }
        }
    }
    Ok(read_tabs(&app, |tabs| tabs.clone()))
}

/// Change tabs. The application window then shows the browser again, which
/// creates or reveals the active tab's webview.
#[tauri::command]
pub(crate) async fn browser_tab(
    app: AppHandle,
    webview: Webview,
    action: String,
    key: Option<u32>,
) -> Result<tabs::Tabs, String> {
    require_shell(&webview)?;
    let service = settings(&app).service_id.ok_or("Open the browser first")?;
    let close = edit_tabs(&app, |tabs| -> Result<Option<u32>, String> {
        let key = key.unwrap_or(tabs.active);
        match action.as_str() {
            "new" => {
                tabs.open("")?;
            }
            "select" => {
                tabs.select(key);
            }
            "close" => return Ok(tabs.close(key).then_some(key)),
            "reopen" => {
                tabs.reopen()?;
            }
            "next" => tabs.step(1),
            "previous" => tabs.step(-1),
            _ => return Err("Unknown tab action".into()),
        }
        Ok(None)
    })?;
    if let Some(key) = close {
        if let Some(page) = app.get_webview(&tab_label(&service, key)) {
            page.close()
                .map_err(|error| format!("Unable to close the tab: {error}"))?;
        }
    }
    Ok(read_tabs(&app, |tabs| tabs.clone()))
}

/// Move keyboard focus from the page to the application window's address bar.
#[tauri::command]
pub(crate) fn browser_focus_bar(app: AppHandle, webview: Webview) -> Result<(), String> {
    require_shell(&webview)?;
    webview.set_focus().map_err(|error| error.to_string())?;
    let _ = app;
    Ok(())
}

/// Tab shortcuts pressed while a page has keyboard focus. The private nonce is
/// held only by this script, so a site cannot forge the navigation.
/// A service tab takes only the keys that move between, close or address tabs,
/// so the service keeps Ctrl+T and Ctrl+H.
pub(crate) fn shortcut_script(nonce: &str, browser: bool) -> String {
    include_str!("shortcuts.js")
        .replace("__NONCE__", nonce)
        .replace("__BROWSER__", if browser { "true" } else { "false" })
}

/// Returns true if the navigation was a tab shortcut.
pub(crate) fn take_shortcut(app: &AppHandle, url: &Url, nonce: &str) -> bool {
    if url.scheme() != "tauridium-tab" {
        return false;
    }
    if url.host_str() == Some(nonce) {
        let action = url.path().trim_start_matches('/').to_owned();
        let _ = app.emit_to(EventTarget::webview("main"), "browser-shortcut", action);
    }
    true
}

#[tauri::command]
pub(crate) async fn browser_suggest(
    app: AppHandle,
    webview: Webview,
    text: String,
    limit: usize,
) -> Result<Vec<history::Entry>, String> {
    require_shell(&webview)?;
    Ok(with_history(&app, |history| {
        history.suggest(&text, limit.min(200), now())
    }))
}

/// Forget one address, or everything when none is given.
#[tauri::command]
pub(crate) async fn browser_forget(
    app: AppHandle,
    webview: Webview,
    url: Option<String>,
) -> Result<(), String> {
    require_shell(&webview)?;
    edit_history(&app, |history| match url {
        Some(url) => history.remove(&url),
        None => history.0.clear(),
    })
}

/// Pages are native views drawn over the window, so a list under the address
/// bar is only visible if the page moves down to make room for it.
#[tauri::command]
pub(crate) fn browser_panel(app: AppHandle, webview: Webview, height: f64) -> Result<(), String> {
    require_shell(&webview)?;
    let height = if height.is_finite() {
        height.clamp(0.0, 4000.0)
    } else {
        0.0
    };
    *app.state::<Browser>().panel.lock().unwrap() = height;
    crate::reposition_active(&app);
    Ok(())
}

/// The link another app asked for: the argument after `--`.
fn launch_link(args: &[String]) -> Option<Url> {
    let after = args.iter().position(|arg| arg == "--")? + 1;
    let url = Url::parse(args.get(after)?).ok()?;
    (matches!(url.scheme(), "http" | "https") && service_navigation_allowed(&url)).then_some(url)
}

/// Queue a link given on the command line of this or a second launch.
pub(crate) fn receive_launch(app: &AppHandle, args: &[String]) {
    let Some(url) = launch_link(args) else {
        return;
    };
    let state = app.state::<Browser>();
    let mut queue = state.external.lock().unwrap();
    if queue.len() < 10 {
        queue.push(url);
    }
    drop(queue);
    let _ = app.emit_to(EventTarget::webview("main"), "external-link", ());
}

/// Open the queued links in tabs. Called once the window can show them.
#[tauri::command]
pub(crate) async fn browser_take_external(app: AppHandle, webview: Webview) -> Result<(), String> {
    require_shell(&webview)?;
    let links = std::mem::take(&mut *app.state::<Browser>().external.lock().unwrap());
    for url in links {
        open_in_tab(&app, &url);
    }
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct DefaultStatus {
    supported: bool,
    registered: bool,
}

#[tauri::command]
pub(crate) fn default_browser_status(webview: Webview) -> Result<DefaultStatus, String> {
    require_shell(&webview)?;
    Ok(DefaultStatus {
        supported: cfg!(windows),
        #[cfg(windows)]
        registered: default::registered(),
        #[cfg(not(windows))]
        registered: false,
    })
}

/// Register, then let the user choose Tauridium on the Windows settings page.
#[tauri::command]
pub(crate) fn register_default_browser(webview: Webview) -> Result<DefaultStatus, String> {
    require_shell(&webview)?;
    #[cfg(windows)]
    {
        default::register()?;
        crate::open_external(&format!(
            "ms-settings:defaultapps?registeredAppUser={}",
            default::APP_NAME
        ))?;
    }
    default_browser_status(webview)
}

#[tauri::command]
pub(crate) fn unregister_default_browser(webview: Webview) -> Result<DefaultStatus, String> {
    require_shell(&webview)?;
    #[cfg(windows)]
    default::unregister()?;
    default_browser_status(webview)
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
    use super::{address, launch_link};

    #[test]
    fn takes_only_a_web_link_after_the_terminator() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert!(launch_link(&args(&["--", "https://a.test/"])).is_some());
        assert!(launch_link(&args(&["https://a.test/"])).is_none());
        assert!(launch_link(&args(&["--", "file:///c:/x"])).is_none());
        assert!(launch_link(&args(&["--"])).is_none());
    }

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
