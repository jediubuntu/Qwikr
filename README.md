<p align="center">
  <img src="docs/assets/qwikr-icon.png" alt="Qwikr Icon" width="84" />
</p>

# Qwikr

**Qwikr** is a native **Windows 10 & Windows 11** lightweight, privacy-first web browser written in Rust. It combines the strongest architectural ideas from **Chrome**, **Firefox**, **Brave**, and **Lightpanda**—without telemetry, ad bloat, crypto wallets, or forced AI sidebars.

## Key Features (Shipped in v0.2.0)

| Feature | Implementation |
| :--- | :--- |
| **Zero Ads & Trackers by Default** | Brave's **`adblock-rust`** (`adblock 0.13`) wired into `ICoreWebView2::add_WebResourceRequested` before network fetch + cosmetic CSS element hiding + per-host toggle (`Shield N` pill). One-click **EasyList + EasyPrivacy** updater (`qwikr://shields`) loads 140K+ community rules locally. |
| **Privacy, HTTPS-Only & GPC** | Automatic `http://` to `https://` upgrades (localhost exempted), tracking query-parameter stripping (`utm_*`, `fbclid`, `gclid`, etc.), `Sec-GPC: 1` & `DNT: 1` request headers, `navigator.globalPrivacyControl` & tracker `sendBeacon` shims, and **0 telemetry**. |
| **Multi-Account Containers** | Isolated `Personal`, `Work`, `Shopping`, and ephemeral `Private` containers—each backed by its own `CoreWebView2Environment` storage directory. Ephemeral `Private` storage lives in `%TEMP%`, is excluded from `session.json`, and is purged on close. |
| **Fluent Light & Obsidian Dark UI** | Native Win32 + Direct2D frameless top horizontal tab strip, Platinum Light default (`#EEF1F6`/`#FFFFFF`) & Obsidian Dark (`#0E1015`/`#171A21`) synced to WebView2 `prefers-color-scheme`, hairline-bordered focus-glow Omnibox, vector 5-point bookmark star & shield icons, Chrome-style Profile & 3-dot popup menus, middle-click tab close, and optional vertical tabs sidebar (`Ctrl+B`). |
| **Live 60s Process Perf Bar** | Bottom-left native status strip (`CPU: X.X% · RAM: XXX MB · N procs (60s)`) measuring exclusively this Qwikr instance and its WebView2 Job Object process tree, refreshed every 60 seconds. |
| **Windows 10/11 OS Hardening** | Embedded multi-resolution `.ico` (`16–256px`) + `Qwikr.Browser` AppUserModelID for Taskbar/Start Menu/Explorer, `JobGuard` (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`), Windows EcoQoS (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`), Per-Monitor V2 DPI manifest, and idle tab hibernation + working-set RAM trim. |
| **Zero-Network Built-In Pages** | Modern aura `qwikr://newtab` with search pill & bookmarks, 4-column `qwikr://shields` telemetry dashboard (+ 1-click filter update), and full Chrome-style `qwikr://settings` with sticky left nav rail, live privacy toggles, profile defaults, tab layout, startup mode, hibernation threshold, search engine switcher, and local data controls. |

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
├── qwikr-core/      # Tab lifecycle, hibernation, containers, JSON persistence, internal qwikr:// pages
├── qwikr-adblock/   # Native network adblocking & cosmetic CSS hiding backed by adblock-rust
├── qwikr-privacy/   # HTTPS-Only upgrades, query tracking stripper, omnibox routing, GPC script
├── qwikr-windows/   # Windows 10/11 Job Objects, EcoQoS, working-set trim, DWM chrome & WebView2 flags
└── qwikr-app/       # Native Win32/Direct2D browser shell, embedded icon resources & WebView2 host
```

## Build, Install & Run on Windows 10 / 11

### 1. Bootstrap Rust Toolchain (Optional)

Keeps `RUSTUP_HOME` and `CARGO_HOME` off `C:\` (defaults to `R:\`):

```powershell
.\scripts\setup-windows.ps1 -ToolDrive R -InstallRustup
```

### 2. Format, Lint, Test & Build Release

Requires the Windows 10/11 SDK (`rc.exe` is used automatically by `qwikr-app/build.rs` to embed the application icon and version metadata):

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release
```

Verify headless core runtime health:

```powershell
.\target\release\qwikr.exe --self-check
```

### 3. Install Per-User (Start Menu, Desktop & Taskbar Icon)

Installs `qwikr.exe` to `%LOCALAPPDATA%\Programs\Qwikr`, creates Start Menu & Desktop shortcuts with the Qwikr icon, and registers Windows **Installed apps** metadata (no admin privileges required):

```powershell
.\scripts\install-windows.ps1 -Launch
```

To also compile the release build first:

```powershell
.\scripts\install-windows.ps1 -Build -Launch
```

To uninstall cleanly (preserves your `%LOCALAPPDATA%\Qwikr` bookmarks/settings):

```powershell
.\scripts\install-windows.ps1 -Uninstall
```

## Local Data & Custom Filters

- Profile data, bookmarks, settings, and session restore: `%LOCALAPPDATA%\Qwikr\`
- Adblock filter lists (`easylist.txt`, `easyprivacy.txt`, or custom EasyList `.txt` files): `%LOCALAPPDATA%\Qwikr\filters\`
- One-click EasyList + EasyPrivacy download: open `qwikr://shields` and click **Download / Update EasyList & EasyPrivacy**.

See [DESIGN.md](DESIGN.md), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), and [docs/ROADMAP.md](docs/ROADMAP.md) for the UI token system, architecture details, and the Phase 4 pure-Rust `Servo` backend roadmap.
