# Qwikr Roadmap

## Phase 1: Foundation & Core Engines (Current)
- [x] Cargo workspace structure (`qwikr-core`, `qwikr-adblock`, `qwikr-privacy`, `qwikr-windows`, `qwikr-app`)
- [x] `TabManager` with vertical tabs, container assignments, and automatic tab hibernation state machine
- [x] Pure-Rust `AdblockEngine` (domain, suffix, path, and allowlist matching) + EasyList rule parser
- [x] `PrivacyGuard` (HTTPS-Only upgrader, tracking query-param stripper, storage partition keys)
- [x] Windows 10/11 hardening & resource profile definitions (`AppContainer`, `JobObject`, `EcoQoS`, `WebView2` args)
- [x] GitHub Actions CI pipeline on `windows-latest`

## Phase 2: Windows 10/11 Native GUI Shell + WebView2 Interception
- [ ] `winit` + `egui` / Win32 native vertical-tab window (`qwikr-app`)
- [ ] `WebView2` integration via `webview2-com` + `windows` crates
- [ ] Live `ICoreWebView2::add_WebResourceRequested` interception wired to `qwikr-adblock`
- [ ] Per-container isolated `CoreWebView2Environment` user-data directories

## Phase 3: OS Sandboxing, Memory Trimming & Full Filter Lists
- [ ] Live Windows Job Object + `SetProcessInformation` EcoQoS throttling (`qwikr-windows`)
- [ ] Real tab process working-set trimming (`EmptyWorkingSet` / tab reload on focus)
- [ ] Optional `adblock` (`adblock-rust`) backend feature for full EasyList + EasyPrivacy + cosmetic scriptlets
- [ ] Local encrypted bookmarks & history store (zero cloud accounts)

## Phase 4: Pure-Rust Servo Engine Backend
- [ ] Optional `servo` (`WebRender` + `Stylo` + `wgpu` D3D12) backend implementing `BrowserEngine`
- [ ] User-selectable per-tab or global engine mode (Pure-Rust Servo vs. WebView2 compatibility)
