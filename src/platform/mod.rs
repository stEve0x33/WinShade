use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use crate::config::{AppSettings, HotkeyAction};

#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "linux")]
pub mod linux;

#[derive(Debug, Clone)]
pub struct MonitorDesc {
    pub index: usize,
    pub is_primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale_percent: u32,
}

#[derive(Debug, Clone)]
pub enum BackendCommand {
    ToggleFade,
    EnableFade,
    DisableFade,
    ActivatePrivacyBlackout,
    /// Triggered whenever slider concentration, tint, mode, capture-exclusion, or monitor target changes
    SyncSettings {
        #[allow(dead_code)]
        rebind_hotkeys: bool,
    },
    /// Triggers a non-destructive 2.7s live visual preview of the Studio Emergency Exit HUD pill
    PreviewEscHud,
    Shutdown,
}

pub struct SharedEngineState {
    pub settings: Mutex<AppSettings>,
    pub monitors: Mutex<Vec<MonitorDesc>>,
    pub hotkey_status: Mutex<[bool; 4]>,

    pub is_enabled: AtomicBool,
    pub is_recording_shortcut: AtomicBool,
    pub is_dragging_slider: AtomicBool,
    pub show_main_requested: AtomicBool,
    pub main_window_visible: AtomicBool,
    pub exit_requested: AtomicBool,
    pub esc_hook_ready: AtomicBool,
    /// True when OS hardware-level capture exclusion (`WDA_EXCLUDEFROMCAPTURE` / `NSWindowSharingNone`) is actively applied
    pub capture_exclusion_active: AtomicBool,
    /// Enabled automatically on pure Wayland desktops without X11/XWayland so egui viewports render the overlay seamlessly
    pub uses_viewport_overlay_fallback: AtomicBool,

    live_opacity_bits: AtomicU32,
    live_r_bits: AtomicU32,
    live_g_bits: AtomicU32,
    live_b_bits: AtomicU32,
    esc_hold_progress_bits: AtomicU32,
    ui_repaint_cb: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl SharedEngineState {
    pub fn new(initial: AppSettings) -> Arc<Self> {
        let rgb = initial.tint.rgb_f32();
        Arc::new(Self {
            settings: Mutex::new(initial),
            monitors: Mutex::new(Vec::new()),
            hotkey_status: Mutex::new([true; 4]),
            is_enabled: AtomicBool::new(false),
            is_recording_shortcut: AtomicBool::new(false),
            is_dragging_slider: AtomicBool::new(false),
            show_main_requested: AtomicBool::new(false),
            main_window_visible: AtomicBool::new(true),
            exit_requested: AtomicBool::new(false),
            esc_hook_ready: AtomicBool::new(false),
            capture_exclusion_active: AtomicBool::new(false),
            uses_viewport_overlay_fallback: AtomicBool::new(false),
            live_opacity_bits: AtomicU32::new(0.0_f32.to_bits()),
            live_r_bits: AtomicU32::new(rgb[0].to_bits()),
            live_g_bits: AtomicU32::new(rgb[1].to_bits()),
            live_b_bits: AtomicU32::new(rgb[2].to_bits()),
            esc_hold_progress_bits: AtomicU32::new(0.0_f32.to_bits()),
            ui_repaint_cb: Mutex::new(None),
        })
    }

    pub fn set_repaint_callback(&self, cb: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut slot) = self.ui_repaint_cb.lock() {
            *slot = Some(Box::new(cb));
        }
    }

    pub fn request_ui_repaint(&self) {
        if let Ok(slot) = self.ui_repaint_cb.lock() {
            if let Some(cb) = slot.as_ref() {
                cb();
            }
        }
    }

    pub fn live_opacity(&self) -> f32 {
        f32::from_bits(self.live_opacity_bits.load(Ordering::Relaxed))
    }

    pub fn set_live_opacity(&self, val: f32) {
        self.live_opacity_bits.store(val.to_bits(), Ordering::Relaxed);
    }

    pub fn live_rgb(&self) -> [f32; 3] {
        [
            f32::from_bits(self.live_r_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.live_g_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.live_b_bits.load(Ordering::Relaxed)),
        ]
    }

    pub fn set_live_rgb(&self, rgb: [f32; 3]) {
        self.live_r_bits.store(rgb[0].to_bits(), Ordering::Relaxed);
        self.live_g_bits.store(rgb[1].to_bits(), Ordering::Relaxed);
        self.live_b_bits.store(rgb[2].to_bits(), Ordering::Relaxed);
    }

    pub fn esc_hold_progress(&self) -> f32 {
        f32::from_bits(self.esc_hold_progress_bits.load(Ordering::Relaxed))
    }

    pub fn set_esc_hold_progress(&self, val: f32) {
        self.esc_hold_progress_bits.store(val.to_bits(), Ordering::Relaxed);
    }

    pub fn hotkey_ok(&self, action: HotkeyAction) -> bool {
        let idx = (action as usize).saturating_sub(1).min(3);
        self.hotkey_status.lock().map(|arr| arr[idx]).unwrap_or(true)
    }
}

#[derive(Clone)]
pub struct BackendController {
    pub state: Arc<SharedEngineState>,
    pub tx: mpsc::Sender<BackendCommand>,
}

impl BackendController {
    pub fn send(&self, cmd: BackendCommand) {
        let _ = self.tx.send(cmd);
        wake_native_loop();
    }
}

/// Fast 1024-entry premultiplied ARGB (`0xAARRGGBB` little-endian BGRA) radial falloff LUT builder.
pub fn build_spotlight_lut(opacity: f32, rgb: [f32; 3], lut: &mut [u32; 1024]) -> u32 {
    let r = rgb[0].round().clamp(0.0, 255.0);
    let g = rgb[1].round().clamp(0.0, 255.0);
    let b = rgb[2].round().clamp(0.0, 255.0);
    let max_a = (opacity.clamp(0.0, 1.0) * 255.0).round();

    for (i, slot) in lut.iter_mut().enumerate() {
        let norm_d = ((i as f32) / 1023.0).sqrt();
        let t = ((norm_d - 0.48) / 0.52).clamp(0.0, 1.0);
        let smooth = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let a_f = (max_a * smooth).round().clamp(0.0, 255.0);
        let a_u8 = a_f as u32;
        let af_norm = a_f / 255.0;
        let pr = (r * af_norm).round() as u32;
        let pg = (g * af_norm).round() as u32;
        let pb = (b * af_norm).round() as u32;
        *slot = (a_u8 << 24) | (pr << 16) | (pg << 8) | pb;
    }

    lut[1023]
}

/// Fills a 32-bit premultiplied BGRA/ARGB pixel buffer with AVX2-vectorizable `slice::fill` outside `(2R) x (2R)`
/// and integer L1-cached LUT lookups inside. Shared across Windows, macOS, and Linux!
#[allow(clippy::too_many_arguments)]
pub fn render_spotlight_buffer(
    buf: &mut [u32],
    width: i32,
    height: i32,
    local_cx: i32,
    local_cy: i32,
    radius_px: i32,
    lut: &[u32; 1024],
    outer_pixel: u32,
) {
    if width <= 0 || height <= 0 || buf.len() < (width as usize * height as usize) {
        return;
    }
    buf.fill(outer_pixel);

    let r = radius_px.max(40);
    let x0 = (local_cx - r).max(0);
    let x1 = (local_cx + r).min(width - 1);
    let y0 = (local_cy - r).max(0);
    let y1 = (local_cy + r).min(height - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }

    let r2 = (r as i64) * (r as i64);
    let stride = width as usize;

    for y in y0..=y1 {
        let dy = (y - local_cy) as i64;
        let dy2 = dy * dy;
        let row_offset = (y as usize) * stride;
        for x in x0..=x1 {
            let dx = (x - local_cx) as i64;
            let d2 = dx * dx + dy2;
            if d2 < r2 {
                let lut_idx = ((d2 * 1023) / r2) as usize;
                buf[row_offset + (x as usize)] = lut[lut_idx];
            }
        }
    }
}

pub fn spawn_platform_backend(state: Arc<SharedEngineState>) -> BackendController {
    let (tx, rx) = mpsc::channel();
    let controller = BackendController {
        state: state.clone(),
        tx: tx.clone(),
    };

    #[cfg(target_os = "windows")]
    windows::spawn(state.clone(), rx);
    #[cfg(target_os = "macos")]
    macos::spawn(state.clone(), tx.clone(), rx);
    #[cfg(target_os = "linux")]
    linux::spawn(state.clone(), tx.clone(), rx);

    controller
}

pub fn wake_native_loop() {
    #[cfg(target_os = "windows")]
    windows::post_wakeup();
}

pub fn is_system_dark_mode() -> bool {
    #[cfg(target_os = "windows")]
    {
        return windows::is_windows_dark_mode();
    }
    #[cfg(target_os = "macos")]
    {
        return macos::is_macos_dark_mode();
    }
    #[cfg(target_os = "linux")]
    {
        return linux::is_linux_dark_mode();
    }
    #[allow(unreachable_code)]
    true
}

pub fn is_autostart_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        return windows::is_autostart_enabled();
    }
    #[cfg(target_os = "macos")]
    {
        return macos::is_autostart_enabled();
    }
    #[cfg(target_os = "linux")]
    {
        return linux::is_autostart_enabled();
    }
    #[allow(unreachable_code)]
    false
}

pub fn set_autostart_enabled(enable: bool) -> bool {
    #[cfg(target_os = "windows")]
    {
        return windows::set_autostart_enabled(enable);
    }
    #[cfg(target_os = "macos")]
    {
        return macos::set_autostart_enabled(enable);
    }
    #[cfg(target_os = "linux")]
    {
        return linux::set_autostart_enabled(enable);
    }
    #[allow(unreachable_code)]
    false
}

pub fn environment_summary() -> String {
    #[cfg(target_os = "windows")]
    {
        return windows::environment_summary();
    }
    #[cfg(target_os = "macos")]
    {
        return macos::environment_summary();
    }
    #[cfg(target_os = "linux")]
    {
        return linux::environment_summary();
    }
    #[allow(unreachable_code)]
    "Rust Native Compositor".to_string()
}

pub fn apply_control_window_effects(dark_mode: bool, exempt_topmost: bool, visible: bool) {
    #[cfg(target_os = "windows")]
    windows::apply_control_window_effects(dark_mode, exempt_topmost, visible);
    #[cfg(not(target_os = "windows"))]
    let _ = (dark_mode, exempt_topmost, visible);
}
