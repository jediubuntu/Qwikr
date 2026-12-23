//! Windows 10 and Windows 11 OS integration profiles for Qwikr.
//!
//! Defines AppContainer/Job-Object sandboxing boundaries, EcoQoS background
//! throttling settings, and hardened arguments for the WebView2 and Servo backends.

/// Minimum supported Windows build baseline (Windows 10 1809+ / Windows 11).
pub const MIN_WINDOWS_BUILD: u32 = 17763;

/// OS-level isolation and power-management settings for Qwikr on Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsHardeningProfile {
    /// Enforce Windows AppContainer isolation for untrusted renderer processes.
    pub app_container_isolation: bool,
    /// Terminate all child renderer/GPU/network processes when the main window closes.
    pub job_object_kill_on_close: bool,
    /// Soft memory ceiling per renderer process in MiB before triggering hibernation.
    pub renderer_memory_limit_mib: usize,
    /// Apply Windows EcoQoS (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`) to background tabs.
    pub eco_qos_background_tabs: bool,
    /// Trim process working set when a tab transitions to `Hibernated`.
    pub trim_working_set_on_hibernate: bool,
    /// Disable telemetry, crash uploads, and cloud URL reputation lookups.
    pub disable_os_cloud_lookups: bool,
}

impl Default for WindowsHardeningProfile {
    fn default() -> Self {
        Self::windows_10_11_default()
    }
}

impl WindowsHardeningProfile {
    /// Recommended Windows 10 & Windows 11 security + lightweight efficiency profile.
    pub fn windows_10_11_default() -> Self {
        Self {
            app_container_isolation: true,
            job_object_kill_on_close: true,
            renderer_memory_limit_mib: 512,
            eco_qos_background_tabs: true,
            trim_working_set_on_hibernate: true,
            disable_os_cloud_lookups: true,
        }
    }

    /// Generates hardened Chromium/WebView2 command-line flags that strip telemetry,
    /// Edge promotional surfaces, and background networking while keeping D3D12/Site Isolation.
    pub fn webview2_browser_args(&self) -> Vec<&'static str> {
        let mut args = vec![
            "--disable-background-networking",
            "--disable-breakpad",
            "--disable-domain-reliability",
            "--disable-sync",
            "--no-first-run",
            "--no-default-browser-check",
            "--site-per-process",
            "--disable-features=msEdgeShopping,msEdgeSidebar,msEdgeHubApps,InterestFeedV2,OptimizationHints",
        ];

        if self.disable_os_cloud_lookups {
            args.push("--disable-client-side-phishing-detection");
            args.push("--safebrowsing-disable-auto-update");
        }

        if self.eco_qos_background_tabs {
            args.push("--enable-features=UseEcoQoSForBackgroundProcess");
        }

        args
    }

    /// Returns graphics/process configuration defaults for the pure-Rust Servo backend on Windows.
    pub fn servo_windows_args(&self) -> Vec<&'static str> {
        vec![
            "--pref=dom_webgpu_enabled=true",
            "--pref=gfx_webrender_enabled=true",
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profile_enables_windows_protections() {
        let profile = WindowsHardeningProfile::windows_10_11_default();
        assert!(profile.app_container_isolation);
        assert!(profile.job_object_kill_on_close);
        assert!(profile.eco_qos_background_tabs);
        assert!(profile.disable_os_cloud_lookups);
    }

    #[test]
    fn webview2_args_strip_telemetry_and_enable_site_isolation() {
        let args = WindowsHardeningProfile::default().webview2_browser_args();
        assert!(args.contains(&"--site-per-process"));
        assert!(args.contains(&"--disable-background-networking"));
        assert!(args.contains(&"--enable-features=UseEcoQoSForBackgroundProcess"));
    }
}
