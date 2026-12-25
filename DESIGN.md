# Qwikr Design System (`DESIGN.md`)

> Single source of truth for Qwikr's native Win32/Direct2D browser chrome and zero-network internal `qwikr://` pages. Read this file and existing theme tokens before creating or editing UI. Never invent arbitrary spacing, radii, font sizes, or colors outside this scale.

## 1. Design-System Baseline
- **Project Type:** Consumer / personal desktop web browser (Windows 10 & 11).
- **Baseline:** **Apple Human Interface Guidelines (Layout)** + **Material Design 3 (Canonical Layouts & Tonal Surfaces)**.
  - **Apple HIG Layout:** Clarity, deference, generous whitespace, inset grouped cards (`16px` radius), clear typographic hierarchy, comfortable hit targets (`>= 30px` desktop chrome, `>= 40px` web controls), and consistent safe margins.
  - **Material Design 3 Canonical Layouts & Window Size Classes:**
    - `qwikr://newtab` → **Feed / Search-First** centered layout with full-pill M3 Search Bar (`56px` height, `28px` radius) and responsive squircle tile grid.
    - `qwikr://shields` → **Supporting Pane** layout (main telemetry + protection list on left, filter-list management supporting pane on right at Expanded `>= 840px`; stacked single column at Compact/Medium `< 840px`).
    - `qwikr://settings` → **List-Detail** layout (`264px` sticky tonal navigation drawer + fluid inset-grouped detail pane at Expanded `>= 840px`; sticky horizontal scrollable pill nav bar at `< 840px`).
- **Default Theme:** **Light First** (`ThemeMode::Light`). Dark mode (`ThemeMode::Dark`) remains an opt-in setting synced to WebView2 `prefers-color-scheme`.

## 2. Window Size Classes & Breakpoints (Material Design 3)
| Window Size Class | Width | Layout Behavior |
| :--- | :--- | :--- |
| **Compact** | `< 600px` | `16px` pane margins, 1-column cards, 2-column metric grid, top horizontal pill nav in Settings |
| **Medium** | `600px – 839px` | `20px` pane margins, stacked supporting pane in Shields, top horizontal pill nav in Settings |
| **Expanded** | `>= 840px` | `24px–32px` pane margins, 2-pane Supporting Pane in Shields (`1fr 300px`), List-Detail in Settings (`264px 1fr`) |

## 3. Native Chrome Dimensions (96 DPI Logical Pixels)
All native Win32/Direct2D dimensions scale via Per-Monitor V2 DPI (`GetDpiForWindow`).

| Region / Component | Logical Size (`96 DPI`) | Source |
| :--- | :--- | :--- |
| Top Tab Strip Height | `42px` (`BASE_TABSTRIP_H`) | `crates/qwikr-app/src/ui.rs` |
| Main Toolbar Height | `48px` (`BASE_TOOLBAR_H`) | `crates/qwikr-app/src/ui.rs` |
| Omnibox Pill Height / Radius | `36px` height / `18px` full pill radius | `crates/qwikr-app/src/ui.rs` |
| Right Tonal Chips (`Shield`, `Profile`) | `30px` height / `15px` full pill radius | `crates/qwikr-app/src/ui.rs` |
| Bottom Perf Status Bar Height | `26px` (`BASE_STATUSBAR_H`) | `crates/qwikr-app/src/ui.rs` |
| Vertical Tabs Sidebar Width | `236px` (`BASE_SIDEBAR_W`, hidden by default; `Ctrl+B`) | `crates/qwikr-app/src/ui.rs` |

## 4. Unified Spacing Scale (4px Base Grid)
`4px`, `8px`, `12px`, `16px`, `20px`, `24px`, `32px`, `40px`, `48px`.
- Card internal padding: `16px 20px` (list rows), `20px` (supporting cards).
- Pane margins: `16px` (Compact), `24px` (Medium), `32px` (Expanded).
- Section vertical rhythm: `28px`–`32px`.
- Inline control gaps: `8px`–`12px`.

## 5. Border Radii Scale
| Token | Value | Usage |
| :--- | :--- | :--- |
| `radius-xs` | `6px` | Inline `<code>` chips, favicon badges |
| `radius-sm` | `10px` | Ghost/tonal action buttons |
| `radius-md` | `12px` | Active top tab corners, hero emblems |
| `radius-lg` | `16px` | Apple HIG inset grouped cards, New Tab squircle tiles, supporting panes |
| `radius-xl` | `28px` | M3 New Tab `56px` Search Bar |
| `radius-pill` | `999px` | Omnibox, toolbar tonal chips, nav drawer pills, segmented controls, `44×26px` switches |

## 6. Typography
- **Font Stack:** `"Segoe UI Variable Text", -apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif` (display headings use `"Segoe UI Variable Display"` where available).
- **Native Chrome (DirectWrite):** `12.5px` UI (`400` / `600`), `11.5px` compact status & badges (`400` / `700`).
- **Internal Pages (`qwikr://`):**
  - Brand Display: `clamp(2rem, 1.5rem + 1.5vw, 2.5rem)` (`700`, `-0.03em`)
  - Page Title (`h1`): `clamp(1.375rem, 1.2rem + 0.6vw, 1.625rem)` (`700`, `-0.025em`)
  - Metric Value: `clamp(1.375rem, 1.15rem + 0.7vw, 1.75rem)` (`700`, tabular-nums)
  - Section Eyebrow (`h2`): `0.75rem` (`12px`, `600`, uppercase, `+0.06em`)
  - Row Title: `0.9375rem` (`15px`, `500`–`600`)
  - Body / Description: `0.8125rem` (`13px`, `400`)

## 7. Light-First Color Tokens (Default)
| Semantic Role | Light (`ThemeMode::Light`, Default) | Dark (`ThemeMode::Dark`, Opt-In) |
| :--- | :--- | :--- |
| Canvas / Grouped Background (`surface-container-low`) | `#F5F7FA` | `#0E1015` |
| Window Tab Strip (`surface-container`) | `#ECEFF4` | `#0E1015` |
| Elevated Card / Toolbar (`surface-container-lowest`) | `#FFFFFF` | `#171A21` |
| Omnibox / Tonal Chip (`surface-container-high`) | `#F1F3F6` | `#111318` |
| Hairline Separator (`outline-variant`) | `#E3E7EE` | `#272B36` |
| Primary Label (`on-surface`) | `#1D1D1F` | `#F1F5F9` |
| Secondary Label (`on-surface-variant`) | `#6E6E73` | `#94A3B8` |
| Primary Accent (`primary`) | `#0B57D0` | `#60A5FA` |
| Primary Container (`primary-container` / `on`) | `#D3E3FD` / `#041E49` | `#1E3A5F` / `#DBEAFE` |
| Shields Active (`green` / `green-container`) | `#137333` / `#E6F4EA` | `#34D399` / `#102922` |
| Alert / Blocked (`red` / `red-container`) | `#C5221F` / `#FCE8E6` | `#F87171` / `#2E181B` |
| Bookmark Gold | `#E37400` | `#FBBF24` |
| Private Container (`purple` / `purple-container`) | `#7627BB` / `#F3E8FD` | `#A78BFA` / `#211A36` |

## 8. Visual Verification Protocol
Every UI change must be verified with live `PrintWindow` screenshots (Per-Monitor V2 DPI aware) in **Light mode** across both **Desktop Expanded (`>= 1200px`)** and **Compact (`~520px`)** window sizes for `qwikr://newtab`, `qwikr://shields`, and `qwikr://settings` to verify alignment, whitespace, visual hierarchy, and zero horizontal overflow.
