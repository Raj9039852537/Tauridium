//! Per-service bookmarks. A bookmark opens inside its own service webview, so it
//! uses that service's cookies, storage and sandbox and no other.

use crate::{
    ipc_security::service_navigation_allowed, private_file, require_known_service, AppState,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Manager, State, Url, Webview};

const MAX_PER_SERVICE: usize = 50;
const MAX_URL_BYTES: usize = 4096;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Bookmark {
    pub id: String,
    pub title: String,
    pub url: String,
}

type Store = BTreeMap<String, Vec<Bookmark>>;

/// Serialises every read-modify-write of the file.
#[derive(Default)]
pub(crate) struct Bookmarks(Mutex<()>);

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join("bookmarks.json"))
        .map_err(|error| error.to_string())
}

fn load(path: &Path) -> Result<Store, String> {
    match std::fs::read(path) {
        // An unreadable file is reported, never silently overwritten.
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("The bookmark file is damaged: {error}")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Store::new()),
        Err(error) => Err(format!("Unable to read bookmarks: {error}")),
    }
}

fn save(path: &Path, store: &Store) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(store).map_err(|error| error.to_string())?;
    private_file::write(path, &bytes).map_err(|error| format!("Unable to save bookmarks: {error}"))
}

/// Web pages only, without embedded credentials.
fn web_url(value: &str) -> Result<Url, String> {
    let value = value.trim();
    let url = if value.contains("://") {
        Url::parse(value)
    } else {
        Url::parse(&format!("https://{value}"))
    }
    .map_err(|_| "That address is not valid")?;
    if url.as_str().len() > MAX_URL_BYTES
        || !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || !service_navigation_allowed(&url)
    {
        return Err("Only ordinary http and https addresses can be bookmarked".into());
    }
    Ok(url)
}

/// Add a bookmark, or change the one named by `id`.
fn put(
    list: &mut Vec<Bookmark>,
    id: Option<&str>,
    title: &str,
    url: &Url,
    fresh: String,
) -> Result<(), String> {
    let mut title: String = title.trim().chars().take(80).collect();
    if title.is_empty() {
        title = url.host_str().unwrap_or_default().to_owned();
        if url.path() != "/" {
            title.push_str(url.path());
        }
        title = title.chars().take(80).collect();
    }
    let url = url.to_string();
    match id {
        Some(id) => {
            let entry = list
                .iter_mut()
                .find(|b| b.id == id)
                .ok_or("That bookmark no longer exists")?;
            entry.title = title;
            entry.url = url;
        }
        None => {
            if list.len() >= MAX_PER_SERVICE {
                return Err(format!("A service holds up to {MAX_PER_SERVICE} bookmarks"));
            }
            list.push(Bookmark {
                id: fresh,
                title,
                url,
            });
        }
    }
    Ok(())
}

fn require_shell(webview: &Webview, state: &AppState, service_id: &str) -> Result<(), String> {
    if webview.label() != "main" {
        return Err("Only the application window may manage bookmarks".into());
    }
    require_known_service(state, service_id)
}

fn service_webview(app: &AppHandle, service_id: &str) -> Result<Webview, String> {
    app.get_webview(&crate::browser::label(app, service_id))
        .ok_or_else(|| "Open the service first".into())
}

fn change(
    app: &AppHandle,
    edit: impl FnOnce(&mut Store) -> Result<(), String>,
) -> Result<Store, String> {
    let state = app.state::<Bookmarks>();
    let _turn = state.0.lock().unwrap();
    let path = file(app)?;
    let mut store = load(&path)?;
    edit(&mut store)?;
    save(&path, &store)?;
    Ok(store)
}

/// Drop the bookmarks of a deleted service.
pub(crate) fn forget(app: &AppHandle, service_id: &str) {
    if let Err(error) = change(app, |store| {
        store.remove(service_id);
        Ok(())
    }) {
        eprintln!("{error}");
    }
}

#[tauri::command]
pub(crate) async fn get_bookmarks(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    service_id: String,
) -> Result<Vec<Bookmark>, String> {
    require_shell(&webview, &state, &service_id)?;
    Ok(load(&file(&app)?)?.remove(&service_id).unwrap_or_default())
}

/// `url: None` bookmarks the page the service is showing, or, when editing,
/// is not allowed.
#[tauri::command]
pub(crate) async fn save_bookmark(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    service_id: String,
    id: Option<String>,
    title: String,
    url: Option<String>,
) -> Result<Vec<Bookmark>, String> {
    require_shell(&webview, &state, &service_id)?;
    let url = match url {
        Some(url) => web_url(&url)?,
        None if id.is_none() => {
            let page = service_webview(&app, &service_id)?
                .url()
                .map_err(|error| error.to_string())?;
            web_url(page.as_str())?
        }
        None => return Err("Enter an address".into()),
    };
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|error| error.to_string())?;
    let fresh = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut store = change(&app, |store| {
        put(
            store.entry(service_id.clone()).or_default(),
            id.as_deref(),
            &title,
            &url,
            fresh,
        )
    })?;
    Ok(store.remove(&service_id).unwrap_or_default())
}

#[tauri::command]
pub(crate) async fn remove_bookmark(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    service_id: String,
    id: String,
) -> Result<Vec<Bookmark>, String> {
    require_shell(&webview, &state, &service_id)?;
    let mut store = change(&app, |store| {
        if let Some(list) = store.get_mut(&service_id) {
            list.retain(|b| b.id != id);
        }
        Ok(())
    })?;
    Ok(store.remove(&service_id).unwrap_or_default())
}

#[tauri::command]
pub(crate) async fn open_bookmark(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    service_id: String,
    id: String,
) -> Result<(), String> {
    require_shell(&webview, &state, &service_id)?;
    let bookmark = load(&file(&app)?)?
        .remove(&service_id)
        .and_then(|list| list.into_iter().find(|b| b.id == id))
        .ok_or("That bookmark no longer exists")?;
    service_webview(&app, &service_id)?
        .navigate(web_url(&bookmark.url)?)
        .map_err(|error| format!("Unable to open the bookmark: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_web_addresses() {
        assert_eq!(
            web_url(" mail.google.com/mail/u/1 ").unwrap().as_str(),
            "https://mail.google.com/mail/u/1"
        );
        for bad in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "https://user:pw@example.com/",
            "https://tauri.localhost/",
            "",
        ] {
            assert!(web_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn adds_edits_limits_and_persists() {
        let url = web_url("https://example.com/a").unwrap();
        let mut list = Vec::new();
        put(&mut list, None, "", &url, "1".into()).unwrap();
        assert_eq!(list[0].title, "example.com/a");
        put(&mut list, Some("1"), "Inbox", &url, "2".into()).unwrap();
        assert_eq!((list.len(), list[0].title.as_str()), (1, "Inbox"));
        assert!(put(&mut list, Some("9"), "x", &url, "3".into()).is_err());
        for n in 1..MAX_PER_SERVICE {
            put(&mut list, None, "x", &url, n.to_string()).unwrap();
        }
        assert!(put(&mut list, None, "x", &url, "z".into()).is_err());

        let dir = std::env::temp_dir().join(format!("bookmarks-{}", std::process::id()));
        let path = dir.join("bookmarks.json");
        assert!(load(&path).unwrap().is_empty());
        save(&path, &Store::from([("svc".to_owned(), list)])).unwrap();
        assert_eq!(load(&path).unwrap()["svc"].len(), MAX_PER_SERVICE);
        std::fs::write(&path, "broken").unwrap();
        assert!(load(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
