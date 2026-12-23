# Qwikr Roadmap

## Phase 1: Foundation & Core Engines (Shipped)
- [x] Cargo workspace structure (`qwikr-core`, `qwikr-adblock`, `qwikr-privacy`, `qwikr-windows`, `qwikr-app`)
- [x] `TabManager` with vertical tabs, container assignments, and automatic tab hibernation state machine
- [x] Native `adblock-rust` (`adblock 0.13`) engine with EasyList/EasyPrivacy matching, cosmetic CSS hiding, and per-host Shields toggle
- [x] `PrivacyGuard` (HTTPS-Only upgrader, tracking query-param stripper, Omnibox search routing, storage partition keys)
- [x] GitHub Actions CI pipeline on `windows-latest`

## Phase 2: Windows 10/11 Native GUI Shell + WebView2 Interception (Shipped)
- [x] Native Win32 dark-mode vertical-tab window (`qwikr-app`) with Per-Monitor V2 DPI manifest
- [x] `WebView2` integration via `webview2-com` + `windows` crates
- [x] Live `ICoreWebView2::add_WebResourceRequested` interception wired to `qwikr-adblock`
- [x] Per-container isolated `CoreWebView2Environment` user-data directories + ephemeral `Private` cleanup
- [x] Built-in `qwikr://newtab`, `qwikr://shields`, and `qwikr://settings` pages + local bookmarks & session restore

## Phase 3: OS Sandboxing, Memory Trimming & EcoQoS (Shipped)
- [x] Live Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) + `SetProcessInformation` EcoQoS throttling (`qwikr-windows`)
- [x] Real tab process working-set trimming (`SetProcessWorkingSetSizeEx`) + live `ICoreWebView2Controller::Close()` hibernation

## Phase 4: Pure-Rust Servo Engine Backend (Planned)
- [ ] Optional `servo` (`WebRender` + `Stylo` + `wgpu` D3D12) backend implementing `BrowserEngine`
- [ ] User-selectable per-tab or global engine mode (Pure-Rust Servo vs. WebView2 compatibility)
