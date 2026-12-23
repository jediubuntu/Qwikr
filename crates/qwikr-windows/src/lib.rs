//! Windows 10 and Windows 11 OS integration for Qwikr.
//!
//! Provides Job Object lifecycle containment, EcoQoS efficiency throttling,
//! process working-set trimming, Per-Monitor V2 DPI awareness, DWM dark mode,
//! and hardened Chromium/WebView2 & Servo runtime flags.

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

    /// Joins hardened WebView2 CLI flags into a single argument string.
    pub fn webview2_args_string(&self) -> String {
        self.webview2_browser_args().join(" ")
    }

    /// Returns graphics/process configuration defaults for the pure-Rust Servo backend on Windows.
    pub fn servo_windows_args(&self) -> Vec<&'static str> {
        vec![
            "--pref=dom_webgpu_enabled=true",
            "--pref=gfx_webrender_enabled=true",
        ]
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod win32 {
    use std::ffi::c_void;
    use std::mem::size_of;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows::Win32::System::Memory::{
        SetProcessWorkingSetSizeEx, SETPROCESSWORKINGSETSIZEEX_FLAGS,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, ProcessPowerThrottling, SetProcessInformation,
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_STATE, PROCESS_SET_INFORMATION, PROCESS_SET_QUOTA,
        PROCESS_TERMINATE,
    };
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };

    /// RAII wrapper around a Windows Job Object configured with `KILL_ON_JOB_CLOSE`.
    pub struct JobGuard {
        handle: HANDLE,
    }

    impl JobGuard {
        /// Creates an anonymous Windows Job Object that terminates assigned child processes
        /// if the parent browser process exits or crashes.
        pub fn new_kill_on_close() -> Option<Self> {
            // SAFETY: Passing null security attributes and name creates a private kernel job object.
            let handle = unsafe { CreateJobObjectW(None, None) }.ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            // SAFETY: `info` is stack-allocated and matches `JobObjectExtendedLimitInformation`.
            let ok = unsafe {
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast::<c_void>(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };

            if ok.is_err() {
                // SAFETY: `handle` is valid and owned by this function on error.
                unsafe {
                    let _ = CloseHandle(handle);
                }
                return None;
            }

            Some(Self { handle })
        }

        /// Assigns an external process ID (e.g., WebView2 browser/renderer process) to this Job Object.
        pub fn assign_pid(&self, pid: u32) -> bool {
            if pid == 0 {
                return false;
            }
            // SAFETY: Requests minimal rights needed to assign the PID to the Job Object.
            let opened = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) };
            let Ok(proc_handle) = opened else {
                return false;
            };
            // SAFETY: Both `self.handle` and `proc_handle` are valid kernel handles.
            let assigned = unsafe { AssignProcessToJobObject(self.handle, proc_handle) }.is_ok();
            // SAFETY: Closes temporary process handle.
            unsafe {
                let _ = CloseHandle(proc_handle);
            }
            assigned
        }
    }

    impl Drop for JobGuard {
        fn drop(&mut self) {
            if !self.handle.is_invalid() {
                // SAFETY: Owned kernel job handle closed once on drop.
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }

    /// Enables Windows 10/11 Per-Monitor V2 DPI awareness before window creation.
    pub fn enable_per_monitor_dpi() {
        // SAFETY: Standard Win32 DPI initialization call.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    /// Configures Windows 11 rounded corners, border tint, and 1px shadow frame for Light or Dark mode.
    pub fn apply_window_chrome(hwnd: HWND, dark: bool) {
        let dark_flag: i32 = if dark { 1 } else { 0 };
        let round: i32 = DWMWCP_ROUND.0;
        let border_color: u32 = if dark { 0x003B_2C27 } else { 0x00DF_D7D2 };
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 1,
            cyBottomHeight: 0,
        };
        // SAFETY: `hwnd` is a valid window handle and attribute pointers match expected DWORD sizes.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark_flag).cast::<c_void>(),
                size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const round).cast::<c_void>(),
                size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&raw const border_color).cast::<c_void>(),
                size_of::<u32>() as u32,
            );
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        }
    }

    /// Enables dark mode, rounded Windows 11 corners, subtle dark border, and 1px shadow frame.
    pub fn apply_dark_title_bar(hwnd: HWND) {
        apply_window_chrome(hwnd, true);
    }

    /// Toggles Windows 10/11 EcoQoS (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`) for a PID.
    pub fn set_process_eco_qos(pid: u32, enable: bool) -> bool {
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: if enable {
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
        };

        if pid == 0 {
            // SAFETY: Applies to current process pseudo-handle.
            return unsafe {
                SetProcessInformation(
                    GetCurrentProcess(),
                    ProcessPowerThrottling,
                    (&raw const state).cast::<c_void>(),
                    size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
                )
            }
            .is_ok();
        }

        // SAFETY: Opens target PID with minimal `PROCESS_SET_INFORMATION`.
        let opened = unsafe { OpenProcess(PROCESS_SET_INFORMATION, false, pid) };
        let Ok(proc_handle) = opened else {
            return false;
        };
        // SAFETY: `proc_handle` and `state` are valid.
        let ok = unsafe {
            SetProcessInformation(
                proc_handle,
                ProcessPowerThrottling,
                (&raw const state).cast::<c_void>(),
                size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
        }
        .is_ok();
        // SAFETY: Closes opened process handle.
        unsafe {
            let _ = CloseHandle(proc_handle);
        }
        ok
    }

    /// Requests the Windows Memory Manager to trim unused working-set pages for `pid` (0 = current).
    pub fn trim_working_set(pid: u32) -> bool {
        let (handle, owned) = if pid == 0 {
            // SAFETY: Pseudo-handle does not need closing.
            (unsafe { GetCurrentProcess() }, false)
        } else {
            // SAFETY: `PROCESS_SET_QUOTA` is required for `SetProcessWorkingSetSizeEx`.
            let opened = unsafe { OpenProcess(PROCESS_SET_QUOTA, false, pid) };
            let Ok(h) = opened else {
                return false;
            };
            (h, true)
        };

        // SAFETY: Passing `usize::MAX` (`-1`) instructs Windows to empty the working set.
        let ok = unsafe {
            SetProcessWorkingSetSizeEx(
                handle,
                usize::MAX,
                usize::MAX,
                SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
            )
        }
        .is_ok();
        if owned {
            // SAFETY: Closes opened handle.
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
        ok
    }
}

#[cfg(windows)]
pub use win32::{
    apply_dark_title_bar, apply_window_chrome, enable_per_monitor_dpi, set_process_eco_qos,
    trim_working_set, JobGuard,
};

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

    #[cfg(windows)]
    #[test]
    fn job_object_and_working_set_trim_succeed_on_windows() {
        let job = JobGuard::new_kill_on_close();
        assert!(job.is_some());
        assert!(trim_working_set(0));
    }
}
