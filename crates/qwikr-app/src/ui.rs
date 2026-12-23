//! Modern frameless Direct2D + DirectWrite UI shell for Qwikr (Windows 10 & Windows 11).
//!
//! Features:
//! - Frameless integrated titlebar with native Windows Snap/Resize (`WM_NCCALCSIZE` / `WM_NCHITTEST`)
//! - GPU-accelerated Direct2D rounded pills, vector icons, and DirectWrite typography
//! - Pill omnibox with HTTPS lock indicator, container badge, live Shields counter, and bookmark star
//! - Arc/Zen-style collapsible vertical tab cards with monogram badges and context actions

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use qwikr_core::{NavigationDecision, QwikrRuntime, TabLifecycle};
use qwikr_windows::{apply_dark_title_bar, enable_per_monitor_dpi};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F, D2D_SIZE_U};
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
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallWindowProcW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetClientRect, GetCursorPos, GetMessageW, GetWindowLongPtrW,
    GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IsZoomed, KillTimer, LoadCursorW,
    PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetTimer, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, ShowWindow, TrackPopupMenu, TranslateMessage, CW_USEDEFAULT,
    ES_AUTOHSCROLL, GWLP_USERDATA, GWLP_WNDPROC, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION,
    HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IDC_ARROW, MF_STRING, MSG,
    NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SWP_NOZORDER, SW_MAXIMIZE, SW_MINIMIZE,
    SW_RESTORE, SW_SHOW, TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    WM_CLOSE, WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_MOUSEMOVE, WM_NCCALCSIZE, WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP, WM_SETFONT, WM_SIZE,
    WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WNDPROC, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows_numerics::Vector2;

use crate::webview_host::WebViewHost;

const WM_OMNIBOX_SUBMIT: u32 = WM_APP + 1;
const WM_UI_SYNC: u32 = WM_APP + 2;
const WM_OPEN_URL_TAB: u32 = WM_APP + 3;
const TIMER_HIBERNATE: usize = 1;

const BASE_TOOLBAR_H: i32 = 48;
const BASE_SIDEBAR_W: i32 = 248;
const BASE_TAB_ROW_H: i32 = 40;
const BASE_SIDEBAR_TOP_H: i32 = 46;
const BASE_SIDEBAR_FOOTER_H: i32 = 46;

const CMD_CTX_PIN: usize = 1001;
const CMD_CTX_HIBERNATE: usize = 1002;
const CMD_CTX_NEW_PRIVATE: usize = 1003;
const CMD_CTX_CLOSE: usize = 1004;

// GDI COLORREF (0x00BBGGRR) for EDIT control background
const COL_OMNIBOX_GDI: u32 = 0x0025_1A16; // #161A25
const COL_TEXT_GDI: u32 = 0x00F5_ECE8; // #E8ECF5

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitAction {
    None,
    ToggleSidebar,
    Back,
    Forward,
    Reload,
    Bookmark,
    Shields,
    Container,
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

        let ui_px = (13.0 * dpi as f32) / 96.0;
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
    brush_omnibox: HBRUSH,
    last_omnibox_url: String,
}

impl Drop for BrowserWindowState {
    fn drop(&mut self) {
        unsafe {
            if !self.font_omnibox.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.font_omnibox.0));
            }
            if !self.brush_omnibox.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.brush_omnibox.0));
            }
        }
    }
}

/// Launches the Qwikr modern Windows 10/11 GUI message loop.
pub fn run_browser_gui() -> i32 {
    unsafe {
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
    let class_name = w!("QwikrMainWindow");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(main_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: class_name,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }

    let runtime = Rc::new(RefCell::new(QwikrRuntime::new_default()));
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

    apply_dark_title_bar(hwnd);

    let pending_new_urls: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let ui_sync_cb = Rc::new(move || unsafe {
        let _ = PostMessageW(Some(hwnd), WM_UI_SYNC, WPARAM(0), LPARAM(0));
    });
    let pending_clone = pending_new_urls.clone();
    let new_tab_cb = Rc::new(move |url: String| unsafe {
        pending_clone.borrow_mut().push(url);
        let _ = PostMessageW(Some(hwnd), WM_OPEN_URL_TAB, WPARAM(0), LPARAM(0));
    });

    let webview_host = WebViewHost::new(hwnd, runtime.clone(), ui_sync_cb, new_tab_cb);
    let dpi = unsafe { GetDpiForWindow(hwnd) as i32 }.max(96);
    let d2d = D2DResources::new(dpi).expect("Failed to initialize Direct2D/DirectWrite");

    let font_omnibox = create_gdi_omnibox_font(dpi);
    let brush_omnibox = unsafe { CreateSolidBrush(COLORREF(COL_OMNIBOX_GDI)) };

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

    let sidebar_visible = runtime.borrow().settings.show_vertical_sidebar;
    let state = Box::new(BrowserWindowState {
        hwnd,
        omnibox,
        omnibox_orig_proc,
        dpi,
        d2d,
        runtime,
        webview_host,
        active_container_id: 0,
        sidebar_visible,
        hit_rects: Vec::new(),
        hover_action: HitAction::None,
        pending_new_urls,
        font_omnibox,
        brush_omnibox,
        last_omnibox_url: String::new(),
    });

    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        let _ = SetTimer(Some(hwnd), TIMER_HIBERNATE, 15_000, None);
    }

    restore_or_open_initial_tabs(unsafe { &mut *state_ptr });
    layout_children(unsafe { &mut *state_ptr });
    sync_omnibox_and_title(unsafe { &mut *state_ptr });

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        // Force initial WM_NCCALCSIZE recalculation for frameless top bar.
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            windows::Win32::UI::WindowsAndMessaging::SWP_FRAMECHANGED
                | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                | SWP_NOZORDER,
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
        state
            .runtime
            .borrow_mut()
            .tabs
            .set_tab_url(tab_id, &target_url);
        WebViewHost::navigate_tab(&state.webview_host, tab_id, &target_url, container_id);
        sync_omnibox_and_title(state);
        unsafe {
            let _ = InvalidateRect(Some(state.hwnd), None, false);
        }
    }
}

fn sync_omnibox_and_title(state: &mut BrowserWindowState) {
    let (title, url) = {
        let rt = state.runtime.borrow();
        match rt.tabs.active_tab() {
            Some(t) => (t.title.clone(), t.url.clone()),
            None => (String::from("Qwikr"), String::from("qwikr://newtab")),
        }
    };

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
    let toolbar_h = scale(BASE_TOOLBAR_H, dpi);
    let nav_end = scale(152, dpi);
    let right_strip_w = scale(396, dpi);
    let pill_left = nav_end + scale(8, dpi);
    let pill_right = (client_right - right_strip_w).max(pill_left + scale(180, dpi));
    let pill_top = scale(8, dpi);
    let pill_bottom = toolbar_h - scale(8, dpi);
    let pill_rect = RECT {
        left: pill_left,
        top: pill_top,
        right: pill_right,
        bottom: pill_bottom,
    };

    let edit_rect = RECT {
        left: pill_left + scale(32, dpi),
        top: pill_top + scale(6, dpi),
        right: pill_right - scale(32, dpi),
        bottom: pill_bottom - scale(4, dpi),
    };
    (pill_rect, edit_rect)
}

fn layout_children(state: &mut BrowserWindowState) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(state.hwnd, &mut client);
    }
    let toolbar_h = scale(BASE_TOOLBAR_H, state.dpi);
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
        top: toolbar_h,
        right: client.right,
        bottom: client.bottom.max(toolbar_h),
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
                if let Some(tab) = state.runtime.borrow().tabs.active_tab().cloned() {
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
        if let Some(tab) = state.runtime.borrow().tabs.active_tab().cloned() {
            state.webview_host.borrow().reload(tab.id, &tab.url);
        }
        return true;
    }

    if alt && vk == VK_LEFT.0 {
        if let Some(id) = state.runtime.borrow().tabs.active_tab_id() {
            state.webview_host.borrow().go_back(id);
        }
        return true;
    }

    if alt && vk == VK_RIGHT.0 {
        if let Some(id) = state.runtime.borrow().tabs.active_tab_id() {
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
            if msg == windows::Win32::UI::WindowsAndMessaging::WM_SETFOCUS
                || msg == windows::Win32::UI::WindowsAndMessaging::WM_KILLFOCUS
            {
                unsafe {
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
            let toolbar_h = scale(BASE_TOOLBAR_H, state.dpi);
            if pt.y >= 0 && pt.y < toolbar_h {
                let mut client = RECT::default();
                unsafe {
                    let _ = GetClientRect(hwnd, &mut client);
                }
                let (pill_rect, _) = compute_omnibox_bounds(client.right, state.dpi);
                let in_pill = pt.x >= pill_rect.left
                    && pt.x < pill_rect.right
                    && pt.y >= pill_rect.top
                    && pt.y < pill_rect.bottom;
                if !in_pill && hit_test(&state.hit_rects, pt.x, pt.y) == HitAction::None {
                    return LRESULT(HTCAPTION as isize);
                }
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
            unsafe {
                SetTextColor(hdc, COLORREF(COL_TEXT_GDI));
                SetBkColor(hdc, COLORREF(COL_OMNIBOX_GDI));
            }
            LRESULT(state.brush_omnibox.0 as isize)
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
            execute_hit_action(state, action);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let action = hit_test(&state.hit_rects, x, y);
            match action {
                HitAction::Shields => {
                    open_and_show_tab(state, "qwikr://shields", state.active_container_id);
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
            if let Some(id) = state.runtime.borrow().tabs.active_tab_id() {
                state.webview_host.borrow().go_back(id);
            }
        }
        HitAction::Forward => {
            if let Some(id) = state.runtime.borrow().tabs.active_tab_id() {
                state.webview_host.borrow().go_forward(id);
            }
        }
        HitAction::Reload => {
            if let Some(tab) = state.runtime.borrow().tabs.active_tab().cloned() {
                state.webview_host.borrow().reload(tab.id, &tab.url);
            }
        }
        HitAction::Bookmark => {
            if let Some(tab) = state.runtime.borrow().tabs.active_tab().cloned() {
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
                    open_and_show_tab(state, "qwikr://shields", state.active_container_id);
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
            let count = state.runtime.borrow().tabs.containers().len() as u32;
            if count > 0 {
                state.active_container_id = (state.active_container_id + 1) % count;
                unsafe {
                    let _ = InvalidateRect(Some(state.hwnd), None, false);
                }
            }
        }
        HitAction::Settings => {
            open_and_show_tab(state, "qwikr://settings", state.active_container_id);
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

    state.hit_rects.clear();
    let dpi = state.dpi;
    let toolbar_h = scale(BASE_TOOLBAR_H, dpi);
    let sidebar_w = if state.sidebar_visible {
        scale(BASE_SIDEBAR_W, dpi)
    } else {
        0
    };
    let s = |v: i32| scale(v, dpi);
    let sf = |v: f32| v * (dpi as f32 / 96.0);

    unsafe {
        target.BeginDraw();
        target.Clear(Some(&color_rgb(0x090B10, 1.0)));
    }

    let stroke_round = state.d2d.stroke_round.as_ref();

    // Brushes
    let Some(b_toolbar) = make_brush(&target, 0x0C0E14, 1.0) else {
        unsafe {
            let _ = target.EndDraw(None, None);
            let _ = EndPaint(state.hwnd, &ps);
        }
        return;
    };
    let b_sidebar = make_brush(&target, 0x090B10, 1.0).unwrap();
    let b_surface = make_brush(&target, 0x161A25, 1.0).unwrap();
    let b_card = make_brush(&target, 0x181E2C, 1.0).unwrap();
    let b_hover = make_brush(&target, 0x1E2536, 1.0).unwrap();
    let b_border = make_brush(&target, 0x22293A, 1.0).unwrap();
    let b_border_hi = make_brush(&target, 0x38BDF8, 0.85).unwrap();
    let b_text = make_brush(&target, 0xE8ECF5, 1.0).unwrap();
    let b_muted = make_brush(&target, 0x8B95A9, 1.0).unwrap();
    let b_accent = make_brush(&target, 0x38BDF8, 1.0).unwrap();
    let b_accent_bg = make_brush(&target, 0x38BDF8, 0.14).unwrap();
    let b_green = make_brush(&target, 0x22C55E, 1.0).unwrap();
    let b_green_bg = make_brush(&target, 0x22C55E, 0.13).unwrap();
    let b_red = make_brush(&target, 0xEF4444, 1.0).unwrap();
    let b_red_bg = make_brush(&target, 0xEF4444, 0.15).unwrap();
    let b_close_hover = make_brush(&target, 0xE11D48, 0.90).unwrap();
    let b_gold = make_brush(&target, 0xF59E0B, 1.0).unwrap();
    let b_purple = make_brush(&target, 0xA855F7, 1.0).unwrap();
    let b_purple_bg = make_brush(&target, 0xA855F7, 0.14).unwrap();

    // 1. Top integrated toolbar
    let tb_rect = D2D_RECT_F {
        left: 0.0,
        top: 0.0,
        right: client.right as f32,
        bottom: toolbar_h as f32,
    };
    unsafe {
        target.FillRectangle(&tb_rect, &b_toolbar);
        target.DrawLine(
            pt(0.0, toolbar_h as f32 - 0.5),
            pt(client.right as f32, toolbar_h as f32 - 0.5),
            &b_border,
            1.0,
            stroke_round,
        );
    }

    // Left icon buttons: Sidebar toggle, Back, Forward, Reload
    let nav_y = s(9);
    let nav_sz = s(30);
    let nav_specs = [
        (s(12), HitAction::ToggleSidebar),
        (s(46), HitAction::Back),
        (s(80), HitAction::Forward),
        (s(114), HitAction::Reload),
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
                target.FillRoundedRectangle(&rounded_f(r, sf(8.0)), &b_hover);
            }
        }
        let cx = (r.left + r.right) as f32 * 0.5;
        let cy = (r.top + r.bottom) as f32 * 0.5;
        let icon_brush = if state.hover_action == action {
            &b_text
        } else {
            &b_muted
        };
        unsafe {
            match action {
                HitAction::ToggleSidebar => {
                    let bx = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - sf(7.0),
                            top: cy - sf(5.5),
                            right: cx + sf(7.0),
                            bottom: cy + sf(5.5),
                        },
                        radiusX: sf(2.0),
                        radiusY: sf(2.0),
                    };
                    target.DrawRoundedRectangle(&bx, icon_brush, sf(1.4), stroke_round);
                    target.DrawLine(
                        pt(cx - sf(2.0), cy - sf(5.5)),
                        pt(cx - sf(2.0), cy + sf(5.5)),
                        icon_brush,
                        sf(1.3),
                        stroke_round,
                    );
                }
                HitAction::Back => {
                    target.DrawLine(
                        pt(cx - sf(5.0), cy),
                        pt(cx + sf(5.0), cy),
                        icon_brush,
                        sf(1.6),
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(cx - sf(5.0), cy),
                        pt(cx - sf(0.5), cy - sf(4.5)),
                        icon_brush,
                        sf(1.6),
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(cx - sf(5.0), cy),
                        pt(cx - sf(0.5), cy + sf(4.5)),
                        icon_brush,
                        sf(1.6),
                        stroke_round,
                    );
                }
                HitAction::Forward => {
                    target.DrawLine(
                        pt(cx - sf(5.0), cy),
                        pt(cx + sf(5.0), cy),
                        icon_brush,
                        sf(1.6),
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(cx + sf(5.0), cy),
                        pt(cx + sf(0.5), cy - sf(4.5)),
                        icon_brush,
                        sf(1.6),
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(cx + sf(5.0), cy),
                        pt(cx + sf(0.5), cy + sf(4.5)),
                        icon_brush,
                        sf(1.6),
                        stroke_round,
                    );
                }
                HitAction::Reload => {
                    let el = D2D1_ELLIPSE {
                        point: pt(cx, cy),
                        radiusX: sf(5.5),
                        radiusY: sf(5.5),
                    };
                    target.DrawEllipse(&el, icon_brush, sf(1.5), stroke_round);
                    target.DrawLine(
                        pt(cx + sf(2.5), cy - sf(5.5)),
                        pt(cx + sf(6.0), cy - sf(5.5)),
                        icon_brush,
                        sf(1.6),
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(cx + sf(6.0), cy - sf(5.5)),
                        pt(cx + sf(6.0), cy - sf(2.0)),
                        icon_brush,
                        sf(1.6),
                        stroke_round,
                    );
                }
                _ => {}
            }
        }
        state.hit_rects.push(HitRect { rect: r, action });
    }

    // Snapshot runtime state for omnibox, pills, and sidebar
    let (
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
        let c_profile = rt.tabs.container(state.active_container_id);
        let c_name = c_profile
            .map(|c| c.name.clone())
            .unwrap_or_else(|| String::from("Personal"));
        let c_hex = c_profile.map(|c| c.accent_rgb).unwrap_or(0x3B82F6);
        let colors: Vec<(u32, u32)> = rt
            .tabs
            .containers()
            .iter()
            .map(|c| (c.id, c.accent_rgb))
            .collect();
        (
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

    // 2. Pill Omnibox
    let (pill_rect, _) = compute_omnibox_bounds(client.right, dpi);
    let omnibox_focused = unsafe { GetFocus() } == state.omnibox;
    let pill_rr = rounded_f(pill_rect, sf(16.0));
    unsafe {
        target.FillRoundedRectangle(&pill_rr, &b_surface);
        target.DrawRoundedRectangle(
            &pill_rr,
            if omnibox_focused {
                &b_border_hi
            } else {
                &b_border
            },
            if omnibox_focused { sf(1.4) } else { sf(1.0) },
            stroke_round,
        );
    }

    // Lock / Shield indicator inside left of pill
    let lx = pill_rect.left as f32 + sf(16.0);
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

    // Bookmark star button inside right of pill
    let star_rect = RECT {
        left: pill_rect.right - s(30),
        top: pill_rect.top + s(2),
        right: pill_rect.right - s(4),
        bottom: pill_rect.bottom - s(2),
    };
    let sx = (star_rect.left + star_rect.right) as f32 * 0.5;
    let sy = (star_rect.top + star_rect.bottom) as f32 * 0.5;
    if state.hover_action == HitAction::Bookmark {
        unsafe {
            target.FillRoundedRectangle(&rounded_f(star_rect, sf(12.0)), &b_hover);
        }
    }
    draw_d2d_text(
        &target,
        &state.d2d.fmt_center,
        if is_bookmarked { "★" } else { "☆" },
        star_rect,
        if is_bookmarked { &b_gold } else { &b_muted },
    );
    let _ = (sx, sy);
    state.hit_rects.push(HitRect {
        rect: star_rect,
        action: HitAction::Bookmark,
    });

    // 3. Right Toolbar Pills & Window Caption Controls
    let rx = pill_rect.right + s(10);
    let pill_h = s(28);
    let py = (toolbar_h - pill_h) / 2;

    // Shields capsule
    let sh_rect = RECT {
        left: rx,
        top: py,
        right: rx + s(94),
        bottom: py + pill_h,
    };
    let sh_rr = rounded_f(sh_rect, sf(14.0));
    unsafe {
        target.FillRoundedRectangle(&sh_rr, if shields_on { &b_green_bg } else { &b_red_bg });
        if state.hover_action == HitAction::Shields {
            target.DrawRoundedRectangle(
                &sh_rr,
                if shields_on { &b_green } else { &b_red },
                1.0,
                stroke_round,
            );
        }
    }
    draw_d2d_text(
        &target,
        &state.d2d.fmt_center,
        &shield_label,
        sh_rect,
        if shields_on { &b_green } else { &b_red },
    );
    state.hit_rects.push(HitRect {
        rect: sh_rect,
        action: HitAction::Shields,
    });

    // Container capsule
    let ct_rect = RECT {
        left: sh_rect.right + s(8),
        top: py,
        right: sh_rect.right + s(102),
        bottom: py + pill_h,
    };
    let b_cont = make_brush(&target, container_color_hex, 1.0).unwrap();
    let b_cont_bg = make_brush(&target, container_color_hex, 0.14).unwrap();
    let ct_rr = rounded_f(ct_rect, sf(14.0));
    unsafe {
        target.FillRoundedRectangle(&ct_rr, &b_cont_bg);
        if state.hover_action == HitAction::Container {
            target.DrawRoundedRectangle(&ct_rr, &b_cont, 1.0, stroke_round);
        }
        let dot = D2D1_ELLIPSE {
            point: pt(
                ct_rect.left as f32 + sf(13.0),
                (ct_rect.top + ct_rect.bottom) as f32 * 0.5,
            ),
            radiusX: sf(3.5),
            radiusY: sf(3.5),
        };
        target.FillEllipse(&dot, &b_cont);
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

    // Settings icon button
    let set_rect = RECT {
        left: ct_rect.right + s(8),
        top: py,
        right: ct_rect.right + s(38),
        bottom: py + pill_h,
    };
    if state.hover_action == HitAction::Settings {
        unsafe {
            target.FillRoundedRectangle(&rounded_f(set_rect, sf(8.0)), &b_hover);
        }
    }
    let gx = (set_rect.left + set_rect.right) as f32 * 0.5;
    let gy = (set_rect.top + set_rect.bottom) as f32 * 0.5;
    let gb = if state.hover_action == HitAction::Settings {
        &b_text
    } else {
        &b_muted
    };
    unsafe {
        target.DrawEllipse(
            &D2D1_ELLIPSE {
                point: pt(gx, gy),
                radiusX: sf(4.5),
                radiusY: sf(4.5),
            },
            gb,
            sf(1.6),
            stroke_round,
        );
        target.DrawEllipse(
            &D2D1_ELLIPSE {
                point: pt(gx, gy),
                radiusX: sf(1.2),
                radiusY: sf(1.2),
            },
            gb,
            sf(1.4),
            stroke_round,
        );
    }
    state.hit_rects.push(HitRect {
        rect: set_rect,
        action: HitAction::Settings,
    });

    // Window Caption Buttons (-, [], X) on top-right
    let cap_w = s(44);
    let cap_h = toolbar_h - 1;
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
            bottom: cap_h,
        };
        if state.hover_action == act {
            let bg = if act == HitAction::WinClose {
                &b_close_hover
            } else {
                &b_hover
            };
            unsafe {
                target.FillRectangle(&rect_f(cr), bg);
            }
        }
        let mx = (cr.left + cr.right) as f32 * 0.5;
        let my = (cr.top + cr.bottom) as f32 * 0.5;
        let fg = if state.hover_action == act {
            &b_text
        } else {
            &b_muted
        };
        unsafe {
            match act {
                HitAction::WinMinimize => {
                    target.DrawLine(
                        pt(mx - sf(5.0), my),
                        pt(mx + sf(5.0), my),
                        fg,
                        1.2,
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
                    target.DrawRectangle(&bx, fg, 1.2, stroke_round);
                }
                HitAction::WinClose => {
                    target.DrawLine(
                        pt(mx - sf(4.5), my - sf(4.5)),
                        pt(mx + sf(4.5), my + sf(4.5)),
                        fg,
                        1.3,
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(mx + sf(4.5), my - sf(4.5)),
                        pt(mx - sf(4.5), my + sf(4.5)),
                        fg,
                        1.3,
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

    // 4. Vertical Tabs Sidebar
    if state.sidebar_visible && sidebar_w > 0 {
        let sb_rect = D2D_RECT_F {
            left: 0.0,
            top: toolbar_h as f32,
            right: sidebar_w as f32,
            bottom: client.bottom as f32,
        };
        unsafe {
            target.FillRectangle(&sb_rect, &b_sidebar);
            target.DrawLine(
                pt(sidebar_w as f32 - 0.5, toolbar_h as f32),
                pt(sidebar_w as f32 - 0.5, client.bottom as f32),
                &b_border,
                1.0,
                stroke_round,
            );
        }

        // Top action pills: + New Tab and + Private
        let top_y = toolbar_h + s(9);
        let top_h = s(30);
        let nt_rect = RECT {
            left: s(10),
            top: top_y,
            right: sidebar_w - s(92),
            bottom: top_y + top_h,
        };
        let nt_rr = rounded_f(nt_rect, sf(9.0));
        unsafe {
            target.FillRoundedRectangle(
                &nt_rr,
                if state.hover_action == HitAction::NewTab {
                    &b_hover
                } else {
                    &b_accent_bg
                },
            );
        }
        draw_d2d_text(
            &target,
            &state.d2d.fmt_center,
            "+  New Tab",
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
        let pv_rr = rounded_f(pv_rect, sf(9.0));
        unsafe {
            target.FillRoundedRectangle(
                &pv_rr,
                if state.hover_action == HitAction::NewPrivateTab {
                    &b_hover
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

        // Tab cards list
        let list_top = toolbar_h + s(BASE_SIDEBAR_TOP_H);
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
            let row_rr = rounded_f(row_rect, sf(9.0));

            unsafe {
                if is_active {
                    target.FillRoundedRectangle(&row_rr, &b_card);
                    target.DrawRoundedRectangle(&row_rr, &b_border, 1.0, stroke_round);
                } else if is_hover {
                    target.FillRoundedRectangle(&row_rr, &b_hover);
                }
            }

            let c_hex = container_colors
                .iter()
                .find(|(cid, _)| *cid == tab.container_id)
                .map(|(_, c)| *c)
                .unwrap_or(0x38BDF8);
            let b_tab_accent = make_brush(&target, c_hex, 1.0).unwrap();
            let b_tab_tint = make_brush(&target, c_hex, 0.16).unwrap();

            // Left container accent bar inside active tab
            if is_active {
                let bar = RECT {
                    left: row_rect.left + s(3),
                    top: row_rect.top + s(7),
                    right: row_rect.left + s(6),
                    bottom: row_rect.bottom - s(7),
                };
                unsafe {
                    target.FillRoundedRectangle(&rounded_f(bar, sf(1.5)), &b_tab_accent);
                }
            }

            // Rounded monogram badge
            let badge_sz = s(20);
            let badge_y = (row_rect.top + row_rect.bottom - badge_sz) / 2;
            let badge_rect = RECT {
                left: row_rect.left + s(10),
                top: badge_y,
                right: row_rect.left + s(10) + badge_sz,
                bottom: badge_y + badge_sz,
            };
            unsafe {
                target.FillRoundedRectangle(&rounded_f(badge_rect, sf(6.0)), &b_tab_tint);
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
                badge_rect,
                &b_tab_accent,
            );

            state.hit_rects.push(HitRect {
                rect: row_rect,
                action: HitAction::ActivateTab(tab.id),
            });

            // Close button [x]
            let close_rect = RECT {
                left: row_rect.right - s(24),
                top: row_rect.top + s(6),
                right: row_rect.right - s(4),
                bottom: row_rect.bottom - s(6),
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
            let title_label = format!("{tag}{}", tab.title);
            let text_rect = RECT {
                left: badge_rect.right + s(8),
                top: row_rect.top,
                right: close_rect.left - s(2),
                bottom: row_rect.bottom,
            };
            draw_d2d_text(
                &target,
                if is_active {
                    &state.d2d.fmt_bold
                } else {
                    &state.d2d.fmt_ui
                },
                &title_label,
                text_rect,
                if tab.lifecycle == TabLifecycle::Hibernated {
                    &b_muted
                } else {
                    &b_text
                },
            );

            if is_active || is_hover {
                let x_cx = (close_rect.left + close_rect.right) as f32 * 0.5;
                let x_cy = (close_rect.top + close_rect.bottom) as f32 * 0.5;
                let x_brush = if state.hover_action == HitAction::CloseTab(tab.id) {
                    &b_text
                } else {
                    &b_muted
                };
                unsafe {
                    target.DrawLine(
                        pt(x_cx - sf(3.2), x_cy - sf(3.2)),
                        pt(x_cx + sf(3.2), x_cy + sf(3.2)),
                        x_brush,
                        1.2,
                        stroke_round,
                    );
                    target.DrawLine(
                        pt(x_cx + sf(3.2), x_cy - sf(3.2)),
                        pt(x_cx - sf(3.2), x_cy + sf(3.2)),
                        x_brush,
                        1.2,
                        stroke_round,
                    );
                }
            }
        }

        // Bottom status capsule
        let status_card = RECT {
            left: s(10),
            top: footer_top + s(4),
            right: sidebar_w - s(10),
            bottom: client.bottom - s(8),
        };
        unsafe {
            target.FillRoundedRectangle(&rounded_f(status_card, sf(9.0)), &b_surface);
            target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(
                        status_card.left as f32 + sf(12.0),
                        (status_card.top + status_card.bottom) as f32 * 0.5,
                    ),
                    radiusX: sf(3.5),
                    radiusY: sf(3.5),
                },
                &b_green,
            );
        }
        let footer_text = format!("Blocked: {total_blocked}  ·  ~{total_ram} MB");
        draw_d2d_text(
            &target,
            &state.d2d.fmt_small,
            &footer_text,
            RECT {
                left: status_card.left + s(21),
                top: status_card.top,
                right: status_card.right - s(8),
                bottom: status_card.bottom,
            },
            &b_muted,
        );
    }

    let end_res = unsafe { target.EndDraw(None, None) };
    if end_res.is_err() {
        state.d2d.target = None;
    }

    unsafe {
        let _ = EndPaint(state.hwnd, &ps);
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
