//! Elements the user hid with the picker, stored per site.

use super::engine::safe_selector;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

const MAX_PER_HOST: usize = 200;
const MAX_SELECTOR: usize = 1024;
const MAX_TEXT: usize = 600;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Element {
    pub selector: String,
    #[serde(default)]
    pub label: String,
    /// Fingerprint of the picked element, so a positional selector cannot hide
    /// something else after the page changes.
    #[serde(default)]
    pub print: String,
}

pub(crate) type Sites = BTreeMap<String, Vec<Element>>;

pub(crate) fn load(root: &Path) -> Sites {
    std::fs::read(root.join("hidden.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub(crate) fn save(root: &Path, sites: &Sites) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec_pretty(sites).map_err(|error| error.to_string())?;
    crate::private_file::write(&root.join("hidden.json"), &bytes)
        .map_err(|error| format!("Unable to save hidden elements: {error}"))
}

/// Add one element. Everything here comes from a web page, so it is bounded.
pub(crate) fn add(sites: &mut Sites, host: &str, mut element: Element) -> bool {
    if element.selector.len() > MAX_SELECTOR || !safe_selector(&element.selector) {
        return false;
    }
    element.label = element.label.chars().take(120).collect();
    element.print = element.print.chars().take(MAX_TEXT).collect();
    let list = sites.entry(host.to_owned()).or_default();
    if list.len() >= MAX_PER_HOST || list.iter().any(|e| e.selector == element.selector) {
        return false;
    }
    list.push(element);
    true
}

fn rule(element: &Element) -> String {
    const BOOST: &str = ":not(#office-veiled):not(#office-veiled):not(#office-veiled)";
    if !safe_selector(&element.selector) {
        return String::new();
    }
    if element.print.is_empty() {
        return format!(
            ":is({}){BOOST} {{ display: none !important; }}",
            element.selector
        );
    }
    let digest = Sha256::digest(format!("{}\n{}", element.selector, element.print).as_bytes());
    let key: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
    let guard = serde_json::json!({ "k": key, "s": element.selector, "p": element.print, "f": "" })
        .to_string()
        // Page text must not be able to close the CSS comment.
        .replace('/', "\\/");
    format!("/*office-guard {guard}*/\n:is([data-office-veiled~=\"{key}\"]){BOOST} {{ display: none !important; }}")
}

pub(crate) fn css(sites: &Sites, host: &str) -> String {
    sites
        .get(host)
        .map(|list| list.iter().map(rule).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(selector: &str, print: &str) -> Element {
        Element {
            selector: selector.into(),
            label: "x".into(),
            print: print.into(),
        }
    }

    #[test]
    fn page_supplied_values_are_confined() {
        let mut sites = Sites::new();
        assert!(!add(&mut sites, "a.com", element("a{}body", "")));
        assert!(add(&mut sites, "a.com", element(".ad", "")));
        assert!(!add(&mut sites, "a.com", element(".ad", "")));
        assert!(add(&mut sites, "a.com", element("#b", "div\n\n*/ body{}")));
        let css = css(&sites, "a.com");
        assert_eq!(css.matches("*/").count(), 1);
        assert!(css.contains(":is(.ad)"));
        assert!(super::css(&sites, "b.com").is_empty());
    }
}
