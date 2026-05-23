use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use arboard::Clipboard;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use eframe::egui;
use rdev::{Button, Event, EventType, Key, grab};

use crate::hotkey::{Hotkey, Shortcuts};

const POLL_INTERVAL: Duration = Duration::from_millis(120);
const FAST_PROBE_DELAY: Duration = Duration::from_millis(30);
const FAST_PROBE_INTERVAL: Duration = Duration::from_millis(25);
const FAST_PROBE_READS: usize = 12;

#[derive(Debug)]
pub enum AppCommand {
    ClipboardChanged(String),
    ToggleWindow,
    EnterChildMode,
    ExitChildMode,
    HookError(String),
    ClipboardError(String),
}

#[derive(Debug, Clone, Copy)]
pub enum ClipboardCommand {
    ProbeSoon,
}

#[derive(Debug, Clone, Copy)]
pub enum HookCommand {
    UpdateShortcuts(Shortcuts),
    EnterChildModeFromUi,
    ExitChildModeFromUi,
}

pub type SharedRepaint = Arc<Mutex<Option<egui::Context>>>;

pub fn spawn_clipboard_thread(
    app_tx: Sender<AppCommand>,
    clipboard_rx: Receiver<ClipboardCommand>,
    repaint: SharedRepaint,
) {
    thread::spawn(move || {
        let mut last_text = String::new();

        loop {
            match Clipboard::new() {
                Ok(mut clipboard) => loop {
                    match clipboard_rx.recv_timeout(POLL_INTERVAL) {
                        Ok(ClipboardCommand::ProbeSoon) => {
                            sample_clipboard_burst(
                                &mut clipboard,
                                &mut last_text,
                                &app_tx,
                                &repaint,
                            );
                            while clipboard_rx.try_recv().is_ok() {}
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            sample_clipboard_once(
                                &mut clipboard,
                                &mut last_text,
                                &app_tx,
                                &repaint,
                            );
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                },
                Err(error) => {
                    send_to_ui(
                        &app_tx,
                        &repaint,
                        AppCommand::ClipboardError(error.to_string()),
                    );
                    thread::sleep(Duration::from_secs(2));
                }
            }
        }
    });
}

fn sample_clipboard_burst(
    clipboard: &mut Clipboard,
    last_text: &mut String,
    app_tx: &Sender<AppCommand>,
    repaint: &SharedRepaint,
) {
    thread::sleep(FAST_PROBE_DELAY);
    for _ in 0..FAST_PROBE_READS {
        sample_clipboard_once(clipboard, last_text, app_tx, repaint);
        thread::sleep(FAST_PROBE_INTERVAL);
    }
}

fn sample_clipboard_once(
    clipboard: &mut Clipboard,
    last_text: &mut String,
    app_tx: &Sender<AppCommand>,
    repaint: &SharedRepaint,
) {
    match clipboard.get_text() {
        Ok(text) if text != *last_text => {
            *last_text = text.clone();
            send_to_ui(app_tx, repaint, AppCommand::ClipboardChanged(text));
        }
        Ok(_) => {}
        Err(_) => {}
    }
}

pub fn spawn_hook_thread(
    app_tx: Sender<AppCommand>,
    hook_rx: Receiver<HookCommand>,
    clipboard_tx: Sender<ClipboardCommand>,
    child_mode: Arc<AtomicBool>,
    repaint: SharedRepaint,
    initial_shortcuts: Shortcuts,
) {
    thread::spawn(move || {
        let shared_shortcuts = Arc::new(Mutex::new(initial_shortcuts));
        spawn_hook_command_thread(hook_rx, child_mode.clone(), shared_shortcuts.clone());
        spawn_global_hotkey_watchdog(
            app_tx.clone(),
            repaint.clone(),
            child_mode.clone(),
            shared_shortcuts.clone(),
        );

        let runtime = Mutex::new(HookRuntime::new(initial_shortcuts));
        let error_tx = app_tx.clone();
        let error_repaint = repaint.clone();

        let callback = move |event: Event| -> Option<Event> {
            let Ok(mut runtime) = runtime.lock() else {
                return Some(event);
            };
            if let Ok(shortcuts) = shared_shortcuts.lock() {
                runtime.shortcuts = *shortcuts;
            }
            let child_mode_enabled = child_mode.load(Ordering::SeqCst);
            runtime.sync_child_mode_state(child_mode_enabled);

            let transition = runtime.update_pressed_inputs(&event);
            if !child_mode_enabled {
                request_clipboard_probe_for_copy_shortcut(transition, &runtime, &clipboard_tx);
            }

            if child_mode_enabled {
                return handle_child_mode_event(
                    event,
                    transition,
                    &mut runtime,
                    &child_mode,
                    &app_tx,
                    &repaint,
                );
            }

            if should_swallow_previous_key(&transition, &mut runtime.swallowed_keys)
                || should_swallow_previous_button(&transition, &mut runtime.swallowed_buttons)
            {
                return None;
            }

            handle_normal_mode_event(
                event,
                transition,
                &mut runtime,
                &child_mode,
                &app_tx,
                &repaint,
            )
        };

        if let Err(error) = grab(callback) {
            send_to_ui(
                &error_tx,
                &error_repaint,
                AppCommand::HookError(format!("{error:?}")),
            );
        }
    });
}

#[derive(Debug)]
struct HookRuntime {
    shortcuts: Shortcuts,
    pressed_keys: HashSet<Key>,
    pressed_buttons: HashSet<Button>,
    swallowed_keys: HashSet<Key>,
    swallowed_buttons: HashSet<Button>,
    allow_release_while_child: HashSet<Key>,
    allow_button_release_while_child: HashSet<Button>,
    last_child_mode: bool,
}

impl HookRuntime {
    fn new(shortcuts: Shortcuts) -> Self {
        Self {
            shortcuts,
            pressed_keys: HashSet::new(),
            pressed_buttons: HashSet::new(),
            swallowed_keys: HashSet::new(),
            swallowed_buttons: HashSet::new(),
            allow_release_while_child: HashSet::new(),
            allow_button_release_while_child: HashSet::new(),
            last_child_mode: false,
        }
    }

    fn sync_child_mode_state(&mut self, enabled: bool) {
        if self.last_child_mode == enabled {
            return;
        }

        if enabled {
            self.allow_release_while_child
                .extend(self.pressed_keys.iter().copied());
            self.allow_button_release_while_child
                .extend(self.pressed_buttons.iter().copied());
        } else {
            self.swallowed_keys.clear();
            self.swallowed_buttons.clear();
            self.allow_release_while_child.clear();
            self.allow_button_release_while_child.clear();
        }

        self.last_child_mode = enabled;
    }

    fn update_pressed_inputs(&mut self, event: &Event) -> InputTransition {
        match &event.event_type {
            EventType::KeyPress(key) => {
                let key = *key;
                let first_press = self.pressed_keys.insert(key);
                InputTransition::KeyPress { key, first_press }
            }
            EventType::KeyRelease(key) => {
                let key = *key;
                self.pressed_keys.remove(&key);
                InputTransition::KeyRelease { key }
            }
            EventType::ButtonPress(button) => {
                let button = *button;
                self.pressed_buttons.insert(button);
                InputTransition::ButtonPress { button }
            }
            EventType::ButtonRelease(button) => {
                let button = *button;
                self.pressed_buttons.remove(&button);
                InputTransition::ButtonRelease { button }
            }
            _ => InputTransition::Other,
        }
    }
}

fn spawn_hook_command_thread(
    hook_rx: Receiver<HookCommand>,
    child_mode: Arc<AtomicBool>,
    shared_shortcuts: Arc<Mutex<Shortcuts>>,
) {
    thread::spawn(move || {
        while let Ok(command) = hook_rx.recv() {
            match command {
                HookCommand::UpdateShortcuts(updated) => {
                    if let Ok(mut shortcuts) = shared_shortcuts.lock() {
                        *shortcuts = updated;
                    }
                }
                HookCommand::EnterChildModeFromUi => {
                    child_mode.store(true, Ordering::SeqCst);
                }
                HookCommand::ExitChildModeFromUi => {
                    child_mode.store(false, Ordering::SeqCst);
                }
            }
        }
    });
}

#[cfg(target_os = "windows")]
fn spawn_global_hotkey_watchdog(
    app_tx: Sender<AppCommand>,
    repaint: SharedRepaint,
    child_mode: Arc<AtomicBool>,
    shared_shortcuts: Arc<Mutex<Shortcuts>>,
) {
    thread::spawn(move || {
        let mut clipboard_was_down = false;
        let mut child_was_down = false;
        loop {
            let shortcuts = shared_shortcuts
                .lock()
                .map(|shortcuts| *shortcuts)
                .unwrap_or_default();

            if child_mode.load(Ordering::SeqCst) {
                let child_is_down = windows_hotkey_is_down(shortcuts.child_mode);
                if child_is_down && !child_was_down {
                    child_mode.store(false, Ordering::SeqCst);
                    send_to_ui(&app_tx, &repaint, AppCommand::ExitChildMode);
                }
                child_was_down = child_is_down;
                clipboard_was_down = false;
            } else {
                let clipboard_is_down = windows_hotkey_is_down(shortcuts.clipboard_window);
                let child_is_down = windows_hotkey_is_down(shortcuts.child_mode);

                if clipboard_is_down && !clipboard_was_down {
                    send_to_ui(&app_tx, &repaint, AppCommand::ToggleWindow);
                }

                if child_is_down && !child_was_down {
                    child_mode.store(true, Ordering::SeqCst);
                    send_to_ui(&app_tx, &repaint, AppCommand::EnterChildMode);
                }

                clipboard_was_down = clipboard_is_down;
                child_was_down = child_is_down;
            }

            thread::sleep(Duration::from_millis(35));
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn spawn_global_hotkey_watchdog(
    _app_tx: Sender<AppCommand>,
    _repaint: SharedRepaint,
    _child_mode: Arc<AtomicBool>,
    _shared_shortcuts: Arc<Mutex<Shortcuts>>,
) {
}

#[cfg(target_os = "windows")]
fn windows_hotkey_is_down(hotkey: Hotkey) -> bool {
    modifier_is_down(hotkey.first_modifier.windows_vks())
        && modifier_is_down(hotkey.second_modifier.windows_vks())
        && key_is_down(hotkey.trigger.windows_vk())
}

#[cfg(target_os = "windows")]
fn modifier_is_down(vks: &[u16]) -> bool {
    vks.iter().copied().any(key_is_down)
}

#[cfg(target_os = "windows")]
fn key_is_down(vk: u16) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

    // The high bit means "currently physically down". This watchdog is only
    // a safety belt for child mode; the main shortcut path still uses rdev.
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

#[derive(Debug, Clone, Copy)]
enum InputTransition {
    KeyPress { key: Key, first_press: bool },
    KeyRelease { key: Key },
    ButtonPress { button: Button },
    ButtonRelease { button: Button },
    Other,
}

fn request_clipboard_probe_for_copy_shortcut(
    transition: InputTransition,
    runtime: &HookRuntime,
    clipboard_tx: &Sender<ClipboardCommand>,
) {
    let InputTransition::KeyPress {
        key,
        first_press: true,
    } = transition
    else {
        return;
    };

    if matches!(key, Key::KeyC | Key::KeyX) && control_or_meta_is_down(&runtime.pressed_keys) {
        let _ = clipboard_tx.send(ClipboardCommand::ProbeSoon);
    }
}

fn control_or_meta_is_down(pressed_keys: &HashSet<Key>) -> bool {
    pressed_keys.contains(&Key::ControlLeft)
        || pressed_keys.contains(&Key::ControlRight)
        || pressed_keys.contains(&Key::MetaLeft)
        || pressed_keys.contains(&Key::MetaRight)
}

fn handle_normal_mode_event(
    event: Event,
    transition: InputTransition,
    runtime: &mut HookRuntime,
    child_mode: &AtomicBool,
    app_tx: &Sender<AppCommand>,
    repaint: &SharedRepaint,
) -> Option<Event> {
    if cfg!(target_os = "windows") {
        return Some(event);
    }

    let InputTransition::KeyPress { key, first_press } = transition else {
        return Some(event);
    };

    if !first_press {
        return Some(event);
    }

    if runtime
        .shortcuts
        .clipboard_window
        .is_pressed_by(key, &runtime.pressed_keys)
    {
        runtime.swallowed_keys.insert(key);
        send_to_ui(app_tx, repaint, AppCommand::ToggleWindow);
        return None;
    }

    if runtime
        .shortcuts
        .child_mode
        .is_pressed_by(key, &runtime.pressed_keys)
    {
        child_mode.store(true, Ordering::SeqCst);
        runtime.swallowed_keys.insert(key);

        // 修饰键按下事件已经放行给系统；进入儿童模式后仍允许这些键释放，
        // 避免焦点程序误以为 Ctrl/Alt/Shift 一直处于按下状态。
        runtime
            .allow_release_while_child
            .extend(runtime.pressed_keys.iter().copied());
        runtime.allow_release_while_child.remove(&key);
        runtime.allow_button_release_while_child.clear();

        send_to_ui(app_tx, repaint, AppCommand::EnterChildMode);
        return None;
    }

    Some(event)
}

fn handle_child_mode_event(
    event: Event,
    transition: InputTransition,
    runtime: &mut HookRuntime,
    child_mode: &AtomicBool,
    app_tx: &Sender<AppCommand>,
    repaint: &SharedRepaint,
) -> Option<Event> {
    match transition {
        InputTransition::KeyPress { key, .. } => {
            runtime.swallowed_keys.insert(key);

            // 儿童模式里所有按键都会被吞掉，所以退出判断必须尽量宽松：
            // 不要求触发键一定是最后按下的键，只要当前按下集合完整匹配组合键就退出。
            if runtime.shortcuts.child_mode.is_down(&runtime.pressed_keys) {
                child_mode.store(false, Ordering::SeqCst);
                send_to_ui(app_tx, repaint, AppCommand::ExitChildMode);
            }

            // 退出快捷键也不泄漏给焦点程序；它只作为 RustCopy 的控制命令。
            None
        }
        InputTransition::KeyRelease { key } => {
            if runtime.allow_release_while_child.remove(&key) {
                Some(event)
            } else {
                runtime.swallowed_keys.remove(&key);
                None
            }
        }
        InputTransition::ButtonPress { button } => {
            runtime.swallowed_buttons.insert(button);
            None
        }
        InputTransition::ButtonRelease { button } => {
            if runtime.allow_button_release_while_child.remove(&button) {
                Some(event)
            } else {
                runtime.swallowed_buttons.remove(&button);
                None
            }
        }
        InputTransition::Other => None,
    }
}

fn should_swallow_previous_key(
    transition: &InputTransition,
    swallowed_keys: &mut HashSet<Key>,
) -> bool {
    match transition {
        InputTransition::KeyPress { key, .. } => swallowed_keys.contains(key),
        InputTransition::KeyRelease { key } => swallowed_keys.remove(key),
        _ => false,
    }
}

fn should_swallow_previous_button(
    transition: &InputTransition,
    swallowed_buttons: &mut HashSet<Button>,
) -> bool {
    match transition {
        InputTransition::ButtonPress { button } => swallowed_buttons.contains(button),
        InputTransition::ButtonRelease { button } => swallowed_buttons.remove(button),
        _ => false,
    }
}

fn send_to_ui(app_tx: &Sender<AppCommand>, repaint: &SharedRepaint, command: AppCommand) {
    let _ = app_tx.send(command);
    request_repaint(repaint);
}

pub fn request_repaint(repaint: &SharedRepaint) {
    if let Ok(guard) = repaint.lock()
        && let Some(ctx) = guard.as_ref()
    {
        ctx.request_repaint();
    }
}
