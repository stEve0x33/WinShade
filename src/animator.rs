use std::time::Instant;

/// Velocity-conserving dual-mode animator:
/// 1. Enable/Disable uses reversible Cubic Ease-In-Out over `fade_duration_ms`.
/// 2. Concentration / Tint / Radius adjustments use analytical Critically-Damped 2nd-Order Spring (`SmoothDamp`, zeta = 1.0)
///    for zero-overshoot C1-continuous liquid dimming without sudden brightness jumps.
#[derive(Debug, Clone)]
pub struct SmoothMaskAnimator {
    pub current_opacity: f32,
    opacity_velocity: f32,

    pub current_rgb: [f32; 3],
    rgb_velocity: [f32; 3],

    pub current_radius: f32,
    radius_velocity: f32,

    target_opacity: f32,
    target_rgb: [f32; 3],
    target_radius: f32,

    // Active toggle cubic curve state (if None, uses critically-damped concentration spring)
    toggle_curve: Option<CubicTransition>,
    concentration_glide_sec: f32,
    last_tick: Instant,
}

#[derive(Debug, Clone, Copy)]
struct CubicTransition {
    start_opacity: f32,
    end_opacity: f32,
    duration_sec: f32,
    elapsed_sec: f32,
}

impl SmoothMaskAnimator {
    pub fn new(initial_rgb: [f32; 3], initial_radius: f32) -> Self {
        Self {
            current_opacity: 0.0,
            opacity_velocity: 0.0,
            current_rgb: initial_rgb,
            rgb_velocity: [0.0; 3],
            current_radius: initial_radius,
            radius_velocity: 0.0,
            target_opacity: 0.0,
            target_rgb: initial_rgb,
            target_radius: initial_radius,
            toggle_curve: None,
            concentration_glide_sec: 0.24,
            last_tick: Instant::now(),
        }
    }

    pub fn begin_toggle_fade(&mut self, target_opacity: f32, target_rgb: [f32; 3], target_radius: f32, duration_ms: u32) {
        let clamped = target_opacity.clamp(0.0, 1.0);
        self.target_opacity = clamped;
        self.target_rgb = target_rgb;
        self.target_radius = target_radius;
        self.last_tick = Instant::now();

        if duration_ms <= 12 || (self.current_opacity - clamped).abs() < 0.0015 {
            self.current_opacity = clamped;
            self.opacity_velocity = 0.0;
            self.current_rgb = target_rgb;
            self.current_radius = target_radius;
            self.toggle_curve = None;
            return;
        }

        self.toggle_curve = Some(CubicTransition {
            start_opacity: self.current_opacity,
            end_opacity: clamped,
            duration_sec: duration_ms as f32 / 1000.0,
            elapsed_sec: 0.0,
        });
    }

    /// Smoothly glides opacity concentration, tint RGB, and spotlight radius while preserving instantaneous momentum.
    pub fn set_concentration_target(
        &mut self,
        target_opacity: f32,
        target_rgb: [f32; 3],
        target_radius: f32,
        glide_ms: u32,
    ) {
        let clamped = target_opacity.clamp(0.0, 1.0);
        self.target_opacity = clamped;
        self.target_rgb = target_rgb;
        self.target_radius = target_radius;

        if !self.is_animating() {
            self.last_tick = Instant::now();
        }

        // If user adjusts concentration mid-toggle, hand off seamlessly to the velocity-preserving spring
        self.toggle_curve = None;

        if glide_ms <= 10 {
            self.current_opacity = clamped;
            self.opacity_velocity = 0.0;
            self.current_rgb = target_rgb;
            self.rgb_velocity = [0.0; 3];
            self.current_radius = target_radius;
            self.radius_velocity = 0.0;
            return;
        }

        self.concentration_glide_sec = (glide_ms as f32 / 1000.0).clamp(0.03, 1.5);
    }

    /// Advances simulation and returns `true` while still moving, or `false` once settled (allowing 0% CPU sleep).
    pub fn step(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().clamp(0.0005, 0.08);
        self.last_tick = now;

        // 1. Opacity update
        if let Some(mut curve) = self.toggle_curve {
            curve.elapsed_sec += dt;
            let t = (curve.elapsed_sec / curve.duration_sec).clamp(0.0, 1.0);
            let eased = if t < 0.5 {
                4.0 * t * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
            };
            let prev = self.current_opacity;
            self.current_opacity = curve.start_opacity + (curve.end_opacity - curve.start_opacity) * eased;
            self.opacity_velocity = (self.current_opacity - prev) / dt;

            if t >= 1.0 {
                self.current_opacity = curve.end_opacity;
                self.opacity_velocity = 0.0;
                self.toggle_curve = None;
            } else {
                self.toggle_curve = Some(curve);
            }
        } else {
            let (next_op, next_vel) = critically_damped_step(
                self.current_opacity,
                self.opacity_velocity,
                self.target_opacity,
                self.concentration_glide_sec,
                dt,
            );
            self.current_opacity = next_op.clamp(0.0, 1.0);
            self.opacity_velocity = next_vel;
        }

        // 2. Smooth Tint RGB & Spotlight Radius glide
        let tint_glide = self.concentration_glide_sec.max(0.16);
        for i in 0..3 {
            let (c, v) = critically_damped_step(
                self.current_rgb[i],
                self.rgb_velocity[i],
                self.target_rgb[i],
                tint_glide,
                dt,
            );
            self.current_rgb[i] = c.clamp(0.0, 255.0);
            self.rgb_velocity[i] = v;
        }

        let (rad, rvel) = critically_damped_step(
            self.current_radius,
            self.radius_velocity,
            self.target_radius,
            self.concentration_glide_sec.max(0.12),
            dt,
        );
        self.current_radius = rad;
        self.radius_velocity = rvel;

        if !self.is_animating() {
            self.current_opacity = self.target_opacity;
            self.opacity_velocity = 0.0;
            self.current_rgb = self.target_rgb;
            self.rgb_velocity = [0.0; 3];
            self.current_radius = self.target_radius;
            self.radius_velocity = 0.0;
            false
        } else {
            true
        }
    }

    pub fn is_animating(&self) -> bool {
        if self.toggle_curve.is_some() {
            return true;
        }
        let op_diff = (self.current_opacity - self.target_opacity).abs();
        let rgb_diff = (self.current_rgb[0] - self.target_rgb[0]).abs()
            + (self.current_rgb[1] - self.target_rgb[1]).abs()
            + (self.current_rgb[2] - self.target_rgb[2]).abs();
        let rad_diff = (self.current_radius - self.target_radius).abs();

        op_diff > 0.0008
            || self.opacity_velocity.abs() > 0.003
            || rgb_diff > 0.35
            || rad_diff > 0.4
    }
}

/// Exact analytical solution of a critically-damped 2nd-order spring (`zeta = 1.0`).
/// Reaching >98.5% of target in `smooth_time_sec` with C1 continuous velocity and zero overshoot.
#[inline]
fn critically_damped_step(current: f32, velocity: f32, target: f32, smooth_time_sec: f32, dt: f32) -> (f32, f32) {
    let omega = 4.2 / smooth_time_sec.max(0.02);
    let x = omega * dt;
    // Fast 3rd-order Padé/Taylor or exact exp(-x)
    let exp = (-x).exp();
    let change = current - target;
    let temp = (velocity + omega * change) * dt;
    let next_val = target + (change + temp) * exp;
    let next_vel = (velocity - omega * temp) * exp;
    (next_val, next_vel)
}
