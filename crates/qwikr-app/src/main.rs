//! Qwikr entrypoint (Phase 1 runtime diagnostics & privacy/adblock pipeline check).

use qwikr_adblock::ResourceKind;
use qwikr_core::{EngineKind, NavigationDecision, QwikrRuntime};
use qwikr_privacy::StoragePartitionKey;

fn main() {
    let mut runtime = QwikrRuntime::default();

    println!(
        "Qwikr v{} (Windows 10/11 | Default Engine: {:?})",
        env!("CARGO_PKG_VERSION"),
        EngineKind::WebView2
    );
    println!(
        "Privacy: telemetry={}, https_only={}, adblock_domains={}",
        runtime.privacy.config().telemetry_enabled,
        runtime.privacy.config().https_only,
        runtime.adblock.domain_rule_count()
    );
    println!(
        "Windows Hardening: app_container={}, eco_qos={}, job_kill_on_close={}",
        runtime.windows_profile.app_container_isolation,
        runtime.windows_profile.eco_qos_background_tabs,
        runtime.windows_profile.job_object_kill_on_close
    );

    if let NavigationDecision::Proceed(sanitized) = runtime.evaluate_navigation(
        "http://www.rust-lang.org/?utm_source=demo",
        None,
        ResourceKind::Document,
    ) {
        let tab_id = runtime.tabs.open_tab(&sanitized.url, 0, 100);
        let partition = StoragePartitionKey::new(0, "www.rust-lang.org");
        println!("Opened Tab #{tab_id} -> {} (partition: {:?})", sanitized.url, partition);
    }

    let tracker_check = runtime.evaluate_navigation(
        "https://stats.g.doubleclick.net/collect",
        Some("https://www.rust-lang.org/"),
        ResourceKind::XmlHttpRequest,
    );
    println!("Tracker check result: {tracker_check:?}");
}
