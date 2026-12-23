//! WebView2 host layer for Qwikr on Windows 10 and Windows 11.
//!
//! Manages isolated per-container WebView2 environments, per-tab controllers,
//! network-layer `adblock-rust` interception, HTTPS-Only / tracking-param enforcement,
//! cosmetic CSS injection, internal `qwikr://` rendering, and tab hibernation.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use qwikr_adblock::ResourceKind;
use qwikr_core::QwikrRuntime;
use qwikr_windows::{set_process_eco_qos, trim_working_set, JobGuard};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2Controller,
    ICoreWebView2Environment, ICoreWebView2EnvironmentOptions, ICoreWebView2Settings4,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
};
use webview2_com::{
    take_pwstr, CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DocumentTitleChangedEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, SourceChangedEventHandler, WebResourceRequestedEventHandler,
};
use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::InvalidateRect;

/// Callback invoked whenever WebView2 state changes (title, URL, blocked count, new tab).
pub type UiSyncCallback = Rc<dyn Fn()>;
pub type NewTabCallback = Rc<dyn Fn(String)>;
pub type UpdateFiltersCallback = Rc<dyn Fn()>;

struct LiveWebView {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
}

/// Manages WebView2 environments and per-tab controllers on the Win32 STA thread.
pub struct WebViewHost {
    hwnd: HWND,
    runtime: Rc<RefCell<QwikrRuntime>>,
    job_guard: Option<JobGuard>,
    environments: HashMap<u32, ICoreWebView2Environment>,
    creating_envs: HashSet<u32>,
    pending_tabs: HashMap<u32, Vec<(u64, String)>>,
    live_tabs: HashMap<u64, LiveWebView>,
    creating_tabs: HashSet<u64>,
    content_bounds: RECT,
    on_ui_sync: UiSyncCallback,
    on_new_tab: NewTabCallback,
    on_update_filters: UpdateFiltersCallback,
}

impl WebViewHost {
    pub fn new(
        hwnd: HWND,
        runtime: Rc<RefCell<QwikrRuntime>>,
        on_ui_sync: UiSyncCallback,
        on_new_tab: NewTabCallback,
        on_update_filters: UpdateFiltersCallback,
    ) -> Rc<RefCell<Self>> {
        let job_guard = JobGuard::new_kill_on_close();
        Rc::new(RefCell::new(Self {
            hwnd,
            runtime,
            job_guard,
            environments: HashMap::new(),
            creating_envs: HashSet::new(),
            pending_tabs: HashMap::new(),
            live_tabs: HashMap::new(),
            creating_tabs: HashSet::new(),
            content_bounds: RECT::default(),
            on_ui_sync,
            on_new_tab,
            on_update_filters,
        }))
    }

    /// Ensures a tab's WebView2 instance exists and renders inside `bounds`.
    pub fn show_tab(host: &Rc<RefCell<Self>>, tab_id: u64, url: &str, container_id: u32) {
        let (bounds, existing_ids) = {
            let h = host.borrow();
            (
                h.content_bounds,
                h.live_tabs.keys().copied().collect::<Vec<_>>(),
            )
        };

        for id in existing_ids {
            if let Some(live) = host.borrow().live_tabs.get(&id) {
                let visible = id == tab_id;
                unsafe {
                    let _ = live.controller.SetIsVisible(visible);
                    if visible {
                        let _ = live.controller.SetBounds(bounds);
                    }
                }
            }
        }

        let already_live_or_creating = {
            let h = host.borrow();
            h.live_tabs.contains_key(&tab_id) || h.creating_tabs.contains(&tab_id)
        };
        if !already_live_or_creating {
            Self::ensure_tab_created(host, tab_id, url.to_string(), container_id);
        }
    }

    /// Updates the bounds of the active WebView2 controller when the main window or sidebar resizes.
    pub fn resize_active_tab(host: &Rc<RefCell<Self>>, active_tab_id: Option<u64>, bounds: RECT) {
        let mut h = host.borrow_mut();
        h.content_bounds = bounds;
        if let Some(id) = active_tab_id {
            if let Some(live) = h.live_tabs.get(&id) {
                unsafe {
                    let _ = live.controller.SetBounds(bounds);
                }
            }
        }
    }

    /// Navigates an already-live tab (or starts creation if hibernated).
    pub fn navigate_tab(host: &Rc<RefCell<Self>>, tab_id: u64, url: &str, container_id: u32) {
        let maybe_webview = {
            let h = host.borrow();
            h.live_tabs.get(&tab_id).map(|l| l.webview.clone())
        };
        if let Some(webview) = maybe_webview {
            Self::navigate_webview(&host.borrow().runtime, &webview, url);
        } else {
            Self::ensure_tab_created(host, tab_id, url.to_string(), container_id);
        }
    }

    pub fn go_back(&self, tab_id: u64) {
        if let Some(live) = self.live_tabs.get(&tab_id) {
            unsafe {
                let _ = live.webview.GoBack();
            }
        }
    }

    pub fn go_forward(&self, tab_id: u64) {
        if let Some(live) = self.live_tabs.get(&tab_id) {
            unsafe {
                let _ = live.webview.GoForward();
            }
        }
    }

    pub fn reload(&self, tab_id: u64, current_url: &str) {
        if let Some(live) = self.live_tabs.get(&tab_id) {
            if current_url.starts_with("qwikr://") {
                Self::navigate_webview(&self.runtime, &live.webview, current_url);
            } else {
                unsafe {
                    let _ = live.webview.Reload();
                }
            }
        }
    }

    /// Closes all active WebView2 controllers (called cleanly during window teardown).
    pub fn close_all(host: &Rc<RefCell<Self>>) {
        let ids: Vec<u64> = host.borrow().live_tabs.keys().copied().collect();
        for id in ids {
            Self::close_or_hibernate_tab(host, id, false);
        }
    }

    /// Releases a tab's WebView2 controller (used for close & hibernation) and trims RAM.
    pub fn close_or_hibernate_tab(host: &Rc<RefCell<Self>>, tab_id: u64, trim_ram: bool) {
        let removed = {
            let mut h = host.borrow_mut();
            h.creating_tabs.remove(&tab_id);
            h.live_tabs.remove(&tab_id)
        };
        if let Some(live) = removed {
            unsafe {
                let _ = live.controller.Close();
            }
            if trim_ram {
                let _ = trim_working_set(0);
            }
        }
    }

    fn navigate_webview(runtime: &Rc<RefCell<QwikrRuntime>>, webview: &ICoreWebView2, url: &str) {
        if let Some(html) = runtime.borrow().render_internal_page(url) {
            let wide = HSTRING::from(html);
            unsafe {
                let _ = webview.NavigateToString(&wide);
            }
            return;
        }
        let wide_url = HSTRING::from(url);
        unsafe {
            let _ = webview.Navigate(&wide_url);
        }
    }

    fn ensure_tab_created(host: &Rc<RefCell<Self>>, tab_id: u64, url: String, container_id: u32) {
        let env_opt = {
            let mut h = host.borrow_mut();
            h.creating_tabs.insert(tab_id);
            h.environments.get(&container_id).cloned()
        };

        if let Some(env) = env_opt {
            Self::create_controller_for_tab(host, env, tab_id, url, container_id);
            return;
        }

        let should_create_env = {
            let mut h = host.borrow_mut();
            h.pending_tabs
                .entry(container_id)
                .or_default()
                .push((tab_id, url));
            h.creating_envs.insert(container_id)
        };

        if !should_create_env {
            return;
        }

        let (user_data_dir, browser_args, hwnd) = {
            let h = host.borrow();
            let rt = h.runtime.borrow();
            let ephemeral = rt.tabs.is_container_ephemeral(container_id);
            (
                rt.store.container_profile_dir(container_id, ephemeral),
                rt.windows_profile.webview2_args_string(),
                h.hwnd,
            )
        };

        let _ = std::fs::create_dir_all(&user_data_dir);
        let user_data_wide = HSTRING::from(user_data_dir.to_string_lossy().as_ref());

        let options = CoreWebView2EnvironmentOptions::default();
        unsafe {
            options.set_additional_browser_arguments(browser_args);
            options.set_enable_tracking_prevention(true);
            options.set_is_custom_crash_reporting_enabled(false);
            options.set_allow_single_sign_on_using_os_primary_account(false);
        }
        let env_options: ICoreWebView2EnvironmentOptions = options.into();

        let host_weak = Rc::downgrade(host);
        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |result, env_opt| {
                if result.is_ok() {
                    if let (Some(env), Some(host_rc)) = (env_opt, host_weak.upgrade()) {
                        let pending = {
                            let mut h = host_rc.borrow_mut();
                            h.creating_envs.remove(&container_id);
                            h.environments.insert(container_id, env.clone());
                            h.pending_tabs.remove(&container_id).unwrap_or_default()
                        };
                        for (pending_tab_id, pending_url) in pending {
                            Self::create_controller_for_tab(
                                &host_rc,
                                env.clone(),
                                pending_tab_id,
                                pending_url,
                                container_id,
                            );
                        }
                    }
                } else if let Some(host_rc) = host_weak.upgrade() {
                    let mut h = host_rc.borrow_mut();
                    h.creating_envs.remove(&container_id);
                    h.pending_tabs.remove(&container_id);
                }
                Ok(())
            },
        ));

        unsafe {
            let _ = CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &user_data_wide,
                &env_options,
                &handler,
            );
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }

    fn create_controller_for_tab(
        host: &Rc<RefCell<Self>>,
        env: ICoreWebView2Environment,
        tab_id: u64,
        url: String,
        container_id: u32,
    ) {
        let hwnd = host.borrow().hwnd;
        let host_weak = Rc::downgrade(host);
        let env_for_block = env.clone();

        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |result, controller_opt| {
                if result.is_err() {
                    if let Some(h) = host_weak.upgrade() {
                        h.borrow_mut().creating_tabs.remove(&tab_id);
                    }
                    return Ok(());
                }
                let (Some(controller), Some(host_rc)) = (controller_opt, host_weak.upgrade())
                else {
                    return Ok(());
                };

                let Ok(webview) = (unsafe { controller.CoreWebView2() }) else {
                    host_rc.borrow_mut().creating_tabs.remove(&tab_id);
                    return Ok(());
                };

                Self::configure_webview(&host_rc, &env_for_block, &webview, tab_id, container_id);

                let (is_active, bounds, runtime_rc, on_ui_sync) = {
                    let mut h = host_rc.borrow_mut();
                    h.creating_tabs.remove(&tab_id);
                    h.live_tabs.insert(
                        tab_id,
                        LiveWebView {
                            controller: controller.clone(),
                            webview: webview.clone(),
                        },
                    );
                    let active = h.runtime.borrow().tabs.active_tab_id() == Some(tab_id);
                    (
                        active,
                        h.content_bounds,
                        h.runtime.clone(),
                        h.on_ui_sync.clone(),
                    )
                };

                unsafe {
                    let _ = controller.SetBounds(bounds);
                    let _ = controller.SetIsVisible(is_active);
                }

                Self::navigate_webview(&runtime_rc, &webview, &url);
                on_ui_sync();
                Ok(())
            },
        ));

        unsafe {
            let _ = env.CreateCoreWebView2Controller(hwnd, &handler);
        }
    }

    fn configure_webview(
        host: &Rc<RefCell<Self>>,
        env: &ICoreWebView2Environment,
        webview: &ICoreWebView2,
        tab_id: u64,
        container_id: u32,
    ) {
        let (runtime_rc, on_ui_sync, on_new_tab, on_update_filters, hwnd) = {
            let h = host.borrow();
            if let Some(job) = &h.job_guard {
                let mut pid: u32 = 0;
                if unsafe { webview.BrowserProcessId(&mut pid) }.is_ok() && pid != 0 {
                    let _ = job.assign_pid(pid);
                    if container_id != 0 {
                        let _ = set_process_eco_qos(
                            pid,
                            h.runtime.borrow().windows_profile.eco_qos_background_tabs,
                        );
                    }
                }
            }
            (
                h.runtime.clone(),
                h.on_ui_sync.clone(),
                h.on_new_tab.clone(),
                h.on_update_filters.clone(),
                h.hwnd,
            )
        };

        // Hardened WebView2 settings (disable status bar, password/autofill prompts).
        unsafe {
            if let Ok(settings) = webview.Settings() {
                let _ = settings.SetIsStatusBarEnabled(false);
                let _ = settings.SetAreDevToolsEnabled(true);
                if let Ok(settings4) = settings.cast::<ICoreWebView2Settings4>() {
                    let _ = settings4.SetIsPasswordAutosaveEnabled(false);
                    let _ = settings4.SetIsGeneralAutofillEnabled(false);
                }
            }
            let privacy_js = HSTRING::from(runtime_rc.borrow().privacy.document_privacy_script());
            let _ = webview.AddScriptToExecuteOnDocumentCreated(&privacy_js, None);
            let _ = webview
                .AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
        }

        // 1. Network-layer adblock-rust interception.
        let rt_req = runtime_rc.clone();
        let env_req = env.clone();
        let ui_req = on_ui_sync.clone();
        let web_req_handler =
            WebResourceRequestedEventHandler::create(Box::new(move |_, args_opt| {
                let Some(args) = args_opt else {
                    return Ok(());
                };
                unsafe {
                    let Ok(req) = args.Request() else {
                        return Ok(());
                    };
                    let mut uri_raw = windows::core::PWSTR::null();
                    if req.Uri(&mut uri_raw).is_err() {
                        return Ok(());
                    }
                    let uri = take_pwstr(uri_raw);

                    let mut method_raw = windows::core::PWSTR::null();
                    let method = if req.Method(&mut method_raw).is_ok() {
                        take_pwstr(method_raw)
                    } else {
                        String::from("GET")
                    };

                    let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                    let _ = args.ResourceContext(&mut ctx);
                    let kind = map_resource_context(ctx);

                    let blocked = {
                        let mut rt = rt_req.borrow_mut();
                        let initiator = rt
                            .tabs
                            .tabs()
                            .iter()
                            .find(|t| t.id == tab_id)
                            .map(|t| t.url.clone());
                        let verdict =
                            rt.adblock
                                .check_request(&uri, initiator.as_deref(), kind, &method);
                        if verdict.is_blocked() {
                            rt.tabs.record_blocked_on_tab(tab_id);
                            true
                        } else {
                            false
                        }
                    };

                    if blocked {
                        if let Ok(resp) = env_req.CreateWebResourceResponse(
                            None,
                            403,
                            w!("Blocked by Qwikr"),
                            w!("Content-Type: text/plain\r\nCache-Control: no-store"),
                        ) {
                            let _ = args.SetResponse(&resp);
                        }
                        ui_req();
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                Ok(())
            }));
        let mut token = 0i64;
        unsafe {
            let _ = webview.add_WebResourceRequested(&web_req_handler, &mut token);
        }

        // 2. NavigationStarting: qwikr:// internal pages + HTTPS-Only / tracking-param stripping.
        let rt_nav = runtime_rc.clone();
        let ui_nav = on_ui_sync.clone();
        let nav_start_handler =
            NavigationStartingEventHandler::create(Box::new(move |sender_opt, args_opt| {
                let (Some(webview), Some(args)) = (sender_opt, args_opt) else {
                    return Ok(());
                };
                unsafe {
                    let mut uri_raw = windows::core::PWSTR::null();
                    if args.Uri(&mut uri_raw).is_err() {
                        return Ok(());
                    }
                    let uri = take_pwstr(uri_raw);

                    if uri.starts_with("qwikr://") {
                        if uri.trim_end_matches('/') == "qwikr://update-filters" {
                            let _ = args.SetCancel(true);
                            on_update_filters();
                            return Ok(());
                        }
                        if rt_nav.borrow_mut().handle_internal_action(&uri) {
                            let _ = args.SetCancel(true);
                            if let Some(html) =
                                rt_nav.borrow().render_internal_page("qwikr://settings")
                            {
                                let wide = HSTRING::from(html);
                                let _ = webview.NavigateToString(&wide);
                            }
                            ui_nav();
                            return Ok(());
                        }
                        if let Some(html) = rt_nav.borrow().render_internal_page(&uri) {
                            let _ = args.SetCancel(true);
                            let wide = HSTRING::from(html);
                            let _ = webview.NavigateToString(&wide);
                        }
                        return Ok(());
                    }

                    if uri.starts_with("http://") || uri.starts_with("https://") {
                        let sanitized = rt_nav.borrow().privacy.prepare_navigation_url(&uri);
                        if sanitized.url != uri {
                            let _ = args.SetCancel(true);
                            let wide = HSTRING::from(sanitized.url);
                            let _ = webview.Navigate(&wide);
                        }
                    }
                }
                Ok(())
            }));
        unsafe {
            let _ = webview.add_NavigationStarting(&nav_start_handler, &mut token);
        }

        // 3. NavigationCompleted: inject cosmetic CSS hiding rules.
        let rt_done = runtime_rc.clone();
        let nav_done_handler = NavigationCompletedEventHandler::create(Box::new(
            move |sender_opt, _| {
                let Some(webview) = sender_opt else {
                    return Ok(());
                };
                unsafe {
                    let mut src_raw = windows::core::PWSTR::null();
                    if webview.Source(&mut src_raw).is_ok() {
                        let current_url = take_pwstr(src_raw);
                        if current_url.starts_with("http") {
                            if let Some(css) =
                                rt_done.borrow().adblock.cosmetic_css_for_url(&current_url)
                            {
                                let js = format!(
                                "(function(){{const s=document.createElement('style');s.textContent={:?};(document.head||document.documentElement).appendChild(s);}})();",
                                css
                            );
                                let wide = HSTRING::from(js);
                                let _ = webview.ExecuteScript(&wide, None);
                            }
                        }
                    }
                }
                Ok(())
            },
        ));
        unsafe {
            let _ = webview.add_NavigationCompleted(&nav_done_handler, &mut token);
        }

        // 4. SourceChanged & DocumentTitleChanged: keep vertical tab bar & omnibox synchronized.
        let rt_src = runtime_rc.clone();
        let ui_src = on_ui_sync.clone();
        let src_handler = SourceChangedEventHandler::create(Box::new(move |sender_opt, _| {
            if let Some(webview) = sender_opt {
                unsafe {
                    let mut src_raw = windows::core::PWSTR::null();
                    if webview.Source(&mut src_raw).is_ok() {
                        let url = take_pwstr(src_raw);
                        if !url.starts_with("data:") && url != "about:blank" {
                            rt_src.borrow_mut().tabs.set_tab_url(tab_id, &url);
                            ui_src();
                        }
                    }
                }
            }
            Ok(())
        }));
        unsafe {
            let _ = webview.add_SourceChanged(&src_handler, &mut token);
        }

        let rt_title = runtime_rc;
        let ui_title = on_ui_sync;
        let title_handler =
            DocumentTitleChangedEventHandler::create(Box::new(move |sender_opt, _| {
                if let Some(webview) = sender_opt {
                    unsafe {
                        let mut title_raw = windows::core::PWSTR::null();
                        if webview.DocumentTitle(&mut title_raw).is_ok() {
                            let title = take_pwstr(title_raw);
                            rt_title.borrow_mut().tabs.set_tab_title(tab_id, &title);
                            ui_title();
                        }
                    }
                }
                Ok(())
            }));
        unsafe {
            let _ = webview.add_DocumentTitleChanged(&title_handler, &mut token);
        }

        // 5. NewWindowRequested: open target="_blank" / popup links inside a Qwikr vertical tab.
        let new_tab_cb = on_new_tab;
        let new_win_handler =
            NewWindowRequestedEventHandler::create(Box::new(move |_, args_opt| {
                if let Some(args) = args_opt {
                    unsafe {
                        let mut uri_raw = windows::core::PWSTR::null();
                        if args.Uri(&mut uri_raw).is_ok() {
                            let target_url = take_pwstr(uri_raw);
                            let _ = args.SetHandled(true);
                            if !target_url.is_empty() {
                                new_tab_cb(target_url);
                            }
                        }
                    }
                }
                Ok(())
            }));
        unsafe {
            let _ = webview.add_NewWindowRequested(&new_win_handler, &mut token);
        }
    }
}

fn map_resource_context(ctx: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> ResourceKind {
    match ctx {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => ResourceKind::Document,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => ResourceKind::Script,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => ResourceKind::Image,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => ResourceKind::Stylesheet,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST => ResourceKind::XmlHttpRequest,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => ResourceKind::Font,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => ResourceKind::Media,
        _ => ResourceKind::Other,
    }
}
