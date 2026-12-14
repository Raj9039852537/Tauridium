use super::{package::*, *};
use std::io::Write;

const ID: &str = "cjpalhdlnbpafiamejdnhcphjbkeiagm";

fn crx(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    let zip = zip.finish().unwrap().into_inner();
    let mut out = b"Cr24".to_vec();
    out.extend(3u32.to_le_bytes());
    out.extend(2u32.to_le_bytes());
    out.extend([0xaa, 0xbb]);
    out.extend(zip);
    out
}

const MANIFEST: &str = r#"{"manifest_version":3,"name":"__MSG_extName__","version":"1.2",
    "default_locale":"en","options_ui":{"page":"/options.html"},
    "action":{"default_popup":"popup.html"}}"#;

#[test]
fn store_links_and_ids_are_recognised() {
    let link = format!("https://chromewebstore.google.com/detail/ublock-origin/{ID}?hl=en");
    assert_eq!(store_id(&link).as_deref(), Some(ID));
    assert_eq!(store_id(&format!(" {ID} ")).as_deref(), Some(ID));
    assert_eq!(store_id(&format!("https://evil.test/{ID}")), None);
    assert_eq!(store_id("../../etc"), None);
    assert!(valid_folder(ID) && valid_folder("local-0a1b"));
    assert!(!valid_folder("..") && !valid_folder("local-../x"));
}

#[test]
fn packages_unpack_without_reserved_folders() {
    let root = tempfile::tempdir().unwrap();
    let out = staging(root.path()).unwrap();
    let bytes = crx(&[
        ("manifest.json", MANIFEST),
        ("_metadata/verified_contents.json", "{}"),
        (
            "_locales/en/messages.json",
            r#"{"extname":{"message":"Blocker"}}"#,
        ),
    ]);
    unpack_crx(&bytes, &out).unwrap();
    assert!(!out.join("_metadata").exists());
    assert_eq!(
        manifest(&out).unwrap(),
        Manifest {
            name: "Blocker".into(),
            version: "1.2".into(),
            options_page: Some("options.html".into()),
            popup_page: Some("popup.html".into()),
        }
    );
}

#[test]
fn traversal_and_non_packages_are_rejected() {
    let root = tempfile::tempdir().unwrap();
    let out = staging(root.path()).unwrap();
    assert!(unpack_crx(&crx(&[("../escape.js", "x")]), &out).is_err());
    assert!(!root.path().join("escape.js").exists());
    assert!(unpack_crx(b"PK\x03\x04", &out).is_err());
    assert!(unpack_crx(b"Cr24\x03\0\0\0\xff\xff\xff\xff", &out).is_err());
}

#[test]
fn registry_keeps_native_ids_across_updates_and_retires_removed_ones() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let state = Extensions::default();
    let install = |state: &Extensions| {
        let out = staging(root).unwrap();
        unpack_crx(&crx(&[("manifest.json", MANIFEST)]), &out).unwrap();
        let parsed = manifest(&out).unwrap();
        state.adopt(root, &out, ID, parsed).unwrap();
    };
    install(&state);
    state.loaded(root, ID, Ok("native".into()));
    state.set_enabled(root, ID, false).unwrap();
    install(&state);
    let saved = Extensions::default().snapshot(root);
    assert_eq!(saved.extensions.len(), 1);
    assert_eq!(saved.extensions[0].native_id.as_deref(), Some("native"));
    state.remove(root, ID).unwrap();
    assert!(!root.join(ID).exists());
    let saved = Extensions::default().snapshot(root);
    assert!(saved.extensions.is_empty());
    assert_eq!(saved.retired.get(ID).map(String::as_str), Some("native"));
    assert!(state.set_enabled(root, ID, true).is_err());
    // Reinstalling must not leave the new copy marked for removal.
    install(&state);
    let saved = state.snapshot(root);
    assert!(saved.retired.is_empty());
    assert_eq!(saved.extensions[0].native_id.as_deref(), Some("native"));
}

#[test]
fn commands_are_shell_only() {
    for command in [
        "get_extensions",
        "install_extension_from_store",
        "install_extension_from_folder",
        "set_extension_enabled",
        "remove_extension",
        "open_extension_page",
    ] {
        assert!(crate::ipc_security::command_allowed("main", command));
        assert!(!crate::ipc_security::command_allowed("svc-mail", command));
        assert!(!crate::ipc_security::command_allowed(
            "extension-page",
            command
        ));
    }
}

#[test]
fn the_package_key_fixes_the_identifier() {
    use sha2::{Digest, Sha256};
    let key = b"public key bytes";
    let id: String = Sha256::digest(key)[..16]
        .iter()
        .flat_map(|b| [b >> 4, b & 0x0f])
        .map(|n| char::from(b'a' + n))
        .collect();
    // CrxFileHeader { sha256_with_rsa(2) { public_key(1) } }
    let mut proof = vec![0x0a, key.len() as u8];
    proof.extend_from_slice(key);
    let mut header = vec![0x12, proof.len() as u8];
    header.extend(proof);
    let mut crx = b"Cr24".to_vec();
    crx.extend(3u32.to_le_bytes());
    crx.extend((header.len() as u32).to_le_bytes());
    crx.extend(header);
    crx.extend(b"PK");
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("manifest.json");
    std::fs::write(&manifest, r#"{"name":"a"}"#).unwrap();
    super::package::inject_key(&crx, dir.path(), &"a".repeat(32)).unwrap();
    assert!(!std::fs::read_to_string(&manifest).unwrap().contains("key"));
    super::package::inject_key(&crx, dir.path(), &id).unwrap();
    assert!(std::fs::read_to_string(&manifest)
        .unwrap()
        .contains("\"key\""));
}
