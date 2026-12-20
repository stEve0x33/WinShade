use std::sync::OnceLock;
use std::time::Instant;
use crate::config::EscHoldAction;

pub const HUD_WIDTH: i32 = 404;
pub const HUD_HEIGHT: i32 = 98;

#[derive(Debug, Clone)]
pub enum HudRenderKind {
    EscHolding {
        progress: f32,
        remaining_sec: f32,
        will_exit: bool,
        is_demo: bool,
    },
    EscConfirmed {
        will_exit: bool,
        pulse: f32,
    },
    BriefOsd {
        title: String,
        subtitle: String,
        pct: Option<f32>,
    },
}

#[derive(Debug, Clone)]
pub struct HudFrame {
    pub kind: HudRenderKind,
    /// Overall smooth entrance/exit alpha (0.0..=1.0)
    pub reveal_alpha: f32,
    /// Subtle vertical lift offset in pixels during entrance/exit
    pub y_offset_px: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EmergencyTickOutcome {
    /// True once when hold duration finishes: backend should immediately fade out all overlays
    pub trigger_disable_overlays: bool,
    /// True after the emerald confirmation visual completes and EscHoldAction::ExitApplication is selected
    pub trigger_shutdown_app: bool,
    /// Progress exposed to the main UI sidebar shield (0.0..=1.0)
    pub progress_0_to_1: f32,
    /// True while any HUD animation or confirmation timer needs fast frame updates
    pub needs_fast_tick: bool,
}

enum EscPhase {
    Idle,
    Holding {
        started: Instant,
        reveal_alpha: f32,
        last_progress: f32,
        will_exit: bool,
    },
    Rewinding {
        started: Instant,
        start_progress: f32,
        start_alpha: f32,
        will_exit: bool,
    },
    Confirmed {
        started: Instant,
        will_exit: bool,
        shutdown_emitted: bool,
    },
    PreviewDemo {
        started: Instant,
        will_exit: bool,
    },
}

struct BriefOsdState {
    title: String,
    subtitle: String,
    pct: Option<f32>,
    started: Instant,
    hold_sec: f32,
}

/// Unified smooth Emergency Exit & Floating OSD Controller shared across Windows, macOS, and Linux.
pub struct HudAndEmergencyController {
    phase: EscPhase,
    brief_osd: Option<BriefOsdState>,
    latched_until_release: bool,
    last_tick: Instant,
}

impl HudAndEmergencyController {
    pub fn new() -> Self {
        Self {
            phase: EscPhase::Idle,
            brief_osd: None,
            latched_until_release: false,
            last_tick: Instant::now(),
        }
    }

    pub fn show_brief_osd(&mut self, title: impl Into<String>, subtitle: impl Into<String>, pct: Option<f32>) {
        self.brief_osd = Some(BriefOsdState {
            title: title.into(),
            subtitle: subtitle.into(),
            pct,
            started: Instant::now(),
            hold_sec: 1.05,
        });
    }

    pub fn start_preview_demo(&mut self, will_exit: bool) {
        self.brief_osd = None;
        self.phase = EscPhase::PreviewDemo {
            started: Instant::now(),
            will_exit,
        };
    }

    /// Advances the ESC emergency exit & brief OSD state machine.
    /// Returns `(outcome, optional_hud_frame_to_display)`.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        esc_physically_down: bool,
        recording_shortcut: bool,
        mask_currently_active: bool,
        esc_only_when_active: bool,
        hold_total_seconds: u32,
        esc_action: EscHoldAction,
        show_esc_hud: bool,
    ) -> (EmergencyTickOutcome, Option<HudFrame>) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().clamp(0.001, 0.1);
        self.last_tick = now;

        let mut outcome = EmergencyTickOutcome::default();
        let total_sec = (hold_total_seconds.clamp(2, 10)) as f32;
        let will_exit = esc_action == EscHoldAction::ExitApplication;

        if !esc_physically_down {
            self.latched_until_release = false;
        }

        // Only engage ESC hold when allowed (and when mask is active if `esc_only_when_active` is enabled)
        let esc_eligible = esc_physically_down
            && !recording_shortcut
            && !self.latched_until_release
            && (!esc_only_when_active || mask_currently_active || matches!(self.phase, EscPhase::Holding { .. }));

        match &mut self.phase {
            EscPhase::Idle => {
                if esc_eligible {
                    self.phase = EscPhase::Holding {
                        started: now,
                        reveal_alpha: 0.0,
                        last_progress: 0.0,
                        will_exit,
                    };
                    outcome.needs_fast_tick = true;
                }
            }
            EscPhase::Holding {
                started,
                reveal_alpha,
                last_progress,
                will_exit: phase_exit,
            } => {
                *phase_exit = will_exit;
                if !esc_eligible {
                    let sp = *last_progress;
                    let sa = *reveal_alpha;
                    if sa > 0.02 {
                        self.phase = EscPhase::Rewinding {
                            started: now,
                            start_progress: sp,
                            start_alpha: sa,
                            will_exit,
                        };
                        outcome.needs_fast_tick = true;
                    } else {
                        self.phase = EscPhase::Idle;
                    }
                } else {
                    let elapsed = started.elapsed().as_secs_f32();
                    let prog = (elapsed / total_sec).clamp(0.0, 1.0);
                    *last_progress = prog;
                    outcome.progress_0_to_1 = prog;
                    outcome.needs_fast_tick = true;

                    // 0.38s silent grace window so daily ESC taps never flash anything
                    if elapsed >= 0.38 {
                        *reveal_alpha = (*reveal_alpha + dt / 0.20).min(1.0);
                    }

                    if elapsed >= total_sec {
                        self.latched_until_release = true;
                        self.brief_osd = None;
                        outcome.trigger_disable_overlays = true;
                        outcome.progress_0_to_1 = 1.0;
                        self.phase = EscPhase::Confirmed {
                            started: now,
                            will_exit,
                            shutdown_emitted: false,
                        };
                    }
                }
            }
            EscPhase::Rewinding {
                started,
                start_progress,
                start_alpha,
                ..
            } => {
                if esc_eligible {
                    self.phase = EscPhase::Holding {
                        started: now,
                        reveal_alpha: *start_alpha,
                        last_progress: 0.0,
                        will_exit,
                    };
                    outcome.needs_fast_tick = true;
                } else {
                    let t = (started.elapsed().as_secs_f32() / 0.22).clamp(0.0, 1.0);
                    outcome.progress_0_to_1 = *start_progress * (1.0 - t);
                    if t >= 1.0 {
                        self.phase = EscPhase::Idle;
                    } else {
                        outcome.needs_fast_tick = true;
                    }
                }
            }
            EscPhase::Confirmed {
                started,
                will_exit: confirmed_exit,
                shutdown_emitted,
            } => {
                let el = started.elapsed().as_secs_f32();
                outcome.needs_fast_tick = true;
                let done_time = if *confirmed_exit { 0.42 } else { 0.90 };
                if el >= done_time {
                    if *confirmed_exit && !*shutdown_emitted {
                        *shutdown_emitted = true;
                        outcome.trigger_shutdown_app = true;
                    }
                    self.phase = EscPhase::Idle;
                }
            }
            EscPhase::PreviewDemo { started, .. } => {
                if esc_eligible {
                    self.phase = EscPhase::Holding {
                        started: now,
                        reveal_alpha: 0.5,
                        last_progress: 0.0,
                        will_exit,
                    };
                    outcome.needs_fast_tick = true;
                } else {
                    let el = started.elapsed().as_secs_f32();
                    if el >= 2.75 {
                        self.phase = EscPhase::Idle;
                    } else {
                        outcome.needs_fast_tick = true;
                    }
                }
            }
        }

        // Build current visual HudFrame (ESC phase takes priority over brief OSD)
        let esc_frame: Option<HudFrame> = match &self.phase {
            EscPhase::Idle => None,
            EscPhase::Holding {
                started,
                reveal_alpha,
                last_progress,
                will_exit,
            } => {
                if show_esc_hud && *reveal_alpha > 0.01 {
                    let eased_a = ease_out_cubic(*reveal_alpha);
                    let rem = (total_sec - started.elapsed().as_secs_f32()).max(0.0);
                    Some(HudFrame {
                        kind: HudRenderKind::EscHolding {
                            progress: *last_progress,
                            remaining_sec: rem,
                            will_exit: *will_exit,
                            is_demo: false,
                        },
                        reveal_alpha: eased_a,
                        y_offset_px: (1.0 - eased_a) * 8.0,
                    })
                } else {
                    None
                }
            }
            EscPhase::Rewinding {
                started,
                start_progress,
                start_alpha,
                will_exit,
            } => {
                if show_esc_hud {
                    let t = (started.elapsed().as_secs_f32() / 0.22).clamp(0.0, 1.0);
                    let eased = 1.0 - ease_out_cubic(t);
                    let alpha = (*start_alpha * eased).clamp(0.0, 1.0);
                    let prog = (*start_progress * (1.0 - t).powi(2)).clamp(0.0, 1.0);
                    Some(HudFrame {
                        kind: HudRenderKind::EscHolding {
                            progress: prog,
                            remaining_sec: total_sec * (1.0 - prog),
                            will_exit: *will_exit,
                            is_demo: false,
                        },
                        reveal_alpha: alpha,
                        y_offset_px: (1.0 - alpha) * 8.0,
                    })
                } else {
                    None
                }
            }
            EscPhase::Confirmed {
                started,
                will_exit,
                ..
            } => {
                if show_esc_hud {
                    let el = started.elapsed().as_secs_f32();
                    let fade_start = if *will_exit { 0.24 } else { 0.62 };
                    let fade_dur = if *will_exit { 0.18 } else { 0.28 };
                    let alpha = if el < fade_start {
                        1.0
                    } else {
                        (1.0 - ((el - fade_start) / fade_dur).clamp(0.0, 1.0)).powi(2)
                    };
                    let pulse = (el / 0.26).clamp(0.0, 1.0);
                    Some(HudFrame {
                        kind: HudRenderKind::EscConfirmed {
                            will_exit: *will_exit,
                            pulse,
                        },
                        reveal_alpha: alpha,
                        y_offset_px: (1.0 - alpha) * 5.0,
                    })
                } else {
                    None
                }
            }
            EscPhase::PreviewDemo { started, will_exit } => {
                let el = started.elapsed().as_secs_f32();
                if el < 1.85 {
                    let enter = ease_out_cubic((el / 0.24).clamp(0.0, 1.0));
                    let prog = (el / 1.85).clamp(0.0, 1.0);
                    Some(HudFrame {
                        kind: HudRenderKind::EscHolding {
                            progress: prog,
                            remaining_sec: (total_sec * (1.0 - prog)).max(0.0),
                            will_exit: *will_exit,
                            is_demo: true,
                        },
                        reveal_alpha: enter,
                        y_offset_px: (1.0 - enter) * 8.0,
                    })
                } else {
                    let conf_el = el - 1.85;
                    let alpha = if conf_el < 0.62 {
                        1.0
                    } else {
                        (1.0 - ((conf_el - 0.62) / 0.28).clamp(0.0, 1.0)).powi(2)
                    };
                    Some(HudFrame {
                        kind: HudRenderKind::EscConfirmed {
                            will_exit: *will_exit,
                            pulse: (conf_el / 0.28).clamp(0.0, 1.0),
                        },
                        reveal_alpha: alpha,
                        y_offset_px: (1.0 - alpha) * 5.0,
                    })
                }
            }
        };

        if esc_frame.is_some() {
            return (outcome, esc_frame);
        }

        // Otherwise render Brief Shortcut OSD if active
        if let Some(osd) = &self.brief_osd {
            let el = osd.started.elapsed().as_secs_f32();
            let total = osd.hold_sec + 0.26;
            if el >= total {
                self.brief_osd = None;
                return (outcome, None);
            }
            outcome.needs_fast_tick = true;
            let alpha = if el < 0.16 {
                ease_out_cubic(el / 0.16)
            } else if el > osd.hold_sec {
                1.0 - ease_out_cubic((el - osd.hold_sec) / 0.26)
            } else {
                1.0
            };
            return (
                outcome,
                Some(HudFrame {
                    kind: HudRenderKind::BriefOsd {
                        title: osd.title.clone(),
                        subtitle: osd.subtitle.clone(),
                        pct: osd.pct,
                    },
                    reveal_alpha: alpha.clamp(0.0, 1.0),
                    y_offset_px: (1.0 - alpha) * 6.0,
                }),
            );
        }

        (outcome, None)
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

// =============================================================================
// LAZY CROSS-PLATFORM SYSTEM FONT FOR STUDIO HUD TYPOGRAPHY (~0 MB UNTIL SHOWN)
// =============================================================================
static HUD_FONT: OnceLock<Option<fontdue::Font>> = OnceLock::new();

fn hud_font() -> Option<&'static fontdue::Font> {
    HUD_FONT
        .get_or_init(|| {
            let candidates: &[&str] = if cfg!(target_os = "windows") {
                &[
                    r"C:\Windows\Fonts\msyh.ttc",
                    r"C:\Windows\Fonts\msyh.ttf",
                    r"C:\Windows\Fonts\simhei.ttf",
                    r"C:\Windows\Fonts\segoeui.ttf",
                ]
            } else if cfg!(target_os = "macos") {
                &[
                    "/System/Library/Fonts/PingFang.ttc",
                    "/System/Library/Fonts/STHeiti Light.ttc",
                    "/System/Library/Fonts/Helvetica.ttc",
                ]
            } else {
                &[
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
                    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                ]
            };

            let settings = fontdue::FontSettings {
                collection_index: 0,
                scale: 28.0,
                load_substitutions: true,
            };
            for path in candidates {
                if let Ok(bytes) = std::fs::read(path) {
                    if let Ok(font) = fontdue::Font::from_bytes(bytes, settings) {
                        return Some(font);
                    }
                }
            }
            None
        })
        .as_ref()
}

/// Renders our studio-grade frosted-glass floating HUD pill into a `HUD_WIDTH x HUD_HEIGHT`
/// premultiplied `0xAARRGGBB` (little-endian BGRA) pixel buffer, shared identically by Windows, macOS, and Linux!
pub fn render_studio_hud(buf: &mut [u32], frame: &HudFrame) {
    let w = HUD_WIDTH;
    let h = HUD_HEIGHT;
    if buf.len() < (w * h) as usize {
        return;
    }
    buf.fill(0);

    let global_a = frame.reveal_alpha.clamp(0.0, 1.0);
    if global_a <= 0.005 {
        return;
    }

    // Visual parameters driven by HUD kind
    let (accent_rgb, secondary_glow, ring_progress, is_confirmed, confirm_pulse, title, subtitle, badge_txt, ring_center_txt, bar_frac) =
        match &frame.kind {
            HudRenderKind::EscHolding {
                progress,
                remaining_sec,
                will_exit,
                is_demo,
            } => {
                let col = thermal_safety_color(*progress);
                let title = if *is_demo {
                    "样式预览 · 长按 ESC 紧急退出".to_string()
                } else if *will_exit {
                    "长按 ESC 紧急退出程序".to_string()
                } else {
                    "长按 ESC 紧急解除遮罩".to_string()
                };
                let subtitle = format!("继续按住确认 · 剩余 {:.1} 秒（松开取消）", remaining_sec);
                let ring_txt = format!("{:.1}", remaining_sec);
                (col, col, *progress, false, 0.0, title, subtitle, "ESC".to_string(), Some(ring_txt), *progress)
            }
            HudRenderKind::EscConfirmed { will_exit, pulse } => {
                let col = [52.0_f32, 211.0, 153.0]; // Luminous Emerald
                let title = if *will_exit {
                    "已安全退出 WinShade".to_string()
                } else {
                    "已安全解除全局遮罩".to_string()
                };
                let subtitle = if *will_exit {
                    "所有显示器遮罩已平滑清除".to_string()
                } else {
                    "屏幕已恢复正常 · 后台托盘继续待命".to_string()
                };
                (col, col, 1.0, true, *pulse, title, subtitle, "完成".to_string(), None, 1.0)
            }
            HudRenderKind::BriefOsd { title, subtitle, pct } => {
                let col = [96.0_f32, 205.0, 255.0]; // Fluent Cyan
                let frac = pct.map(|p| (p / 100.0).clamp(0.0, 1.0)).unwrap_or(0.0);
                let badge = pct
                    .map(|p| format!("{:.0}%", p.round()))
                    .unwrap_or_else(|| "已关闭".to_string());
                (
                    col,
                    [56.0, 189.0, 248.0],
                    frac,
                    false,
                    0.0,
                    title.clone(),
                    subtitle.clone(),
                    badge,
                    None,
                    frac,
                )
            }
        };

    // Pill geometry inside 404x98 canvas (leaves clean 18px drop-shadow margin)
    let pill_x0 = 20.0_f32;
    let pill_x1 = (w - 20) as f32;
    let pill_y0 = 10.0_f32 + frame.y_offset_px * 0.5;
    let pill_y1 = pill_y0 + 70.0;
    let pill_cx = (pill_x0 + pill_x1) * 0.5;
    let pill_cy = (pill_y0 + pill_y1) * 0.5;
    let pill_hw = (pill_x1 - pill_x0) * 0.5;
    let pill_hh = (pill_y1 - pill_y0) * 0.5;
    let pill_r = 21.0_f32;

    // Ring center on left side of pill
    let ring_cx = pill_x0 + 36.0;
    let ring_cy = pill_cy;
    let ring_rad = 19.5_f32;

    // Leading comet tip angle
    let tip_angle = -std::f32::consts::FRAC_PI_2 + ring_progress * std::f32::consts::TAU;
    let tip_x = ring_cx + ring_rad * tip_angle.cos();
    let tip_y = ring_cy + ring_rad * tip_angle.sin();

    // Keycap badge box on upper right
    let keycap_w = if badge_txt.chars().count() <= 3 { 42.0 } else { 52.0 };
    let keycap_x1 = pill_x1 - 18.0;
    let keycap_x0 = keycap_x1 - keycap_w;
    let keycap_y0 = pill_y0 + 13.0;
    let keycap_y1 = keycap_y0 + 21.0;

    // Bottom slim progress track
    let bar_x0 = pill_x0 + 72.0;
    let bar_x1 = pill_x1 - 18.0;
    let bar_cy = pill_y1 - 14.0;
    let bar_fill_x = bar_x0 + (bar_x1 - bar_x0) * bar_frac.clamp(0.0, 1.0);

    // 1. Render Glass Capsule + Drop Shadow + Glowing Comet Ring + Keycap Frame + Slim Progress Bar
    for y in 0..h {
        let fy = y as f32 + 0.5;
        let row_base = (y * w) as usize;
        for x in 0..w {
            let fx = x as f32 + 0.5;

            let d_pill = rounded_rect_sdf(fx - pill_cx, fy - pill_cy, pill_hw, pill_hh, pill_r);

            // Soft multi-layered ambient drop shadow outside pill (smoothly reaches exact 0 before canvas edge)
            if d_pill > 0.7 {
                let d_sh = rounded_rect_sdf(fx - pill_cx, fy - (pill_cy + 4.0), pill_hw - 1.0, pill_hh - 1.0, pill_r);
                if d_sh < 13.5 {
                    let edge_taper = (1.0 - (d_sh.max(0.0) / 13.5).clamp(0.0, 1.0)).powi(2);
                    let sh = ((-d_sh.max(0.0) * 0.24).exp()) * edge_taper * 0.46 * global_a;
                    if sh > 0.002 {
                        let au = (sh * 255.0).round().clamp(0.0, 255.0) as u32;
                        buf[row_base + x as usize] = au << 24;
                    }
                }
                continue;
            }

            let pill_cov = (0.6 - d_pill).clamp(0.0, 1.0);

            // Vertical frosted obsidian gradient
            let v_grad = ((fy - pill_y0) / (pill_y1 - pill_y0)).clamp(0.0, 1.0);
            let mut r = lerp(24.0, 12.0, v_grad);
            let mut g = lerp(31.0, 16.0, v_grad);
            let mut b = lerp(47.0, 27.0, v_grad);
            let mut a = 242.0 * pill_cov;

            // Subtle ambient radial glow radiating from ring gauge inside capsule
            let dx_ring = fx - ring_cx;
            let dy_ring = fy - ring_cy;
            let dist_ring = dx_ring.hypot(dy_ring);
            let ambient = (-dist_ring * dist_ring / 2600.0).exp() * (0.20 + 0.14 * ring_progress);
            r += secondary_glow[0] * ambient;
            g += secondary_glow[1] * ambient;
            b += secondary_glow[2] * ambient;

            // Specular top-lit 1.1px glass rim border
            let rim = (1.15 - (d_pill + 0.55).abs()).clamp(0.0, 1.0);
            if rim > 0.01 {
                let top_bias = (1.0 - v_grad).powf(1.5);
                let rim_str = lerp(0.11, 0.48, top_bias) * rim;
                let rim_r = lerp(190.0, accent_rgb[0] * 0.55 + 140.0, top_bias);
                let rim_g = lerp(205.0, accent_rgb[1] * 0.55 + 130.0, top_bias);
                let rim_b = lerp(230.0, accent_rgb[2] * 0.55 + 125.0, top_bias);
                r = lerp(r, rim_r, rim_str);
                g = lerp(g, rim_g, rim_str);
                b = lerp(b, rim_b, rim_str);
            }

            // Left Recessed Ring Well
            if dist_ring <= 24.0 {
                let well_cov = (22.5 - dist_ring).clamp(0.0, 1.0);
                if well_cov > 0.01 {
                    r = lerp(r, 8.0, well_cov * 0.45);
                    g = lerp(g, 11.0, well_cov * 0.45);
                    b = lerp(b, 20.0, well_cov * 0.45);
                }

                // Track ring
                let track = (1.55 - (dist_ring - ring_rad).abs()).clamp(0.0, 1.0);
                if track > 0.01 {
                    r = lerp(r, 255.0, track * 0.14);
                    g = lerp(g, 255.0, track * 0.14);
                    b = lerp(b, 255.0, track * 0.14);
                }

                // Sweeping glowing progress arc
                if ring_progress > 0.005 {
                    let mut ang = dy_ring.atan2(dx_ring) + std::f32::consts::FRAC_PI_2;
                    if ang < 0.0 {
                        ang += std::f32::consts::TAU;
                    }
                    let frac = ang / std::f32::consts::TAU;
                    let arc_band = (1.85 - (dist_ring - ring_rad).abs()).clamp(0.0, 1.0);
                    if arc_band > 0.01 && frac <= ring_progress {
                        // Subtle brightening toward leading tip
                        let tip_boost = ((frac / ring_progress.max(0.01)).powi(2)) * 0.25;
                        let ar = (accent_rgb[0] + 55.0 * tip_boost).min(255.0);
                        let ag = (accent_rgb[1] + 55.0 * tip_boost).min(255.0);
                        let ab = (accent_rgb[2] + 55.0 * tip_boost).min(255.0);
                        r = lerp(r, ar, arc_band);
                        g = lerp(g, ag, arc_band);
                        b = lerp(b, ab, arc_band);
                    }

                    // Glowing comet tip bloom
                    if !is_confirmed && ring_progress < 0.995 {
                        let d_tip = (fx - tip_x).hypot(fy - tip_y);
                        if d_tip < 7.5 {
                            let core = (2.1 - d_tip).clamp(0.0, 1.0);
                            let halo = (-d_tip * d_tip / 12.0).exp() * 0.55;
                            r = lerp(r, 245.0, core) + accent_rgb[0] * halo;
                            g = lerp(g, 252.0, core) + accent_rgb[1] * halo;
                            b = lerp(b, 255.0, core) + accent_rgb[2] * halo;
                        }
                    }
                }

                // Confirmed Emerald Pulse & Vector Checkmark ✓
                if is_confirmed {
                    let pulse_r = 12.0 + confirm_pulse * 11.0;
                    let pulse_ring = (1.6 - (dist_ring - pulse_r).abs()).clamp(0.0, 1.0) * (1.0 - confirm_pulse);
                    if pulse_ring > 0.01 {
                        r = lerp(r, 52.0, pulse_ring * 0.7);
                        g = lerp(g, 211.0, pulse_ring * 0.7);
                        b = lerp(b, 153.0, pulse_ring * 0.7);
                    }

                    let d_chk1 = segment_dist(fx, fy, ring_cx - 6.8, ring_cy + 0.5, ring_cx - 1.6, ring_cy + 5.6);
                    let d_chk2 = segment_dist(fx, fy, ring_cx - 1.6, ring_cy + 5.6, ring_cx + 7.4, ring_cy - 5.2);
                    let chk_cov = (1.7 - d_chk1.min(d_chk2)).clamp(0.0, 1.0);
                    if chk_cov > 0.01 {
                        r = lerp(r, 110.0, chk_cov);
                        g = lerp(g, 245.0, chk_cov);
                        b = lerp(b, 188.0, chk_cov);
                    }
                } else if ring_center_txt.is_none() {
                    // Sun / Eclipse core icon for Brief Brightness OSD
                    let orb_cov = (6.2 - dist_ring).clamp(0.0, 1.0);
                    let cut_dist = (fx - (ring_cx + 2.8)).hypot(fy - (ring_cy - 2.2));
                    let cut_cov = (5.2 - cut_dist).clamp(0.0, 1.0);
                    let crescent = (orb_cov - cut_cov * 0.78).clamp(0.0, 1.0);
                    if crescent > 0.01 {
                        r = lerp(r, accent_rgb[0], crescent);
                        g = lerp(g, accent_rgb[1], crescent);
                        b = lerp(b, accent_rgb[2], crescent);
                    }
                }
            }

            // Right-top 3D Keycap Badge Frame
            let kcx = (keycap_x0 + keycap_x1) * 0.5;
            let kcy = (keycap_y0 + keycap_y1) * 0.5;
            let d_kc = rounded_rect_sdf(fx - kcx, fy - kcy, keycap_w * 0.5, 10.5, 5.5);
            if d_kc <= 0.6 {
                let kc_cov = (0.6 - d_kc).clamp(0.0, 1.0);
                r = lerp(r, 255.0, kc_cov * 0.11);
                g = lerp(g, 255.0, kc_cov * 0.11);
                b = lerp(b, 255.0, kc_cov * 0.13);
                let kc_rim = (1.0 - (d_kc + 0.45).abs()).clamp(0.0, 1.0);
                if kc_rim > 0.01 {
                    let bottom_edge = if fy > kcy + 6.0 { 0.42 } else { 0.24 };
                    r = lerp(r, accent_rgb[0] * 0.5 + 125.0, kc_rim * bottom_edge);
                    g = lerp(g, accent_rgb[1] * 0.5 + 125.0, kc_rim * bottom_edge);
                    b = lerp(b, accent_rgb[2] * 0.5 + 125.0, kc_rim * bottom_edge);
                }
            }

            // Bottom Slim Shimmer Progress Bar
            let bar_cx = (bar_x0 + bar_x1) * 0.5;
            let bar_hw = (bar_x1 - bar_x0) * 0.5;
            let d_bar = rounded_rect_sdf(fx - bar_cx, fy - bar_cy, bar_hw, 2.2, 2.2);
            if d_bar <= 0.6 {
                let b_cov = (0.6 - d_bar).clamp(0.0, 1.0);
                if fx <= bar_fill_x && bar_frac > 0.005 {
                    let frac_x = ((fx - bar_x0) / (bar_fill_x - bar_x0).max(1.0)).clamp(0.0, 1.0);
                    let tip_shine = frac_x.powi(3) * 0.42;
                    r = lerp(r, (accent_rgb[0] + 65.0 * tip_shine).min(255.0), b_cov);
                    g = lerp(g, (accent_rgb[1] + 65.0 * tip_shine).min(255.0), b_cov);
                    b = lerp(b, (accent_rgb[2] + 65.0 * tip_shine).min(255.0), b_cov);
                } else {
                    r = lerp(r, 255.0, b_cov * 0.13);
                    g = lerp(g, 255.0, b_cov * 0.13);
                    b = lerp(b, 255.0, b_cov * 0.16);
                }
            } else if bar_frac > 0.01 && bar_frac < 0.995 && !is_confirmed {
                // Soft luminous bloom at progress bar tip
                let d_bar_tip = (fx - bar_fill_x).hypot(fy - bar_cy);
                if d_bar_tip < 9.0 {
                    let bloom = (-d_bar_tip * d_bar_tip / 18.0).exp() * 0.28;
                    r += accent_rgb[0] * bloom;
                    g += accent_rgb[1] * bloom;
                    b += accent_rgb[2] * bloom;
                }
            }

            a *= global_a;
            let af = (a / 255.0).clamp(0.0, 1.0);
            let au = a.round().clamp(0.0, 255.0) as u32;
            let pr = (r.clamp(0.0, 255.0) * af).round() as u32;
            let pg = (g.clamp(0.0, 255.0) * af).round() as u32;
            let pb = (b.clamp(0.0, 255.0) * af).round() as u32;
            buf[row_base + x as usize] = (au << 24) | (pr << 16) | (pg << 8) | pb;
        }
    }

    // 2. Crisp Vector Typography via lazy fontdue CJK UI font
    if let Some(font) = hud_font() {
        // Title
        draw_text_premul(
            buf,
            w,
            h,
            font,
            &title,
            14.0,
            bar_x0,
            pill_y0 + 27.0,
            [248.0, 250.0, 254.0],
            global_a,
        );
        // Subtitle
        draw_text_premul(
            buf,
            w,
            h,
            font,
            &subtitle,
            11.3,
            bar_x0,
            pill_y0 + 46.0,
            [176.0, 189.0, 212.0],
            global_a,
        );
        // Keycap / Percentage Badge text centered inside keycap box
        draw_text_centered_premul(
            buf,
            w,
            h,
            font,
            &badge_txt,
            10.8,
            (keycap_x0 + keycap_x1) * 0.5,
            (keycap_y0 + keycap_y1) * 0.5 + 4.0,
            [
                (accent_rgb[0] * 0.45 + 140.0).min(255.0),
                (accent_rgb[1] * 0.45 + 140.0).min(255.0),
                (accent_rgb[2] * 0.45 + 140.0).min(255.0),
            ],
            global_a,
        );
        // Countdown numeric seconds centered inside the left ring gauge!
        if let Some(ring_txt) = &ring_center_txt {
            draw_text_centered_premul(
                buf,
                w,
                h,
                font,
                ring_txt,
                12.8,
                ring_cx,
                ring_cy + 4.5,
                [246.0, 250.0, 255.0],
                global_a,
            );
        }
    }
}

fn thermal_safety_color(progress: f32) -> [f32; 3] {
    let p = progress.clamp(0.0, 1.0);
    if p < 0.55 {
        let t = p / 0.55;
        [lerp(96.0, 56.0, t), lerp(205.0, 189.0, t), lerp(255.0, 248.0, t)]
    } else if p < 0.85 {
        let t = (p - 0.55) / 0.30;
        [lerp(56.0, 251.0, t), lerp(189.0, 178.0, t), lerp(248.0, 36.0, t)]
    } else {
        let t = (p - 0.85) / 0.15;
        [lerp(251.0, 52.0, t), lerp(178.0, 211.0, t), lerp(36.0, 153.0, t)]
    }
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn rounded_rect_sdf(px: f32, py: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let rad = r.min(hw).min(hh).max(0.0);
    let qx = px.abs() - (hw - rad);
    let qy = py.abs() - (hh - rad);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
}

#[inline]
fn segment_dist(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = (bax * bax + bay * bay).max(1e-6);
    let h = ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0);
    (pax - bax * h).hypot(pay - bay * h)
}

fn measure_text_width(font: &fontdue::Font, text: &str, size: f32) -> f32 {
    text.chars().map(|ch| font.metrics(ch, size).advance_width).sum()
}

#[allow(clippy::too_many_arguments)]
fn draw_text_centered_premul(
    buf: &mut [u32],
    w: i32,
    h: i32,
    font: &fontdue::Font,
    text: &str,
    size: f32,
    center_x: f32,
    baseline_y: f32,
    rgb: [f32; 3],
    global_a: f32,
) {
    let tw = measure_text_width(font, text, size);
    draw_text_premul(buf, w, h, font, text, size, center_x - tw * 0.5, baseline_y, rgb, global_a);
}

#[allow(clippy::too_many_arguments)]
fn draw_text_premul(
    buf: &mut [u32],
    w: i32,
    h: i32,
    font: &fontdue::Font,
    text: &str,
    size: f32,
    start_x: f32,
    baseline_y: f32,
    rgb: [f32; 3],
    global_a: f32,
) {
    let mut pen_x = start_x;
    for ch in text.chars() {
        let (metrics, bitmap) = font.rasterize(ch, size);
        let gx0 = (pen_x + metrics.xmin as f32).round() as i32;
        let gy0 = (baseline_y - metrics.height as f32 - metrics.ymin as f32).round() as i32;

        for row in 0..metrics.height {
            let py = gy0 + row as i32;
            if py < 0 || py >= h {
                continue;
            }
            let dst_row = (py * w) as usize;
            let src_row = row * metrics.width;
            for col in 0..metrics.width {
                let px = gx0 + col as i32;
                if px < 0 || px >= w {
                    continue;
                }
                let cov = bitmap[src_row + col];
                if cov == 0 {
                    continue;
                }
                let sa = (cov as f32 / 255.0) * global_a;
                let dst = buf[dst_row + px as usize];
                let da = ((dst >> 24) & 0xFF) as f32 / 255.0;
                let dr = ((dst >> 16) & 0xFF) as f32;
                let dg = ((dst >> 8) & 0xFF) as f32;
                let db = (dst & 0xFF) as f32;

                // Porter-Duff Source-Over in premultiplied space
                let inv_sa = 1.0 - sa;
                let out_a = (sa + da * inv_sa).clamp(0.0, 1.0);
                let out_r = (rgb[0] * sa + dr * inv_sa).clamp(0.0, 255.0);
                let out_g = (rgb[1] * sa + dg * inv_sa).clamp(0.0, 255.0);
                let out_b = (rgb[2] * sa + db * inv_sa).clamp(0.0, 255.0);

                buf[dst_row + px as usize] = (((out_a * 255.0).round() as u32) << 24)
                    | ((out_r.round() as u32) << 16)
                    | ((out_g.round() as u32) << 8)
                    | (out_b.round() as u32);
            }
        }
        pen_x += metrics.advance_width;
    }
}
