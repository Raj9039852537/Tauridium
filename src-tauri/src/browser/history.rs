//! Addresses visited in browser tabs, for address-bar suggestions. Kept only on
//! this computer and only for the browser page, never for other services.

use serde::{Deserialize, Serialize};

const MAX_ENTRIES: usize = 5000;
const DAY: u64 = 86_400;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub(crate) struct Entry {
    pub url: String,
    pub title: String,
    pub visits: u32,
    /// Seconds since 1970.
    pub last: u64,
}

#[derive(Debug, Default)]
pub(crate) struct History(pub Vec<Entry>);

impl History {
    pub(crate) fn record(&mut self, url: &str, now: u64) {
        if url.len() > 4096 {
            return;
        }
        match self.0.iter_mut().find(|entry| entry.url == url) {
            Some(entry) => {
                entry.visits = entry.visits.saturating_add(1);
                entry.last = now;
            }
            None => {
                if self.0.len() >= MAX_ENTRIES {
                    if let Some(oldest) = (0..self.0.len()).min_by_key(|i| self.0[*i].last) {
                        self.0.swap_remove(oldest);
                    }
                }
                self.0.push(Entry {
                    url: url.to_owned(),
                    title: String::new(),
                    visits: 1,
                    last: now,
                });
            }
        }
    }

    pub(crate) fn retitle(&mut self, url: &str, title: &str) -> bool {
        let title: String = title.chars().take(200).collect();
        match self.0.iter_mut().find(|entry| entry.url == url) {
            Some(entry) if !title.is_empty() && entry.title != title => {
                entry.title = title;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn remove(&mut self, url: &str) {
        self.0.retain(|entry| entry.url != url);
    }

    /// With no text, the most recent pages. Otherwise pages containing every
    /// typed word, ranked by how well the site name matches, then by use.
    pub(crate) fn suggest(&self, text: &str, limit: usize, now: u64) -> Vec<Entry> {
        let text = text.trim().to_lowercase();
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut found: Vec<(u64, &Entry)> = self
            .0
            .iter()
            .filter_map(|entry| {
                if words.is_empty() {
                    return Some((entry.last, entry));
                }
                let url = entry.url.to_lowercase();
                let haystack = format!("{url} {}", entry.title.to_lowercase());
                if !words.iter().all(|word| haystack.contains(word)) {
                    return None;
                }
                let bare = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
                let bare = bare.strip_prefix("www.").unwrap_or(bare);
                let prefix = if bare.starts_with(words[0]) { 1000 } else { 0 };
                let age = now.saturating_sub(entry.last) / DAY;
                let recency = match age {
                    0 => 100,
                    1..=7 => 60,
                    8..=30 => 30,
                    _ => 0,
                };
                Some((
                    prefix + recency + u64::from(entry.visits.min(200)) * 3,
                    entry,
                ))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.last.cmp(&a.1.last)));
        found
            .into_iter()
            .take(limit)
            .map(|(_, entry)| entry.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_site_prefix_and_frequency() {
        let mut history = History::default();
        history.record("https://example.com/?q=git", 10);
        history.record("https://github.com/", 5);
        history.record("https://www.gitlab.com/", 1);
        history.record("https://www.gitlab.com/", 2);
        let urls: Vec<String> = history
            .suggest("git", 5, 100)
            .into_iter()
            .map(|e| e.url)
            .collect();
        assert_eq!(
            urls,
            [
                "https://www.gitlab.com/",
                "https://github.com/",
                "https://example.com/?q=git"
            ]
        );
        assert_eq!(
            history.suggest("", 1, 100)[0].url,
            "https://example.com/?q=git"
        );
        assert!(history.suggest("git nothing", 5, 100).is_empty());
    }

    #[test]
    fn searches_titles_removes_and_bounds() {
        let mut history = History::default();
        history.record("https://a.test/x", 1);
        assert!(history.retitle("https://a.test/x", "Release Notes"));
        assert_eq!(history.suggest("release", 5, 2).len(), 1);
        history.remove("https://a.test/x");
        assert!(history.0.is_empty());
        for n in 0..=MAX_ENTRIES {
            history.record(&format!("https://a.test/{n}"), n as u64);
        }
        assert_eq!(history.0.len(), MAX_ENTRIES);
        assert!(!history.0.iter().any(|e| e.url == "https://a.test/0"));
    }
}
