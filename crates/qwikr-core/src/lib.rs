//! Core state, container isolation, tab hibernation, and engine traits for Qwikr.

use qwikr_adblock::{AdblockEngine, FilterVerdict, ResourceKind};
use qwikr_privacy::{PrivacyGuard, SanitizedUrl, StoragePartitionKey};
use qwikr_windows::WindowsHardeningProfile;

/// Rendering backend selected for a tab or Qwikr session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineKind {
    /// Windows 10/11 Evergreen WebView2 (daily-driver speed & web compatibility).
    WebView2,
    /// Pure-Rust Servo engine (Stylo + WebRender + wgpu D3D12).
    Servo,
}

/// Lifecycle state of an open browser tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabLifecycle {
    /// Currently visible and interactive.
    Active,
    /// Background tab throttled via EcoQoS / timer clamping.
    BackgroundThrottled,
    /// Unloaded from renderer memory; restores URL on next focus.
    Hibernated,
}

/// Isolated container profile (Firefox Multi-Account Containers model).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerProfile {
    pub id: u32,
    pub name: String,
    pub ephemeral: bool,
}

impl ContainerProfile {
    /// Default persistent container for standard browsing.
    pub fn default_personal() -> Self {
        Self {
            id: 0,
            name: String::from("Personal"),
            ephemeral: false,
        }
    }

    /// Ephemeral private container whose storage clears on tab/window close.
    pub fn private_ephemeral() -> Self {
        Self {
            id: 1,
            name: String::from("Private"),
            ephemeral: true,
        }
    }
}

/// Metadata tracked for each vertical tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabInfo {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub container_id: u32,
    pub pinned: bool,
    pub lifecycle: TabLifecycle,
    pub last_active_secs: u64,
    pub estimated_ram_mib: usize,
}

/// Backend engine abstraction implemented by `WebView2` and `Servo` adapters.
pub trait BrowserEngine {
    fn engine_kind(&self) -> EngineKind;
    fn open_tab(&mut self, tab_id: u64, url: &str, partition: &StoragePartitionKey);
    fn navigate(&mut self, tab_id: u64, url: &str);
    fn hibernate_tab(&mut self, tab_id: u64);
    fn restore_tab(&mut self, tab_id: u64, url: &str);
}

/// Manages vertical tabs, active focus, containers, and idle tab hibernation.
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
    /// Initializes a `TabManager` with `Personal` and `Private` containers.
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active_tab_id: None,
            next_tab_id: 1,
            containers: vec![
                ContainerProfile::default_personal(),
                ContainerProfile::private_ephemeral(),
            ],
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
            title: String::from("New Tab"),
            url: url.to_string(),
            container_id,
            pinned: false,
            lifecycle: TabLifecycle::Active,
            last_active_secs: now_secs,
            estimated_ram_mib: 64,
        });
        self.active_tab_id = Some(id);
        id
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

    /// Sets or clears the pinned flag on a tab (pinned tabs are never auto-hibernated).
    pub fn set_pinned(&mut self, tab_id: u64, pinned: bool) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.pinned = pinned;
        }
    }

    /// Hibernates unpinned background tabs idle for at least `idle_threshold_secs`.
    /// Returns the number of tabs hibernated and estimated RAM freed in MiB.
    pub fn hibernate_idle_tabs(
        &mut self,
        now_secs: u64,
        idle_threshold_secs: u64,
    ) -> (usize, usize) {
        let mut hibernated = 0usize;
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
                hibernated += 1;
            }
        }

        (hibernated, freed_mib)
    }

    /// Returns all tracked tabs in vertical sidebar order.
    pub fn tabs(&self) -> &[TabInfo] {
        &self.tabs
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

/// Outcome of passing a navigation or subresource URL through Qwikr's privacy & adblock pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigationDecision {
    Proceed(SanitizedUrl),
    Blocked { rule: String },
}

/// Coordinates privacy sanitization, ad/tracker blocking, and Windows hardening policy.
#[derive(Debug)]
pub struct QwikrRuntime {
    pub privacy: PrivacyGuard,
    pub adblock: AdblockEngine,
    pub windows_profile: WindowsHardeningProfile,
    pub tabs: TabManager,
}

impl Default for QwikrRuntime {
    fn default() -> Self {
        Self {
            privacy: PrivacyGuard::default(),
            adblock: AdblockEngine::with_default_rules(),
            windows_profile: WindowsHardeningProfile::windows_10_11_default(),
            tabs: TabManager::new(),
        }
    }
}

impl QwikrRuntime {
    /// Applies privacy sanitization + adblock evaluation before any network connection opens.
    pub fn evaluate_navigation(
        &mut self,
        raw_url: &str,
        initiator_url: Option<&str>,
        kind: ResourceKind,
    ) -> NavigationDecision {
        let sanitized = self.privacy.prepare_navigation_url(raw_url);
        match self.adblock.check_request(&sanitized.url, initiator_url, kind) {
            FilterVerdict::Allow => NavigationDecision::Proceed(sanitized),
            FilterVerdict::Block { rule } => NavigationDecision::Blocked { rule },
        }
    }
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
        let (count, freed) = mgr.hibernate_idle_tabs(500, 300);

        assert_eq!(count, 1);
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
    fn runtime_blocks_tracker_and_sanitizes_clean_url() {
        let mut rt = QwikrRuntime::default();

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
    }
}
