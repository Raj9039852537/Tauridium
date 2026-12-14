//! Content blocking: persisted choices, filter-list cache and the live matcher.
//! Request interception is WebView2 only; see `windows.rs`.

#![cfg_attr(not(windows), allow(dead_code))]

pub(crate) mod engine;
#[cfg(windows)]
pub(crate) mod windows;

use crate::{http_security, private_file, HTTP};
use engine::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, RwLock,
    },
};
use tauri::{AppHandle, Manager, Webview};

const BUILTIN: &str = include_str!("builtin.txt");
const MAX_LIST_BYTES: usize = 12 * 1024 * 1024;
const MAX_CUSTOM_RULE_BYTES: usize = 256 * 1024;
const MAX_CUSTOM_LISTS: usize = 10;
const SOURCES: [(&str, &str); 2] = [
    ("easylist", "https://easylist.to/easylist/easylist.txt"),
    (
        "easyprivacy",
        "https://easylist.to/easylist/easyprivacy.txt",
    ),
];

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Config {
    pub enabled: bool,
    pub lists: Vec<String>,
    pub custom_list_urls: Vec<String>,
    pub custom_rules: String,
    pub disabled_services: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            lists: vec!["builtin".into()],
            custom_list_urls: Vec::new(),
            custom_rules: String::new(),
            disabled_services: Vec::new(),
        }
    }
}

impl Config {
    fn validated(mut self) -> Result<Self, String> {
        self.lists
            .retain(|id| id == "builtin" || SOURCES.iter().any(|(known, _)| known == id));
        self.lists.sort();
        self.lists.dedup();
        for url in &mut self.custom_list_urls {
            *url = url.trim().to_owned();
        }
        self.custom_list_urls.retain(|url| !url.is_empty());
        self.custom_list_urls.dedup();
        if self.custom_list_urls.len() > MAX_CUSTOM_LISTS {
            return Err(format!("At most {MAX_CUSTOM_LISTS} custom lists"));
        }
        if let Some(bad) = self.custom_list_urls.iter().find(|url| {
            !tauri::Url::parse(url)
                .is_ok_and(|url| url.scheme() == "https" && url.host_str().is_some())
        }) {
            return Err(format!("Filter list addresses must use https: {bad}"));
        }
        if self.custom_rules.len() > MAX_CUSTOM_RULE_BYTES {
            return Err("Custom rules are limited to 256 KiB".into());
        }
        Ok(self)
    }

    fn remote_lists(&self) -> impl Iterator<Item = &str> {
        SOURCES
            .iter()
            .filter(|(id, _)| self.lists.iter().any(|selected| selected == id))
            .map(|(_, url)| *url)
            .chain(self.custom_list_urls.iter().map(String::as_str))
    }
}

struct Live {
    config: Config,
    engine: Arc<Engine>,
}

#[derive(Default)]
pub(crate) struct Adblock {
    live: RwLock<Option<Live>>,
    blocked: AtomicU64,
    // Serializes downloads, compilation and config writes.
    update: tokio::sync::Mutex<()>,
}

impl Adblock {
    /// The matcher for one service, or `None` when blocking is off for it.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn engine_for(&self, service_id: &str) -> Option<Arc<Engine>> {
        let live = self.live.read().unwrap();
        let live = live.as_ref()?;
        (live.config.enabled
            && !live
                .config
                .disabled_services
                .iter()
                .any(|s| s == service_id))
        .then(|| Arc::clone(&live.engine))
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn count_blocked(&self) {
        self.blocked.fetch_add(1, Ordering::Relaxed);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    supported: bool,
    config: Config,
    rule_count: usize,
    blocked_this_session: u64,
    /// Selected lists that have no downloaded copy.
    missing_lists: Vec<String>,
    problems: Vec<String>,
}

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join("adblock"))
        .map_err(|error| error.to_string())
}

fn cache_path(root: &Path, url: &str) -> PathBuf {
    let digest = Sha256::digest(url.as_bytes());
    let name: String = digest[..12].iter().map(|b| format!("{b:02x}")).collect();
    root.join(format!("list-{name}.txt"))
}

fn read_config(root: &Path) -> Config {
    std::fs::read(root.join("config.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Config>(&bytes).ok())
        .and_then(|config| config.validated().ok())
        .unwrap_or_default()
}

/// Compile the selected lists from disk. Never touches the network.
fn build(root: &Path, config: &Config) -> (Engine, Vec<String>) {
    let mut texts = Vec::new();
    let mut missing = Vec::new();
    for url in config.remote_lists() {
        match std::fs::read_to_string(cache_path(root, url)) {
            Ok(text) => texts.push(text),
            Err(_) => missing.push(url.to_owned()),
        }
    }
    let builtin = config.lists.iter().any(|id| id == "builtin");
    let engine = Engine::compile(
        builtin
            .then_some(BUILTIN)
            .into_iter()
            .chain(texts.iter().map(String::as_str))
            .chain(std::iter::once(config.custom_rules.as_str())),
    );
    (engine, missing)
}

async fn download(url: &str) -> Result<String, String> {
    let response = HTTP
        .get(url)
        .header(reqwest::header::USER_AGENT, crate::API_UA)
        .send()
        .await
        .map_err(|_| "the server could not be reached".to_owned())?;
    if !response.status().is_success() {
        return Err(format!("the server answered {}", response.status()));
    }
    let text = http_security::text(response, MAX_LIST_BYTES).await?;
    if text.trim_start().starts_with('<') {
        return Err("the address returned a web page, not a filter list".into());
    }
    Ok(text)
}

/// Download what is needed, then swap in a freshly compiled matcher.
async fn apply(app: &AppHandle, config: Config, refresh: bool) -> Result<Status, String> {
    let root = root(app)?;
    std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let mut problems = Vec::new();
    for url in config.remote_lists() {
        let path = cache_path(&root, url);
        if !refresh && path.is_file() {
            continue;
        }
        let saved = match download(url).await {
            Ok(text) => {
                private_file::write(&path, text.as_bytes()).map_err(|error| error.to_string())
            }
            Err(error) => Err(error),
        };
        if let Err(error) = saved {
            problems.push(format!("{url}: {error}"));
        }
    }
    let compile_root = root.clone();
    let compile_config = config.clone();
    let (engine, missing) =
        tauri::async_runtime::spawn_blocking(move || build(&compile_root, &compile_config))
            .await
            .map_err(|_| "Unable to compile filter lists")?;
    let state = app.state::<Adblock>();
    *state.live.write().unwrap() = Some(Live {
        config,
        engine: Arc::new(engine),
    });
    Ok(status(app, missing, problems))
}

fn status(app: &AppHandle, missing_lists: Vec<String>, problems: Vec<String>) -> Status {
    let state = app.state::<Adblock>();
    let live = state.live.read().unwrap();
    let (config, rule_count) = live.as_ref().map_or_else(
        || (Config::default(), 0),
        |live| (live.config.clone(), live.engine.rule_count()),
    );
    Status {
        supported: cfg!(windows),
        config,
        rule_count,
        blocked_this_session: state.blocked.load(Ordering::Relaxed),
        missing_lists,
        problems,
    }
}

/// Load the saved choices at startup. The built-in rules are active at once;
/// downloaded lists follow when their compilation finishes.
pub(crate) fn start(app: &AppHandle) {
    let Ok(root) = root(app) else {
        return;
    };
    let config = read_config(&root);
    *app.state::<Adblock>().live.write().unwrap() = Some(Live {
        engine: Arc::new(Engine::compile([BUILTIN, config.custom_rules.as_str()])),
        config: config.clone(),
    });
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<Adblock>();
        let _turn = state.update.lock().await;
        // Re-read: a settings change may have won the race for the lock.
        let config = state
            .live
            .read()
            .unwrap()
            .as_ref()
            .map_or(config, |live| live.config.clone());
        if let Err(error) = apply(&app, config, false).await {
            eprintln!("Unable to load content blocking: {error}");
        }
    });
}

fn require_shell(webview: &Webview) -> Result<(), String> {
    (webview.label() == "main")
        .then_some(())
        .ok_or_else(|| "Only the application window may change content blocking".into())
}

#[tauri::command]
pub(crate) fn get_adblock(app: AppHandle, webview: Webview) -> Result<Status, String> {
    require_shell(&webview)?;
    let root = root(&app)?;
    let missing = app
        .state::<Adblock>()
        .live
        .read()
        .unwrap()
        .as_ref()
        .map(|live| {
            live.config
                .remote_lists()
                .filter(|url| !cache_path(&root, url).is_file())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Ok(status(&app, missing, Vec::new()))
}

#[tauri::command]
pub(crate) async fn set_adblock(
    app: AppHandle,
    webview: Webview,
    config: Config,
) -> Result<Status, String> {
    require_shell(&webview)?;
    let config = config.validated()?;
    let state = app.state::<Adblock>();
    let _turn = state.update.lock().await;
    let root = root(&app)?;
    std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec_pretty(&config).map_err(|error| error.to_string())?;
    private_file::write(&root.join("config.json"), &bytes)
        .map_err(|error| format!("Unable to save content blocking settings: {error}"))?;
    apply(&app, config, false).await
}

#[tauri::command]
pub(crate) async fn update_filter_lists(
    app: AppHandle,
    webview: Webview,
) -> Result<Status, String> {
    require_shell(&webview)?;
    let state = app.state::<Adblock>();
    let _turn = state.update.lock().await;
    let config = read_config(&root(&app)?);
    apply(&app, config, true).await
}

#[cfg(test)]
mod tests;
