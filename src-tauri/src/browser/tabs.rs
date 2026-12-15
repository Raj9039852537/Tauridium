//! The browser page's tab list. Each tab is its own webview; this is the state
//! that survives restarts (addresses and titles, not page contents).

use serde::{Deserialize, Serialize};

const MAX_TABS: usize = 30;
const MAX_CLOSED: usize = 20;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub(crate) struct Tab {
    pub key: u32,
    /// Empty on a blank tab.
    pub url: String,
    pub title: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Tabs {
    pub tabs: Vec<Tab>,
    pub active: u32,
    next: u32,
    #[serde(skip)]
    closed: Vec<Tab>,
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            tabs: vec![Tab::default()],
            active: 0,
            next: 1,
            closed: Vec::new(),
        }
    }
}

impl Tabs {
    /// Repair a hand-edited or truncated file.
    pub(crate) fn repaired(mut self) -> Self {
        let mut seen = std::collections::HashSet::new();
        self.tabs.retain(|tab| seen.insert(tab.key));
        self.tabs.truncate(MAX_TABS);
        if self.tabs.is_empty() {
            return Self::default();
        }
        let highest = self.tabs.iter().map(|tab| tab.key).max().unwrap_or(0);
        self.next = self.next.max(highest.saturating_add(1));
        if !self.tabs.iter().any(|tab| tab.key == self.active) {
            self.active = self.tabs[0].key;
        }
        self
    }

    pub(crate) fn current(&self) -> Tab {
        self.tabs
            .iter()
            .find(|tab| tab.key == self.active)
            .cloned()
            .unwrap_or_default()
    }

    fn add(&mut self, url: String, title: String) -> Result<u32, String> {
        if self.tabs.len() >= MAX_TABS {
            return Err(format!("Up to {MAX_TABS} tabs can be open"));
        }
        let key = self.next;
        self.next += 1;
        let at = self
            .tabs
            .iter()
            .position(|tab| tab.key == self.active)
            .map_or(self.tabs.len(), |index| index + 1);
        self.tabs.insert(at, Tab { key, url, title });
        self.active = key;
        Ok(key)
    }

    /// Open `url` in a new tab, reusing the current one if it is blank.
    /// Returns true when the current tab was reused.
    pub(crate) fn open(&mut self, url: &str) -> Result<bool, String> {
        if !url.is_empty() {
            let active = self.active;
            if let Some(tab) = self
                .tabs
                .iter_mut()
                .find(|tab| tab.key == active && tab.url.is_empty())
            {
                tab.url = url.to_owned();
                return Ok(true);
            }
        }
        self.add(url.to_owned(), String::new())?;
        Ok(false)
    }

    pub(crate) fn select(&mut self, key: u32) -> bool {
        let found = self.tabs.iter().any(|tab| tab.key == key);
        if found {
            self.active = key;
        }
        found
    }

    /// Closing the last tab leaves a blank one.
    pub(crate) fn close(&mut self, key: u32) -> bool {
        let Some(index) = self.tabs.iter().position(|tab| tab.key == key) else {
            return false;
        };
        let tab = self.tabs.remove(index);
        if !tab.url.is_empty() {
            self.closed.push(tab);
            if self.closed.len() > MAX_CLOSED {
                self.closed.remove(0);
            }
        }
        if self.tabs.is_empty() {
            let key = self.next;
            self.next += 1;
            self.tabs.push(Tab {
                key,
                ..Tab::default()
            });
        }
        if self.active == key {
            self.active = self.tabs[index.min(self.tabs.len() - 1)].key;
        }
        true
    }

    pub(crate) fn reopen(&mut self) -> Result<bool, String> {
        let Some(tab) = self.closed.pop() else {
            return Ok(false);
        };
        self.add(tab.url, tab.title)?;
        Ok(true)
    }

    pub(crate) fn step(&mut self, by: isize) {
        let count = self.tabs.len() as isize;
        if let Some(index) = self.tabs.iter().position(|tab| tab.key == self.active) {
            let next = (index as isize + by).rem_euclid(count) as usize;
            self.active = self.tabs[next].key;
        }
    }

    /// Record a tab's address. True if it changed.
    pub(crate) fn visit(&mut self, key: u32, url: &str) -> bool {
        match self.tabs.iter_mut().find(|tab| tab.key == key) {
            Some(tab) if tab.url != url => {
                tab.url = url.to_owned();
                tab.title.clear();
                true
            }
            _ => false,
        }
    }

    pub(crate) fn retitle(&mut self, key: u32, title: &str) -> bool {
        let title: String = title.chars().take(200).collect();
        match self.tabs.iter_mut().find(|tab| tab.key == key) {
            Some(tab) if tab.title != title => {
                tab.title = title;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_closes_and_reopens() {
        let mut tabs = Tabs::default();
        assert!(tabs.open("https://a.test/").unwrap());
        assert!(!tabs.open("https://b.test/").unwrap());
        assert_eq!(tabs.tabs.len(), 2);
        let b = tabs.active;
        assert!(tabs.close(b));
        assert_eq!(tabs.current().url, "https://a.test/");
        assert!(tabs.reopen().unwrap());
        assert_eq!(tabs.current().url, "https://b.test/");
        assert_ne!(tabs.active, b, "a key is never reused");
        tabs.step(1);
        assert_eq!(tabs.current().url, "https://a.test/");
    }

    #[test]
    fn keeps_one_tab_and_a_limit() {
        let mut tabs = Tabs::default();
        assert!(tabs.close(0));
        assert_eq!(tabs.tabs.len(), 1);
        assert_eq!(tabs.current().url, "");
        for _ in 1..MAX_TABS {
            tabs.open("").unwrap();
        }
        assert!(tabs.open("").is_err());
    }

    #[test]
    fn repairs_a_broken_list() {
        let tabs: Tabs = serde_json::from_str(r#"{"tabs":[],"active":9}"#).unwrap();
        assert_eq!(tabs.repaired().tabs.len(), 1);
    }
}
