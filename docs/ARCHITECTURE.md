# Qwikr Architecture (Windows 10 & Windows 11)

## 1. High-Level System Architecture

```mermaid
flowchart TD
    UI["Qwikr Shell (Vertical Tabs, Omnibox, Zero Bloat)"]
    Core["qwikr-core (Tab Lifecycle, Hibernation, Containers)"]
    Privacy["qwikr-privacy (HTTPS-Only, Query Stripper, Cookie Partitioning)"]
    Adblock["qwikr-adblock (Network & Cosmetic Filter Engine)"]
    Win["qwikr-windows (AppContainer, Job Objects, EcoQoS, Working-Set Trim)"]
    E1["Backend A: Windows WebView2 (Daily-Driver Speed & Compatibility)"]
    E2["Backend B: Servo Pure-Rust Engine (Stylo + WebRender + wgpu D3D12)"]

    UI --> Core
    Core --> Privacy
    Core --> Adblock
    Core --> Win
    Core --> E1
    Core --> E2
```

## 2. Why This Stack Wins on Windows 10 & 11

### Performance & Lightweight Footprint
* **Pre-fetch ad/tracker elimination:** Blocking third-party ad networks and analytics scripts in `qwikr-adblock` before network fetch prevents heavy JS execution and DOM bloat.
* **Tab Hibernation (`TabLifecycle`):** Background tabs past idle threshold transition from `Active` to `BackgroundThrottled` to `Hibernated`, preserving URL, title, and container ID while releasing renderer RAM.
* **Windows EcoQoS (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`):** Background tab processes are marked as efficiency-mode targets on Windows 10 (21H2+) and Windows 11 to preserve laptop battery and thermals.

### Privacy & No-Ads Defaults
* **Strict HTTPS-Only mode:** Automatic `http://` to `https://` upgrades with explicit local-loopback exemptions (`localhost`, `127.0.0.1`, `[::1]`).
* **Tracking Parameter Stripping:** Removes known tracking parameters (`utm_*`, `fbclid`, `gclid`, `mc_cid`, `mc_eid`, `igshid`, etc.) before navigation.
* **Container & Cookie Partitioning:** Every storage/cookie lookup is keyed by `(ContainerId, top_level_site)` so third-party embeds cannot correlate sessions across websites.
* **Zero Telemetry:** No crash-report uploads, no usage analytics, no sponsored tiles, no wallet/AI/VPN services.

### Windows Security Model
* **Job Objects (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` + process/memory caps):** Ensures child processes cannot outlive the browser shell or exhaust host RAM.
* **AppContainer Sandboxing:** Isolates untrusted renderer processes from user documents, registry keys, and higher-integrity desktop windows.
* **WebView2 Hardening Flags:** Disables SmartScreen cloud URL lookups, Edge telemetry, shopping/rewards/Bing surfaces, and third-party cookies in the daily-driver backend.
