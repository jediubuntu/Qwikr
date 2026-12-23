//! Native Win32 dark-mode UI shell for Qwikr (Windows 10 & Windows 11).
//!
//! Renders a double-buffered custom chrome toolbar + collapsible vertical-tab sidebar,
//! hosts an `EDIT` omnibox, and delegates page rendering to `WebViewHost`.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use qwikr_core::{NavigationDecision, QwikrRuntime, TabLifecycle};
use qwikr_windows::{apply_dark_title_bar, enable_per_monitor_dpi};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, FrameRect, InvalidateRect, SelectObject,
    SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FF_SWISS,
    FW_BOLD, FW_NORMAL, HBRUSH, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY,
    TRANSPARENT,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, EM_SETSEL, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_F5, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallWindowProcW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DispatchMessageW, GetClientRect, GetCursorPos, GetMessageW, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowTextW, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage,
    RegisterClassW, SendMessageW, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW,
    ShowWindow, TrackPopupMenu, TranslateMessage, CW_USEDEFAULT, ES_AUTOHSCROLL, GWLP_USERDATA,
    GWLP_WNDPROC, IDC_ARROW, MF_STRING, MSG, SWP_NOZORDER, SW_SHOW, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY, WM_ERASEBKGND,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SETFONT, WM_SIZE,
    WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WNDPROC, WS_CHILD, WS_CLIPSIBLINGS, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE,
};

use crate::webview_host::WebViewHost;

const WM_OMNIBOX_SUBMIT: u32 = WM_APP + 1;
const WM_UI_SYNC: u32 = WM_APP + 2;
const WM_OPEN_URL_TAB: u32 = WM_APP + 3;
const TIMER_HIBERNATE: usize = 1;

const BASE_TOOLBAR_H: i32 = 46;
const BASE_SIDEBAR_W: i32 = 236;
const BASE_TAB_ROW_H: i32 = 36;
const BASE_SIDEBAR_TOP_H: i32 = 42;
const BASE_SIDEBAR_FOOTER_H: i32 = 34;

const CMD_CTX_PIN: usize = 1001;
const CMD_CTX_HIBERNATE: usize = 1002;
const CMD_CTX_NEW_PRIVATE: usize = 1003;
const CMD_CTX_CLOSE: usize = 1004;

// Color palette (COLORREF = 0x00BBGGRR)
const COL_BG_DARK: u32 = 0x0017_110F; // #0F1117
const COL_CHROME_BG: u32 = 0x0022_1916; // #161922
const COL_SURFACE: u32 = 0x0030_231E; // #1E2330
const COL_SURFACE_HOVER: u32 = 0x003E_2E27; // #272E3E
const COL_BORDER: u32 = 0x0042_312B; // #2B3142
const COL_TEXT: u32 = 0x00EB_E7E5; // #E5E7EB
const COL_MUTED: u32 = 0x00AF_A39C; // #9CA3AF
const COL_ACCENT: u32 = 0x00F8_BD38; // #38BDF8
const COL_GREEN: u32 = 0x005E_C522; // #22C55E
const COL_RED: u32 = 0x0044_44EF; // #EF4444
const COL_GOLD: u32 = 0x000B_9EF5; // #F59E0B

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitAction {
    None,
    Back,
    Forward,
    Reload,
    Bookmark,
    Shields,
    Container,
    Settings,
    NewTab,
    NewPrivateTab,
    ActivateTab(u64),
    CloseTab(u64),
}

struct HitRect {
    rect: RECT,
    action: HitAction,
}

struct BrowserWindowState {
    hwnd: HWND,
    omnibox: HWND,
    omnibox_orig_proc: WNDPROC,
    dpi: i32,
    runtime: Rc<RefCell<QwikrRuntime>>,
    webview_host: Rc<RefCell<WebViewHost>>,
    active_container_id: u32,
    sidebar_visible: bool,
    hit_rects: Vec<HitRect>,
    hover_action: HitAction,
    pending_new_urls: Rc<RefCell<Vec<String>>>,
    font_ui: HFONT,
    font_bold: HFONT,
    brush_omnibox: HBRUSH,
    last_omnibox_url: String,
}

impl Drop for BrowserWindowState {
    fn drop(&mut self) {
        unsafe {
            if !self.font_ui.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.font_ui.0));
            }
            if !self.font_bold.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.font_bold.0));
            }
            if !self.brush_omnibox.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.brush_omnibox.0));
            }
        }
    }
}

/// Launches the Qwikr Windows 10/11 GUI message loop.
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
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN_SAFE(),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1320,
            840,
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
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) as i32 }.max(96);

    let font_ui = create_ui_font(dpi, false);
    let font_bold = create_ui_font(dpi, true);
    let brush_omnibox = unsafe { CreateSolidBrush(COLORREF(COL_SURFACE)) };

    let omnibox = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD
                | WS_VISIBLE
                | WS_CLIPSIBLINGS
                | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            0,
            0,
            100,
            26,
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
            Some(WPARAM(font_ui.0 as usize)),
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
        runtime,
        webview_host,
        active_container_id: 0,
        sidebar_visible,
        hit_rects: Vec::new(),
        hover_action: HitAction::None,
        pending_new_urls,
        font_ui,
        font_bold,
        brush_omnibox,
        last_omnibox_url: String::new(),
    });

    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        let _ = SetTimer(Some(hwnd), TIMER_HIBERNATE, 15_000, None);
    }

    // Restore saved session or open fresh Qwikr New Tab.
    restore_or_open_initial_tabs(unsafe { &mut *state_ptr });
    layout_children(unsafe { &mut *state_ptr });
    sync_omnibox_and_title(unsafe { &mut *state_ptr });

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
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

#[allow(non_snake_case)]
fn WS_CLIPCHILDREN_SAFE() -> windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE {
    windows::Win32::UI::WindowsAndMessaging::WS_CLIPCHILDREN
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

fn create_ui_font(dpi: i32, bold: bool) -> HFONT {
    let height = -scale(14, dpi);
    let weight = if bold { FW_BOLD.0 } else { FW_NORMAL.0 };
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight as i32,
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
        NavigationDecision::Blocked { rule } => {
            let msg = format!(
                "<html><body style='background:#0f1117;color:#e5e7eb;font-family:Segoe UI;padding:40px'>\
                 <h2>Blocked by Qwikr Shields</h2><p>Matched rule: <code>{}</code></p></body></html>",
                rule
            );
            let _ = msg;
            String::from("qwikr://shields")
        }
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

    let nav_left = scale(116, state.dpi);
    let right_controls_w = scale(320, state.dpi);
    let omnibox_w = (client.right - nav_left - right_controls_w).max(scale(160, state.dpi));
    let omnibox_h = scale(26, state.dpi);
    let omnibox_y = (toolbar_h - omnibox_h) / 2;

    unsafe {
        let _ = SetWindowPos(
            state.omnibox,
            None,
            nav_left,
            omnibox_y,
            omnibox_w,
            omnibox_h,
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
                // Ctrl+T
                open_and_show_tab(state, "qwikr://newtab", state.active_container_id);
                unsafe {
                    let _ = SetFocus(Some(state.omnibox));
                    SendMessageW(state.omnibox, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
                return true;
            }
            0x50 | 0x4E if shift => {
                // Ctrl+Shift+P / Ctrl+Shift+N -> Private container tab
                open_and_show_tab(state, "qwikr://newtab", 3);
                return true;
            }
            0x57 => {
                // Ctrl+W
                let active_id = state.runtime.borrow().tabs.active_tab_id();
                if let Some(id) = active_id {
                    close_tab_by_id(state, id);
                }
                return true;
            }
            0x4C => {
                // Ctrl+L
                unsafe {
                    let _ = SetFocus(Some(state.omnibox));
                    SendMessageW(state.omnibox, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
                return true;
            }
            0x52 => {
                // Ctrl+R
                if let Some(tab) = state.runtime.borrow().tabs.active_tab().cloned() {
                    state.webview_host.borrow().reload(tab.id, &tab.url);
                }
                return true;
            }
            0x42 => {
                // Ctrl+B -> toggle vertical tabs sidebar
                state.sidebar_visible = !state.sidebar_visible;
                state.runtime.borrow_mut().settings.show_vertical_sidebar = state.sidebar_visible;
                layout_children(state);
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return true;
            }
            0x44 => {
                // Ctrl+D -> toggle bookmark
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
                // Ctrl+Tab -> cycle tabs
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

    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *ptr };

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            layout_children(state);
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wparam.0 as *mut _);
            unsafe {
                SetTextColor(hdc, COLORREF(COL_TEXT));
                windows::Win32::Graphics::Gdi::SetBkColor(hdc, COLORREF(COL_SURFACE));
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
            paint_chrome(state);
            LRESULT(0)
        }
        WM_CLOSE => {
            state.runtime.borrow().persist_all();
            let private_dir = state.runtime.borrow().store.container_profile_dir(3, true);
            WebViewHost::close_all(&state.webview_host);
            let _ = std::fs::remove_dir_all(private_dir);
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_HIBERNATE);
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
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

fn paint_chrome(state: &mut BrowserWindowState) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(state.hwnd, &mut ps) };
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(state.hwnd, &mut client);
    }

    let w = (client.right - client.left).max(1);
    let h = (client.bottom - client.top).max(1);
    let mem_dc = unsafe { CreateCompatibleDC(Some(hdc)) };
    let mem_bmp = unsafe { CreateCompatibleBitmap(hdc, w, h) };
    let old_bmp = unsafe { SelectObject(mem_dc, HGDIOBJ(mem_bmp.0)) };

    state.hit_rects.clear();
    let dpi = state.dpi;
    let toolbar_h = scale(BASE_TOOLBAR_H, dpi);
    let sidebar_w = if state.sidebar_visible {
        scale(BASE_SIDEBAR_W, dpi)
    } else {
        0
    };

    unsafe {
        SetBkMode(mem_dc, TRANSPARENT);
    }

    // Background fill
    fill_solid(mem_dc, client, COL_BG_DARK);

    // Top toolbar background
    let toolbar_rect = RECT {
        left: 0,
        top: 0,
        right: client.right,
        bottom: toolbar_h,
    };
    fill_solid(mem_dc, toolbar_rect, COL_CHROME_BG);
    fill_solid(
        mem_dc,
        RECT {
            left: 0,
            top: toolbar_h - 1,
            right: client.right,
            bottom: toolbar_h,
        },
        COL_BORDER,
    );

    // Left nav buttons
    let btn_y = scale(9, dpi);
    let btn_h = scale(28, dpi);
    let btn_w = scale(30, dpi);
    draw_button(
        mem_dc,
        state,
        RECT {
            left: scale(10, dpi),
            top: btn_y,
            right: scale(10, dpi) + btn_w,
            bottom: btn_y + btn_h,
        },
        "<",
        HitAction::Back,
        COL_TEXT,
    );
    draw_button(
        mem_dc,
        state,
        RECT {
            left: scale(44, dpi),
            top: btn_y,
            right: scale(44, dpi) + btn_w,
            bottom: btn_y + btn_h,
        },
        ">",
        HitAction::Forward,
        COL_TEXT,
    );
    draw_button(
        mem_dc,
        state,
        RECT {
            left: scale(78, dpi),
            top: btn_y,
            right: scale(78, dpi) + btn_w,
            bottom: btn_y + btn_h,
        },
        "R",
        HitAction::Reload,
        COL_TEXT,
    );

    // Omnibox frame
    let nav_left = scale(116, dpi);
    let right_controls_w = scale(320, dpi);
    let omnibox_w = (client.right - nav_left - right_controls_w).max(scale(160, dpi));
    let omnibox_rect = RECT {
        left: nav_left - 4,
        top: scale(7, dpi),
        right: nav_left + omnibox_w + 4,
        bottom: toolbar_h - scale(7, dpi),
    };
    fill_solid(mem_dc, omnibox_rect, COL_SURFACE);
    draw_border(mem_dc, omnibox_rect, COL_BORDER);

    // Right toolbar buttons
    let rx = client.right - right_controls_w + scale(12, dpi);
    let (is_bookmarked, shield_label, shield_color, container_label) = {
        let rt = state.runtime.borrow();
        let active = rt.tabs.active_tab();
        let url = active.map(|t| t.url.as_str()).unwrap_or("");
        let bookmarked = !url.is_empty() && rt.bookmarks.iter().any(|b| b.url == url);
        let tab_blocked = active.map(|t| t.blocked_on_tab).unwrap_or(0);
        let shields_on = extract_host_simple(url)
            .map(|h| rt.adblock.is_shields_enabled_for_host(h))
            .unwrap_or(true);
        let s_lbl = if shields_on {
            format!("Shield: {tab_blocked}")
        } else {
            String::from("Shield: OFF")
        };
        let s_col = if shields_on { COL_GREEN } else { COL_RED };
        let c_name = rt
            .tabs
            .container(state.active_container_id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| String::from("Personal"));
        (bookmarked, s_lbl, s_col, c_name)
    };

    draw_button(
        mem_dc,
        state,
        RECT {
            left: rx,
            top: btn_y,
            right: rx + scale(32, dpi),
            bottom: btn_y + btn_h,
        },
        if is_bookmarked { "★" } else { "☆" },
        HitAction::Bookmark,
        if is_bookmarked { COL_GOLD } else { COL_MUTED },
    );
    draw_button(
        mem_dc,
        state,
        RECT {
            left: rx + scale(38, dpi),
            top: btn_y,
            right: rx + scale(134, dpi),
            bottom: btn_y + btn_h,
        },
        &shield_label,
        HitAction::Shields,
        shield_color,
    );
    draw_button(
        mem_dc,
        state,
        RECT {
            left: rx + scale(140, dpi),
            top: btn_y,
            right: rx + scale(232, dpi),
            bottom: btn_y + btn_h,
        },
        &container_label,
        HitAction::Container,
        COL_ACCENT,
    );
    draw_button(
        mem_dc,
        state,
        RECT {
            left: rx + scale(238, dpi),
            top: btn_y,
            right: rx + scale(298, dpi),
            bottom: btn_y + btn_h,
        },
        "Settings",
        HitAction::Settings,
        COL_MUTED,
    );

    // Vertical tabs sidebar
    if state.sidebar_visible && sidebar_w > 0 {
        let sb_rect = RECT {
            left: 0,
            top: toolbar_h,
            right: sidebar_w,
            bottom: client.bottom,
        };
        fill_solid(mem_dc, sb_rect, COL_CHROME_BG);
        fill_solid(
            mem_dc,
            RECT {
                left: sidebar_w - 1,
                top: toolbar_h,
                right: sidebar_w,
                bottom: client.bottom,
            },
            COL_BORDER,
        );

        let top_bar_y = toolbar_h + scale(7, dpi);
        let top_btn_h = scale(28, dpi);
        draw_button(
            mem_dc,
            state,
            RECT {
                left: scale(10, dpi),
                top: top_bar_y,
                right: scale(114, dpi),
                bottom: top_bar_y + top_btn_h,
            },
            "+ New Tab",
            HitAction::NewTab,
            COL_ACCENT,
        );
        draw_button(
            mem_dc,
            state,
            RECT {
                left: scale(122, dpi),
                top: top_bar_y,
                right: sidebar_w - scale(10, dpi),
                bottom: top_bar_y + top_btn_h,
            },
            "+ Private",
            HitAction::NewPrivateTab,
            0x00F7_55A8,
        );

        // Snapshot tabs for painting
        let (tabs_snapshot, active_id, total_blocked, total_ram, container_colors) = {
            let rt = state.runtime.borrow();
            let colors: Vec<(u32, u32)> = rt
                .tabs
                .containers()
                .iter()
                .map(|c| (c.id, rgb_to_colorref(c.accent_rgb)))
                .collect();
            (
                rt.tabs.tabs().to_vec(),
                rt.tabs.active_tab_id(),
                rt.adblock.blocked_count(),
                rt.tabs.total_estimated_ram_mib(),
                colors,
            )
        };

        let list_top = toolbar_h + scale(BASE_SIDEBAR_TOP_H, dpi);
        let footer_top = (client.bottom - scale(BASE_SIDEBAR_FOOTER_H, dpi)).max(list_top);
        let row_h = scale(BASE_TAB_ROW_H, dpi);

        for (i, tab) in tabs_snapshot.iter().enumerate() {
            let y0 = list_top + (i as i32) * row_h;
            let y1 = y0 + row_h - scale(4, dpi);
            if y1 > footer_top {
                break;
            }
            let row_rect = RECT {
                left: scale(8, dpi),
                top: y0,
                right: sidebar_w - scale(8, dpi),
                bottom: y1,
            };
            let is_active = Some(tab.id) == active_id;
            let is_hover = state.hover_action == HitAction::ActivateTab(tab.id)
                || state.hover_action == HitAction::CloseTab(tab.id);
            let bg = if is_active {
                COL_SURFACE_HOVER
            } else if is_hover {
                COL_SURFACE
            } else {
                COL_CHROME_BG
            };
            fill_solid(mem_dc, row_rect, bg);
            if is_active {
                draw_border(mem_dc, row_rect, COL_BORDER);
            }

            let accent = container_colors
                .iter()
                .find(|(cid, _)| *cid == tab.container_id)
                .map(|(_, c)| *c)
                .unwrap_or(COL_ACCENT);
            fill_solid(
                mem_dc,
                RECT {
                    left: row_rect.left,
                    top: row_rect.top + 3,
                    right: row_rect.left + scale(4, dpi),
                    bottom: row_rect.bottom - 3,
                },
                accent,
            );

            state.hit_rects.push(HitRect {
                rect: row_rect,
                action: HitAction::ActivateTab(tab.id),
            });

            let close_w = scale(22, dpi);
            let close_rect = RECT {
                left: row_rect.right - close_w - 2,
                top: row_rect.top + 2,
                right: row_rect.right - 2,
                bottom: row_rect.bottom - 2,
            };
            state.hit_rects.push(HitRect {
                rect: close_rect,
                action: HitAction::CloseTab(tab.id),
            });

            let prefix = match (tab.pinned, tab.lifecycle) {
                (true, _) => "[P] ",
                (false, TabLifecycle::Hibernated) => "[Z] ",
                _ => "",
            };
            let label = format!("{prefix}{}", tab.title);
            let text_rect = RECT {
                left: row_rect.left + scale(10, dpi),
                top: row_rect.top,
                right: close_rect.left - 2,
                bottom: row_rect.bottom,
            };
            let txt_col = if tab.lifecycle == TabLifecycle::Hibernated {
                COL_MUTED
            } else {
                COL_TEXT
            };
            draw_text(
                mem_dc,
                if is_active {
                    state.font_bold
                } else {
                    state.font_ui
                },
                &label,
                text_rect,
                txt_col,
            );
            draw_text(mem_dc, state.font_ui, "×", close_rect, COL_MUTED);
        }

        // Sidebar footer
        let footer_rect = RECT {
            left: 0,
            top: footer_top,
            right: sidebar_w - 1,
            bottom: client.bottom,
        };
        fill_solid(mem_dc, footer_rect, COL_BG_DARK);
        fill_solid(
            mem_dc,
            RECT {
                left: 0,
                top: footer_top,
                right: sidebar_w - 1,
                bottom: footer_top + 1,
            },
            COL_BORDER,
        );
        let footer_text = format!("Blocked: {total_blocked}  |  ~{total_ram} MB");
        draw_text(
            mem_dc,
            state.font_ui,
            &footer_text,
            RECT {
                left: scale(10, dpi),
                top: footer_top,
                right: sidebar_w - scale(8, dpi),
                bottom: client.bottom,
            },
            COL_MUTED,
        );
    }

    unsafe {
        let _ = BitBlt(hdc, 0, 0, w, h, Some(mem_dc), 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        let _ = DeleteObject(HGDIOBJ(mem_bmp.0));
        let _ = DeleteDC(mem_dc);
        let _ = EndPaint(state.hwnd, &ps);
    }
}

fn draw_button(
    hdc: HDC,
    state: &mut BrowserWindowState,
    rect: RECT,
    label: &str,
    action: HitAction,
    text_color: u32,
) {
    let hovered = state.hover_action == action;
    fill_solid(
        hdc,
        rect,
        if hovered {
            COL_SURFACE_HOVER
        } else {
            COL_SURFACE
        },
    );
    draw_border(hdc, rect, COL_BORDER);
    let pad_rect = RECT {
        left: rect.left + 6,
        top: rect.top,
        right: rect.right - 4,
        bottom: rect.bottom,
    };
    draw_text(hdc, state.font_ui, label, pad_rect, text_color);
    state.hit_rects.push(HitRect { rect, action });
}

fn fill_solid(hdc: HDC, rect: RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(color));
        FillRect(hdc, &rect, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

fn draw_border(hdc: HDC, rect: RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(color));
        FrameRect(hdc, &rect, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

fn draw_text(hdc: HDC, font: HFONT, text: &str, mut rect: RECT, color: u32) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        SetTextColor(hdc, COLORREF(color));
        let _ = DrawTextW(
            hdc,
            &mut wide,
            &mut rect,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(hdc, old);
    }
}

fn rgb_to_colorref(rgb: u32) -> u32 {
    let r = (rgb >> 16) & 0xFF;
    let g = (rgb >> 8) & 0xFF;
    let b = rgb & 0xFF;
    (b << 16) | (g << 8) | r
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
