use crate::{
    action::ActionKind,
    actions::{paste_into_target, post_toast, run_worker},
    autostart,
    clipboard::{ClipboardService, process_name},
    config::{self, AppConfig, GestureGuardConfig, TriggerButton},
    gesture::{GestureId, GestureMatch, Point as GesturePoint, Recognizer, UserGestureTemplate},
    gesture_lifecycle::{SessionWatchdog, WATCHDOG_INTERVAL_MS, accepts_overlay_event},
    history_loader::{HistoryLoader, Update as HistoryUpdate},
    hook::{
        self, HookCommand, UiPoint, UiStrokeBegin, WM_APP_CAPTURE_DONE, WM_APP_OVERLAY_BEGIN,
        WM_APP_OVERLAY_END, WM_APP_OVERLAY_POINT, WM_APP_SHOW_HISTORY, WM_APP_STATS_UPDATED,
        WM_APP_TOAST, WM_APP_TRAY,
    },
    logging, raw_mouse,
    resources::{ProcessUsage, UsageSampler},
    stats::{GestureStats, Period as StatsPeriod, Snapshot as StatsSnapshot},
    storage::{ClipKind, ClipPayload, Storage},
    ui::{
        format::{format_bytes, format_uptime},
        gesture_editor,
        gesture_settings::*,
        history_popup::{self, *},
        history_preview::PreviewImage,
        history_view::{HistoryView, draw_history_item as draw_history_row},
        native,
        settings::{self, Controls, Fonts as SettingsFonts, SettingsPage, *},
        stats_view,
        theme::{
            ACCENT_COLOR, apply_child_theme, apply_window_theme, create_ui_font, palette, rgb,
        },
        widgets::{self, ButtonRole},
    },
    window_rules::{self, CloseMethod, CloseRule},
};
use anyhow::{Result, bail};
use std::{
    ffi::c_void,
    mem,
    path::PathBuf,
    ptr,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
        POINT, RECT, WPARAM,
    },
    Graphics::{
        Dwm::DwmFlush,
        Gdi::{
            BeginPaint, COLOR_WINDOW, CreatePen, CreateRoundRectRgn, CreateSolidBrush, DT_CENTER,
            DT_END_ELLIPSIS, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint,
            FW_NORMAL, FW_SEMIBOLD, FillRect, GetMonitorInfoW, HBRUSH, HFONT, InvalidateRect,
            LineTo, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MoveToEx, PAINTSTRUCT,
            PS_SOLID, RoundRect, ScreenToClient, SelectObject, SetBkColor, SetBkMode, SetTextColor,
            SetWindowRgn, TRANSPARENT, UpdateWindow,
        },
    },
    System::{
        Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener},
        LibraryLoader::GetModuleHandleW,
        Threading::{CreateMutexW, GetCurrentProcessId},
    },
    UI::{
        Controls::{
            DRAWITEMSTRUCT, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
            MEASUREITEMSTRUCT, ODT_MENU, WM_MOUSELEAVE,
        },
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        Input::KeyboardAndMouse::{
            EnableWindow, GetFocus, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE,
            TRACKMOUSEEVENT, TrackMouseEvent, VK_DELETE, VK_ESCAPE, VK_RETURN,
        },
        Shell::{
            NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
            Shell_NotifyIconW, ShellExecuteW,
        },
        WindowsAndMessaging::{
            AppendMenuW, BM_CLICK, CW_USEDEFAULT, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
            DestroyMenu, DestroyWindow, DispatchMessageW, EN_CHANGE, FindWindowW, GA_ROOT,
            GW_OWNER, GetAncestor, GetClassNameW, GetClientRect, GetCursorPos, GetDlgItem,
            GetForegroundWindow, GetMessageTime, GetMessageW, GetSystemMetrics, GetWindow,
            GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, HMENU,
            HTTRANSPARENT, HWND_TOPMOST, IDC_ARROW, IDI_APPLICATION, IDYES, IsDialogMessageW,
            IsWindow, IsWindowVisible, KillTimer, LB_ADDSTRING, LB_GETCURSEL, LB_ITEMFROMPOINT,
            LB_RESETCONTENT, LB_SETCURSEL, LBN_DBLCLK, LBN_SELCHANGE, LWA_ALPHA, LWA_COLORKEY,
            LoadCursorW, LoadIconW, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK,
            MB_YESNO, MENUINFO, MENUITEMINFOW, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING,
            MFT_OWNERDRAW, MIIM_DATA, MIIM_FTYPE, MIM_BACKGROUND, MSG, MessageBoxW,
            PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SM_CXVIRTUALSCREEN,
            SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE, SW_RESTORE, SW_SHOW,
            SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SendMessageW, SetForegroundWindow,
            SetLayeredWindowAttributes, SetMenuInfo, SetMenuItemInfoW, SetTimer, SetWindowPos,
            SetWindowTextW, ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
            TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WA_INACTIVE, WINDOW_EX_STYLE,
            WINDOW_STYLE, WM_ACTIVATE, WM_CLIPBOARDUPDATE, WM_CLOSE, WM_COMMAND, WM_CREATE,
            WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM,
            WM_ERASEBKGND, WM_INPUT, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MEASUREITEM,
            WM_MOUSEMOVE, WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP, WM_SHOWWINDOW, WM_TIMER,
            WNDCLASSEXW, WS_CAPTION, WS_CLIPCHILDREN, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_MINIMIZEBOX, WS_OVERLAPPED,
            WS_POPUP, WS_SYSMENU,
        },
    },
};

const MAIN_CLASS: &str = "Xmouse.Settings";
const HISTORY_CLASS: &str = "Xmouse.History";
const PREVIEW_CLASS: &str = "Xmouse.HistoryPreview";
const OVERLAY_CLASS: &str = "Xmouse.Overlay";
const TOAST_CLASS: &str = "Xmouse.Toast";
const APP_ICON_ID: usize = 1;

const TRAY_ID: u32 = 1;
const IDM_SETTINGS: usize = 2001;
const IDM_HISTORY: usize = 2002;
const IDM_PAUSE: usize = 2003;
const IDM_EXIT: usize = 2004;
const IDM_HISTORY_SOURCE_BASE: usize = 3000;
const IDM_GESTURE_ACTION_BASE: usize = 4000;
const IDM_GESTURE_EXCLUSION_BASE: usize = 5000;
const RESOURCE_TIMER_ID: usize = 2;
const TRAY_RETRY_TIMER_ID: usize = 3;
const OVERLAY_WATCHDOG_TIMER_ID: usize = 4;
const TRAY_RETRY_LIMIT: u8 = 60;
const TRAY_RETRY_DELAY_MS: u32 = 1_000;
const WM_APP_HISTORY_ROWS: u32 = 0x800B;
const WM_APP_HISTORY_PREVIEW_READY: u32 = 0x8008;
static APP_STATE: AtomicPtr<AppState> = AtomicPtr::new(ptr::null_mut());
static TASKBAR_CREATED_MESSAGE: AtomicU32 = AtomicU32::new(0);
static DARK_HISTORY_MENU_ACTIVE: AtomicBool = AtomicBool::new(false);
static DARK_HISTORY_MENU_FONT: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

struct PreviewResponse {
    item_id: i64,
    image: Option<PreviewImage>,
}

struct AppState {
    main_hwnd: HWND,
    history_hwnd: HWND,
    history_search: HWND,
    history_list: HWND,
    history_usage: HWND,
    history_filter_all: HWND,
    history_filter_text: HWND,
    history_filter_image: HWND,
    history_filter_source: HWND,
    history_pin: HWND,
    history_copy: HWND,
    history_delete: HWND,
    history_clear: HWND,
    preview_hwnd: HWND,
    preview_image: Option<PreviewImage>,
    preview_sender: Sender<i64>,
    history_hovered_id: Option<i64>,
    history_tracking_leave: bool,
    overlay_hwnd: HWND,
    toast_hwnd: HWND,
    config: Arc<RwLock<AppConfig>>,
    config_path: PathBuf,
    clipboard: ClipboardService,
    storage: Storage,
    stats: GestureStats,
    stats_period: StatsPeriod,
    stats_snapshot: StatsSnapshot,
    capture_sender: mpsc::SyncSender<()>,
    controls: Controls,
    overlay_points: Vec<UiPoint>,
    overlay_session_id: usize,
    overlay_watchdog: Option<SessionWatchdog>,
    gesture_recognizer: Recognizer,
    gesture_preview: Option<GestureMatch>,
    last_gesture_preview_at: Option<Instant>,
    gesture_training_id: GestureId,
    gesture_training_points: Vec<GesturePoint>,
    gesture_training_drawing: bool,
    toast_text: String,
    history_loader: Option<HistoryLoader>,
    history_items: Vec<HistoryView>,
    history_kind_filter: Option<ClipKind>,
    history_source_filter: Option<String>,
    history_origin: isize,
    tray_added: bool,
    tray_retry_count: u8,
    font_body: HFONT,
    font_section: HFONT,
    font_title: HFONT,
    brush_page: HBRUSH,
    brush_card: HBRUSH,
    brush_sidebar: HBRUSH,
    dark_mode: bool,
    usage_sampler: UsageSampler,
    usage: ProcessUsage,
    active_settings_page: SettingsPage,
    pending_gesture_guard: GestureGuardConfig,
    pending_close_rules: Vec<CloseRule>,
}

pub fn run() -> Result<()> {
    let start_in_background =
        std::env::args_os().any(|argument| argument == "--background" || argument == "--startup");
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
    }
    let Some(_single_instance) = single_instance()? else {
        return Ok(());
    };
    let config_path = config::config_path()?;
    let loaded = config::load_or_create();
    let mut load_warning = loaded.as_ref().err().map(|error| format!("{error:#}"));
    let config_value = loaded.unwrap_or_default();
    if config_value.autostart && !autostart::is_task_registered() {
        let warning = "管理员开机启动尚未配置，请在常规页保存一次设置";
        load_warning = Some(match load_warning {
            Some(existing) => format!("{existing}；{warning}"),
            None => warning.to_string(),
        });
    }
    let dark_mode = config_value.dark_mode;
    let pending_gesture_guard = config_value.gesture_guard.clone();
    let pending_close_rules = config_value.close_rules.clone();
    let mut gesture_recognizer = Recognizer::new();
    gesture_recognizer.set_user_templates(&config_value.custom_gestures);
    let config = Arc::new(RwLock::new(config_value));
    let root = config::app_data_dir()?;
    logging::init(&root)?;
    std::panic::set_hook(Box::new(|panic_info| {
        let location = panic_info
            .location()
            .map(|location| format!("{}:{}", location.file(), location.line()))
            .unwrap_or_else(|| "未知位置".to_owned());
        logging::error("未处理异常", location);
    }));
    logging::info(
        "进程",
        format!("启动 PID={}，后台={start_in_background}", unsafe {
            GetCurrentProcessId()
        }),
    );
    let stats = GestureStats::new(&root);
    if let Err(error) = stats.initialize() {
        logging::error("初始化手势统计", &error);
    }
    let storage = Storage::open(root, config.clone())?;
    let clipboard = ClipboardService::new(storage.clone(), config.clone());
    let (capture_sender, capture_receiver) = mpsc::sync_channel(1);
    let (preview_sender, preview_receiver) = mpsc::channel();

    let taskbar_created = unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) };
    if taskbar_created == 0 {
        logging::error(
            "托盘图标",
            format!("注册 TaskbarCreated 消息失败，错误 {}", unsafe {
                GetLastError()
            }),
        );
    }
    TASKBAR_CREATED_MESSAGE.store(taskbar_created, Ordering::Release);
    register_classes()?;
    initialize_common_controls();
    let font_body = create_ui_font(-16, FW_NORMAL as i32);
    let font_section = create_ui_font(-18, FW_SEMIBOLD as i32);
    let font_title = create_ui_font(-28, FW_SEMIBOLD as i32);
    let colors = palette(dark_mode);
    let brush_page = unsafe { CreateSolidBrush(colors.page) };
    let brush_card = unsafe { CreateSolidBrush(colors.card) };
    let brush_sidebar = unsafe { CreateSolidBrush(colors.sidebar) };

    let state = Box::new(AppState {
        main_hwnd: ptr::null_mut(),
        history_hwnd: ptr::null_mut(),
        history_search: ptr::null_mut(),
        history_list: ptr::null_mut(),
        history_usage: ptr::null_mut(),
        history_filter_all: ptr::null_mut(),
        history_filter_text: ptr::null_mut(),
        history_filter_image: ptr::null_mut(),
        history_filter_source: ptr::null_mut(),
        history_pin: ptr::null_mut(),
        history_copy: ptr::null_mut(),
        history_delete: ptr::null_mut(),
        history_clear: ptr::null_mut(),
        preview_hwnd: ptr::null_mut(),
        preview_image: None,
        preview_sender,
        history_hovered_id: None,
        history_tracking_leave: false,
        overlay_hwnd: ptr::null_mut(),
        toast_hwnd: ptr::null_mut(),
        config,
        config_path,
        clipboard: clipboard.clone(),
        storage: storage.clone(),
        stats: stats.clone(),
        stats_period: StatsPeriod::Day,
        stats_snapshot: StatsSnapshot::default(),
        capture_sender,
        controls: Controls::default(),
        overlay_points: Vec::with_capacity(512),
        overlay_session_id: 0,
        overlay_watchdog: None,
        gesture_recognizer,
        gesture_preview: None,
        last_gesture_preview_at: None,
        gesture_training_id: GestureId::LetterS,
        gesture_training_points: Vec::with_capacity(512),
        gesture_training_drawing: false,
        toast_text: String::new(),
        history_loader: None,
        history_items: Vec::new(),
        history_kind_filter: None,
        history_source_filter: None,
        history_origin: 0,
        tray_added: false,
        tray_retry_count: 0,
        font_body,
        font_section,
        font_title,
        brush_page,
        brush_card,
        brush_sidebar,
        dark_mode,
        usage_sampler: UsageSampler::new(),
        usage: ProcessUsage::default(),
        active_settings_page: SettingsPage::General,
        pending_gesture_guard,
        pending_close_rules,
    });
    let state_pointer = Box::into_raw(state);
    APP_STATE.store(state_pointer, Ordering::Release);

    let main_hwnd = create_top_window(
        MAIN_CLASS,
        "Xmouse 设置",
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
        0,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        900,
        720,
    )?;
    unsafe {
        (*state_pointer).main_hwnd = main_hwnd;
    }
    let history_hwnd = create_top_window(
        HISTORY_CLASS,
        "剪贴板历史",
        WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN,
        WS_EX_TOOLWINDOW,
        0,
        0,
        620,
        570,
    )?;
    let preview_hwnd = create_top_window(
        PREVIEW_CLASS,
        "",
        WS_POPUP,
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
        0,
        0,
        1,
        1,
    )?;
    let overlay_hwnd = create_top_window(
        OVERLAY_CLASS,
        "",
        WS_POPUP,
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        0,
        0,
        1,
        1,
    )?;
    let toast_hwnd = create_top_window(
        TOAST_CLASS,
        "",
        WS_POPUP,
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
        0,
        0,
        360,
        52,
    )?;
    unsafe {
        (*state_pointer).history_hwnd = history_hwnd;
        (*state_pointer).preview_hwnd = preview_hwnd;
        (*state_pointer).overlay_hwnd = overlay_hwnd;
        (*state_pointer).toast_hwnd = toast_hwnd;
        SetLayeredWindowAttributes(overlay_hwnd, rgb(0, 0, 0), 0, LWA_COLORKEY | LWA_ALPHA);
        let toast_region = CreateRoundRectRgn(0, 0, 360, 52, 16, 16);
        SetWindowRgn(toast_hwnd, toast_region, 1);
        apply_window_theme(main_hwnd, dark_mode);
        apply_window_theme(history_hwnd, dark_mode);
    }

    let preview_ui_hwnd = main_hwnd as isize;
    let loader = HistoryLoader::start(storage.clone(), move || unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
            preview_ui_hwnd as HWND,
            WM_APP_HISTORY_ROWS,
            0,
            0,
        );
    })?;
    unsafe {
        (*state_pointer).history_loader = Some(loader);
    }
    thread::Builder::new()
        .name("xmouse-preview".to_owned())
        .spawn(move || {
            while let Ok(mut item_id) = preview_receiver.recv() {
                while let Ok(newer_id) = preview_receiver.try_recv() {
                    item_id = newer_id;
                }
                let image = match storage.payload(item_id) {
                    Ok(ClipPayload::ImagePng(png)) => PreviewImage::from_png(item_id, &png),
                    _ => None,
                };
                let response = Box::new(PreviewResponse { item_id, image });
                let pointer = Box::into_raw(response);
                if unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                        preview_ui_hwnd as HWND,
                        WM_APP_HISTORY_PREVIEW_READY,
                        0,
                        pointer as LPARAM,
                    )
                } == 0
                {
                    unsafe {
                        drop(Box::from_raw(pointer));
                    }
                }
            }
        })?;
    hook::update_ui_hwnd(main_hwnd as isize);

    let (command_sender, command_receiver) = mpsc::channel::<HookCommand>();
    run_worker(
        command_receiver,
        unsafe { (*state_pointer).config.clone() },
        clipboard.clone(),
        stats,
        main_hwnd as isize,
    );
    hook::start(
        unsafe { (*state_pointer).config.clone() },
        command_sender,
        main_hwnd as isize,
    )?;

    let capture_ui_hwnd = main_hwnd as isize;
    thread::Builder::new()
        .name("xmouse-clipboard".to_owned())
        .spawn(move || {
            let mut last_sequence = 0;
            while capture_receiver.recv().is_ok() {
                match clipboard.capture_current(&mut last_sequence) {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(error) => {
                        logging::error("记录剪贴板", &error);
                        post_toast(capture_ui_hwnd, &format!("剪贴板记录失败：{error:#}"));
                        continue;
                    }
                }
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                        capture_ui_hwnd as HWND,
                        WM_APP_CAPTURE_DONE,
                        0,
                        0,
                    );
                }
            }
        })?;

    if !start_in_background {
        unsafe {
            ShowWindow(main_hwnd, SW_SHOW);
            SetForegroundWindow(main_hwnd);
        }
    }
    if let Some(warning) = load_warning {
        post_toast(main_hwnd as isize, &warning);
    }

    message_loop();
    logging::info("进程", "主消息循环已结束");

    APP_STATE.store(ptr::null_mut(), Ordering::Release);
    unsafe {
        DeleteObject((*state_pointer).font_body);
        DeleteObject((*state_pointer).font_section);
        DeleteObject((*state_pointer).font_title);
        DeleteObject((*state_pointer).brush_page);
        DeleteObject((*state_pointer).brush_card);
        DeleteObject((*state_pointer).brush_sidebar);
        drop(Box::from_raw(state_pointer));
        CoUninitialize();
    }
    Ok(())
}

pub fn fatal_error(message: &str) {
    let title = wide("Xmouse 启动失败");
    let message = wide(message);
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn single_instance() -> Result<Option<HANDLE>> {
    let instance_id = std::env::var("XMOUSE_INSTANCE_ID")
        .ok()
        .filter(|value| !value.is_empty());
    let name = wide(&format!(
        "Local\\Xmouse.Singleton.v1{}",
        instance_id
            .as_deref()
            .map(|value| format!(".{value}"))
            .unwrap_or_default()
    ));
    let handle = unsafe { CreateMutexW(ptr::null(), 1, name.as_ptr()) };
    if handle.is_null() {
        bail!("创建单实例互斥量失败");
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let class = wide(MAIN_CLASS);
        let existing = unsafe { FindWindowW(class.as_ptr(), ptr::null()) };
        if !existing.is_null() {
            unsafe {
                ShowWindow(existing, SW_RESTORE);
                SetForegroundWindow(existing);
            }
        }
        unsafe {
            CloseHandle(handle);
        }
        return Ok(None);
    }
    Ok(Some(handle))
}

fn initialize_common_controls() {
    let controls = INITCOMMONCONTROLSEX {
        dwSize: mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_STANDARD_CLASSES,
    };
    unsafe {
        InitCommonControlsEx(&controls);
    }
}

fn register_classes() -> Result<()> {
    let instance = unsafe { GetModuleHandleW(ptr::null()) } as HINSTANCE;
    let app_icon = load_app_icon(instance);
    for (name, proc, background) in [
        (
            MAIN_CLASS,
            Some(main_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
            (COLOR_WINDOW + 1) as HBRUSH,
        ),
        (
            HISTORY_CLASS,
            Some(history_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
            (COLOR_WINDOW + 1) as HBRUSH,
        ),
        (
            PREVIEW_CLASS,
            Some(preview_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
            ptr::null_mut(),
        ),
        (
            OVERLAY_CLASS,
            Some(overlay_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
            ptr::null_mut(),
        ),
        (
            TOAST_CLASS,
            Some(toast_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
            ptr::null_mut(),
        ),
    ] {
        let class_name = wide(name);
        let class = WNDCLASSEXW {
            cbSize: mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: proc,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: app_icon,
            hCursor: unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) },
            hbrBackground: background,
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: app_icon,
        };
        if unsafe { RegisterClassExW(&class) } == 0 {
            bail!("注册窗口类失败：{name}");
        }
    }
    Ok(())
}

fn load_app_icon(instance: HINSTANCE) -> *mut c_void {
    let icon = unsafe { LoadIconW(instance, APP_ICON_ID as *const u16) };
    if icon.is_null() {
        unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) }
    } else {
        icon
    }
}

#[allow(clippy::too_many_arguments)]
fn create_top_window(
    class: &str,
    title: &str,
    style: WINDOW_STYLE,
    ex_style: WINDOW_EX_STYLE,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND> {
    let class = wide(class);
    let title = wide(title);
    let instance = unsafe { GetModuleHandleW(ptr::null()) } as HINSTANCE;
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            class.as_ptr(),
            title.as_ptr(),
            style,
            x,
            y,
            width,
            height,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        bail!("创建原生窗口失败");
    }
    Ok(hwnd)
}

fn state_mut() -> Option<&'static mut AppState> {
    let pointer = APP_STATE.load(Ordering::Acquire);
    unsafe { pointer.as_mut() }
}

fn color_static_control(parent: HWND, control: HWND, hdc: *mut c_void) -> LRESULT {
    let Some(state) = state_mut() else {
        return (COLOR_WINDOW + 1) as LRESULT;
    };
    let mut rect = RECT::default();
    unsafe {
        GetWindowRect(control, &mut rect);
    }
    let mut origin = POINT {
        x: rect.left,
        y: rect.top,
    };
    unsafe {
        ScreenToClient(parent, &mut origin);
    }
    let colors = palette(state.dark_mode);
    let (brush, background) = if parent == state.main_hwnd && origin.x < 190 {
        (state.brush_sidebar, colors.sidebar)
    } else if parent == state.main_hwnd && origin.y < 82 {
        (state.brush_page, colors.page)
    } else if parent == state.main_hwnd {
        (state.brush_card, colors.card)
    } else {
        (state.brush_page, colors.page)
    };
    unsafe {
        SetBkColor(hdc, background);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(
            hdc,
            if control == state.controls.page_subtitle {
                colors.muted
            } else {
                colors.text
            },
        );
    }
    brush as LRESULT
}

fn message_loop() {
    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) };
        if result <= 0 {
            if result < 0 {
                logging::error(
                    "主消息循环",
                    format!("GetMessageW 失败，错误 {}", unsafe { GetLastError() }),
                );
            }
            break;
        }
        if pretranslate_history(&message) || pretranslate_settings(&message) {
            continue;
        }
        let root = unsafe { GetAncestor(message.hwnd, GA_ROOT) };
        let dialog_navigation =
            state_mut().is_some_and(|state| root == state.main_hwnd || root == state.history_hwnd);
        // IsDialogMessage dispatches notifications synchronously. Do not hold
        // a mutable AppState reference while it can reenter a window procedure.
        if dialog_navigation
            && unsafe { IsWindowVisible(root) } != 0
            && unsafe { IsDialogMessageW(root, &message) } != 0
        {
            continue;
        }
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

fn pretranslate_history(message: &MSG) -> bool {
    let Some(state) = state_mut() else {
        return false;
    };
    if state.history_hwnd.is_null() || unsafe { IsWindowVisible(state.history_hwnd) } == 0 {
        return false;
    }
    let root = unsafe { GetAncestor(message.hwnd, GA_ROOT) };
    if root != state.history_hwnd {
        return false;
    }
    match message.message {
        WM_MOUSEMOVE if message.hwnd == state.history_list => {
            if !state.history_tracking_leave {
                let mut tracking = TRACKMOUSEEVENT {
                    cbSize: mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: state.history_list,
                    dwHoverTime: 0,
                };
                unsafe {
                    TrackMouseEvent(&mut tracking);
                }
                state.history_tracking_leave = true;
            }
            update_history_hover(state, message.lParam);
            false
        }
        WM_MOUSELEAVE if message.hwnd == state.history_list => {
            state.history_tracking_leave = false;
            clear_history_hover(state);
            false
        }
        WM_KEYDOWN => match message.wParam as u16 {
            VK_RETURN
                if message.hwnd == state.history_list || message.hwnd == state.history_search =>
            {
                copy_selected_history(state);
                true
            }
            VK_DELETE if message.hwnd == state.history_list => {
                delete_selected_history(state);
                true
            }
            VK_ESCAPE => {
                hide_history(state);
                true
            }
            VK_RETURN => activate_focused_button(),
            _ => false,
        },
        _ => false,
    }
}

fn activate_focused_button() -> bool {
    let focus = unsafe { GetFocus() };
    let mut class = [0u16; 32];
    let length = unsafe { GetClassNameW(focus, class.as_mut_ptr(), class.len() as i32) };
    if length > 0
        && String::from_utf16_lossy(&class[..length as usize]).eq_ignore_ascii_case("BUTTON")
    {
        unsafe {
            SendMessageW(focus, BM_CLICK, 0, 0);
        }
        true
    } else {
        false
    }
}

fn pretranslate_settings(message: &MSG) -> bool {
    let Some(state) = state_mut() else {
        return false;
    };
    if message.message != WM_KEYDOWN
        || unsafe { GetAncestor(message.hwnd, GA_ROOT) } != state.main_hwnd
        || unsafe { IsWindowVisible(state.main_hwnd) } == 0
    {
        return false;
    }
    match message.wParam as u16 {
        VK_RETURN => activate_focused_button(),
        VK_ESCAPE => {
            if state.gesture_training_drawing {
                state.gesture_training_drawing = false;
                state.gesture_training_points.clear();
                unsafe {
                    ReleaseCapture();
                    InvalidateRect(state.main_hwnd, &gesture_editor::CANVAS_RECT, 0);
                }
            } else {
                unsafe {
                    ShowWindow(state.main_hwnd, SW_HIDE);
                }
            }
            true
        }
        _ => false,
    }
}

unsafe extern "system" fn main_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar_created = TASKBAR_CREATED_MESSAGE.load(Ordering::Acquire);
    if taskbar_created != 0 && message == taskbar_created {
        if let Some(state) = state_mut() {
            logging::info("托盘图标", "收到 TaskbarCreated，重新注册");
            state.tray_added = false;
            state.tray_retry_count = 0;
            add_tray_icon(state);
        }
        return 0;
    }
    match message {
        WM_CREATE => {
            if let Some(state) = state_mut() {
                state.main_hwnd = hwnd;
                state.controls = settings::create_controls(
                    hwnd,
                    SettingsFonts {
                        body: state.font_body,
                        section: state.font_section,
                        title: state.font_title,
                    },
                );
                refresh_history_usage(state);
                show_settings_page(state, SettingsPage::General);
                load_config_into_controls(state);
                refresh_gesture_training_ui(state);
                refresh_theme_resources(state);
                if unsafe { AddClipboardFormatListener(hwnd) } == 0 {
                    post_toast(hwnd as isize, "无法监听剪贴板更新");
                }
                match raw_mouse::register(hwnd) {
                    Ok(()) => logging::info("鼠标释放监听", "原始输入注册成功"),
                    Err(error) => logging::error("鼠标释放监听", &error),
                }
                add_tray_icon(state);
            }
            0
        }
        WM_COMMAND => {
            if let Some(state) = state_mut() {
                let id = loword(wparam) as i32;
                match id {
                    IDC_ENABLED
                    | IDC_AUTOSTART
                    | IDC_CAPTURE
                    | IDC_ENCRYPT_CONTENT
                    | IDC_DARK_MODE
                    | IDC_DISABLE_FULLSCREEN_GESTURES
                    | IDC_HISTORY_AUTO_PASTE => {
                        let control = match id {
                            IDC_ENABLED => state.controls.enabled,
                            IDC_AUTOSTART => state.controls.autostart,
                            IDC_CAPTURE => state.controls.capture,
                            IDC_ENCRYPT_CONTENT => state.controls.encrypt_content,
                            IDC_DARK_MODE => state.controls.dark_mode,
                            IDC_DISABLE_FULLSCREEN_GESTURES => {
                                state.controls.disable_fullscreen_gestures
                            }
                            IDC_HISTORY_AUTO_PASTE => state.controls.history_auto_paste,
                            _ => ptr::null_mut(),
                        };
                        toggle_check(control);
                        if id == IDC_DARK_MODE {
                            state.dark_mode = is_checked(control);
                            refresh_theme_resources(state);
                        }
                    }
                    IDC_TRIGGER_RIGHT => select_trigger(state, TriggerButton::Right),
                    IDC_TRIGGER_X1 => select_trigger(state, TriggerButton::X1),
                    IDC_TRIGGER_X2 => select_trigger(state, TriggerButton::X2),
                    IDC_SAVE => match read_config_from_controls(state) {
                        Ok(config) => {
                            let was_autostart_enabled =
                                state.config.read().expect("config poisoned").autostart;
                            if let Err(error) =
                                autostart::apply_setting(config.autostart, was_autostart_enabled)
                                    .and_then(|_| config::save(&state.config_path, &config))
                            {
                                logging::error("保存设置", &error);
                                post_toast(hwnd as isize, &format!("保存失败：{error:#}"));
                            } else {
                                *state.config.write().expect("config poisoned") = config;
                                refresh_status(state);
                                post_toast(hwnd as isize, "设置已保存");
                            }
                        }
                        Err(error) => post_toast(hwnd as isize, &format!("{error:#}")),
                    },
                    IDC_OPEN_HISTORY => show_history(state, hwnd as isize),
                    IDC_CLEAR_HISTORY => confirm_clear_history(state),
                    IDC_OPEN_DATA_DIR => open_data_directory(state),
                    IDC_NAV_GENERAL => show_settings_page(state, SettingsPage::General),
                    IDC_NAV_HISTORY => show_settings_page(state, SettingsPage::History),
                    IDC_NAV_GESTURES => show_settings_page(state, SettingsPage::Gestures),
                    IDC_NAV_APPLICATIONS => show_settings_page(state, SettingsPage::Applications),
                    IDC_NAV_STATISTICS => show_settings_page(state, SettingsPage::Statistics),
                    IDC_NAV_RESOURCES => show_settings_page(state, SettingsPage::Resources),
                    IDC_NAV_ABOUT => show_settings_page(state, SettingsPage::About),
                    IDC_STATS_DAY => set_stats_period(state, StatsPeriod::Day),
                    IDC_STATS_MONTH => set_stats_period(state, StatsPeriod::Month),
                    IDC_STATS_YEAR => set_stats_period(state, StatsPeriod::Year),
                    IDC_GUARD_ADD_APP => add_current_application_guard(state),
                    IDC_GUARD_REMOVE_APP => show_application_guard_menu(state),
                    IDC_CLOSE_RULE => show_close_rule_menu(state),
                    IDC_OPEN_GITHUB => open_github_profile(state),
                    IDC_GESTURE_UP => select_gesture_training_id(state, GestureId::Up),
                    IDC_GESTURE_L => select_gesture_training_id(state, GestureId::LetterL),
                    IDC_GESTURE_S => select_gesture_training_id(state, GestureId::LetterS),
                    IDC_GESTURE_C => select_gesture_training_id(state, GestureId::LetterC),
                    IDC_GESTURE_V => select_gesture_training_id(state, GestureId::LetterV),
                    IDC_GESTURE_LEFT => select_gesture_training_id(state, GestureId::Left),
                    IDC_GESTURE_RIGHT => select_gesture_training_id(state, GestureId::Right),
                    IDC_GESTURE_SEVEN => select_gesture_training_id(state, GestureId::Seven),
                    IDC_GESTURE_CIRCLE => select_gesture_training_id(state, GestureId::Circle),
                    IDC_GESTURE_BINDING => show_gesture_action_menu(state),
                    IDC_GESTURE_CLEAR => clear_current_gesture_samples(state),
                    id if id as usize == IDM_SETTINGS => unsafe {
                        ShowWindow(hwnd, SW_RESTORE);
                        SetForegroundWindow(hwnd);
                    },
                    id if id as usize == IDM_HISTORY => show_history(state, hwnd as isize),
                    id if id as usize == IDM_PAUSE => {
                        let mut config = state.config.write().expect("config poisoned");
                        config.enabled = !config.enabled;
                        let enabled = config.enabled;
                        drop(config);
                        load_config_into_controls(state);
                        post_toast(
                            hwnd as isize,
                            if enabled {
                                "手势已启用"
                            } else {
                                "手势已暂停"
                            },
                        );
                    }
                    id if id as usize == IDM_EXIT => unsafe {
                        DestroyWindow(hwnd);
                    },
                    _ => {}
                }
            }
            0
        }
        WM_INPUT => {
            raw_mouse::handle_input(lparam, unsafe { GetMessageTime() } as u32);
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_CLIPBOARDUPDATE => {
            if let Some(state) = state_mut()
                && !state.clipboard.is_capture_suspended()
            {
                let _ = state.capture_sender.try_send(());
            }
            0
        }
        WM_APP_CAPTURE_DONE => {
            if let Some(state) = state_mut()
                && (unsafe { IsWindowVisible(state.history_hwnd) } != 0
                    || (state.active_settings_page == SettingsPage::History
                        && unsafe { IsWindowVisible(state.main_hwnd) } != 0))
            {
                refresh_history_usage(state);
            }
            0
        }
        WM_APP_HISTORY_ROWS => {
            if let Some(state) = state_mut() {
                while let Some(update) = state.history_loader.as_ref().and_then(HistoryLoader::next)
                {
                    apply_history_update(state, update);
                }
            }
            0
        }
        WM_APP_STATS_UPDATED => {
            if let Some(state) = state_mut()
                && state.active_settings_page == SettingsPage::Statistics
                && unsafe { IsWindowVisible(state.main_hwnd) } != 0
            {
                set_stats_period(state, state.stats_period);
            }
            0
        }
        WM_SHOWWINDOW if wparam != 0 => {
            if let Some(state) = state_mut() {
                if state.active_settings_page == SettingsPage::History {
                    refresh_history_usage(state);
                }
                if state.active_settings_page == SettingsPage::Statistics {
                    set_stats_period(state, state.stats_period);
                }
                repair_settings_focus(state);
            }
            0
        }
        WM_APP_HISTORY_PREVIEW_READY => {
            let pointer = lparam as *mut PreviewResponse;
            if !pointer.is_null() {
                let response = unsafe { *Box::from_raw(pointer) };
                if let Some(state) = state_mut()
                    && state.history_hovered_id == Some(response.item_id)
                {
                    state.preview_image = response.image;
                    show_history_preview(state);
                }
            }
            0
        }
        WM_APP_OVERLAY_BEGIN => {
            if let Some(state) = state_mut() {
                let pointer = lparam as *mut UiStrokeBegin;
                if !pointer.is_null() {
                    let begin = unsafe { *Box::from_raw(pointer) };
                    if wparam == 0 || wparam != hook::active_session_id() {
                        return 0;
                    }
                    state.overlay_session_id = wparam;
                    state.overlay_watchdog = Some(SessionWatchdog::new(Instant::now()));
                    state.overlay_points.clear();
                    state.overlay_points.extend(begin.points);
                    state.gesture_preview = None;
                    state.last_gesture_preview_at = None;
                    unsafe {
                        SetTimer(hwnd, OVERLAY_WATCHDOG_TIMER_ID, WATCHDOG_INTERVAL_MS, None);
                    }
                    refresh_gesture_preview(state);
                    show_overlay(state);
                }
            }
            0
        }
        WM_APP_OVERLAY_POINT => {
            if let Some(state) = state_mut() {
                let pointer = lparam as *mut UiPoint;
                if !pointer.is_null() {
                    let point = unsafe { *Box::from_raw(pointer) };
                    if !accepts_overlay_event(
                        wparam,
                        state.overlay_session_id,
                        hook::active_session_id(),
                    ) {
                        return 0;
                    }
                    state.overlay_points.push(point);
                    refresh_gesture_preview(state);
                    unsafe {
                        InvalidateRect(state.overlay_hwnd, ptr::null(), 0);
                    }
                }
            }
            0
        }
        WM_APP_OVERLAY_END => {
            if let Some(state) = state_mut()
                && state.overlay_session_id == wparam
            {
                hide_overlay(state);
            }
            0
        }
        WM_APP_SHOW_HISTORY => {
            if let Some(state) = state_mut() {
                show_history(state, lparam);
            }
            0
        }
        WM_APP_TOAST => {
            if let Some(state) = state_mut() {
                let pointer = lparam as *mut String;
                if !pointer.is_null() {
                    state.toast_text = unsafe { *Box::from_raw(pointer) };
                    show_toast(state);
                }
            }
            0
        }
        WM_APP_TRAY => {
            if let Some(state) = state_mut() {
                match lparam as u32 {
                    WM_LBUTTONUP => show_history(state, unsafe { GetForegroundWindow() } as isize),
                    WM_RBUTTONUP => show_tray_menu(state),
                    _ => {}
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            if let Some(state) = state_mut() {
                let (x, y) = client_point(lparam);
                if state.active_settings_page == SettingsPage::Gestures
                    && gesture_editor::contains(x, y)
                {
                    state.gesture_training_points.clear();
                    state
                        .gesture_training_points
                        .push(GesturePoint::new(x as f32, y as f32));
                    state.gesture_training_drawing = true;
                    unsafe {
                        SetCapture(hwnd);
                        InvalidateRect(hwnd, &gesture_editor::CANVAS_RECT, 0);
                    }
                    return 0;
                }
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_MOUSEMOVE => {
            if let Some(state) = state_mut()
                && state.gesture_training_drawing
            {
                let (x, y) = client_point(lparam);
                append_gesture_training_point(state, x, y);
                unsafe {
                    InvalidateRect(hwnd, &gesture_editor::CANVAS_RECT, 0);
                }
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_LBUTTONUP => {
            if let Some(state) = state_mut()
                && state.gesture_training_drawing
            {
                let (x, y) = client_point(lparam);
                append_gesture_training_point(state, x, y);
                state.gesture_training_drawing = false;
                unsafe {
                    ReleaseCapture();
                }
                finish_gesture_training(state);
                unsafe {
                    InvalidateRect(hwnd, &gesture_editor::CANVAS_RECT, 0);
                }
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_MEASUREITEM => {
            let measure = unsafe { &mut *(lparam as *mut MEASUREITEMSTRUCT) };
            let menu_font = DARK_HISTORY_MENU_FONT.load(Ordering::Acquire);
            let handled = DARK_HISTORY_MENU_ACTIVE.load(Ordering::Acquire)
                && !menu_font.is_null()
                && widgets::measure_popup_menu_item(hwnd, measure, menu_font);
            if handled {
                1
            } else {
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
        }
        WM_DRAWITEM => {
            let draw = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
            let menu_font = DARK_HISTORY_MENU_FONT.load(Ordering::Acquire);
            if draw.CtlType == ODT_MENU
                && DARK_HISTORY_MENU_ACTIVE.load(Ordering::Acquire)
                && !menu_font.is_null()
                && widgets::draw_popup_menu_item(draw, palette(true), menu_font)
            {
                return 1;
            }
            match draw.CtlID as i32 {
                IDC_STATS_LIST => {
                    if let Some(state) = state_mut() {
                        stats_view::draw_rank(
                            draw,
                            palette(state.dark_mode),
                            state.font_body,
                            &state.stats_snapshot,
                        );
                    }
                    1
                }
                IDC_SAVE | IDC_OPEN_HISTORY | IDC_CLEAR_HISTORY | IDC_STATUS | IDC_NAV_GENERAL
                | IDC_NAV_HISTORY | IDC_NAV_GESTURES | IDC_NAV_APPLICATIONS | IDC_NAV_RESOURCES
                | IDC_NAV_STATISTICS | IDC_NAV_ABOUT | IDC_OPEN_DATA_DIR | IDC_GESTURE_CLEAR
                | IDC_GESTURE_BINDING | IDC_OPEN_GITHUB | IDC_GUARD_ADD_APP
                | IDC_GUARD_REMOVE_APP | IDC_CLOSE_RULE => {
                    draw_button(draw);
                    1
                }
                IDC_ENABLED
                | IDC_AUTOSTART
                | IDC_CAPTURE
                | IDC_ENCRYPT_CONTENT
                | IDC_DARK_MODE
                | IDC_DISABLE_FULLSCREEN_GESTURES
                | IDC_HISTORY_AUTO_PASTE => {
                    draw_toggle(draw);
                    1
                }
                IDC_TRIGGER_RIGHT | IDC_TRIGGER_X1 | IDC_TRIGGER_X2 | IDC_GESTURE_UP
                | IDC_GESTURE_L | IDC_GESTURE_S | IDC_GESTURE_C | IDC_GESTURE_V
                | IDC_GESTURE_LEFT | IDC_GESTURE_RIGHT | IDC_GESTURE_SEVEN | IDC_GESTURE_CIRCLE
                | IDC_STATS_DAY | IDC_STATS_MONTH | IDC_STATS_YEAR => {
                    draw_choice(draw);
                    1
                }
                _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
            }
        }
        WM_CTLCOLORSTATIC => color_static_control(hwnd, lparam as HWND, wparam as *mut c_void),
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = wparam as *mut c_void;
            let Some(state) = state_mut() else {
                return (COLOR_WINDOW + 1) as LRESULT;
            };
            let colors = palette(state.dark_mode);
            unsafe {
                SetBkColor(hdc, colors.card);
                SetTextColor(hdc, colors.text);
            }
            state.brush_card as LRESULT
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_main_window(hwnd);
            0
        }
        WM_TIMER if wparam == OVERLAY_WATCHDOG_TIMER_ID => {
            if let Some(state) = state_mut() {
                let is_current = state.overlay_session_id != 0
                    && state.overlay_session_id == hook::active_session_id();
                let expired = state.overlay_watchdog.as_mut().is_some_and(|watchdog| {
                    watchdog
                        .poll(
                            Instant::now(),
                            hook::session_has_released(state.overlay_session_id),
                        )
                        .is_some()
                });
                if !is_current || expired {
                    hook::request_session_cancel(state.overlay_session_id);
                    hide_overlay(state);
                }
            }
            0
        }
        WM_TIMER if wparam == RESOURCE_TIMER_ID => {
            if let Some(state) = state_mut()
                && state.active_settings_page == SettingsPage::Resources
            {
                refresh_resource_usage(state);
            }
            0
        }
        WM_TIMER if wparam == TRAY_RETRY_TIMER_ID => {
            unsafe { KillTimer(hwnd, TRAY_RETRY_TIMER_ID) };
            if let Some(state) = state_mut() {
                add_tray_icon(state);
            }
            0
        }
        WM_CLOSE => {
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        WM_DESTROY => {
            logging::info("进程", "主窗口销毁");
            if let Some(state) = state_mut() {
                unsafe {
                    RemoveClipboardFormatListener(hwnd);
                }
                remove_tray_icon(state);
            }
            unsafe {
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe extern "system" fn history_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_CREATE => {
            if let Some(state) = state_mut() {
                state.history_hwnd = hwnd;
                let controls = history_popup::create_controls(
                    hwnd,
                    SettingsFonts {
                        body: state.font_body,
                        section: state.font_section,
                        title: state.font_title,
                    },
                    state.dark_mode,
                );
                state.history_search = controls.search;
                state.history_list = controls.list;
                state.history_usage = controls.usage;
                state.history_filter_all = controls.filter_all;
                state.history_filter_text = controls.filter_text;
                state.history_filter_image = controls.filter_image;
                state.history_filter_source = controls.filter_source;
                state.history_pin = controls.pin;
                state.history_copy = controls.copy;
                state.history_delete = controls.delete;
                state.history_clear = controls.clear;
                refresh_history_filter_controls(state);
            }
            0
        }
        WM_COMMAND => {
            if let Some(state) = state_mut() {
                let id = loword(wparam) as i32;
                let notification = hiword(wparam);
                match id {
                    IDC_HISTORY_SEARCH if notification == EN_CHANGE as u16 => {
                        let query = window_text(state.history_search);
                        rebuild_history(state, &query);
                    }
                    IDC_HISTORY_LIST if notification == LBN_DBLCLK as u16 => {
                        copy_selected_history(state)
                    }
                    IDC_HISTORY_LIST if notification == LBN_SELCHANGE as u16 => {
                        refresh_pin_button(state)
                    }
                    IDC_HISTORY_FILTER_ALL => set_history_kind_filter(state, None),
                    IDC_HISTORY_FILTER_TEXT => set_history_kind_filter(state, Some(ClipKind::Text)),
                    IDC_HISTORY_FILTER_IMAGE => {
                        set_history_kind_filter(state, Some(ClipKind::Image))
                    }
                    IDC_HISTORY_FILTER_SOURCE => show_history_source_menu(state),
                    IDC_HISTORY_PIN => toggle_selected_history_pin(state),
                    IDC_HISTORY_COPY => copy_selected_history(state),
                    IDC_HISTORY_DELETE => delete_selected_history(state),
                    IDC_HISTORY_CLEAR => confirm_clear_history(state),
                    _ => {}
                }
            }
            0
        }
        WM_ACTIVATE if loword(wparam) as u32 == WA_INACTIVE => {
            let activated = lparam as HWND;
            if !is_owned_window(activated, hwnd)
                && let Some(state) = state_mut()
            {
                dismiss_history(state);
            }
            0
        }
        WM_MEASUREITEM => {
            let measure = unsafe { &mut *(lparam as *mut MEASUREITEMSTRUCT) };
            let menu_font = DARK_HISTORY_MENU_FONT.load(Ordering::Acquire);
            let handled = DARK_HISTORY_MENU_ACTIVE.load(Ordering::Acquire)
                && !menu_font.is_null()
                && widgets::measure_popup_menu_item(hwnd, measure, menu_font);
            if handled {
                1
            } else {
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
        }
        WM_DRAWITEM => {
            let draw = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
            let menu_font = DARK_HISTORY_MENU_FONT.load(Ordering::Acquire);
            let dark_menu_handled = draw.CtlType == ODT_MENU
                && DARK_HISTORY_MENU_ACTIVE.load(Ordering::Acquire)
                && !menu_font.is_null()
                && widgets::draw_popup_menu_item(draw, palette(true), menu_font);
            if dark_menu_handled {
                1
            } else if draw.CtlID as i32 == IDC_HISTORY_LIST {
                draw_history_item(draw);
                1
            } else if matches!(
                draw.CtlID as i32,
                IDC_HISTORY_PIN
                    | IDC_HISTORY_COPY
                    | IDC_HISTORY_DELETE
                    | IDC_HISTORY_CLEAR
                    | IDC_HISTORY_FILTER_SOURCE
            ) {
                draw_button(draw);
                1
            } else if matches!(
                draw.CtlID as i32,
                IDC_HISTORY_FILTER_ALL | IDC_HISTORY_FILTER_TEXT | IDC_HISTORY_FILTER_IMAGE
            ) {
                draw_choice(draw);
                1
            } else {
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
        }
        WM_CTLCOLORSTATIC => color_static_control(hwnd, lparam as HWND, wparam as *mut c_void),
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = wparam as *mut c_void;
            let Some(state) = state_mut() else {
                return (COLOR_WINDOW + 1) as LRESULT;
            };
            let colors = palette(state.dark_mode);
            unsafe {
                SetBkColor(hdc, colors.card);
                SetTextColor(hdc, colors.text);
            }
            state.brush_card as LRESULT
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_history_window(hwnd);
            0
        }
        WM_CLOSE => {
            if let Some(state) = state_mut() {
                hide_history(state);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn paint_gesture_prediction(hdc: *mut c_void, state: &AppState) {
    let Some(anchor) = state.overlay_points.last() else {
        return;
    };
    let monitor = unsafe {
        MonitorFromPoint(
            POINT {
                x: anchor.x,
                y: anchor.y,
            },
            MONITOR_DEFAULTTONEAREST,
        )
    };
    let mut monitor_info = MONITORINFO {
        cbSize: mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetMonitorInfoW(monitor, &mut monitor_info);
    }
    let virtual_x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let virtual_y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let width = 340;
    let height = 48;
    let left = (monitor_info.rcWork.left + monitor_info.rcWork.right - width) / 2 - virtual_x;
    let top = monitor_info.rcWork.bottom - height - 24 - virtual_y;
    let right = left + width;
    let bottom = top + height;
    let border = if state.gesture_preview.is_some() {
        ACCENT_COLOR
    } else {
        rgb(85, 96, 112)
    };
    let brush = unsafe { CreateSolidBrush(rgb(24, 29, 39)) };
    let pen = unsafe { CreatePen(PS_SOLID, 1, border) };
    let previous_brush = unsafe { SelectObject(hdc, brush) };
    let previous_pen = unsafe { SelectObject(hdc, pen) };
    unsafe {
        RoundRect(hdc, left, top, right, bottom, 18, 18);
        SelectObject(hdc, previous_brush);
        SelectObject(hdc, previous_pen);
        DeleteObject(brush);
        DeleteObject(pen);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, rgb(245, 247, 250));
    }
    let label = state
        .gesture_preview
        .map(|matched| {
            let action = state
                .config
                .read()
                .expect("config poisoned")
                .action_for(matched.gesture);
            format!(
                "预计：{} → {}",
                matched.gesture.short_label(),
                action.label()
            )
        })
        .unwrap_or_else(|| "正在识别手势…".to_owned());
    let label = wide(&label);
    let mut text_rect = RECT {
        left: left + 14,
        top,
        right: right - 14,
        bottom,
    };
    let previous_font = unsafe { SelectObject(hdc, state.font_body) };
    unsafe {
        DrawTextW(
            hdc,
            label.as_ptr(),
            -1,
            &mut text_rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        SelectObject(hdc, previous_font);
    }
}

unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
            let mut rect = RECT::default();
            unsafe {
                GetClientRect(hwnd, &mut rect);
            }
            let background = unsafe { CreateSolidBrush(rgb(0, 0, 0)) };
            unsafe {
                FillRect(hdc, &rect, background);
                DeleteObject(background);
            }
            if let Some(state) = state_mut() {
                if state.overlay_points.len() >= 2 {
                    let pen = unsafe { CreatePen(PS_SOLID, 4, rgb(25, 145, 255)) };
                    let old = unsafe { SelectObject(hdc, pen) };
                    let virtual_x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
                    let virtual_y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
                    let first = &state.overlay_points[0];
                    unsafe {
                        MoveToEx(
                            hdc,
                            first.x - virtual_x,
                            first.y - virtual_y,
                            ptr::null_mut(),
                        );
                    }
                    for point in state.overlay_points.iter().skip(1) {
                        unsafe {
                            LineTo(hdc, point.x - virtual_x, point.y - virtual_y);
                        }
                    }
                    unsafe {
                        SelectObject(hdc, old);
                        DeleteObject(pen);
                    }
                }
                paint_gesture_prediction(hdc, state);
            }
            unsafe {
                EndPaint(hwnd, &paint);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe extern "system" fn preview_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
            let mut client = RECT::default();
            unsafe {
                GetClientRect(hwnd, &mut client);
            }
            if let Some(state) = state_mut()
                && let Some(preview) = state.preview_image.as_ref()
            {
                preview.draw(hdc, client, palette(state.dark_mode));
            }
            unsafe {
                EndPaint(hwnd, &paint);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe extern "system" fn toast_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
            let mut rect = RECT::default();
            unsafe {
                GetClientRect(hwnd, &mut rect);
            }
            let brush = unsafe { CreateSolidBrush(rgb(38, 38, 42)) };
            unsafe {
                FillRect(hdc, &rect, brush);
                DeleteObject(brush);
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(hdc, rgb(245, 245, 245));
            }
            if let Some(state) = state_mut() {
                let old_font = unsafe { SelectObject(hdc, state.font_body) };
                let text = wide(&state.toast_text);
                let mut text_rect = RECT {
                    left: 12,
                    top: 0,
                    right: rect.right - 12,
                    bottom: rect.bottom,
                };
                unsafe {
                    DrawTextW(
                        hdc,
                        text.as_ptr(),
                        -1,
                        &mut text_rect,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    SelectObject(hdc, old_font);
                }
            }
            unsafe {
                EndPaint(hwnd, &paint);
            }
            0
        }
        WM_TIMER => {
            unsafe {
                KillTimer(hwnd, 1);
                ShowWindow(hwnd, SW_HIDE);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn show_settings_page(state: &mut AppState, page: SettingsPage) {
    state.active_settings_page = page;
    for &control in &state.controls.general_page {
        unsafe {
            ShowWindow(
                control,
                if page == SettingsPage::General {
                    SW_SHOW
                } else {
                    SW_HIDE
                },
            );
        }
    }
    for &control in &state.controls.history_page {
        unsafe {
            ShowWindow(
                control,
                if page == SettingsPage::History {
                    SW_SHOW
                } else {
                    SW_HIDE
                },
            );
        }
    }
    for &control in &state.controls.gestures_page {
        unsafe {
            ShowWindow(
                control,
                if page == SettingsPage::Gestures {
                    SW_SHOW
                } else {
                    SW_HIDE
                },
            );
        }
    }
    for &control in &state.controls.applications_page {
        unsafe {
            ShowWindow(
                control,
                if page == SettingsPage::Applications {
                    SW_SHOW
                } else {
                    SW_HIDE
                },
            );
        }
    }
    for &control in &state.controls.statistics_page {
        unsafe {
            ShowWindow(
                control,
                if page == SettingsPage::Statistics {
                    SW_SHOW
                } else {
                    SW_HIDE
                },
            );
        }
    }
    for &control in &state.controls.resources_page {
        unsafe {
            ShowWindow(
                control,
                if page == SettingsPage::Resources {
                    SW_SHOW
                } else {
                    SW_HIDE
                },
            );
        }
    }
    for &control in &state.controls.about_page {
        unsafe {
            ShowWindow(
                control,
                if page == SettingsPage::About {
                    SW_SHOW
                } else {
                    SW_HIDE
                },
            );
        }
    }
    let (title, subtitle) = match page {
        SettingsPage::General => ("常规", "手势与启动"),
        SettingsPage::History => ("剪贴板历史", "记录与管理"),
        SettingsPage::Gestures => ("手势设置", "轨迹学习与动作绑定"),
        SettingsPage::Applications => ("应用保护", "全屏与指定应用"),
        SettingsPage::Statistics => ("手势统计", "日度、月度与年度使用排行"),
        SettingsPage::Resources => ("资源占用", "Xmouse 当前进程"),
        SettingsPage::About => ("关于", "功能、使用与项目"),
    };
    set_control_text(state.controls.page_title, title);
    set_control_text(state.controls.page_subtitle, subtitle);
    unsafe {
        ShowWindow(
            state.controls.status,
            if page == SettingsPage::General {
                SW_SHOW
            } else {
                SW_HIDE
            },
        );
        InvalidateRect(state.controls.nav_general, ptr::null(), 1);
        InvalidateRect(state.controls.nav_history, ptr::null(), 1);
        InvalidateRect(state.controls.nav_gestures, ptr::null(), 1);
        InvalidateRect(state.controls.nav_applications, ptr::null(), 1);
        InvalidateRect(state.controls.nav_statistics, ptr::null(), 1);
        InvalidateRect(state.controls.nav_resources, ptr::null(), 1);
        InvalidateRect(state.controls.nav_about, ptr::null(), 1);
        ShowWindow(
            state.controls.save,
            if matches!(page, SettingsPage::About | SettingsPage::Statistics) {
                SW_HIDE
            } else {
                SW_SHOW
            },
        );
        InvalidateRect(state.main_hwnd, ptr::null(), 1);
        if page == SettingsPage::Resources {
            refresh_resource_usage(state);
            SetTimer(state.main_hwnd, RESOURCE_TIMER_ID, 1_000, None);
        } else {
            KillTimer(state.main_hwnd, RESOURCE_TIMER_ID);
        }
    }
    if page == SettingsPage::History {
        refresh_history_usage(state);
    }
    if page == SettingsPage::Applications {
        refresh_application_guard_ui(state);
    }
    if page == SettingsPage::Statistics {
        set_stats_period(state, state.stats_period);
    }
    if unsafe { IsWindowVisible(state.main_hwnd) } != 0 {
        repair_settings_focus(state);
    }
}

fn repair_settings_focus(state: &AppState) {
    let focus = unsafe { GetFocus() };
    if focus.is_null() || unsafe { IsWindowVisible(focus) } == 0 {
        let nav = match state.active_settings_page {
            SettingsPage::General => state.controls.nav_general,
            SettingsPage::History => state.controls.nav_history,
            SettingsPage::Gestures => state.controls.nav_gestures,
            SettingsPage::Applications => state.controls.nav_applications,
            SettingsPage::Statistics => state.controls.nav_statistics,
            SettingsPage::Resources => state.controls.nav_resources,
            SettingsPage::About => state.controls.nav_about,
        };
        unsafe {
            SetFocus(nav);
        }
    }
}

fn set_stats_period(state: &mut AppState, period: StatsPeriod) {
    state.stats_period = period;
    for (control, selected) in [
        (state.controls.stats_day, period == StatsPeriod::Day),
        (state.controls.stats_month, period == StatsPeriod::Month),
        (state.controls.stats_year, period == StatsPeriod::Year),
    ] {
        set_check(control, selected);
        redraw_control_without_erase(control);
    }
    match state.stats.snapshot(period) {
        Ok(snapshot) => state.stats_snapshot = snapshot,
        Err(error) => {
            logging::error("读取手势统计", &error);
            state.stats_snapshot = StatsSnapshot::default();
            post_toast(state.main_hwnd as isize, "读取手势统计失败");
        }
    }
    let recognized: u64 = state
        .stats_snapshot
        .ranking
        .iter()
        .map(|rank| rank.count)
        .sum();
    let incomplete = state.stats_snapshot.unrecognized
        + state.stats_snapshot.cancelled
        + state.stats_snapshot.too_short;
    for (control, label, count) in [
        (state.controls.stats_recognized, "已识别", recognized),
        (
            state.controls.stats_submitted,
            "已提交",
            state.stats_snapshot.submitted,
        ),
        (state.controls.stats_incomplete, "未完成绘制", incomplete),
    ] {
        set_control_text(control, &count.to_string());
        native::set_accessible_name(control, &format!("{label} {count} 次"));
    }
    set_control_text(
        state.controls.stats_details,
        &format!(
            "绘制 {} · 已确认 {} · 未确认 {} · 失败 {} · 禁用 {}",
            state.stats_snapshot.attempts,
            state.stats_snapshot.confirmed,
            state.stats_snapshot.unknown,
            state.stats_snapshot.failures,
            state.stats_snapshot.disabled
        ),
    );
    let selected =
        unsafe { SendMessageW(state.controls.stats_list, LB_GETCURSEL, 0, 0) }.max(0) as usize;
    unsafe {
        SendMessageW(state.controls.stats_list, LB_RESETCONTENT, 0, 0);
    }
    for (index, rank) in state.stats_snapshot.ranking.iter().enumerate() {
        let text = wide(&format!(
            "{}. {}：{} 次",
            index + 1,
            rank.gesture.short_label(),
            rank.count
        ));
        unsafe {
            SendMessageW(
                state.controls.stats_list,
                LB_ADDSTRING,
                0,
                text.as_ptr() as LPARAM,
            );
        }
    }
    if !state.stats_snapshot.ranking.is_empty() {
        unsafe {
            SendMessageW(
                state.controls.stats_list,
                LB_SETCURSEL,
                selected.min(state.stats_snapshot.ranking.len() - 1),
                0,
            );
        }
    }
    unsafe {
        InvalidateRect(state.main_hwnd, ptr::null(), 0);
    }
}

#[allow(clippy::too_many_arguments)]
fn load_config_into_controls(state: &mut AppState) {
    let config = state.config.read().expect("config poisoned").clone();
    state.dark_mode = config.dark_mode;
    set_check(state.controls.enabled, config.enabled);
    set_check(state.controls.dark_mode, config.dark_mode);
    set_check(state.controls.autostart, config.autostart);
    set_check(
        state.controls.disable_fullscreen_gestures,
        config.gesture_guard.disable_in_fullscreen_apps,
    );
    state.pending_gesture_guard = config.gesture_guard.clone();
    state.pending_close_rules = config.close_rules.clone();
    set_check(state.controls.capture, config.history.capture);
    set_check(state.controls.history_auto_paste, config.history.auto_paste);
    set_check(
        state.controls.encrypt_content,
        config.history.encrypt_content,
    );
    select_trigger(state, config.trigger);
    refresh_gesture_training_ui(state);
    refresh_status(state);
    refresh_history_usage(state);
    refresh_application_guard_ui(state);
}

fn refresh_status(state: &AppState) {
    let enabled = state.config.read().expect("config poisoned").enabled;
    set_control_text(
        state.controls.status,
        if enabled {
            "● 运行中"
        } else {
            "● 已暂停"
        },
    );
    unsafe {
        InvalidateRect(state.controls.status, ptr::null(), 1);
    }
}

fn external_application_name() -> Option<String> {
    let hwnd = hook::last_external_foreground() as HWND;
    if hwnd.is_null() || unsafe { IsWindow(hwnd) } == 0 {
        return None;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let root = if root.is_null() { hwnd } else { root };
    let mut process_id = 0;
    unsafe {
        GetWindowThreadProcessId(root, &mut process_id);
    }
    process_name(process_id)
}

fn refresh_application_guard_ui(state: &AppState) {
    let target = external_application_name()
        .map(|name| format!("最近活跃应用：{name}"))
        .unwrap_or_else(|| "最近活跃应用：未获取".to_owned());
    set_control_text(state.controls.gesture_guard_target, &target);

    let exclusions = &state.pending_gesture_guard.excluded_processes;
    let summary = if exclusions.is_empty() {
        "未禁用任何应用".to_owned()
    } else {
        let visible = exclusions
            .iter()
            .take(6)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("、");
        if exclusions.len() > 6 {
            format!("已禁用 {} 个：{} 等", exclusions.len(), visible)
        } else {
            format!("已禁用 {} 个：{}", exclusions.len(), visible)
        }
    };
    set_control_text(state.controls.gesture_guard_summary, &summary);
    unsafe {
        EnableWindow(
            GetDlgItem(state.main_hwnd, IDC_GUARD_REMOVE_APP),
            (!exclusions.is_empty()) as i32,
        );
    }
    if let Some(process) = external_application_name() {
        let policy = window_rules::resolve(&process, &state.pending_close_rules);
        let custom = state
            .pending_close_rules
            .iter()
            .any(|rule| rule.process.eq_ignore_ascii_case(&process));
        set_control_text(
            state.controls.close_rule,
            &format!(
                "L 关闭 · {process}：{}{} ▾",
                if custom { "" } else { "自动 · " },
                policy.label()
            ),
        );
        unsafe {
            EnableWindow(state.controls.close_rule, 1);
        }
    } else {
        set_control_text(
            state.controls.close_rule,
            "先切换到目标应用，再设置 L 关闭规则",
        );
        unsafe {
            EnableWindow(state.controls.close_rule, 0);
        }
    }
}

fn show_close_rule_menu(state: &mut AppState) {
    let Some(process) = external_application_name() else {
        return;
    };
    let selected = state
        .pending_close_rules
        .iter()
        .find(|rule| rule.process.eq_ignore_ascii_case(&process))
        .map(|rule| rule.method);
    let options = [
        ("自动兼容（恢复默认）", None),
        ("发送 Ctrl+W", Some(CloseMethod::CtrlW)),
        ("关闭当前窗口", Some(CloseMethod::Window)),
    ];
    let items = options
        .iter()
        .map(|(label, method)| widgets::PopupMenuItemData::new(label, *method == selected))
        .collect::<Vec<_>>();
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return;
    }
    let brush = if state.dark_mode {
        unsafe { CreateSolidBrush(palette(true).card) }
    } else {
        ptr::null_mut()
    };
    for (index, item) in items.iter().enumerate() {
        if state.dark_mode {
            append_owner_draw_menu_item(menu, index + 1, item);
        } else {
            append_menu(
                menu,
                MF_STRING
                    | if options[index].1 == selected {
                        MF_CHECKED
                    } else {
                        0
                    },
                index + 1,
                options[index].0,
            );
        }
    }
    if state.dark_mode {
        let info = MENUINFO {
            cbSize: mem::size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            hbrBack: brush,
            ..Default::default()
        };
        unsafe {
            SetMenuInfo(menu, &info);
        }
        DARK_HISTORY_MENU_FONT.store(state.font_body, Ordering::Release);
        DARK_HISTORY_MENU_ACTIVE.store(true, Ordering::Release);
    }
    let mut rect = RECT::default();
    unsafe {
        GetWindowRect(state.controls.close_rule, &mut rect);
    }
    let command = unsafe {
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON,
            rect.left,
            rect.bottom,
            0,
            state.main_hwnd,
            ptr::null(),
        )
    } as usize;
    DARK_HISTORY_MENU_ACTIVE.store(false, Ordering::Release);
    DARK_HISTORY_MENU_FONT.store(ptr::null_mut(), Ordering::Release);
    unsafe {
        DestroyMenu(menu);
        if !brush.is_null() {
            DeleteObject(brush);
        }
    }
    if let Some((_, method)) = command.checked_sub(1).and_then(|index| options.get(index)) {
        match window_rules::set_override(&mut state.pending_close_rules, &process, *method) {
            Ok(()) => {
                refresh_application_guard_ui(state);
                post_toast(state.main_hwnd as isize, "关闭规则已修改，保存后生效");
            }
            Err(error) => post_toast(state.main_hwnd as isize, &format!("{error:#}")),
        }
    }
}

fn add_current_application_guard(state: &mut AppState) {
    let Some(process) = external_application_name() else {
        post_toast(
            state.main_hwnd as isize,
            "未获取目标应用，请先切换到目标窗口再打开设置",
        );
        return;
    };
    if !state.pending_gesture_guard.add_excluded_process(&process) {
        post_toast(state.main_hwnd as isize, "该应用已在禁用名单中");
        return;
    }
    refresh_application_guard_ui(state);
    post_toast(
        state.main_hwnd as isize,
        &format!("已加入 {process}，保存后生效"),
    );
}

fn show_application_guard_menu(state: &mut AppState) {
    if state.pending_gesture_guard.excluded_processes.is_empty() {
        post_toast(state.main_hwnd as isize, "禁用名单为空");
        return;
    }
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return;
    }
    let dark_mode = state.dark_mode;
    let dark_menu_items: Vec<Box<widgets::PopupMenuItemData>> = if dark_mode {
        state
            .pending_gesture_guard
            .excluded_processes
            .iter()
            .map(|process| {
                Box::new(widgets::PopupMenuItemData::new(
                    &format!("移除 {process}"),
                    false,
                ))
            })
            .collect()
    } else {
        Vec::new()
    };
    let menu_background = if dark_mode {
        let brush = unsafe { CreateSolidBrush(palette(true).card) };
        let info = MENUINFO {
            cbSize: mem::size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            hbrBack: brush,
            ..Default::default()
        };
        unsafe {
            SetMenuInfo(menu, &info);
        }
        brush
    } else {
        ptr::null_mut()
    };
    for (index, process) in state
        .pending_gesture_guard
        .excluded_processes
        .iter()
        .enumerate()
    {
        if dark_mode {
            append_owner_draw_menu_item(
                menu,
                IDM_GESTURE_EXCLUSION_BASE + index,
                &dark_menu_items[index],
            );
        } else {
            append_menu(
                menu,
                MF_STRING,
                IDM_GESTURE_EXCLUSION_BASE + index,
                &format!("移除 {process}"),
            );
        }
    }
    let mut button_rect = RECT::default();
    let remove_button = unsafe { GetDlgItem(state.main_hwnd, IDC_GUARD_REMOVE_APP) };
    unsafe {
        GetWindowRect(remove_button, &mut button_rect);
        SetForegroundWindow(state.main_hwnd);
    }
    if dark_mode {
        DARK_HISTORY_MENU_FONT.store(state.font_body, Ordering::Release);
        DARK_HISTORY_MENU_ACTIVE.store(true, Ordering::Release);
    }
    let command = unsafe {
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON,
            button_rect.left,
            button_rect.bottom + 4,
            0,
            state.main_hwnd,
            ptr::null(),
        )
    } as usize;
    DARK_HISTORY_MENU_ACTIVE.store(false, Ordering::Release);
    DARK_HISTORY_MENU_FONT.store(ptr::null_mut(), Ordering::Release);
    unsafe {
        DestroyMenu(menu);
        if !menu_background.is_null() {
            DeleteObject(menu_background);
        }
    }
    if command < IDM_GESTURE_EXCLUSION_BASE {
        return;
    }
    let index = command - IDM_GESTURE_EXCLUSION_BASE;
    if let Some(process) = state.pending_gesture_guard.remove_excluded_process(index) {
        refresh_application_guard_ui(state);
        post_toast(
            state.main_hwnd as isize,
            &format!("已移除 {process}，保存后生效"),
        );
    }
}

fn toggle_check(control: HWND) {
    if control.is_null() {
        return;
    }
    set_check(control, !is_checked(control));
    unsafe {
        InvalidateRect(control, ptr::null(), 1);
    }
}

fn select_trigger(state: &AppState, trigger: TriggerButton) {
    for (control, button) in [
        (state.controls.trigger_right, TriggerButton::Right),
        (state.controls.trigger_x1, TriggerButton::X1),
        (state.controls.trigger_x2, TriggerButton::X2),
    ] {
        set_check(control, button == trigger);
        unsafe {
            InvalidateRect(control, ptr::null(), 1);
        }
    }
}

fn gesture_control(state: &AppState, gesture: GestureId) -> HWND {
    match gesture {
        GestureId::Up => state.controls.gesture.up,
        GestureId::LetterL => state.controls.gesture.letter_l,
        GestureId::LetterS => state.controls.gesture.letter_s,
        GestureId::LetterC => state.controls.gesture.letter_c,
        GestureId::LetterV => state.controls.gesture.letter_v,
        GestureId::Left => state.controls.gesture.left,
        GestureId::Right => state.controls.gesture.right,
        GestureId::Seven => state.controls.gesture.seven,
        GestureId::Circle => state.controls.gesture.circle,
    }
}

fn select_gesture_training_id(state: &mut AppState, gesture: GestureId) {
    state.gesture_training_id = gesture;
    state.gesture_training_points.clear();
    refresh_gesture_training_ui(state);
    unsafe {
        InvalidateRect(state.main_hwnd, &gesture_editor::CANVAS_RECT, 0);
    }
}

fn refresh_gesture_training_ui(state: &AppState) {
    for gesture in GestureId::ALL {
        let control = gesture_control(state, gesture);
        set_check(control, gesture == state.gesture_training_id);
        if !control.is_null() {
            unsafe {
                InvalidateRect(control, ptr::null(), 1);
            }
        }
    }
    let count = state
        .config
        .read()
        .expect("config poisoned")
        .custom_gestures
        .iter()
        .filter(|sample| sample.gesture == state.gesture_training_id)
        .count();
    let action = state
        .config
        .read()
        .expect("config poisoned")
        .action_for(state.gesture_training_id);
    set_control_text(
        state.controls.gesture.status,
        &format!(
            "已选择 {} · 已学习 {count}/3 份样本",
            state.gesture_training_id.short_label()
        ),
    );
    set_control_text(
        state.controls.gesture.binding,
        &format!("执行：{}  ▾", action.label()),
    );
    unsafe {
        EnableWindow(state.controls.gesture.clear, i32::from(count > 0));
        InvalidateRect(state.controls.gesture.binding, ptr::null(), 1);
    }
}

fn show_gesture_action_menu(state: &mut AppState) {
    let selected_gesture = state.gesture_training_id;
    let selected_action = state
        .config
        .read()
        .expect("config poisoned")
        .action_for(selected_gesture);
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return;
    }
    append_action_menu_item(menu, ActionKind::Disabled, selected_action);
    unsafe {
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    }
    append_action_category(
        menu,
        "剪贴板与搜索",
        &[
            ActionKind::SearchSelection,
            ActionKind::CopySelection,
            ActionKind::OpenHistory,
            ActionKind::Paste,
        ],
        selected_action,
    );
    append_action_category(
        menu,
        "窗口",
        &[
            ActionKind::ToggleTopmost,
            ActionKind::CloseTab,
            ActionKind::MinimizeWindow,
            ActionKind::MaximizeRestore,
        ],
        selected_action,
    );
    append_action_category(
        menu,
        "浏览器",
        &[ActionKind::BrowserBack, ActionKind::BrowserForward],
        selected_action,
    );
    append_action_category(
        menu,
        "桌面",
        &[
            ActionKind::SwitchDesktopLeft,
            ActionKind::SwitchDesktopRight,
            ActionKind::ShowDesktop,
            ActionKind::TaskView,
            ActionKind::TaskManager,
            ActionKind::ScreenSnip,
        ],
        selected_action,
    );
    append_action_category(
        menu,
        "媒体与音量",
        &[
            ActionKind::VolumeMute,
            ActionKind::VolumeDown,
            ActionKind::VolumeUp,
            ActionKind::MediaPlayPause,
        ],
        selected_action,
    );
    let mut button_rect = RECT::default();
    unsafe {
        GetWindowRect(state.controls.gesture.binding, &mut button_rect);
        SetForegroundWindow(state.main_hwnd);
    }
    let command = unsafe {
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON,
            button_rect.left,
            button_rect.bottom + 4,
            0,
            state.main_hwnd,
            ptr::null(),
        )
    } as usize;
    unsafe {
        DestroyMenu(menu);
    }
    let Some(index) = command.checked_sub(IDM_GESTURE_ACTION_BASE) else {
        return;
    };
    let Some(action) = ActionKind::ALL.get(index).copied() else {
        return;
    };
    if action == selected_action {
        return;
    }
    let mut next = state.config.read().expect("config poisoned").clone();
    next.set_action(selected_gesture, action);
    if let Err(error) = save_gesture_config(state, next) {
        logging::error("保存手势动作映射", &error);
        post_toast(state.main_hwnd as isize, &format!("保存失败：{error:#}"));
        return;
    }
    refresh_gesture_training_ui(state);
    post_toast(
        state.main_hwnd as isize,
        &format!(
            "{} 已改为{}",
            selected_gesture.short_label(),
            action.label()
        ),
    );
}

fn append_action_category(
    parent: HMENU,
    label: &str,
    actions: &[ActionKind],
    selected: ActionKind,
) {
    let submenu = unsafe { CreatePopupMenu() };
    if submenu.is_null() {
        return;
    }
    for &action in actions {
        append_action_menu_item(submenu, action, selected);
    }
    let label = wide(label);
    unsafe {
        AppendMenuW(parent, MF_POPUP, submenu as usize, label.as_ptr());
    }
}

fn append_action_menu_item(menu: HMENU, action: ActionKind, selected: ActionKind) {
    let Some(index) = ActionKind::ALL
        .iter()
        .position(|candidate| *candidate == action)
    else {
        return;
    };
    append_menu(
        menu,
        MF_STRING | if action == selected { MF_CHECKED } else { 0 },
        IDM_GESTURE_ACTION_BASE + index,
        action.label(),
    );
}

fn append_gesture_training_point(state: &mut AppState, x: i32, y: i32) {
    if state.gesture_training_points.len() >= 512 {
        return;
    }
    let x = x.clamp(
        gesture_editor::CANVAS_RECT.left + 2,
        gesture_editor::CANVAS_RECT.right - 2,
    );
    let y = y.clamp(
        gesture_editor::CANVAS_RECT.top + 2,
        gesture_editor::CANVAS_RECT.bottom - 2,
    );
    let next = GesturePoint::new(x as f32, y as f32);
    let should_add = state
        .gesture_training_points
        .last()
        .map(|previous| {
            let dx = previous.x - next.x;
            let dy = previous.y - next.y;
            dx * dx + dy * dy >= 2.25
        })
        .unwrap_or(true);
    if should_add {
        state.gesture_training_points.push(next);
    }
}

fn finish_gesture_training(state: &mut AppState) {
    let length: f32 = state
        .gesture_training_points
        .windows(2)
        .map(|pair| {
            let dx = pair[1].x - pair[0].x;
            let dy = pair[1].y - pair[0].y;
            (dx * dx + dy * dy).sqrt()
        })
        .sum();
    if length < 60.0 {
        state.gesture_training_points.clear();
        set_control_text(state.controls.gesture.status, "轨迹太短，请重新绘制");
        post_toast(state.main_hwnd as isize, "轨迹太短，未保存");
        return;
    }
    let Some(sample) =
        UserGestureTemplate::from_stroke(state.gesture_training_id, &state.gesture_training_points)
    else {
        state.gesture_training_points.clear();
        set_control_text(state.controls.gesture.status, "轨迹无效，请重新绘制");
        return;
    };

    let mut next = state.config.read().expect("config poisoned").clone();
    while next
        .custom_gestures
        .iter()
        .filter(|stored| stored.gesture == sample.gesture)
        .count()
        >= 3
    {
        if let Some(index) = next
            .custom_gestures
            .iter()
            .position(|stored| stored.gesture == sample.gesture)
        {
            next.custom_gestures.remove(index);
        }
    }
    next.custom_gestures.push(sample);
    if let Err(error) = save_gesture_config(state, next) {
        logging::error("保存个性化手势", &error);
        post_toast(
            state.main_hwnd as isize,
            &format!("手势保存失败：{error:#}"),
        );
        return;
    }
    refresh_gesture_training_ui(state);
    post_toast(
        state.main_hwnd as isize,
        &format!("已学习 {}", state.gesture_training_id.short_label()),
    );
}

fn clear_current_gesture_samples(state: &mut AppState) {
    let gesture = state.gesture_training_id;
    let count = state
        .config
        .read()
        .expect("config poisoned")
        .custom_gestures
        .iter()
        .filter(|sample| sample.gesture == gesture)
        .count();
    if count == 0 {
        post_toast(state.main_hwnd as isize, "当前动作还没有个性化样本");
        return;
    }
    let prompt = wide(&format!(
        "确定清除 {} 的 {count} 份个性化样本吗？\n清除后仍会使用内置模板。",
        gesture.short_label()
    ));
    let title = wide("清除个性化手势");
    let answer = unsafe {
        MessageBoxW(
            state.main_hwnd,
            prompt.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONQUESTION,
        )
    };
    if answer != IDYES {
        return;
    }
    let mut next = state.config.read().expect("config poisoned").clone();
    next.custom_gestures
        .retain(|sample| sample.gesture != gesture);
    if let Err(error) = save_gesture_config(state, next) {
        logging::error("清除个性化手势", &error);
        post_toast(state.main_hwnd as isize, &format!("清除失败：{error:#}"));
        return;
    }
    state.gesture_training_points.clear();
    refresh_gesture_training_ui(state);
    unsafe {
        InvalidateRect(state.main_hwnd, &gesture_editor::CANVAS_RECT, 0);
    }
    post_toast(state.main_hwnd as isize, "已恢复使用内置模板");
}

fn save_gesture_config(state: &mut AppState, next: AppConfig) -> Result<()> {
    config::save(&state.config_path, &next)?;
    state
        .gesture_recognizer
        .set_user_templates(&next.custom_gestures);
    *state.config.write().expect("config poisoned") = next;
    Ok(())
}

fn refresh_resource_usage(state: &mut AppState) {
    state.usage = state.usage_sampler.sample();
    set_control_text(
        state.controls.resource_cpu,
        &format!("{:.3}%", state.usage.cpu_percent),
    );
    set_control_text(
        state.controls.resource_private,
        &format!("{:.2} MiB", state.usage.private_bytes as f64 / 1_048_576.0),
    );
    set_control_text(
        state.controls.resource_working_set,
        &format!(
            "{:.2} MiB",
            state.usage.working_set_bytes as f64 / 1_048_576.0
        ),
    );
    set_control_text(
        state.controls.resource_details,
        &format!(
            "PID {}    句柄 {}    运行 {}",
            std::process::id(),
            state.usage.handle_count,
            format_uptime(state.usage.uptime)
        ),
    );
}

fn refresh_theme_resources(state: &mut AppState) {
    let colors = palette(state.dark_mode);
    unsafe {
        DeleteObject(state.brush_page);
        DeleteObject(state.brush_card);
        DeleteObject(state.brush_sidebar);
    }
    state.brush_page = unsafe { CreateSolidBrush(colors.page) };
    state.brush_card = unsafe { CreateSolidBrush(colors.card) };
    state.brush_sidebar = unsafe { CreateSolidBrush(colors.sidebar) };
    apply_window_theme(state.main_hwnd, state.dark_mode);
    apply_window_theme(state.history_hwnd, state.dark_mode);
    apply_child_theme(state.history_search, state.dark_mode);
    apply_child_theme(state.history_list, state.dark_mode);
    apply_child_theme(state.controls.stats_list, state.dark_mode);
    unsafe {
        InvalidateRect(state.main_hwnd, ptr::null(), 1);
        InvalidateRect(state.history_hwnd, ptr::null(), 1);
        InvalidateRect(state.preview_hwnd, ptr::null(), 1);
    }
    for control in state
        .controls
        .general_page
        .iter()
        .chain(state.controls.history_page.iter())
        .chain(state.controls.gestures_page.iter())
        .chain(state.controls.applications_page.iter())
        .chain(state.controls.statistics_page.iter())
        .chain(state.controls.resources_page.iter())
        .chain(state.controls.about_page.iter())
        .copied()
        .chain([
            state.controls.page_title,
            state.controls.page_subtitle,
            state.controls.status,
            state.controls.nav_general,
            state.controls.nav_history,
            state.controls.nav_gestures,
            state.controls.nav_applications,
            state.controls.nav_statistics,
            state.controls.nav_resources,
            state.controls.nav_about,
            state.controls.save,
            state.history_search,
            state.history_list,
            state.history_usage,
            state.history_filter_all,
            state.history_filter_text,
            state.history_filter_image,
            state.history_filter_source,
        ])
    {
        if !control.is_null() {
            unsafe {
                InvalidateRect(control, ptr::null(), 1);
            }
        }
    }
}

fn read_config_from_controls(state: &AppState) -> Result<AppConfig> {
    let current = state.config.read().expect("config poisoned").clone();
    let trigger = if is_checked(state.controls.trigger_x1) {
        TriggerButton::X1
    } else if is_checked(state.controls.trigger_x2) {
        TriggerButton::X2
    } else {
        TriggerButton::Right
    };
    let config = AppConfig {
        schema_version: current.schema_version,
        enabled: is_checked(state.controls.enabled),
        dark_mode: is_checked(state.controls.dark_mode),
        trigger,
        activation_delay_ms: current.activation_delay_ms,
        activation_distance_dip: current.activation_distance_dip,
        minimum_stroke_length_dip: current.minimum_stroke_length_dip,
        recognition_threshold: current.recognition_threshold,
        show_trail: current.show_trail,
        search_url_template: current.search_url_template.clone(),
        autostart: is_checked(state.controls.autostart),
        custom_gestures: current.custom_gestures.clone(),
        gesture_bindings: current.gesture_bindings.clone(),
        gesture_guard: crate::config::GestureGuardConfig {
            disable_in_fullscreen_apps: is_checked(state.controls.disable_fullscreen_gestures),
            excluded_processes: state.pending_gesture_guard.excluded_processes.clone(),
        },
        close_rules: state.pending_close_rules.clone(),
        history: crate::config::HistoryConfig {
            capture: is_checked(state.controls.capture),
            auto_paste: is_checked(state.controls.history_auto_paste),
            encrypt_content: is_checked(state.controls.encrypt_content),
            ..current.history
        },
    };
    config.validate()?;
    Ok(config)
}

fn show_history(state: &mut AppState, origin: isize) {
    state.history_origin = origin;
    clear_history_hover(state);
    if window_text(state.history_search).is_empty() {
        rebuild_history(state, "");
    } else {
        // WM_SETTEXT on a single-line EDIT sends EN_CHANGE synchronously.
        set_control_text(state.history_search, "");
    }
    refresh_history_usage(state);
    let mut cursor = POINT::default();
    unsafe {
        GetCursorPos(&mut cursor);
    }
    let monitor = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetMonitorInfoW(monitor, &mut info);
    }
    let width = 620;
    let height = 570;
    let x = cursor
        .x
        .min(info.rcWork.right - width)
        .max(info.rcWork.left);
    let y = cursor
        .y
        .min(info.rcWork.bottom - height)
        .max(info.rcWork.top);
    unsafe {
        SetWindowPos(
            state.history_hwnd,
            HWND_TOPMOST,
            x,
            y,
            width,
            height,
            SWP_SHOWWINDOW,
        );
        ShowWindow(state.history_hwnd, SW_SHOW);
        SetForegroundWindow(state.history_hwnd);
        SetFocus(state.history_search);
    }
}

fn hide_history(state: &mut AppState) {
    dismiss_history(state);
    let origin = state.history_origin as HWND;
    if !origin.is_null() {
        unsafe {
            SetForegroundWindow(origin);
        }
    }
}

fn dismiss_history(state: &mut AppState) {
    clear_history_hover(state);
    reset_history_rows(state);
    unsafe {
        ShowWindow(state.history_hwnd, SW_HIDE);
    }
}

fn is_owned_window(mut window: HWND, owner: HWND) -> bool {
    while !window.is_null() {
        window = unsafe { GetWindow(window, GW_OWNER) };
        if window == owner {
            return true;
        }
    }
    false
}

fn rebuild_history(state: &mut AppState, query: &str) {
    rebuild_history_with_selection(state, query, None);
}

fn rebuild_history_with_selection(state: &mut AppState, query: &str, selected_id: Option<i64>) {
    clear_history_hover(state);
    reset_history_rows(state);
    if let Some(loader) = &state.history_loader {
        loader.search(
            query,
            state.history_kind_filter,
            state.history_source_filter.clone(),
            selected_id,
        );
    }
}

fn reset_history_rows(state: &mut AppState) {
    if let Some(loader) = &state.history_loader {
        loader.invalidate();
    }
    state.history_items.clear();
    unsafe {
        SendMessageW(state.history_list, LB_RESETCONTENT, 0, 0);
    }
    refresh_pin_button(state);
}

fn apply_history_update(state: &mut AppState, update: HistoryUpdate) {
    match update {
        HistoryUpdate::Usage(stats) => show_history_usage(state, stats),
        HistoryUpdate::Thumbnail { index, id, image } => {
            if let Some(view) = state.history_items.get_mut(index)
                && view.item.id == id
            {
                view.thumbnail = image;
                unsafe {
                    InvalidateRect(state.history_list, ptr::null(), 0);
                }
            }
        }
        HistoryUpdate::Rows(Ok(items), selected_id) => {
            state.history_items = items;
            for view in &state.history_items {
                let text = wide(&view.item.display_text());
                unsafe {
                    SendMessageW(state.history_list, LB_ADDSTRING, 0, text.as_ptr() as LPARAM);
                }
            }
            if !state.history_items.is_empty() {
                let selected_index = selected_id
                    .and_then(|id| {
                        state
                            .history_items
                            .iter()
                            .position(|view| view.item.id == id)
                    })
                    .unwrap_or(0);
                unsafe {
                    SendMessageW(state.history_list, LB_SETCURSEL, selected_index, 0);
                }
            }
            refresh_pin_button(state);
        }
        HistoryUpdate::Rows(Err(error), _) => post_toast(
            state.main_hwnd as isize,
            &format!("读取历史失败：{error:#}"),
        ),
    }
}

fn set_history_kind_filter(state: &mut AppState, filter: Option<ClipKind>) {
    if state.history_kind_filter == filter {
        return;
    }
    state.history_kind_filter = filter;
    refresh_history_filter_controls(state);
    let query = window_text(state.history_search);
    rebuild_history(state, &query);
}

fn refresh_history_filter_controls(state: &AppState) {
    for (control, selected) in [
        (
            state.history_filter_all,
            state.history_kind_filter.is_none(),
        ),
        (
            state.history_filter_text,
            state.history_kind_filter == Some(ClipKind::Text),
        ),
        (
            state.history_filter_image,
            state.history_kind_filter == Some(ClipKind::Image),
        ),
    ] {
        set_check(control, selected);
        redraw_control_without_erase(control);
    }
    let source_label = state
        .history_source_filter
        .as_deref()
        .map(|source| format!("应用：{source}  ▾"))
        .unwrap_or_else(|| "所有应用  ▾".to_owned());
    set_control_text(state.history_filter_source, &source_label);
    redraw_control_without_erase(state.history_filter_source);
}

fn show_history_source_menu(state: &mut AppState) {
    let sources = match state.storage.sources() {
        Ok(sources) => sources,
        Err(error) => {
            post_toast(
                state.main_hwnd as isize,
                &format!("读取来源应用失败：{error:#}"),
            );
            return;
        }
    };
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return;
    }
    let dark_mode = state.dark_mode;
    let dark_menu_items: Vec<Box<widgets::PopupMenuItemData>> = if dark_mode {
        std::iter::once("所有应用")
            .chain(sources.iter().map(String::as_str))
            .map(|source| {
                Box::new(widgets::PopupMenuItemData::new(
                    source,
                    if source == "所有应用" {
                        state.history_source_filter.is_none()
                    } else {
                        state
                            .history_source_filter
                            .as_deref()
                            .is_some_and(|selected| selected.eq_ignore_ascii_case(source))
                    },
                ))
            })
            .collect()
    } else {
        Vec::new()
    };
    let menu_background = if dark_mode {
        let brush = unsafe { CreateSolidBrush(palette(true).card) };
        let info = MENUINFO {
            cbSize: mem::size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            hbrBack: brush,
            ..Default::default()
        };
        unsafe {
            SetMenuInfo(menu, &info);
        }
        brush
    } else {
        ptr::null_mut()
    };
    if dark_mode {
        append_owner_draw_menu_item(menu, IDM_HISTORY_SOURCE_BASE, &dark_menu_items[0]);
    } else {
        append_menu(
            menu,
            MF_STRING
                | if state.history_source_filter.is_none() {
                    MF_CHECKED
                } else {
                    0
                },
            IDM_HISTORY_SOURCE_BASE,
            "所有应用",
        );
    }
    if !sources.is_empty() {
        unsafe {
            AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        }
    }
    for (index, source) in sources.iter().enumerate() {
        let checked = state
            .history_source_filter
            .as_deref()
            .is_some_and(|selected| selected.eq_ignore_ascii_case(source));
        if dark_mode {
            append_owner_draw_menu_item(
                menu,
                IDM_HISTORY_SOURCE_BASE + index + 1,
                &dark_menu_items[index + 1],
            );
        } else {
            append_menu(
                menu,
                MF_STRING | if checked { MF_CHECKED } else { 0 },
                IDM_HISTORY_SOURCE_BASE + index + 1,
                source,
            );
        }
    }
    let mut button_rect = RECT::default();
    unsafe {
        GetWindowRect(state.history_filter_source, &mut button_rect);
        SetForegroundWindow(state.history_hwnd);
    }
    if dark_mode {
        DARK_HISTORY_MENU_FONT.store(state.font_body, Ordering::Release);
        DARK_HISTORY_MENU_ACTIVE.store(true, Ordering::Release);
    }
    let command = unsafe {
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON,
            button_rect.left,
            button_rect.bottom + 4,
            0,
            state.history_hwnd,
            ptr::null(),
        )
    } as usize;
    DARK_HISTORY_MENU_ACTIVE.store(false, Ordering::Release);
    DARK_HISTORY_MENU_FONT.store(ptr::null_mut(), Ordering::Release);
    unsafe {
        DestroyMenu(menu);
        if !menu_background.is_null() {
            DeleteObject(menu_background);
        }
    }
    if command == 0 {
        return;
    }
    state.history_source_filter = if command == IDM_HISTORY_SOURCE_BASE {
        None
    } else {
        sources
            .get(command.saturating_sub(IDM_HISTORY_SOURCE_BASE + 1))
            .cloned()
    };
    refresh_history_filter_controls(state);
    let query = window_text(state.history_search);
    rebuild_history(state, &query);
}

fn update_history_hover(state: &mut AppState, position: LPARAM) {
    let result =
        unsafe { SendMessageW(state.history_list, LB_ITEMFROMPOINT, 0, position) } as usize;
    let hovered_id = if hiword(result) == 0 {
        state
            .history_items
            .get(loword(result) as usize)
            .filter(|view| view.item.kind == ClipKind::Image)
            .map(|view| view.item.id)
    } else {
        None
    };
    if hovered_id == state.history_hovered_id {
        return;
    }
    state.history_hovered_id = hovered_id;
    state.preview_image = None;
    unsafe {
        ShowWindow(state.preview_hwnd, SW_HIDE);
    }
    if let Some(item_id) = hovered_id {
        let _ = state.preview_sender.send(item_id);
    }
}

fn clear_history_hover(state: &mut AppState) {
    state.history_hovered_id = None;
    state.preview_image = None;
    state.history_tracking_leave = false;
    unsafe {
        ShowWindow(state.preview_hwnd, SW_HIDE);
    }
}

fn show_history_preview(state: &mut AppState) {
    let Some(preview) = state.preview_image.as_ref() else {
        unsafe {
            ShowWindow(state.preview_hwnd, SW_HIDE);
        }
        return;
    };
    if state.history_hovered_id != Some(preview.item_id) {
        return;
    }
    let (width, height) = preview.window_size();
    let mut history_rect = RECT::default();
    let mut cursor = POINT::default();
    unsafe {
        GetWindowRect(state.history_hwnd, &mut history_rect);
        GetCursorPos(&mut cursor);
    }
    let monitor = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
    let mut monitor_info = MONITORINFO {
        cbSize: mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetMonitorInfoW(monitor, &mut monitor_info);
    }
    let right_x = history_rect.right + 12;
    let x = if right_x + width <= monitor_info.rcWork.right {
        right_x
    } else {
        (history_rect.left - width - 12).max(monitor_info.rcWork.left)
    };
    let y = (cursor.y - height / 2)
        .max(monitor_info.rcWork.top)
        .min(monitor_info.rcWork.bottom - height);
    let region = unsafe { CreateRoundRectRgn(0, 0, width + 1, height + 1, 18, 18) };
    unsafe {
        SetWindowRgn(state.preview_hwnd, region, 0);
        SetWindowPos(
            state.preview_hwnd,
            HWND_TOPMOST,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        InvalidateRect(state.preview_hwnd, ptr::null(), 1);
        ShowWindow(state.preview_hwnd, SW_SHOWNOACTIVATE);
    }
}

fn selected_history_index(state: &AppState) -> Option<usize> {
    let index = unsafe { SendMessageW(state.history_list, LB_GETCURSEL, 0, 0) };
    (index >= 0 && (index as usize) < state.history_items.len()).then_some(index as usize)
}

fn copy_selected_history(state: &mut AppState) {
    let Some(index) = selected_history_index(state) else {
        return;
    };
    let id = state.history_items[index].item.id;
    match state
        .storage
        .payload(id)
        .and_then(|payload| state.clipboard.set_payload(&payload))
        .and_then(|_| state.storage.touch(id))
    {
        Ok(()) => {
            let auto_paste = state
                .config
                .read()
                .expect("config poisoned")
                .history
                .auto_paste;
            if auto_paste && let Some(target) = history_paste_target(state) {
                dismiss_history(state);
                match paste_into_target(target) {
                    Ok(()) => post_toast(state.main_hwnd as isize, "已复制并发送 Ctrl+V"),
                    Err(error) => post_toast(
                        state.main_hwnd as isize,
                        &format!("内容已复制，自动粘贴失败：{error:#}"),
                    ),
                }
            } else {
                hide_history(state);
                post_toast(state.main_hwnd as isize, "已复制历史内容");
            }
        }
        Err(error) => post_toast(
            state.main_hwnd as isize,
            &format!("复制历史失败：{error:#}"),
        ),
    }
}

fn history_paste_target(state: &AppState) -> Option<isize> {
    let origin = state.history_origin as HWND;
    if origin.is_null() || unsafe { IsWindow(origin) } == 0 {
        return None;
    }
    let root = unsafe { GetAncestor(origin, GA_ROOT) };
    let root = if root.is_null() { origin } else { root };
    (root != state.main_hwnd && root != state.history_hwnd).then_some(root as isize)
}

fn toggle_selected_history_pin(state: &mut AppState) {
    let Some(index) = selected_history_index(state) else {
        return;
    };
    let item = &state.history_items[index].item;
    let id = item.id;
    let pinned = !item.pinned;
    match state.storage.set_pinned(id, pinned) {
        Ok(()) => {
            let query = window_text(state.history_search);
            rebuild_history_with_selection(state, &query, Some(id));
            refresh_history_usage(state);
            post_toast(
                state.main_hwnd as isize,
                if pinned {
                    "已置顶"
                } else {
                    "已取消置顶"
                },
            );
        }
        Err(error) => post_toast(
            state.main_hwnd as isize,
            &format!("更新置顶状态失败：{error:#}"),
        ),
    }
}

fn refresh_pin_button(state: &AppState) {
    let selected = selected_history_index(state);
    let pinned = selected
        .and_then(|index| state.history_items.get(index))
        .is_some_and(|view| view.item.pinned);
    set_control_text(state.history_pin, if pinned { "取消置顶" } else { "置顶" });
    let has_selection = selected.is_some();
    unsafe {
        EnableWindow(state.history_pin, has_selection as i32);
        EnableWindow(state.history_copy, has_selection as i32);
        EnableWindow(state.history_delete, has_selection as i32);
        InvalidateRect(state.history_pin, ptr::null(), 1);
    }
}

fn delete_selected_history(state: &mut AppState) {
    let Some(index) = selected_history_index(state) else {
        return;
    };
    let item = &state.history_items[index].item;
    if item.pinned {
        let text = wide("置顶记录受保护，请先取消置顶再删除。");
        let title = wide("Xmouse");
        unsafe {
            MessageBoxW(
                history_dialog_owner(state),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
        return;
    }
    let id = item.id;
    let text = wide("确定删除这条剪贴板记录吗？");
    let title = wide("Xmouse");
    if unsafe {
        MessageBoxW(
            history_dialog_owner(state),
            text.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONQUESTION,
        )
    } != IDYES
    {
        return;
    }
    match state.storage.remove(id) {
        Ok(()) => {
            let query = window_text(state.history_search);
            rebuild_history(state, &query);
            refresh_history_usage(state);
        }
        Err(error) => post_toast(
            state.main_hwnd as isize,
            &format!("删除历史失败：{error:#}"),
        ),
    }
}

fn confirm_clear_history(state: &mut AppState) {
    let pinned_count = state
        .storage
        .stats()
        .map(|stats| stats.pinned_count)
        .unwrap_or(0);
    if pinned_count > 0 {
        let text = wide(&format!(
            "历史中有 {pinned_count} 条置顶记录，请先取消置顶再清空。"
        ));
        let title = wide("Xmouse");
        unsafe {
            MessageBoxW(
                history_dialog_owner(state),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
        return;
    }
    let text = wide("确定删除全部剪贴板历史吗？此操作无法撤销。");
    let title = wide("Xmouse");
    let answer = unsafe {
        MessageBoxW(
            history_dialog_owner(state),
            text.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONQUESTION,
        )
    };
    if answer == IDYES {
        match state.storage.clear() {
            Ok(()) => {
                reset_history_rows(state);
                refresh_history_usage(state);
                post_toast(state.main_hwnd as isize, "剪贴板历史已清空");
            }
            Err(error) => post_toast(state.main_hwnd as isize, &format!("清空失败：{error:#}")),
        }
    }
}

fn history_dialog_owner(state: &AppState) -> HWND {
    if unsafe { IsWindowVisible(state.history_hwnd) } != 0 {
        state.history_hwnd
    } else {
        state.main_hwnd
    }
}

fn refresh_history_usage(state: &AppState) {
    if let Some(loader) = &state.history_loader {
        loader.usage();
    }
}

fn show_history_usage(state: &AppState, stats: crate::storage::StorageStats) {
    if !state.history_clear.is_null() {
        unsafe {
            EnableWindow(state.history_clear, (stats.item_count > 0) as i32);
        }
    }
    let bytes = if stats.disk_bytes > 0 {
        stats.disk_bytes
    } else {
        stats.content_bytes
    };
    let text = if stats.pinned_count > 0 {
        format!(
            "{} 条 · {} 置顶 · {}",
            stats.item_count,
            stats.pinned_count,
            format_bytes(bytes)
        )
    } else {
        format!("{} 条 · {}", stats.item_count, format_bytes(bytes))
    };
    set_control_text(state.controls.history_usage, &text);
    set_control_text(state.history_usage, &text);
}

fn open_data_directory(state: &AppState) {
    let Ok(path) = config::app_data_dir() else {
        post_toast(state.main_hwnd as isize, "无法定位数据目录");
        return;
    };
    let verb = wide("open");
    let path = wide(&path.to_string_lossy());
    let result = unsafe {
        ShellExecuteW(
            state.main_hwnd,
            verb.as_ptr(),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            1,
        )
    };
    if result as isize <= 32 {
        post_toast(state.main_hwnd as isize, "打开数据目录失败");
    }
}

fn open_github_profile(state: &AppState) {
    let verb = wide("open");
    let url = wide("https://github.com/cirrusli");
    let result = unsafe {
        ShellExecuteW(
            state.main_hwnd,
            verb.as_ptr(),
            url.as_ptr(),
            ptr::null(),
            ptr::null(),
            1,
        )
    };
    if result as isize <= 32 {
        post_toast(state.main_hwnd as isize, "无法打开 GitHub");
    }
}

fn paint_main_window(hwnd: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    let mut client = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut client);
    }
    let Some(state) = state_mut() else {
        unsafe {
            EndPaint(hwnd, &paint);
        }
        return;
    };
    let colors = palette(state.dark_mode);
    unsafe {
        FillRect(hdc, &client, state.brush_sidebar);
    }
    let content = RECT {
        left: 190,
        top: 0,
        right: client.right,
        bottom: client.bottom,
    };
    unsafe {
        FillRect(hdc, &content, state.brush_page);
    }
    let separator = unsafe { CreatePen(PS_SOLID, 1, colors.border) };
    let old_separator = unsafe { SelectObject(hdc, separator) };
    unsafe {
        MoveToEx(hdc, 189, 0, ptr::null_mut());
        LineTo(hdc, 189, client.bottom);
        MoveToEx(hdc, 190, 82, ptr::null_mut());
        LineTo(hdc, client.right, 82);
    }
    unsafe {
        SelectObject(hdc, old_separator);
        DeleteObject(separator);
    }
    let cards: &[(i32, i32, i32, i32, i32)] = match state.active_settings_page {
        SettingsPage::General => &[
            (214, 100, 858, 246, 18),
            (214, 262, 858, 372, 18),
            (214, 394, 858, 616, 18),
        ],
        SettingsPage::History => &[(214, 100, 858, 246, 18), (214, 260, 858, 426, 18)],
        SettingsPage::Gestures => &[(214, 100, 858, 270, 18), (214, 278, 858, 632, 18)],
        SettingsPage::Applications => &[(214, 100, 858, 246, 18), (214, 270, 858, 590, 18)],
        SettingsPage::Statistics => &[
            (214, 100, 858, 174, 18),
            (214, 184, 858, 278, 18),
            (214, 296, 858, 630, 18),
        ],
        SettingsPage::Resources => &[
            (214, 104, 522, 244, 18),
            (536, 104, 858, 244, 18),
            (214, 266, 522, 406, 18),
            (536, 266, 858, 406, 18),
            (214, 436, 858, 558, 18),
        ],
        SettingsPage::About => &[
            (214, 100, 858, 258, 18),
            (214, 274, 858, 458, 18),
            (214, 476, 858, 632, 18),
        ],
    };
    for &(left, top, right, bottom, radius) in cards {
        widgets::rounded_panel(hdc, left, top, right, bottom, radius, colors);
    }

    if state.active_settings_page == SettingsPage::Gestures {
        let sample_count = state
            .config
            .read()
            .expect("config poisoned")
            .custom_gestures
            .iter()
            .filter(|sample| sample.gesture == state.gesture_training_id)
            .count();
        gesture_editor::draw(
            hdc,
            colors,
            state.font_body,
            state.gesture_training_id,
            sample_count,
            &state.gesture_training_points,
            state.gesture_training_drawing,
        );
    }

    settings::draw_sidebar_identity(
        hdc,
        colors,
        SettingsFonts {
            body: state.font_body,
            section: state.font_section,
            title: state.font_title,
        },
    );
    unsafe {
        EndPaint(hwnd, &paint);
    }
}

fn paint_history_window(hwnd: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    let mut client = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut client);
    }
    let dark = state_mut().map(|state| state.dark_mode).unwrap_or(false);
    let colors = palette(dark);
    let page = unsafe { CreateSolidBrush(colors.page) };
    unsafe {
        FillRect(hdc, &client, page);
        DeleteObject(page);
    }
    widgets::rounded_panel(hdc, 16, 88, 604, 144, 18, colors);
    widgets::rounded_panel(hdc, 23, 97, 597, 138, 30, colors);
    widgets::rounded_panel(hdc, 16, 142, 604, 484, 18, colors);
    widgets::rounded_panel(hdc, 23, 149, 597, 477, 24, colors);
    unsafe {
        EndPaint(hwnd, &paint);
    }
}

fn draw_button(draw: &DRAWITEMSTRUCT) {
    let Some(state) = state_mut() else {
        return;
    };
    let id = draw.CtlID as i32;
    let colors = palette(state.dark_mode);
    let enabled = state.config.read().expect("config poisoned").enabled;
    let nav_active = matches!(
        (id, state.active_settings_page),
        (IDC_NAV_GENERAL, SettingsPage::General)
            | (IDC_NAV_HISTORY, SettingsPage::History)
            | (IDC_NAV_GESTURES, SettingsPage::Gestures)
            | (IDC_NAV_APPLICATIONS, SettingsPage::Applications)
            | (IDC_NAV_STATISTICS, SettingsPage::Statistics)
            | (IDC_NAV_RESOURCES, SettingsPage::Resources)
            | (IDC_NAV_ABOUT, SettingsPage::About)
    );
    let role = if id == IDC_STATUS {
        ButtonRole::Status { enabled }
    } else if matches!(
        id,
        IDC_NAV_GENERAL
            | IDC_NAV_HISTORY
            | IDC_NAV_GESTURES
            | IDC_NAV_APPLICATIONS
            | IDC_NAV_STATISTICS
            | IDC_NAV_RESOURCES
            | IDC_NAV_ABOUT
    ) {
        ButtonRole::Navigation { active: nav_active }
    } else if matches!(id, IDC_SAVE | IDC_HISTORY_COPY | IDC_GUARD_ADD_APP) {
        ButtonRole::Primary
    } else if matches!(
        id,
        IDC_CLEAR_HISTORY | IDC_HISTORY_DELETE | IDC_HISTORY_CLEAR | IDC_GESTURE_CLEAR
    ) {
        ButtonRole::Danger
    } else {
        ButtonRole::Secondary
    };
    let corner_color = if matches!(
        id,
        IDC_NAV_GENERAL
            | IDC_NAV_HISTORY
            | IDC_NAV_GESTURES
            | IDC_NAV_APPLICATIONS
            | IDC_NAV_STATISTICS
            | IDC_NAV_RESOURCES
            | IDC_NAV_ABOUT
    ) {
        colors.sidebar
    } else if matches!(
        id,
        IDC_SAVE
            | IDC_STATUS
            | IDC_HISTORY_PIN
            | IDC_HISTORY_COPY
            | IDC_HISTORY_DELETE
            | IDC_HISTORY_CLEAR
    ) {
        colors.page
    } else {
        colors.card
    };
    widgets::draw_button(draw, colors, state.font_body, role, corner_color);
}

fn draw_toggle(draw: &DRAWITEMSTRUCT) {
    let Some(state) = state_mut() else {
        return;
    };
    widgets::draw_toggle(
        draw,
        palette(state.dark_mode),
        state.font_body,
        is_checked(draw.hwndItem),
    );
}

fn draw_choice(draw: &DRAWITEMSTRUCT) {
    let Some(state) = state_mut() else {
        return;
    };
    widgets::draw_choice(
        draw,
        palette(state.dark_mode),
        state.font_body,
        is_checked(draw.hwndItem),
    );
}

fn draw_history_item(draw: &DRAWITEMSTRUCT) {
    if draw.itemID == u32::MAX {
        return;
    }
    let Some(state) = state_mut() else {
        return;
    };
    let index = draw.itemID as usize;
    let Some(view) = state.history_items.get_mut(index) else {
        return;
    };
    if view.item.kind == ClipKind::Image
        && !view.thumbnail_requested
        && let Some(loader) = &state.history_loader
    {
        view.thumbnail_requested = true;
        loader.thumbnail(index, view.item.id);
    }
    draw_history_row(draw, view, palette(state.dark_mode), state.font_body);
}

fn refresh_gesture_preview(state: &mut AppState) {
    if state.overlay_points.len() < 6 {
        return;
    }
    let now = Instant::now();
    if state
        .last_gesture_preview_at
        .is_some_and(|previous| now.duration_since(previous) < Duration::from_millis(70))
    {
        return;
    }
    let path_length: f32 = state
        .overlay_points
        .windows(2)
        .map(|pair| {
            let dx = (pair[1].x - pair[0].x) as f32;
            let dy = (pair[1].y - pair[0].y) as f32;
            (dx * dx + dy * dy).sqrt()
        })
        .sum();
    if path_length < 24.0 {
        return;
    }
    let points: Vec<GesturePoint> = state
        .overlay_points
        .iter()
        .map(|point| GesturePoint::new(point.x as f32, point.y as f32))
        .collect();
    let threshold = state
        .config
        .read()
        .expect("config poisoned")
        .recognition_threshold;
    state.gesture_preview = state.gesture_recognizer.recognize(&points, threshold);
    state.last_gesture_preview_at = Some(now);
}

fn show_overlay(state: &mut AppState) {
    if !state.config.read().expect("config poisoned").show_trail {
        return;
    }
    let x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    unsafe {
        // A hidden layered window can retain its last compositor surface. Keep it fully
        // transparent while making it visible and repainting the new stroke, then reveal it
        // only after DWM has consumed the cleared surface.
        SetLayeredWindowAttributes(
            state.overlay_hwnd,
            rgb(0, 0, 0),
            0,
            LWA_COLORKEY | LWA_ALPHA,
        );
        SetWindowPos(
            state.overlay_hwnd,
            HWND_TOPMOST,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        InvalidateRect(state.overlay_hwnd, ptr::null(), 1);
        UpdateWindow(state.overlay_hwnd);
        DwmFlush();
        SetLayeredWindowAttributes(
            state.overlay_hwnd,
            rgb(0, 0, 0),
            255,
            LWA_COLORKEY | LWA_ALPHA,
        );
    }
}

fn hide_overlay(state: &mut AppState) {
    unsafe {
        KillTimer(state.main_hwnd, OVERLAY_WATCHDOG_TIMER_ID);
    }
    state.overlay_session_id = 0;
    state.overlay_watchdog = None;
    let was_visible = unsafe { IsWindowVisible(state.overlay_hwnd) } != 0;
    unsafe {
        SetLayeredWindowAttributes(
            state.overlay_hwnd,
            rgb(0, 0, 0),
            0,
            LWA_COLORKEY | LWA_ALPHA,
        );
    }
    state.overlay_points.clear();
    state.gesture_preview = None;
    state.last_gesture_preview_at = None;
    unsafe {
        InvalidateRect(state.overlay_hwnd, ptr::null(), 1);
        if was_visible {
            UpdateWindow(state.overlay_hwnd);
            DwmFlush();
        }
        ShowWindow(state.overlay_hwnd, SW_HIDE);
    }
}

fn show_toast(state: &mut AppState) {
    let mut cursor = POINT::default();
    unsafe {
        GetCursorPos(&mut cursor);
    }
    let monitor = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetMonitorInfoW(monitor, &mut info);
    }
    let width = 360;
    let height = 52;
    let x = info.rcWork.left + (info.rcWork.right - info.rcWork.left - width) / 2;
    let y = info.rcWork.bottom - height - 28;
    unsafe {
        InvalidateRect(state.toast_hwnd, ptr::null(), 0);
        SetWindowPos(
            state.toast_hwnd,
            HWND_TOPMOST,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        ShowWindow(state.toast_hwnd, SW_SHOWNOACTIVATE);
        SetTimer(state.toast_hwnd, 1, 1_300, None);
    }
}

fn add_tray_icon(state: &mut AppState) {
    if state.tray_added {
        return;
    }
    let mut data = tray_data(state.main_hwnd);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_APP_TRAY;
    let instance = unsafe { GetModuleHandleW(ptr::null()) } as HINSTANCE;
    data.hIcon = load_app_icon(instance);
    copy_wide_fixed(&mut data.szTip, "Xmouse");
    if unsafe { Shell_NotifyIconW(NIM_ADD, &data) } != 0 {
        state.tray_added = true;
        state.tray_retry_count = 0;
        unsafe { KillTimer(state.main_hwnd, TRAY_RETRY_TIMER_ID) };
        logging::info("托盘图标", "注册成功");
    } else if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) } != 0 {
        // TaskbarCreated is also broadcast on some DPI changes, when the
        // existing icon may still be registered rather than missing.
        state.tray_added = true;
        state.tray_retry_count = 0;
        unsafe { KillTimer(state.main_hwnd, TRAY_RETRY_TIMER_ID) };
        logging::info("托盘图标", "图标已存在，更新成功");
    } else {
        state.tray_retry_count = state.tray_retry_count.saturating_add(1);
        if state.tray_retry_count == 1 || state.tray_retry_count == TRAY_RETRY_LIMIT {
            logging::error(
                "托盘图标",
                format!(
                    "注册失败，第 {} 次，Windows 错误 {}",
                    state.tray_retry_count,
                    unsafe { GetLastError() }
                ),
            );
        }
        if state.tray_retry_count < TRAY_RETRY_LIMIT
            && unsafe {
                SetTimer(
                    state.main_hwnd,
                    TRAY_RETRY_TIMER_ID,
                    TRAY_RETRY_DELAY_MS,
                    None,
                )
            } == 0
        {
            logging::error("托盘图标", "创建重试计时器失败");
        }
    }
}

fn remove_tray_icon(state: &mut AppState) {
    unsafe { KillTimer(state.main_hwnd, TRAY_RETRY_TIMER_ID) };
    if state.tray_added {
        let data = tray_data(state.main_hwnd);
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &data);
        }
        state.tray_added = false;
    }
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        ..Default::default()
    }
}

fn show_tray_menu(state: &mut AppState) {
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return;
    }
    append_menu(menu, MF_STRING, IDM_HISTORY, "剪贴板历史");
    append_menu(menu, MF_STRING, IDM_SETTINGS, "设置");
    let paused = !state.config.read().expect("config poisoned").enabled;
    append_menu(
        menu,
        MF_STRING | if paused { MF_CHECKED } else { 0 },
        IDM_PAUSE,
        "暂停手势",
    );
    unsafe {
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    }
    append_menu(menu, MF_STRING, IDM_EXIT, "退出 Xmouse");
    let mut point = POINT::default();
    let origin = unsafe { GetForegroundWindow() };
    unsafe {
        GetCursorPos(&mut point);
        SetForegroundWindow(state.main_hwnd);
    }
    let command = unsafe {
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
            point.x,
            point.y,
            0,
            state.main_hwnd,
            ptr::null(),
        )
    };
    if command as usize == IDM_HISTORY {
        show_history(state, origin as isize);
    } else if command != 0 {
        unsafe {
            SendMessageW(state.main_hwnd, WM_COMMAND, command as WPARAM, 0);
        }
    }
    unsafe {
        DestroyMenu(menu);
    }
}

fn append_menu(menu: HMENU, flags: u32, id: usize, text: &str) {
    let text = wide(text);
    unsafe {
        AppendMenuW(menu, flags, id, text.as_ptr());
    }
}

fn append_owner_draw_menu_item(menu: HMENU, id: usize, item: &widgets::PopupMenuItemData) {
    let appended = unsafe { AppendMenuW(menu, MF_STRING, id, item.text_ptr()) };
    if appended == 0 {
        return;
    }
    let info = MENUITEMINFOW {
        cbSize: mem::size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_FTYPE | MIIM_DATA,
        fType: MFT_OWNERDRAW,
        dwItemData: item as *const widgets::PopupMenuItemData as usize,
        ..Default::default()
    };
    unsafe {
        SetMenuItemInfoW(menu, id as u32, 0, &info);
    }
}

fn redraw_control_without_erase(control: HWND) {
    if control.is_null() {
        return;
    }
    unsafe {
        InvalidateRect(control, ptr::null(), 0);
        UpdateWindow(control);
    }
}

fn window_text(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let length = unsafe { GetWindowTextLengthW(hwnd) };
    let mut buffer = vec![0u16; length.max(0) as usize + 1];
    let written = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..written.max(0) as usize])
}

fn set_control_text(hwnd: HWND, value: &str) {
    if hwnd.is_null() {
        return;
    }
    let value = wide(value);
    unsafe {
        SetWindowTextW(hwnd, value.as_ptr());
    }
}

fn set_check(hwnd: HWND, checked: bool) {
    native::set_checked(hwnd, checked);
}

fn is_checked(hwnd: HWND) -> bool {
    native::is_checked(hwnd)
}

fn copy_wide_fixed<const N: usize>(destination: &mut [u16; N], value: &str) {
    destination.fill(0);
    for (target, source) in destination
        .iter_mut()
        .zip(value.encode_utf16().take(N.saturating_sub(1)))
    {
        *target = source;
    }
}

fn loword(value: usize) -> u16 {
    (value & 0xffff) as u16
}

fn hiword(value: usize) -> u16 {
    ((value >> 16) & 0xffff) as u16
}

fn client_point(value: LPARAM) -> (i32, i32) {
    let packed = value as u32;
    (
        (packed as u16 as i16) as i32,
        ((packed >> 16) as u16 as i16) as i32,
    )
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
