#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod history;
mod hotkey;
mod startup;
mod tray;
mod workers;

use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use arboard::Clipboard;
use config::{AppConfig, CloseBehavior, ConfigStore};
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui;
use history::{
    ClipboardHistory, HistoryInsert, age_label, bytes_to_mb, compact_preview, format_bytes,
    mb_to_bytes,
};
use hotkey::{Hotkey, ModifierKey, TriggerKey};
use tray::{AppTray, TrayAction};
use workers::{
    AppCommand, ClipboardCommand, HookCommand, SharedRepaint, spawn_clipboard_thread,
    spawn_hook_thread,
};

fn main() -> eframe::Result<()> {
    let store = ConfigStore::new();
    let config = store.load();

    let (app_tx, app_rx) = unbounded::<AppCommand>();
    let (hook_tx, hook_rx) = unbounded::<HookCommand>();
    let (clipboard_tx, clipboard_rx) = unbounded::<ClipboardCommand>();
    let child_mode = Arc::new(AtomicBool::new(false));
    let repaint = Arc::new(Mutex::new(None::<egui::Context>));

    spawn_clipboard_thread(app_tx.clone(), clipboard_rx, repaint.clone());
    spawn_hook_thread(
        app_tx,
        hook_rx,
        clipboard_tx,
        child_mode.clone(),
        repaint.clone(),
        config.shortcuts,
    );

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RustCopy")
            .with_inner_size([980.0, 700.0])
            .with_min_inner_size([780.0, 540.0]),
        ..Default::default()
    };

    eframe::run_native(
        "RustCopy",
        native_options,
        Box::new(move |cc| {
            install_system_fonts(&cc.egui_ctx);
            Ok(Box::new(RustCopyApp::new(
                config, store, app_rx, hook_tx, child_mode, repaint,
            )))
        }),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Clipboard,
    Mode,
    Settings,
}

struct RustCopyApp {
    config: AppConfig,
    store: ConfigStore,
    rx: Receiver<AppCommand>,
    hook_tx: Sender<HookCommand>,
    child_mode: Arc<AtomicBool>,
    repaint: SharedRepaint,
    history: ClipboardHistory,
    storage_mb: f64,
    active_page: Page,
    status: String,
    tray: Result<AppTray, String>,
    hook_available: bool,
    window_visible: bool,
    allow_close: bool,
    startup_visibility_applied: bool,
    suppress_next_clipboard_text: Option<String>,
}

impl RustCopyApp {
    fn new(
        mut config: AppConfig,
        store: ConfigStore,
        rx: Receiver<AppCommand>,
        hook_tx: Sender<HookCommand>,
        child_mode: Arc<AtomicBool>,
        repaint: SharedRepaint,
    ) -> Self {
        config.normalize();
        let storage_mb = bytes_to_mb(config.storage_limit_bytes);
        let history_path = store.history_path();
        let (history, history_error) =
            match ClipboardHistory::load_from_file(&history_path, config.storage_limit_bytes) {
                Ok(history) => (history, None),
                Err(error) => (
                    ClipboardHistory::new(config.storage_limit_bytes),
                    Some(error.to_string()),
                ),
            };
        let tray = AppTray::new();
        let status = match &tray {
            Ok(_) => format!("剪贴板监听已启动，已恢复 {} 条历史记录", history.len()),
            Err(error) => format!("剪贴板监听已启动；托盘初始化失败：{error}"),
        };
        let start_minimized_to_tray = config.start_minimized_to_tray;
        let auto_start_error = startup::apply_auto_start(config.auto_start_on_login).err();

        let mut app = Self {
            config,
            store,
            rx,
            hook_tx,
            child_mode,
            repaint,
            history,
            storage_mb,
            active_page: Page::Clipboard,
            status,
            tray,
            hook_available: true,
            window_visible: !start_minimized_to_tray,
            allow_close: false,
            startup_visibility_applied: false,
            suppress_next_clipboard_text: None,
        };
        if let Some(error) = history_error {
            app.status = format!("历史记录加载失败：{error}");
        }
        if let Some(error) = auto_start_error {
            app.status = error;
        }
        app
    }

    fn process_commands(&mut self, ctx: &egui::Context) {
        while let Ok(command) = self.rx.try_recv() {
            match command {
                AppCommand::ClipboardChanged(text) => self.handle_clipboard_changed(text),
                AppCommand::ToggleWindow => self.toggle_main_window(ctx),
                AppCommand::EnterChildMode => self.apply_child_mode_state(true, ctx, false),
                AppCommand::ExitChildMode => self.apply_child_mode_state(false, ctx, true),
                AppCommand::HookError(error) => {
                    self.hook_available = false;
                    self.child_mode.store(false, Ordering::SeqCst);
                    self.status = format!("Hook 启动失败：{error}");
                }
                AppCommand::ClipboardError(error) => {
                    self.status = format!("剪贴板访问失败：{error}");
                }
            }
        }
    }

    fn handle_clipboard_changed(&mut self, text: String) {
        if self
            .suppress_next_clipboard_text
            .as_ref()
            .is_some_and(|suppressed| suppressed == &text)
        {
            self.suppress_next_clipboard_text = None;
            self.status = "已复用历史词条，未新增重复记录".to_owned();
            return;
        }

        self.suppress_next_clipboard_text = None;
        self.record_clipboard_text(text);
    }

    fn process_tray_events(&mut self, ctx: &egui::Context) {
        let mut actions = Vec::new();
        if let Ok(tray) = &self.tray {
            while let Some(action) = tray.poll_action() {
                actions.push(action);
            }
        }
        for action in actions {
            match action {
                TrayAction::ShowMainWindow => self.show_main_window(ctx),
                TrayAction::Quit => self.quit(ctx),
            }
        }
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|input| input.viewport().close_requested()) {
            return;
        }

        if self.allow_close || self.config.close_behavior == CloseBehavior::ExitApp {
            self.allow_close = true;
            self.child_mode.store(false, Ordering::SeqCst);
            let _ = self.hook_tx.send(HookCommand::ExitChildModeFromUi);
            return;
        }

        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        self.hide_to_tray(ctx);
    }

    fn apply_startup_visibility(&mut self, ctx: &egui::Context) {
        if self.startup_visibility_applied {
            return;
        }
        self.startup_visibility_applied = true;

        if self.config.start_minimized_to_tray {
            self.window_visible = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.status = "已按设置启动到托盘后台运行".to_owned();
        }
    }

    fn record_clipboard_text(&mut self, text: String) {
        let mut should_save_history = false;
        match self.history.push(text) {
            HistoryInsert::Inserted { id, removed } => {
                should_save_history = true;
                if removed == 0 {
                    self.status = format!("已记录剪贴板 #{id}");
                } else {
                    self.status = format!("已记录剪贴板 #{id}，并清理 {removed} 条旧记录");
                }
            }
            HistoryInsert::IgnoredEmpty => {
                self.status = "忽略空剪贴板文本".to_owned();
            }
            HistoryInsert::IgnoredDuplicate => {}
            HistoryInsert::RejectedTooLarge { bytes } => {
                self.status = format!(
                    "本次剪贴板内容过大（{}），超过当前存储区上限，未保存",
                    format_bytes(bytes)
                );
            }
        }

        if should_save_history {
            self.save_history();
        }
    }

    fn toggle_main_window(&mut self, ctx: &egui::Context) {
        if self.window_visible {
            self.hide_to_tray(ctx);
        } else {
            self.show_main_window(ctx);
        }
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.window_visible = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        self.status = "窗口已隐藏到托盘，快捷键仍在后台生效".to_owned();
    }

    fn show_main_window(&mut self, ctx: &egui::Context) {
        self.window_visible = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.allow_close = true;
        self.child_mode.store(false, Ordering::SeqCst);
        let _ = self.hook_tx.send(HookCommand::ExitChildModeFromUi);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn set_child_mode(&mut self, enabled: bool, ctx: &egui::Context) {
        self.apply_child_mode_state(enabled, ctx, true);
    }

    fn apply_child_mode_state(&mut self, enabled: bool, ctx: &egui::Context, notify_hook: bool) {
        self.child_mode.store(enabled, Ordering::SeqCst);
        if notify_hook {
            let hook_message = if enabled {
                HookCommand::EnterChildModeFromUi
            } else {
                HookCommand::ExitChildModeFromUi
            };
            let _ = self.hook_tx.send(hook_message);
        }

        if enabled {
            self.window_visible = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.status = format!(
                "儿童模式已开启，窗口已隐藏到托盘；按 {} 退出",
                self.config.shortcuts.child_mode.label()
            );
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            self.show_main_window(ctx);
            self.status = "儿童模式已关闭".to_owned();
        }
    }

    fn copy_to_system_clipboard(&mut self, text: &str) {
        match Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text.to_owned())) {
            Ok(()) => {
                self.suppress_next_clipboard_text = Some(text.to_owned());
                self.status = "已复制到系统剪贴板，可直接 Ctrl+V 粘贴".to_owned();
            }
            Err(error) => {
                self.status = format!("写入系统剪贴板失败：{error}");
            }
        }
    }

    fn save_config(&mut self) {
        self.config.normalize();
        match self.store.save(&self.config) {
            Ok(()) => {
                self.status = format!("设置已保存：{}", self.store.path().display());
            }
            Err(error) => {
                self.status = format!("设置保存失败：{error}");
            }
        }
    }

    fn save_history(&mut self) {
        if let Err(error) = self.history.save_to_file(&self.store.history_path()) {
            self.status = format!("历史记录保存失败：{error}");
        }
    }

    fn apply_settings_change(&mut self) {
        self.config.storage_limit_bytes = mb_to_bytes(self.storage_mb);
        let removed = self.history.set_max_bytes(self.config.storage_limit_bytes);
        let _ = self
            .hook_tx
            .send(HookCommand::UpdateShortcuts(self.config.shortcuts));
        self.save_config();
        if let Err(error) = startup::apply_auto_start(self.config.auto_start_on_login) {
            self.status = error;
        }
        if removed > 0 {
            self.save_history();
            self.status = format!("设置已保存，并清理 {removed} 条旧记录");
        }
    }

    fn draw_top_nav(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 76.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, color_blue());

        let button_size = egui::vec2(108.0, 40.0);
        let y = rect.center().y - button_size.y * 0.5;
        let left = egui::Rect::from_min_size(egui::pos2(rect.left() + 32.0, y), button_size);
        let center = egui::Rect::from_min_size(
            egui::pos2(rect.center().x - button_size.x * 0.5, y),
            button_size,
        );
        let right = egui::Rect::from_min_size(
            egui::pos2(rect.right() - button_size.x - 32.0, y),
            button_size,
        );

        nav_button(ui, left, &mut self.active_page, Page::Clipboard, "💻 词条");
        nav_button(ui, center, &mut self.active_page, Page::Mode, "💻 模式");
        nav_button(ui, right, &mut self.active_page, Page::Settings, "💻 设置");
    }

    fn draw_clipboard_page(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("{} 条词条", self.history.len()))
                    .size(15.0)
                    .color(color_text_soft()),
            );
            ui.separator();
            ui.label(
                egui::RichText::new(format!(
                    "{} / {}",
                    format_bytes(self.history.total_bytes()),
                    format_bytes(self.history.max_bytes())
                ))
                .size(15.0)
                .color(color_text_soft()),
            );
        });
        ui.add_space(12.0);
        self.draw_history(ui);
    }

    fn draw_mode_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(26.0);
        self.draw_child_mode(ui, ctx);
        ui.add_space(18.0);

        egui::Frame::new()
            .fill(color_panel())
            .corner_radius(22)
            .inner_margin(egui::Margin::symmetric(22, 18))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("儿童模式安全退出")
                        .size(19.0)
                        .strong()
                        .color(color_text()),
                );
                ui.add_space(8.0);
                ui.label(format!(
                    "常规退出组合键：{}",
                    self.config.shortcuts.child_mode.label()
                ));
                ui.label(
                    "Windows 下额外启用了物理按键兜底检测，避免 Hook 事件顺序异常时无法退出。",
                );
            });

        ui.add_space(14.0);
        status_pill(ui, &self.status);
    }

    fn draw_child_mode(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let enabled = self.child_mode.load(Ordering::SeqCst);
        let button_text = if enabled {
            "儿童模式运行中"
        } else {
            "开启儿童模式"
        };

        let mut button = egui::Button::new(
            egui::RichText::new(button_text)
                .size(20.0)
                .color(egui::Color32::WHITE),
        )
        .min_size(egui::vec2(ui.available_width(), 56.0))
        .corner_radius(28)
        .fill(if enabled {
            egui::Color32::from_rgb(214, 72, 72)
        } else {
            color_green()
        });

        if !self.hook_available {
            button = button.fill(egui::Color32::DARK_GRAY);
        }

        let response = ui.add_enabled(!enabled && self.hook_available, button);
        if response.clicked() {
            self.set_child_mode(true, ctx);
        }

        ui.add_space(6.0);
        if enabled {
            ui.label(format!(
                "键盘和鼠标输入正在被拦截；按 {} 退出。",
                self.config.shortcuts.child_mode.label()
            ));
        } else if self.hook_available {
            ui.label(format!(
                "也可按 {} 开启或关闭。",
                self.config.shortcuts.child_mode.label()
            ));
        } else {
            ui.colored_label(
                egui::Color32::from_rgb(190, 60, 60),
                "系统 Hook 不可用，请检查权限后重启程序。",
            );
        }
    }

    fn draw_history(&mut self, ui: &mut egui::Ui) {
        let mut selected_text = None;
        let mut delete_id = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.history.is_empty() {
                    ui.add_space(80.0);
                    ui.centered_and_justified(|ui| {
                        ui.label("复制文本后，这里会出现历史记录。");
                    });
                    return;
                }

                for item in self.history.items() {
                    let preview = compact_preview(&item.text, 72);
                    let meta = format!(
                        "#{} · {} · {} 前",
                        item.id,
                        format_bytes(item.bytes),
                        age_label(item.created_at.elapsed()),
                    );
                    let row_height = 68.0;
                    let row_width = ui.available_width();
                    let (row_rect, _) = ui.allocate_exact_size(
                        egui::vec2(row_width, row_height),
                        egui::Sense::hover(),
                    );
                    let row_rect = row_rect.shrink2(egui::vec2(0.0, 1.0));
                    let corner = egui::CornerRadius::same(24);

                    ui.painter().add(
                        egui::Shadow {
                            offset: [0, 4],
                            blur: 10,
                            spread: 0,
                            color: egui::Color32::from_rgba_unmultiplied(52, 211, 153, 34),
                        }
                        .as_shape(row_rect, corner),
                    );
                    ui.painter().rect_filled(row_rect, corner, color_green());

                    let delete_rect = egui::Rect::from_center_size(
                        egui::pos2(row_rect.right() - 58.0, row_rect.center().y),
                        egui::vec2(72.0, 32.0),
                    );
                    let text_rect = egui::Rect::from_min_max(
                        row_rect.left_top() + egui::vec2(18.0, 10.0),
                        egui::pos2(delete_rect.left() - 18.0, row_rect.bottom() - 8.0),
                    );

                    let copy_response = ui.interact(
                        text_rect,
                        ui.make_persistent_id(("copy-history-item", item.id)),
                        egui::Sense::click(),
                    );
                    if copy_response.clicked() {
                        selected_text = Some(item.text.clone());
                    }

                    let delete_response = ui.interact(
                        delete_rect,
                        ui.make_persistent_id(("delete-history-item", item.id)),
                        egui::Sense::click(),
                    );
                    if delete_response.clicked() {
                        delete_id = Some(item.id);
                    }

                    ui.painter().text(
                        egui::pos2(text_rect.left(), text_rect.top()),
                        egui::Align2::LEFT_TOP,
                        preview,
                        egui::FontId::proportional(15.0),
                        egui::Color32::WHITE,
                    );
                    ui.painter().text(
                        egui::pos2(text_rect.left(), text_rect.top() + 25.0),
                        egui::Align2::LEFT_TOP,
                        meta,
                        egui::FontId::proportional(13.0),
                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 210),
                    );

                    ui.painter().rect(
                        delete_rect,
                        egui::CornerRadius::same(17),
                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                        egui::Stroke::new(2.0, egui::Color32::WHITE),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        delete_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "删除",
                        egui::FontId::proportional(14.0),
                        egui::Color32::WHITE,
                    );
                    ui.add_space(10.0);
                }
            });

        if let Some(text) = selected_text {
            self.copy_to_system_clipboard(&text);
        }
        if let Some(id) = delete_id
            && self.history.remove(id)
        {
            self.save_history();
            self.status = format!("已删除词条 #{id}");
        }
    }

    fn draw_settings_page(&mut self, ui: &mut egui::Ui) {
        ui.add_space(22.0);
        ui.label(
            egui::RichText::new("设置")
                .size(24.0)
                .strong()
                .color(color_text()),
        );
        ui.add_space(14.0);

        let mut changed = false;
        settings_card(ui, |ui| {
            ui.label(egui::RichText::new("存储").strong());
            ui.horizontal(|ui| {
                ui.label("剪贴板存储区");
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut self.storage_mb)
                            .range(1.0..=2048.0)
                            .speed(0.5)
                            .suffix(" MB"),
                    )
                    .changed();
            });
        });

        ui.add_space(12.0);
        settings_card(ui, |ui| {
            ui.label(egui::RichText::new("快捷键").strong());
            changed |= hotkey_editor(
                ui,
                "打开/隐藏主界面",
                "clipboard_window_hotkey",
                &mut self.config.shortcuts.clipboard_window,
            );
            changed |= hotkey_editor(
                ui,
                "开启/关闭儿童模式",
                "child_mode_hotkey",
                &mut self.config.shortcuts.child_mode,
            );
        });

        ui.add_space(12.0);
        settings_card(ui, |ui| {
            ui.label(egui::RichText::new("窗口").strong());
            ui.horizontal(|ui| {
                ui.label("点击关闭按钮");
                egui::ComboBox::from_id_salt("close_behavior")
                    .selected_text(self.config.close_behavior.label())
                    .show_ui(ui, |ui| {
                        for behavior in CloseBehavior::ALL {
                            changed |= ui
                                .selectable_value(
                                    &mut self.config.close_behavior,
                                    behavior,
                                    behavior.label(),
                                )
                                .changed();
                        }
                    });
            });
            changed |= ui
                .checkbox(
                    &mut self.config.start_minimized_to_tray,
                    "开机默认最小化到托盘运行",
                )
                .changed();
            changed |= ui
                .checkbox(&mut self.config.auto_start_on_login, "开机自动运行")
                .changed();
        });

        ui.add_space(12.0);
        ui.label(format!("配置文件：{}", self.store.path().display()));

        ui.add_space(12.0);
        settings_card(ui, |ui| {
            ui.label(egui::RichText::new("工具说明").strong());
            ui.label("词条页：展示剪贴板历史，点击词条复制回系统剪贴板，点击删除移除指定词条。");
            ui.label(format!(
                "模式页：点击开关进入儿童模式，按 {} 退出。",
                self.config.shortcuts.child_mode.label()
            ));
            ui.label("关闭窗口行为、快捷键、存储容量和启动项会自动保存到本地 config.json。");
        });

        if changed {
            self.apply_settings_change();
        }
    }
}

impl eframe::App for RustCopyApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Ok(mut repaint) = self.repaint.lock()
            && repaint.is_none()
        {
            *repaint = Some(ctx.clone());
        }

        self.process_commands(ctx);
        self.process_tray_events(ctx);
        self.handle_close_request(ctx);
        self.apply_startup_visibility(ctx);

        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
        ui.set_min_size(ui.available_size());
        egui::Frame::new()
            .fill(color_shell())
            .inner_margin(egui::Margin::same(0))
            .outer_margin(egui::Margin::same(0))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                self.draw_top_nav(ui);
                egui::Frame::new()
                    .fill(color_shell())
                    .inner_margin(egui::Margin::symmetric(24, 0))
                    .show(ui, |ui| {
                        ui.set_min_height(ui.available_height());
                        match self.active_page {
                            Page::Clipboard => self.draw_clipboard_page(ui),
                            Page::Mode => self.draw_mode_page(ui, &ctx),
                            Page::Settings => self.draw_settings_page(ui),
                        }
                    });
            });
    }
}

impl Drop for RustCopyApp {
    fn drop(&mut self) {
        self.child_mode.store(false, Ordering::SeqCst);
        let _ = self.hook_tx.send(HookCommand::ExitChildModeFromUi);
    }
}

fn install_system_fonts(ctx: &egui::Context) {
    let Some((name, bytes)) = load_first_existing_font(&[
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\Microsoft YaHei UI\\msyh.ttc",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\simsun.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ]) else {
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    fonts
        .font_data
        .insert(name.clone(), Arc::new(egui::FontData::from_owned(bytes)));

    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, name.clone());
    }

    ctx.set_fonts(fonts);
}

fn load_first_existing_font(paths: &[&str]) -> Option<(String, Vec<u8>)> {
    paths.iter().find_map(|path| {
        std::fs::read(path)
            .ok()
            .map(|bytes| (font_name_from_path(path), bytes))
    })
}

fn font_name_from_path(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("system-cjk")
        .to_owned()
}

fn nav_button(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    active_page: &mut Page,
    page: Page,
    label: &str,
) {
    let selected = *active_page == page;
    let response = ui.interact(
        rect,
        ui.make_persistent_id(("top-nav", label)),
        egui::Sense::click(),
    );
    if response.clicked() {
        *active_page = page;
    }

    let fill = if selected || response.hovered() {
        egui::Color32::from_rgb(52, 128, 236)
    } else {
        egui::Color32::from_rgb(37, 111, 219)
    };

    ui.painter().rect(
        rect,
        egui::CornerRadius::same(5),
        fill,
        egui::Stroke::new(1.5, egui::Color32::from_rgb(184, 211, 255)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(18.0),
        egui::Color32::WHITE,
    );
}

fn settings_card<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(color_panel())
        .corner_radius(20)
        .inner_margin(egui::Margin::symmetric(18, 14))
        .show(ui, add_contents)
        .inner
}

fn status_pill(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(240, 248, 255))
        .corner_radius(18)
        .inner_margin(egui::Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(color_text_soft()));
        });
}

fn color_shell() -> egui::Color32 {
    egui::Color32::from_rgb(253, 254, 255)
}

fn color_panel() -> egui::Color32 {
    egui::Color32::from_rgb(246, 250, 252)
}

fn color_blue() -> egui::Color32 {
    egui::Color32::from_rgb(18, 96, 198)
}

fn color_green() -> egui::Color32 {
    egui::Color32::from_rgb(79, 220, 172)
}

fn color_text() -> egui::Color32 {
    egui::Color32::from_rgb(36, 48, 64)
}

fn color_text_soft() -> egui::Color32 {
    egui::Color32::from_rgb(88, 101, 116)
}

fn hotkey_editor(
    ui: &mut egui::Ui,
    label: &str,
    id_source: &'static str,
    hotkey: &mut Hotkey,
) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        changed |= modifier_combo(ui, (id_source, "first"), &mut hotkey.first_modifier);
        changed |= modifier_combo(ui, (id_source, "second"), &mut hotkey.second_modifier);
        changed |= trigger_combo(ui, (id_source, "trigger"), &mut hotkey.trigger);
        ui.label(hotkey.label());
    });
    if changed {
        hotkey.normalize();
    }
    changed
}

fn modifier_combo(ui: &mut egui::Ui, id: impl std::hash::Hash, value: &mut ModifierKey) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.label())
        .show_ui(ui, |ui| {
            for modifier in ModifierKey::ALL {
                changed |= ui
                    .selectable_value(value, modifier, modifier.label())
                    .changed();
            }
        });
    changed
}

fn trigger_combo(ui: &mut egui::Ui, id: impl std::hash::Hash, value: &mut TriggerKey) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.label())
        .show_ui(ui, |ui| {
            for trigger in TriggerKey::ALL {
                changed |= ui
                    .selectable_value(value, trigger, trigger.label())
                    .changed();
            }
        });
    changed
}
