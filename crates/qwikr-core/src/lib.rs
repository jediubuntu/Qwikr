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

/// User-configurable Qwikr browser settings persisted locally.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QwikrSettings {
    pub search_engine: SearchEngine,
    pub privacy: PrivacyConfig,
    pub hibernate_after_secs: u64,
    pub show_vertical_sidebar: bool,
    pub restore_last_session: bool,
}

impl Default for QwikrSettings {
    fn default() -> Self {
        Self {
            search_engine: SearchEngine::DuckDuckGo,
            privacy: PrivacyConfig::strict(),
            hibernate_after_secs: 300,
            show_vertical_sidebar: true,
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
        let sanitized = self
            .privacy
            .resolve_omnibox_input(raw_input, self.settings.search_engine);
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

    /// Handles internal `qwikr://set-search?engine=...` action links from `qwikr://settings`.
    pub fn handle_internal_action(&mut self, url: &str) -> bool {
        if let Some(engine_name) = url.strip_prefix("qwikr://set-search?engine=") {
            let engine = match engine_name.trim_end_matches('/') {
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
        let bookmarks_html = if self.bookmarks.is_empty() {
            String::from("<p class='muted'>No bookmarks yet. Press <b>Ctrl+D</b> on any page to save it locally.</p>")
        } else {
            self.bookmarks
                .iter()
                .map(|b| {
                    format!(
                        "<a class='chip' href='{}'>{}</a>",
                        html_escape(&b.url),
                        html_escape(&b.title)
                    )
                })
                .collect::<Vec<_>>()
                .join("")
        };

        format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Qwikr New Tab</title>
<style>
:root{{color-scheme:dark}}body{{margin:0;min-height:100vh;background:#0f1117;color:#e5e7eb;font-family:"Segoe UI",system-ui,sans-serif;display:flex;align-items:center;justify-content:center}}
.card{{max-width:720px;width:90%;padding:32px;border-radius:16px;background:#161922;border:1px solid #262b38;box-shadow:0 16px 40px rgba(0,0,0,.45)}}
h1{{margin:0 0 6px;font-size:28px;font-weight:700;color:#fff}}
.sub{{color:#9ca3af;margin:0 0 24px;font-size:14px}}
.stats{{display:grid;grid-template-columns:repeat(3,1fr);gap:12px;margin-bottom:24px}}
.stat{{background:#0f1117;border:1px solid #232836;border-radius:10px;padding:14px}}
.val{{font-size:22px;font-weight:700;color:#38bdf8}}.lbl{{font-size:12px;color:#9ca3af;margin-top:4px}}
.chips{{display:flex;flex-wrap:wrap;gap:8px;margin-top:10px}}
.chip{{padding:8px 12px;border-radius:8px;background:#1f2430;color:#e5e7eb;text-decoration:none;border:1px solid #2e3445;font-size:13px}}
.chip:hover{{border-color:#38bdf8}}
.muted{{color:#9ca3af;font-size:13px}}
.kbd{{display:inline-block;padding:2px 6px;background:#232836;border-radius:4px;font-size:12px;color:#cbd5e1}}
</style></head><body><div class="card">
<h1>Qwikr</h1>
<p class="sub">Lightweight, Zero-Telemetry Windows 10/11 Browser &bull; Search via {}</p>
<div class="stats">
  <div class="stat"><div class="val">{}</div><div class="lbl">Ads & Trackers Blocked</div></div>
  <div class="stat"><div class="val">{}</div><div class="lbl">Active Rules Loaded</div></div>
  <div class="stat"><div class="val">0</div><div class="lbl">Telemetry Bytes Sent</div></div>
</div>
<div><strong>Local Bookmarks</strong><div class="chips">{}</div></div>
<p class="muted" style="margin-top:24px">Shortcuts: <span class="kbd">Ctrl+T</span> New Tab &bull; <span class="kbd">Ctrl+Shift+P</span> Private &bull; <span class="kbd">Ctrl+L</span> Address Bar &bull; <span class="kbd">Ctrl+B</span> Toggle Sidebar &bull; <span class="kbd">Ctrl+W</span> Close Tab</p>
</div></body></html>"#,
            self.settings.search_engine.label(),
            self.adblock.blocked_count(),
            self.adblock.rule_line_count(),
            bookmarks_html
        )
    }

    fn render_shields_html(&self) -> String {
        format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Qwikr Shields</title>
<style>body{{margin:0;padding:36px;background:#0f1117;color:#e5e7eb;font-family:"Segoe UI",system-ui,sans-serif}}
.box{{max-width:680px;margin:0 auto;background:#161922;border:1px solid #262b38;border-radius:14px;padding:24px}}
li{{margin:8px 0;color:#cbd5e1}}</style></head><body><div class="box">
<h2>Qwikr Shields & Privacy Status</h2>
<ul>
<li><strong>adblock-rust Engine:</strong> Active ({} filter lines, {} custom files)</li>
<li><strong>Requests Blocked:</strong> {} | <strong>Allowed:</strong> {}</li>
<li><strong>HTTPS-Only Upgrades:</strong> {}</li>
<li><strong>Tracking Parameter Stripping:</strong> {}</li>
<li><strong>Global Privacy Control (GPC):</strong> {}</li>
<li><strong>Telemetry & Crash Uploads:</strong> Disabled</li>
</ul>
<p style="color:#9ca3af;font-size:13px">Drop any EasyList/EasyPrivacy <code>.txt</code> files into <code>{}</code> to load custom filter lists automatically.</p>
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
        let engine_btn = |key: &str, eng: SearchEngine| {
            let active = if self.settings.search_engine == eng {
                "border-color:#38bdf8;color:#38bdf8"
            } else {
                "border-color:#2e3445;color:#e5e7eb"
            };
            format!(
                "<a class='btn' style='{active}' href='qwikr://set-search?engine={key}'>{}</a>",
                eng.label()
            )
        };
        format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Qwikr Settings</title>
<style>body{{margin:0;padding:36px;background:#0f1117;color:#e5e7eb;font-family:"Segoe UI",system-ui,sans-serif}}
.box{{max-width:680px;margin:0 auto;background:#161922;border:1px solid #262b38;border-radius:14px;padding:24px}}
.row{{display:flex;gap:8px;flex-wrap:wrap;margin:10px 0 18px}}
.btn{{padding:8px 14px;border-radius:8px;background:#1f2430;border:1px solid #2e3445;text-decoration:none;font-size:13px}}
code{{background:#232836;padding:2px 6px;border-radius:4px}}</style></head><body><div class="box">
<h2>Qwikr Local Settings</h2>
<p><strong>Search Engine:</strong> {}</p>
<div class="row">{}{}{}{}</div>
<p><strong>Tab Hibernation Threshold:</strong> {} seconds</p>
<p><strong>Windows AppContainer &amp; Job Objects:</strong> {} / {}</p>
<p><strong>Windows EcoQoS Background Throttling:</strong> {}</p>
<p><strong>Local Data Directory:</strong> <code>{}</code></p>
</div></body></html>"#,
            self.settings.search_engine.label(),
            engine_btn("duckduckgo", SearchEngine::DuckDuckGo),
            engine_btn("brave", SearchEngine::BraveSearch),
            engine_btn("startpage", SearchEngine::Startpage),
            engine_btn("google", SearchEngine::Google),
            self.settings.hibernate_after_secs,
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

        let _ = fs::remove_dir_all(temp_dir);
    }
}
