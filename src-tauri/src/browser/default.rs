//! Offering Tauridium to Windows as a web browser. Windows lets only the user
//! choose the default, so this registers the app and opens that Settings page.
//! Everything is written below HKEY_CURRENT_USER.

/// Name under `Software\Clients\StartMenuInternet` and in Default apps.
pub(crate) const APP_NAME: &str = "Tauridium";
const PROG_ID: &str = "TauridiumURL";

/// `(subkey, value name, data)`. An empty value name is the key's default.
/// The command ends options with `--`, so a crafted link cannot pass flags.
pub(crate) fn entries(executable: &str) -> Vec<(String, String, String)> {
    let command = format!("\"{executable}\" -- \"%1\"");
    let icon = format!("{executable},0");
    let client = format!(r"Software\Clients\StartMenuInternet\{APP_NAME}");
    let capabilities = format!(r"{client}\Capabilities");
    let class = format!(r"Software\Classes\{PROG_ID}");
    let entry = |key: &str, name: &str, data: &str| (key.into(), name.into(), data.into());
    vec![
        entry(&class, "", "Tauridium web link"),
        entry(&class, "URL Protocol", ""),
        entry(&format!(r"{class}\DefaultIcon"), "", &icon),
        entry(&format!(r"{class}\shell\open\command"), "", &command),
        entry(&client, "", APP_NAME),
        entry(&format!(r"{client}\DefaultIcon"), "", &icon),
        entry(
            &format!(r"{client}\shell\open\command"),
            "",
            &format!("\"{executable}\""),
        ),
        entry(&capabilities, "ApplicationName", APP_NAME),
        entry(
            &capabilities,
            "ApplicationDescription",
            "Services and web browsing",
        ),
        entry(&format!(r"{capabilities}\URLAssociations"), "http", PROG_ID),
        entry(
            &format!(r"{capabilities}\URLAssociations"),
            "https",
            PROG_ID,
        ),
        entry(r"Software\RegisteredApplications", APP_NAME, &capabilities),
    ]
}

#[cfg(windows)]
mod registry {
    use super::{entries, APP_NAME, PROG_ID};
    use windows_sys::Win32::System::Registry::{
        RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER,
        REG_SZ, RRF_RT_REG_SZ,
    };

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn executable() -> Result<String, String> {
        std::env::current_exe()
            .map_err(|error| format!("Unable to find Tauridium's program file: {error}"))?
            .into_os_string()
            .into_string()
            .map_err(|_| "Tauridium's folder name cannot be stored in the registry".into())
    }

    pub(crate) fn register() -> Result<(), String> {
        for (key, name, data) in entries(&executable()?) {
            let (key, name, data) = (wide(&key), wide(&name), wide(&data));
            // SAFETY: All strings are NUL terminated and outlive the call; the
            // size is in bytes and includes the terminator.
            let status = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    REG_SZ,
                    data.as_ptr().cast(),
                    (data.len() * 2) as u32,
                )
            };
            if status != 0 {
                return Err(format!(
                    "Unable to register Tauridium (Windows error {status})"
                ));
            }
        }
        Ok(())
    }

    /// Whether the registration points at this copy of the program.
    pub(crate) fn registered() -> bool {
        let Ok(executable) = executable() else {
            return false;
        };
        let key = wide(&format!(r"Software\Classes\{PROG_ID}\shell\open\command"));
        let mut buffer = [0u16; 2048];
        let mut bytes = std::mem::size_of_val(&buffer) as u32;
        // SAFETY: The buffer is writable for `bytes` bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        status == 0
            && String::from_utf16_lossy(&buffer[..(bytes as usize / 2).saturating_sub(1)])
                .starts_with(&format!("\"{executable}\""))
    }

    pub(crate) fn unregister() -> Result<(), String> {
        for key in [
            format!(r"Software\Classes\{PROG_ID}"),
            format!(r"Software\Clients\StartMenuInternet\{APP_NAME}"),
        ] {
            let key = wide(&key);
            // SAFETY: NUL-terminated subkey below a predefined root.
            let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
            // 2: already absent.
            if status != 0 && status != 2 {
                return Err(format!(
                    "Unable to remove the registration (Windows error {status})"
                ));
            }
        }
        let (key, name) = (wide(r"Software\RegisteredApplications"), wide(APP_NAME));
        // SAFETY: NUL-terminated strings below a predefined root.
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        if status != 0 && status != 2 {
            return Err(format!(
                "Unable to remove the registration (Windows error {status})"
            ));
        }
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) use registry::{register, registered, unregister};

#[cfg(test)]
mod tests {
    #[test]
    fn links_are_passed_after_the_option_terminator() {
        let entries = super::entries(r"C:\Apps\My Tauridium\tauridium.exe");
        let command = &entries
            .iter()
            .find(|(key, _, _)| key.ends_with(r"TauridiumURL\shell\open\command"))
            .unwrap()
            .2;
        assert_eq!(command, r#""C:\Apps\My Tauridium\tauridium.exe" -- "%1""#);
        assert!(entries
            .iter()
            .any(|(_, name, data)| name == "https" && data == "TauridiumURL"));
    }
}
