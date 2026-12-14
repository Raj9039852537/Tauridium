//! Turning a Web Store package or a local folder into a safe unpacked directory.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

const MAX_FILES: usize = 20_000;
const MAX_UNPACKED_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Manifest {
    pub name: String,
    pub version: String,
    pub options_page: Option<String>,
    pub popup_page: Option<String>,
}

fn is_store_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// A 32-letter identifier, alone or inside a Chrome Web Store link.
pub(crate) fn store_id(input: &str) -> Option<String> {
    let input = input.trim();
    if is_store_id(input) {
        return Some(input.to_owned());
    }
    let url = tauri::Url::parse(input).ok()?;
    if !matches!(
        url.host_str()?,
        "chromewebstore.google.com" | "chrome.google.com"
    ) {
        return None;
    }
    let found = url.path_segments()?.find(|part| is_store_id(part));
    found.map(str::to_owned)
}

pub(crate) fn valid_folder(id: &str) -> bool {
    is_store_id(id)
        || id
            .strip_prefix("local-")
            .is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Stable name for a folder install, so installing it again updates it.
pub(crate) fn folder_id(source: &Path) -> String {
    let digest = Sha256::digest(source.to_string_lossy().as_bytes());
    let hex: String = digest[..10].iter().map(|b| format!("{b:02x}")).collect();
    format!("local-{hex}")
}

pub(crate) fn staging(root: &Path) -> Result<PathBuf, String> {
    let staging = root.join(".staging");
    if staging.exists() {
        fs::remove_dir_all(&staging).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    Ok(staging)
}

/// Chromium refuses to load an unpacked extension that contains names starting
/// with `_` (Web Store packages ship `_metadata`), except `_locales`.
fn reserved(top_level: &str) -> bool {
    top_level.starts_with('_') && !matches!(top_level, "_locales")
}

/// The ZIP payload of a CRX3 package. The signature is not verified; the
/// package is only ever fetched from Google over HTTPS.
fn crx_payload(bytes: &[u8]) -> Result<&[u8], String> {
    if bytes.len() < 12 || &bytes[..4] != b"Cr24" || bytes[4..8] != 3u32.to_le_bytes() {
        return Err("The download is not a CRX3 extension package".into());
    }
    let header = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    12usize
        .checked_add(header)
        .and_then(|start| bytes.get(start..))
        .filter(|payload| !payload.is_empty())
        .ok_or_else(|| "The extension package is truncated".into())
}

fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.get(*at)?;
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Length-delimited fields of a protobuf message.
fn fields(bytes: &[u8]) -> Vec<(u64, &[u8])> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let Some(key) = varint(bytes, &mut at) else {
            break;
        };
        match key & 7 {
            0 => {
                if varint(bytes, &mut at).is_none() {
                    break;
                }
            }
            2 => {
                let Some(data) = varint(bytes, &mut at)
                    .and_then(|len| usize::try_from(len).ok())
                    .and_then(|len| bytes.get(at..at.checked_add(len)?))
                else {
                    break;
                };
                at += data.len();
                found.push((key >> 3, data));
            }
            _ => break,
        }
    }
    found
}

fn id_of_key(key: &[u8]) -> String {
    Sha256::digest(key)[..16]
        .iter()
        .flat_map(|b| [b >> 4, b & 0x0f])
        .map(|nibble| char::from(b'a' + nibble))
        .collect()
}

/// Write the package's public key into the manifest, so the unpacked copy keeps
/// its Web Store identifier wherever the folder lives.
pub(crate) fn inject_key(bytes: &[u8], dir: &Path, id: &str) -> Result<(), String> {
    let payload = crx_payload(bytes)?.len();
    let header = &bytes[12..bytes.len() - payload];
    let Some(key) = fields(header)
        .into_iter()
        .filter(|(field, _)| matches!(field, 2 | 3))
        .filter_map(|(_, proof)| fields(proof).into_iter().find(|(f, _)| *f == 1))
        .map(|(_, key)| key)
        .find(|key| id_of_key(key) == id)
    else {
        return Ok(());
    };
    let path = dir.join("manifest.json");
    let Some(mut manifest) = json(&path) else {
        return Ok(());
    };
    let Some(object) = manifest.as_object_mut() else {
        return Ok(());
    };
    object.entry("key").or_insert_with(|| {
        use base64::Engine as _;
        Value::String(base64::engine::general_purpose::STANDARD.encode(key))
    });
    let text = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

pub(crate) fn unpack_crx(bytes: &[u8], target: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(crx_payload(bytes)?))
        .map_err(|e| format!("The extension archive is damaged: {e}"))?;
    if archive.len() > MAX_FILES {
        return Err("The extension has too many files".into());
    }
    let mut remaining = MAX_UNPACKED_BYTES;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|e| e.to_string())?;
        // Rejects absolute paths and `..`.
        let Some(relative) = entry.enclosed_name() else {
            return Err("The extension archive contains an unsafe path".into());
        };
        let top = relative.components().next();
        if top.is_some_and(|c| reserved(&c.as_os_str().to_string_lossy())) {
            continue;
        }
        let out = target.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut file = fs::File::create(&out).map_err(|e| e.to_string())?;
        let copied =
            std::io::copy(&mut entry.take(remaining + 1), &mut file).map_err(|e| e.to_string())?;
        remaining = remaining
            .checked_sub(copied)
            .ok_or("The extension is too large")?;
    }
    Ok(())
}

pub(crate) fn copy_folder(source: &Path, target: &Path) -> Result<(), String> {
    if !source.join("manifest.json").is_file() {
        return Err("That folder has no manifest.json".into());
    }
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        for entry in fs::read_dir(source.join(&relative)).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            if relative.as_os_str().is_empty() && reserved(&name.to_string_lossy()) {
                continue;
            }
            let child = relative.join(&name);
            // Does not follow links, so a link cannot pull in other files.
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                fs::create_dir_all(target.join(&child)).map_err(|e| e.to_string())?;
                pending.push(child);
            } else if kind.is_file() {
                files += 1;
                bytes += entry.metadata().map_err(|e| e.to_string())?.len();
                if files > MAX_FILES || bytes > MAX_UNPACKED_BYTES {
                    return Err("The extension folder is too large".into());
                }
                fs::copy(entry.path(), target.join(&child)).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

fn json(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// A page path inside the extension, without traversal or another origin.
fn page(value: Option<&Value>) -> Option<String> {
    let page = value?.as_str()?.trim_start_matches('/');
    let plain = !page.is_empty()
        && !page.contains(['\\', ':'])
        && !page.split(['/', '?', '#']).any(|part| part == "..");
    plain.then(|| page.to_owned())
}

pub(crate) fn manifest(dir: &Path) -> Result<Manifest, String> {
    let manifest =
        json(&dir.join("manifest.json")).ok_or("manifest.json is missing or is not valid JSON")?;
    if !matches!(manifest["manifest_version"].as_u64(), Some(2 | 3)) {
        return Err("Only manifest versions 2 and 3 are supported".into());
    }
    let messages = manifest["default_locale"]
        .as_str()
        .into_iter()
        .chain(["en", "en_US"])
        .filter(|locale| {
            locale
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
        .find_map(|locale| json(&dir.join("_locales").join(locale).join("messages.json")));
    let name = manifest["name"].as_str().unwrap_or("Extension");
    let name = name
        .strip_prefix("__MSG_")
        .and_then(|rest| rest.strip_suffix("__"))
        .and_then(|key| {
            // Message keys are case-insensitive.
            messages
                .as_ref()?
                .as_object()?
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))?
                .1["message"]
                .as_str()
        })
        .unwrap_or(name);
    Ok(Manifest {
        name: name.chars().take(120).collect(),
        version: manifest["version"].as_str().unwrap_or("").to_owned(),
        options_page: page(manifest["options_ui"].get("page"))
            .or_else(|| page(manifest.get("options_page"))),
        popup_page: page(manifest["action"].get("default_popup"))
            .or_else(|| page(manifest["browser_action"].get("default_popup"))),
    })
}
