use crate::{
    action::ActionKind,
    clipboard::{ClipboardService, process_name},
    config::AppConfig,
    gesture::{Recognizer, UserGestureTemplate},
    hook::{HookCommand, WM_APP_SHOW_HISTORY, WM_APP_STATS_UPDATED, WM_APP_TOAST},
    logging,
    stats::{GestureEvent, GestureStats, Outcome},
};
use anyhow::{Context, Result, bail};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use std::{
    ptr,
    sync::{Arc, RwLock, mpsc::Receiver},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    System::{
        Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        Ole::OleInitialize,
    },
    UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationTextPattern, UIA_TextPatternId,
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    System::DataExchange::GetClipboardSequenceNumber,
    UI::{
        Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
            KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, SendInput, VK_BROWSER_BACK,
            VK_BROWSER_FORWARD, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_LWIN,
            VK_MEDIA_PLAY_PAUSE, VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP, VK_VOLUME_DOWN, VK_VOLUME_MUTE,
            VK_VOLUME_UP,
        },
        Shell::ShellExecuteW,
        WindowsAndMessaging::{
            GA_ROOT, GA_ROOTOWNER, GWL_EXSTYLE, GetAncestor, GetForegroundWindow,
            GetWindowLongPtrW, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic,
            IsWindow, IsWindowVisible, IsZoomed, PostMessageW, SW_MAXIMIZE, SW_MINIMIZE,
            SW_RESTORE, SW_SHOWNORMAL, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SetForegroundWindow, SetWindowPos, ShowWindow, WM_CLOSE, WS_EX_TOPMOST,
        },
    },
};

pub fn run_worker(
    receiver: Receiver<HookCommand>,
    config: Arc<RwLock<AppConfig>>,
    clipboard: ClipboardService,
    stats: GestureStats,
    ui_hwnd: isize,
) {
    thread::Builder::new()
        .name("xmouse-actions".to_owned())
        .spawn(move || {
            unsafe {
                if let Err(error) = OleInitialize(None) {
                    logging::error("初始化 OLE", format!("{error:#}"));
                }
            }
            let mut recognizer = Recognizer::new();
            let mut loaded_user_templates: Vec<UserGestureTemplate> = Vec::new();
            while let Ok(command) = receiver.recv() {
                match command {
                    HookCommand::TooShort { sample_count } => {
                        record_gesture(
                            &stats,
                            ui_hwnd,
                            GestureEvent {
                                gesture: None,
                                action: None,
                                outcome: Outcome::TooShort,
                                score: None,
                                sample_count,
                            },
                        );
                    }
                    HookCommand::Cancelled { sample_count } => {
                        record_gesture(
                            &stats,
                            ui_hwnd,
                            GestureEvent {
                                gesture: None,
                                action: None,
                                outcome: Outcome::Cancelled,
                                score: None,
                                sample_count,
                            },
                        );
                    }
                    HookCommand::Recovered {
                        sample_count,
                        was_gesture,
                        reason,
                    } => {
                        logging::info("手势恢复", reason.label());
                        if was_gesture {
                            record_gesture(
                                &stats,
                                ui_hwnd,
                                GestureEvent {
                                    gesture: None,
                                    action: None,
                                    outcome: Outcome::Cancelled,
                                    score: None,
                                    sample_count,
                                },
                            );
                        }
                    }
                    HookCommand::Stroke(stroke) => {
                        let (threshold, user_templates) = {
                            let config = config.read().expect("config poisoned");
                            (config.recognition_threshold, config.custom_gestures.clone())
                        };
                        if user_templates != loaded_user_templates {
                            recognizer.set_user_templates(&user_templates);
                            loaded_user_templates = user_templates;
                        }
                        let Some(matched) = recognizer.recognize(&stroke.points, threshold) else {
                            record_gesture(
                                &stats,
                                ui_hwnd,
                                GestureEvent {
                                    gesture: None,
                                    action: None,
                                    outcome: Outcome::Unrecognized,
                                    score: None,
                                    sample_count: stroke.points.len(),
                                },
                            );
                            post_toast(ui_hwnd, "未识别手势");
                            continue;
                        };
                        let action = config
                            .read()
                            .expect("config poisoned")
                            .action_for(matched.gesture);
                        let backend = NativeActions {
                            config: &config,
                            clipboard: &clipboard,
                            ui_hwnd,
                        };
                        let result = execute_checked(
                            &backend,
                            action,
                            stroke.target_hwnd,
                            stroke.target_pid,
                        );
                        let outcome = match &result {
                            Ok(receipt) => {
                                if let Some(message) = receipt.toast {
                                    post_toast(ui_hwnd, message);
                                }
                                receipt.outcome
                            }
                            Err(_) => Outcome::Failed,
                        };
                        record_gesture(
                            &stats,
                            ui_hwnd,
                            GestureEvent {
                                gesture: Some(matched.gesture),
                                action: Some(action),
                                outcome,
                                score: Some(matched.score),
                                sample_count: stroke.points.len(),
                            },
                        );
                        if let Err(error) = result {
                            let detail = format!("{error:#}");
                            logging::error("执行手势", &detail);
                            post_toast(ui_hwnd, &format!("操作失败：{detail}"));
                        }
                    }
                }
            }
        })
        .expect("failed to spawn action worker");
}

fn record_gesture(stats: &GestureStats, ui_hwnd: isize, event: GestureEvent) {
    logging::info(
        "手势",
        format!(
            "轨迹={} 动作={} 结果={} 得分={} 采样点={}",
            event
                .gesture
                .map(|gesture| format!("{gesture:?}"))
                .unwrap_or_else(|| "none".to_owned()),
            event
                .action
                .map(|action| format!("{action:?}"))
                .unwrap_or_else(|| "none".to_owned()),
            event.outcome.key(),
            event
                .score
                .map(|score| format!("{score:.3}"))
                .unwrap_or_else(|| "-".to_owned()),
            event.sample_count,
        ),
    );
    match stats.record(event) {
        Ok(()) => unsafe {
            PostMessageW(ui_hwnd as HWND, WM_APP_STATS_UPDATED, 0, 0);
        },
        Err(error) => logging::error("手势统计", &error),
    }
}

struct NativeActions<'a> {
    config: &'a Arc<RwLock<AppConfig>>,
    clipboard: &'a ClipboardService,
    ui_hwnd: isize,
}

#[derive(Debug, PartialEq)]
struct Receipt {
    outcome: Outcome,
    toast: Option<&'static str>,
}

impl Receipt {
    fn submitted(message: &'static str) -> Self {
        Self {
            outcome: Outcome::Submitted,
            toast: Some(message),
        }
    }
}

// None means the observation isn't available (not a reason to retry the action).
fn observe(
    timeout_ms: u64,
    confirmed: &'static str,
    unknown: &'static str,
    mut check: impl FnMut() -> Option<bool>,
) -> Receipt {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        match check() {
            Some(true) => {
                return Receipt {
                    outcome: Outcome::Confirmed,
                    toast: Some(confirmed),
                };
            }
            Some(false) if Instant::now() < deadline => thread::sleep(Duration::from_millis(15)),
            _ => {
                return Receipt {
                    outcome: Outcome::Unknown,
                    toast: Some(unknown),
                };
            }
        }
    }
}

trait ActionBackend {
    fn current_pid(&self, window: isize) -> Option<u32>;
    fn submit(&self, action: ActionKind, window: isize) -> Result<Receipt>;
}

fn execute_checked(
    backend: &impl ActionBackend,
    action: ActionKind,
    target: isize,
    pid: u32,
) -> Result<Receipt> {
    if action == ActionKind::Disabled {
        return Ok(Receipt {
            outcome: Outcome::Disabled,
            toast: None,
        });
    }
    if pid == 0 || backend.current_pid(target) != Some(pid) {
        bail!("原目标窗口已关闭或已更换");
    }
    backend.submit(action, target)
}

impl ActionBackend for NativeActions<'_> {
    fn current_pid(&self, window: isize) -> Option<u32> {
        window_process_id(window as HWND)
    }

    fn submit(&self, action: ActionKind, window: isize) -> Result<Receipt> {
        let target = window as HWND;
        let message = match action {
            ActionKind::Disabled => unreachable!("disabled before submission"),
            ActionKind::ToggleTopmost => return toggle_topmost(target),
            ActionKind::CloseTab => return close_tab_or_compatible_window(target, self.config),
            ActionKind::CopySelection | ActionKind::Paste => {
                activate_target(target)?;
                if action == ActionKind::CopySelection {
                    send_ctrl_key(target, b'C' as u16)?;
                    "已发送 Ctrl+C"
                } else {
                    send_ctrl_key(target, b'V' as u16)?;
                    "已发送 Ctrl+V"
                }
            }
            ActionKind::SearchSelection => {
                activate_target(target)?;
                search_selection(target, self.config, self.clipboard)?;
                "已提交搜索请求"
            }
            ActionKind::OpenHistory | ActionKind::ScreenSnip => {
                if action == ActionKind::ScreenSnip {
                    send_screen_snip_shortcut()?;
                } else if unsafe {
                    PostMessageW(self.ui_hwnd as HWND, WM_APP_SHOW_HISTORY, 0, window)
                } == 0
                {
                    bail!("无法打开剪贴板历史");
                }
                return Ok(Receipt {
                    outcome: Outcome::Submitted,
                    toast: None,
                });
            }
            ActionKind::SwitchDesktopLeft => return switch_desktop(target, VK_LEFT),
            ActionKind::SwitchDesktopRight => return switch_desktop(target, VK_RIGHT),
            ActionKind::BrowserBack | ActionKind::BrowserForward => {
                activate_target(target)?;
                if action == ActionKind::BrowserBack {
                    send_key(VK_BROWSER_BACK)?;
                    "已发送后退键"
                } else {
                    send_key(VK_BROWSER_FORWARD)?;
                    "已发送前进键"
                }
            }
            ActionKind::MinimizeWindow => {
                return set_window_show_state(target, SW_MINIMIZE, "已最小化");
            }
            ActionKind::MaximizeRestore => {
                let command = if unsafe { IsZoomed(target) } != 0 {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                };
                return set_window_show_state(target, command, "已切换窗口大小");
            }
            ActionKind::ShowDesktop => {
                send_windows_key(b'D' as u16)?;
                "已发送 Win+D"
            }
            ActionKind::TaskView => {
                send_windows_key(VK_TAB)?;
                "已发送 Win+Tab"
            }
            ActionKind::TaskManager => {
                send_task_manager_shortcut()?;
                "已请求打开任务管理器"
            }
            ActionKind::VolumeMute => {
                send_key(VK_VOLUME_MUTE)?;
                "已发送静音键"
            }
            ActionKind::VolumeDown => {
                send_key(VK_VOLUME_DOWN)?;
                "已发送音量减小键"
            }
            ActionKind::VolumeUp => {
                send_key(VK_VOLUME_UP)?;
                "已发送音量增大键"
            }
            ActionKind::MediaPlayPause => {
                send_key(VK_MEDIA_PLAY_PAUSE)?;
                "已发送播放/暂停键"
            }
        };
        Ok(Receipt::submitted(message))
    }
}

// A window that stays on the same desktop but leaves the current one is
// positive evidence. Pinned windows and desktop boundaries are inconclusive.
fn switch_desktop(target: HWND, direction: u16) -> Result<Receipt> {
    use windows::Win32::{
        Foundation::HWND as ComWindow,
        System::Com::CLSCTX_ALL,
        UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager},
    };
    let hwnd = ComWindow(target);
    let pid = window_process_id(target);
    let before = unsafe {
        CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_ALL)
            .ok()
            .and_then(|manager| {
                if !manager
                    .IsWindowOnCurrentVirtualDesktop(hwnd)
                    .ok()?
                    .as_bool()
                {
                    return None;
                }
                let id = manager.GetWindowDesktopId(hwnd).ok()?;
                Some((manager, id))
            })
    };
    send_virtual_desktop_switch(direction)?;
    let message = if direction == VK_LEFT {
        "已请求切到左侧桌面，未确认"
    } else {
        "已请求切到右侧桌面，未确认"
    };
    Ok(observe(300, "已切换桌面", message, || {
        let (manager, id) = before.as_ref()?;
        if window_process_id(target)? != pid? {
            return None;
        }
        unsafe {
            let current = manager
                .IsWindowOnCurrentVirtualDesktop(hwnd)
                .ok()?
                .as_bool();
            desktop_changed(current, || {
                Some(manager.GetWindowDesktopId(hwnd).ok()? == *id)
            })
        }
    }))
}

fn desktop_changed(
    still_current: bool,
    same_desktop_id: impl FnOnce() -> Option<bool>,
) -> Option<bool> {
    if still_current {
        return Some(false);
    }
    // Moving the window itself (rather than switching desktops) is not proof.
    same_desktop_id()?.then_some(true)
}

fn topmost_state(target: HWND) -> Option<bool> {
    use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
    unsafe {
        SetLastError(0);
        let style = GetWindowLongPtrW(target, GWL_EXSTYLE) as u32;
        (style != 0 || GetLastError() == 0).then_some(style & WS_EX_TOPMOST != 0)
    }
}

fn toggle_topmost(target: HWND) -> Result<Receipt> {
    if target.is_null() || unsafe { IsWindow(target) } == 0 {
        bail!("目标窗口已经关闭");
    }
    let pid = window_process_id(target);
    let currently_topmost = topmost_state(target).context("无法读取窗口置顶状态")?;
    let insert_after = if currently_topmost {
        HWND_NOTOPMOST
    } else {
        HWND_TOPMOST
    };
    let success = unsafe {
        SetWindowPos(
            target,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        )
    };
    if success == 0 {
        bail!("无法修改窗口置顶状态");
    }
    Ok(observe(
        90,
        if currently_topmost {
            "已取消置顶"
        } else {
            "已置顶"
        },
        "已请求切换置顶，未确认",
        || {
            if window_process_id(target)? != pid? {
                return None;
            }
            Some(topmost_state(target)? != currently_topmost)
        },
    ))
}

fn activate_target(target: HWND) -> Result<()> {
    if target.is_null() || unsafe { IsWindow(target) } == 0 {
        bail!("目标窗口已经关闭");
    }
    let foreground = unsafe { GetForegroundWindow() };
    if windows_share_input_target(target, foreground) {
        return Ok(());
    }

    // SetForegroundWindow may report failure while a foreground transition is
    // already in flight. Verify the actual foreground window for a short,
    // bounded period instead of treating the return value as the final state.
    let activation_requested = unsafe { SetForegroundWindow(target) } != 0;
    let deadline = Instant::now() + Duration::from_millis(150);
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
        let foreground = unsafe { GetForegroundWindow() };
        if windows_share_input_target(target, foreground) {
            return Ok(());
        }
    }

    let target_process = window_process_id(target).unwrap_or_default();
    let foreground = unsafe { GetForegroundWindow() };
    let foreground_process = window_process_id(foreground).unwrap_or_default();
    if activation_requested {
        bail!("目标窗口未获得焦点（目标 PID {target_process}，前台 PID {foreground_process}）");
    }
    bail!("Windows 阻止了目标窗口激活（目标 PID {target_process}，前台 PID {foreground_process}）")
}

fn close_tab_or_compatible_window(
    target: HWND,
    config: &Arc<RwLock<AppConfig>>,
) -> Result<Receipt> {
    if target.is_null() || unsafe { IsWindow(target) } == 0 {
        bail!("目标窗口已经关闭");
    }
    let root = window_ancestor_or_self(target, GA_ROOT);
    let process = window_process_id(root)
        .and_then(process_name)
        .unwrap_or_default();
    let policy = crate::window_rules::resolve(
        &process,
        &config.read().expect("config poisoned").close_rules,
    );
    let close_target = match policy {
        crate::window_rules::ClosePolicy::CtrlW => {
            activate_target(target)?;
            send_ctrl_key(target, b'W' as u16)?;
            return Ok(Receipt::submitted("已发送 Ctrl+W"));
        }
        crate::window_rules::ClosePolicy::Window => root,
        crate::window_rules::ClosePolicy::OwnerWindow => {
            window_ancestor_or_self(root, GA_ROOTOWNER)
        }
    };
    let pid = window_process_id(close_target).context("目标窗口已经关闭")?;
    if unsafe { PostMessageW(close_target, WM_CLOSE, 0, 0) } == 0 {
        bail!("目标应用拒绝了关闭请求");
    }
    Ok(observe(
        240,
        "窗口已关闭或隐藏",
        "已请求关闭窗口，未确认",
        || {
            if unsafe { IsWindow(close_target) } == 0 {
                return Some(true);
            }
            if window_process_id(close_target)? != pid {
                return None;
            }
            Some(unsafe { IsWindowVisible(close_target) } == 0)
        },
    ))
}

fn windows_share_input_target(target: HWND, foreground: HWND) -> bool {
    if target.is_null() || foreground.is_null() {
        return false;
    }
    if target == foreground {
        return true;
    }

    let target_root = window_ancestor_or_self(target, GA_ROOT);
    let foreground_root = window_ancestor_or_self(foreground, GA_ROOT);
    if target_root == foreground_root {
        return true;
    }

    let target_owner = window_ancestor_or_self(target, GA_ROOTOWNER);
    let foreground_owner = window_ancestor_or_self(foreground, GA_ROOTOWNER);
    if target_owner == foreground_owner {
        return true;
    }

    matches!(
        (window_process_id(target_root), window_process_id(foreground_root)),
        (Some(target_process), Some(foreground_process)) if target_process == foreground_process
    )
}

fn window_ancestor_or_self(window: HWND, flag: u32) -> HWND {
    let ancestor = unsafe { GetAncestor(window, flag) };
    if ancestor.is_null() { window } else { ancestor }
}

fn window_process_id(window: HWND) -> Option<u32> {
    if window.is_null() {
        return None;
    }
    let mut process_id = 0;
    unsafe {
        GetWindowThreadProcessId(window, &mut process_id);
    }
    (process_id != 0).then_some(process_id)
}

fn send_ctrl_key(target: HWND, key: u16) -> Result<()> {
    let _sequence = crate::hook::INPUT_SEQUENCE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    // A replay may have changed focus while waiting for the input sequence.
    if unsafe { IsWindow(target) } == 0
        || !windows_share_input_target(target, unsafe { GetForegroundWindow() })
    {
        bail!("焦点已改变，取消快捷键");
    }
    let mut inputs = ctrl_key_inputs(key);
    let delays_ms = [8, 24, 8];
    for (index, input) in inputs.iter_mut().enumerate() {
        let sent = unsafe { SendInput(1, input, std::mem::size_of::<INPUT>() as i32) };
        if sent != 1 {
            best_effort_release_ctrl_chord(key);
            bail!("SendInput 被系统或目标程序拒绝");
        }
        if let Some(delay_ms) = delays_ms.get(index) {
            thread::sleep(Duration::from_millis(*delay_ms));
        }
    }
    Ok(())
}

fn ctrl_key_inputs(key: u16) -> [INPUT; 4] {
    [
        keyboard_input(VK_CONTROL, 0),
        keyboard_input(key, 0),
        keyboard_input(key, KEYEVENTF_KEYUP),
        keyboard_input(VK_CONTROL, KEYEVENTF_KEYUP),
    ]
}

fn best_effort_release_ctrl_chord(key: u16) {
    let mut releases = [
        keyboard_input(key, KEYEVENTF_KEYUP),
        keyboard_input(VK_CONTROL, KEYEVENTF_KEYUP),
    ];
    unsafe {
        SendInput(
            releases.len() as u32,
            releases.as_mut_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
    }
}

pub fn paste_into_target(target_hwnd: isize) -> Result<()> {
    activate_target(target_hwnd as HWND)?;
    send_ctrl_key(target_hwnd as HWND, b'V' as u16)
}

fn send_key(key: u16) -> Result<()> {
    let mut inputs = [keyboard_input(key, 0), keyboard_input(key, KEYEVENTF_KEYUP)];
    send_inputs(&mut inputs, "快捷键被系统拒绝")
}

fn send_windows_key(key: u16) -> Result<()> {
    let mut inputs = [
        keyboard_input(VK_LWIN, 0),
        keyboard_input(key, 0),
        keyboard_input(key, KEYEVENTF_KEYUP),
        keyboard_input(VK_LWIN, KEYEVENTF_KEYUP),
    ];
    send_inputs(&mut inputs, "Windows 快捷键被系统拒绝")
}

fn send_task_manager_shortcut() -> Result<()> {
    let mut inputs = [
        keyboard_input(VK_CONTROL, 0),
        keyboard_input(VK_SHIFT, 0),
        keyboard_input(VK_ESCAPE, 0),
        keyboard_input(VK_ESCAPE, KEYEVENTF_KEYUP),
        keyboard_input(VK_SHIFT, KEYEVENTF_KEYUP),
        keyboard_input(VK_CONTROL, KEYEVENTF_KEYUP),
    ];
    send_inputs(&mut inputs, "任务管理器快捷键被系统拒绝")
}

fn send_screen_snip_shortcut() -> Result<()> {
    let mut inputs = [
        keyboard_input(VK_LWIN, 0),
        keyboard_input(VK_SHIFT, 0),
        keyboard_input(b'S' as u16, 0),
        keyboard_input(b'S' as u16, KEYEVENTF_KEYUP),
        keyboard_input(VK_SHIFT, KEYEVENTF_KEYUP),
        keyboard_input(VK_LWIN, KEYEVENTF_KEYUP),
    ];
    // Do not show an Xmouse toast here: a topmost toast could be captured by the snipping layer.
    send_inputs(&mut inputs, "截图快捷键被系统拒绝")
}

fn set_window_show_state(target: HWND, command: i32, message: &'static str) -> Result<Receipt> {
    if target.is_null() || unsafe { IsWindow(target) } == 0 {
        bail!("目标窗口已经关闭");
    }
    unsafe {
        ShowWindow(target, command);
    }
    Ok(observe(
        90,
        message,
        "已请求调整窗口，未确认",
        || unsafe {
            if IsWindow(target) == 0 {
                return None;
            }
            Some(match command {
                SW_MINIMIZE => IsIconic(target) != 0,
                SW_MAXIMIZE => IsZoomed(target) != 0,
                _ => IsZoomed(target) == 0 && IsIconic(target) == 0,
            })
        },
    ))
}

fn send_inputs(inputs: &mut [INPUT], error_message: &str) -> Result<()> {
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_mut_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if sent != inputs.len() as u32 {
        bail!("{error_message}");
    }
    Ok(())
}

fn send_virtual_desktop_switch(direction: u16) -> Result<()> {
    let mut inputs = desktop_switch_inputs(direction);
    send_inputs(&mut inputs, "切换桌面的快捷键被系统拒绝")?;
    Ok(())
}

fn desktop_switch_inputs(direction: u16) -> [INPUT; 6] {
    [
        keyboard_input(VK_LWIN, 0),
        keyboard_input(VK_CONTROL, 0),
        keyboard_input(direction, 0),
        keyboard_input(direction, KEYEVENTF_KEYUP),
        keyboard_input(VK_CONTROL, KEYEVENTF_KEYUP),
        keyboard_input(VK_LWIN, KEYEVENTF_KEYUP),
    ]
}

fn keyboard_input(key: u16, flags: u32) -> INPUT {
    let mapped_scan = unsafe { MapVirtualKeyW(key as u32, MAPVK_VK_TO_VSC_EX) };
    let (virtual_key, scan_code, scan_flags) = if mapped_scan == 0 {
        (key, 0, 0)
    } else {
        // Some keyboard layouts map VK_LEFT/RIGHT to the shared numpad scan
        // codes (0x4B/0x4D) without an E0 prefix. The dedicated arrow keys
        // still require KEYEVENTF_EXTENDEDKEY for shell shortcuts.
        let extended =
            if mapped_scan & 0xFF00 != 0 || matches!(key, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) {
                KEYEVENTF_EXTENDEDKEY
            } else {
                0
            };
        (
            0,
            (mapped_scan & 0xFF) as u16,
            KEYEVENTF_SCANCODE | extended,
        )
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: virtual_key,
                wScan: scan_code,
                dwFlags: flags | scan_flags,
                time: 0,
                // Keyboard events never enter Xmouse's mouse-only hook. Leaving
                // extra info at zero makes the sequence match physical input
                // more closely for Flutter and other framework key handlers.
                dwExtraInfo: 0,
            },
        },
    }
}

fn search_selection(
    target: HWND,
    config: &Arc<RwLock<AppConfig>>,
    clipboard: &ClipboardService,
) -> Result<()> {
    let text = match selected_text_via_uia(target) {
        Ok(Some(text)) if !text.trim().is_empty() => Some(text),
        _ => selected_text_via_clipboard(target, clipboard)?.filter(|text| !text.trim().is_empty()),
    }
    .context("没有读取到选中文本")?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        bail!("没有选中文本");
    }
    let template = config
        .read()
        .expect("config poisoned")
        .search_url_template
        .clone();
    let encoded = utf8_percent_encode(trimmed, NON_ALPHANUMERIC).to_string();
    let url = template.replace("{query}", &encoded);
    let url_wide = wide(&url);
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            ptr::null(),
            url_wide.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result <= 32 {
        bail!("系统无法打开默认浏览器");
    }
    Ok(())
}

fn selected_text_via_uia(_target: HWND) -> Result<Option<String>> {
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                .context("创建 UI Automation 失败")?;
        let focused = automation.GetFocusedElement()?;
        let pattern: IUIAutomationTextPattern = focused.GetCurrentPatternAs(UIA_TextPatternId)?;
        let ranges = pattern.GetSelection()?;
        if ranges.Length()? <= 0 {
            return Ok(None);
        }
        let range = ranges.GetElement(0)?;
        let text = range.GetText(8_192)?.to_string();
        Ok((!text.trim().is_empty()).then_some(text))
    }
}

fn selected_text_via_clipboard(
    target: HWND,
    clipboard: &ClipboardService,
) -> Result<Option<String>> {
    let snapshot = clipboard.snapshot_current().context("保存当前剪贴板失败")?;
    if !windows_share_input_target(target, unsafe { GetForegroundWindow() }) {
        bail!("焦点已改变，取消临时复制");
    }
    let _suspension = clipboard.suspend_capture();
    let mut temporary_sequence = None;
    let capture_result = (|| {
        let before = snapshot.sequence;
        if unsafe { GetClipboardSequenceNumber() } != before {
            bail!("剪贴板已更新，取消临时复制");
        }
        send_ctrl_key(target, b'C' as u16)?;
        let deadline = Instant::now() + Duration::from_millis(1_500);
        while Instant::now() < deadline {
            let sequence = unsafe { GetClipboardSequenceNumber() };
            if sequence != before {
                let selected = clipboard.read_current_text(&mut temporary_sequence, |owner| {
                    windows_share_input_target(target, unsafe { GetForegroundWindow() })
                        && windows_share_input_target(target, owner)
                })?;
                if let Some(text) = selected.filter(|text| !text.trim().is_empty()) {
                    return Ok(Some(text));
                }
            }
            thread::sleep(Duration::from_millis(15));
        }
        Ok(None)
    })();
    if let Some(sequence) = temporary_sequence {
        clipboard
            .restore_snapshot(&snapshot, Some(sequence))
            .context("恢复原剪贴板失败")?;
    }
    capture_result
}

pub fn post_toast(ui_hwnd: isize, text: &str) {
    let boxed = Box::new(text.to_owned());
    let pointer = Box::into_raw(boxed);
    if unsafe { PostMessageW(ui_hwnd as HWND, WM_APP_TOAST, 0, pointer as LPARAM) } == 0 {
        unsafe {
            drop(Box::from_raw(pointer));
        }
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::{ActionBackend, ActionKind, Outcome, Receipt, execute_checked, observe};
    use super::{
        ctrl_key_inputs, desktop_switch_inputs, keyboard_input, windows_share_input_target,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, VK_LEFT, VK_LWIN, VK_RIGHT,
    };

    #[test]
    fn actions_are_not_retargeted_when_a_window_is_gone_or_reused() {
        struct Fake(std::cell::Cell<usize>);
        impl ActionBackend for Fake {
            fn current_pid(&self, window: isize) -> Option<u32> {
                (window == 42).then_some(7)
            }
            fn submit(&self, action: ActionKind, window: isize) -> anyhow::Result<Receipt> {
                assert_eq!((action, window), (ActionKind::CloseTab, 42));
                self.0.set(self.0.get() + 1);
                Ok(Receipt::submitted("已发送 Ctrl+W"))
            }
        }
        let backend = Fake(std::cell::Cell::new(0));
        for action in ActionKind::ALL {
            if action == ActionKind::Disabled {
                assert_eq!(
                    execute_checked(&backend, action, 42, 7).unwrap().outcome,
                    Outcome::Disabled
                );
            } else {
                assert!(execute_checked(&backend, action, 99, 7).is_err());
                assert!(execute_checked(&backend, action, 42, 8).is_err());
            }
        }
        assert_eq!(backend.0.get(), 0);
        let receipt = execute_checked(&backend, ActionKind::CloseTab, 42, 7).unwrap();
        assert_eq!(receipt.outcome, Outcome::Submitted);
        assert_eq!(
            backend.0.get(),
            1,
            "never follow Ctrl+W with a second close"
        );
    }

    #[test]
    fn desktop_boundary_pinned_and_moved_windows_are_not_confirmation() {
        for (current, same_id, expected) in [
            (true, true, Outcome::Unknown),
            (false, false, Outcome::Unknown),
            (false, true, Outcome::Confirmed),
        ] {
            assert_eq!(
                observe(0, "已切换", "未确认", || super::desktop_changed(
                    current,
                    || Some(same_id)
                ))
                .outcome,
                expected
            );
        }
        assert_eq!(
            observe(0, "已切换", "未确认", || None).toast,
            Some("未确认")
        );
    }

    #[test]
    fn asynchronous_close_requires_observed_hide_or_destruction() {
        let mut visible = [true, false].into_iter();
        let observed = observe(100, "已隐藏", "未确认", || visible.next().map(|v| !v));
        assert_eq!(observed.outcome, Outcome::Confirmed);
        assert_eq!(
            observe(0, "已隐藏", "未确认", || Some(false)).outcome,
            Outcome::Unknown
        );
    }

    #[test]
    fn keyboard_shortcuts_use_unmarked_hardware_scan_codes() {
        let letter = keyboard_input(b'W' as u16, 0);
        let letter = unsafe { letter.Anonymous.ki };
        assert_eq!(letter.wVk, 0);
        assert_ne!(letter.wScan, 0);
        assert_ne!(letter.dwFlags & KEYEVENTF_SCANCODE, 0);
        assert_eq!(letter.dwExtraInfo, 0);

        let windows_key = keyboard_input(VK_LWIN, KEYEVENTF_KEYUP);
        let windows_key = unsafe { windows_key.Anonymous.ki };
        assert_ne!(windows_key.dwFlags & KEYEVENTF_SCANCODE, 0);
        assert_ne!(windows_key.dwFlags & KEYEVENTF_EXTENDEDKEY, 0);
        assert_ne!(windows_key.dwFlags & KEYEVENTF_KEYUP, 0);
        assert_eq!(windows_key.dwExtraInfo, 0);
    }

    #[test]
    fn ctrl_chord_keeps_modifier_pressed_until_the_key_is_released() {
        let inputs = ctrl_key_inputs(b'W' as u16);
        let keys = inputs.map(|input| unsafe { input.Anonymous.ki });

        assert_eq!(keys[0].wScan, keys[3].wScan);
        assert_eq!(keys[1].wScan, keys[2].wScan);
        assert_ne!(keys[0].wScan, keys[1].wScan);
        assert_eq!(keys[0].dwFlags & KEYEVENTF_KEYUP, 0);
        assert_eq!(keys[1].dwFlags & KEYEVENTF_KEYUP, 0);
        assert_ne!(keys[2].dwFlags & KEYEVENTF_KEYUP, 0);
        assert_ne!(keys[3].dwFlags & KEYEVENTF_KEYUP, 0);
    }

    #[test]
    fn desktop_switch_uses_extended_arrows_with_modifiers_held() {
        for direction in [VK_LEFT, VK_RIGHT] {
            let keys = desktop_switch_inputs(direction).map(|input| unsafe { input.Anonymous.ki });
            assert_eq!(keys[0].wScan, keys[5].wScan);
            assert_eq!(keys[1].wScan, keys[4].wScan);
            assert_eq!(keys[2].wScan, keys[3].wScan);
            let expected_scan =
                unsafe { super::MapVirtualKeyW(direction as u32, super::MAPVK_VK_TO_VSC_EX) };
            assert_ne!(expected_scan, 0);
            assert_eq!(keys[2].wScan, (expected_scan & 0xFF) as u16);
            assert_ne!(keys[2].dwFlags & KEYEVENTF_SCANCODE, 0);
            assert_ne!(keys[2].dwFlags & KEYEVENTF_EXTENDEDKEY, 0);
            assert_ne!(keys[3].dwFlags & KEYEVENTF_EXTENDEDKEY, 0);
            assert_eq!(keys[2].dwFlags & KEYEVENTF_KEYUP, 0);
            assert_ne!(keys[3].dwFlags & KEYEVENTF_KEYUP, 0);
            assert_eq!(keys[0].dwFlags & KEYEVENTF_KEYUP, 0);
            assert_eq!(keys[1].dwFlags & KEYEVENTF_KEYUP, 0);
            assert_ne!(keys[4].dwFlags & KEYEVENTF_KEYUP, 0);
            assert_ne!(keys[5].dwFlags & KEYEVENTF_KEYUP, 0);
            assert_eq!(keys[0].dwExtraInfo, 0);
            assert_eq!(keys[1].dwExtraInfo, 0);
        }
    }

    #[test]
    fn null_windows_never_share_an_input_target() {
        assert!(!windows_share_input_target(
            std::ptr::null_mut(),
            std::ptr::null_mut()
        ));
    }
}
