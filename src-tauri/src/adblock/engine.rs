//! Pure filter-list matcher for the Adblock Plus syntax subset Tauridium supports.
//!
//! Network rules are indexed by one literal token each, so a request is compared
//! against a handful of candidates instead of every rule in a large list.

use std::collections::{HashMap, HashSet};

pub(crate) const SCRIPT: u16 = 1;
pub(crate) const IMAGE: u16 = 1 << 1;
pub(crate) const STYLESHEET: u16 = 1 << 2;
pub(crate) const XHR: u16 = 1 << 3;
pub(crate) const SUBDOCUMENT: u16 = 1 << 4;
pub(crate) const MEDIA: u16 = 1 << 5;
pub(crate) const FONT: u16 = 1 << 6;
pub(crate) const WEBSOCKET: u16 = 1 << 7;
pub(crate) const PING: u16 = 1 << 8;
pub(crate) const OTHER: u16 = 1 << 9;
pub(crate) const OBJECT: u16 = 1 << 10;
const ALL_TYPES: u16 = (1 << 11) - 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Anchor {
    #[default]
    None,
    Start,
    Domain,
}

#[derive(Debug)]
struct Rule {
    segments: Vec<Box<[u8]>>,
    anchor: Anchor,
    end_anchor: bool,
    types: u16,
    third_party: Option<bool>,
    include: Box<[String]>,
    exclude: Box<[String]>,
}

#[derive(Debug, Default)]
struct RuleSet {
    rules: Vec<Rule>,
    by_token: HashMap<Box<[u8]>, Vec<u32>>,
    untokenized: Vec<u32>,
}

#[derive(Debug)]
struct Cosmetic {
    exclude: Vec<String>,
    selector: String,
}

#[derive(Debug, Default)]
pub(crate) struct Engine {
    block: RuleSet,
    allow: RuleSet,
    /// `@@...$document`: nothing is filtered on matching pages.
    allow_pages: RuleSet,
    /// `@@...$elemhide`: no elements are hidden on matching pages.
    allow_cosmetics: RuleSet,
    generic_css: Vec<Cosmetic>,
    domain_css: HashMap<String, Vec<Cosmetic>>,
    css_exceptions: HashMap<String, Vec<String>>,
}

struct Request<'a> {
    url: &'a [u8],
    host: (usize, usize),
    kind: u16,
    third_party: bool,
    page_host: &'a str,
}

/// Byte range of the host inside an already lower-cased URL.
fn host_range(url: &str) -> Option<(usize, usize)> {
    let start = url.find("://")? + 3;
    let rest = &url[start..];
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let from = authority.rfind('@').map_or(0, |at| at + 1);
    let host = &authority[from..];
    let length = if host.starts_with('[') {
        host.find(']').map_or(host.len(), |end| end + 1)
    } else {
        host.find(':').unwrap_or(host.len())
    };
    Some((start + from, start + from + length))
}

fn host_of(url: &str) -> &str {
    host_range(url).map_or("", |(from, to)| url[from..to].trim_end_matches('.'))
}

/// `host` and every parent domain, most specific first.
fn domains(host: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(host).filter(|host| !host.is_empty()), |host| {
        host.split_once('.').map(|(_, parent)| parent)
    })
}

/// Approximate registrable domain. Covers the common two-label country suffixes
/// without bundling the public suffix list.
fn site(host: &str) -> &str {
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 3 || labels.last().is_some_and(|l| l.parse::<u8>().is_ok()) {
        return host;
    }
    let suffix = labels[labels.len() - 1];
    let second = labels[labels.len() - 2];
    let take = if suffix.len() == 2
        && matches!(second, "co" | "com" | "net" | "org" | "gov" | "ac" | "edu")
    {
        3
    } else {
        2
    };
    let skip: usize = labels[..labels.len() - take]
        .iter()
        .map(|label| label.len() + 1)
        .sum();
    &host[skip..]
}

fn is_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
}

fn is_separator(byte: u8) -> bool {
    !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'%'))
}

/// Match one wildcard-free segment at `from`, returning where it ends.
fn match_at(url: &[u8], from: usize, segment: &[u8]) -> Option<usize> {
    let mut at = from;
    for &expected in segment {
        match url.get(at) {
            Some(&actual) if expected == b'^' && is_separator(actual) => at += 1,
            Some(&actual) if expected == actual => at += 1,
            // A trailing separator also matches the end of the address.
            None if expected == b'^' => {}
            _ => return None,
        }
    }
    Some(at)
}

fn find(url: &[u8], from: usize, segment: &[u8]) -> Option<usize> {
    (from..=url.len()).find_map(|at| match_at(url, at, segment))
}

impl Rule {
    fn matches_url(&self, url: &[u8], host: (usize, usize)) -> bool {
        let Some((first, rest)) = self.segments.split_first() else {
            return true;
        };
        let to_end = |end: usize, last: bool| !last || !self.end_anchor || end == url.len();
        let after_first = |start: usize| {
            let mut at = match_at(url, start, first)?;
            if !to_end(at, rest.is_empty()) {
                return None;
            }
            for (index, segment) in rest.iter().enumerate() {
                if self.end_anchor && index + 1 == rest.len() {
                    (at..=url.len())
                        .find(|&from| match_at(url, from, segment) == Some(url.len()))?;
                    return Some(url.len());
                }
                at = find(url, at, segment)?;
            }
            Some(at)
        };
        match self.anchor {
            Anchor::Start => after_first(0).is_some(),
            Anchor::Domain => (host.0..host.1)
                .filter(|&at| at == host.0 || url[at - 1] == b'.')
                .any(|at| after_first(at).is_some()),
            Anchor::None => (0..=url.len()).any(|at| after_first(at).is_some()),
        }
    }

    fn applies(&self, request: &Request<'_>) -> bool {
        if self.types & request.kind == 0
            || self
                .third_party
                .is_some_and(|wanted| wanted != request.third_party)
        {
            return false;
        }
        let listed =
            |list: &[String]| domains(request.page_host).any(|d| list.iter().any(|x| x == d));
        (self.include.is_empty() || listed(&self.include))
            && !listed(&self.exclude)
            && self.matches_url(request.url, request.host)
    }

    /// A token is usable only when the rule guarantees it is a whole token of
    /// any matching URL, i.e. neither side can be extended by a wildcard.
    fn token(&self) -> Option<&[u8]> {
        let mut best: Option<&[u8]> = None;
        for (index, segment) in self.segments.iter().enumerate() {
            let mut start = 0;
            while start < segment.len() {
                if !is_token(segment[start]) {
                    start += 1;
                    continue;
                }
                let end = segment[start..]
                    .iter()
                    .position(|&b| !is_token(b))
                    .map_or(segment.len(), |n| start + n);
                let left = start > 0 || (index == 0 && self.anchor != Anchor::None);
                let right =
                    end < segment.len() || (index + 1 == self.segments.len() && self.end_anchor);
                let token = &segment[start..end];
                if left
                    && right
                    && token.len() >= 2
                    && !matches!(token, b"http" | b"https" | b"www" | b"com")
                    && best.is_none_or(|b| token.len() > b.len())
                {
                    best = Some(token);
                }
                start = end;
            }
        }
        best
    }
}

impl RuleSet {
    fn push(&mut self, rule: Rule) {
        let index = self.rules.len() as u32;
        match rule.token() {
            Some(token) => self.by_token.entry(token.into()).or_default().push(index),
            None => self.untokenized.push(index),
        }
        self.rules.push(rule);
    }

    fn matches(&self, request: &Request<'_>) -> bool {
        let applies = |index: &u32| self.rules[*index as usize].applies(request);
        self.untokenized.iter().any(applies)
            || request
                .url
                .split(|&b| !is_token(b))
                .filter_map(|token| self.by_token.get(token))
                .any(|bucket| bucket.iter().any(applies))
    }
}

struct Options {
    types: u16,
    third_party: Option<bool>,
    include: Vec<String>,
    exclude: Vec<String>,
    document: bool,
    elemhide: bool,
}

/// `None` when the rule uses anything unsupported: applying it without that
/// restriction could block far more than its author intended.
fn parse_options(text: &str) -> Option<Options> {
    let mut options = Options {
        types: 0,
        third_party: None,
        include: Vec::new(),
        exclude: Vec::new(),
        document: false,
        elemhide: false,
    };
    let mut removed = 0;
    let mut popup = false;
    for option in text.split(',') {
        let (negated, name) = match option.strip_prefix('~') {
            Some(name) => (true, name),
            None => (false, option),
        };
        let kind = match name {
            "script" => SCRIPT,
            "image" => IMAGE,
            "stylesheet" | "css" => STYLESHEET,
            "xmlhttprequest" | "xhr" => XHR,
            "subdocument" | "frame" => SUBDOCUMENT,
            "media" => MEDIA,
            "font" => FONT,
            "websocket" => WEBSOCKET,
            "ping" => PING,
            "other" => OTHER,
            "object" => OBJECT,
            _ => 0,
        };
        if kind != 0 {
            if negated {
                removed |= kind;
            } else {
                options.types |= kind;
            }
            continue;
        }
        match name {
            "third-party" | "3p" => options.third_party = Some(!negated),
            "first-party" | "1p" => options.third_party = Some(negated),
            "match-case" | "important" | "all" => {}
            "document" | "doc" if !negated => options.document = true,
            "elemhide" | "ehide" if !negated => options.elemhide = true,
            "popup" => popup = true,
            _ => {
                let list = name.strip_prefix("domain=")?;
                for domain in list.split('|') {
                    let (target, domain) = match domain.strip_prefix('~') {
                        Some(domain) => (&mut options.exclude, domain),
                        None => (&mut options.include, domain),
                    };
                    // Entity rules (`example.*`) are not supported.
                    if domain.is_empty() || domain.contains(['*', '/']) {
                        return None;
                    }
                    target.push(domain.to_owned());
                }
            }
        }
    }
    // A popup-only or document-only rule has no subresource meaning.
    let page_only = popup || options.document || options.elemhide;
    if options.types == 0 && (removed != 0 || !page_only) {
        options.types = ALL_TYPES & !removed;
    }
    Some(options)
}

pub(crate) fn safe_selector(selector: &str) -> bool {
    // A list must not be able to close our rule and write its own CSS.
    if selector.is_empty()
        || selector.starts_with(['@', '+', '^'])
        || selector.contains(['{', '}'])
        || selector.contains("/*")
        || [
            ":-abp-",
            ":has-text(",
            ":xpath(",
            ":style(",
            ":remove(",
            ":upward(",
        ]
        .iter()
        .any(|procedural| selector.contains(procedural))
    {
        return false;
    }
    let mut depth = 0i32;
    let mut quote = None;
    let mut escaped = false;
    for c in selector.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, c) {
            (_, '\\') => escaped = true,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0 && quote.is_none() && !escaped
}

impl Engine {
    pub(crate) fn compile<'a>(lists: impl IntoIterator<Item = &'a str>) -> Self {
        let mut engine = Self::default();
        for list in lists {
            for line in list.lines() {
                engine.add(line.trim());
            }
        }
        engine
    }

    pub(crate) fn rule_count(&self) -> usize {
        self.block.rules.len()
            + self.allow.rules.len()
            + self.generic_css.len()
            + self.domain_css.values().map(Vec::len).sum::<usize>()
    }

    fn add(&mut self, line: &str) {
        if line.is_empty() || line.starts_with(['!', '[']) {
            return;
        }
        // Extended and scriptlet cosmetic syntaxes are not supported.
        if ["#?#", "#$#", "##+js", "#@?#", "$$"]
            .iter()
            .any(|marker| line.contains(marker))
        {
            return;
        }
        if let Some((sites, selector)) = line.split_once("#@#") {
            for site in sites.split(',').filter(|s| !s.is_empty()) {
                self.css_exceptions
                    .entry(site.trim().to_ascii_lowercase())
                    .or_default()
                    .push(selector.trim().to_owned());
            }
            return;
        }
        if let Some((sites, selector)) = line.split_once("##") {
            self.add_cosmetic(sites, selector.trim());
            return;
        }
        self.add_network(line);
    }

    fn add_cosmetic(&mut self, sites: &str, selector: &str) {
        if !safe_selector(selector) {
            return;
        }
        let mut include = Vec::new();
        let mut exclude = Vec::new();
        for site in sites.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            match site.strip_prefix('~') {
                Some(site) => exclude.push(site.to_ascii_lowercase()),
                None => include.push(site.to_ascii_lowercase()),
            }
        }
        if include.is_empty() {
            self.generic_css.push(Cosmetic {
                exclude,
                selector: selector.to_owned(),
            });
            return;
        }
        for site in &include {
            self.domain_css
                .entry(site.clone())
                .or_default()
                .push(Cosmetic {
                    exclude: exclude.clone(),
                    selector: selector.to_owned(),
                });
        }
    }

    fn add_network(&mut self, line: &str) {
        let (exception, line) = match line.strip_prefix("@@") {
            Some(rest) => (true, rest),
            None => (false, line),
        };
        // Regular-expression rules are skipped: each one costs a full scan.
        if line.len() > 1 && line.starts_with('/') && line.ends_with('/') {
            return;
        }
        let (mut pattern, options) = match line.rsplit_once('$') {
            Some((pattern, options)) => (pattern, parse_options(options)),
            None => (line, parse_options("all")),
        };
        let Some(options) = options else {
            return;
        };
        let anchor = if let Some(rest) = pattern.strip_prefix("||") {
            pattern = rest;
            Anchor::Domain
        } else if let Some(rest) = pattern.strip_prefix('|') {
            pattern = rest;
            Anchor::Start
        } else {
            Anchor::None
        };
        let end_anchor = pattern.ends_with('|');
        pattern = pattern.strip_suffix('|').unwrap_or(pattern);
        let lower = pattern.to_ascii_lowercase();
        // `*` next to an anchor cancels that anchor.
        let anchor = if lower.starts_with('*') {
            Anchor::None
        } else {
            anchor
        };
        let end_anchor = end_anchor && !lower.ends_with('*');
        let segments: Vec<Box<[u8]>> = lower
            .split('*')
            .filter(|s| !s.is_empty())
            .map(|s| s.as_bytes().into())
            .collect();
        // Refuse rules so short or unrestricted that they would block everything.
        let literal: usize = segments.iter().map(|s| s.len()).sum();
        let restricted = !options.include.is_empty() || (exception && literal > 0);
        if literal < 3 && !restricted {
            return;
        }
        let rule = |types| Rule {
            segments: segments.clone(),
            anchor,
            end_anchor,
            types,
            third_party: options.third_party,
            include: options.include.clone().into_boxed_slice(),
            exclude: options.exclude.clone().into_boxed_slice(),
        };
        if exception {
            if options.document {
                self.allow_pages.push(rule(ALL_TYPES));
            }
            if options.elemhide {
                self.allow_cosmetics.push(rule(ALL_TYPES));
            }
            if options.types != 0 {
                self.allow.push(rule(options.types));
            }
        } else if options.types != 0 {
            self.block.push(rule(options.types));
        }
    }

    fn page_matches(rules: &RuleSet, page: &str) -> bool {
        let Some(host) = host_range(page) else {
            return false;
        };
        rules.matches(&Request {
            url: page.as_bytes(),
            host,
            kind: ALL_TYPES,
            third_party: false,
            page_host: host_of(page),
        })
    }

    /// `kind` is one resource type bit. Top-level documents must not be passed.
    pub(crate) fn should_block(&self, url: &str, page: &str, kind: u16) -> bool {
        let url = url.to_ascii_lowercase();
        let page = page.to_ascii_lowercase();
        let Some(host) = host_range(&url) else {
            return false;
        };
        let page_host = host_of(&page);
        let request = Request {
            url: url.as_bytes(),
            host,
            kind,
            third_party: !page_host.is_empty() && site(host_of(&url)) != site(page_host),
            page_host,
        };
        self.block.matches(&request)
            && !self.allow.matches(&request)
            && !Self::page_matches(&self.allow_pages, &page)
    }

    /// One CSS rule per line, so an invalid selector only disables itself.
    pub(crate) fn cosmetic_css(&self, page: &str) -> String {
        let page = page.to_ascii_lowercase();
        let host = host_of(&page);
        if host.is_empty()
            || Self::page_matches(&self.allow_pages, &page)
            || Self::page_matches(&self.allow_cosmetics, &page)
        {
            return String::new();
        }
        let excluded: HashSet<&str> = domains(host)
            .filter_map(|d| self.css_exceptions.get(d))
            .flatten()
            .map(String::as_str)
            .collect();
        let specific = domains(host)
            .filter_map(|d| self.domain_css.get(d))
            .flatten();
        let mut css = String::new();
        for rule in self.generic_css.iter().chain(specific) {
            if excluded.contains(rule.selector.as_str())
                || domains(host).any(|d| rule.exclude.iter().any(|x| x == d))
            {
                continue;
            }
            css.push_str(&rule.selector);
            css.push_str("{display:none!important}\n");
        }
        css
    }
}

#[cfg(test)]
mod tests;
