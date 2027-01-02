//! Page-level helpers injected into every service: Alt+click on a link opens it
//! in the default browser, and pressing Ctrl twice over an image magnifies it.
//! The page asks for the browser through a private navigation that only this
//! webview's nonce can make.

use tauri::Url;

pub(super) const SCHEME: &str = "tauridium-page";

pub(super) fn script(nonce: &str) -> String {
    include_str!("page_tools.js").replace("__NONCE__", nonce)
}

/// The web address a page asked to open outside the application, if the
/// request carries this webview's nonce and a plain web address.
pub(super) fn external_link(url: &Url, nonce: &str) -> Option<Url> {
    if url.scheme() != SCHEME || url.host_str() != Some(nonce) || url.path() != "/open-external" {
        return None;
    }
    let (_, target) = url.query_pairs().find(|(key, _)| key == "u")?;
    Url::parse(&target)
        .ok()
        .filter(|target| matches!(target.scheme(), "http" | "https") && target.host_str().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(url: &str) -> Option<String> {
        external_link(&Url::parse(url).unwrap(), "n0nce").map(String::from)
    }

    #[test]
    fn opens_only_web_addresses_asked_for_with_the_nonce() {
        let good = "tauridium-page://n0nce/open-external?u=https%3A%2F%2Fexample.com%2Fa%3Fb%3D1";
        assert_eq!(ask(good).as_deref(), Some("https://example.com/a?b=1"));
        assert!(ask("tauridium-page://other/open-external?u=https%3A%2F%2Fexample.com").is_none());
        assert!(
            ask("tauridium-page://n0nce/open-external?u=file%3A%2F%2F%2Fc%3A%2Fx.exe").is_none()
        );
        assert!(ask("tauridium-page://n0nce/open-external?u=javascript%3Aalert(1)").is_none());
        assert!(ask("tauridium-page://n0nce/else?u=https%3A%2F%2Fexample.com").is_none());
    }
}
