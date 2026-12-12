use eframe::egui::Color32;
use crate::config::{AppThemeMode, OsKind};
use crate::platform;

#[derive(Debug, Clone, Copy)]
pub struct PersonaPalette {
    pub os: OsKind,
    pub is_dark: bool,
    pub window_bg: Color32,
    pub sidebar_or_header_bg: Color32,
    pub content_bg: Color32,
    pub card_bg: Color32,
    pub card_hover_bg: Color32,
    pub card_border: Color32,
    pub hero_bg: Color32,
    pub hero_border: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_tertiary: Color32,
    pub accent: Color32,
    pub accent_btn_bg: Color32,
    pub accent_btn_hover: Color32,
    pub subtle_bg: Color32,
    pub subtle_hover: Color32,
    pub subtle_border: Color32,
    pub divider: Color32,
    pub switch_on: Color32,
    pub window_radius: u8,
    pub card_radius: u8,
    pub badge_name: &'static str,
    pub tray_term: &'static str,
    pub startup_term: &'static str,
}

impl PersonaPalette {
    pub fn resolve(os: OsKind, theme: AppThemeMode) -> Self {
        let is_dark = match theme {
            AppThemeMode::Dark => true,
            AppThemeMode::Light => false,
            AppThemeMode::System => platform::is_system_dark_mode(),
        };
        match os {
            OsKind::Windows => Self::windows11(is_dark),
            OsKind::MacOS => Self::macos(is_dark),
            OsKind::Linux => Self::linux_adwaita(is_dark),
        }
    }

    fn windows11(dark: bool) -> Self {
        if dark {
            Self {
                os: OsKind::Windows,
                is_dark: true,
                window_bg: Color32::from_rgba_unmultiplied(20, 24, 33, 242),
                sidebar_or_header_bg: Color32::from_rgba_unmultiplied(16, 20, 28, 190),
                content_bg: Color32::from_rgba_unmultiplied(26, 31, 42, 235),
                card_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                card_hover_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 26),
                card_border: Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                hero_bg: Color32::from_rgba_unmultiplied(25, 42, 68, 190),
                hero_border: Color32::from_rgba_unmultiplied(96, 205, 255, 86),
                text_primary: Color32::from_rgb(245, 247, 250),
                text_secondary: Color32::from_rgb(168, 179, 198),
                text_tertiary: Color32::from_rgb(122, 134, 154),
                accent: Color32::from_rgb(96, 205, 255),
                accent_btn_bg: Color32::from_rgb(0, 120, 212),
                accent_btn_hover: Color32::from_rgb(26, 136, 224),
                subtle_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                subtle_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                subtle_border: Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                divider: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                switch_on: Color32::from_rgb(0, 120, 212),
                window_radius: 8,
                card_radius: 8,
                badge_name: "Windows 11 Fluent Mica · Rust Native",
                tray_term: "点击关闭按钮时最小化至 Windows 系统托盘",
                startup_term: "登录 Windows 时自动静默启动（注册表 Run）",
            }
        } else {
            Self {
                os: OsKind::Windows,
                is_dark: false,
                window_bg: Color32::from_rgba_unmultiplied(240, 244, 249, 246),
                sidebar_or_header_bg: Color32::from_rgba_unmultiplied(233, 238, 246, 230),
                content_bg: Color32::from_rgba_unmultiplied(249, 251, 254, 246),
                card_bg: Color32::from_rgb(255, 255, 255),
                card_hover_bg: Color32::from_rgb(246, 249, 253),
                card_border: Color32::from_rgba_unmultiplied(0, 0, 0, 22),
                hero_bg: Color32::from_rgb(232, 243, 255),
                hero_border: Color32::from_rgba_unmultiplied(0, 103, 192, 75),
                text_primary: Color32::from_rgb(24, 29, 38),
                text_secondary: Color32::from_rgb(90, 100, 115),
                text_tertiary: Color32::from_rgb(130, 140, 155),
                accent: Color32::from_rgb(0, 103, 192),
                accent_btn_bg: Color32::from_rgb(0, 103, 192),
                accent_btn_hover: Color32::from_rgb(12, 118, 212),
                subtle_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 14),
                subtle_hover: Color32::from_rgba_unmultiplied(0, 0, 0, 24),
                subtle_border: Color32::from_rgba_unmultiplied(0, 0, 0, 28),
                divider: Color32::from_rgba_unmultiplied(0, 0, 0, 18),
                switch_on: Color32::from_rgb(0, 103, 192),
                window_radius: 8,
                card_radius: 8,
                badge_name: "Windows 11 Fluent Mica · Rust Native",
                tray_term: "点击关闭按钮时最小化至 Windows 系统托盘",
                startup_term: "登录 Windows 时自动静默启动（注册表 Run）",
            }
        }
    }

    fn macos(dark: bool) -> Self {
        if dark {
            Self {
                os: OsKind::MacOS,
                is_dark: true,
                window_bg: Color32::from_rgb(28, 28, 30),
                sidebar_or_header_bg: Color32::from_rgb(36, 36, 39),
                content_bg: Color32::from_rgb(30, 30, 32),
                card_bg: Color32::from_rgb(44, 44, 46),
                card_hover_bg: Color32::from_rgb(52, 52, 55),
                card_border: Color32::from_rgba_unmultiplied(255, 255, 255, 32),
                hero_bg: Color32::from_rgb(32, 46, 68),
                hero_border: Color32::from_rgba_unmultiplied(10, 132, 255, 96),
                text_primary: Color32::from_rgb(245, 245, 247),
                text_secondary: Color32::from_rgb(156, 156, 162),
                text_tertiary: Color32::from_rgb(118, 118, 124),
                accent: Color32::from_rgb(10, 132, 255),
                accent_btn_bg: Color32::from_rgb(10, 132, 255),
                accent_btn_hover: Color32::from_rgb(36, 148, 255),
                subtle_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 26),
                subtle_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 40),
                subtle_border: Color32::from_rgba_unmultiplied(255, 255, 255, 38),
                divider: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                switch_on: Color32::from_rgb(48, 209, 88), // Apple Green
                window_radius: 12,
                card_radius: 10,
                badge_name: "macOS Sequoia Vibrancy · Rust Native",
                tray_term: "点击左上角红色按钮时驻留 macOS 顶部菜单栏 (Menu Bar)",
                startup_term: "登录 macOS 时自动打开（~/Library/LaunchAgents）",
            }
        } else {
            Self {
                os: OsKind::MacOS,
                is_dark: false,
                window_bg: Color32::from_rgb(245, 245, 247),
                sidebar_or_header_bg: Color32::from_rgb(232, 232, 237),
                content_bg: Color32::from_rgb(245, 245, 247),
                card_bg: Color32::from_rgb(255, 255, 255),
                card_hover_bg: Color32::from_rgb(248, 248, 250),
                card_border: Color32::from_rgba_unmultiplied(0, 0, 0, 24),
                hero_bg: Color32::from_rgb(232, 242, 255),
                hero_border: Color32::from_rgba_unmultiplied(0, 122, 255, 72),
                text_primary: Color32::from_rgb(29, 29, 31),
                text_secondary: Color32::from_rgb(108, 108, 114),
                text_tertiary: Color32::from_rgb(142, 142, 147),
                accent: Color32::from_rgb(0, 122, 255),
                accent_btn_bg: Color32::from_rgb(0, 122, 255),
                accent_btn_hover: Color32::from_rgb(22, 135, 255),
                subtle_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 15),
                subtle_hover: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                subtle_border: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                divider: Color32::from_rgba_unmultiplied(0, 0, 0, 20),
                switch_on: Color32::from_rgb(52, 199, 89),
                window_radius: 12,
                card_radius: 10,
                badge_name: "macOS Sequoia Vibrancy · Rust Native",
                tray_term: "点击左上角红色按钮时驻留 macOS 顶部菜单栏 (Menu Bar)",
                startup_term: "登录 macOS 时自动打开（~/Library/LaunchAgents）",
            }
        }
    }

    fn linux_adwaita(dark: bool) -> Self {
        if dark {
            Self {
                os: OsKind::Linux,
                is_dark: true,
                window_bg: Color32::from_rgb(36, 36, 36),       // Adwaita #242424
                sidebar_or_header_bg: Color32::from_rgb(48, 48, 48), // Adwaita HeaderBar #303030
                content_bg: Color32::from_rgb(36, 36, 36),
                card_bg: Color32::from_rgb(48, 48, 48),         // Adwaita BoxedList #303030
                card_hover_bg: Color32::from_rgb(56, 56, 56),
                card_border: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                hero_bg: Color32::from_rgb(36, 52, 76),
                hero_border: Color32::from_rgba_unmultiplied(120, 174, 237, 92),
                text_primary: Color32::from_rgb(255, 255, 255),
                text_secondary: Color32::from_rgb(168, 168, 168),
                text_tertiary: Color32::from_rgb(132, 132, 132),
                accent: Color32::from_rgb(120, 174, 237),
                accent_btn_bg: Color32::from_rgb(53, 132, 228),
                accent_btn_hover: Color32::from_rgb(72, 146, 236),
                subtle_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                subtle_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 38),
                subtle_border: Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                divider: Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                switch_on: Color32::from_rgb(53, 132, 228),
                window_radius: 12,
                card_radius: 12,
                badge_name: "Linux GNOME Libadwaita · Rust Native",
                tray_term: "关闭窗口时隐藏至桌面状态栏图标（StatusNotifier / AppIndicator）",
                startup_term: "随 Linux 桌面会话自动启动（~/.config/autostart）",
            }
        } else {
            Self {
                os: OsKind::Linux,
                is_dark: false,
                window_bg: Color32::from_rgb(250, 250, 250),
                sidebar_or_header_bg: Color32::from_rgb(235, 235, 235),
                content_bg: Color32::from_rgb(250, 250, 250),
                card_bg: Color32::from_rgb(255, 255, 255),
                card_hover_bg: Color32::from_rgb(246, 246, 246),
                card_border: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                hero_bg: Color32::from_rgb(232, 241, 253),
                hero_border: Color32::from_rgba_unmultiplied(53, 132, 228, 80),
                text_primary: Color32::from_rgb(36, 36, 36),
                text_secondary: Color32::from_rgb(104, 104, 104),
                text_tertiary: Color32::from_rgb(140, 140, 140),
                accent: Color32::from_rgb(53, 132, 228),
                accent_btn_bg: Color32::from_rgb(53, 132, 228),
                accent_btn_hover: Color32::from_rgb(68, 142, 234),
                subtle_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 15),
                subtle_hover: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                subtle_border: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                divider: Color32::from_rgba_unmultiplied(0, 0, 0, 20),
                switch_on: Color32::from_rgb(53, 132, 228),
                window_radius: 12,
                card_radius: 12,
                badge_name: "Linux GNOME Libadwaita · Rust Native",
                tray_term: "关闭窗口时隐藏至桌面状态栏图标（StatusNotifier / AppIndicator）",
                startup_term: "随 Linux 桌面会话自动启动（~/.config/autostart）",
            }
        }
    }
}
