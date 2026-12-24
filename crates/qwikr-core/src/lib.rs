//! Core state, container isolation, local persistence, tab hibernation,
//! internal pages, and engine traits for Qwikr.

use std::fs;
use std::path::{Path, PathBuf};

use qwikr_adblock::{AdblockEngine, FilterVerdict, ResourceKind};
use qwikr_privacy::{PrivacyConfig, PrivacyGuard, SanitizedUrl, SearchEngine, StoragePartitionKey};
use qwikr_windows::WindowsHardeningProfile;
use serde::{Deserialize, Serialize};

/// Rendering backend selected for a tab or Qwikr session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EngineKind {
    /// Windows 10/11 Evergreen WebView2 (daily-driver speed & web compatibility).
    WebView2,
    /// Pure-Rust Servo engine (Stylo + WebRender + wgpu D3D12).
    Servo,
}

/// Lifecycle state of an open browser tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabLifecycle {
    /// Currently visible and interactive.
    Active,
    /// Background tab throttled via EcoQoS / timer clamping.
    BackgroundThrottled,
    /// Unloaded from renderer memory; restores URL on next focus.
    Hibernated,
}

/// Isolated container profile (Firefox Multi-Account Containers model).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerProfile {
    pub id: u32,
    pub name: String,
    pub accent_rgb: u32,
    pub ephemeral: bool,
}

impl ContainerProfile {
    /// Default persistent containers shipped out of the box.
    pub fn defaults() -> Vec<Self> {
        vec![
            Self {
                id: 0,
                name: String::from("Personal"),
                accent_rgb: 0x3B82F6,
                ephemeral: false,
            },
            Self {
                id: 1,
                name: String::from("Work"),
                accent_rgb: 0x10B981,
                ephemeral: false,
            },
            Self {
                id: 2,
                name: String::from("Shopping"),
                accent_rgb: 0xF59E0B,
                ephemeral: false,
            },
            Self {
                id: 3,
                name: String::from("Private"),
                accent_rgb: 0xA855F7,
                ephemeral: true,
            },
        ]
    }
}

/// Metadata tracked for each vertical tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabInfo {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub container_id: u32,
    pub pinned: bool,
    pub lifecycle: TabLifecycle,
    pub last_active_secs: u64,
    pub blocked_on_tab: u64,
    pub estimated_ram_mib: usize,
}

/// Local bookmark entry (never synced to external cloud servers).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
}

/// UI theme preference (defaults to Chrome-inspired Light mode).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
}

/// User-configurable Qwikr browser settings persisted locally.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QwikrSettings {
    #[serde(default)]
    pub theme: ThemeMode,
    pub search_engine: SearchEngine,
    pub privacy: PrivacyConfig,
    pub hibernate_after_secs: u64,
    #[serde(default)]
    pub show_vertical_sidebar: bool,
    #[serde(default)]
    pub default_container_id: u32,
    pub restore_last_session: bool,
}

impl Default for QwikrSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Light,
            search_engine: SearchEngine::DuckDuckGo,
            privacy: PrivacyConfig::strict(),
            hibernate_after_secs: 300,
            show_vertical_sidebar: false,
            default_container_id: 0,
            restore_last_session: true,
        }
    }
}

/// Persisted tab entry for session restore (excludes ephemeral private tabs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub title: String,
    pub url: String,
    pub container_id: u32,
    pub pinned: bool,
}

/// Backend engine abstraction implemented by `WebView2` and `Servo` adapters.
pub trait BrowserEngine {
    fn engine_kind(&self) -> EngineKind;
    fn open_tab(&mut self, tab_id: u64, url: &str, partition: &StoragePartitionKey);
    fn navigate(&mut self, tab_id: u64, url: &str);
    fn hibernate_tab(&mut self, tab_id: u64);
    fn restore_tab(&mut self, tab_id: u64, url: &str);
}

/// Manages vertical tabs, active focus, containers, bookmarks, and idle tab hibernation.
#[derive(Debug)]
pub struct TabManager {
    tabs: Vec<TabInfo>,
    active_tab_id: Option<u64>,
    next_tab_id: u64,
    containers: Vec<ContainerProfile>,
}

impl Default for TabManager {
    fn default() -> Self {
        Self::new()
    }
}

impl TabManager {
    /// Initializes a `TabManager` with default isolated containers.
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active_tab_id: None,
            next_tab_id: 1,
            containers: ContainerProfile::defaults(),
        }
    }

    /// Opens a new tab, activates it, and throttles the previously active tab.
    pub fn open_tab(&mut self, url: &str, container_id: u32, now_secs: u64) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;

        for tab in &mut self.tabs {
            if tab.lifecycle == TabLifecycle::Active {
                tab.lifecycle = TabLifecycle::BackgroundThrottled;
            }
        }

        self.tabs.push(TabInfo {
            id,
            title: fallback_title_from_url(url),
            url: url.to_string(),
            container_id,
            pinned: false,
            lifecycle: TabLifecycle::Active,
            last_active_secs: now_secs,
            blocked_on_tab: 0,
            estimated_ram_mib: 64,
        });
        self.active_tab_id = Some(id);
        id
    }

    /// Closes a tab by `tab_id` and activates a neighbor if it was active.
    pub fn close_tab(&mut self, tab_id: u64, now_secs: u64) -> Option<u64> {
        let idx = self.tabs.iter().position(|t| t.id == tab_id)?;
        self.tabs.remove(idx);

        if self.active_tab_id == Some(tab_id) {
            if self.tabs.is_empty() {
                self.active_tab_id = None;
                return None;
            }
            let next_idx = idx.min(self.tabs.len() - 1);
            let next_id = self.tabs[next_idx].id;
            self.activate_tab(next_id, now_secs);
            return Some(next_id);
        }

        self.active_tab_id
    }

    /// Switches focus to `tab_id`, waking it if hibernated.
    pub fn activate_tab(&mut self, tab_id: u64, now_secs: u64) -> bool {
        if !self.tabs.iter().any(|t| t.id == tab_id) {
            return false;
        }
        for tab in &mut self.tabs {
            if tab.id == tab_id {
                tab.lifecycle = TabLifecycle::Active;
                tab.last_active_secs = now_secs;
                if tab.estimated_ram_mib == 0 {
                    tab.estimated_ram_mib = 64;
                }
            } else if tab.lifecycle == TabLifecycle::Active {
                tab.lifecycle = TabLifecycle::BackgroundThrottled;
            }
        }
        self.active_tab_id = Some(tab_id);
        true
    }

    /// Updates the URL and fallback title of a tab.
    pub fn set_tab_url(&mut self, tab_id: u64, url: &str) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.url = url.to_string();
            tab.blocked_on_tab = 0;
            if tab.title.is_empty() || tab.title == "New Tab" {
                tab.title = fallback_title_from_url(url);
            }
        }
    }

    /// Updates the document title of a tab.
    pub fn set_tab_title(&mut self, tab_id: u64, title: &str) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            let trimmed = title.trim();
            if !trimmed.is_empty() {
                tab.title = trimmed.to_string();
            }
        }
    }

    /// Increments the per-tab blocked request counter.
    pub fn record_blocked_on_tab(&mut self, tab_id: u64) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.blocked_on_tab += 1;
        }
    }

    /// Sets or clears the pinned flag on a tab (pinned tabs are never auto-hibernated).
    pub fn set_pinned(&mut self, tab_id: u64, pinned: bool) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.pinned = pinned;
        }
    }

    /// Explicitly hibernates a single background tab, returning `true` if transitioned.
    pub fn hibernate_tab(&mut self, tab_id: u64) -> bool {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.lifecycle != TabLifecycle::Active && tab.lifecycle != TabLifecycle::Hibernated {
                tab.lifecycle = TabLifecycle::Hibernated;
                tab.estimated_ram_mib = 0;
                return true;
            }
        }
        false
    }

    /// Hibernates unpinned background tabs idle for at least `idle_threshold_secs`.
    /// Returns the list of newly hibernated tab IDs and estimated RAM freed in MiB.
    pub fn hibernate_idle_tabs(
        &mut self,
        now_secs: u64,
        idle_threshold_secs: u64,
    ) -> (Vec<u64>, usize) {
        let mut hibernated = Vec::new();
        let mut freed_mib = 0usize;

        for tab in &mut self.tabs {
            let idle_for = now_secs.saturating_sub(tab.last_active_secs);
            if tab.lifecycle == TabLifecycle::BackgroundThrottled
                && !tab.pinned
                && idle_for >= idle_threshold_secs
            {
                tab.lifecycle = TabLifecycle::Hibernated;
                freed_mib += tab.estimated_ram_mib;
                tab.estimated_ram_mib = 0;
                hibernated.push(tab.id);
            }
        }

        (hibernated, freed_mib)
    }

    /// Exports non-ephemeral tabs for local session persistence.
    pub fn export_session(&self) -> Vec<SavedTab> {
        self.tabs
            .iter()
            .filter(|tab| !self.is_container_ephemeral(tab.container_id))
            .map(|tab| SavedTab {
                title: tab.title.clone(),
                url: tab.url.clone(),
                container_id: tab.container_id,
                pinned: tab.pinned,
            })
            .collect()
    }

    /// Returns true if the given container clears data on exit.
    pub fn is_container_ephemeral(&self, container_id: u32) -> bool {
        self.containers
            .iter()
            .find(|c| c.id == container_id)
            .map(|c| c.ephemeral)
            .unwrap_or(false)
    }

    /// Looks up container metadata by ID.
    pub fn container(&self, container_id: u32) -> Option<&ContainerProfile> {
        self.containers.iter().find(|c| c.id == container_id)
    }

    /// Returns all tracked tabs in vertical sidebar order.
    pub fn tabs(&self) -> &[TabInfo] {
        &self.tabs
    }

    /// Returns mutable reference to the currently active tab.
    pub fn active_tab(&self) -> Option<&TabInfo> {
        let id = self.active_tab_id?;
        self.tabs.iter().find(|t| t.id == id)
    }

    /// Returns the ID of the currently active tab, if any.
    pub fn active_tab_id(&self) -> Option<u64> {
        self.active_tab_id
    }

    /// Returns available containers.
    pub fn containers(&self) -> &[ContainerProfile] {
        &self.containers
    }

    /// Returns total estimated renderer RAM currently allocated across open tabs.
    pub fn total_estimated_ram_mib(&self) -> usize {
        self.tabs.iter().map(|t| t.estimated_ram_mib).sum()
    }
}

/// Local storage helper storing settings, bookmarks, session, and filter rules under `%LOCALAPPDATA%\Qwikr`.
#[derive(Debug, Clone)]
pub struct LocalStore {
    root_dir: PathBuf,
}

impl LocalStore {
    /// Initializes a local store rooted at `root_dir`.
    pub fn new(root_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&root_dir);
        let _ = fs::create_dir_all(root_dir.join("filters"));
        let _ = fs::create_dir_all(root_dir.join("profiles"));
        Self { root_dir }
    }

    /// Resolves the default Windows local app data path (`%LOCALAPPDATA%\Qwikr`).
    pub fn default_windows_dir() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("Qwikr")
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    pub fn filters_dir(&self) -> PathBuf {
        self.root_dir.join("filters")
    }

    pub fn container_profile_dir(&self, container_id: u32, ephemeral: bool) -> PathBuf {
        if ephemeral {
            std::env::temp_dir().join(format!(
                "qwikr-private-{}-c{container_id}",
                std::process::id()
            ))
        } else {
            self.root_dir
                .join("profiles")
                .join(format!("c{container_id}"))
        }
    }

    pub fn load_settings(&self) -> QwikrSettings {
        let path = self.root_dir.join("settings.json");
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &QwikrSettings) {
        if let Ok(json) = serde_json::to_string_pretty(settings) {
            let _ = fs::write(self.root_dir.join("settings.json"), json);
        }
    }

    pub fn load_bookmarks(&self) -> Vec<Bookmark> {
        let path = self.root_dir.join("bookmarks.json");
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_bookmarks(&self, bookmarks: &[Bookmark]) {
        if let Ok(json) = serde_json::to_string_pretty(bookmarks) {
            let _ = fs::write(self.root_dir.join("bookmarks.json"), json);
        }
    }

    pub fn load_session(&self) -> Vec<SavedTab> {
        let path = self.root_dir.join("session.json");
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_session(&self, tabs: &[SavedTab]) {
        if let Ok(json) = serde_json::to_string_pretty(tabs) {
            let _ = fs::write(self.root_dir.join("session.json"), json);
        }
    }
}

/// Outcome of passing a navigation or subresource URL through Qwikr's privacy & adblock pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigationDecision {
    Proceed(SanitizedUrl),
    Blocked { rule: String },
}

/// Coordinates privacy sanitization, ad/tracker blocking, persistence, and Windows hardening policy.
pub struct QwikrRuntime {
    pub settings: QwikrSettings,
    pub privacy: PrivacyGuard,
    pub adblock: AdblockEngine,
    pub windows_profile: WindowsHardeningProfile,
    pub tabs: TabManager,
    pub bookmarks: Vec<Bookmark>,
    pub store: LocalStore,
}

impl QwikrRuntime {
    /// Initializes Qwikr with local persistence rooted at `data_dir`.
    pub fn with_store(data_dir: PathBuf) -> Self {
        let store = LocalStore::new(data_dir);
        let settings = store.load_settings();
        let bookmarks = store.load_bookmarks();
        let privacy = PrivacyGuard::new(settings.privacy.clone());
        let mut adblock = AdblockEngine::with_default_rules();
        adblock.load_filter_directory(&store.filters_dir());

        Self {
            settings,
            privacy,
            adblock,
            windows_profile: WindowsHardeningProfile::windows_10_11_default(),
            tabs: TabManager::new(),
            bookmarks,
            store,
        }
    }

    /// Initializes Qwikr using `%LOCALAPPDATA%\Qwikr`.
    pub fn new_default() -> Self {
        Self::with_store(LocalStore::default_windows_dir())
    }

    /// Resolves raw Omnibox input and enforces privacy + adblock rules.
    pub fn resolve_omnibox(&mut self, raw_input: &str) -> NavigationDecision {
        let trimmed = raw_input.trim();
        if let Some(q) = trimmed.strip_prefix("qwikr://search?q=") {
            let url = self.settings.search_engine.search_url(q);
            return NavigationDecision::Proceed(SanitizedUrl {
                url,
                upgraded_to_https: false,
                stripped_param_count: 0,
            });
        }
        let sanitized = self
            .privacy
            .resolve_omnibox_input(trimmed, self.settings.search_engine);
        match self
            .adblock
            .check_request(&sanitized.url, None, ResourceKind::Document, "GET")
        {
            FilterVerdict::Allow => NavigationDecision::Proceed(sanitized),
            FilterVerdict::Block { rule, .. } => NavigationDecision::Blocked { rule },
        }
    }

    /// Applies privacy sanitization + adblock evaluation before any network connection opens.
    pub fn evaluate_navigation(
        &mut self,
        raw_url: &str,
        initiator_url: Option<&str>,
        kind: ResourceKind,
    ) -> NavigationDecision {
        let sanitized = self.privacy.prepare_navigation_url(raw_url);
        match self
            .adblock
            .check_request(&sanitized.url, initiator_url, kind, "GET")
        {
            FilterVerdict::Allow => NavigationDecision::Proceed(sanitized),
            FilterVerdict::Block { rule, .. } => NavigationDecision::Blocked { rule },
        }
    }

    /// Toggles bookmark state for `(title, url)` and persists to disk.
    pub fn toggle_bookmark(&mut self, title: &str, url: &str) -> bool {
        if let Some(pos) = self.bookmarks.iter().position(|b| b.url == url) {
            self.bookmarks.remove(pos);
            self.store.save_bookmarks(&self.bookmarks);
            false
        } else {
            self.bookmarks.push(Bookmark {
                title: title.to_string(),
                url: url.to_string(),
            });
            self.store.save_bookmarks(&self.bookmarks);
            true
        }
    }

    /// Persists settings and non-private open tabs.
    pub fn persist_all(&self) {
        self.store.save_settings(&self.settings);
        self.store.save_bookmarks(&self.bookmarks);
        if self.settings.restore_last_session {
            self.store.save_session(&self.tabs.export_session());
        }
    }

    /// Handles internal `qwikr://` settings action links and persists changes immediately.
    pub fn handle_internal_action(&mut self, url: &str) -> bool {
        let trimmed = url.trim_end_matches('/');
        if let Some(engine_name) = trimmed.strip_prefix("qwikr://set-search?engine=") {
            let engine = match engine_name {
                "duckduckgo" => SearchEngine::DuckDuckGo,
                "brave" => SearchEngine::BraveSearch,
                "startpage" => SearchEngine::Startpage,
                "google" => SearchEngine::Google,
                _ => return false,
            };
            self.settings.search_engine = engine;
            self.store.save_settings(&self.settings);
            return true;
        }
        if let Some(mode_name) = trimmed.strip_prefix("qwikr://set-theme?mode=") {
            let mode = match mode_name {
                "light" => ThemeMode::Light,
                "dark" => ThemeMode::Dark,
                _ => return false,
            };
            self.settings.theme = mode;
            self.store.save_settings(&self.settings);
            return true;
        }
        if let Some(layout) = trimmed.strip_prefix("qwikr://set-layout?mode=") {
            self.settings.show_vertical_sidebar = match layout {
                "horizontal" => false,
                "vertical" => true,
                _ => return false,
            };
            self.store.save_settings(&self.settings);
            return true;
        }
        if let Some(startup) = trimmed.strip_prefix("qwikr://set-startup?mode=") {
            self.settings.restore_last_session = match startup {
                "restore" => true,
                "newtab" => false,
                _ => return false,
            };
            self.store.save_settings(&self.settings);
            return true;
        }
        if let Some(secs_str) = trimmed.strip_prefix("qwikr://set-hibernate?secs=") {
            let Ok(secs) = secs_str.parse::<u64>() else {
                return false;
            };
            self.settings.hibernate_after_secs = secs;
            self.store.save_settings(&self.settings);
            return true;
        }
        if let Some(id_str) = trimmed.strip_prefix("qwikr://set-profile?id=") {
            let Ok(id) = id_str.parse::<u32>() else {
                return false;
            };
            if self.tabs.container(id).is_some_and(|c| !c.ephemeral) {
                self.settings.default_container_id = id;
                self.store.save_settings(&self.settings);
                return true;
            }
            return false;
        }
        if let Some(key) = trimmed.strip_prefix("qwikr://toggle-privacy?key=") {
            match key {
                "https_only" => {
                    self.settings.privacy.https_only = !self.settings.privacy.https_only
                }
                "strip_tracking_params" => {
                    self.settings.privacy.strip_tracking_params =
                        !self.settings.privacy.strip_tracking_params;
                }
                "block_third_party_cookies" => {
                    self.settings.privacy.block_third_party_cookies =
                        !self.settings.privacy.block_third_party_cookies;
                }
                "partition_storage_by_site" => {
                    self.settings.privacy.partition_storage_by_site =
                        !self.settings.privacy.partition_storage_by_site;
                }
                "send_global_privacy_control" => {
                    self.settings.privacy.send_global_privacy_control =
                        !self.settings.privacy.send_global_privacy_control;
                }
                "randomize_fingerprint_surfaces" => {
                    self.settings.privacy.randomize_fingerprint_surfaces =
                        !self.settings.privacy.randomize_fingerprint_surfaces;
                }
                _ => return false,
            }
            self.privacy.set_config(self.settings.privacy.clone());
            self.store.save_settings(&self.settings);
            return true;
        }
        if trimmed == "qwikr://action?clear-session" {
            self.store.save_session(&[]);
            return true;
        }
        if trimmed == "qwikr://action?clear-bookmarks" {
            self.bookmarks.clear();
            self.store.save_bookmarks(&self.bookmarks);
            return true;
        }
        false
    }

    /// Renders built-in zero-network HTML for internal `qwikr://` pages.
    pub fn render_internal_page(&self, url: &str) -> Option<String> {
        match url.trim_end_matches('/') {
            "qwikr://newtab" => Some(self.render_newtab_html()),
            "qwikr://shields" => Some(self.render_shields_html()),
            "qwikr://settings" => Some(self.render_settings_html()),
            _ => None,
        }
    }

    fn render_newtab_html(&self) -> String {
        let dark = self.settings.theme == ThemeMode::Dark;
        let (
            scheme,
            bg,
            text,
            muted,
            input_bg,
            input_border,
            input_shadow,
            circle_bg,
            tile_hover,
            pill_bg,
            pill_border,
            accent,
        ) = if dark {
            (
                "dark",
                "#202124",
                "#e8eaed",
                "#9aa0a6",
                "#303134",
                "#5f6368",
                "0 1px 6px rgba(0,0,0,.35)",
                "#303134",
                "#292a2d",
                "#292a2d",
                "#3c4043",
                "#8ab4f8",
            )
        } else {
            (
                "light",
                "#ffffff",
                "#202124",
                "#5f6368",
                "#ffffff",
                "#dfe1e5",
                "0 1px 6px rgba(32,33,36,.16)",
                "#f1f3f4",
                "#f1f3f4",
                "#f8f9fa",
                "#e8eaed",
                "#1a73e8",
            )
        };

        let mut tiles = vec![
            (
                "https://duckduckgo.com",
                "DuckDuckGo",
                "D",
                "#de5833",
                circle_bg,
            ),
            ("https://github.com", "GitHub", "G", text, circle_bg),
            (
                "https://www.wikipedia.org",
                "Wikipedia",
                "W",
                text,
                circle_bg,
            ),
            ("https://docs.rs", "Docs.rs", "R", accent, circle_bg),
            (
                "https://news.ycombinator.com",
                "Hacker News",
                "Y",
                "#ea580c",
                circle_bg,
            ),
            ("qwikr://shields", "Shields", "S", "#137333", circle_bg),
            ("qwikr://settings", "Settings", "⚙", accent, circle_bg),
        ];

        for b in &self.bookmarks {
            let initial = b
                .title
                .chars()
                .next()
                .unwrap_or('B')
                .to_ascii_uppercase()
                .to_string();
            let leaked_label: &'static str = Box::leak(b.title.clone().into_boxed_str());
            let leaked_url: &'static str = Box::leak(b.url.clone().into_boxed_str());
            let leaked_init: &'static str = Box::leak(initial.into_boxed_str());
            tiles.push((leaked_url, leaked_label, leaked_init, accent, circle_bg));
        }

        let tiles_html = tiles
            .into_iter()
            .take(10)
            .map(|(href, label, ch, fg, bg_c)| {
                format!(
                    "<a class='sc' href='{}'><div class='circle' style='background:{bg_c};color:{fg}'>{}</div><div class='lbl'>{}</div></a>",
                    html_escape(href),
                    html_escape(ch),
                    html_escape(label)
                )
            })
            .collect::<Vec<_>>()
            .join("");

        let search_action = self.settings.search_engine.search_url("");
        let (base_action, _) = search_action
            .split_once('?')
            .unwrap_or(("https://duckduckgo.com/", ""));
        let param_name = match self.settings.search_engine {
            SearchEngine::Startpage => "query",
            _ => "q",
        };

        format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>New Tab</title>
<style>
:root{{color-scheme:{scheme}}}
*{{box-sizing:border-box}}
body{{
  margin:0;min-height:100vh;background:{bg};color:{text};
  font-family:"Segoe UI",system-ui,-apple-system,sans-serif;
  display:flex;flex-direction:column;align-items:center;justify-content:center;padding:32px 20px;
}}
.wrap{{max-width:620px;width:100%;display:flex;flex-direction:column;align-items:center}}
.wordmark{{font-size:48px;font-weight:700;letter-spacing:-0.03em;margin:0 0 26px;color:{text};user-select:none}}
.wordmark span{{color:{accent}}}
.searchbar{{
  width:100%;max-width:560px;height:46px;display:flex;align-items:center;gap:12px;
  background:{input_bg};border:1px solid {input_border};border-radius:24px;padding:0 18px;
  box-shadow:{input_shadow};margin-bottom:28px
}}
.searchbar:hover,.searchbar:focus-within{{box-shadow:0 2px 10px rgba(32,33,36,.22)}}
.mag{{color:{muted};font-size:16px;user-select:none}}
.searchbar input{{
  flex:1;background:transparent;border:none;outline:none;color:{text};font-size:15px;font-family:inherit
}}
.searchbar input::placeholder{{color:{muted}}}
.grid{{display:flex;flex-wrap:wrap;justify-content:center;gap:6px;max-width:560px;margin-bottom:28px}}
.sc{{
  width:104px;padding:12px 6px;border-radius:10px;text-decoration:none;color:{text};
  display:flex;flex-direction:column;align-items:center;gap:10px;transition:background .12s
}}
.sc:hover{{background:{tile_hover}}}
.circle{{
  width:48px;height:48px;border-radius:50%;display:grid;place-items:center;font-weight:600;font-size:18px
}}
.lbl{{font-size:12.5px;text-align:center;max-width:92px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}}
.pill{{
  padding:7px 14px;border-radius:999px;background:{pill_bg};border:1px solid {pill_border};
  font-size:12px;color:{muted};display:flex;gap:8px;align-items:center
}}
.dot{{color:#188038}}
</style></head><body><div class="wrap">
<div class="wordmark">Qwik<span>r</span></div>
<form class="searchbar" action="{}" method="get">
  <span class="mag">&#128269;</span>
  <input type="text" name="{}" placeholder="Search {} or type a URL" autocomplete="off">
</form>
<div class="grid">{tiles_html}</div>
<div class="pill">
  <span class="dot">&#9679;</span>
  <span>Shields Active &bull; {} blocked &bull; {} rules &bull; 0 telemetry</span>
</div>
</div></body></html>"#,
            html_escape(base_action),
            param_name,
            self.settings.search_engine.label(),
            self.adblock.blocked_count(),
            self.adblock.rule_line_count(),
        )
    }

    fn render_shields_html(&self) -> String {
        let dark = self.settings.theme == ThemeMode::Dark;
        let (bg, card, border, text, muted, code_bg, btn_bg, accent) = if dark {
            (
                "#202124", "#292a2d", "#3c4043", "#e8eaed", "#9aa0a6", "#303134", "#303134",
                "#8ab4f8",
            )
        } else {
            (
                "#f8f9fa", "#ffffff", "#dadce0", "#202124", "#5f6368", "#f1f3f4", "#e8f0fe",
                "#1a73e8",
            )
        };
        format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Qwikr Shields</title>
<style>body{{margin:0;padding:36px;background:{bg};color:{text};font-family:"Segoe UI",system-ui,sans-serif}}
.box{{max-width:660px;margin:0 auto;background:{card};border:1px solid {border};border-radius:12px;padding:24px}}
li{{margin:9px 0}}code{{background:{code_bg};padding:2px 6px;border-radius:4px}}
.btn{{display:inline-block;margin-top:12px;padding:9px 16px;border-radius:8px;background:{btn_bg};color:{accent};border:1px solid {border};text-decoration:none;font-size:13px;font-weight:600}}</style></head><body><div class="box">
<h2>Qwikr Shields &amp; Privacy</h2>
<ul>
<li><strong>adblock-rust Engine:</strong> Active ({} filter lines, {} custom files)</li>
<li><strong>Requests Blocked:</strong> {} | <strong>Allowed:</strong> {}</li>
<li><strong>HTTPS-Only Upgrades:</strong> {}</li>
<li><strong>Tracking Parameter Stripping:</strong> {}</li>
<li><strong>Global Privacy Control (GPC):</strong> {}</li>
<li><strong>Telemetry &amp; Crash Uploads:</strong> Disabled</li>
</ul>
<a class="btn" href="qwikr://update-filters">Download / Update EasyList &amp; EasyPrivacy</a>
<p style="color:{muted};font-size:13px;margin-top:14px">Drop custom EasyList/EasyPrivacy <code>.txt</code> files into <code>{}</code> to load them automatically.</p>
</div></body></html>"#,
            self.adblock.rule_line_count(),
            self.adblock.custom_list_count(),
            self.adblock.blocked_count(),
            self.adblock.allowed_count(),
            self.settings.privacy.https_only,
            self.settings.privacy.strip_tracking_params,
            self.settings.privacy.send_global_privacy_control,
            html_escape(&self.store.filters_dir().display().to_string()),
        )
    }

    fn render_settings_html(&self) -> String {
        let dark = self.settings.theme == ThemeMode::Dark;
        let (
            scheme,
            bg,
            card,
            border,
            text,
            muted,
            nav_hover,
            pill_bg,
            accent,
            accent_bg,
            code_bg,
            ok_fg,
            ok_bg,
        ) = if dark {
            (
                "dark",
                "#202124",
                "#292a2d",
                "#3c4043",
                "#e8eaed",
                "#9aa0a6",
                "#2c2e33",
                "#303134",
                "#8ab4f8",
                "rgba(138,180,248,.16)",
                "#303134",
                "#81c995",
                "rgba(129,201,149,.16)",
            )
        } else {
            (
                "light", "#f1f3f4", "#ffffff", "#dadce0", "#202124", "#5f6368", "#e8eaed",
                "#f1f3f4", "#0b57d0", "#e8f0fe", "#f1f3f4", "#137333", "#e6f4ea",
            )
        };

        let btn = |href: &str, label: &str, active: bool| {
            let style = if active {
                format!(
                    "background:{accent_bg};border-color:{accent};color:{accent};font-weight:600"
                )
            } else {
                format!("background:{pill_bg};border-color:{border};color:{text}")
            };
            format!("<a class='btn' style='{style}' href='{href}'>{label}</a>")
        };

        let toggle_row = |key: &str, title: &str, desc: &str, enabled: bool| {
            let (lbl, st) = if enabled {
                (
                    "ON",
                    format!("background:{accent};color:#fff;border-color:{accent}"),
                )
            } else {
                (
                    "OFF",
                    format!("background:{pill_bg};color:{muted};border-color:{border}"),
                )
            };
            format!(
                "<div class='item'><div><div class='it-title'>{title}</div><div class='it-desc'>{desc}</div></div><a class='toggle' style='{st}' href='qwikr://toggle-privacy?key={key}'>{lbl}</a></div>"
            )
        };

        let profiles_html = self
            .tabs
            .containers()
            .iter()
            .filter(|c| !c.ephemeral)
            .map(|c| {
                let active = c.id == self.settings.default_container_id;
                let badge = if active {
                    format!("<span class='badge' style='color:{ok_fg};background:{ok_bg}'>Default</span>")
                } else {
                    format!("<a class='btn' href='qwikr://set-profile?id={}'>Set Default</a>", c.id)
                };
                format!(
                    "<div class='item'><div class='prof'><span class='dot' style='background:#{:06x}'></span><div><div class='it-title'>{}</div><div class='it-desc'>Isolated cookies, storage &amp; cache</div></div></div>{badge}</div>",
                    c.accent_rgb,
                    html_escape(&c.name),
                )
            })
            .collect::<Vec<_>>()
            .join("");

        let priv_cfg = &self.settings.privacy;
        let hib = self.settings.hibernate_after_secs;
        let version = env!("CARGO_PKG_VERSION");

        format!(
            r##"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Settings</title>
<style>
:root{{color-scheme:{scheme}}}
*{{box-sizing:border-box}}
body{{margin:0;background:{bg};color:{text};font-family:"Segoe UI",system-ui,sans-serif}}
.layout{{display:flex;min-height:100vh}}
.nav{{width:240px;flex-shrink:0;padding:24px 12px;position:sticky;top:0;height:100vh;overflow-y:auto}}
.nav h1{{font-size:20px;font-weight:600;margin:0 12px 18px}}
.nav a{{display:block;padding:9px 14px;border-radius:999px;color:{text};text-decoration:none;font-size:13.5px;margin-bottom:2px}}
.nav a:hover{{background:{nav_hover}}}
.main{{flex:1;max-width:780px;padding:28px 32px 60px}}
.sec{{margin-bottom:26px}}
.sec h2{{font-size:14.5px;font-weight:600;margin:0 0 10px 4px;color:{muted};text-transform:uppercase;letter-spacing:.03em}}
.card{{background:{card};border:1px solid {border};border-radius:12px;overflow:hidden}}
.item{{display:flex;align-items:center;justify-content:space-between;gap:16px;padding:14px 18px;border-bottom:1px solid {border}}}
.item:last-child{{border-bottom:none}}
.it-title{{font-size:14px;font-weight:500}}
.it-desc{{font-size:12.5px;color:{muted};margin-top:2px}}
.row{{display:flex;gap:8px;flex-wrap:wrap}}
.btn{{display:inline-block;padding:7px 13px;border-radius:8px;border:1px solid {border};text-decoration:none;font-size:13px;color:{text};background:{pill_bg}}}
.btn:hover{{border-color:{accent}}}
.toggle{{display:inline-block;min-width:54px;text-align:center;padding:5px 12px;border-radius:999px;border:1px solid;text-decoration:none;font-size:12px;font-weight:600}}
.prof{{display:flex;align-items:center;gap:12px}}
.dot{{width:12px;height:12px;border-radius:50%;flex-shrink:0}}
.badge{{font-size:12px;font-weight:600;padding:4px 10px;border-radius:999px}}
code{{background:{code_bg};padding:2px 6px;border-radius:4px;font-size:12px}}
</style></head><body><div class="layout">
<nav class="nav">
  <h1>Settings</h1>
  <a href="#profiles">You &amp; profiles</a>
  <a href="#appearance">Appearance</a>
  <a href="#search">Search engine</a>
  <a href="#privacy">Privacy &amp; security</a>
  <a href="#performance">Performance</a>
  <a href="#startup">On startup</a>
  <a href="#system">System &amp; about</a>
</nav>
<main class="main">
  <section id="profiles" class="sec"><h2>You &amp; Profiles</h2><div class="card">{profiles_html}</div></section>
  <section id="appearance" class="sec"><h2>Appearance</h2><div class="card">
    <div class="item"><div><div class="it-title">Theme</div><div class="it-desc">Synced with window chrome and websites</div></div>
      <div class="row">{}{}</div></div>
    <div class="item"><div><div class="it-title">Tab strip layout</div><div class="it-desc">Chrome horizontal tabs by default, or toggle vertical sidebar (Ctrl+B)</div></div>
      <div class="row">{}{}</div></div>
  </div></section>
  <section id="search" class="sec"><h2>Search Engine</h2><div class="card">
    <div class="item"><div><div class="it-title">Default address bar search</div><div class="it-desc">Current: {}</div></div>
      <div class="row">{}{}{}{}</div></div>
  </div></section>
  <section id="privacy" class="sec"><h2>Privacy &amp; Security</h2><div class="card">
    {}
    {}
    {}
    {}
    {}
    {}
    <div class="item"><div><div class="it-title">Adblocker &amp; filter lists</div><div class="it-desc">adblock-rust ({} lines, {} custom files, {} blocked)</div></div>
      <a class="btn" href="qwikr://shields">Open Shields</a></div>
    <div class="item"><div><div class="it-title">Delete browsing data</div><div class="it-desc">Clear saved session tabs or local bookmarks immediately</div></div>
      <div class="row"><a class="btn" href="qwikr://action?clear-session">Clear Session</a><a class="btn" href="qwikr://action?clear-bookmarks">Clear Bookmarks</a></div></div>
  </div></section>
  <section id="performance" class="sec"><h2>Performance</h2><div class="card">
    <div class="item"><div><div class="it-title">Memory Saver (tab hibernation)</div><div class="it-desc">Release RAM from idle unpinned background tabs</div></div>
      <div class="row">{}{}{}{}{}</div></div>
  </div></section>
  <section id="startup" class="sec"><h2>On Startup</h2><div class="card">
    <div class="item"><div><div class="it-title">When Qwikr starts</div><div class="it-desc">Choose whether to restore open tabs or start fresh</div></div>
      <div class="row">{}{}</div></div>
  </div></section>
  <section id="system" class="sec"><h2>System &amp; About Qwikr</h2><div class="card">
    <div class="item"><div><div class="it-title">Qwikr v{version}</div><div class="it-desc">Windows 10/11 native Rust shell &bull; Zero telemetry</div></div><span class="badge" style="color:{ok_fg};background:{ok_bg}">Up to date</span></div>
    <div class="item"><div><div class="it-title">Windows OS Hardening</div><div class="it-desc">AppContainer: {} &bull; Job Kill-on-Close: {} &bull; EcoQoS: {}</div></div></div>
    <div class="item"><div><div class="it-title">Local Profile Directory</div><div class="it-desc"><code>{}</code></div></div></div>
  </div></section>
</main></div></body></html>"##,
            btn("qwikr://set-theme?mode=light", "Light", !dark),
            btn("qwikr://set-theme?mode=dark", "Dark", dark),
            btn(
                "qwikr://set-layout?mode=horizontal",
                "Horizontal (Chrome)",
                !self.settings.show_vertical_sidebar
            ),
            btn(
                "qwikr://set-layout?mode=vertical",
                "Vertical Sidebar",
                self.settings.show_vertical_sidebar
            ),
            self.settings.search_engine.label(),
            btn(
                "qwikr://set-search?engine=duckduckgo",
                "DuckDuckGo",
                self.settings.search_engine == SearchEngine::DuckDuckGo
            ),
            btn(
                "qwikr://set-search?engine=brave",
                "Brave Search",
                self.settings.search_engine == SearchEngine::BraveSearch
            ),
            btn(
                "qwikr://set-search?engine=startpage",
                "Startpage",
                self.settings.search_engine == SearchEngine::Startpage
            ),
            btn(
                "qwikr://set-search?engine=google",
                "Google",
                self.settings.search_engine == SearchEngine::Google
            ),
            toggle_row(
                "https_only",
                "HTTPS-Only Mode",
                "Upgrade remote http:// URLs to https:// (localhost exempt)",
                priv_cfg.https_only
            ),
            toggle_row(
                "strip_tracking_params",
                "Strip tracking parameters",
                "Remove utm_*, fbclid, gclid and similar tokens",
                priv_cfg.strip_tracking_params
            ),
            toggle_row(
                "block_third_party_cookies",
                "Block third-party cookies",
                "Prevent cross-site cookie tracking",
                priv_cfg.block_third_party_cookies
            ),
            toggle_row(
                "partition_storage_by_site",
                "Partition storage by site",
                "Isolate site storage per top-level site & container",
                priv_cfg.partition_storage_by_site
            ),
            toggle_row(
                "send_global_privacy_control",
                "Global Privacy Control (GPC)",
                "Send Sec-GPC: 1 header & navigator.globalPrivacyControl",
                priv_cfg.send_global_privacy_control
            ),
            toggle_row(
                "randomize_fingerprint_surfaces",
                "Fingerprint protection",
                "Reduce cross-site browser fingerprinting",
                priv_cfg.randomize_fingerprint_surfaces
            ),
            self.adblock.rule_line_count(),
            self.adblock.custom_list_count(),
            self.adblock.blocked_count(),
            btn("qwikr://set-hibernate?secs=0", "Off", hib == 0),
            btn("qwikr://set-hibernate?secs=60", "1m", hib == 60),
            btn("qwikr://set-hibernate?secs=300", "5m", hib == 300),
            btn("qwikr://set-hibernate?secs=900", "15m", hib == 900),
            btn("qwikr://set-hibernate?secs=1800", "30m", hib == 1800),
            btn(
                "qwikr://set-startup?mode=restore",
                "Continue where you left off",
                self.settings.restore_last_session
            ),
            btn(
                "qwikr://set-startup?mode=newtab",
                "Open New Tab page",
                !self.settings.restore_last_session
            ),
            self.windows_profile.app_container_isolation,
            self.windows_profile.job_object_kill_on_close,
            self.windows_profile.eco_qos_background_tabs,
            html_escape(&self.store.root_dir().display().to_string()),
        )
    }
}

fn fallback_title_from_url(url: &str) -> String {
    if url == "qwikr://newtab" {
        return String::from("New Tab");
    }
    if url == "qwikr://shields" {
        return String::from("Qwikr Shields");
    }
    if url == "qwikr://settings" {
        return String::from("Settings");
    }
    let trimmed = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let host = trimmed.split('/').next().unwrap_or(trimmed);
    if host.is_empty() {
        String::from("New Tab")
    } else {
        host.to_string()
    }
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hibernates_only_idle_unpinned_background_tabs() {
        let mut mgr = TabManager::new();
        let t1 = mgr.open_tab("https://rust-lang.org", 0, 100);
        let t2 = mgr.open_tab("https://docs.rs", 0, 110);
        let t3 = mgr.open_tab("https://github.com", 0, 200);

        mgr.set_pinned(t1, true);
        let (hibernated, freed) = mgr.hibernate_idle_tabs(500, 300);

        assert_eq!(hibernated, vec![t2]);
        assert_eq!(freed, 64);
        assert_eq!(mgr.tabs()[0].lifecycle, TabLifecycle::BackgroundThrottled);
        assert_eq!(mgr.tabs()[1].lifecycle, TabLifecycle::Hibernated);
        assert_eq!(mgr.tabs()[2].lifecycle, TabLifecycle::Active);
        assert_eq!(mgr.total_estimated_ram_mib(), 128);

        assert!(mgr.activate_tab(t2, 505));
        assert_eq!(mgr.active_tab_id(), Some(t2));
        assert_eq!(mgr.tabs()[1].lifecycle, TabLifecycle::Active);
        assert_eq!(mgr.tabs()[2].lifecycle, TabLifecycle::BackgroundThrottled);
        assert!(t3 > t2);
    }

    #[test]
    fn private_ephemeral_tabs_are_excluded_from_saved_session() {
        let mut mgr = TabManager::new();
        mgr.open_tab("https://rust-lang.org", 0, 10);
        mgr.open_tab("https://secret.example", 3, 20);
        let session = mgr.export_session();
        assert_eq!(session.len(), 1);
        assert_eq!(session[0].url, "https://rust-lang.org");
    }

    #[test]
    fn runtime_blocks_tracker_and_renders_internal_pages() {
        let temp_dir = std::env::temp_dir().join(format!("qwikr-test-{}", std::process::id()));
        let mut rt = QwikrRuntime::with_store(temp_dir.clone());

        let clean = rt.evaluate_navigation(
            "http://example.com/article?id=42&utm_source=newsletter",
            None,
            ResourceKind::Document,
        );
        assert_eq!(
            clean,
            NavigationDecision::Proceed(SanitizedUrl {
                url: String::from("https://example.com/article?id=42"),
                upgraded_to_https: true,
                stripped_param_count: 1,
            })
        );

        let blocked = rt.evaluate_navigation(
            "https://www.google-analytics.com/analytics.js",
            Some("https://example.com/article?id=42"),
            ResourceKind::Script,
        );
        assert!(matches!(blocked, NavigationDecision::Blocked { .. }));
        assert!(rt.render_internal_page("qwikr://newtab").is_some());
        assert!(rt.handle_internal_action("qwikr://toggle-privacy?key=https_only"));
        assert!(!rt.settings.privacy.https_only);
        assert!(!rt.privacy.config().https_only);
        assert!(rt.handle_internal_action("qwikr://set-hibernate?secs=900"));
        assert_eq!(rt.settings.hibernate_after_secs, 900);
        assert!(rt.handle_internal_action("qwikr://set-startup?mode=newtab"));
        assert!(!rt.settings.restore_last_session);
        assert!(rt.handle_internal_action("qwikr://set-profile?id=1"));
        assert_eq!(rt.settings.default_container_id, 1);
        assert!(rt.handle_internal_action("qwikr://set-layout?mode=vertical"));
        assert!(rt.settings.show_vertical_sidebar);

        let _ = fs::remove_dir_all(temp_dir);
    }
}
