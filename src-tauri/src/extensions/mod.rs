//! Unpacked Chromium extensions: installation, the persisted registry and the
//! commands of the application shell. WebView2 loading is in `windows.rs`.

pub(crate) mod package;
#[cfg(windows)]
pub(crate) mod windows;

use crate::{private_file, HTTP};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Manager, State, Webview};

const MAX_PACKAGE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Extension {
    /// Folder name below the extensions directory.
    pub id: String,
    pub name: String,
    pub version: String,
    pub enabled: bool,
    /// Identifier assigned by WebView2 the first time it loaded the folder.
    #[serde(default)]
    pub native_id: Option<String>,
    #[serde(default)]
    pub options_page: Option<String>,
    #[serde(default)]
    pub popup_page: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Registry {
    pub extensions: Vec<Extension>,
    /// Removed extensions that service profiles may still hold: folder to
    /// WebView2 identifier.
    pub retired: BTreeMap<String, String>,
    /// `profile|folder` pairs whose profile already holds the current files.
    /// WebView2 loads those itself at startup.
    pub loaded: BTreeSet<String>,
}

#[derive(Default)]
pub(crate) struct Extensions {
    registry: Mutex<Option<Registry>>,
    /// Last load error reported by WebView2, per extension.
    errors: Mutex<BTreeMap<String, String>>,
    // One installation at a time: they share the staging directory.
    install: tokio::sync::Mutex<()>,
}

pub(crate) fn root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join("extensions"))
        .map_err(|error| error.to_string())
}

fn load(root: &Path) -> Registry {
    std::fs::read(root.join("registry.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Registry>(&bytes).ok())
        .map(|mut registry| {
            // Folder names are used to build paths; refuse edited values.
            registry
                .extensions
                .retain(|extension| package::valid_folder(&extension.id));
            registry
        })
        .unwrap_or_default()
}

fn save(root: &Path, registry: &Registry) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec_pretty(registry).map_err(|error| error.to_string())?;
    private_file::write(&root.join("registry.json"), &bytes)
        .map_err(|error| format!("Unable to save the extension list: {error}"))
}

/// WebView2 derives an unpacked extension's identifier from its folder. After
/// the folder is copied elsewhere, retire the old identifiers and load again.
pub(crate) fn forget_native_ids(root: &Path) -> Result<(), String> {
    if !root.join("registry.json").is_file() {
        return Ok(());
    }
    let mut registry = load(root);
    for extension in &mut registry.extensions {
        if let Some(native_id) = extension.native_id.take() {
            registry.retired.insert(extension.id.clone(), native_id);
        }
    }
    save(root, &registry)
}

impl Extensions {
    pub(crate) fn snapshot(&self, root: &Path) -> Registry {
        self.registry
            .lock()
            .unwrap()
            .get_or_insert_with(|| load(root))
            .clone()
    }

    /// Change and persist the registry; memory is updated only if saving works.
    fn change<T>(
        &self,
        root: &Path,
        edit: impl FnOnce(&mut Registry) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut slot = self.registry.lock().unwrap();
        let mut next = slot.get_or_insert_with(|| load(root)).clone();
        let result = edit(&mut next)?;
        save(root, &next)?;
        *slot = Some(next);
        Ok(result)
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn loaded(&self, root: &Path, folder: &str, result: Result<String, String>) {
        match result {
            Ok(native_id) => {
                self.errors.lock().unwrap().remove(folder);
                let _ = self.change(root, |registry| {
                    // A manifest key keeps the identifier; it is in use again.
                    registry.retired.retain(|_, retired| retired != &native_id);
                    if let Some(extension) = registry.extensions.iter_mut().find(|e| e.id == folder)
                    {
                        // Profiles may still hold the copy under its old identifier.
                        if let Some(old) = extension.native_id.replace(native_id.clone()) {
                            if old != native_id {
                                registry.retired.insert(folder.to_owned(), old);
                            }
                        }
                    }
                    Ok(())
                });
            }
            Err(error) => {
                self.errors.lock().unwrap().insert(folder.to_owned(), error);
            }
        }
    }

    /// Whether this profile already holds the folder's current files. Adding
    /// them again restarts the extension while the page is loading.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn holds(&self, root: &Path, profile: &str, folder: &str) -> bool {
        self.snapshot(root)
            .loaded
            .contains(&format!("{profile}|{folder}"))
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn mark_held(&self, root: &Path, profile: &str, folder: &str) {
        let _ = self.change(root, |registry| {
            registry.loaded.insert(format!("{profile}|{folder}"));
            Ok(())
        });
    }

    fn set_enabled(&self, root: &Path, id: &str, enabled: bool) -> Result<(), String> {
        self.change(root, |registry| {
            let extension = registry
                .extensions
                .iter_mut()
                .find(|e| e.id == id)
                .ok_or("That extension is no longer installed")?;
            extension.enabled = enabled;
            Ok(())
        })
    }

    fn remove(&self, root: &Path, id: &str) -> Result<(), String> {
        self.change(root, |registry| {
            let index = registry
                .extensions
                .iter()
                .position(|e| e.id == id)
                .ok_or("That extension is no longer installed")?;
            if let Some(native_id) = registry.extensions.remove(index).native_id {
                registry.retired.insert(id.to_owned(), native_id);
            }
            Ok(())
        })?;
        self.errors.lock().unwrap().remove(id);
        // Best effort: a running webview may still hold files open.
        let _ = std::fs::remove_dir_all(root.join(id));
        Ok(())
    }

    /// Move a validated staging folder into place and record it.
    fn adopt(
        &self,
        root: &Path,
        staging: &Path,
        folder: &str,
        manifest: package::Manifest,
    ) -> Result<(), String> {
        let target = root.join(folder);
        if target.exists() {
            std::fs::remove_dir_all(&target).map_err(|error| {
                format!("Close all services before reinstalling this extension: {error}")
            })?;
        }
        std::fs::rename(staging, &target).map_err(|error| error.to_string())?;
        self.errors.lock().unwrap().remove(folder);
        self.change(root, |registry| {
            // Profiles must read the new files.
            registry
                .loaded
                .retain(|key| !key.ends_with(&format!("|{folder}")));
            let previous = registry.extensions.iter().position(|e| e.id == folder);
            let retired = registry.retired.remove(folder);
            let native_id = previous
                .and_then(|i| registry.extensions.remove(i).native_id)
                .or(retired);
            registry.extensions.push(Extension {
                id: folder.to_owned(),
                name: manifest.name,
                version: manifest.version,
                enabled: true,
                native_id,
                options_page: manifest.options_page,
                popup_page: manifest.popup_page,
            });
            Ok(())
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Item {
    id: String,
    name: String,
    version: String,
    enabled: bool,
    has_options: bool,
    has_popup: bool,
    error: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Listing {
    supported: bool,
    items: Vec<Item>,
}

fn listing(app: &AppHandle) -> Result<Listing, String> {
    let state = app.state::<Extensions>();
    let registry = state.snapshot(&root(app)?);
    let errors = state.errors.lock().unwrap();
    Ok(Listing {
        supported: cfg!(windows),
        items: registry
            .extensions
            .into_iter()
            .map(|e| Item {
                error: errors.get(&e.id).cloned(),
                has_options: e.options_page.is_some(),
                has_popup: e.popup_page.is_some(),
                id: e.id,
                name: e.name,
                version: e.version,
                enabled: e.enabled,
            })
            .collect(),
    })
}

fn require_shell(webview: &Webview) -> Result<(), String> {
    (webview.label() == "main")
        .then_some(())
        .ok_or_else(|| "Only the application window may manage extensions".into())
}

/// Bring every open service profile in line with the registry.
fn apply_to_open_services(app: &AppHandle) {
    #[cfg(windows)]
    for (label, webview) in app.webviews() {
        if label.starts_with("svc-") {
            windows::prepare(&webview, || {});
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

#[tauri::command]
pub(crate) fn get_extensions(app: AppHandle, webview: Webview) -> Result<Listing, String> {
    require_shell(&webview)?;
    listing(&app)
}

#[tauri::command]
pub(crate) async fn install_extension_from_store(
    app: AppHandle,
    webview: Webview,
    state: State<'_, Extensions>,
    input: String,
) -> Result<Listing, String> {
    require_shell(&webview)?;
    if !cfg!(windows) {
        return Err("Extensions are supported on Windows only".into());
    }
    let id = package::store_id(&input)
        .ok_or("Paste a Chrome Web Store link or a 32-letter extension ID")?;
    // The store refuses packages that need a newer engine than the one named.
    let version = tauri::webview_version().unwrap_or_else(|_| "140.0.0.0".into());
    let url = format!(
        "https://clients2.google.com/service/update2/crx?response=redirect\
         &os=win&arch=x64&os_arch=x86_64&prod=chromecrx&prodversion={version}&acceptformat=crx3&x=id%3D{id}%26installsource%3Dondemand%26uc"
    );
    let response = HTTP
        .get(url)
        .timeout(std::time::Duration::from_secs(120))
        .send()
        .await
        .map_err(|_| "The Chrome Web Store could not be reached")?;
    if !response.status().is_success() || response.status() == reqwest::StatusCode::NO_CONTENT {
        return Err("The Chrome Web Store has no downloadable package for that ID".into());
    }
    let bytes = crate::http_security::bytes(response, MAX_PACKAGE_BYTES).await?;
    let _turn = state.install.lock().await;
    let root = root(&app)?;
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let staging = package::staging(&root)?;
        let result = package::unpack_crx(&bytes, &staging)
            .and_then(|()| package::inject_key(&bytes, &staging, &id))
            .and_then(|()| package::manifest(&staging))
            .and_then(|manifest| {
                handle
                    .state::<Extensions>()
                    .adopt(&root, &staging, &id, manifest)
            });
        let _ = std::fs::remove_dir_all(&staging);
        result
    })
    .await
    .map_err(|_| "Installation stopped unexpectedly")??;
    apply_to_open_services(&app);
    listing(&app)
}

#[tauri::command]
pub(crate) async fn install_extension_from_folder(
    app: AppHandle,
    webview: Webview,
    state: State<'_, Extensions>,
    path: PathBuf,
) -> Result<Listing, String> {
    require_shell(&webview)?;
    if !cfg!(windows) {
        return Err("Extensions are supported on Windows only".into());
    }
    let _turn = state.install.lock().await;
    let root = root(&app)?;
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if !path.is_absolute() {
            return Err("Choose an unpacked extension folder".into());
        }
        let folder = package::folder_id(&path);
        let staging = package::staging(&root)?;
        let result = package::copy_folder(&path, &staging)
            .and_then(|()| package::manifest(&staging))
            .and_then(|manifest| {
                handle
                    .state::<Extensions>()
                    .adopt(&root, &staging, &folder, manifest)
            });
        let _ = std::fs::remove_dir_all(&staging);
        result
    })
    .await
    .map_err(|_| "Installation stopped unexpectedly")??;
    apply_to_open_services(&app);
    listing(&app)
}

#[tauri::command]
pub(crate) fn set_extension_enabled(
    app: AppHandle,
    webview: Webview,
    id: String,
    enabled: bool,
) -> Result<Listing, String> {
    require_shell(&webview)?;
    app.state::<Extensions>()
        .set_enabled(&root(&app)?, &id, enabled)?;
    apply_to_open_services(&app);
    listing(&app)
}

#[tauri::command]
pub(crate) fn remove_extension(
    app: AppHandle,
    webview: Webview,
    id: String,
) -> Result<Listing, String> {
    require_shell(&webview)?;
    app.state::<Extensions>().remove(&root(&app)?, &id)?;
    apply_to_open_services(&app);
    listing(&app)
}

/// Open an extension's options or popup page using one service's profile,
/// which is where that service's copy of the extension keeps its data.
#[tauri::command]
pub(crate) async fn open_extension_page(
    app: AppHandle,
    webview: Webview,
    id: String,
    popup: bool,
    service_id: String,
) -> Result<(), String> {
    require_shell(&webview)?;
    let registry = app.state::<Extensions>().snapshot(&root(&app)?);
    let extension = registry
        .extensions
        .iter()
        .find(|e| e.id == id && e.enabled)
        .ok_or("Enable the extension first")?;
    let page = if popup {
        &extension.popup_page
    } else {
        &extension.options_page
    }
    .as_deref()
    .ok_or("This extension has no such page")?;
    let native_id = extension
        .native_id
        .as_deref()
        .ok_or("Open a service once so WebView2 can load the extension")?;
    #[cfg(windows)]
    {
        windows::open_page(&app, &service_id, &extension.name, native_id, page)
    }
    #[cfg(not(windows))]
    {
        let _ = (page, native_id, service_id);
        Err("Extensions are supported on Windows only".into())
    }
}

#[cfg(test)]
mod tests;
