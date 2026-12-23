//! Native ad, tracker, and telemetry blocking engine for Qwikr.
//!
//! Evaluates outgoing requests before network fetch so ads and tracking scripts
//! never download, parse, or allocate memory inside renderer processes.

use std::collections::HashSet;

/// Resource category for a network request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Document,
    Script,
    Image,
    Stylesheet,
    XmlHttpRequest,
    Subdocument,
    Font,
    Other,
}

/// Decision returned after evaluating a request against loaded filter rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterVerdict {
    /// Allow the request to proceed.
    Allow,
    /// Block the request and report the matching rule.
    Block { rule: String },
}

impl FilterVerdict {
    /// Returns `true` when the request should be blocked.
    pub fn is_blocked(&self) -> bool {
        matches!(self, Self::Block { .. })
    }
}

/// Fast pure-Rust filter engine supporting EasyList-style domain blocks (`||host^`),
/// exception allowlists (`@@||host^`), and URL substring patterns.
#[derive(Debug, Default)]
pub struct AdblockEngine {
    blocked_domains: HashSet<String>,
    allowed_domains: HashSet<String>,
    blocked_substrings: Vec<String>,
    blocked_count: u64,
    allowed_count: u64,
}

impl AdblockEngine {
    /// Creates an empty adblock engine with no rules loaded.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an engine preloaded with a baseline set of ad, analytics, and telemetry domains.
    pub fn with_default_rules() -> Self {
        let mut engine = Self::new();
        engine.add_rules(DEFAULT_PRIVACY_RULES.iter().copied());
        engine
    }

    /// Parses and adds EasyList-compatible rules to the engine.
    pub fn add_rules<'a>(&mut self, rules: impl IntoIterator<Item = &'a str>) {
        for raw in rules {
            let rule = raw.trim();
            if rule.is_empty() || rule.starts_with('!') || rule.starts_with('[') {
                continue;
            }

            if let Some(rest) = rule.strip_prefix("@@||") {
                if let Some(host) = extract_domain_token(rest) {
                    self.allowed_domains.insert(host);
                }
                continue;
            }

            if let Some(rest) = rule.strip_prefix("||") {
                if let Some(host) = extract_domain_token(rest) {
                    self.blocked_domains.insert(host);
                    continue;
                }
            }

            self.blocked_substrings.push(rule.to_ascii_lowercase());
        }
    }

    /// Evaluates an outgoing network request URL against the loaded ruleset.
    pub fn check_request(
        &mut self,
        url: &str,
        _initiator_url: Option<&str>,
        _kind: ResourceKind,
    ) -> FilterVerdict {
        let normalized = url.trim().to_ascii_lowercase();
        if let Some(host) = extract_url_host(&normalized) {
            if self.matches_domain_set(&self.allowed_domains, host) {
                self.allowed_count += 1;
                return FilterVerdict::Allow;
            }
            if let Some(matched) = self.find_matching_domain(&self.blocked_domains, host) {
                self.blocked_count += 1;
                return FilterVerdict::Block {
                    rule: format!("||{matched}^"),
                };
            }
        }

        for pattern in &self.blocked_substrings {
            if normalized.contains(pattern) {
                self.blocked_count += 1;
                return FilterVerdict::Block {
                    rule: pattern.clone(),
                };
            }
        }

        self.allowed_count += 1;
        FilterVerdict::Allow
    }

    /// Total number of requests blocked since startup.
    pub fn blocked_count(&self) -> u64 {
        self.blocked_count
    }

    /// Total number of requests allowed since startup.
    pub fn allowed_count(&self) -> u64 {
        self.allowed_count
    }

    /// Number of distinct blocked domain rules loaded.
    pub fn domain_rule_count(&self) -> usize {
        self.blocked_domains.len()
    }

    fn matches_domain_set(&self, set: &HashSet<String>, host: &str) -> bool {
        self.find_matching_domain(set, host).is_some()
    }

    fn find_matching_domain(&self, set: &HashSet<String>, host: &str) -> Option<String> {
        let mut current = host;
        loop {
            if set.contains(current) {
                return Some(current.to_string());
            }
            match current.split_once('.') {
                Some((_, parent)) if !parent.is_empty() => current = parent,
                _ => return None,
            }
        }
    }
}

fn extract_domain_token(input: &str) -> Option<String> {
    let trimmed = input
        .split(['^', '/', '?', '$'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if trimmed.is_empty() || !trimmed.contains('.') {
        None
    } else {
        Some(trimmed)
    }
}

fn extract_url_host(url: &str) -> Option<&str> {
    let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let authority = after_scheme.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if host_port.starts_with('[') {
        host_port
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

const DEFAULT_PRIVACY_RULES: &[&str] = &[
    "! Qwikr baseline privacy & ad-blocking filter rules",
    "||doubleclick.net^",
    "||googlesyndication.com^",
    "||googleadservices.com^",
    "||google-analytics.com^",
    "||googletagmanager.com^",
    "||adservice.google.com^",
    "||connect.facebook.net^",
    "||pixel.facebook.com^",
    "||ads.tiktok.com^",
    "||analytics.tiktok.com^",
    "||bat.bing.com^",
    "||ads.linkedin.com^",
    "||scorecardresearch.com^",
    "||quantserve.com^",
    "||taboola.com^",
    "||outbrain.com^",
    "||criteo.com^",
    "||pubmatic.com^",
    "||rubiconproject.com^",
    "||openx.net^",
    "||hotjar.com^",
    "||mixpanel.com^",
    "||segment.io^",
    "||sentry.io^",
    "/pagead/js/",
    "-advertisement-icon.",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_default_ad_domains_and_subdomains() {
        let mut engine = AdblockEngine::with_default_rules();
        let verdict = engine.check_request(
            "https://stats.g.doubleclick.net/r/collect?v=2",
            Some("https://example.com/"),
            ResourceKind::XmlHttpRequest,
        );
        assert!(verdict.is_blocked());
        assert_eq!(engine.blocked_count(), 1);
    }

    #[test]
    fn allows_normal_first_party_requests() {
        let mut engine = AdblockEngine::with_default_rules();
        let verdict = engine.check_request(
            "https://www.rust-lang.org/static/styles/app.css",
            Some("https://www.rust-lang.org/"),
            ResourceKind::Stylesheet,
        );
        assert_eq!(verdict, FilterVerdict::Allow);
        assert_eq!(engine.allowed_count(), 1);
    }

    #[test]
    fn allowlist_overrides_block_rule() {
        let mut engine = AdblockEngine::new();
        engine.add_rules(["||example-ads.net^", "@@||cdn.example-ads.net^"]);
        let blocked = engine.check_request(
            "https://track.example-ads.net/p.js",
            None,
            ResourceKind::Script,
        );
        let allowed = engine.check_request(
            "https://cdn.example-ads.net/logo.png",
            None,
            ResourceKind::Image,
        );
        assert!(blocked.is_blocked());
        assert_eq!(allowed, FilterVerdict::Allow);
    }

    #[test]
    fn matches_substring_rules() {
        let mut engine = AdblockEngine::with_default_rules();
        let verdict = engine.check_request(
            "https://news.example.org/assets/banner-advertisement-icon.png",
            Some("https://news.example.org/"),
            ResourceKind::Image,
        );
        assert!(verdict.is_blocked());
    }
}
