# Qwikr

**Qwikr** is a native **Windows 10 & Windows 11** lightweight, privacy-first web browser written in Rust (~2.9 MB release binary). It combines the strongest architectural ideas from **Chrome**, **Firefox**, **Brave**, and **Lightpanda**—without telemetry, ad bloat, crypto wallets, or forced AI sidebars.

## Key Features (Shipped in v0.2.0)

| Feature | Implementation |
| :--- | :--- |
| **Zero Ads & Trackers by Default** | Brave's **`adblock-rust`** (`adblock 0.13`) wired directly into `ICoreWebView2::add_WebResourceRequested` before network fetch + cosmetic CSS element hiding + per-host Shields toggle (`Shield: N` pill). |
| **Privacy & HTTPS-Only** | Automatic `http://` to `https://` upgrades, tracking query-parameter stripping (`utm_*`, `fbclid`, `gclid`, etc.), `GlobalPrivacyControl` + `sendBeacon` tracker shim, and **0 telemetry**. |
| **Multi-Account Containers** | Isolated `Personal`, `Work`, `Shopping`, and ephemeral `Private` containers—each backed by its own isolated `CoreWebView2Environment` profile directory (`Private` cleans up on exit). |
| **Vertical Tabs & Hibernation** | Native dark-mode Win32 vertical tab sidebar (`Ctrl+B`), pinned tab protection, right-click context menu, and automatic idle tab hibernation (`ICoreWebView2Controller::Close()` + `SetProcessWorkingSetSizeEx`). |
| **Windows 10/11 OS Hardening** | Native `JobGuard` (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`), Windows EcoQoS (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`), Per-Monitor V2 DPI manifest, and DWM dark title bar. |
| **Zero-Network Built-In Pages** | `qwikr://newtab`, `qwikr://shields`, and `qwikr://settings` (interactive local search engine selector: DuckDuckGo, Brave Search, Startpage, Google) + local bookmarks & session restore. |

## Keyboard Shortcuts

- `Ctrl+T` — New tab & focus address bar
- `Ctrl+Shift+P` / `Ctrl+Shift+N` — New ephemeral Private tab
- `Ctrl+W` — Close current tab
- `Ctrl+L` — Focus address bar
- `Ctrl+R` / `F5` — Reload current tab
- `Ctrl+B` — Toggle vertical tabs sidebar
- `Ctrl+D` — Bookmark / unbookmark current page
- `Ctrl+Tab` / `Ctrl+Shift+Tab` — Switch tabs
- `Alt+Left` / `Alt+Right` — Back / Forward

## Workspace Layout

```text
crates/
├── qwikr-core/      # Tab lifecycle, hibernation, vertical tabs, containers, persistence, internal pages
├── qwikr-adblock/   # Native ad, tracker, and cosmetic CSS engine backed by adblock-rust
├── qwikr-privacy/   # HTTPS-Only upgrades, query tracking stripper, omnibox routing, GPC script
├── qwikr-windows/   # Windows 10/11 Job Objects, EcoQoS, working-set trim, DWM dark mode & WebView2 flags
└── qwikr-app/       # Native Win32 dark-mode shell + WebView2 multi-tab host (qwikr.exe)
```

## Build & Run on Windows 10 / 11

1. Run the bootstrap script (configures `RUSTUP_HOME` and `CARGO_HOME` onto `R:\` by default to keep `C:\` free):
   ```powershell
   .\scripts\setup-windows.ps1 -ToolDrive R -InstallRustup
   ```
2. Build, test, and launch Qwikr:
   ```powershell
   cargo test --workspace
   cargo build --release
   .\target\release\qwikr.exe
   ```

Drop any custom EasyList/EasyPrivacy `.txt` filter lists into `%LOCALAPPDATA%\Qwikr\filters\` to load them automatically on startup.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/ROADMAP.md](docs/ROADMAP.md) for architecture details and the Phase 4 pure-Rust `Servo` backend roadmap.
