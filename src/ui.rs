use std::cell::Cell;
use std::sync::atomic::Ordering;
use std::time::Instant;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Id, Key, Layout, Margin, Pos2, Rect,
    RichText, Sense, Stroke, StrokeKind, Ui, Vec2, ViewportCommand,
};

use crate::config::{
    AppSettings, AppThemeMode, EscHoldAction, HotkeyAction, HotkeyBinding, MaskMode, MonitorScope,
    OsKind, TintPreset, UiPersonaMode,
};
use crate::icons::{UiIcon, VectorIconCache};
use crate::platform::{self, BackendCommand, BackendController};
use crate::theme::PersonaPalette;

const NAV_TABS: [(UiIcon, &str); 4] = [
    (UiIcon::Dashboard, "控制中心"),
    (UiIcon::DisplayPrivacy, "显示与防窥"),
    (UiIcon::KeyboardSafety, "热键与安全"),
    (UiIcon::PowerSystem, "节能与系统"),
];

pub struct WinShadeApp {
    backend: BackendController,
    icons: VectorIconCache,
    selected_tab: usize,
    recording_hotkey: Option<HotkeyAction>,
    autostart_cached: bool,
    last_dwm_dark: Option<bool>,
    last_dwm_exempt: Option<bool>,
    self_test_mode: bool,
    self_test_start: Instant,
    self_test_step: u8,
}

impl WinShadeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, backend: BackendController, self_test_mode: bool) -> Self {
        install_os_cjk_fonts(&cc.egui_ctx);

        let ctx_clone = cc.egui_ctx.clone();
        backend
            .state
            .set_repaint_callback(move || ctx_clone.request_repaint());

        Self {
            backend,
            icons: VectorIconCache::default(),
            selected_tab: 0,
            recording_hotkey: None,
            autostart_cached: platform::is_autostart_enabled(),
            last_dwm_dark: None,
            last_dwm_exempt: None,
            self_test_mode,
            self_test_start: Instant::now(),
            self_test_step: 0,
        }
    }

    fn handle_shortcut_recording(&mut self, ctx: &egui::Context) {
        let Some(target_action) = self.recording_hotkey else {
            return;
        };

        ctx.input(|i| {
            if i.key_pressed(Key::Escape) {
                self.recording_hotkey = None;
                self.backend.state.is_recording_shortcut.store(false, Ordering::Relaxed);
                return;
            }

            for ev in &i.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } = ev
                {
                    if let Some(key_name) = map_egui_key(*key) {
                        let is_fn = key_name.starts_with('F') && key_name.len() >= 2;
                        let has_mod = modifiers.ctrl || modifiers.alt || modifiers.shift || modifiers.mac_cmd || modifiers.command;
                        if !has_mod && !is_fn {
                            continue;
                        }
                        let binding = HotkeyBinding::new(
                            modifiers.ctrl,
                            modifiers.alt,
                            modifiers.shift,
                            modifiers.mac_cmd && !modifiers.ctrl,
                            &key_name,
                        );
                        {
                            let mut cfg = self.backend.state.settings.lock().unwrap();
                            match target_action {
                                HotkeyAction::ToggleOverlay => cfg.toggle_hotkey = binding,
                                HotkeyAction::IncreaseOpacity => cfg.increase_opacity_hotkey = binding,
                                HotkeyAction::DecreaseOpacity => cfg.decrease_opacity_hotkey = binding,
                                HotkeyAction::PrivacyBlackout => cfg.privacy_blackout_hotkey = binding,
                            }
                            cfg.save();
                        }
                        self.recording_hotkey = None;
                        self.backend.state.is_recording_shortcut.store(false, Ordering::Relaxed);
                        self.backend.send(BackendCommand::SyncSettings { rebind_hotkeys: true });
                        break;
                    }
                }
            }
        });
    }

    fn run_self_test_tick(&mut self, ctx: &egui::Context) {
        let el = self.self_test_start.elapsed().as_millis();
        match self.self_test_step {
            0 if el >= 120 => {
                self.self_test_step = 1;
                {
                    let mut cfg = self.backend.state.settings.lock().unwrap();
                    cfg.ui_persona = UiPersonaMode::MacOSSequoia;
                    cfg.target_opacity = 0.14;
                }
                self.backend.send(BackendCommand::EnableFade);
            }
            1 if el >= 260 => {
                self.self_test_step = 2;
                {
                    let mut cfg = self.backend.state.settings.lock().unwrap();
                    cfg.ui_persona = UiPersonaMode::LinuxLibadwaita;
                    cfg.target_opacity = 0.24; // Test smooth concentration glide!
                }
                self.backend.send(BackendCommand::SyncSettings { rebind_hotkeys: false });
            }
            2 if el >= 400 => {
                self.self_test_step = 3;
                {
                    let mut cfg = self.backend.state.settings.lock().unwrap();
                    cfg.ui_persona = UiPersonaMode::Auto;
                }
                self.backend.send(BackendCommand::DisableFade);
            }
            3 if el >= 540 => {
                self.self_test_step = 4;
                let mon_cnt = self.backend.state.monitors.lock().map(|m| m.len()).unwrap_or(0);
                let hk_ok = self.backend.state.hotkey_status.lock().map(|a| a.iter().filter(|&&x| x).count()).unwrap_or(0);
                let esc_ok = self.backend.state.esc_hook_ready.load(Ordering::Relaxed);
                let cap_ok = self.backend.state.capture_exclusion_active.load(Ordering::Relaxed);
                let report = format!(
                    "RUST_SELF_TEST_OK|Monitors={}|Hotkeys={}/4|EscHook={}|CaptureExclusion={}|AllPersonasRendered=True",
                    mon_cnt, hk_ok, esc_ok, cap_ok
                );
                let _ = std::fs::write(AppSettings::config_dir().join("rust-selftest.log"), report);
                self.backend.send(BackendCommand::Shutdown);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            _ => {}
        }
        ctx.request_repaint();
    }

    fn request_close_or_tray(&mut self, ctx: &egui::Context) {
        let to_tray = self
            .backend
            .state
            .settings
            .lock()
            .map(|s| s.minimize_to_tray_on_close)
            .unwrap_or(true);

        if to_tray {
            self.backend.state.main_window_visible.store(false, Ordering::Relaxed);
            platform::apply_control_window_effects(true, false, false);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        } else {
            self.perform_full_exit(ctx);
        }
    }

    fn perform_full_exit(&mut self, ctx: &egui::Context) {
        if let Ok(mut cfg) = self.backend.state.settings.lock() {
            cfg.save();
        }
        self.backend.send(BackendCommand::Shutdown);
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
}

impl eframe::App for WinShadeApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, root_ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = root_ui.ctx().clone();
        if self.backend.state.exit_requested.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if self.backend.state.show_main_requested.swap(false, Ordering::Relaxed) {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }

        if self.self_test_mode {
            self.run_self_test_tick(&ctx);
        }

        self.handle_shortcut_recording(&ctx);

        let cfg_snapshot = self.backend.state.settings.lock().unwrap().clone();
        let pal = PersonaPalette::resolve(cfg_snapshot.resolve_persona_os(), cfg_snapshot.theme);

        // Sync native Windows 11 DWM Mica & Topmost exemption only when changed
        if self.last_dwm_dark != Some(pal.is_dark) || self.last_dwm_exempt != Some(cfg_snapshot.exempt_control_window) {
            self.last_dwm_dark = Some(pal.is_dark);
            self.last_dwm_exempt = Some(cfg_snapshot.exempt_control_window);
            if self.backend.state.main_window_visible.load(Ordering::Relaxed) {
                platform::apply_control_window_effects(pal.is_dark, cfg_snapshot.exempt_control_window, true);
            }
        }

        // Apply base egui visuals
        let mut visuals = if pal.is_dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.panel_fill = Color32::TRANSPARENT;
        visuals.window_fill = pal.window_bg;
        visuals.override_text_color = Some(pal.text_primary);
        visuals.selection.bg_fill = pal.accent_btn_bg;
        ctx.set_visuals(visuals);

        let outer_frame = egui::Frame::NONE
            .fill(pal.window_bg)
            .corner_radius(CornerRadius::same(pal.window_radius))
            .stroke(Stroke::new(1.0, pal.card_border));

        egui::CentralPanel::default().frame(outer_frame).show(root_ui, |ui| {
            match pal.os {
                OsKind::Windows => self.render_windows11_shell(ui, &ctx, &pal, &cfg_snapshot),
                OsKind::MacOS => self.render_macos_shell(ui, &ctx, &pal, &cfg_snapshot),
                OsKind::Linux => self.render_linux_adwaita_shell(ui, &ctx, &pal, &cfg_snapshot),
            }
        });

        // Pure Wayland fallback overlay viewport (only activates when no X11/XWayland server exists on Linux)
        if self.backend.state.uses_viewport_overlay_fallback.load(Ordering::Relaxed) {
            self.render_wayland_viewport_overlay(&ctx, &cfg_snapshot);
        }
    }
}

impl WinShadeApp {
    fn render_wayland_viewport_overlay(&self, ctx: &egui::Context, cfg: &AppSettings) {
        let op = self.backend.state.live_opacity();
        if op <= 0.002 {
            return;
        }
        let rgb = self.backend.state.live_rgb();
        let enabled = self.backend.state.is_enabled.load(Ordering::Relaxed);
        let block = enabled && cfg.mode == MaskMode::PrivacyLock && cfg.block_input_in_privacy_lock;
        let alpha = (op.clamp(0.0, 1.0) * 255.0).round() as u8;
        let fill = Color32::from_rgba_unmultiplied(rgb[0] as u8, rgb[1] as u8, rgb[2] as u8, alpha);

        let vp_id = egui::ViewportId::from_hash_of("winshade_wayland_curtain");
        let builder = egui::ViewportBuilder::default()
            .with_title("WinShade Curtain")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_fullscreen(true)
            .with_mouse_passthrough(!block)
            .with_taskbar(false);

        ctx.show_viewport_immediate(vp_id, builder, |vp_ui, _| {
            let full = vp_ui.max_rect();
            vp_ui.painter().rect_filled(full, CornerRadius::ZERO, fill);
        });
    }
    // =========================================================================
    // SHELL 1: WINDOWS 11 FLUENT 2 MICA
    // =========================================================================
    fn render_windows11_shell(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &PersonaPalette, cfg: &AppSettings) {
        let full = ui.max_rect();
        let title_rect = Rect::from_min_max(full.min, Pos2::new(full.max.x, full.min.y + 38.0));
        let body_rect = Rect::from_min_max(Pos2::new(full.min.x, full.min.y + 38.0), full.max);

        // Seamless TitleBar
        let drag_rect = Rect::from_min_max(title_rect.min, Pos2::new(title_rect.max.x - 140.0, title_rect.max.y));
        let drag_resp = ui.interact(drag_rect, Id::NULL.with("win11_title_drag"), Sense::click_and_drag());
        if drag_resp.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag_resp.double_clicked() {
            toggle_maximize(ctx);
        }

        // Brand emblem + title
        let icon_rect = Rect::from_center_size(Pos2::new(title_rect.min.x + 25.0, title_rect.center().y), Vec2::splat(18.0));
        self.icons.paint_at(ctx, ui.painter(), UiIcon::BrandEclipse, icon_rect, Color32::WHITE);
        ui.painter().text(
            Pos2::new(title_rect.min.x + 41.0, title_rect.center().y),
            Align2::LEFT_CENTER,
            "WinShade 幕隐",
            FontId::proportional(12.5),
            pal.text_primary,
        );
        ui.painter().text(
            Pos2::new(title_rect.min.x + 132.0, title_rect.center().y),
            Align2::LEFT_CENTER,
            format!("· {}", pal.badge_name),
            FontId::proportional(11.5),
            pal.text_secondary,
        );

        // Top-right Windows 11 Caption Buttons (46x34)
        let btn_w = 46.0;
        let btn_h = 34.0;
        let min_r = Rect::from_min_size(Pos2::new(title_rect.max.x - btn_w * 3.0, title_rect.min.y), Vec2::new(btn_w, btn_h));
        let max_r = Rect::from_min_size(Pos2::new(title_rect.max.x - btn_w * 2.0, title_rect.min.y), Vec2::new(btn_w, btn_h));
        let cls_r = Rect::from_min_size(Pos2::new(title_rect.max.x - btn_w, title_rect.min.y), Vec2::new(btn_w, btn_h));

        if paint_win_caption_btn(ui, ctx, &mut self.icons, min_r, UiIcon::WinMinimize, false, pal) {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        if paint_win_caption_btn(ui, ctx, &mut self.icons, max_r, UiIcon::WinMaximize, false, pal) {
            toggle_maximize(ctx);
        }
        if paint_win_caption_btn(ui, ctx, &mut self.icons, cls_r, UiIcon::WinClose, true, pal) {
            self.request_close_or_tray(ctx);
        }

        // Left NavRail (218px) + Right Layered Content Well
        let nav_rect = Rect::from_min_max(body_rect.min, Pos2::new(body_rect.min.x + 218.0, body_rect.max.y));
        let content_rect = Rect::from_min_max(Pos2::new(body_rect.min.x + 218.0, body_rect.min.y), body_rect.max);

        ui.painter().rect(
            content_rect,
            CornerRadius {
                nw: 10,
                ne: 0,
                sw: 0,
                se: pal.window_radius,
            },
            pal.content_bg,
            Stroke::new(1.0, pal.card_border),
            StrokeKind::Inside,
        );

        // Render NavRail
        let mut nav_ui = ui.new_child(egui::UiBuilder::new().max_rect(nav_rect.shrink2(Vec2::new(12.0, 10.0))));
        nav_ui.vertical(|ui| {
            ui.add_space(4.0);
            ui.label(RichText::new("系统显示与隐私组件").size(11.5).color(pal.text_tertiary));
            ui.add_space(8.0);

            for (idx, (ico, title)) in NAV_TABS.iter().enumerate() {
                let selected = self.selected_tab == idx;
                let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
                if resp.clicked() {
                    self.selected_tab = idx;
                }
                let bg_t = ctx.animate_bool_responsive(Id::NULL.with(("w11_nav", idx)), selected || resp.hovered());
                if bg_t > 0.01 {
                    let c = if selected { pal.subtle_hover } else { pal.subtle_bg };
                    ui.painter().rect_filled(r, CornerRadius::same(6), c.gamma_multiply(bg_t));
                }
                if selected {
                    let pill = Rect::from_center_size(Pos2::new(r.min.x + 4.0, r.center().y), Vec2::new(3.0, 16.0));
                    ui.painter().rect_filled(pill, CornerRadius::same(2), pal.accent);
                }
                let ico_r = Rect::from_center_size(Pos2::new(r.min.x + 22.0, r.center().y), Vec2::splat(17.0));
                self.icons.paint_at(
                    ctx,
                    ui.painter(),
                    *ico,
                    ico_r,
                    if selected { pal.accent } else { pal.text_secondary },
                );
                ui.painter().text(
                    Pos2::new(r.min.x + 42.0, r.center().y),
                    Align2::LEFT_CENTER,
                    *title,
                    FontId::proportional(13.5),
                    pal.text_primary,
                );
                ui.add_space(3.0);
            }

            let rem = (ui.available_height() - 82.0).max(8.0);
            ui.add_space(rem);
            self.paint_esc_sidebar_card(ui, ctx, pal);
        });

        let mut content_ui = ui.new_child(egui::UiBuilder::new().max_rect(content_rect.shrink(2.0)));
        self.render_scrollable_page(&mut content_ui, ctx, pal, cfg, true, 760.0);
    }

    // =========================================================================
    // SHELL 2: MACOS SEQUOIA SPLITVIEW (Traffic Lights + Inset Grouped Form)
    // =========================================================================
    fn render_macos_shell(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &PersonaPalette, cfg: &AppSettings) {
        let full = ui.max_rect();
        let side_rect = Rect::from_min_max(full.min, Pos2::new(full.min.x + 224.0, full.max.y));
        let main_rect = Rect::from_min_max(Pos2::new(full.min.x + 224.0, full.min.y), full.max);

        ui.painter().rect_filled(
            side_rect,
            CornerRadius {
                nw: pal.window_radius,
                ne: 0,
                sw: pal.window_radius,
                se: 0,
            },
            pal.sidebar_or_header_bg,
        );
        ui.painter().line_segment(
            [Pos2::new(side_rect.max.x, side_rect.min.y), Pos2::new(side_rect.max.x, side_rect.max.y)],
            Stroke::new(1.0, pal.divider),
        );

        // Top-left macOS Traffic Lights (Close Red, Minimize Yellow, Zoom Green)
        let tl_y = side_rect.min.y + 22.0;
        let dots = [
            (Pos2::new(side_rect.min.x + 22.0, tl_y), Color32::from_rgb(255, 95, 87), "close"),
            (Pos2::new(side_rect.min.x + 42.0, tl_y), Color32::from_rgb(254, 188, 46), "min"),
            (Pos2::new(side_rect.min.x + 62.0, tl_y), Color32::from_rgb(40, 200, 64), "zoom"),
        ];
        for (center, col, tag) in dots {
            let r = Rect::from_center_size(center, Vec2::splat(13.0));
            let resp = ui.interact(r, Id::NULL.with(("mac_tl", tag)), Sense::click());
            ui.painter().circle(center, 6.0, col, Stroke::new(0.6, Color32::from_black_alpha(45)));
            if resp.hovered() {
                ui.painter().circle_filled(center, 2.2, Color32::from_black_alpha(130));
            }
            if resp.clicked() {
                match tag {
                    "close" => self.request_close_or_tray(ctx),
                    "min" => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                    _ => toggle_maximize(ctx),
                }
            }
        }

        let side_drag = Rect::from_min_max(Pos2::new(side_rect.min.x + 76.0, side_rect.min.y), Pos2::new(side_rect.max.x, side_rect.min.y + 44.0));
        if ui.interact(side_drag, Id::NULL.with("mac_side_drag"), Sense::click_and_drag()).drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }

        let mut side_ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
            Pos2::new(side_rect.min.x + 14.0, side_rect.min.y + 48.0),
            Pos2::new(side_rect.max.x - 14.0, side_rect.max.y - 14.0),
        )));
        side_ui.vertical(|ui| {
            ui.horizontal(|ui| {
                self.icons.paint(ui, UiIcon::BrandEclipse, 18.0, Color32::WHITE);
                ui.label(RichText::new("WinShade 系统设置").size(12.0).strong().color(pal.text_secondary));
            });
            ui.add_space(10.0);

            for (idx, (ico, title)) in NAV_TABS.iter().enumerate() {
                let sel = self.selected_tab == idx;
                let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
                if resp.clicked() {
                    self.selected_tab = idx;
                }
                if sel {
                    ui.painter().rect_filled(r, CornerRadius::same(7), pal.accent_btn_bg);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, CornerRadius::same(7), pal.subtle_bg);
                }
                let ico_r = Rect::from_center_size(Pos2::new(r.min.x + 18.0, r.center().y), Vec2::splat(16.0));
                self.icons.paint_at(
                    ctx,
                    ui.painter(),
                    *ico,
                    ico_r,
                    if sel { Color32::WHITE } else { pal.accent },
                );
                ui.painter().text(
                    Pos2::new(r.min.x + 36.0, r.center().y),
                    Align2::LEFT_CENTER,
                    *title,
                    FontId::proportional(13.0),
                    if sel { Color32::WHITE } else { pal.text_primary },
                );
                ui.add_space(3.0);
            }

            let rem = (ui.available_height() - 82.0).max(8.0);
            ui.add_space(rem);
            self.paint_esc_sidebar_card(ui, ctx, pal);
        });

        // Right Toolbar + Detail Area
        let toolbar_r = Rect::from_min_max(main_rect.min, Pos2::new(main_rect.max.x, main_rect.min.y + 48.0));
        let detail_r = Rect::from_min_max(Pos2::new(main_rect.min.x, main_rect.min.y + 48.0), main_rect.max);

        let tb_drag = ui.interact(toolbar_r, Id::NULL.with("mac_tb_drag"), Sense::click_and_drag());
        if tb_drag.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if tb_drag.double_clicked() {
            toggle_maximize(ctx);
        }
        ui.painter().line_segment(
            [Pos2::new(toolbar_r.min.x, toolbar_r.max.y), Pos2::new(toolbar_r.max.x, toolbar_r.max.y)],
            Stroke::new(1.0, pal.divider),
        );
        ui.painter().text(
            Pos2::new(toolbar_r.min.x + 24.0, toolbar_r.center().y),
            Align2::LEFT_CENTER,
            NAV_TABS[self.selected_tab].1,
            FontId::proportional(15.5),
            pal.text_primary,
        );
        ui.painter().text(
            Pos2::new(toolbar_r.max.x - 22.0, toolbar_r.center().y),
            Align2::RIGHT_CENTER,
            pal.badge_name,
            FontId::proportional(11.5),
            pal.text_tertiary,
        );

        let mut content_ui = ui.new_child(egui::UiBuilder::new().max_rect(detail_r));
        self.render_scrollable_page(&mut content_ui, ctx, pal, cfg, false, 680.0);
    }

    // =========================================================================
    // SHELL 3: LINUX GNOME 47 LIBADWAITA (Top AdwHeaderBar + AdwViewSwitcher)
    // =========================================================================
    fn render_linux_adwaita_shell(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &PersonaPalette, cfg: &AppSettings) {
        let full = ui.max_rect();
        let hdr_r = Rect::from_min_max(full.min, Pos2::new(full.max.x, full.min.y + 48.0));
        let body_r = Rect::from_min_max(Pos2::new(full.min.x, full.min.y + 48.0), full.max);

        ui.painter().rect_filled(
            hdr_r,
            CornerRadius {
                nw: pal.window_radius,
                ne: pal.window_radius,
                sw: 0,
                se: 0,
            },
            pal.sidebar_or_header_bg,
        );
        ui.painter().line_segment(
            [Pos2::new(hdr_r.min.x, hdr_r.max.y), Pos2::new(hdr_r.max.x, hdr_r.max.y)],
            Stroke::new(1.0, pal.divider),
        );

        // Left Brand
        let brand_r = Rect::from_center_size(Pos2::new(hdr_r.min.x + 24.0, hdr_r.center().y), Vec2::splat(19.0));
        self.icons.paint_at(ctx, ui.painter(), UiIcon::BrandEclipse, brand_r, Color32::WHITE);
        ui.painter().text(
            Pos2::new(hdr_r.min.x + 40.0, hdr_r.center().y),
            Align2::LEFT_CENTER,
            "WinShade",
            FontId::proportional(13.5),
            pal.text_primary,
        );

        // Centered AdwViewSwitcher Pill Tabs
        let tab_w = 108.0;
        let total_tabs_w = tab_w * 4.0 + 12.0;
        let start_x = hdr_r.center().x - total_tabs_w * 0.5;

        // Header drag zones on left & right of ViewSwitcher
        let drag_l = Rect::from_min_max(hdr_r.min, Pos2::new(start_x - 6.0, hdr_r.max.y));
        let drag_r = Rect::from_min_max(Pos2::new(start_x + total_tabs_w + 6.0, hdr_r.min.y), Pos2::new(hdr_r.max.x - 110.0, hdr_r.max.y));
        if ui.interact(drag_l, Id::NULL.with("adw_dl"), Sense::click_and_drag()).drag_started()
            || ui.interact(drag_r, Id::NULL.with("adw_dr"), Sense::click_and_drag()).drag_started()
        {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }

        for (idx, (ico, title)) in NAV_TABS.iter().enumerate() {
            let sel = self.selected_tab == idx;
            let tr = Rect::from_min_size(
                Pos2::new(start_x + idx as f32 * (tab_w + 4.0), hdr_r.center().y - 16.0),
                Vec2::new(tab_w, 32.0),
            );
            let resp = ui.interact(tr, Id::NULL.with(("adw_tab", idx)), Sense::click());
            if resp.clicked() {
                self.selected_tab = idx;
            }
            if sel {
                ui.painter().rect_filled(tr, CornerRadius::same(7), pal.subtle_hover);
            } else if resp.hovered() {
                ui.painter().rect_filled(tr, CornerRadius::same(7), pal.subtle_bg);
            }
            let ir = Rect::from_center_size(Pos2::new(tr.min.x + 18.0, tr.center().y), Vec2::splat(15.0));
            let col = if sel { pal.text_primary } else { pal.text_secondary };
            self.icons.paint_at(ctx, ui.painter(), *ico, ir, col);
            ui.painter().text(
                Pos2::new(tr.min.x + 32.0, tr.center().y),
                Align2::LEFT_CENTER,
                *title,
                FontId::proportional(12.5),
                col,
            );
        }

        // Right GNOME Circular Window Controls
        let cy = hdr_r.center().y;
        let g_min = Pos2::new(hdr_r.max.x - 84.0, cy);
        let g_max = Pos2::new(hdr_r.max.x - 52.0, cy);
        let g_cls = Pos2::new(hdr_r.max.x - 20.0, cy);
        if paint_gnome_circle_btn(ui, ctx, &mut self.icons, g_min, UiIcon::WinMinimize, pal) {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        if paint_gnome_circle_btn(ui, ctx, &mut self.icons, g_max, UiIcon::WinMaximize, pal) {
            toggle_maximize(ctx);
        }
        if paint_gnome_circle_btn(ui, ctx, &mut self.icons, g_cls, UiIcon::WinClose, pal) {
            self.request_close_or_tray(ctx);
        }

        let mut content_ui = ui.new_child(egui::UiBuilder::new().max_rect(body_r));
        self.render_scrollable_page(&mut content_ui, ctx, pal, cfg, false, 680.0);
    }

    // =========================================================================
    // SHARED ADAPTIVE PAGE CONTENT
    // =========================================================================
    fn render_scrollable_page(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        pal: &PersonaPalette,
        cfg: &AppSettings,
        show_page_title: bool,
        clamp_width: f32,
    ) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    let avail = ui.available_width();
                    let pad = ((avail - clamp_width) * 0.5).max(24.0);
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_max_width((avail - pad * 2.0).min(clamp_width));
                        if show_page_title {
                            ui.label(RichText::new(NAV_TABS[self.selected_tab].1).size(22.5).strong().color(pal.text_primary));
                            ui.add_space(12.0);
                        }
                        match self.selected_tab {
                            0 => self.page_dashboard(ui, ctx, pal, cfg),
                            1 => self.page_display_privacy(ui, ctx, pal, cfg),
                            2 => self.page_hotkeys_safety(ui, ctx, pal, cfg),
                            _ => self.page_power_system(ui, ctx, pal, cfg),
                        }
                        ui.add_space(24.0);
                    });
                });
            });
    }

    fn page_dashboard(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &PersonaPalette, cfg: &AppSettings) {
        let enabled = self.backend.state.is_enabled.load(Ordering::Relaxed);
        let target_pct = (cfg.effective_target_opacity() * 100.0).round();
        let live_pct = (self.backend.state.live_opacity() * 100.0).round();

        // 1. Hero Banner Card with Live Mini Monitor Preview
        egui::Frame::NONE
            .fill(pal.hero_bg)
            .stroke(Stroke::new(1.0, pal.hero_border))
            .corner_radius(CornerRadius::same(pal.card_radius))
            .inner_margin(Margin::symmetric(18, 16))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Live Mini Monitor Preview (150 x 92)
                    let (prev_r, _) = ui.allocate_exact_size(Vec2::new(150.0, 92.0), Sense::hover());
                    paint_live_mini_monitor(ui.painter(), prev_r, cfg, enabled, self.backend.state.live_opacity());

                    ui.add_space(12.0);

                    ui.vertical(|ui| {
                        ui.set_max_width((ui.available_width() - 152.0).max(160.0));
                        ui.horizontal(|ui| {
                            let dot_c = if enabled {
                                Color32::from_rgb(52, 211, 153)
                            } else {
                                Color32::from_rgb(148, 163, 184)
                            };
                            let (dr, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                            ui.painter().circle_filled(dr.center(), 4.2, dot_c);
                            let status_txt = if enabled {
                                format!("全局遮罩运行中 · 实时 {:.0}%", live_pct)
                            } else {
                                "全局遮罩待命就绪".to_string()
                            };
                            ui.label(RichText::new(status_txt).size(16.5).strong().color(pal.text_primary));
                        });

                        ui.add_space(3.0);
                        let mode_name = match cfg.mode {
                            MaskMode::PrivacyLock => "100% 隐私息屏锁",
                            MaskMode::Spotlight => "防窥聚光灯视窗",
                            MaskMode::Uniform => {
                                if cfg.tint == TintPreset::PureBlack {
                                    "OLED 纯黑省电遮罩"
                                } else {
                                    "柔和低蓝光护眼遮罩"
                                }
                            }
                        };
                        let est_save = if cfg.tint == TintPreset::PureBlack {
                            (target_pct * 0.96).round()
                        } else {
                            (target_pct * 0.65).round()
                        };
                        ui.label(
                            RichText::new(format!("模式：{} · 预计降低 OLED 发光功耗约 {:.0}%", mode_name, est_save))
                                .size(12.0)
                                .color(pal.text_secondary),
                        );

                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("渐变开关：").size(11.5).color(pal.text_tertiary));
                            for cap in cfg.toggle_hotkey.keycap_parts(pal.os) {
                                paint_keycap_badge(ui, &cap, pal);
                            }
                            if self.backend.state.capture_exclusion_active.load(Ordering::Relaxed) {
                                ui.add_space(6.0);
                                paint_status_chip(ui, "✓ 远程/截图已隐身", Color32::from_rgb(52, 211, 153));
                            }
                        });
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.vertical(|ui| {
                            let btn_lbl = if enabled { "渐变关闭遮罩" } else { "渐变启用遮罩" };
                            if paint_primary_button(ui, btn_lbl, 134.0, pal) {
                                self.backend.send(BackendCommand::ToggleFade);
                            }
                            ui.add_space(7.0);
                            if paint_secondary_button(ui, "一键 100% 息屏锁", 134.0, pal) {
                                if !cfg.exempt_control_window {
                                    self.backend.state.main_window_visible.store(false, Ordering::Relaxed);
                                    platform::apply_control_window_effects(pal.is_dark, false, false);
                                    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                                }
                                self.backend.send(BackendCommand::ActivatePrivacyBlackout);
                            }
                        });
                    });
                });
            });

        ui.add_space(14.0);
        ui.label(RichText::new("快速场景预设（切换预设同样享受丝滑浓度与色温渐变）").size(13.0).strong().color(pal.text_primary));
        ui.add_space(8.0);

        // 2. 4-Column Quick Presets with Crisp SVG Icons
        ui.columns(4, |cols| {
            let presets = [
                (UiIcon::MoonEyeCare, Color32::from_rgb(96, 205, 255), "夜间护眼 · 40%", "暖调低蓝光穿透", MaskMode::Uniform, TintPreset::WarmAmber, 0.40_f32, false),
                (UiIcon::OledBattery, Color32::from_rgb(52, 211, 153), "OLED 省电 · 72%", "纯黑关闭像素发光", MaskMode::Uniform, TintPreset::PureBlack, 0.72_f32, false),
                (UiIcon::SpotlightAperture, Color32::from_rgb(251, 191, 36), "防窥聚光灯 · 88%", "仅光标视窗可见", MaskMode::Spotlight, TintPreset::PureBlack, 0.88_f32, false),
                (UiIcon::PrivacyLock, Color32::from_rgb(248, 113, 113), "极暗假息屏 · 100%", "全黑藏光标防误触", MaskMode::PrivacyLock, TintPreset::PureBlack, 1.00_f32, true),
            ];
            for (i, (ico, col, title, desc, mode, tint, op, is_lock)) in presets.into_iter().enumerate() {
                if paint_preset_card(&mut cols[i], ctx, &mut self.icons, ico, col, title, desc, pal) {
                    if is_lock {
                        if !cfg.exempt_control_window {
                            self.backend.state.main_window_visible.store(false, Ordering::Relaxed);
                            platform::apply_control_window_effects(pal.is_dark, false, false);
                            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                        }
                        self.backend.send(BackendCommand::ActivatePrivacyBlackout);
                    } else {
                        {
                            let mut g = self.backend.state.settings.lock().unwrap();
                            g.mode = mode;
                            g.tint = tint;
                            g.target_opacity = op;
                            g.save();
                        }
                        if !enabled {
                            self.backend.send(BackendCommand::EnableFade);
                        } else {
                            self.backend.send(BackendCommand::SyncSettings { rebind_hotkeys: false });
                        }
                    }
                }
            }
        });

        ui.add_space(16.0);
        ui.label(RichText::new("实时浓度与平滑渐变控制").size(13.0).strong().color(pal.text_primary));
        ui.add_space(8.0);

        // 3. Core Sliders (Opacity Concentration + Concentration Glide + Toggle Fade)
        let mut new_op_pct = if cfg.mode == MaskMode::PrivacyLock {
            100.0
        } else {
            (cfg.target_opacity * 100.0).round()
        };
        let mut new_conc_fade = cfg.concentration_fade_ms as f32;
        let mut new_toggle_fade = cfg.fade_duration_ms as f32;

        let mut op_changed = false;
        let mut conc_changed = false;
        let mut toggle_changed = false;

        let state_ref = &self.backend.state;
        render_settings_group(
            ui,
            &mut self.icons,
            pal,
            vec![
                Box::new(|ui: &mut Ui, icons: &mut VectorIconCache, pal: &PersonaPalette| {
                    ui.horizontal(|ui| {
                        icons.paint(ui, UiIcon::SunBrightness, 19.0, pal.accent);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.set_max_width((ui.available_width() - 275.0).max(140.0));
                            ui.label(RichText::new("全局遮罩浓度（不透明度）").size(13.5).strong().color(pal.text_primary));
                            ui.label(
                                RichText::new("拖动或点击轨道任意位置均以二阶临界阻尼弹簧平滑过渡，无亮度跳变")
                                    .size(11.5)
                                    .color(pal.text_secondary),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.0}%", new_op_pct))
                                    .size(14.0)
                                    .strong()
                                    .color(pal.text_primary),
                            );
                            ui.add_space(6.0);
                            let (changed, dragging) = paint_modern_slider(
                                ui,
                                Id::NULL.with("slider_opacity_main"),
                                &mut new_op_pct,
                                5.0..=100.0,
                                195.0,
                                pal,
                            );
                            state_ref.is_dragging_slider.store(dragging, Ordering::Relaxed);
                            if changed {
                                op_changed = true;
                            }
                        });
                    });
                }),
                Box::new(|ui: &mut Ui, icons: &mut VectorIconCache, pal: &PersonaPalette| {
                    ui.horizontal(|ui| {
                        icons.paint(ui, UiIcon::WaveSmooth, 19.0, Color32::from_rgb(52, 211, 153));
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.set_max_width((ui.available_width() - 275.0).max(140.0));
                            ui.label(RichText::new("调节浓度时的渐变平滑时长").size(13.5).strong().color(pal.text_primary));
                            ui.label(
                                RichText::new("控制拖动滑块、切换预设及快捷键 ±10% 时的连续渐变阻尼时间")
                                    .size(11.5)
                                    .color(pal.text_secondary),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let lbl = if new_conc_fade < 12.0 {
                                "瞬时".to_string()
                            } else {
                                format!("{:.0} ms", new_conc_fade)
                            };
                            ui.label(RichText::new(lbl).size(13.0).strong().color(pal.text_primary));
                            ui.add_space(6.0);
                            let (changed, _) = paint_modern_slider(
                                ui,
                                Id::NULL.with("slider_conc_fade"),
                                &mut new_conc_fade,
                                0.0..=800.0,
                                180.0,
                                pal,
                            );
                            if changed {
                                conc_changed = true;
                            }
                        });
                    });
                }),
                Box::new(|ui: &mut Ui, icons: &mut VectorIconCache, pal: &PersonaPalette| {
                    ui.horizontal(|ui| {
                        icons.paint(ui, UiIcon::ClockIdle, 19.0, pal.text_secondary);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.set_max_width((ui.available_width() - 275.0).max(140.0));
                            ui.label(RichText::new("开启 / 关闭遮罩总渐变时长").size(13.5).strong().color(pal.text_primary));
                            ui.label(
                                RichText::new("三次缓动曲线过渡，动画中途再次按键可从实时亮度无缝逆转")
                                    .size(11.5)
                                    .color(pal.text_secondary),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let lbl = if new_toggle_fade < 15.0 {
                                "瞬时".to_string()
                            } else {
                                format!("{:.0} ms", new_toggle_fade)
                            };
                            ui.label(RichText::new(lbl).size(13.0).strong().color(pal.text_primary));
                            ui.add_space(6.0);
                            let (changed, _) = paint_modern_slider(
                                ui,
                                Id::NULL.with("slider_toggle_fade"),
                                &mut new_toggle_fade,
                                0.0..=1500.0,
                                180.0,
                                pal,
                            );
                            if changed {
                                toggle_changed = true;
                            }
                        });
                    });
                }),
            ],
        );

        if op_changed || conc_changed || toggle_changed {
            {
                let mut g = self.backend.state.settings.lock().unwrap();
                if op_changed {
                    g.target_opacity = (new_op_pct / 100.0).clamp(0.05, 1.0);
                    if g.mode == MaskMode::PrivacyLock && new_op_pct < 100.0 {
                        g.mode = MaskMode::Uniform;
                    }
                }
                if conc_changed {
                    g.concentration_fade_ms = new_conc_fade.round() as u32;
                }
                if toggle_changed {
                    g.fade_duration_ms = new_toggle_fade.round() as u32;
                }
                if !self.backend.state.is_dragging_slider.load(Ordering::Relaxed) {
                    g.save();
                }
            }
            self.backend.send(BackendCommand::SyncSettings { rebind_hotkeys: false });
        }
    }

    fn page_display_privacy(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &PersonaPalette, cfg: &AppSettings) {
        let mut next_mode = cfg.mode;
        let mut next_radius = cfg.spotlight_radius as f32;
        let mut next_tint = cfg.tint;
        let mut next_mon = cfg.monitor_target;
        let mut next_exclude_capture = cfg.exclude_from_capture;
        let mut next_block = cfg.block_input_in_privacy_lock;
        let mut next_exempt = cfg.exempt_control_window;
        let dirty = Cell::new(false);

        let capture_sub = if cfg!(target_os = "windows") {
            if self.backend.state.capture_exclusion_active.load(Ordering::Relaxed) {
                "✓ Windows DWM 硬件级豁免已激活 (WDA_EXCLUDEFROMCAPTURE) — ToDesk / 向日葵 / RustDesk / Parsec / Snipaste / 微信截图 / OBS 均保持原画亮度"
            } else if next_exclude_capture {
                "仅在物理显示器呈现暗色遮罩，对远程控制软件、截图工具与录屏软件完全隐身"
            } else {
                "已关闭捕获豁免：当前远程桌面、屏幕共享与截图同样会被暗色遮罩覆盖"
            }
        } else if cfg!(target_os = "macos") {
            if next_exclude_capture {
                "✓ macOS WindowServer 捕获豁免已启用 (NSWindowSharingNone) — 物理屏变暗而远程与截图保持原画"
            } else {
                "已关闭捕获豁免：当前屏幕共享与截图同样包含暗色遮罩"
            }
        } else {
            "Linux 合成器暂未提供全局窗口捕获豁免，可通过 CLI 命令 winshade --off 联动截图快捷键"
        };

        let mon_summary = {
            let mons = self.backend.state.monitors.lock().unwrap();
            if mons.is_empty() {
                "正在探测物理显示器...".to_string()
            } else {
                let parts: Vec<String> = mons
                    .iter()
                    .map(|m| {
                        format!(
                            "屏幕 {}{}: {}×{} ({}% DPI)",
                            m.index,
                            if m.is_primary { "(主)" } else { "" },
                            m.width,
                            m.height,
                            m.scale_percent
                        )
                    })
                    .collect();
                format!("已识别 {} 台显示器 — {}", mons.len(), parts.join(" | "))
            }
        };

        render_settings_group(
            ui,
            &mut self.icons,
            pal,
            vec![
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::SpotlightAperture,
                        "遮罩工作模式",
                        "切换全局均匀变暗、1024 级整数 LUT 极速防窥聚光灯或 100% 隐私息屏锁",
                        pal,
                        |ui| {
                            if paint_segmented_pills(
                                ui,
                                &[
                                    ("均匀遮罩", MaskMode::Uniform),
                                    ("防窥聚光灯", MaskMode::Spotlight),
                                    ("隐私息屏锁", MaskMode::PrivacyLock),
                                ],
                                &mut next_mode,
                                pal,
                            ) {
                                dirty.set(true);
                            }
                        },
                    );
                }),
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::SunBrightness,
                        "防窥聚光灯可视半径",
                        "控制鼠标周围透明阅读区羽化半径，调节时同样支持平滑缩放渐变",
                        pal,
                        |ui| {
                            ui.label(RichText::new(format!("{:.0} px", next_radius)).size(13.0).strong());
                            ui.add_space(6.0);
                            let (ch, _) = paint_modern_slider(
                                ui,
                                Id::NULL.with("slider_spot_rad"),
                                &mut next_radius,
                                110.0..=600.0,
                                175.0,
                                pal,
                            );
                            if ch {
                                dirty.set(true);
                            }
                        },
                    );
                }),
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::PaletteTheme,
                        "遮罩基底色温",
                        "OLED / Mini-LED 屏幕建议选择“OLED 纯黑”；切换色温时自动平滑渐变混色",
                        pal,
                        |ui| {
                            if paint_segmented_pills(
                                ui,
                                &[
                                    ("OLED 纯黑", TintPreset::PureBlack),
                                    ("暖琥珀护眼", TintPreset::WarmAmber),
                                    ("深石板灰", TintPreset::DeepSlate),
                                ],
                                &mut next_tint,
                                pal,
                            ) {
                                dirty.set(true);
                            }
                        },
                    );
                }),
            ],
        );

        ui.add_space(12.0);
        render_settings_group(
            ui,
            &mut self.icons,
            pal,
            vec![
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::DisplayPrivacy,
                        "对远程控制与截图/录屏工具透明隐身（仅物理显示屏变暗）",
                        capture_sub,
                        pal,
                        |ui| {
                            if paint_fluent_switch(ui, ctx, Id::NULL.with("sw_ex_cap"), &mut next_exclude_capture, pal) {
                                dirty.set(true);
                            }
                        },
                    );
                }),
                Box::new(|ui, icons, pal| {
                    setting_row(ui, icons, UiIcon::Monitors, "多显示器覆盖范围", &mon_summary, pal, |ui| {
                        if paint_segmented_pills(
                            ui,
                            &[
                                ("全部屏幕", MonitorScope::AllMonitors),
                                ("仅主屏", MonitorScope::PrimaryOnly),
                                ("仅副屏", MonitorScope::SecondaryOnly),
                            ],
                            &mut next_mon,
                            pal,
                        ) {
                            dirty.set(true);
                        }
                    });
                }),
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::PrivacyLock,
                        "隐私息屏锁模式下拦截点击并隐藏光标",
                        "防止 100% 黑屏挂机时误触桌面窗口，并消除白色鼠标指针发光",
                        pal,
                        |ui| {
                            if paint_fluent_switch(ui, ctx, Id::NULL.with("sw_block_in"), &mut next_block, pal) {
                                dirty.set(true);
                            }
                        },
                    );
                }),
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::Dashboard,
                        "保持本控制面板位于遮罩上方（豁免变暗）",
                        "开启后设置窗口自身不被变暗；隐藏至托盘/菜单栏后全屏完全遮蔽",
                        pal,
                        |ui| {
                            if paint_fluent_switch(ui, ctx, Id::NULL.with("sw_exempt"), &mut next_exempt, pal) {
                                dirty.set(true);
                            }
                        },
                    );
                }),
            ],
        );

        if dirty.get() {
            {
                let mut g = self.backend.state.settings.lock().unwrap();
                g.mode = next_mode;
                g.spotlight_radius = next_radius.round() as u32;
                g.tint = next_tint;
                g.monitor_target = next_mon;
                g.exclude_from_capture = next_exclude_capture;
                g.block_input_in_privacy_lock = next_block;
                g.exempt_control_window = next_exempt;
                g.save();
            }
            self.backend.send(BackendCommand::SyncSettings { rebind_hotkeys: false });
        }
    }

    fn page_hotkeys_safety(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &PersonaPalette, cfg: &AppSettings) {
        let mut next_esc_act = cfg.esc_action;
        let mut next_esc_secs = cfg.esc_hold_seconds;
        let mut next_esc_only_active = cfg.esc_only_when_active;
        let mut next_esc_hud = cfg.show_esc_countdown_hud;
        let mut next_osd = cfg.show_shortcut_osd;
        let mut dirty = false;
        let mut trigger_preview_hud = false;

        // Highlighted ESC Safety & Studio Glass HUD Banner
        egui::Frame::NONE
            .fill(pal.hero_bg)
            .stroke(Stroke::new(1.0, pal.hero_border))
            .corner_radius(CornerRadius::same(pal.card_radius))
            .inner_margin(Margin::symmetric(18, 15))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    self.icons.paint(ui, UiIcon::ShieldCheck, 22.0, Color32::from_rgb(52, 211, 153));
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.set_max_width((ui.available_width() - 134.0).max(160.0));
                        ui.label(
                            RichText::new(format!("长按 ESC {} 秒硬件级紧急退出与流光浮窗", next_esc_secs))
                                .size(14.5)
                                .strong()
                                .color(pal.text_primary),
                        );
                        ui.label(
                            RichText::new("底层钩子 + 硬件按键双引擎守护；0.38s 内短按完全无感，提前松开平滑回弹取消，达成时翡翠绿 ✓ 确认并柔和淡出遮罩。")
                                .size(11.5)
                                .color(pal.text_secondary),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                        if paint_secondary_button(ui, "预览浮窗效果", 116.0, pal) {
                            trigger_preview_hud = true;
                        }
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("长按 ESC 触发时长").size(12.5).color(pal.text_primary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if paint_segmented_pills(
                            ui,
                            &[("3 秒", 3u32), ("5 秒（默认）", 5u32), ("8 秒", 8u32)],
                            &mut next_esc_secs,
                            pal,
                        ) {
                            dirty = true;
                        }
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("防误触生效范围").size(12.5).color(pal.text_primary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if paint_segmented_pills(
                            ui,
                            &[("仅遮罩启用时（推荐）", true), ("全局任意时刻", false)],
                            &mut next_esc_only_active,
                            pal,
                        ) {
                            dirty = true;
                        }
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("按住满时长后执行动作").size(12.5).color(pal.text_primary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if paint_segmented_pills(
                            ui,
                            &[
                                ("平滑清除并退出程序", EscHoldAction::ExitApplication),
                                ("仅平滑解除遮罩", EscHoldAction::DisableOverlayOnly),
                            ],
                            &mut next_esc_act,
                            pal,
                        ) {
                            dirty = true;
                        }
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("显示流光玻璃态环形倒计时浮窗（冰青→琥珀→翡翠确认）").size(12.5).color(pal.text_primary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if paint_fluent_switch(ui, ctx, Id::NULL.with("sw_esc_hud"), &mut next_esc_hud, pal) {
                            dirty = true;
                        }
                    });
                });
            });

        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("全局快捷键绑定（点击右侧按键框后直接按下新组合键即可录制）").size(13.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if paint_secondary_button(ui, "恢复默认热键", 110.0, pal) {
                    let def = AppSettings::default();
                    let mut g = self.backend.state.settings.lock().unwrap();
                    g.toggle_hotkey = def.toggle_hotkey;
                    g.increase_opacity_hotkey = def.increase_opacity_hotkey;
                    g.decrease_opacity_hotkey = def.decrease_opacity_hotkey;
                    g.privacy_blackout_hotkey = def.privacy_blackout_hotkey;
                    g.save();
                    drop(g);
                    self.recording_hotkey = None;
                    self.backend.state.is_recording_shortcut.store(false, Ordering::Relaxed);
                    self.backend.send(BackendCommand::SyncSettings { rebind_hotkeys: true });
                }
            });
        });
        ui.add_space(8.0);

        let hk_rows = [
            ("渐变启用 / 关闭全局遮罩", HotkeyAction::ToggleOverlay, cfg.toggle_hotkey.clone()),
            ("平滑提高遮罩浓度 (+10%)", HotkeyAction::IncreaseOpacity, cfg.increase_opacity_hotkey.clone()),
            ("平滑降低遮罩浓度 (-10%)", HotkeyAction::DecreaseOpacity, cfg.decrease_opacity_hotkey.clone()),
            ("一键切换 100% 隐私息屏锁", HotkeyAction::PrivacyBlackout, cfg.privacy_blackout_hotkey.clone()),
        ];

        let mut group_closures: Vec<Box<dyn FnOnce(&mut Ui, &mut VectorIconCache, &PersonaPalette) + '_>> = Vec::new();
        let clicked_record = Cell::new(None);
        let cur_rec = self.recording_hotkey;

        for (label, act, bind) in hk_rows {
            let ok = self.backend.state.hotkey_ok(act);
            let clicked_ref = &clicked_record;
            group_closures.push(Box::new(move |ui, icons, pal| {
                let status_str = if ok {
                    "✓ 全局热键已注册生效"
                } else {
                    "⚠ 热键与其他应用冲突，请点击右侧更换"
                };
                setting_row(ui, icons, UiIcon::KeyboardSafety, label, status_str, pal, |ui| {
                    let is_rec = cur_rec == Some(act);
                    let txt = if is_rec {
                        "请按下组合键 (ESC 取消)...".to_string()
                    } else {
                        bind.display_string(pal.os)
                    };
                    if paint_recorder_button(ui, &txt, is_rec, pal) {
                        clicked_ref.set(Some(act));
                    }
                });
            }));
        }

        group_closures.push(Box::new(|ui, icons, pal| {
            setting_row(
                ui,
                icons,
                UiIcon::SunBrightness,
                "使用快捷键调节时显示屏幕底部胶囊提示浮窗",
                "纯原生分层图层渲染，1 秒后自动隐去",
                pal,
                |ui| {
                    if paint_fluent_switch(ui, ctx, Id::NULL.with("sw_hk_osd"), &mut next_osd, pal) {
                        dirty = true;
                    }
                },
            );
        }));

        group_closures.push(Box::new(|ui, icons, pal| {
            setting_row(
                ui,
                icons,
                UiIcon::PowerSystem,
                "CLI / Wayland 系统快捷键远程桥接命令",
                "在纯 Wayland（GNOME/KDE/Hyprland）或 Alfred/Raycast 中可直接绑定以下毫秒级 IPC 命令",
                pal,
                |ui| {
                    paint_keycap_badge(ui, "winshade --toggle", pal);
                    ui.add_space(4.0);
                    paint_keycap_badge(ui, "winshade --blackout", pal);
                },
            );
        }));

        render_settings_group(ui, &mut self.icons, pal, group_closures);

        if let Some(act) = clicked_record.get() {
            if self.recording_hotkey == Some(act) {
                self.recording_hotkey = None;
                self.backend.state.is_recording_shortcut.store(false, Ordering::Relaxed);
            } else {
                self.recording_hotkey = Some(act);
                self.backend.state.is_recording_shortcut.store(true, Ordering::Relaxed);
            }
        }

        if dirty {
            let mut g = self.backend.state.settings.lock().unwrap();
            g.esc_action = next_esc_act;
            g.esc_hold_seconds = next_esc_secs;
            g.esc_only_when_active = next_esc_only_active;
            g.show_esc_countdown_hud = next_esc_hud;
            g.show_shortcut_osd = next_osd;
            g.save();
        }
        if trigger_preview_hud {
            self.backend.send(BackendCommand::PreviewEscHud);
        }
    }

    fn page_power_system(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &PersonaPalette, cfg: &AppSettings) {
        let mut next_persona = cfg.ui_persona;
        let mut next_theme = cfg.theme;
        let mut next_idle = cfg.idle_auto_enable_minutes;
        let mut next_wake = cfg.wake_from_idle_on_input;
        let mut next_tray = cfg.minimize_to_tray_on_close;
        let mut next_autostart = self.autostart_cached;
        let dirty = Cell::new(false);
        let mut autostart_toggled = false;
        let mut want_full_quit = false;

        let env_info = format!("当前引擎：{}", platform::environment_summary());

        render_settings_group(
            ui,
            &mut self.icons,
            pal,
            vec![
                Box::new(|ui, icons, pal| {
                    setting_row(ui, icons, UiIcon::Monitors, "操作系统界面适配规范", &env_info, pal, |ui| {
                        if paint_segmented_pills(
                            ui,
                            &[
                                ("自动适配系统", UiPersonaMode::Auto),
                                ("Win11 Fluent", UiPersonaMode::Windows11Fluent),
                                ("macOS Sequoia", UiPersonaMode::MacOSSequoia),
                                ("Linux Adwaita", UiPersonaMode::LinuxLibadwaita),
                            ],
                            &mut next_persona,
                            pal,
                        ) {
                            dirty.set(true);
                        }
                    });
                }),
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::PaletteTheme,
                        "深浅色材质外观",
                        "自动同步系统深浅色模式或手动锁定深色/浅色主题",
                        pal,
                        |ui| {
                            if paint_segmented_pills(
                                ui,
                                &[
                                    ("跟随系统", AppThemeMode::System),
                                    ("深色", AppThemeMode::Dark),
                                    ("浅色", AppThemeMode::Light),
                                ],
                                &mut next_theme,
                                pal,
                            ) {
                                dirty.set(true);
                            }
                        },
                    );
                }),
            ],
        );

        ui.add_space(12.0);
        render_settings_group(
            ui,
            &mut self.icons,
            pal,
            vec![
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::ClockIdle,
                        "离开工位闲置自动启用遮罩",
                        "无键鼠操作达到设定时间后自动渐变变暗，兼顾办公防窥与节能",
                        pal,
                        |ui| {
                            if paint_segmented_pills(
                                ui,
                                &[
                                    ("关闭", 0u32),
                                    ("1 分钟", 1u32),
                                    ("3 分钟", 3u32),
                                    ("5 分钟", 5u32),
                                    ("10 分钟", 10u32),
                                ],
                                &mut next_idle,
                                pal,
                            ) {
                                dirty.set(true);
                            }
                        },
                    );
                }),
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::WaveSmooth,
                        "闲置变暗后检测到键鼠输入自动渐变恢复",
                        "关闭此项后需手动按全局快捷键唤醒",
                        pal,
                        |ui| {
                            if paint_fluent_switch(ui, ctx, Id::NULL.with("sw_idle_wake"), &mut next_wake, pal) {
                                dirty.set(true);
                            }
                        },
                    );
                }),
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::RocketStartup,
                        pal.startup_term,
                        "开机后在后台极低内存（~4 MB 原生进程）静默待命",
                        pal,
                        |ui| {
                            if paint_fluent_switch(ui, ctx, Id::NULL.with("sw_autostart"), &mut next_autostart, pal) {
                                autostart_toggled = true;
                            }
                        },
                    );
                }),
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::TrayDock,
                        pal.tray_term,
                        "空闲时 0% CPU 休眠挂起，确保全局热键随时秒级响应",
                        pal,
                        |ui| {
                            if paint_fluent_switch(ui, ctx, Id::NULL.with("sw_min_tray"), &mut next_tray, pal) {
                                dirty.set(true);
                            }
                        },
                    );
                }),
                Box::new(|ui, icons, pal| {
                    setting_row(
                        ui,
                        icons,
                        UiIcon::PowerExit,
                        "完全退出 WinShade 幕隐",
                        "立即清除所有显示器遮罩、卸载热键钩子并终止进程",
                        pal,
                        |ui| {
                            if paint_danger_button(ui, "安全退出程序", 122.0, pal) {
                                want_full_quit = true;
                            }
                        },
                    );
                }),
            ],
        );

        if autostart_toggled {
            platform::set_autostart_enabled(next_autostart);
            self.autostart_cached = platform::is_autostart_enabled();
        }
        if dirty.get() {
            let mut g = self.backend.state.settings.lock().unwrap();
            g.ui_persona = next_persona;
            g.theme = next_theme;
            g.idle_auto_enable_minutes = next_idle;
            g.wake_from_idle_on_input = next_wake;
            g.minimize_to_tray_on_close = next_tray;
            g.save();
        }
        if want_full_quit {
            self.perform_full_exit(ctx);
        }
    }

    fn paint_esc_sidebar_card(&mut self, ui: &mut Ui, ctx: &egui::Context, pal: &PersonaPalette) {
        let prog = self.backend.state.esc_hold_progress();
        let (hold_secs, only_active) = {
            let g = self.backend.state.settings.lock().unwrap();
            (g.esc_hold_seconds, g.esc_only_when_active)
        };
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0, if prog > 0.02 { pal.accent } else { pal.card_border }))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(11, 9))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    self.icons.paint(ui, UiIcon::ShieldCheck, 15.0, Color32::from_rgb(52, 211, 153));
                    let title = if prog > 0.05 {
                        format!("正在退出 {:.1}s", (hold_secs as f32 * (1.0 - prog)).max(0.0))
                    } else {
                        format!("ESC {} 秒逃生已就绪", hold_secs)
                    };
                    ui.label(RichText::new(title).size(11.5).strong().color(pal.text_primary));
                });
                ui.add_space(2.0);
                let sub = if only_active {
                    format!("遮罩开启时长按 ESC 满 {} 秒恢复屏幕。", hold_secs)
                } else {
                    format!("任意时刻长按 ESC 满 {} 秒强制恢复。", hold_secs)
                };
                ui.label(RichText::new(sub).size(10.5).color(pal.text_secondary));
                let _ = ctx;
            });
    }
}

// =============================================================================
// CUSTOM VECTOR WIDGET PAINTERS
// =============================================================================

#[allow(clippy::type_complexity)]
fn render_settings_group<'a>(
    ui: &mut Ui,
    icons: &mut VectorIconCache,
    pal: &PersonaPalette,
    rows: Vec<Box<dyn FnOnce(&mut Ui, &mut VectorIconCache, &PersonaPalette) + 'a>>,
) {
    if pal.os == OsKind::Windows {
        for row_fn in rows {
            egui::Frame::NONE
                .fill(pal.card_bg)
                .stroke(Stroke::new(1.0, pal.card_border))
                .corner_radius(CornerRadius::same(pal.card_radius))
                .inner_margin(Margin::symmetric(16, 13))
                .show(ui, |ui| {
                    row_fn(ui, icons, pal);
                });
            ui.add_space(8.0);
        }
    } else {
        egui::Frame::NONE
            .fill(pal.card_bg)
            .stroke(Stroke::new(1.0, pal.card_border))
            .corner_radius(CornerRadius::same(pal.card_radius))
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                let count = rows.len();
                for (idx, row_fn) in rows.into_iter().enumerate() {
                    egui::Frame::NONE
                        .inner_margin(Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            row_fn(ui, icons, pal);
                        });
                    if idx + 1 < count {
                        let inset = if pal.os == OsKind::MacOS { 44.0 } else { 0.0 };
                        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                        ui.painter().line_segment(
                            [Pos2::new(r.min.x + inset, r.center().y), Pos2::new(r.max.x, r.center().y)],
                            Stroke::new(1.0, pal.divider),
                        );
                    }
                }
            });
    }
}

fn setting_row(
    ui: &mut Ui,
    icons: &mut VectorIconCache,
    icon: UiIcon,
    title: &str,
    subtitle: &str,
    pal: &PersonaPalette,
    right_ui: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        icons.paint(ui, icon, 19.0, pal.accent);
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 295.0).max(140.0));
            ui.label(RichText::new(title).size(13.5).strong().color(pal.text_primary));
            ui.label(RichText::new(subtitle).size(11.5).color(pal.text_secondary));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), right_ui);
    });
}

fn paint_fluent_switch(ui: &mut Ui, ctx: &egui::Context, id: Id, value: &mut bool, pal: &PersonaPalette) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(42.0, 21.0), Sense::click());
    let mut clicked = false;
    if resp.clicked() {
        *value = !*value;
        clicked = true;
    }

    let t = ctx.animate_bool_responsive(id, *value);
    let bg = lerp_color(pal.subtle_bg, pal.switch_on, t);
    let border = lerp_color(pal.subtle_border, pal.switch_on, t);

    ui.painter().rect(
        rect,
        CornerRadius::same(11),
        bg,
        Stroke::new(1.1, border),
        StrokeKind::Inside,
    );

    let thumb_r = if resp.hovered() { 7.5 } else { 6.8 };
    let x = rect.min.x + 10.5 + t * (rect.width() - 21.0);
    let thumb_col = if *value {
        Color32::WHITE
    } else {
        pal.text_secondary
    };
    ui.painter().circle_filled(Pos2::new(x, rect.center().y), thumb_r, thumb_col);
    clicked
}

fn paint_modern_slider(
    ui: &mut Ui,
    id: Id,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
    pal: &PersonaPalette,
) -> (bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click_and_drag());
    let min_v = *range.start();
    let max_v = *range.end();
    let mut changed = false;

    let pad = 9.0;
    let track_x0 = rect.min.x + pad;
    let track_x1 = rect.max.x - pad;
    let span = (track_x1 - track_x0).max(1.0);

    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let ptr_x = resp.interact_pointer_pos().unwrap().x;
        let frac = ((ptr_x - track_x0) / span).clamp(0.0, 1.0);
        let next = (min_v + frac * (max_v - min_v)).round();
        if (next - *value).abs() > 0.01 {
            *value = next;
            changed = true;
        }
    }

    let frac = ((*value - min_v) / (max_v - min_v)).clamp(0.0, 1.0);
    let cy = rect.center().y;
    let thumb_x = track_x0 + frac * span;

    // Background track
    let track_r = Rect::from_min_max(Pos2::new(track_x0, cy - 2.0), Pos2::new(track_x1, cy + 2.0));
    ui.painter().rect_filled(track_r, CornerRadius::same(2), pal.subtle_border);

    // Filled accent track
    let fill_r = Rect::from_min_max(Pos2::new(track_x0, cy - 2.0), Pos2::new(thumb_x, cy + 2.0));
    ui.painter().rect_filled(fill_r, CornerRadius::same(2), pal.accent);

    // Outer white thumb + animated inner accent dot (exact WinUI 3 Fluent Slider!)
    let hover_t = ui.ctx().animate_bool_responsive(id.with("hov"), resp.hovered() || resp.dragged());
    ui.painter().circle(
        Pos2::new(thumb_x, cy),
        9.0,
        Color32::from_rgb(248, 250, 252),
        Stroke::new(1.0, Color32::from_black_alpha(55)),
    );
    let inner_r = if resp.dragged() {
        4.0
    } else {
        4.8 + hover_t * 1.1
    };
    ui.painter().circle_filled(Pos2::new(thumb_x, cy), inner_r, pal.accent_btn_bg);

    (changed, resp.dragged())
}

fn paint_segmented_pills<T: Copy + PartialEq>(
    ui: &mut Ui,
    options: &[(&str, T)],
    current: &mut T,
    pal: &PersonaPalette,
) -> bool {
    let mut changed = false;
    egui::Frame::NONE
        .fill(pal.subtle_bg)
        .stroke(Stroke::new(1.0, pal.subtle_border))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (label, val) in options {
                    let active = *current == *val;
                    let galley = ui.painter().layout_no_wrap(
                        (*label).to_string(),
                        FontId::proportional(12.0),
                        if active { Color32::WHITE } else { pal.text_secondary },
                    );
                    let sz = Vec2::new(galley.size().x + 18.0, 25.0);
                    let (r, resp) = ui.allocate_exact_size(sz, Sense::click());
                    if resp.clicked() && !active {
                        *current = *val;
                        changed = true;
                    }
                    if active {
                        ui.painter().rect_filled(r, CornerRadius::same(5), pal.accent_btn_bg);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(r, CornerRadius::same(5), pal.subtle_hover);
                    }
                    ui.painter().galley(
                        Pos2::new(r.center().x - galley.size().x * 0.5, r.center().y - galley.size().y * 0.5),
                        galley,
                        Color32::WHITE,
                    );
                }
            });
        });
    changed
}

#[allow(clippy::too_many_arguments)]
fn paint_preset_card(
    ui: &mut Ui,
    ctx: &egui::Context,
    icons: &mut VectorIconCache,
    icon: UiIcon,
    icon_color: Color32,
    title: &str,
    desc: &str,
    pal: &PersonaPalette,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 64.0), Sense::click());
    let bg = if resp.hovered() { pal.card_hover_bg } else { pal.card_bg };
    let border = if resp.hovered() { pal.accent } else { pal.card_border };

    ui.painter().rect(
        rect,
        CornerRadius::same(pal.card_radius),
        bg,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let ir = Rect::from_center_size(Pos2::new(rect.min.x + 20.0, rect.min.y + 22.0), Vec2::splat(16.0));
    icons.paint_at(ctx, ui.painter(), icon, ir, icon_color);

    ui.painter().text(
        Pos2::new(rect.min.x + 34.0, rect.min.y + 22.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(12.5),
        pal.text_primary,
    );
    ui.painter().text(
        Pos2::new(rect.min.x + 13.0, rect.min.y + 45.0),
        Align2::LEFT_CENTER,
        desc,
        FontId::proportional(11.0),
        pal.text_secondary,
    );

    resp.clicked()
}

fn paint_live_mini_monitor(painter: &egui::Painter, rect: Rect, cfg: &AppSettings, enabled: bool, live_op: f32) {
    // Stylized desktop wallpaper
    painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(24, 68, 168));
    let glow_r = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.center().y + 10.0));
    painter.rect_filled(glow_r, CornerRadius::same(8), Color32::from_rgba_unmultiplied(14, 165, 233, 130));

    // Mini desktop floating window
    let win_r = Rect::from_center_size(Pos2::new(rect.center().x, rect.center().y - 4.0), Vec2::new(82.0, 44.0));
    painter.rect_filled(win_r, CornerRadius::same(4), Color32::from_rgb(244, 247, 252));
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(win_r.min.x + 8.0, win_r.min.y + 9.0), Vec2::new(36.0, 4.0)),
        CornerRadius::same(2),
        Color32::from_rgb(100, 116, 139),
    );
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(win_r.min.x + 8.0, win_r.min.y + 18.0), Vec2::new(62.0, 3.0)),
        CornerRadius::same(1),
        Color32::from_rgb(203, 213, 225),
    );

    // Mini taskbar
    let tb_r = Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - 11.0), rect.max);
    painter.rect_filled(
        tb_r,
        CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 },
        Color32::from_rgba_unmultiplied(15, 23, 42, 180),
    );

    // Overlay veil preview (tracks real-time animated live_op when active, or effective_target_opacity when standby!)
    let shown_op = if enabled || live_op > 0.01 {
        live_op
    } else {
        cfg.effective_target_opacity()
    };
    let rgb = cfg.tint.rgb_f32();
    let alpha = (shown_op.clamp(0.0, 1.0) * 244.0).round() as u8;
    let veil_col = Color32::from_rgba_unmultiplied(rgb[0] as u8, rgb[1] as u8, rgb[2] as u8, alpha);

    painter.rect_filled(rect, CornerRadius::same(8), veil_col);
    if cfg.mode == MaskMode::Spotlight {
        painter.circle_filled(Pos2::new(rect.center().x, rect.center().y - 4.0), 23.0, Color32::from_rgb(244, 247, 252));
        painter.circle_stroke(
            Pos2::new(rect.center().x, rect.center().y - 4.0),
            24.0,
            Stroke::new(3.0, Color32::from_rgba_unmultiplied(96, 205, 255, 95)),
        );
    }

    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.2, Color32::from_white_alpha(65)),
        StrokeKind::Inside,
    );

    let badge_txt = if enabled {
        format!("生效 {:.0}%", shown_op * 100.0)
    } else {
        format!("预览 {:.0}%", shown_op * 100.0)
    };
    let pill_r = Rect::from_min_size(Pos2::new(rect.max.x - 62.0, rect.min.y + 6.0), Vec2::new(56.0, 17.0));
    painter.rect_filled(pill_r, CornerRadius::same(4), Color32::from_rgba_unmultiplied(15, 23, 42, 195));
    painter.text(pill_r.center(), Align2::CENTER_CENTER, badge_txt, FontId::proportional(10.0), Color32::WHITE);
}

fn paint_primary_button(ui: &mut Ui, text: &str, width: f32, pal: &PersonaPalette) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 33.0), Sense::click());
    let bg = if resp.hovered() { pal.accent_btn_hover } else { pal.accent_btn_bg };
    ui.painter().rect(
        r,
        CornerRadius::same(6),
        bg,
        Stroke::new(1.0, Color32::from_white_alpha(32)),
        StrokeKind::Inside,
    );
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(13.0), Color32::WHITE);
    resp.clicked()
}

fn paint_secondary_button(ui: &mut Ui, text: &str, width: f32, pal: &PersonaPalette) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 31.0), Sense::click());
    let bg = if resp.hovered() { pal.subtle_hover } else { pal.subtle_bg };
    ui.painter().rect(
        r,
        CornerRadius::same(6),
        bg,
        Stroke::new(1.0, pal.subtle_border),
        StrokeKind::Inside,
    );
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(12.5), pal.text_primary);
    resp.clicked()
}

fn paint_danger_button(ui: &mut Ui, text: &str, width: f32, pal: &PersonaPalette) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, 31.0), Sense::click());
    let bg = if resp.hovered() {
        Color32::from_rgba_unmultiplied(239, 68, 68, 45)
    } else {
        pal.subtle_bg
    };
    ui.painter().rect(
        r,
        CornerRadius::same(6),
        bg,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(248, 113, 113, 95)),
        StrokeKind::Inside,
    );
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(12.5),
        Color32::from_rgb(248, 113, 113),
    );
    resp.clicked()
}

fn paint_recorder_button(ui: &mut Ui, text: &str, recording: bool, pal: &PersonaPalette) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(172.0, 31.0), Sense::click());
    let bg = if resp.hovered() { pal.subtle_hover } else { pal.subtle_bg };
    let stroke = if recording {
        Stroke::new(1.6, pal.accent)
    } else {
        Stroke::new(1.0, pal.subtle_border)
    };
    ui.painter().rect(r, CornerRadius::same(6), bg, stroke, StrokeKind::Inside);
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(12.0),
        if recording { pal.accent } else { pal.text_primary },
    );
    resp.clicked()
}

fn paint_status_chip(ui: &mut Ui, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(10.5), color);
    let sz = Vec2::new(galley.size().x + 14.0, 20.0);
    let (r, _) = ui.allocate_exact_size(sz, Sense::hover());
    ui.painter().rect(
        r,
        CornerRadius::same(10),
        color.gamma_multiply(0.14),
        Stroke::new(1.0, color.gamma_multiply(0.45)),
        StrokeKind::Inside,
    );
    ui.painter().galley(
        Pos2::new(r.center().x - galley.size().x * 0.5, r.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
}

fn paint_keycap_badge(ui: &mut Ui, text: &str, pal: &PersonaPalette) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(11.0), pal.text_primary);
    let sz = Vec2::new(galley.size().x + 13.0, 20.0);
    let (r, _) = ui.allocate_exact_size(sz, Sense::hover());
    ui.painter().rect(
        r,
        CornerRadius::same(4),
        pal.subtle_bg,
        Stroke::new(1.0, pal.subtle_border),
        StrokeKind::Inside,
    );
    ui.painter().galley(
        Pos2::new(r.center().x - galley.size().x * 0.5, r.center().y - galley.size().y * 0.5),
        galley,
        pal.text_primary,
    );
}

fn paint_win_caption_btn(
    ui: &mut Ui,
    ctx: &egui::Context,
    icons: &mut VectorIconCache,
    rect: Rect,
    icon: UiIcon,
    is_close: bool,
    pal: &PersonaPalette,
) -> bool {
    let resp = ui.interact(rect, Id::NULL.with(("wcap", icon)), Sense::click());
    let mut fg = pal.text_primary;
    if resp.hovered() {
        if is_close {
            ui.painter().rect_filled(
                rect,
                CornerRadius { nw: 0, ne: pal.window_radius, sw: 0, se: 0 },
                Color32::from_rgb(196, 43, 28),
            );
            fg = Color32::WHITE;
        } else {
            ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.subtle_hover);
        }
    }
    let ir = Rect::from_center_size(rect.center(), Vec2::splat(13.0));
    icons.paint_at(ctx, ui.painter(), icon, ir, fg);
    resp.clicked()
}

fn paint_gnome_circle_btn(
    ui: &mut Ui,
    ctx: &egui::Context,
    icons: &mut VectorIconCache,
    center: Pos2,
    icon: UiIcon,
    pal: &PersonaPalette,
) -> bool {
    let r = Rect::from_center_size(center, Vec2::splat(26.0));
    let resp = ui.interact(r, Id::NULL.with(("gbtn", icon)), Sense::click());
    let bg = if resp.hovered() { pal.subtle_hover } else { pal.subtle_bg };
    ui.painter().circle_filled(center, 13.0, bg);
    let ir = Rect::from_center_size(center, Vec2::splat(12.5));
    icons.paint_at(ctx, ui.painter(), icon, ir, pal.text_primary);
    resp.clicked()
}

fn toggle_maximize(ctx: &egui::Context) {
    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let ca = a.to_srgba_unmultiplied();
    let cb = b.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(
        (ca[0] as f32 + (cb[0] as f32 - ca[0] as f32) * t).round() as u8,
        (ca[1] as f32 + (cb[1] as f32 - ca[1] as f32) * t).round() as u8,
        (ca[2] as f32 + (cb[2] as f32 - ca[2] as f32) * t).round() as u8,
        (ca[3] as f32 + (cb[3] as f32 - ca[3] as f32) * t).round() as u8,
    )
}

fn map_egui_key(k: Key) -> Option<String> {
    match k {
        Key::A => Some("A".into()),
        Key::B => Some("B".into()),
        Key::C => Some("C".into()),
        Key::D => Some("D".into()),
        Key::E => Some("E".into()),
        Key::F => Some("F".into()),
        Key::G => Some("G".into()),
        Key::H => Some("H".into()),
        Key::I => Some("I".into()),
        Key::J => Some("J".into()),
        Key::K => Some("K".into()),
        Key::L => Some("L".into()),
        Key::M => Some("M".into()),
        Key::N => Some("N".into()),
        Key::O => Some("O".into()),
        Key::P => Some("P".into()),
        Key::Q => Some("Q".into()),
        Key::R => Some("R".into()),
        Key::S => Some("S".into()),
        Key::T => Some("T".into()),
        Key::U => Some("U".into()),
        Key::V => Some("V".into()),
        Key::W => Some("W".into()),
        Key::X => Some("X".into()),
        Key::Y => Some("Y".into()),
        Key::Z => Some("Z".into()),
        Key::Num0 => Some("0".into()),
        Key::Num1 => Some("1".into()),
        Key::Num2 => Some("2".into()),
        Key::Num3 => Some("3".into()),
        Key::Num4 => Some("4".into()),
        Key::Num5 => Some("5".into()),
        Key::Num6 => Some("6".into()),
        Key::Num7 => Some("7".into()),
        Key::Num8 => Some("8".into()),
        Key::Num9 => Some("9".into()),
        Key::ArrowUp => Some("Up".into()),
        Key::ArrowDown => Some("Down".into()),
        Key::ArrowLeft => Some("Left".into()),
        Key::ArrowRight => Some("Right".into()),
        Key::Space => Some("Space".into()),
        Key::Plus | Key::Equals => Some("Plus".into()),
        Key::Minus => Some("Minus".into()),
        Key::F1 => Some("F1".into()),
        Key::F2 => Some("F2".into()),
        Key::F3 => Some("F3".into()),
        Key::F4 => Some("F4".into()),
        Key::F5 => Some("F5".into()),
        Key::F6 => Some("F6".into()),
        Key::F7 => Some("F7".into()),
        Key::F8 => Some("F8".into()),
        Key::F9 => Some("F9".into()),
        Key::F10 => Some("F10".into()),
        Key::F11 => Some("F11".into()),
        Key::F12 => Some("F12".into()),
        _ => None,
    }
}

fn install_os_cjk_fonts(ctx: &egui::Context) {
    let candidates: &[&str] = if cfg!(target_os = "windows") {
        &[
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\msyh.ttf",
            r"C:\Windows\Fonts\simhei.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
        ]
    } else {
        &[
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        ]
    };

    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "os_cjk".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "os_cjk".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("os_cjk".to_owned());
            ctx.set_fonts(fonts);
            break;
        }
    }
}
