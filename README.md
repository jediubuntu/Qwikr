# Qwikr

**Qwikr** is a Windows 10 & Windows 11 native, lightweight, privacy-first web browser written in Rust. It combines the strongest architectural ideas from **Chrome**, **Firefox**, **Brave**, and **Lightpanda**—without telemetry, ad bloat, crypto wallets, or forced AI sidebars.

## Core Design Pillars

| Pillar | Inspiration | Qwikr Implementation |
| :--- | :--- | :--- |
| **Zero Ads & Trackers by Default** | Brave (`adblock-rust`) | Built-in network-layer filtering before fetch/parse, immune to extension limits (MV3). |
| **True Container & Cookie Isolation** | Firefox (Total Cookie Protection + Containers) | Per-container, per-top-site storage & cookie partitioning (`(ContainerId, eTLD+1)`). |
| **Low RAM & Battery Efficiency** | Chrome (Memory/Energy Saver) + Firefox (Fission pool caps) | Inactive tab hibernation/discarding + Windows 10/11 EcoQoS throttling. |
| **Windows 10/11 Security Hardening** | Chrome & Firefox OS Sandboxing | Windows Job Objects, AppContainer isolation boundaries, and HTTPS-Only upgrades. |
| **Ruthless Minimalism** | Lightpanda | Zero telemetry, zero background updaters, zero crypto/AI UI clutter, minimal footprint. |

## Dual-Engine Strategy for Windows

Qwikr separates the browser shell, privacy engine, and tab lifecycle (`qwikr-core`, `qwikr-adblock`, `qwikr-privacy`, `qwikr-windows`) behind a clean `BrowserEngine` abstraction:

1. **Windows Daily-Driver Engine (`WebView2`, default target):** Tiny Rust Win32/`winit` shell over Windows 10/11's built-in Evergreen WebView2 runtime with native adblock interception, strict privacy flags, and container isolation—giving instant startup, D3D12 acceleration, and 100% web compatibility.
2. **Independent Pure-Rust Engine (`Servo`, opt-in target):** Pluggable integration for the `servo` crate (`WebRender`, `Stylo`, `wgpu`/D3D12) for zero-Chromium independence as Servo compatibility matures.

## Workspace Layout

```text
crates/
├── qwikr-core/      # Tab lifecycle, hibernation, vertical tabs, containers, BrowserEngine trait
├── qwikr-adblock/   # Fast domain/filter-rule blocker + EasyList-style matching
├── qwikr-privacy/   # HTTPS-Only upgrades, tracking query-param stripper, cookie partition keys
├── qwikr-windows/   # Windows 10/11 Job Objects, AppContainer, EcoQoS & backend hardening profiles
└── qwikr-app/       # Qwikr application entrypoint & diagnostics runner
```

## Windows 10 & 11 Setup

Run the bootstrap script (configures `RUSTUP_HOME` and `CARGO_HOME` onto `R:\` by default to keep `C:\` clean):

```powershell
.\scripts\setup-windows.ps1 -ToolDrive R
```

Then build and run tests:

```powershell
cargo test --workspace
cargo run -p qwikr-app
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/ROADMAP.md](docs/ROADMAP.md) for technical details.
