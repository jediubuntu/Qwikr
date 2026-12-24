//! Privacy enforcement primitives for Qwikr.
//!
//! Combines strict zero-telemetry defaults, automatic HTTPS-Only upgrades,
//! tracking parameter stripping, Omnibox search routing, and partitioned storage keys.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use url::Url;

/// Built-in privacy-respecting and general search engines selectable in Qwikr.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchEngine {
    #[default]
    DuckDuckGo,
    BraveSearch,
    Startpage,
    Google,
}

impl SearchEngine {
    /// Returns a human-readable display name.
    pub fn label(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::BraveSearch => "Brave Search",
            Self::Startpage => "Startpage",
            Self::Google => "Google",
        }
    }

    /// Formats a search URL with percent-encoded query terms.
    pub fn search_url(self, query: &str) -> String {
        let encoded: String =
            url::form_urlencoded::byte_serialize(query.trim().as_bytes()).collect();
        match self {
            Self::DuckDuckGo => format!("https://duckduckgo.com/?q={encoded}"),
            Self::BraveSearch => format!("https://search.brave.com/search?q={encoded}"),
            Self::Startpage => format!("https://www.startpage.com/do/search?q={encoded}"),
            Self::Google => format!("https://www.google.com/search?q={encoded}"),
        }
    }
}

/// Global privacy configuration with strict out-of-the-box defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyConfig {
    pub https_only: bool,
    pub strip_tracking_params: bool,
    pub block_third_party_cookies: bool,
    pub partition_storage_by_site: bool,
    pub send_global_privacy_control: bool,
    pub randomize_fingerprint_surfaces: bool,
    pub telemetry_enabled: bool,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self::strict()
    }
}

impl PrivacyConfig {
    /// Returns Qwikr's strict privacy-first configuration (zero telemetry).
    pub fn strict() -> Self {
        Self {
            https_only: true,
            strip_tracking_params: true,
            block_third_party_cookies: true,
            partition_storage_by_site: true,
            send_global_privacy_control: true,
            randomize_fingerprint_surfaces: true,
            telemetry_enabled: false,
        }
    }
}

/// Key isolating cookies, IndexedDB, and localStorage by both Container and Top-Level Site.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StoragePartitionKey {
    pub container_id: u32,
    pub top_level_site: String,
}

impl StoragePartitionKey {
    /// Creates a deterministic partition key for a `(container_id, top_site_host)` pair.
    pub fn new(container_id: u32, top_site_host: &str) -> Self {
        Self {
            container_id,
            top_level_site: top_site_host.trim().to_ascii_lowercase(),
        }
    }
}

/// Result of sanitizing and upgrading an input navigation URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizedUrl {
    pub url: String,
    pub upgraded_to_https: bool,
    pub stripped_param_count: usize,
}

/// Applies Qwikr privacy transformations before navigation begins.
#[derive(Debug, Clone)]
pub struct PrivacyGuard {
    config: PrivacyConfig,
    tracking_params: HashSet<&'static str>,
}

impl Default for PrivacyGuard {
    fn default() -> Self {
        Self::new(PrivacyConfig::strict())
    }
}

impl PrivacyGuard {
    /// Creates a new `PrivacyGuard` from the provided configuration.
    pub fn new(config: PrivacyConfig) -> Self {
        let tracking_params = TRACKING_QUERY_PARAMS.iter().copied().collect();
        Self {
            config,
            tracking_params,
        }
    }

    /// Returns the active privacy configuration.
    pub fn config(&self) -> &PrivacyConfig {
        &self.config
    }

    /// Updates the active privacy configuration in place.
    pub fn set_config(&mut self, config: PrivacyConfig) {
        self.config = config;
    }

    /// Resolves raw Omnibox text into either a direct URL (internal `qwikr://`, `http(s)://`, or domain)
    /// or a privacy-respecting search URL, then applies HTTPS upgrade + query parameter stripping.
    pub fn resolve_omnibox_input(&self, input: &str, engine: SearchEngine) -> SanitizedUrl {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return SanitizedUrl {
                url: String::from("qwikr://newtab"),
                upgraded_to_https: false,
                stripped_param_count: 0,
            };
        }

        if trimmed.starts_with("qwikr://") || trimmed.starts_with("about:") {
            return SanitizedUrl {
                url: trimmed.to_string(),
                upgraded_to_https: false,
                stripped_param_count: 0,
            };
        }

        if looks_like_url(trimmed) {
            self.prepare_navigation_url(trimmed)
        } else {
            SanitizedUrl {
                url: engine.search_url(trimmed),
                upgraded_to_https: false,
                stripped_param_count: 0,
            }
        }
    }

    /// Sanitizes an input URL by upgrading `http://` to `https://` (when appropriate)
    /// and stripping known cross-site tracking query parameters.
    pub fn prepare_navigation_url(&self, raw_url: &str) -> SanitizedUrl {
        let trimmed = raw_url.trim();
        if trimmed.starts_with("qwikr://") || trimmed.starts_with("about:") {
            return SanitizedUrl {
                url: trimmed.to_string(),
                upgraded_to_https: false,
                stripped_param_count: 0,
            };
        }

        let (mut current, upgraded_to_https) = if self.config.https_only {
            upgrade_scheme_if_needed(trimmed)
        } else if !trimmed.contains("://") {
            (format!("https://{trimmed}"), true)
        } else {
            (trimmed.to_string(), false)
        };

        let mut stripped_param_count = 0;
        if self.config.strip_tracking_params {
            let (cleaned, count) = self.strip_tracking_query_params(&current);
            current = cleaned;
            stripped_param_count = count;
        }

        SanitizedUrl {
            url: current,
            upgraded_to_https,
            stripped_param_count,
        }
    }

    /// Generates an anti-tracking / GPC JavaScript shim injected at document creation.
    pub fn document_privacy_script(&self) -> String {
        let mut script = String::from("(function(){'use strict';");
        if self.config.send_global_privacy_control {
            script.push_str(
                "try{Object.defineProperty(Navigator.prototype,'globalPrivacyControl',{get:()=>true,configurable:true});\
                 Object.defineProperty(Navigator.prototype,'doNotTrack',{get:()=>'1',configurable:true});}catch(_){}",
            );
        }
        if self.config.randomize_fingerprint_surfaces {
            script.push_str(
                "try{if(navigator.sendBeacon){const orig=navigator.sendBeacon.bind(navigator);\
                 navigator.sendBeacon=function(u,d){const s=String(u||'').toLowerCase();\
                 if(s.includes('analytics')||s.includes('doubleclick')||s.includes('telemetry')||s.includes('pixel'))return true;\
                 return orig(u,d);};}}catch(_){}",
            );
        }
        script.push_str("})();");
        script
    }

    fn strip_tracking_query_params(&self, url: &str) -> (String, usize) {
        let (without_fragment, fragment) = match url.split_once('#') {
            Some((base, frag)) => (base, Some(frag)),
            None => (url, None),
        };

        let Some((base, query)) = without_fragment.split_once('?') else {
            return (url.to_string(), 0);
        };

        let mut kept = Vec::new();
        let mut stripped = 0usize;

        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let key = pair.split('=').next().unwrap_or("");
            let key_lower = key.to_ascii_lowercase();
            if self.tracking_params.contains(key_lower.as_str()) || key_lower.starts_with("utm_") {
                stripped += 1;
            } else {
                kept.push(pair);
            }
        }

        let mut rebuilt = String::from(base);
        if !kept.is_empty() {
            rebuilt.push('?');
            rebuilt.push_str(&kept.join("&"));
        }
        if let Some(frag) = fragment {
            rebuilt.push('#');
            rebuilt.push_str(frag);
        }

        (rebuilt, stripped)
    }
}

fn looks_like_url(input: &str) -> bool {
    if input.contains(' ') {
        return false;
    }
    if input.starts_with("http://") || input.starts_with("https://") {
        return Url::parse(input).is_ok();
    }
    let host = extract_host(input);
    is_local_exempt_host(host) || (host.contains('.') && !host.ends_with('.'))
}

fn upgrade_scheme_if_needed(url: &str) -> (String, bool) {
    let lower = url.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("http://") {
        let host = extract_host(rest);
        if is_local_exempt_host(host) {
            return (url.to_string(), false);
        }
        let suffix = &url["http://".len()..];
        return (format!("https://{suffix}"), true);
    }

    if !url.contains("://") && !url.starts_with("about:") && !url.starts_with("qwikr:") {
        let host = extract_host(&lower);
        let scheme = if is_local_exempt_host(host) {
            "http"
        } else {
            "https"
        };
        return (format!("{scheme}://{url}"), scheme == "https");
    }

    (url.to_string(), false)
}

fn extract_host(authority_and_path: &str) -> &str {
    let authority = authority_and_path
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    if host_port.starts_with('[') {
        host_port
            .split(']')
            .next()
            .unwrap_or(host_port)
            .trim_start_matches('[')
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    }
}

fn is_local_exempt_host(host: &str) -> bool {
    host == "localhost"
        || host == "127.0.0.1"
        || host == "::1"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
}

const TRACKING_QUERY_PARAMS: &[&str] = &[
    "fbclid", "gclid", "dclid", "msclkid", "mc_cid", "mc_eid", "igshid", "yclid", "_hsenc",
    "_hsmi", "mkt_tok", "vero_id", "ref_src", "si",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_defaults_disable_telemetry() {
        let cfg = PrivacyConfig::strict();
        assert!(!cfg.telemetry_enabled);
        assert!(cfg.https_only);
        assert!(cfg.partition_storage_by_site);
    }

    #[test]
    fn upgrades_remote_http_but_keeps_localhost() {
        let guard = PrivacyGuard::default();
        let remote = guard.prepare_navigation_url("http://example.com/path");
        assert_eq!(remote.url, "https://example.com/path");
        assert!(remote.upgraded_to_https);

        let local = guard.prepare_navigation_url("http://localhost:8080/app");
        assert_eq!(local.url, "http://localhost:8080/app");
        assert!(!local.upgraded_to_https);
    }

    #[test]
    fn strips_tracking_params_and_preserves_functional_params() {
        let guard = PrivacyGuard::default();
        let res = guard.prepare_navigation_url(
            "https://example.com/search?q=rust+browser&utm_source=x&fbclid=123#top",
        );
        assert_eq!(res.url, "https://example.com/search?q=rust+browser#top");
        assert_eq!(res.stripped_param_count, 2);
    }

    #[test]
    fn resolves_omnibox_urls_and_search_queries() {
        let guard = PrivacyGuard::default();
        let search =
            guard.resolve_omnibox_input("lightweight rust browser", SearchEngine::BraveSearch);
        assert_eq!(
            search.url,
            "https://search.brave.com/search?q=lightweight+rust+browser"
        );

        let direct = guard.resolve_omnibox_input("rust-lang.org", SearchEngine::DuckDuckGo);
        assert_eq!(direct.url, "https://rust-lang.org");
    }

    #[test]
    fn container_and_site_isolate_storage_keys() {
        let k1 = StoragePartitionKey::new(1, "Example.COM");
        let k2 = StoragePartitionKey::new(2, "example.com");
        let k3 = StoragePartitionKey::new(1, "other.com");
        assert_ne!(k1, k2);
        assert_ne!(k1, k3);
    }
}
