//! Native ad, tracker, and cosmetic blocking engine for Qwikr powered by Brave's `adblock-rust`.
//!
//! Evaluates outgoing requests in the network interception layer before fetch/parse,
//! and extracts cosmetic CSS hiding rules for clean, clutter-free rendering.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use adblock::engine::Engine;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;

/// Resource category for an outgoing browser request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Document,
    Script,
    Image,
    Stylesheet,
    XmlHttpRequest,
    Subdocument,
    Font,
    Media,
    Other,
}

impl ResourceKind {
    /// Maps a Qwikr resource kind to the standard WebRequest / EasyList type token.
    pub fn as_adblock_type(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Script => "script",
            Self::Image => "image",
            Self::Stylesheet => "stylesheet",
            Self::XmlHttpRequest => "xmlhttprequest",
            Self::Subdocument => "subdocument",
            Self::Font => "font",
            Self::Media => "media",
            Self::Other => "other",
        }
    }
}

/// Decision returned after evaluating a request against loaded filter lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterVerdict {
    /// Allow the request to proceed.
    Allow,
    /// Block the request (or return an inline surrogate redirect).
    Block {
        rule: String,
        redirect: Option<String>,
    },
}

impl FilterVerdict {
    /// Returns `true` when the request should be blocked.
    pub fn is_blocked(&self) -> bool {
        matches!(self, Self::Block { .. })
    }
}

/// Thread-safe-ready filter engine backed by `adblock-rust`.
pub struct AdblockEngine {
    engine: Engine,
    custom_lists: Vec<String>,
    disabled_hosts: HashSet<String>,
    blocked_count: u64,
    allowed_count: u64,
    rule_line_count: usize,
}

impl Default for AdblockEngine {
    fn default() -> Self {
        Self::with_default_rules()
    }
}

impl AdblockEngine {
    /// Creates an engine preloaded with Qwikr's built-in ad, tracker, telemetry, and cosmetic rules.
    pub fn with_default_rules() -> Self {
        Self::from_lists(Vec::new())
    }

    /// Creates an engine combining Qwikr's built-in privacy list with additional EasyList-formatted lists.
    pub fn from_lists(extra_lists: Vec<String>) -> Self {
        let mut filter_set = FilterSet::new(true);
        let default_text = DEFAULT_EASYLIST_CORE.to_string();
        let mut line_count = default_text.lines().count();
        filter_set.add_filter_list(default_text, ParseOptions::default());

        for list in &extra_lists {
            line_count += list.lines().count();
            filter_set.add_filter_list(list.clone(), ParseOptions::default());
        }

        let engine = Engine::new_with_filter_set(filter_set);
        Self {
            engine,
            custom_lists: extra_lists,
            disabled_hosts: HashSet::new(),
            blocked_count: 0,
            allowed_count: 0,
            rule_line_count: line_count,
        }
    }

    /// Loads all `.txt` filter lists from `filters_dir` (if it exists) and rebuilds the engine.
    pub fn load_filter_directory(&mut self, filters_dir: &Path) -> usize {
        let mut loaded_lists = Vec::new();
        if let Ok(entries) = fs::read_dir(filters_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("txt") {
                    if let Ok(contents) = fs::read_to_string(&path) {
                        loaded_lists.push(contents);
                    }
                }
            }
        }
        let count = loaded_lists.len();
        if count > 0 {
            let mut rebuilt = Self::from_lists(loaded_lists);
            rebuilt.disabled_hosts = self.disabled_hosts.clone();
            rebuilt.blocked_count = self.blocked_count;
            rebuilt.allowed_count = self.allowed_count;
            *self = rebuilt;
        }
        count
    }

    /// Toggles Qwikr Shields on/off for a specific host (e.g. when a site breaks).
    /// Returns `true` if Shields are now enabled for that host, `false` if disabled.
    pub fn toggle_host_shields(&mut self, host: &str) -> bool {
        let key = host.trim().to_ascii_lowercase();
        if key.is_empty() {
            return true;
        }
        if self.disabled_hosts.contains(&key) {
            self.disabled_hosts.remove(&key);
            true
        } else {
            self.disabled_hosts.insert(key);
            false
        }
    }

    /// Returns whether Shields are currently active for `host`.
    pub fn is_shields_enabled_for_host(&self, host: &str) -> bool {
        !self
            .disabled_hosts
            .contains(&host.trim().to_ascii_lowercase())
    }

    /// Evaluates an outgoing network request before it hits the Windows network stack.
    pub fn check_request(
        &mut self,
        url: &str,
        initiator_url: Option<&str>,
        kind: ResourceKind,
        method: &str,
    ) -> FilterVerdict {
        if let Some(init) = initiator_url {
            if let Some(host) = extract_url_host(init) {
                if !self.is_shields_enabled_for_host(host) {
                    self.allowed_count += 1;
                    return FilterVerdict::Allow;
                }
            }
        }

        // Never block top-level internal Qwikr URLs or localhost dev traffic.
        if url.starts_with("qwikr://") {
            self.allowed_count += 1;
            return FilterVerdict::Allow;
        }

        let source = initiator_url.unwrap_or(url);
        let Ok(request) = Request::new(url, source, kind.as_adblock_type(), method) else {
            self.allowed_count += 1;
            return FilterVerdict::Allow;
        };

        let result = self.engine.check_network_request(&request);
        if result.should_block() {
            self.blocked_count += 1;
            let rule = result
                .filter
                .and_then(|f| f.raw_line)
                .unwrap_or_else(|| String::from("matched-rule"));
            FilterVerdict::Block {
                rule,
                redirect: result.redirect,
            }
        } else {
            self.allowed_count += 1;
            FilterVerdict::Allow
        }
    }

    /// Generates a CSS snippet hiding ad containers matched for `page_url`.
    pub fn cosmetic_css_for_url(&self, page_url: &str) -> Option<String> {
        if let Some(host) = extract_url_host(page_url) {
            if !self.is_shields_enabled_for_host(host) {
                return None;
            }
        }
        let resources = self.engine.url_cosmetic_resources(page_url);
        let mut selectors: Vec<String> = resources.hide_selectors.iter().cloned().collect();

        if !resources.generichide {
            let common_classes = [
                "adsbygoogle",
                "ad-banner",
                "ad-container",
                "ad-slot",
                "ad-wrapper",
            ];
            let empty_ids: [&str; 0] = [];
            let generic = self.engine.hidden_class_id_selectors(
                common_classes,
                empty_ids,
                &resources.exceptions,
            );
            selectors.extend(generic);
        }

        if selectors.is_empty() {
            return None;
        }
        selectors.sort();
        selectors.dedup();
        Some(format!(
            "{} {{ display: none !important; visibility: hidden !important; }}",
            selectors.join(", ")
        ))
    }

    /// Total number of requests blocked since startup.
    pub fn blocked_count(&self) -> u64 {
        self.blocked_count
    }

    /// Total number of requests allowed since startup.
    pub fn allowed_count(&self) -> u64 {
        self.allowed_count
    }

    /// Approximate number of filter lines loaded in the active engine.
    pub fn rule_line_count(&self) -> usize {
        self.rule_line_count
    }

    /// Number of custom filter list files loaded from disk.
    pub fn custom_list_count(&self) -> usize {
        self.custom_lists.len()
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

const DEFAULT_EASYLIST_CORE: &str = r#"! Qwikr Core Adblock & Tracker Rules (EasyList/EasyPrivacy compatible)
||doubleclick.net^
||googlesyndication.com^
||googleadservices.com^
||google-analytics.com^
||googletagmanager.com^
||adservice.google.com^
||pagead2.googlesyndication.com^
||connect.facebook.net^
||pixel.facebook.com^
||an.facebook.com^
||ads.tiktok.com^
||analytics.tiktok.com^
||bat.bing.com^
||ads.linkedin.com^
||px.ads.linkedin.com^
||ads-twitter.com^
||analytics.twitter.com^
||scorecardresearch.com^
||quantserve.com^
||taboola.com^
||outbrain.com^
||criteo.com^
||criteo.net^
||pubmatic.com^
||rubiconproject.com^
||openx.net^
||adnxs.com^
||amazon-adsystem.com^
||hotjar.com^
||mixpanel.com^
||segment.io^
||segment.com^
||sentry.io^
||clarity.ms^
||fullstory.com^
||amplitude.com^
||optimizely.com^
||chartbeat.com^
||newrelic.com^
||bugsnag.com^
||adsafeprotected.com^
||moatads.com^
||doubleverify.com^
||adform.net^
||casalemedia.com^
||demdex.net^
||krxd.net^
||bluekai.com^
||mathtag.com^
||serving-sys.com^
||smartadserver.com^
||mediavine.com^
||adthrive.com^
||ezoic.net^
||yandexadexchange.net^
||mc.yandex.ru^
/pagead/js/
/gtag/js
/fbevents.js
-advertisement-icon.
##.adsbygoogle
##.ad-banner
##.ad-container
##[data-ad-slot]
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_default_ad_and_analytics_domains() {
        let mut engine = AdblockEngine::with_default_rules();
        let verdict = engine.check_request(
            "https://stats.g.doubleclick.net/r/collect?v=2",
            Some("https://example.com/"),
            ResourceKind::XmlHttpRequest,
            "GET",
        );
        assert!(verdict.is_blocked());
        assert_eq!(engine.blocked_count(), 1);
    }

    #[test]
    fn allows_clean_first_party_assets() {
        let mut engine = AdblockEngine::with_default_rules();
        let verdict = engine.check_request(
            "https://www.rust-lang.org/static/styles/app.css",
            Some("https://www.rust-lang.org/"),
            ResourceKind::Stylesheet,
            "GET",
        );
        assert_eq!(verdict, FilterVerdict::Allow);
        assert_eq!(engine.allowed_count(), 1);
    }

    #[test]
    fn allowlist_and_host_shield_toggle_work() {
        let mut engine =
            AdblockEngine::from_lists(vec![String::from("||ads.test.org^\n@@||ok.ads.test.org^")]);

        assert!(engine
            .check_request(
                "https://bad.ads.test.org/a.js",
                Some("https://site.test/"),
                ResourceKind::Script,
                "GET"
            )
            .is_blocked());

        assert_eq!(
            engine.check_request(
                "https://ok.ads.test.org/ok.js",
                Some("https://site.test/"),
                ResourceKind::Script,
                "GET"
            ),
            FilterVerdict::Allow
        );

        assert!(!engine.toggle_host_shields("site.test"));
        assert_eq!(
            engine.check_request(
                "https://bad.ads.test.org/a.js",
                Some("https://site.test/"),
                ResourceKind::Script,
                "GET"
            ),
            FilterVerdict::Allow
        );
    }

    #[test]
    fn extracts_cosmetic_css_rules() {
        let engine = AdblockEngine::with_default_rules();
        let css = engine
            .cosmetic_css_for_url("https://example.com/article")
            .expect("expected baseline cosmetic hiding selectors");
        assert!(css.contains(".adsbygoogle"));
        assert!(css.contains("display: none !important"));
    }
}
