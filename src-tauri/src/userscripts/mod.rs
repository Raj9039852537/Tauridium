//! Native userscript support.
//!
//! Chromium only lets an extension such as Violentmonkey inject userscripts after
//! the user enables "Allow User Scripts" for it, and WebView2 has no screen for
//! that switch. Tauridium therefore injects userscripts itself. `windows.rs`
//! registers them in service webviews and serves their `GM_*` requests.

// Only the Windows webview code injects scripts and serves their requests.
#![cfg_attr(not(windows), allow(dead_code))]

mod network;
#[cfg(test)]
mod tests;
#[cfg(windows)]
pub(crate) mod windows;

use crate::private_file;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Manager, Webview};

const MAX_SOURCE_BYTES: usize = 1024 * 1024;
const MAX_VALUE_BYTES: usize = 1024 * 1024;
pub(crate) const MESSAGE_PREFIX: &str = "tauridium-gm:";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Script {
    pub id: String,
    pub enabled: bool,
    pub source: String,
    /// `GM_setValue` storage, each value as JSON text.
    pub values: BTreeMap<String, String>,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Meta {
    pub name: String,
    pub version: String,
    pub run_at: String,
    /// Regular expressions, valid in both Rust and JavaScript.
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub connect: Vec<String>,
    pub warnings: Vec<String>,
}

fn glob(value: &str) -> String {
    regex::escape(value).replace(r"\*", ".*")
}

/// A Chrome match pattern such as `https://*.example.com/*`.
fn match_pattern(pattern: &str) -> Option<String> {
    if pattern == "<all_urls>" {
        return Some("^https?://".into());
    }
    let (scheme, rest) = pattern.split_once("://")?;
    let scheme = match scheme {
        "*" => "https?",
        "http" => "http",
        "https" => "https",
        _ => return None,
    };
    let (host, path) = rest.split_at(rest.find('/')?);
    let host = match host {
        "*" => "[^/]+".to_owned(),
        _ => match host.strip_prefix("*.") {
            Some(domain) => format!(r"(?:[^/]+\.)?{}", regex::escape(domain)),
            None => regex::escape(host),
        },
    };
    // A pattern without a port matches any port.
    Some(format!("^{scheme}://{host}(?::[0-9]+)?{}$", glob(path)))
}

fn include_pattern(value: &str) -> Option<String> {
    match value.strip_prefix('/').and_then(|v| v.strip_suffix('/')) {
        Some(expression) => Regex::new(expression).ok().map(|_| expression.to_owned()),
        None => Some(format!("^{}$", glob(value))),
    }
}

pub(crate) fn parse(source: &str) -> Result<Meta, String> {
    let mut meta = Meta {
        run_at: "document-idle".into(),
        ..Meta::default()
    };
    let mut inside = false;
    let mut closed = false;
    for line in source.lines() {
        let Some(comment) = line.trim().strip_prefix("//") else {
            continue;
        };
        let comment = comment.trim();
        if comment == "==UserScript==" {
            inside = true;
            continue;
        }
        if comment == "==/UserScript==" {
            closed = inside;
            break;
        }
        let Some(entry) = comment.strip_prefix('@').filter(|_| inside) else {
            continue;
        };
        let (key, value) = entry
            .split_once(char::is_whitespace)
            .map_or((entry, ""), |(key, value)| (key, value.trim()));
        let pattern = match key {
            "name" if meta.name.is_empty() => {
                meta.name = value.chars().take(120).collect();
                continue;
            }
            "version" => {
                meta.version = value.chars().take(40).collect();
                continue;
            }
            "run-at" => {
                if matches!(value, "document-start" | "document-end" | "document-idle") {
                    meta.run_at = value.into();
                }
                continue;
            }
            "connect" => {
                meta.connect.push(value.to_ascii_lowercase());
                continue;
            }
            "require" | "resource" => {
                meta.warnings
                    .push(format!("@{key} is not supported: {value}"));
                continue;
            }
            "match" => (&mut meta.include, match_pattern(value)),
            "include" => (&mut meta.include, include_pattern(value)),
            "exclude-match" => (&mut meta.exclude, match_pattern(value)),
            "exclude" => (&mut meta.exclude, include_pattern(value)),
            _ => continue,
        };
        match pattern {
            (list, Some(expression)) => list.push(expression),
            (_, None) => meta
                .warnings
                .push(format!("Unrecognised @{key} pattern: {value}")),
        }
    }
    if !closed {
        return Err("The script has no ==UserScript== header".into());
    }
    if meta.name.is_empty() {
        return Err("The script header has no @name".into());
    }
    if meta.include.is_empty() {
        return Err("The script header needs a @match or @include line".into());
    }
    Ok(meta)
}

impl Meta {
    pub(crate) fn matches(&self, url: &str) -> bool {
        let url = url.split('#').next().unwrap_or(url);
        let hit = |list: &[String]| {
            list.iter()
                .any(|p| Regex::new(p).is_ok_and(|expression| expression.is_match(url)))
        };
        hit(&self.include) && !hit(&self.exclude)
    }
}

/// The code registered in a webview for one script.
pub(crate) fn injection(script: &Script, meta: &Meta, token: &str, reply: &str) -> String {
    let config = serde_json::json!({
        "include": meta.include,
        "exclude": meta.exclude,
        "runAt": meta.run_at,
        "prefix": MESSAGE_PREFIX,
        "token": token,
        "reply": reply,
        "values": script.values,
        "info": {
            "scriptHandler": "Tauridium",
            "script": { "name": meta.name, "version": meta.version },
        },
    });
    // The script goes in last so its own text is never treated as a placeholder.
    include_str!("runtime.js")
        .replacen("__CONFIG__", &config.to_string(), 1)
        .replacen("/*__SOURCE__*/", &script.source, 1)
}

#[derive(Default)]
pub(crate) struct Userscripts {
    scripts: Mutex<Option<Vec<Script>>>,
    /// Secret per script for this run: proves a bridge message came from it.
    tokens: Mutex<HashMap<String, String>>,
}

fn random() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| error.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join("userscripts.json"))
        .map_err(|error| error.to_string())
}

fn load(path: &Path) -> Vec<Script> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

impl Userscripts {
    pub(crate) fn snapshot(&self, path: &Path) -> Vec<Script> {
        self.scripts
            .lock()
            .unwrap()
            .get_or_insert_with(|| load(path))
            .clone()
    }

    fn change(
        &self,
        path: &Path,
        edit: impl FnOnce(&mut Vec<Script>) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut slot = self.scripts.lock().unwrap();
        let mut next = slot.get_or_insert_with(|| load(path)).clone();
        edit(&mut next)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let bytes = serde_json::to_vec_pretty(&next).map_err(|error| error.to_string())?;
        private_file::write(path, &bytes)
            .map_err(|error| format!("Unable to save userscripts: {error}"))?;
        *slot = Some(next);
        Ok(())
    }

    /// Add a script, or replace the source of an existing one.
    pub(crate) fn put(&self, path: &Path, id: Option<&str>, source: String) -> Result<(), String> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err("The script is larger than 1 MB".into());
        }
        parse(&source)?;
        let fresh = random()?;
        self.change(path, |scripts| {
            match id {
                Some(id) => {
                    scripts
                        .iter_mut()
                        .find(|s| s.id == id)
                        .ok_or("That script is no longer installed")?
                        .source = source;
                }
                None => scripts.push(Script {
                    id: fresh,
                    enabled: true,
                    source,
                    values: BTreeMap::new(),
                }),
            }
            Ok(())
        })
    }

    pub(crate) fn token(&self, id: &str) -> Result<String, String> {
        let mut tokens = self.tokens.lock().unwrap();
        if let Some(token) = tokens.get(id) {
            return Ok(token.clone());
        }
        let token = random()?;
        tokens.insert(id.to_owned(), token.clone());
        Ok(token)
    }

    /// The enabled script that owns a bridge token, if it may run on `url`.
    pub(crate) fn authorise(&self, path: &Path, token: &str, url: &str) -> Option<(Script, Meta)> {
        let id = self
            .tokens
            .lock()
            .unwrap()
            .iter()
            .find(|(_, value)| value.as_str() == token)
            .map(|(id, _)| id.clone())?;
        let script = self
            .snapshot(path)
            .into_iter()
            .find(|s| s.id == id && s.enabled)?;
        let meta = parse(&script.source).ok()?;
        meta.matches(url).then_some((script, meta))
    }

    pub(crate) fn set_value(
        &self,
        path: &Path,
        id: &str,
        key: String,
        value: Option<String>,
    ) -> Result<(), String> {
        self.change(path, |scripts| {
            let script = scripts
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or("That script is no longer installed")?;
            match value {
                Some(value) => script.values.insert(key, value),
                None => script.values.remove(&key),
            };
            let size: usize = script.values.iter().map(|(k, v)| k.len() + v.len()).sum();
            if size > MAX_VALUE_BYTES {
                return Err("Userscript storage is limited to 1 MB".into());
            }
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
    source: String,
    warnings: Vec<String>,
}

#[derive(Serialize)]
pub(crate) struct Listing {
    supported: bool,
    items: Vec<Item>,
}

fn listing(app: &AppHandle) -> Result<Listing, String> {
    let scripts = app.state::<Userscripts>().snapshot(&file(app)?);
    Ok(Listing {
        supported: cfg!(windows),
        items: scripts
            .into_iter()
            .map(|script| {
                let meta = parse(&script.source).unwrap_or_default();
                Item {
                    id: script.id,
                    name: meta.name,
                    version: meta.version,
                    enabled: script.enabled,
                    source: script.source,
                    warnings: meta.warnings,
                }
            })
            .collect(),
    })
}

fn require_shell(webview: &Webview) -> Result<(), String> {
    (webview.label() == "main")
        .then_some(())
        .ok_or_else(|| "Only the application window may manage userscripts".into())
}

/// Re-register scripts in open services; a page reload then runs the new set.
pub(crate) fn refresh(app: &AppHandle) {
    #[cfg(windows)]
    windows::refresh(app);
    #[cfg(not(windows))]
    let _ = app;
}

#[tauri::command]
pub(crate) fn get_userscripts(app: AppHandle, webview: Webview) -> Result<Listing, String> {
    require_shell(&webview)?;
    listing(&app)
}

#[tauri::command]
pub(crate) fn save_userscript(
    app: AppHandle,
    webview: Webview,
    id: Option<String>,
    source: String,
) -> Result<Listing, String> {
    require_shell(&webview)?;
    app.state::<Userscripts>()
        .put(&file(&app)?, id.as_deref(), source)?;
    refresh(&app);
    listing(&app)
}

#[tauri::command]
pub(crate) fn import_userscript(
    app: AppHandle,
    webview: Webview,
    path: PathBuf,
) -> Result<Listing, String> {
    require_shell(&webview)?;
    let size = std::fs::metadata(&path)
        .map_err(|error| format!("Unable to read the script: {error}"))?
        .len();
    if size > MAX_SOURCE_BYTES as u64 {
        return Err("The script is larger than 1 MB".into());
    }
    let source = std::fs::read_to_string(&path)
        .map_err(|error| format!("Unable to read the script: {error}"))?;
    let source = source.trim_start_matches('\u{feff}').to_owned();
    app.state::<Userscripts>().put(&file(&app)?, None, source)?;
    refresh(&app);
    listing(&app)
}

#[tauri::command]
pub(crate) fn set_userscript_enabled(
    app: AppHandle,
    webview: Webview,
    id: String,
    enabled: bool,
) -> Result<Listing, String> {
    require_shell(&webview)?;
    app.state::<Userscripts>().change(&file(&app)?, |scripts| {
        scripts
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or("That script is no longer installed")?
            .enabled = enabled;
        Ok(())
    })?;
    refresh(&app);
    listing(&app)
}

#[tauri::command]
pub(crate) fn remove_userscript(
    app: AppHandle,
    webview: Webview,
    id: String,
) -> Result<Listing, String> {
    require_shell(&webview)?;
    app.state::<Userscripts>().change(&file(&app)?, |scripts| {
        scripts.retain(|s| s.id != id);
        Ok(())
    })?;
    refresh(&app);
    listing(&app)
}
