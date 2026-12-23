//! Qwikr browser binary entrypoint for Windows 10 and Windows 11.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod webview_host;

use qwikr_adblock::ResourceKind;
use qwikr_core::{EngineKind, NavigationDecision, QwikrRuntime};
use qwikr_privacy::StoragePartitionKey;

fn main() {
    let self_check = std::env::args().any(|arg| arg == "--self-check");
    if self_check {
        let code = run_self_check();
        std::process::exit(code);
    }

    #[cfg(windows)]
    {
        let code = ui::run_browser_gui();
        std::process::exit(code);
    }

    #[cfg(not(windows))]
    {
        let code = run_self_check();
        std::process::exit(code);
    }
}

fn run_self_check() -> i32 {
    let temp_dir = std::env::temp_dir().join(format!("qwikr-selfcheck-{}", std::process::id()));
    let mut runtime = QwikrRuntime::with_store(temp_dir.clone());

    println!(
        "Qwikr v{} (Windows 10/11 | Default Engine: {:?})",
        env!("CARGO_PKG_VERSION"),
        EngineKind::WebView2
    );
    println!(
        "Privacy: telemetry={}, https_only={}, rules={}",
        runtime.privacy.config().telemetry_enabled,
        runtime.privacy.config().https_only,
        runtime.adblock.rule_line_count()
    );
    println!(
        "Windows Hardening: app_container={}, eco_qos={}, job_kill_on_close={}",
        runtime.windows_profile.app_container_isolation,
        runtime.windows_profile.eco_qos_background_tabs,
        runtime.windows_profile.job_object_kill_on_close
    );

    let clean = runtime.evaluate_navigation(
        "http://www.rust-lang.org/?utm_source=selfcheck",
        None,
        ResourceKind::Document,
    );
    assert!(matches!(clean, NavigationDecision::Proceed(_)));

    let blocked = runtime.evaluate_navigation(
        "https://stats.g.doubleclick.net/collect",
        Some("https://www.rust-lang.org/"),
        ResourceKind::XmlHttpRequest,
    );
    assert!(matches!(blocked, NavigationDecision::Blocked { .. }));

    let partition = StoragePartitionKey::new(0, "www.rust-lang.org");
    assert_eq!(partition.top_level_site, "www.rust-lang.org");
    assert!(runtime.render_internal_page("qwikr://newtab").is_some());

    let _ = std::fs::remove_dir_all(temp_dir);
    println!("Self-check passed.");
    0
}
