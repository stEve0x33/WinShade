use std::fs;
use std::path::PathBuf;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OsKind {
    Windows,
    MacOS,
    Linux,
}

impl OsKind {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOS
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else {
            Self::Windows
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiPersonaMode {
    Auto,
    Windows11Fluent,
    MacOSSequoia,
    LinuxLibadwaita,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskMode {
    Uniform,
    Spotlight,
    PrivacyLock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TintPreset {
    PureBlack,
    WarmAmber,
    DeepSlate,
}

impl TintPreset {
    pub fn rgb_f32(self) -> [f32; 3] {
        match self {
            Self::PureBlack => [0.0, 0.0, 0.0],
            Self::WarmAmber => [22.0, 11.0, 2.0],
            Self::DeepSlate => [8.0, 14.0, 24.0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonitorScope {
    AllMonitors,
    PrimaryOnly,
    SecondaryOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EscHoldAction {
    ExitApplication,
    DisableOverlayOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppThemeMode {
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    ToggleOverlay = 1,
    IncreaseOpacity = 2,
    DecreaseOpacity = 3,
    PrivacyBlackout = 4,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyBinding {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    /// Platform-neutral virtual key identifier (e.g. "D", "L", "Up", "Down", "F1".."F12", "0".."9")
    pub key: String,
}

impl HotkeyBinding {
    pub fn new(ctrl: bool, alt: bool, shift: bool, meta: bool, key: &str) -> Self {
        Self {
            ctrl,
            alt,
            shift,
            meta,
            key: key.to_string(),
        }
    }

    pub fn is_configured(&self) -> bool {
        !self.key.trim().is_empty()
    }

    pub fn keycap_parts(&self, os: OsKind) -> Vec<String> {
        if !self.is_configured() {
            return vec!["未绑定".to_string()];
        }
        let mut out = Vec::with_capacity(5);
        match os {
            OsKind::MacOS => {
                if self.ctrl { out.push("⌃".into()); }
                if self.alt { out.push("⌥".into()); }
                if self.shift { out.push("⇧".into()); }
                if self.meta { out.push("⌘".into()); }
            }
            OsKind::Linux => {
                if self.meta { out.push("Super".into()); }
                if self.ctrl { out.push("Ctrl".into()); }
                if self.alt { out.push("Alt".into()); }
                if self.shift { out.push("Shift".into()); }
            }
            OsKind::Windows => {
                if self.meta { out.push("Win".into()); }
                if self.ctrl { out.push("Ctrl".into()); }
                if self.alt { out.push("Alt".into()); }
                if self.shift { out.push("Shift".into()); }
            }
        }
        out.push(Self::pretty_key(&self.key));
        out
    }

    pub fn display_string(&self, os: OsKind) -> String {
        let parts = self.keycap_parts(os);
        if os == OsKind::MacOS {
            parts.join(" ")
        } else {
            parts.join(" + ")
        }
    }

    pub fn pretty_key(k: &str) -> String {
        match k {
            "Up" => "↑".into(),
            "Down" => "↓".into(),
            "Left" => "←".into(),
            "Right" => "→".into(),
            "Plus" => "+".into(),
            "Minus" => "-".into(),
            other => other.to_string(),
        }
    }

    #[allow(dead_code)]
    pub fn to_win32_vk(&self) -> Option<u32> {
        let k = self.key.as_str();
        if k.len() == 1 {
            let b = k.as_bytes()[0];
            if b.is_ascii_uppercase() || b.is_ascii_digit() {
                return Some(b as u32);
            }
        }
        match k {
            "Up" => Some(0x26),
            "Down" => Some(0x28),
            "Left" => Some(0x25),
            "Right" => Some(0x27),
            "Space" => Some(0x20),
            "Plus" => Some(0xBB),
            "Minus" => Some(0xBD),
            "F1" => Some(0x70),
            "F2" => Some(0x71),
            "F3" => Some(0x72),
            "F4" => Some(0x73),
            "F5" => Some(0x74),
            "F6" => Some(0x75),
            "F7" => Some(0x76),
            "F8" => Some(0x77),
            "F9" => Some(0x78),
            "F10" => Some(0x79),
            "F11" => Some(0x7A),
            "F12" => Some(0x7B),
            _ => None,
        }
    }

    /// Maps portable key name to Apple Carbon/Quartz virtual keycode (`HIToolbox/Events.h`).
    #[allow(dead_code)]
    pub fn to_macos_vk(&self) -> Option<u16> {
        match self.key.as_str() {
            "A" => Some(0x00),
            "S" => Some(0x01),
            "D" => Some(0x02),
            "F" => Some(0x03),
            "H" => Some(0x04),
            "G" => Some(0x05),
            "Z" => Some(0x06),
            "X" => Some(0x07),
            "C" => Some(0x08),
            "V" => Some(0x09),
            "B" => Some(0x0B),
            "Q" => Some(0x0C),
            "W" => Some(0x0D),
            "E" => Some(0x0E),
            "R" => Some(0x0F),
            "Y" => Some(0x10),
            "T" => Some(0x11),
            "1" => Some(0x12),
            "2" => Some(0x13),
            "3" => Some(0x14),
            "4" => Some(0x15),
            "6" => Some(0x16),
            "5" => Some(0x17),
            "Plus" => Some(0x18),
            "9" => Some(0x19),
            "7" => Some(0x1A),
            "Minus" => Some(0x1B),
            "8" => Some(0x1C),
            "0" => Some(0x1D),
            "O" => Some(0x1F),
            "U" => Some(0x20),
            "I" => Some(0x22),
            "P" => Some(0x23),
            "L" => Some(0x25),
            "J" => Some(0x26),
            "K" => Some(0x28),
            "N" => Some(0x2D),
            "M" => Some(0x2E),
            "Space" => Some(0x31),
            "F1" => Some(0x7A),
            "F2" => Some(0x78),
            "F3" => Some(0x63),
            "F4" => Some(0x76),
            "F5" => Some(0x60),
            "F6" => Some(0x61),
            "F7" => Some(0x62),
            "F8" => Some(0x64),
            "F9" => Some(0x65),
            "F10" => Some(0x6D),
            "F11" => Some(0x67),
            "F12" => Some(0x6F),
            "Left" => Some(0x7B),
            "Right" => Some(0x7C),
            "Down" => Some(0x7D),
            "Up" => Some(0x7E),
            _ => None,
        }
    }

    /// Maps portable key name to X11 KeySym (`X11/keysymdef.h`).
    #[allow(dead_code)]
    pub fn to_x11_keysym(&self) -> Option<u64> {
        let k = self.key.as_str();
        if k.len() == 1 {
            let b = k.as_bytes()[0];
            if b.is_ascii_uppercase() {
                return Some(b.to_ascii_lowercase() as u64);
            }
            if b.is_ascii_digit() {
                return Some(b as u64);
            }
        }
        match k {
            "Space" => Some(0x0020),
            "Plus" => Some(0x003D),
            "Minus" => Some(0x002D),
            "Left" => Some(0xFF51),
            "Up" => Some(0xFF52),
            "Right" => Some(0xFF53),
            "Down" => Some(0xFF54),
            "F1" => Some(0xFFBE),
            "F2" => Some(0xFFBF),
            "F3" => Some(0xFFC0),
            "F4" => Some(0xFFC1),
            "F5" => Some(0xFFC2),
            "F6" => Some(0xFFC3),
            "F7" => Some(0xFFC4),
            "F8" => Some(0xFFC5),
            "F9" => Some(0xFFC6),
            "F10" => Some(0xFFC7),
            "F11" => Some(0xFFC8),
            "F12" => Some(0xFFC9),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub target_opacity: f32,
    pub mode: MaskMode,
    pub tint: TintPreset,
    pub fade_duration_ms: u32,
    /// Smooth concentration transition duration when adjusting opacity slider, presets, or +/- hotkeys
    pub concentration_fade_ms: u32,
    pub spotlight_radius: u32,
    pub monitor_target: MonitorScope,

    pub block_input_in_privacy_lock: bool,
    pub exempt_control_window: bool,
    /// When true (default), excludes overlay & HUD windows from remote desktop apps (ToDesk/Sunlogin/Parsec/RustDesk/RDP)
    /// and screenshot/recording tools (Snipaste/WeChat/Snipping Tool/OBS) while keeping the mask visible on physical displays.
    pub exclude_from_capture: bool,
    pub esc_action: EscHoldAction,
    /// Hold ESC duration in seconds (3, 5, or 8 seconds; default 5s)
    pub esc_hold_seconds: u32,
    /// When true (default), holding ESC only triggers emergency escape while the screen mask is active (prevents accidental exits in games/editors)
    pub esc_only_when_active: bool,
    pub show_esc_countdown_hud: bool,
    pub show_shortcut_osd: bool,

    pub minimize_to_tray_on_close: bool,
    pub idle_auto_enable_minutes: u32,
    pub wake_from_idle_on_input: bool,
    pub theme: AppThemeMode,
    pub ui_persona: UiPersonaMode,

    pub toggle_hotkey: HotkeyBinding,
    pub increase_opacity_hotkey: HotkeyBinding,
    pub decrease_opacity_hotkey: HotkeyBinding,
    pub privacy_blackout_hotkey: HotkeyBinding,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            target_opacity: 0.72,
            mode: MaskMode::Uniform,
            tint: TintPreset::PureBlack,
            fade_duration_ms: 380,
            concentration_fade_ms: 240,
            spotlight_radius: 260,
            monitor_target: MonitorScope::AllMonitors,
            block_input_in_privacy_lock: true,
            exempt_control_window: false,
            exclude_from_capture: true,
            esc_action: EscHoldAction::ExitApplication,
            esc_hold_seconds: 5,
            esc_only_when_active: true,
            show_esc_countdown_hud: true,
            show_shortcut_osd: true,
            minimize_to_tray_on_close: true,
            idle_auto_enable_minutes: 0,
            wake_from_idle_on_input: true,
            theme: AppThemeMode::System,
            ui_persona: UiPersonaMode::Auto,
            toggle_hotkey: HotkeyBinding::new(false, true, true, false, "D"),
            increase_opacity_hotkey: HotkeyBinding::new(false, true, true, false, "Up"),
            decrease_opacity_hotkey: HotkeyBinding::new(false, true, true, false, "Down"),
            privacy_blackout_hotkey: HotkeyBinding::new(false, true, true, false, "L"),
        }
    }
}

impl AppSettings {
    pub fn resolve_persona_os(&self) -> OsKind {
        match self.ui_persona {
            UiPersonaMode::Auto => OsKind::current(),
            UiPersonaMode::Windows11Fluent => OsKind::Windows,
            UiPersonaMode::MacOSSequoia => OsKind::MacOS,
            UiPersonaMode::LinuxLibadwaita => OsKind::Linux,
        }
    }

    pub fn effective_target_opacity(&self) -> f32 {
        if self.mode == MaskMode::PrivacyLock {
            1.0
        } else {
            self.target_opacity.clamp(0.05, 1.0)
        }
    }

    pub fn normalize(&mut self) {
        self.target_opacity = self.target_opacity.clamp(0.05, 1.0);
        self.fade_duration_ms = self.fade_duration_ms.clamp(0, 2500);
        self.concentration_fade_ms = self.concentration_fade_ms.clamp(0, 1200);
        self.spotlight_radius = self.spotlight_radius.clamp(110, 620);
        self.idle_auto_enable_minutes = self.idle_auto_enable_minutes.min(120);
        self.esc_hold_seconds = self.esc_hold_seconds.clamp(2, 10);
    }

    pub fn config_dir() -> PathBuf {
        let dir = if cfg!(target_os = "macos") {
            let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
            home.join("Library").join("Application Support").join("WinShade")
        } else if cfg!(target_os = "linux") {
            if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
                PathBuf::from(xdg).join("winshade")
            } else {
                let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
                home.join(".config").join("winshade")
            }
        } else {
            let local = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            local.join("WinShade")
        };
        let _ = fs::create_dir_all(&dir);
        dir
    }

    pub fn settings_path() -> PathBuf {
        Self::config_dir().join("rust-settings.json")
    }

    pub fn load() -> Self {
        let path = Self::settings_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut parsed) = serde_json::from_str::<Self>(&raw) {
                parsed.normalize();
                return parsed;
            }
        }
        Self::default()
    }

    pub fn save(&mut self) {
        self.normalize();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(Self::settings_path(), json);
        }
    }
}
