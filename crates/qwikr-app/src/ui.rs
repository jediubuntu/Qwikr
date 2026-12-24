//! Chrome-inspired frameless Direct2D + DirectWrite UI shell for Qwikr (Windows 10 & Windows 11).
//!
//! Defaults to a clean Light Material Chrome appearance (top horizontal tab strip +
//! white toolbar + soft-gray pill omnibox), with optional Dark mode and toggleable
//! vertical sidebar (`Ctrl+B` or toolbar panel button).

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use qwikr_core::{NavigationDecision, QwikrRuntime, TabLifecycle, ThemeMode};
use qwikr_windows::{apply_window_chrome, enable_per_monitor_dpi, logical_cpu_count};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINE_JOIN_ROUND,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, InvalidateRect,
    ScreenToClient, SetBkColor, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, FF_SWISS, FW_NORMAL, HBRUSH, HDC, HFONT, HGDIOBJ,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, EM_SETSEL, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_F5, VK_LEFT, VK_MENU, VK_RETURN,
    VK_RIGHT, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallWindowProcW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetClientRect, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IsZoomed, KillTimer,
    LoadCursorW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetTimer,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, TrackPopupMenu, TranslateMessage,
    CW_USEDEFAULT, ES_AUTOHSCROLL, GWLP_USERDATA, GWLP_WNDPROC, HICON, HTBOTTOM, HTBOTTOMLEFT,
    HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, ICON_BIG,
    ICON_SMALL, IDC_ARROW, IMAGE_ICON, LR_DEFAULTCOLOR, LR_DEFAULTSIZE, MF_CHECKED, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED, MSG, NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER, SM_CXSIZEFRAME,
    SM_CXSMICON, SM_CYSMICON, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_MAXIMIZE,
    SW_MINIMIZE, SW_RESTORE, SW_SHOW, TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_CLOSE, WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY, WM_ERASEBKGND,
    WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_NCCALCSIZE,
    WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP, WM_SETFOCUS, WM_SETFONT, WM_SETICON, WM_SIZE,
    WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WNDPROC, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows_numerics::Vector2;

use crate::webview_host::WebViewHost;

const WM_OMNIBOX_SUBMIT: u32 = WM_APP + 1;
const WM_UI_SYNC: u32 = WM_APP + 2;
const WM_OPEN_URL_TAB: u32 = WM_APP + 3;
const WM_FILTERS_READY: u32 = WM_APP + 4;
const WM_SHORTCUT: u32 = WM_APP + 5;
const TIMER_HIBERNATE: usize = 1;
const TIMER_PERF: usize = 2;
const TIMER_PERF_INIT: usize = 3;
const PERF_REFRESH_MS: u32 = 60_000;

const BASE_TABSTRIP_H: i32 = 40;
const BASE_TOOLBAR_H: i32 = 44;
const BASE_STATUSBAR_H: i32 = 24;
const BASE_SIDEBAR_W: i32 = 236;
const BASE_TAB_ROW_H: i32 = 36;
const BASE_SIDEBAR_TOP_H: i32 = 44;
const BASE_SIDEBAR_FOOTER_H: i32 = 42;

const CMD_CTX_PIN: usize = 1001;
const CMD_CTX_HIBERNATE: usize = 1002;
const CMD_CTX_NEW_PRIVATE: usize = 1003;
const CMD_CTX_CLOSE: usize = 1004;

const CMD_PROF_BASE: usize = 2000;
const CMD_PROF_NEW_IN_ACTIVE: usize = 2050;
const CMD_PROF_NEW_PRIVATE: usize = 2051;
const CMD_PROF_MANAGE: usize = 2052;

const CMD_MENU_NEW_TAB: usize = 3001;
const CMD_MENU_NEW_PRIVATE: usize = 3002;
const CMD_MENU_CLOSE_TAB: usize = 3003;
const CMD_MENU_BOOKMARK: usize = 3004;
const CMD_MENU_RELOAD: usize = 3005;
const CMD_MENU_SHIELDS: usize = 3006;
const CMD_MENU_SIDEBAR: usize = 3007;
const CMD_MENU_SETTINGS: usize = 3008;

// GDI COLORREF = 0x00BBGGRR
const GDI_LIGHT_OMNIBOX: u32 = 0x00F8_F5F3; // #F3F5F8
const GDI_LIGHT_OMNIBOX_FOCUS: u32 = 0x00FF_FFFF; // #FFFFFF
const GDI_LIGHT_TEXT: u32 = 0x002A_170F; // #0F172A
const GDI_DARK_OMNIBOX: u32 = 0x0018_1311; // #111318
const GDI_DARK_OMNIBOX_FOCUS: u32 = 0x0021_1A17; // #171A21
const GDI_DARK_TEXT: u32 = 0x00F9_F5F1; // #F1F5F9

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitAction {
    None,
    Back,
    Forward,
    Reload,
    Bookmark,
    Shields,
    Container,
    ToggleSidebar,
    Settings,
    WinMinimize,
    WinMaximize,
    WinClose,
    NewTab,
    NewPrivateTab,
    ActivateTab(u64),
    CloseTab(u64),
}

struct HitRect {
    rect: RECT,
    action: HitAction,
}

struct Palette {
    strip_bg: u32,
    toolbar_bg: u32,
    tab_hover: u32,
    tab_divider: u32,
    omnibox_bg: u32,
    omnibox_focus_bg: u32,
    omnibox_ring: u32,
    border: u32,
    text: u32,
    muted: u32,
    hover_pill: u32,
    accent: u32,
    green: u32,
    green_bg: u32,
    red: u32,
    red_bg: u32,
    gold: u32,
    purple: u32,
    purple_bg: u32,
    close_win_hover: u32,
    sidebar_bg: u32,
    sidebar_card: u32,
}

impl Palette {
    fn for_theme(theme: ThemeMode) -> Self {
        match theme {
            ThemeMode::Light => Self {
                strip_bg: 0xEEF1F6,
                toolbar_bg: 0xFFFFFF,
                tab_hover: 0xE2E7F0,
                tab_divider: 0xD3DAE5,
                omnibox_bg: 0xF3F5F8,
                omnibox_focus_bg: 0xFFFFFF,
                omnibox_ring: 0x2563EB,
                border: 0xE2E6EE,
                text: 0x0F172A,
                muted: 0x64748B,
                hover_pill: 0xEEF2F7,
                accent: 0x2563EB,
                green: 0x059669,
                green_bg: 0xECFDF5,
                red: 0xDC2626,
                red_bg: 0xFEF2F2,
                gold: 0xF59E0B,
                purple: 0x7C3AED,
                purple_bg: 0xF5F3FF,
                close_win_hover: 0xC42B1C,
                sidebar_bg: 0xF6F8FB,
                sidebar_card: 0xFFFFFF,
            },
            ThemeMode::Dark => Self {
                strip_bg: 0x0E1015,
                toolbar_bg: 0x171A21,
                tab_hover: 0x1B1F29,
                tab_divider: 0x272B36,
                omnibox_bg: 0x111318,
                omnibox_focus_bg: 0x171A21,
                omnibox_ring: 0x60A5FA,
                border: 0x272B36,
                text: 0xF1F5F9,
                muted: 0x94A3B8,
                hover_pill: 0x232836,
                accent: 0x60A5FA,
                green: 0x34D399,
                green_bg: 0x102922,
                red: 0xF87171,
                red_bg: 0x2E181B,
                gold: 0xFBBF24,
                purple: 0xA78BFA,
                purple_bg: 0x211A36,
                close_win_hover: 0xC42B1C,
                sidebar_bg: 0x111318,
                sidebar_card: 0x171A21,
            },
        }
    }
}

struct D2DResources {
    factory: ID2D1Factory,
    target: Option<ID2D1HwndRenderTarget>,
    stroke_round: Option<ID2D1StrokeStyle>,
    fmt_ui: IDWriteTextFormat,
    fmt_bold: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_center: IDWriteTextFormat,
}

impl D2DResources {
    fn new(dpi: i32) -> windows::core::Result<Self> {
        let factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 2.0,
            ..Default::default()
        };
        let stroke_round = unsafe { factory.CreateStrokeStyle(&stroke_props, None).ok() };

        let ui_px = (12.5 * dpi as f32) / 96.0;
        let sm_px = (11.5 * dpi as f32) / 96.0;
        let fmt_ui = create_dwrite_format(&dwrite, ui_px, DWRITE_FONT_WEIGHT_NORMAL, false)?;
        let fmt_bold = create_dwrite_format(&dwrite, ui_px, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?;
        let fmt_small = create_dwrite_format(&dwrite, sm_px, DWRITE_FONT_WEIGHT_NORMAL, false)?;
        let fmt_center = create_dwrite_format(&dwrite, sm_px, DWRITE_FONT_WEIGHT_BOLD, true)?;

        Ok(Self {
            factory,
            target: None,
            stroke_round,
            fmt_ui,
            fmt_bold,
            fmt_small,
            fmt_center,
        })
    }

    fn ensure_target(
        &mut self,
        hwnd: HWND,
        width: u32,
        height: u32,
    ) -> Option<ID2D1HwndRenderTarget> {
        if let Some(t) = &self.target {
            return Some(t.clone());
        }
        let rt_props = D2D1_RENDER_TARGET_PROPERTIES::default();
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: width.max(1),
                height: height.max(1),
            },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        if let Ok(target) = unsafe { self.factory.CreateHwndRenderTarget(&rt_props, &hwnd_props) } {
            unsafe {
                target.SetDpi(96.0, 96.0);
            }
            self.target = Some(target.clone());
            Some(target)
        } else {
            None
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        if let Some(t) = &self.target {
            let size = D2D_SIZE_U {
                width: width.max(1),
                height: height.max(1),
            };
            unsafe {
                let _ = t.Resize(&size);
            }
        }
    }
}

fn create_dwrite_format(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    centered: bool,
) -> windows::core::Result<IDWriteTextFormat> {
    unsafe {
        let fmt = dwrite.CreateTextFormat(
            w!("Segoe UI"),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-us"),
        )?;
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = fmt.SetTextAlignment(if centered {
            DWRITE_TEXT_ALIGNMENT_CENTER
        } else {
            DWRITE_TEXT_ALIGNMENT_LEADING
        });
        if let Ok(sign) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let _ = fmt.SetTrimming(&trimming, &sign);
        }
        Ok(fmt)
    }
}

struct PerfMonitor {
    last_cpu_100ns: u64,
    last_sample_at: Instant,
    logical_cpus: f64,
    cpu_percent: Option<f32>,
    ram_mib: u64,
    process_count: u32,
}

impl PerfMonitor {
    fn new(host: &Rc<RefCell<WebViewHost>>) -> Self {
        let (cpu_100ns, ram_bytes, process_count) = host.borrow().sample_perf();
        Self {
            last_cpu_100ns: cpu_100ns,
            last_sample_at: Instant::now(),
            logical_cpus: logical_cpu_count() as f64,
            cpu_percent: None,
            ram_mib: ram_bytes / (1024 * 1024),
            process_count,
        }
    }

    fn refresh(&mut self, host: &Rc<RefCell<WebViewHost>>) {
        let (cpu_100ns, ram_bytes, process_count) = host.borrow().sample_perf();
        let now = Instant::now();
        let wall_100ns = now.duration_since(self.last_sample_at).as_nanos() as f64 / 100.0;
        let cpu_delta = cpu_100ns.saturating_sub(self.last_cpu_100ns) as f64;
        if wall_100ns > 0.0 {
            let pct = (cpu_delta / (wall_100ns * self.logical_cpus) * 100.0).clamp(0.0, 100.0);
            self.cpu_percent = Some(pct as f32);
        }
        self.last_cpu_100ns = cpu_100ns;
        self.last_sample_at = now;
        self.ram_mib = ram_bytes / (1024 * 1024);
        self.process_count = process_count;
    }

    fn format_label(&self) -> String {
        let cpu = match self.cpu_percent {
            Some(p) => format!("{p:.1}%"),
            None => String::from("--"),
        };
        let unit = if self.process_count == 1 {
            "proc"
        } else {
            "procs"
        };
        format!(
            "CPU: {cpu}  ·  RAM: {} MB  ·  {} {unit}  (60s)",
            self.ram_mib, self.process_count
        )
    }
}

struct BrowserWindowState {
    hwnd: HWND,
    omnibox: HWND,
    omnibox_orig_proc: WNDPROC,
    dpi: i32,
    d2d: D2DResources,
    runtime: Rc<RefCell<QwikrRuntime>>,
    webview_host: Rc<RefCell<WebViewHost>>,
    active_container_id: u32,
    sidebar_visible: bool,
    hit_rects: Vec<HitRect>,
    hover_action: HitAction,
    pending_new_urls: Rc<RefCell<Vec<String>>>,
    font_omnibox: HFONT,
    brush_light: HBRUSH,
    brush_light_focus: HBRUSH,
    brush_dark: HBRUSH,
    brush_dark_focus: HBRUSH,
    last_theme: ThemeMode,
    last_omnibox_url: String,
    perf: PerfMonitor,
}

impl Drop for BrowserWindowState {
    fn drop(&mut self) {
        unsafe {
            if !self.font_omnibox.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.font_omnibox.0));
            }
            for b in [
                self.brush_light,
                self.brush_light_focus,
                self.brush_dark,
                self.brush_dark_focus,
            ] {
                if !b.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(b.0));
                }
            }
        }
    }
}

/// Launches the Qwikr Chrome-inspired Windows 10/11 GUI message loop.
pub fn run_browser_gui() -> i32 {
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Qwikr.Browser"));
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    enable_per_monitor_dpi();

    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_STANDARD_CLASSES,
    };
    unsafe {
        let _ = InitCommonControlsEx(&icc);
    }

    let hinstance = unsafe { GetModuleHandleW(None).expect("GetModuleHandleW failed") };
    // MAKEINTRESOURCEW(1): integer resource ID 1 embedded by build.rs
    let icon_res = PCWSTR(std::ptr::without_provenance(1));
    let large_icon = unsafe {
        LoadImageW(
            Some(hinstance.into()),
            icon_res,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_DEFAULTCOLOR,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_default()
    };
    let small_icon = unsafe {
        let sm_w = GetSystemMetrics(SM_CXSMICON).max(16);
        let sm_h = GetSystemMetrics(SM_CYSMICON).max(16);
        LoadImageW(
            Some(hinstance.into()),
            icon_res,
            IMAGE_ICON,
            sm_w,
            sm_h,
            LR_DEFAULTCOLOR,
        )
        .map(|h| HICON(h.0))
        .unwrap_or(large_icon)
    };

    let class_name = w!("QwikrMainWindow");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(main_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: class_name,
        hIcon: large_icon,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }

    let runtime = Rc::new(RefCell::new(QwikrRuntime::new_default()));
    let initial_theme = runtime.borrow().settings.theme;

    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("Qwikr"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1360,
            860,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    };
    let Ok(hwnd) = hwnd else {
        unsafe {
            CoUninitialize();
        }
        return 1;
    };

    unsafe {
        if !large_icon.is_invalid() {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(large_icon.0 as isize)),
            );
        }
        if !small_icon.is_invalid() {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(small_icon.0 as isize)),
            );
        }
    }

    apply_window_chrome(hwnd, initial_theme == ThemeMode::Dark);

    let pending_new_urls: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let ui_sync_cb = Rc::new(move || unsafe {
        let _ = PostMessageW(Some(hwnd), WM_UI_SYNC, WPARAM(0), LPARAM(0));
    });
    let pending_clone = pending_new_urls.clone();
    let new_tab_cb = Rc::new(move |url: String| unsafe {
        pending_clone.borrow_mut().push(url);
        let _ = PostMessageW(Some(hwnd), WM_OPEN_URL_TAB, WPARAM(0), LPARAM(0));
    });
    let filters_dir = runtime.borrow().store.filters_dir();
    let hwnd_raw = hwnd.0 as usize;
    let update_filters_cb = Rc::new(move || {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let dir = filters_dir.clone();
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&dir);
            for (name, url) in [
                ("easylist.txt", "https://easylist.to/easylist/easylist.txt"),
                (
                    "easyprivacy.txt",
                    "https://easylist.to/easylist/easyprivacy.txt",
                ),
            ] {
                let out = dir.join(name);
                let _ = std::process::Command::new("curl.exe")
                    .args(["-sSL", "--max-time", "30", url, "-o"])
                    .arg(&out)
                    .creation_flags(CREATE_NO_WINDOW)
                    .status();
            }
            unsafe {
                let target_hwnd = HWND(hwnd_raw as *mut _);
                let _ = PostMessageW(Some(target_hwnd), WM_FILTERS_READY, WPARAM(0), LPARAM(0));
            }
        });
    });

    let shortcut_cb = Rc::new(move |vk: u16, ctrl: bool, shift: bool, alt: bool| unsafe {
        let mods = (ctrl as isize) | ((shift as isize) << 1) | ((alt as isize) << 2);
        let _ = PostMessageW(Some(hwnd), WM_SHORTCUT, WPARAM(vk as usize), LPARAM(mods));
    });

    let webview_host = WebViewHost::new(
        hwnd,
        runtime.clone(),
        ui_sync_cb,
        new_tab_cb,
        update_filters_cb,
        shortcut_cb,
    );
    let dpi = unsafe { GetDpiForWindow(hwnd) as i32 }.max(96);
    let d2d = D2DResources::new(dpi).expect("Failed to initialize Direct2D/DirectWrite");

    let font_omnibox = create_gdi_omnibox_font(dpi);
    let brush_light = unsafe { CreateSolidBrush(COLORREF(GDI_LIGHT_OMNIBOX)) };
    let brush_light_focus = unsafe { CreateSolidBrush(COLORREF(GDI_LIGHT_OMNIBOX_FOCUS)) };
    let brush_dark = unsafe { CreateSolidBrush(COLORREF(GDI_DARK_OMNIBOX)) };
    let brush_dark_focus = unsafe { CreateSolidBrush(COLORREF(GDI_DARK_OMNIBOX_FOCUS)) };

    let omnibox = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            0,
            0,
            100,
            24,
            Some(hwnd),
            None,
            Some(hinstance.into()),
            None,
        )
        .expect("Failed to create omnibox edit control")
    };

    unsafe {
        SendMessageW(
            omnibox,
            WM_SETFONT,
            Some(WPARAM(font_omnibox.0 as usize)),
            Some(LPARAM(1)),
        );
    }

    let orig_proc_ptr = unsafe {
        SetWindowLongPtrW(
            omnibox,
            GWLP_WNDPROC,
            omnibox_subclass_proc as *const () as isize,
        )
    };
    let omnibox_orig_proc: WNDPROC =
        unsafe { std::mem::transmute::<isize, WNDPROC>(orig_proc_ptr) };

    let (sidebar_visible, default_container_id) = {
        let rt = runtime.borrow();
        (
            rt.settings.show_vertical_sidebar,
            rt.settings.default_container_id,
        )
    };
    let perf = PerfMonitor::new(&webview_host);
    let state = Box::new(BrowserWindowState {
        hwnd,
        omnibox,
        omnibox_orig_proc,
        dpi,
        d2d,
        runtime,
        webview_host,
        active_container_id: default_container_id,
        sidebar_visible,
        hit_rects: Vec::new(),
        hover_action: HitAction::None,
        pending_new_urls,
        font_omnibox,
        brush_light,
        brush_light_focus,
        brush_dark,
        brush_dark_focus,
        last_theme: initial_theme,
        last_omnibox_url: String::new(),
        perf,
    });

    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        let _ = SetTimer(Some(hwnd), TIMER_HIBERNATE, 15_000, None);
        let _ = SetTimer(Some(hwnd), TIMER_PERF_INIT, 2_000, None);
        let _ = SetTimer(Some(hwnd), TIMER_PERF, PERF_REFRESH_MS, None);
    }

    restore_or_open_initial_tabs(unsafe { &mut *state_ptr });
    layout_children(unsafe { &mut *state_ptr });
    sync_omnibox_and_title(unsafe { &mut *state_ptr });

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
        );
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).into() {
            if !handle_global_shortcut(&msg, hwnd, &mut *state_ptr) {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        CoUninitialize();
    }

    0
}

fn scale(px: i32, dpi: i32) -> i32 {
    (px * dpi + 48) / 96
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn create_gdi_omnibox_font(dpi: i32) -> HFONT {
    let height = -scale(14, dpi);
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            w!("Segoe UI"),
        )
    }
}

fn restore_or_open_initial_tabs(state: &mut BrowserWindowState) {
    let now = now_epoch_secs();
    let (saved, restore_enabled) = {
        let rt = state.runtime.borrow();
        (rt.store.load_session(), rt.settings.restore_last_session)
    };

    if restore_enabled && !saved.is_empty() {
        let mut first_id = None;
        for item in saved {
            let id = state
                .runtime
                .borrow_mut()
                .tabs
                .open_tab(&item.url, item.container_id, now);
            state
                .runtime
                .borrow_mut()
                .tabs
                .set_tab_title(id, &item.title);
            state.runtime.borrow_mut().tabs.set_pinned(id, item.pinned);
            if first_id.is_none() {
                first_id = Some(id);
            }
        }
        if let Some(id) = first_id {
            activate_and_show_tab(state, id);
            return;
        }
    }

    open_and_show_tab(state, "qwikr://newtab", state.active_container_id);
}

fn open_and_show_tab(state: &mut BrowserWindowState, url: &str, container_id: u32) {
    let now = now_epoch_secs();
    let id = state
        .runtime
        .borrow_mut()
        .tabs
        .open_tab(url, container_id, now);
    activate_and_show_tab(state, id);
}

fn open_or_focus_internal_tab(state: &mut BrowserWindowState, target_url: &str) {
    let existing_id = state
        .runtime
        .borrow()
        .tabs
        .tabs()
        .iter()
        .find(|t| t.url.trim_end_matches('/') == target_url)
        .map(|t| t.id);

    if let Some(id) = existing_id {
        activate_and_show_tab(state, id);
        state.webview_host.borrow().reload(id, target_url);
    } else {
        open_and_show_tab(state, target_url, state.active_container_id);
    }
}

fn activate_and_show_tab(state: &mut BrowserWindowState, tab_id: u64) {
    let now = now_epoch_secs();
    let info = {
        let mut rt = state.runtime.borrow_mut();
        rt.tabs.activate_tab(tab_id, now);
        rt.tabs
            .tabs()
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| (t.url.clone(), t.container_id))
    };

    if let Some((url, container_id)) = info {
        WebViewHost::show_tab(&state.webview_host, tab_id, &url, container_id);
        sync_omnibox_and_title(state);
        unsafe {
            let _ = InvalidateRect(Some(state.hwnd), None, false);
        }
    }
}

fn close_tab_by_id(state: &mut BrowserWindowState, tab_id: u64) {
    WebViewHost::close_or_hibernate_tab(&state.webview_host, tab_id, false);
    let next_id = state
        .runtime
        .borrow_mut()
        .tabs
        .close_tab(tab_id, now_epoch_secs());

    if let Some(id) = next_id {
        activate_and_show_tab(state, id);
    } else {
        open_and_show_tab(state, "qwikr://newtab", state.active_container_id);
    }
}

fn navigate_from_omnibox(state: &mut BrowserWindowState) {
    let len = unsafe { GetWindowTextLengthW(state.omnibox) };
    let mut buf = vec![0u16; (len + 1) as usize];
    unsafe {
        GetWindowTextW(state.omnibox, &mut buf);
    }
    let raw = String::from_utf16_lossy(&buf[..len as usize]);

    let target_url = match state.runtime.borrow_mut().resolve_omnibox(&raw) {
        NavigationDecision::Proceed(sanitized) => sanitized.url,
        NavigationDecision::Blocked { .. } => String::from("qwikr://shields"),
    };

    let active = state
        .runtime
        .borrow()
        .tabs
        .active_tab()
        .map(|t| (t.id, t.container_id));

    if let Some((tab_id, container_id)) = active {
        let display_url = if target_url.starts_with("qwikr://set-theme")
            || target_url.starts_with("qwikr://set-search")
            || target_url.starts_with("qwikr://set-layout")
            || target_url.starts_with("qwikr://set-startup")
            || target_url.starts_with("qwikr://set-hibernate")
            || target_url.starts_with("qwikr://set-profile")
            || target_url.starts_with("qwikr://toggle-privacy")
            || target_url.starts_with("qwikr://action?")
        {
            "qwikr://settings"
        } else if target_url.starts_with("qwikr://update-filters") {
            "qwikr://shields"
        } else {
            target_url.as_str()
        };
        if display_url != target_url {
            state.last_omnibox_url.clear();
        }
        state
            .runtime
            .borrow_mut()
            .tabs
            .set_tab_url(tab_id, display_url);
        WebViewHost::navigate_tab(&state.webview_host, tab_id, &target_url, container_id);
        sync_omnibox_and_title(state);
        unsafe {
            let _ = InvalidateRect(Some(state.hwnd), None, false);
        }
    }
}

fn sync_omnibox_and_title(state: &mut BrowserWindowState) {
    let (title, url, theme, show_sidebar) = {
        let rt = state.runtime.borrow();
        let (t_str, u_str) = match rt.tabs.active_tab() {
            Some(t) => (t.title.clone(), t.url.clone()),
            None => (String::from("Qwikr"), String::from("qwikr://newtab")),
        };
        (
            t_str,
            u_str,
            rt.settings.theme,
            rt.settings.show_vertical_sidebar,
        )
    };

    if show_sidebar != state.sidebar_visible {
        state.sidebar_visible = show_sidebar;
        layout_children(state);
    }

    if theme != state.last_theme {
        state.last_theme = theme;
        apply_window_chrome(state.hwnd, theme == ThemeMode::Dark);
        state.webview_host.borrow().apply_theme_to_all(theme);
        unsafe {
            let _ = InvalidateRect(Some(state.omnibox), None, true);
        }
    }

    let win_title = HSTRING::from(format!("{title} - Qwikr"));
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(state.hwnd, &win_title);
    }

    if state.last_omnibox_url != url {
        state.last_omnibox_url = url.clone();
        let wide_url = HSTRING::from(url);
        unsafe {
            let _ = SetWindowTextW(state.omnibox, &wide_url);
        }
    }
}

fn compute_omnibox_bounds(client_right: i32, dpi: i32) -> (RECT, RECT) {
    let strip_h = scale(BASE_TABSTRIP_H, dpi);
    let toolbar_h = scale(BASE_TOOLBAR_H, dpi);
    let nav_end = scale(112, dpi);
    let right_strip_w = scale(248, dpi);
    let pill_left = nav_end + scale(6, dpi);
    let pill_right = (client_right - right_strip_w).max(pill_left + scale(180, dpi));
    let pill_top = strip_h + scale(6, dpi);
    let pill_bottom = strip_h + toolbar_h - scale(6, dpi);
    let pill_rect = RECT {
        left: pill_left,
        top: pill_top,
        right: pill_right,
        bottom: pill_bottom,
    };

    let edit_rect = RECT {
        left: pill_left + scale(34, dpi),
        top: pill_top + scale(6, dpi),
        right: pill_right - scale(34, dpi),
        bottom: pill_bottom - scale(4, dpi),
    };
    (pill_rect, edit_rect)
}

fn layout_children(state: &mut BrowserWindowState) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(state.hwnd, &mut client);
    }
    let top_chrome_h = scale(BASE_TABSTRIP_H + BASE_TOOLBAR_H, state.dpi);
    let status_h = scale(BASE_STATUSBAR_H, state.dpi);
    let sidebar_w = if state.sidebar_visible {
        scale(BASE_SIDEBAR_W, state.dpi)
    } else {
        0
    };

    let (_, edit_rect) = compute_omnibox_bounds(client.right, state.dpi);
    unsafe {
        let _ = SetWindowPos(
            state.omnibox,
            None,
            edit_rect.left,
            edit_rect.top,
            (edit_rect.right - edit_rect.left).max(60),
            (edit_rect.bottom - edit_rect.top).max(18),
            SWP_NOZORDER,
        );
    }

    let content_rect = RECT {
        left: sidebar_w,
        top: top_chrome_h,
        right: client.right,
        bottom: (client.bottom - status_h).max(top_chrome_h),
    };
    let active_id = state.runtime.borrow().tabs.active_tab_id();
    WebViewHost::resize_active_tab(&state.webview_host, active_id, content_rect);
}

fn handle_global_shortcut(msg: &MSG, hwnd: HWND, state: &mut BrowserWindowState) -> bool {
    if msg.message != WM_KEYDOWN && msg.message != WM_SYSKEYDOWN {
        return false;
    }
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
    let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0;
    let vk = msg.wParam.0 as u16;
    dispatch_shortcut(state, hwnd, vk, ctrl, shift, alt)
}

fn dispatch_shortcut(
    state: &mut BrowserWindowState,
    hwnd: HWND,
    vk: u16,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> bool {
    if ctrl && !alt {
        match vk {
            0x54 => {
                open_and_show_tab(state, "qwikr://newtab", state.active_container_id);
                unsafe {
                    let _ = SetFocus(Some(state.omnibox));
                    SendMessageW(state.omnibox, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
                return true;
            }
            0x50 | 0x4E if shift => {
                open_and_show_tab(state, "qwikr://newtab", 3);
                return true;
            }
            0x57 => {
                let active_id = state.runtime.borrow().tabs.active_tab_id();
                if let Some(id) = active_id {
                    close_tab_by_id(state, id);
                }
                return true;
            }
            0x4C => {
                unsafe {
                    let _ = SetFocus(Some(state.omnibox));
                    SendMessageW(state.omnibox, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
                return true;
            }
            0x52 => {
                let tab = state.runtime.borrow().tabs.active_tab().cloned();
                if let Some(tab) = tab {
                    state.webview_host.borrow().reload(tab.id, &tab.url);
                }
                return true;
            }
            0x42 => {
                state.sidebar_visible = !state.sidebar_visible;
                state.runtime.borrow_mut().settings.show_vertical_sidebar = state.sidebar_visible;
                layout_children(state);
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return true;
            }
            0x44 => {
                let active_tab = state.runtime.borrow().tabs.active_tab().cloned();
                if let Some(tab) = active_tab {
                    state
                        .runtime
                        .borrow_mut()
                        .toggle_bookmark(&tab.title, &tab.url);
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                return true;
            }
            v if v == VK_TAB.0 => {
                let next_id = {
                    let rt = state.runtime.borrow();
                    let tabs = rt.tabs.tabs();
                    if tabs.len() > 1 {
                        let idx = tabs
                            .iter()
                            .position(|t| Some(t.id) == rt.tabs.active_tab_id())
                            .unwrap_or(0);
                        let next_idx = if shift {
                            (idx + tabs.len() - 1) % tabs.len()
                        } else {
                            (idx + 1) % tabs.len()
                        };
                        Some(tabs[next_idx].id)
                    } else {
                        None
                    }
                };
                if let Some(id) = next_id {
                    activate_and_show_tab(state, id);
                }
                return true;
            }
            _ => {}
        }
    }

    if vk == VK_F5.0 {
        let tab = state.runtime.borrow().tabs.active_tab().cloned();
        if let Some(tab) = tab {
            state.webview_host.borrow().reload(tab.id, &tab.url);
        }
        return true;
    }

    if alt && vk == VK_LEFT.0 {
        let tab_id = state.runtime.borrow().tabs.active_tab_id();
        if let Some(id) = tab_id {
            state.webview_host.borrow().go_back(id);
        }
        return true;
    }

    if alt && vk == VK_RIGHT.0 {
        let tab_id = state.runtime.borrow().tabs.active_tab_id();
        if let Some(id) = tab_id {
            state.webview_host.borrow().go_forward(id);
        }
        return true;
    }

    false
}

unsafe extern "system" fn omnibox_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let parent = unsafe { windows::Win32::UI::WindowsAndMessaging::GetParent(hwnd) };
    if let Ok(parent_hwnd) = parent {
        let ptr =
            unsafe { GetWindowLongPtrW(parent_hwnd, GWLP_USERDATA) } as *mut BrowserWindowState;
        if !ptr.is_null() {
            let state = unsafe { &*ptr };
            if msg == WM_KEYDOWN {
                let vk = wparam.0 as u16;
                if vk == VK_RETURN.0 {
                    unsafe {
                        let _ = PostMessageW(
                            Some(parent_hwnd),
                            WM_OMNIBOX_SUBMIT,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    return LRESULT(0);
                }
                if vk == VK_ESCAPE.0 {
                    let current = HSTRING::from(state.last_omnibox_url.clone());
                    unsafe {
                        let _ = SetWindowTextW(hwnd, &current);
                    }
                    return LRESULT(0);
                }
                if vk == 0x41 && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 {
                    unsafe {
                        SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                    }
                    return LRESULT(0);
                }
            }
            if msg == WM_SETFOCUS || msg == WM_KILLFOCUS {
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, true);
                    let _ = InvalidateRect(Some(parent_hwnd), None, false);
                }
            }
            if let Some(orig) = state.omnibox_orig_proc {
                return unsafe { CallWindowProcW(Some(orig), hwnd, msg, wparam, lparam) };
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut BrowserWindowState;

    if msg == WM_CREATE {
        return LRESULT(0);
    }

    if msg == WM_NCCALCSIZE && wparam.0 != 0 {
        let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
        if zoomed {
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
            let frame_x = unsafe { GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) };
            let padded = unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
            let border = frame_x + padded;
            let params = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
            params.rgrc[0].left += border;
            params.rgrc[0].top += border;
            params.rgrc[0].right -= border;
            params.rgrc[0].bottom -= border;
        }
        return LRESULT(0);
    }

    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *ptr };

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => {
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut wr = RECT::default();
            unsafe {
                let _ = GetWindowRect(hwnd, &mut wr);
            }
            let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
            if !zoomed {
                let b = scale(6, state.dpi);
                let left = sx < wr.left + b;
                let right = sx >= wr.right - b;
                let top = sy < wr.top + b;
                let bottom = sy >= wr.bottom - b;
                match (left, top, right, bottom) {
                    (true, true, _, _) => return LRESULT(HTTOPLEFT as isize),
                    (_, true, true, _) => return LRESULT(HTTOPRIGHT as isize),
                    (true, _, _, true) => return LRESULT(HTBOTTOMLEFT as isize),
                    (_, _, true, true) => return LRESULT(HTBOTTOMRIGHT as isize),
                    (true, _, _, _) => return LRESULT(HTLEFT as isize),
                    (_, true, _, _) => return LRESULT(HTTOP as isize),
                    (_, _, true, _) => return LRESULT(HTRIGHT as isize),
                    (_, _, _, true) => return LRESULT(HTBOTTOM as isize),
                    _ => {}
                }
            }

            let mut pt = POINT { x: sx, y: sy };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            let strip_h = scale(BASE_TABSTRIP_H, state.dpi);
            if pt.y >= 0
                && pt.y < strip_h
                && hit_test(&state.hit_rects, pt.x, pt.y) == HitAction::None
            {
                return LRESULT(HTCAPTION as isize);
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_SIZE => {
            let mut client = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut client);
            }
            state
                .d2d
                .resize(client.right.max(1) as u32, client.bottom.max(1) as u32);
            layout_children(state);
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wparam.0 as *mut _);
            let focused = unsafe { GetFocus() } == state.omnibox;
            let dark = state.runtime.borrow().settings.theme == ThemeMode::Dark;
            let (fg, bg, brush) = match (dark, focused) {
                (false, false) => (GDI_LIGHT_TEXT, GDI_LIGHT_OMNIBOX, state.brush_light),
                (false, true) => (
                    GDI_LIGHT_TEXT,
                    GDI_LIGHT_OMNIBOX_FOCUS,
                    state.brush_light_focus,
                ),
                (true, false) => (GDI_DARK_TEXT, GDI_DARK_OMNIBOX, state.brush_dark),
                (true, true) => (
                    GDI_DARK_TEXT,
                    GDI_DARK_OMNIBOX_FOCUS,
                    state.brush_dark_focus,
                ),
            };
            unsafe {
                SetTextColor(hdc, COLORREF(fg));
                SetBkColor(hdc, COLORREF(bg));
            }
            LRESULT(brush.0 as isize)
        }
        WM_OMNIBOX_SUBMIT => {
            navigate_from_omnibox(state);
            LRESULT(0)
        }
        WM_UI_SYNC => {
            sync_omnibox_and_title(state);
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_OPEN_URL_TAB => {
            let urls: Vec<String> = state.pending_new_urls.borrow_mut().drain(..).collect();
            for url in urls {
                open_and_show_tab(state, &url, state.active_container_id);
            }
            LRESULT(0)
        }
        WM_FILTERS_READY => {
            let filters_dir = state.runtime.borrow().store.filters_dir();
            state
                .runtime
                .borrow_mut()
                .adblock
                .load_filter_directory(&filters_dir);
            let tab = state.runtime.borrow().tabs.active_tab().cloned();
            if let Some(tab) = tab {
                state.webview_host.borrow().reload(tab.id, &tab.url);
            }
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_SHORTCUT => {
            let vk = wparam.0 as u16;
            let mods = lparam.0;
            let ctrl = (mods & 1) != 0;
            let shift = (mods & 2) != 0;
            let alt = (mods & 4) != 0;
            dispatch_shortcut(state, hwnd, vk, ctrl, shift, alt);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_PERF_INIT => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_PERF_INIT);
            }
            state.perf.refresh(&state.webview_host);
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_PERF => {
            state.perf.refresh(&state.webview_host);
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_HIBERNATE => {
            let now = now_epoch_secs();
            let threshold = state.runtime.borrow().settings.hibernate_after_secs;
            let (hibernated, _) = state
                .runtime
                .borrow_mut()
                .tabs
                .hibernate_idle_tabs(now, threshold);
            if !hibernated.is_empty() {
                let trim = state
                    .runtime
                    .borrow()
                    .windows_profile
                    .trim_working_set_on_hibernate;
                for id in hibernated {
                    WebViewHost::close_or_hibernate_tab(&state.webview_host, id, trim);
                }
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let action = hit_test(&state.hit_rects, x, y);
            if action != state.hover_action {
                state.hover_action = action;
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let action = hit_test(&state.hit_rects, x, y);
            if action == HitAction::None {
                let mut client = RECT::default();
                unsafe {
                    let _ = GetClientRect(hwnd, &mut client);
                }
                let (pill_rect, _) = compute_omnibox_bounds(client.right, state.dpi);
                if x >= pill_rect.left
                    && x < pill_rect.right
                    && y >= pill_rect.top
                    && y < pill_rect.bottom
                {
                    unsafe {
                        let _ = SetFocus(Some(state.omnibox));
                        SendMessageW(state.omnibox, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                    }
                    return LRESULT(0);
                }
            }
            execute_hit_action(state, action);
            LRESULT(0)
        }
        WM_MBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if let HitAction::ActivateTab(tab_id) | HitAction::CloseTab(tab_id) =
                hit_test(&state.hit_rects, x, y)
            {
                close_tab_by_id(state, tab_id);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let action = hit_test(&state.hit_rects, x, y);
            match action {
                HitAction::Shields => {
                    open_or_focus_internal_tab(state, "qwikr://shields");
                }
                HitAction::ActivateTab(tab_id) | HitAction::CloseTab(tab_id) => {
                    show_tab_context_menu(state, tab_id);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_PAINT => {
            paint_d2d_chrome(state);
            LRESULT(0)
        }
        WM_CLOSE => {
            state.runtime.borrow().persist_all();
            let private_dir = state.runtime.borrow().store.container_profile_dir(3, true);
            WebViewHost::close_all(&state.webview_host);
            let _ = std::fs::remove_dir_all(private_dir);
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_HIBERNATE);
                let _ = KillTimer(Some(hwnd), TIMER_PERF_INIT);
                let _ = KillTimer(Some(hwnd), TIMER_PERF);
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn hit_test(rects: &[HitRect], x: i32, y: i32) -> HitAction {
    for item in rects.iter().rev() {
        if x >= item.rect.left && x < item.rect.right && y >= item.rect.top && y < item.rect.bottom
        {
            return item.action;
        }
    }
    HitAction::None
}

fn execute_hit_action(state: &mut BrowserWindowState, action: HitAction) {
    match action {
        HitAction::None => {}
        HitAction::ToggleSidebar => {
            state.sidebar_visible = !state.sidebar_visible;
            state.runtime.borrow_mut().settings.show_vertical_sidebar = state.sidebar_visible;
            layout_children(state);
            unsafe {
                let _ = InvalidateRect(Some(state.hwnd), None, false);
            }
        }
        HitAction::Back => {
            let tab_id = state.runtime.borrow().tabs.active_tab_id();
            if let Some(id) = tab_id {
                state.webview_host.borrow().go_back(id);
            }
        }
        HitAction::Forward => {
            let tab_id = state.runtime.borrow().tabs.active_tab_id();
            if let Some(id) = tab_id {
                state.webview_host.borrow().go_forward(id);
            }
        }
        HitAction::Reload => {
            let tab = state.runtime.borrow().tabs.active_tab().cloned();
            if let Some(tab) = tab {
                state.webview_host.borrow().reload(tab.id, &tab.url);
            }
        }
        HitAction::Bookmark => {
            let tab = state.runtime.borrow().tabs.active_tab().cloned();
            if let Some(tab) = tab {
                state
                    .runtime
                    .borrow_mut()
                    .toggle_bookmark(&tab.title, &tab.url);
                unsafe {
                    let _ = InvalidateRect(Some(state.hwnd), None, false);
                }
            }
        }
        HitAction::Shields => {
            let active = state.runtime.borrow().tabs.active_tab().cloned();
            if let Some(tab) = active {
                if tab.url.starts_with("qwikr://") {
                    open_or_focus_internal_tab(state, "qwikr://shields");
                    return;
                }
                if let Some(host) = extract_host_simple(&tab.url) {
                    state.runtime.borrow_mut().adblock.toggle_host_shields(host);
                    state.webview_host.borrow().reload(tab.id, &tab.url);
                    unsafe {
                        let _ = InvalidateRect(Some(state.hwnd), None, false);
                    }
                }
            }
        }
        HitAction::Container => {
            show_profile_menu(state);
        }
        HitAction::Settings => {
            show_chrome_menu(state);
        }
        HitAction::WinMinimize => unsafe {
            let _ = ShowWindow(state.hwnd, SW_MINIMIZE);
        },
        HitAction::WinMaximize => unsafe {
            if IsZoomed(state.hwnd).as_bool() {
                let _ = ShowWindow(state.hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(state.hwnd, SW_MAXIMIZE);
            }
        },
        HitAction::WinClose => unsafe {
            let _ = PostMessageW(Some(state.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        },
        HitAction::NewTab => {
            open_and_show_tab(state, "qwikr://newtab", state.active_container_id);
        }
        HitAction::NewPrivateTab => {
            open_and_show_tab(state, "qwikr://newtab", 3);
        }
        HitAction::ActivateTab(id) => {
            activate_and_show_tab(state, id);
        }
        HitAction::CloseTab(id) => {
            close_tab_by_id(state, id);
        }
    }
}

fn show_tab_context_menu(state: &mut BrowserWindowState, tab_id: u64) {
    let is_pinned = state
        .runtime
        .borrow()
        .tabs
        .tabs()
        .iter()
        .find(|t| t.id == tab_id)
        .map(|t| t.pinned)
        .unwrap_or(false);

    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let pin_label = if is_pinned {
            w!("Unpin Tab")
        } else {
            w!("Pin Tab")
        };
        let _ = AppendMenuW(menu, MF_STRING, CMD_CTX_PIN, pin_label);
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_CTX_HIBERNATE,
            w!("Hibernate Tab (Free RAM)"),
        );
        let _ = AppendMenuW(menu, MF_STRING, CMD_CTX_NEW_PRIVATE, w!("New Private Tab"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_CTX_CLOSE, w!("Close Tab"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            Some(0),
            state.hwnd,
            None,
        );
        let _ = DestroyMenu(menu);

        match cmd.0 as usize {
            CMD_CTX_PIN => {
                state
                    .runtime
                    .borrow_mut()
                    .tabs
                    .set_pinned(tab_id, !is_pinned);
                let _ = InvalidateRect(Some(state.hwnd), None, false);
            }
            CMD_CTX_HIBERNATE => {
                let changed = state.runtime.borrow_mut().tabs.hibernate_tab(tab_id);
                if changed {
                    let trim = state
                        .runtime
                        .borrow()
                        .windows_profile
                        .trim_working_set_on_hibernate;
                    WebViewHost::close_or_hibernate_tab(&state.webview_host, tab_id, trim);
                    let _ = InvalidateRect(Some(state.hwnd), None, false);
                }
            }
            CMD_CTX_NEW_PRIVATE => open_and_show_tab(state, "qwikr://newtab", 3),
            CMD_CTX_CLOSE => close_tab_by_id(state, tab_id),
            _ => {}
        }
    }
}

fn color_rgb(hex: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}

fn rect_f(r: RECT) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left as f32,
        top: r.top as f32,
        right: r.right as f32,
        bottom: r.bottom as f32,
    }
}

fn rounded_f(r: RECT, rad: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: rect_f(r),
        radiusX: rad,
        radiusY: rad,
    }
}

fn make_brush(
    target: &ID2D1HwndRenderTarget,
    hex: u32,
    alpha: f32,
) -> Option<ID2D1SolidColorBrush> {
    let col = color_rgb(hex, alpha);
    unsafe { target.CreateSolidColorBrush(&col, None).ok() }
}

fn draw_d2d_text(
    target: &ID2D1HwndRenderTarget,
    fmt: &IDWriteTextFormat,
    text: &str,
    rect: RECT,
    brush: &ID2D1SolidColorBrush,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let rf = rect_f(rect);
    unsafe {
        target.DrawText(
            &wide,
            fmt,
            &rf,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

fn pt(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn paint_d2d_chrome(state: &mut BrowserWindowState) {
    let mut ps = PAINTSTRUCT::default();
    let _hdc = unsafe { BeginPaint(state.hwnd, &mut ps) };

    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(state.hwnd, &mut client);
    }

    let Some(target) = state.d2d.ensure_target(
        state.hwnd,
        client.right.max(1) as u32,
        client.bottom.max(1) as u32,
    ) else {
        unsafe {
            let _ = EndPaint(state.hwnd, &ps);
        }
        return;
    };

    // Snapshot runtime state
    let (
        theme,
        active_url,
        is_bookmarked,
        shield_label,
        shields_on,
        container_label,
        container_color_hex,
        tabs_snapshot,
        active_id,
        total_blocked,
        total_ram,
        container_colors,
    ) = {
        let rt = state.runtime.borrow();
        let active = rt.tabs.active_tab();
        let url = active.map(|t| t.url.clone()).unwrap_or_default();
        let bookmarked = !url.is_empty() && rt.bookmarks.iter().any(|b| b.url == url);
        let tab_blocked = active.map(|t| t.blocked_on_tab).unwrap_or(0);
        let shields_on = extract_host_simple(&url)
            .map(|h| rt.adblock.is_shields_enabled_for_host(h))
            .unwrap_or(true);
        let s_lbl = if shields_on {
            format!("Shield {tab_blocked}")
        } else {
            String::from("Paused")
        };
        let display_cid = active
            .filter(|t| t.container_id == 3)
            .map(|t| t.container_id)
            .unwrap_or(state.active_container_id);
        let c_profile = rt.tabs.container(display_cid);
        let c_name = c_profile
            .map(|c| c.name.clone())
            .unwrap_or_else(|| String::from("Personal"));
        let c_hex = c_profile.map(|c| c.accent_rgb).unwrap_or(0x0B57D0);
        let colors: Vec<(u32, u32)> = rt
            .tabs
            .containers()
            .iter()
            .map(|c| (c.id, c.accent_rgb))
            .collect();
        (
            rt.settings.theme,
            url,
            bookmarked,
            s_lbl,
            shields_on,
            c_name,
            c_hex,
            rt.tabs.tabs().to_vec(),
            rt.tabs.active_tab_id(),
            rt.adblock.blocked_count(),
            rt.tabs.total_estimated_ram_mib(),
            colors,
        )
    };

    let pal = Palette::for_theme(theme);
    state.hit_rects.clear();
    let dpi = state.dpi;
    let strip_h = scale(BASE_TABSTRIP_H, dpi);
    let toolbar_h = scale(BASE_TOOLBAR_H, dpi);
    let top_chrome_h = strip_h + toolbar_h;
    let sidebar_w = if state.sidebar_visible {
        scale(BASE_SIDEBAR_W, dpi)
    } else {
        0
    };
    let s = |v: i32| scale(v, dpi);
    let sf = |v: f32| v * (dpi as f32 / 96.0);

    unsafe {
        target.BeginDraw();
        target.Clear(Some(&color_rgb(pal.toolbar_bg, 1.0)));
    }

    let stroke_round = state.d2d.stroke_round.as_ref();

    let Some(b_strip) = make_brush(&target, pal.strip_bg, 1.0) else {
        unsafe {
            let _ = target.EndDraw(None, None);
            let _ = EndPaint(state.hwnd, &ps);
        }
        return;
    };
    let b_toolbar = make_brush(&target, pal.toolbar_bg, 1.0).unwrap();
    let b_tab_hover = make_brush(&target, pal.tab_hover, 1.0).unwrap();
    let b_divider = make_brush(&target, pal.tab_divider, 1.0).unwrap();
    let b_omnibox = make_brush(&target, pal.omnibox_bg, 1.0).unwrap();
    let b_omnibox_focus = make_brush(&target, pal.omnibox_focus_bg, 1.0).unwrap();
    let b_ring = make_brush(&target, pal.omnibox_ring, 1.0).unwrap();
    let b_border = make_brush(&target, pal.border, 1.0).unwrap();
    let b_text = make_brush(&target, pal.text, 1.0).unwrap();
    let b_muted = make_brush(&target, pal.muted, 1.0).unwrap();
    let b_hover_pill = make_brush(&target, pal.hover_pill, 1.0).unwrap();
    let b_accent = make_brush(&target, pal.accent, 1.0).unwrap();
    let b_accent_bg = make_brush(&target, pal.accent, 0.12).unwrap();
    let b_green = make_brush(&target, pal.green, 1.0).unwrap();
    let b_green_bg = make_brush(&target, pal.green_bg, 1.0).unwrap();
    let b_red = make_brush(&target, pal.red, 1.0).unwrap();
    let b_red_bg = make_brush(&target, pal.red_bg, 1.0).unwrap();
    let b_gold = make_brush(&target, pal.gold, 1.0).unwrap();
    let b_purple = make_brush(&target, pal.purple, 1.0).unwrap();
    let b_purple_bg = make_brush(&target, pal.purple_bg, 1.0).unwrap();
    let b_close_win = make_brush(&target, pal.close_win_hover, 1.0).unwrap();
    let b_white = make_brush(&target, 0xFFFFFF, 1.0).unwrap();
    let b_sidebar = make_brush(&target, pal.sidebar_bg, 1.0).unwrap();
    let b_sidebar_card = make_brush(&target, pal.sidebar_card, 1.0).unwrap();

    // 1. Row 1: Chrome-style Horizontal Tab Strip
    unsafe {
        target.FillRectangle(
            &D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: client.right as f32,
                bottom: strip_h as f32,
            },
            &b_strip,
        );
    }

    // Window Caption Buttons (-, [], X) on top-right of Row 1
    let cap_w = s(46);
    let cap_actions = [
        (client.right - cap_w * 3, HitAction::WinMinimize),
        (client.right - cap_w * 2, HitAction::WinMaximize),
        (client.right - cap_w, HitAction::WinClose),
    ];
    for (cx0, act) in cap_actions {
        let cr = RECT {
            left: cx0,
            top: 0,
            right: cx0 + cap_w,
            bottom: strip_h,
        };
        if state.hover_action == act {
            let bg = if act == HitAction::WinClose {
                &b_close_win
            } else {
                &b_tab_hover
            };
            unsafe {
                target.FillRectangle(&rect_f(cr), bg);
            }
        }
        let mx = (cr.left + cr.right) as f32 * 0.5;
        let my = (cr.top + cr.bottom) as f32 * 0.5;
        let fg = if state.hover_action == act && act == HitAction::WinClose {
            &b_white
        } else {
            &b_text
        };
        unsafe {
            match act {
                HitAction::WinMinimize => {
                    target.DrawLine(
                        pt(mx - sf(5.0), my),
                        pt(mx + sf(5.0), my),
                        fg,
                        1.1,
                        stroke_round,
                    );
                }
                HitAction::WinMaximize => {
                    let bx = D2D_RECT_F {
                        left: mx - sf(4.5),
                        top: my - sf(4.5),
                        right: mx + sf(4.5),
                        bottom: my + sf(4.5),
                    };
                    target.DrawRectangle(&bx, fg, 1.1, stroke_round);
                }
                HitAction::WinClose => {
                    target.DrawLine(
                        pt(mx - sf(4.5), my - sf(4.5)),
                        pt(mx + sf(4.5), my + sf(4.5)),
                        fg,
                        1.2,
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(mx + sf(4.5), my - sf(4.5)),
                        pt(mx - sf(4.5), my + sf(4.5)),
                        fg,
                        1.2,
                        stroke_round,
                    );
                }
                _ => {}
            }
        }
        state.hit_rects.push(HitRect {
            rect: cr,
            action: act,
        });
    }

    // Horizontal tabs inside Row 1
    let strip_left = s(10);
    let plus_w = s(32);
    let strip_limit = (client.right - cap_w * 3 - plus_w - s(16)).max(strip_left + s(120));
    let tab_count = tabs_snapshot.len().max(1) as i32;
    let tab_w = ((strip_limit - strip_left) / tab_count).clamp(s(96), s(228));
    let tab_top = s(6);

    let mut last_tab_right = strip_left;
    for (idx, tab) in tabs_snapshot.iter().enumerate() {
        let x0 = strip_left + (idx as i32) * tab_w;
        let x1 = x0 + tab_w - s(2);
        if x1 > strip_limit {
            break;
        }
        last_tab_right = x1 + s(2);
        let is_active = Some(tab.id) == active_id;
        let is_hover = state.hover_action == HitAction::ActivateTab(tab.id)
            || state.hover_action == HitAction::CloseTab(tab.id);

        let tr = RECT {
            left: x0,
            top: tab_top,
            right: x1,
            bottom: strip_h,
        };

        if is_active {
            // Active tab merges smoothly into the toolbar below
            let active_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x0 as f32,
                    top: tab_top as f32,
                    right: x1 as f32,
                    bottom: (strip_h + s(8)) as f32,
                },
                radiusX: sf(10.0),
                radiusY: sf(10.0),
            };
            unsafe {
                target.FillRoundedRectangle(&active_rr, &b_toolbar);
                target.DrawRoundedRectangle(&active_rr, &b_border, 1.0, stroke_round);
            }
        } else {
            if is_hover {
                let hover_rr = rounded_f(
                    RECT {
                        left: x0 + s(2),
                        top: tab_top + s(2),
                        right: x1 - s(2),
                        bottom: strip_h - s(4),
                    },
                    sf(7.0),
                );
                unsafe {
                    target.FillRoundedRectangle(&hover_rr, &b_tab_hover);
                }
            }
            let next_active = tabs_snapshot
                .get(idx + 1)
                .map(|n| Some(n.id) == active_id)
                .unwrap_or(false);
            if !next_active && !is_hover {
                unsafe {
                    target.DrawLine(
                        pt((x1 - 1) as f32, (tab_top + s(7)) as f32),
                        pt((x1 - 1) as f32, (strip_h - s(9)) as f32),
                        &b_divider,
                        1.0,
                        stroke_round,
                    );
                }
            }
        }

        // Container-tinted favicon circle
        let c_hex = container_colors
            .iter()
            .find(|(cid, _)| *cid == tab.container_id)
            .map(|(_, c)| *c)
            .unwrap_or(pal.accent);
        let b_tab_accent = make_brush(&target, c_hex, 1.0).unwrap();
        let b_tab_bg = make_brush(&target, c_hex, 0.14).unwrap();
        let ico_sz = s(17);
        let ico_y = (tr.top + tr.bottom - ico_sz) / 2;
        let ico_rect = RECT {
            left: x0 + s(10),
            top: ico_y,
            right: x0 + s(10) + ico_sz,
            bottom: ico_y + ico_sz,
        };
        unsafe {
            target.FillRoundedRectangle(&rounded_f(ico_rect, sf(5.0)), &b_tab_bg);
        }
        let mono = tab
            .title
            .chars()
            .next()
            .unwrap_or('Q')
            .to_ascii_uppercase()
            .to_string();
        draw_d2d_text(
            &target,
            &state.d2d.fmt_center,
            &mono,
            ico_rect,
            &b_tab_accent,
        );

        state.hit_rects.push(HitRect {
            rect: tr,
            action: HitAction::ActivateTab(tab.id),
        });

        let close_rect = RECT {
            left: x1 - s(24),
            top: tab_top + s(6),
            right: x1 - s(6),
            bottom: strip_h - s(6),
        };
        state.hit_rects.push(HitRect {
            rect: close_rect,
            action: HitAction::CloseTab(tab.id),
        });

        let tag = match (tab.pinned, tab.lifecycle) {
            (true, _) => "PIN · ",
            (false, TabLifecycle::Hibernated) => "ZZZ · ",
            _ => "",
        };
        let label = format!("{tag}{}", tab.title);
        draw_d2d_text(
            &target,
            if is_active {
                &state.d2d.fmt_bold
            } else {
                &state.d2d.fmt_ui
            },
            &label,
            RECT {
                left: ico_rect.right + s(7),
                top: tr.top,
                right: close_rect.left - s(2),
                bottom: tr.bottom,
            },
            if is_active { &b_text } else { &b_muted },
        );

        if is_active || is_hover {
            if state.hover_action == HitAction::CloseTab(tab.id) {
                unsafe {
                    target.FillRoundedRectangle(&rounded_f(close_rect, sf(9.0)), &b_hover_pill);
                }
            }
            let x_cx = (close_rect.left + close_rect.right) as f32 * 0.5;
            let x_cy = (close_rect.top + close_rect.bottom) as f32 * 0.5;
            unsafe {
                target.DrawLine(
                    pt(x_cx - sf(3.8), x_cy - sf(3.8)),
                    pt(x_cx + sf(3.8), x_cy + sf(3.8)),
                    &b_muted,
                    sf(1.45),
                    stroke_round,
                );
                target.DrawLine(
                    pt(x_cx + sf(3.8), x_cy - sf(3.8)),
                    pt(x_cx - sf(3.8), x_cy + sf(3.8)),
                    &b_muted,
                    sf(1.45),
                    stroke_round,
                );
            }
        }
    }

    // '+' New Tab button right after last tab
    let plus_rect = RECT {
        left: last_tab_right + s(4),
        top: tab_top + s(3),
        right: last_tab_right + s(32),
        bottom: strip_h - s(5),
    };
    if state.hover_action == HitAction::NewTab {
        unsafe {
            target.FillRoundedRectangle(&rounded_f(plus_rect, sf(14.0)), &b_tab_hover);
        }
    }
    let px = (plus_rect.left + plus_rect.right) as f32 * 0.5;
    let py_mid = (plus_rect.top + plus_rect.bottom) as f32 * 0.5;
    unsafe {
        target.DrawLine(
            pt(px - sf(5.8), py_mid),
            pt(px + sf(5.8), py_mid),
            &b_muted,
            sf(1.6),
            stroke_round,
        );
        target.DrawLine(
            pt(px, py_mid - sf(5.8)),
            pt(px, py_mid + sf(5.8)),
            &b_muted,
            sf(1.6),
            stroke_round,
        );
    }
    state.hit_rects.push(HitRect {
        rect: plus_rect,
        action: HitAction::NewTab,
    });

    // 2. Row 2: Clean Chrome Toolbar
    unsafe {
        target.FillRectangle(
            &D2D_RECT_F {
                left: 0.0,
                top: strip_h as f32,
                right: client.right as f32,
                bottom: top_chrome_h as f32,
            },
            &b_toolbar,
        );
        target.DrawLine(
            pt(0.0, top_chrome_h as f32 - 0.5),
            pt(client.right as f32, top_chrome_h as f32 - 0.5),
            &b_border,
            1.0,
            stroke_round,
        );
    }

    // Left Nav Cluster: Back, Forward, Reload
    let nav_y = strip_h + s(7);
    let nav_sz = s(30);
    let nav_specs = [
        (s(10), HitAction::Back),
        (s(44), HitAction::Forward),
        (s(78), HitAction::Reload),
    ];
    for (nx, action) in nav_specs {
        let r = RECT {
            left: nx,
            top: nav_y,
            right: nx + nav_sz,
            bottom: nav_y + nav_sz,
        };
        if state.hover_action == action {
            unsafe {
                target.FillRoundedRectangle(&rounded_f(r, sf(15.0)), &b_hover_pill);
            }
        }
        let cx = (r.left + r.right) as f32 * 0.5;
        let cy = (r.top + r.bottom) as f32 * 0.5;
        unsafe {
            match action {
                HitAction::Back => {
                    target.DrawLine(
                        pt(cx - sf(5.0), cy),
                        pt(cx + sf(5.0), cy),
                        &b_muted,
                        1.6,
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(cx - sf(5.0), cy),
                        pt(cx - sf(0.5), cy - sf(4.5)),
                        &b_muted,
                        1.6,
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(cx - sf(5.0), cy),
                        pt(cx - sf(0.5), cy + sf(4.5)),
                        &b_muted,
                        1.6,
                        stroke_round,
                    );
                }
                HitAction::Forward => {
                    target.DrawLine(
                        pt(cx - sf(5.0), cy),
                        pt(cx + sf(5.0), cy),
                        &b_muted,
                        1.6,
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(cx + sf(5.0), cy),
                        pt(cx + sf(0.5), cy - sf(4.5)),
                        &b_muted,
                        1.6,
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(cx + sf(5.0), cy),
                        pt(cx + sf(0.5), cy + sf(4.5)),
                        &b_muted,
                        1.6,
                        stroke_round,
                    );
                }
                HitAction::Reload => {
                    let el = D2D1_ELLIPSE {
                        point: pt(cx, cy),
                        radiusX: sf(5.5),
                        radiusY: sf(5.5),
                    };
                    target.DrawEllipse(&el, &b_muted, sf(1.5), stroke_round);
                    target.DrawLine(
                        pt(cx + sf(2.5), cy - sf(5.5)),
                        pt(cx + sf(6.0), cy - sf(5.5)),
                        &b_muted,
                        sf(1.6),
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(cx + sf(6.0), cy - sf(5.5)),
                        pt(cx + sf(6.0), cy - sf(2.0)),
                        &b_muted,
                        sf(1.6),
                        stroke_round,
                    );
                }
                _ => {}
            }
        }
        state.hit_rects.push(HitRect { rect: r, action });
    }

    // Center Chrome Pill Omnibox
    let (pill_rect, _) = compute_omnibox_bounds(client.right, dpi);
    let omnibox_focused = unsafe { GetFocus() } == state.omnibox;
    let pill_rr = rounded_f(pill_rect, sf(12.0));
    unsafe {
        if omnibox_focused {
            let glow_rr = rounded_f(
                RECT {
                    left: pill_rect.left - s(2),
                    top: pill_rect.top - s(2),
                    right: pill_rect.right + s(2),
                    bottom: pill_rect.bottom + s(2),
                },
                sf(14.0),
            );
            target.DrawRoundedRectangle(&glow_rr, &b_accent_bg, sf(3.2), stroke_round);
        }
        target.FillRoundedRectangle(
            &pill_rr,
            if omnibox_focused {
                &b_omnibox_focus
            } else {
                &b_omnibox
            },
        );
        target.DrawRoundedRectangle(
            &pill_rr,
            if omnibox_focused { &b_ring } else { &b_border },
            if omnibox_focused { sf(1.4) } else { 1.0 },
            stroke_round,
        );
    }

    // Lock / Info icon inside left of pill
    let lx = pill_rect.left as f32 + sf(17.0);
    let ly = (pill_rect.top + pill_rect.bottom) as f32 * 0.5;
    let lock_brush = if active_url.starts_with("https://") {
        &b_green
    } else if active_url.starts_with("qwikr://") {
        &b_accent
    } else {
        &b_muted
    };
    unsafe {
        let body = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: lx - sf(4.5),
                top: ly - sf(1.0),
                right: lx + sf(4.5),
                bottom: ly + sf(5.5),
            },
            radiusX: sf(1.5),
            radiusY: sf(1.5),
        };
        target.DrawRoundedRectangle(&body, lock_brush, sf(1.3), stroke_round);
        let shackle = D2D1_ELLIPSE {
            point: pt(lx, ly - sf(2.0)),
            radiusX: sf(2.8),
            radiusY: sf(3.2),
        };
        target.DrawEllipse(&shackle, lock_brush, sf(1.3), stroke_round);
    }

    // Bookmark star inside right of pill (crisp vector 5-point star matching Chrome)
    let star_rect = RECT {
        left: pill_rect.right - s(33),
        top: pill_rect.top + s(2),
        right: pill_rect.right - s(4),
        bottom: pill_rect.bottom - s(2),
    };
    if state.hover_action == HitAction::Bookmark {
        unsafe {
            target.FillRoundedRectangle(&rounded_f(star_rect, sf(13.0)), &b_hover_pill);
        }
    }
    let st_cx = (star_rect.left + star_rect.right) as f32 * 0.5;
    let st_cy = (star_rect.top + star_rect.bottom) as f32 * 0.5;
    draw_star_d2d(
        &state.d2d.factory,
        &target,
        (st_cx, st_cy),
        (sf(7.8), sf(3.4)),
        is_bookmarked,
        if is_bookmarked { &b_gold } else { &b_muted },
        stroke_round,
    );
    state.hit_rects.push(HitRect {
        rect: star_rect,
        action: HitAction::Bookmark,
    });

    // Right Toolbar Cluster: Shields pill, Container pill, Sidebar toggle, 3-dot Menu/Settings
    let rx = pill_rect.right + s(10);
    let pill_h = s(28);
    let py = strip_h + (toolbar_h - pill_h) / 2;

    let sh_rect = RECT {
        left: rx,
        top: py,
        right: rx + s(86),
        bottom: py + pill_h,
    };
    let sh_rr = rounded_f(sh_rect, sf(10.0));
    let sh_fg = if shields_on { &b_green } else { &b_red };
    unsafe {
        target.FillRoundedRectangle(&sh_rr, if shields_on { &b_green_bg } else { &b_red_bg });
        target.DrawRoundedRectangle(
            &sh_rr,
            if state.hover_action == HitAction::Shields {
                sh_fg
            } else {
                &b_border
            },
            1.0,
            stroke_round,
        );
    }
    draw_shield_d2d(
        &state.d2d.factory,
        &target,
        (
            sh_rect.left as f32 + sf(15.0),
            (sh_rect.top + sh_rect.bottom) as f32 * 0.5,
        ),
        sf(6.2),
        sh_fg,
        stroke_round,
    );
    draw_d2d_text(
        &target,
        &state.d2d.fmt_small,
        &shield_label,
        RECT {
            left: sh_rect.left + s(25),
            top: sh_rect.top,
            right: sh_rect.right - s(6),
            bottom: sh_rect.bottom,
        },
        sh_fg,
    );
    state.hit_rects.push(HitRect {
        rect: sh_rect,
        action: HitAction::Shields,
    });

    let ct_rect = RECT {
        left: sh_rect.right + s(8),
        top: py,
        right: sh_rect.right + s(98),
        bottom: py + pill_h,
    };
    let b_cont = make_brush(&target, container_color_hex, 1.0).unwrap();
    let ct_rr = rounded_f(ct_rect, sf(10.0));
    unsafe {
        target.FillRoundedRectangle(&ct_rr, &b_omnibox);
        target.DrawRoundedRectangle(
            &ct_rr,
            if state.hover_action == HitAction::Container {
                &b_accent
            } else {
                &b_border
            },
            1.0,
            stroke_round,
        );
        target.FillEllipse(
            &D2D1_ELLIPSE {
                point: pt(
                    ct_rect.left as f32 + sf(13.0),
                    (ct_rect.top + ct_rect.bottom) as f32 * 0.5,
                ),
                radiusX: sf(3.5),
                radiusY: sf(3.5),
            },
            &b_cont,
        );
    }
    draw_d2d_text(
        &target,
        &state.d2d.fmt_small,
        &container_label,
        RECT {
            left: ct_rect.left + s(21),
            top: ct_rect.top,
            right: ct_rect.right - s(6),
            bottom: ct_rect.bottom,
        },
        &b_text,
    );
    state.hit_rects.push(HitRect {
        rect: ct_rect,
        action: HitAction::Container,
    });

    // Chrome-style 3-dot Menu button (New Tab, Private, Close, Bookmarks, Sidebar, Shields, Settings)
    let set_rect = RECT {
        left: ct_rect.right + s(8),
        top: py,
        right: ct_rect.right + s(38),
        bottom: py + pill_h,
    };
    if state.hover_action == HitAction::Settings {
        unsafe {
            target.FillRoundedRectangle(&rounded_f(set_rect, sf(14.0)), &b_hover_pill);
        }
    }
    let mx = (set_rect.left + set_rect.right) as f32 * 0.5;
    let my = (set_rect.top + set_rect.bottom) as f32 * 0.5;
    unsafe {
        for dy in [-4.5_f32, 0.0, 4.5] {
            target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(mx, my + sf(dy)),
                    radiusX: sf(1.5),
                    radiusY: sf(1.5),
                },
                &b_muted,
            );
        }
    }
    state.hit_rects.push(HitRect {
        rect: set_rect,
        action: HitAction::Settings,
    });

    // 3. Optional Vertical Tabs Sidebar (when toggled on via button or Ctrl+B)
    if state.sidebar_visible && sidebar_w > 0 {
        unsafe {
            target.FillRectangle(
                &D2D_RECT_F {
                    left: 0.0,
                    top: top_chrome_h as f32,
                    right: sidebar_w as f32,
                    bottom: client.bottom as f32,
                },
                &b_sidebar,
            );
            target.DrawLine(
                pt(sidebar_w as f32 - 0.5, top_chrome_h as f32),
                pt(sidebar_w as f32 - 0.5, client.bottom as f32),
                &b_border,
                1.0,
                stroke_round,
            );
        }

        let top_y = top_chrome_h + s(8);
        let top_h = s(28);
        let nt_rect = RECT {
            left: s(10),
            top: top_y,
            right: sidebar_w - s(88),
            bottom: top_y + top_h,
        };
        unsafe {
            target.FillRoundedRectangle(
                &rounded_f(nt_rect, sf(8.0)),
                if state.hover_action == HitAction::NewTab {
                    &b_hover_pill
                } else {
                    &b_accent_bg
                },
            );
        }
        draw_d2d_text(
            &target,
            &state.d2d.fmt_center,
            "+ New Tab",
            nt_rect,
            &b_accent,
        );
        state.hit_rects.push(HitRect {
            rect: nt_rect,
            action: HitAction::NewTab,
        });

        let pv_rect = RECT {
            left: nt_rect.right + s(6),
            top: top_y,
            right: sidebar_w - s(10),
            bottom: top_y + top_h,
        };
        unsafe {
            target.FillRoundedRectangle(
                &rounded_f(pv_rect, sf(8.0)),
                if state.hover_action == HitAction::NewPrivateTab {
                    &b_hover_pill
                } else {
                    &b_purple_bg
                },
            );
        }
        draw_d2d_text(
            &target,
            &state.d2d.fmt_center,
            "Private",
            pv_rect,
            &b_purple,
        );
        state.hit_rects.push(HitRect {
            rect: pv_rect,
            action: HitAction::NewPrivateTab,
        });

        let list_top = top_chrome_h + s(BASE_SIDEBAR_TOP_H);
        let footer_top = (client.bottom - s(BASE_SIDEBAR_FOOTER_H)).max(list_top);
        let row_h = s(BASE_TAB_ROW_H);

        for (i, tab) in tabs_snapshot.iter().enumerate() {
            let y0 = list_top + (i as i32) * row_h;
            let y1 = y0 + row_h - s(4);
            if y1 > footer_top {
                break;
            }
            let row_rect = RECT {
                left: s(10),
                top: y0,
                right: sidebar_w - s(10),
                bottom: y1,
            };
            let is_active = Some(tab.id) == active_id;
            let is_hover = state.hover_action == HitAction::ActivateTab(tab.id)
                || state.hover_action == HitAction::CloseTab(tab.id);
            let row_rr = rounded_f(row_rect, sf(8.0));

            unsafe {
                if is_active {
                    target.FillRoundedRectangle(&row_rr, &b_sidebar_card);
                    target.DrawRoundedRectangle(&row_rr, &b_border, 1.0, stroke_round);
                } else if is_hover {
                    target.FillRoundedRectangle(&row_rr, &b_hover_pill);
                }
            }

            state.hit_rects.push(HitRect {
                rect: row_rect,
                action: HitAction::ActivateTab(tab.id),
            });

            let close_rect = RECT {
                left: row_rect.right - s(24),
                top: row_rect.top + s(5),
                right: row_rect.right - s(4),
                bottom: row_rect.bottom - s(5),
            };
            state.hit_rects.push(HitRect {
                rect: close_rect,
                action: HitAction::CloseTab(tab.id),
            });

            draw_d2d_text(
                &target,
                if is_active {
                    &state.d2d.fmt_bold
                } else {
                    &state.d2d.fmt_ui
                },
                &tab.title,
                RECT {
                    left: row_rect.left + s(10),
                    top: row_rect.top,
                    right: close_rect.left - s(2),
                    bottom: row_rect.bottom,
                },
                if tab.lifecycle == TabLifecycle::Hibernated {
                    &b_muted
                } else {
                    &b_text
                },
            );
        }

        let status_h = scale(BASE_STATUSBAR_H, dpi);
        let status_card = RECT {
            left: s(10),
            top: footer_top + s(4),
            right: sidebar_w - s(10),
            bottom: client.bottom - status_h - s(8),
        };
        unsafe {
            target.FillRoundedRectangle(&rounded_f(status_card, sf(8.0)), &b_sidebar_card);
            target.DrawRoundedRectangle(
                &rounded_f(status_card, sf(8.0)),
                &b_border,
                1.0,
                stroke_round,
            );
        }
        let footer_text = format!("Blocked: {total_blocked}  ·  ~{total_ram} MB");
        draw_d2d_text(
            &target,
            &state.d2d.fmt_small,
            &footer_text,
            RECT {
                left: status_card.left + s(10),
                top: status_card.top,
                right: status_card.right - s(8),
                bottom: status_card.bottom,
            },
            &b_muted,
        );
    }

    // 4. Bottom status strip (live Qwikr-specific CPU & RAM metrics, refreshed every 60s)
    let status_h = scale(BASE_STATUSBAR_H, dpi);
    let status_top = (client.bottom - status_h).max(top_chrome_h);
    let status_rect = RECT {
        left: 0,
        top: status_top,
        right: client.right,
        bottom: client.bottom,
    };
    unsafe {
        target.FillRectangle(&rect_f(status_rect), &b_sidebar);
        target.DrawLine(
            pt(0.0, status_top as f32 + 0.5),
            pt(client.right as f32, status_top as f32 + 0.5),
            &b_border,
            1.0,
            stroke_round,
        );
        target.FillEllipse(
            &D2D1_ELLIPSE {
                point: pt(sf(13.0), (status_top + client.bottom) as f32 * 0.5),
                radiusX: sf(3.2),
                radiusY: sf(3.2),
            },
            &b_green,
        );
    }
    let perf_text = state.perf.format_label();
    draw_d2d_text(
        &target,
        &state.d2d.fmt_small,
        &perf_text,
        RECT {
            left: s(22),
            top: status_top,
            right: client.right - s(12),
            bottom: client.bottom,
        },
        &b_muted,
    );

    let end_res = unsafe { target.EndDraw(None, None) };
    if end_res.is_err() {
        state.d2d.target = None;
    }

    unsafe {
        let _ = EndPaint(state.hwnd, &ps);
    }
}

fn draw_shield_d2d(
    factory: &ID2D1Factory,
    target: &ID2D1HwndRenderTarget,
    center: (f32, f32),
    r: f32,
    brush: &ID2D1SolidColorBrush,
    stroke_style: Option<&ID2D1StrokeStyle>,
) {
    let (cx, cy) = center;
    let Ok(geo) = (unsafe { factory.CreatePathGeometry() }) else {
        return;
    };
    let Ok(sink) = (unsafe { geo.Open() }) else {
        return;
    };
    let pts = [
        Vector2 { X: cx, Y: cy - r },
        Vector2 {
            X: cx + r * 0.85,
            Y: cy - r * 0.55,
        },
        Vector2 {
            X: cx + r * 0.78,
            Y: cy + r * 0.25,
        },
        Vector2 {
            X: cx,
            Y: cy + r * 0.95,
        },
        Vector2 {
            X: cx - r * 0.78,
            Y: cy + r * 0.25,
        },
        Vector2 {
            X: cx - r * 0.85,
            Y: cy - r * 0.55,
        },
    ];
    unsafe {
        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
        for p in &pts[1..] {
            sink.AddLine(*p);
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = sink.Close();
        target.DrawGeometry(&geo, brush, 1.4, stroke_style);
    }
}

fn draw_star_d2d(
    factory: &ID2D1Factory,
    target: &ID2D1HwndRenderTarget,
    center: (f32, f32),
    radii: (f32, f32),
    filled: bool,
    brush: &ID2D1SolidColorBrush,
    stroke_style: Option<&ID2D1StrokeStyle>,
) {
    let (cx, cy) = center;
    let (outer_r, inner_r) = radii;
    let Ok(geo) = (unsafe { factory.CreatePathGeometry() }) else {
        return;
    };
    let Ok(sink) = (unsafe { geo.Open() }) else {
        return;
    };
    let mut pts = [Vector2::default(); 10];
    for (i, slot) in pts.iter_mut().enumerate() {
        let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * (std::f32::consts::PI / 5.0);
        let r = if i % 2 == 0 { outer_r } else { inner_r };
        *slot = Vector2 {
            X: cx + r * angle.cos(),
            Y: cy + r * angle.sin(),
        };
    }
    unsafe {
        sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
        for p in &pts[1..] {
            sink.AddLine(*p);
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        let _ = sink.Close();
        if filled {
            target.FillGeometry(&geo, brush, None);
            target.DrawGeometry(&geo, brush, 1.1, stroke_style);
        } else {
            target.DrawGeometry(&geo, brush, 1.5, stroke_style);
        }
    }
}

fn show_profile_menu(state: &mut BrowserWindowState) {
    let profiles: Vec<(u32, String)> = state
        .runtime
        .borrow()
        .tabs
        .containers()
        .iter()
        .filter(|c| !c.ephemeral)
        .map(|c| (c.id, c.name.clone()))
        .collect();
    let active_id = state.active_container_id;
    let active_name = profiles
        .iter()
        .find(|(id, _)| *id == active_id)
        .map(|(_, n)| n.as_str())
        .unwrap_or("Personal");

    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        for (id, name) in &profiles {
            let flags = MF_STRING
                | if *id == active_id {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            let label = HSTRING::from(format!("Profile: {name}"));
            let _ = AppendMenuW(menu, flags, CMD_PROF_BASE + (*id as usize), &label);
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let new_in_label = HSTRING::from(format!("New Tab in {active_name}"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_PROF_NEW_IN_ACTIVE, &new_in_label);
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_PROF_NEW_PRIVATE,
            w!("New Private Tab\tCtrl+Shift+P"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_PROF_MANAGE,
            w!("Manage Profiles & Settings"),
        );

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            Some(0),
            state.hwnd,
            None,
        );
        let _ = DestroyMenu(menu);

        let chosen = cmd.0 as usize;
        if (CMD_PROF_BASE..CMD_PROF_NEW_IN_ACTIVE).contains(&chosen) {
            let id = (chosen - CMD_PROF_BASE) as u32;
            state.active_container_id = id;
            let _ = InvalidateRect(Some(state.hwnd), None, false);
        } else if chosen == CMD_PROF_NEW_IN_ACTIVE {
            open_and_show_tab(state, "qwikr://newtab", state.active_container_id);
        } else if chosen == CMD_PROF_NEW_PRIVATE {
            open_and_show_tab(state, "qwikr://newtab", 3);
        } else if chosen == CMD_PROF_MANAGE {
            open_or_focus_internal_tab(state, "qwikr://settings");
        }
    }
}

fn show_chrome_menu(state: &mut BrowserWindowState) {
    let is_bookmarked = {
        let rt = state.runtime.borrow();
        rt.tabs
            .active_tab()
            .is_some_and(|t| rt.bookmarks.iter().any(|b| b.url == t.url))
    };

    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let _ = AppendMenuW(menu, MF_STRING, CMD_MENU_NEW_TAB, w!("New Tab\tCtrl+T"));
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_MENU_NEW_PRIVATE,
            w!("New Private Tab\tCtrl+Shift+P"),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_MENU_CLOSE_TAB,
            w!("Close Current Tab\tCtrl+W"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let bm_label = if is_bookmarked {
            w!("Remove Bookmark\tCtrl+D")
        } else {
            w!("Bookmark This Page\tCtrl+D")
        };
        let _ = AppendMenuW(menu, MF_STRING, CMD_MENU_BOOKMARK, bm_label);
        let _ = AppendMenuW(menu, MF_STRING, CMD_MENU_RELOAD, w!("Reload\tCtrl+R"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, CMD_MENU_SHIELDS, w!("Shields & Adblocker"));
        let sb_flags = MF_STRING
            | if state.sidebar_visible {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
        let _ = AppendMenuW(
            menu,
            sb_flags,
            CMD_MENU_SIDEBAR,
            w!("Vertical Tabs Sidebar\tCtrl+B"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, CMD_MENU_SETTINGS, w!("Settings"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            Some(0),
            state.hwnd,
            None,
        );
        let _ = DestroyMenu(menu);

        match cmd.0 as usize {
            CMD_MENU_NEW_TAB => {
                open_and_show_tab(state, "qwikr://newtab", state.active_container_id)
            }
            CMD_MENU_NEW_PRIVATE => open_and_show_tab(state, "qwikr://newtab", 3),
            CMD_MENU_CLOSE_TAB => {
                let id_opt = state.runtime.borrow().tabs.active_tab_id();
                if let Some(id) = id_opt {
                    close_tab_by_id(state, id);
                }
            }
            CMD_MENU_BOOKMARK => execute_hit_action(state, HitAction::Bookmark),
            CMD_MENU_RELOAD => execute_hit_action(state, HitAction::Reload),
            CMD_MENU_SHIELDS => open_or_focus_internal_tab(state, "qwikr://shields"),
            CMD_MENU_SIDEBAR => execute_hit_action(state, HitAction::ToggleSidebar),
            CMD_MENU_SETTINGS => open_or_focus_internal_tab(state, "qwikr://settings"),
            _ => {}
        }
    }
}

fn extract_host_simple(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let auth = rest.split(['/', '?', '#']).next()?;
    let host = auth.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

#[allow(dead_code)]
fn _unused_pcwstr_marker(_: PCWSTR) {}
