//! Windows shows a toast only for an application identity it knows. An
//! installer provides that through a Start menu shortcut, which a portable
//! copy, or an installed copy whose program file was replaced, may not have.
//! Registering the identity under HKEY_CURRENT_USER needs no shortcut and
//! always names the running program.

#[cfg_attr(not(windows), allow(dead_code))]
/// Registry key of a toast identity, below HKEY_CURRENT_USER.
pub(crate) fn key(identifier: &str) -> String {
    format!(r"Software\Classes\AppUserModelId\{identifier}")
}

#[cfg(windows)]
pub(crate) fn register(identifier: &str, display_name: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let wide =
        |value: &str| -> Vec<u16> { value.encode_utf16().chain(std::iter::once(0)).collect() };
    let (key, name, data) = (
        wide(&key(identifier)),
        wide("DisplayName"),
        wide(display_name),
    );
    // SAFETY: All strings are NUL terminated and outlive the call; the size is
    // in bytes and includes the terminator.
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
    if status == 0 {
        Ok(())
    } else {
        Err(format!(
            "Unable to register notifications (Windows error {status})"
        ))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn identity_lives_under_the_user_classes_key() {
        assert_eq!(
            super::key("dev.brani.tauridium"),
            r"Software\Classes\AppUserModelId\dev.brani.tauridium"
        );
    }
}
