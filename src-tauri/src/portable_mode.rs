//! Windows portable mode: a `portable.txt` file next to the executable keeps
//! all application data in `<exe dir>\data`.
//!
//! `data\roaming` stands in for `%APPDATA%\<identifier>` and `data\local` for
//! `%LOCALAPPDATA%\<identifier>`. The first portable start copies both from the
//! installed application when they exist; the originals are left untouched.
#![cfg_attr(not(windows), allow(dead_code))]

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use tauri::utils::config::{AppDirectoriesOverride, AppDirectoryOverrides};

const MARKER: &str = "portable.txt";
/// Written once the first start has finished, so an interrupted copy is retried.
const READY: &str = ".ready";
/// Rebuildable or machine-specific folders that are not worth copying.
const SKIPPED: &[&str] = &["diagnostics", "logs", "Cache", "Code Cache", "GPUCache"];

fn data_directory_beside(executable_directory: &Path) -> Option<PathBuf> {
    executable_directory
        .join(MARKER)
        .is_file()
        .then(|| executable_directory.join("data"))
}

/// `<exe dir>\data` when portable mode is on.
pub(crate) fn data_directory() -> Option<&'static Path> {
    static DIRECTORY: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIRECTORY
        .get_or_init(|| {
            if !cfg!(windows) {
                return None;
            }
            let executable = std::env::current_exe().ok()?;
            data_directory_beside(executable.parent()?)
        })
        .as_deref()
}

/// Separates a portable copy's single-instance names from the installed
/// application and from portable copies in other folders.
pub(crate) fn instance_suffix() -> String {
    use sha2::{Digest, Sha256};
    let Some(directory) = data_directory() else {
        return String::new();
    };
    let digest = Sha256::digest(directory.to_string_lossy().to_lowercase().as_bytes());
    let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!(".portable-{hex}")
}

pub(crate) fn overrides(data: &Path) -> AppDirectoriesOverride {
    let roaming = data.join("roaming");
    let local = data.join("local");
    AppDirectoriesOverride::Directories(AppDirectoryOverrides {
        config: Some(roaming.clone()),
        data: Some(roaming),
        local_data: Some(local.clone()),
        cache: Some(local.clone()),
        log: Some(local.join("logs")),
    })
}

/// Copy a directory tree. Links and reparse points are never followed.
fn copy_tree(source: &Path, target: &Path) -> io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        let skipped = SKIPPED.iter().any(|name| entry.file_name() == *name);
        if kind.is_dir() && !skipped {
            copy_tree(&from, &to)?;
        } else if kind.is_file() {
            fs::copy(&from, &to).map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", from.display()))
            })?;
        }
    }
    Ok(())
}

/// Create the data folder, importing existing roaming and local data once.
fn prepare_in(
    data: &Path,
    roaming_source: Option<&Path>,
    local_source: Option<&Path>,
) -> Result<bool, String> {
    let ready = data.join(READY);
    if ready.is_file() {
        return Ok(false);
    }
    let fail = |error: io::Error| format!("Unable to set up {}: {error}", data.display());
    let mut imported = false;
    for (source, name) in [(roaming_source, "roaming"), (local_source, "local")] {
        let target = data.join(name);
        fs::create_dir_all(&target).map_err(fail)?;
        if let Some(source) = source.filter(|path| path.is_dir()) {
            copy_tree(source, &target).map_err(fail)?;
            imported = true;
        }
    }
    if imported {
        crate::extensions::forget_native_ids(&data.join("roaming").join("extensions"))?;
    }
    fs::write(ready, b"").map_err(fail)?;
    Ok(imported)
}

pub(crate) fn prepare(data: &Path, identifier: &str) -> Result<bool, String> {
    let source = |base: Option<PathBuf>| base.map(|dir| dir.join(identifier));
    prepare_in(
        data,
        source(dirs::data_dir()).as_deref(),
        source(dirs::data_local_dir()).as_deref(),
    )
}

/// The release build has no console, so a startup failure needs a dialog.
#[cfg(windows)]
pub(crate) fn show_error(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide = |value: &str| -> Vec<u16> { value.encode_utf16().chain([0]).collect() };
    let text = wide(&format!(
        "{message}\n\nClose any running Tauridium and check that the folder is writable."
    ));
    // SAFETY: Both strings are NUL terminated and outlive the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            wide("Tauridium portable mode").as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_file_turns_portable_mode_on() {
        let exe = tempfile::tempdir().unwrap();
        assert_eq!(data_directory_beside(exe.path()), None);
        fs::write(exe.path().join(MARKER), "").unwrap();
        assert_eq!(
            data_directory_beside(exe.path()),
            Some(exe.path().join("data"))
        );
    }

    #[test]
    fn first_start_copies_roaming_and_local_once() {
        let root = tempfile::tempdir().unwrap();
        let roaming = root.path().join("appdata");
        let local = root.path().join("localappdata");
        fs::create_dir_all(roaming.join("sessions/a/Cache")).unwrap();
        fs::write(roaming.join("sessions/a/Cache/blob"), "x").unwrap();
        fs::write(roaming.join("settings.json"), "old").unwrap();
        fs::create_dir_all(local.join("EBWebView")).unwrap();
        fs::write(local.join("EBWebView/state"), "s").unwrap();
        let data = root.path().join("data");

        assert!(prepare_in(&data, Some(&roaming), Some(&local)).unwrap());
        assert!(data.join("roaming/settings.json").is_file());
        assert!(data.join("local/EBWebView/state").is_file());
        assert!(!data.join("roaming/sessions/a/Cache").exists());
        assert!(roaming.join("settings.json").is_file());

        fs::write(data.join("roaming/settings.json"), "new").unwrap();
        assert!(!prepare_in(&data, Some(&roaming), Some(&local)).unwrap());
        assert_eq!(
            fs::read_to_string(data.join("roaming/settings.json")).unwrap(),
            "new"
        );
    }

    #[test]
    fn starts_empty_without_an_installation() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        assert!(!prepare_in(&data, Some(&root.path().join("none")), None).unwrap());
        assert!(data.join("roaming").is_dir() && data.join("local").is_dir());
    }
}
