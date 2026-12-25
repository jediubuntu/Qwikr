# Qwikr Design System (`DESIGN.md`)

> Single source of truth for Qwikr's native Win32/Direct2D browser chrome and zero-network internal `qwikr://` pages. Read this file and existing theme tokens before creating or editing any UI. Never invent arbitrary spacing, radii, font sizes, or colors outside this scale.

## 1. Design-System Baseline
- **Project Type:** Consumer / personal Windows 10 & 11 desktop web browser.
- **Primary Baseline:** **Microsoft Fluent 2** (Windows-native surfaces, `Segoe UI Variable Text`, hairline elevation, crisp vector glyphs, system-aligned light/dark contrast) paired with **Material Design 3** browser ergonomics (Chrome-style horizontal top tab strip, pill omnibox, recessed segmented controls).
- **Default Theme:** **Platinum Light** (`ThemeMode::Light`). **Obsidian Dark** (`ThemeMode::Dark`) is opt-in and synced across native chrome, `qwikr://` pages, and WebView2 `prefers-color-scheme`.

## 2. Grid, Layout & Chrome Dimensions (96 DPI Logical Pixels)
All native Win32/Direct2D chrome dimensions scale via Per-Monitor V2 DPI (`GetDpiForWindow`).

| Region / Component | Logical Size (`96 DPI`) | Source |
| :--- | :--- | :--- |
| Top Tab Strip Height | `40px` (`BASE_TABSTRIP_H`) | `crates/qwikr-app/src/ui.rs` |
| Main Toolbar Height | `44px` (`BASE_TOOLBAR_H`) | `crates/qwikr-app/src/ui.rs` |
| Bottom Perf Status Bar Height | `24px` (`BASE_STATUSBAR_H`) | `crates/qwikr-app/src/ui.rs` |
| Vertical Tabs Sidebar Width | `236px` (`BASE_SIDEBAR_W`, hidden by default; `Ctrl+B`) | `crates/qwikr-app/src/ui.rs` |
| Sidebar Tab Row Height | `36px` (`BASE_TAB_ROW_H`) | `crates/qwikr-app/src/ui.rs` |
| Sidebar Header / Footer Height | `44px` / `42px` | `crates/qwikr-app/src/ui.rs` |
| `qwikr://newtab` Container | `max-width: 660px`, search pill `max-width: 580px`, `height: 52px` | `crates/qwikr-core/src/lib.rs` |
| `qwikr://shields` Container | `max-width: 720px`, 4-column stats grid (`repeat(4, 1fr)`) | `crates/qwikr-core/src/lib.rs` |
| `qwikr://settings` Layout | Sticky left nav rail `248px` + fluid main column `max-width: 800px` | `crates/qwikr-core/src/lib.rs` |

## 3. Unified Spacing Scale
4px base grid (all padding, margins, and gaps derive from this scale):
- `2px` — Micro gap / hairline offset
- `4px` (`0.25rem`) — Tight icon/label gap, section title indent
- `8px` (`0.5rem`) — Inline control gap, button row gap
- `12px` (`0.75rem`) — Card grid gap, nav item horizontal padding, profile dot gap
- `16px` (`1rem`) — Stat card padding, standard card vertical rhythm
- `20px` (`1.25rem`) — Settings item horizontal padding, page edge minimum padding
- `24px` (`1.5rem`) — Section vertical spacing, Shields page horizontal padding
- `32px` (`2rem`) — Main content top padding, New Tab block spacing
- `40px` (`2.5rem`) — Page hero top padding

## 4. Border Radii Scale
| Token | Value | Usage |
| :--- | :--- | :--- |
| `radius-xs` | `5px` | Inline `<code>` badges |
| `radius-sm` | `7px`–`8px` | Segmented active thumb (`7px`), ghost buttons (`8px`) |
| `radius-md` | `10px` | Nav links, segmented track, primary CTA buttons |
| `radius-lg` | `12px`–`14px` | Hero emblems (`12px`), cards, shortcut tiles, brand logo (`14px`) |
| `radius-xl` | `16px` | New Tab search pill |
| `radius-pill` | `999px` | Omnibox pill, toolbar status pills, badges, `40×22px` toggle switches |

## 5. Typography
- **Font Family:** `"Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif` (DirectWrite + WebView2 HTML).
- **Native Chrome (DirectWrite):**
  - Primary UI (`fmt_ui` / `fmt_bold`): `12.5px` (`400` / `600`)
  - Compact / Status Bar / Badges (`fmt_small` / `fmt_center`): `11.5px` (`400` / `700`)
- **Internal Pages (`qwikr://`):**
  - Brand Wordmark: `40px` / `700` / `-0.035em`
  - Page Heading (`h1`): `24px` (Shields), `19px` (Settings nav) / `700` / `-0.02em`
  - Stat Value: `24px` / `700` / `-0.02em`
  - Search Input: `15.5px` / `400`
  - Setting Title: `14px` / `600`
  - Body / Nav Item: `13.5px` / `500`
  - Description / Pill / Button: `12.5px` / `400`–`600`
  - Section Label (`h2` uppercase): `12px` / `700` / `+0.06em`

## 6. Color Tokens
| Semantic Token | Platinum Light (`ThemeMode::Light`) | Obsidian Dark (`ThemeMode::Dark`) |
| :--- | :--- | :--- |
| `strip_bg` / Page Canvas | `#EEF1F6` (`#F6F8FB` page bg) | `#0E1015` |
| `toolbar_bg` / Card Surface | `#FFFFFF` | `#171A21` |
| `sidebar_bg` / Nav Rail | `#F6F8FB` (`#EEF1F6` settings nav) | `#111318` |
| `omnibox_bg` / Recessed Track | `#F3F5F8` | `#111318` |
| `omnibox_focus_bg` | `#FFFFFF` | `#171A21` |
| `border` (1px hairline) | `#E2E6EE` | `#272B36` |
| `tab_hover` / `hover_pill` | `#E2E7F0` / `#EEF2F7` | `#1B1F29` / `#232836` |
| `text` (Primary) | `#0F172A` | `#F1F5F9` |
| `muted` (Secondary) | `#64748B` | `#94A3B8` |
| `accent` / `omnibox_ring` | `#2563EB` | `#60A5FA` |
| `green` / `green_bg` (Shields) | `#059669` / `#ECFDF5` | `#34D399` / `#102922` |
| `red` / `red_bg` (Blocked/Warn) | `#DC2626` / `#FEF2F2` | `#F87171` / `#2E181B` |
| `gold` (Bookmark Star) | `#F59E0B` | `#FBBF24` |
| `purple` / `purple_bg` (Private) | `#7C3AED` / `#F5F3FF` | `#A78BFA` / `#211A36` |
| `close_win_hover` | `#C42B1C` | `#C42B1C` |

## 7. Breakpoints & Visual Verification
- **Desktop Standard (`>= 1024px`):** Full horizontal tab strip, omnibox, right status pills (`Shield`, `Profile`, `3-dot`), sticky `248px` Settings nav rail, 4-column Shields stats grid.
- **Compact / Split-Screen (`< 768px`):** Flex-wrapped shortcut tiles, segmented controls (`flex-wrap: wrap`), and clipped tab titles (`DWRITE_TRIMMING_GRANULARITY_CHARACTER`) to prevent horizontal overflow.
- **Verification Requirement:** Every UI change must be visually verified via real window screenshots (`PrintWindow` with Per-Monitor V2 DPI awareness) across Light and Dark themes (and narrow/compact window widths for internal pages) before marking done.
