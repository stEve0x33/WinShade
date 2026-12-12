use std::collections::HashMap;
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiIcon {
    BrandEclipse,
    Dashboard,
    DisplayPrivacy,
    KeyboardSafety,
    PowerSystem,
    MoonEyeCare,
    OledBattery,
    SpotlightAperture,
    PrivacyLock,
    SunBrightness,
    WaveSmooth,
    Monitors,
    ShieldCheck,
    ClockIdle,
    PaletteTheme,
    RocketStartup,
    TrayDock,
    PowerExit,
    WinMinimize,
    WinMaximize,
    WinClose,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct IconCacheKey {
    icon: UiIcon,
    px_size: u32,
    rgba: [u8; 4],
}

#[derive(Default)]
pub struct VectorIconCache {
    textures: HashMap<IconCacheKey, TextureHandle>,
    brand_tex: Option<TextureHandle>,
}

impl VectorIconCache {
    pub fn brand_texture(&mut self, ctx: &egui::Context) -> TextureHandle {
        if let Some(tex) = &self.brand_tex {
            return tex.clone();
        }
        let raw = include_bytes!("../assets/icon_64_rgba.bin");
        let img = ColorImage::from_rgba_unmultiplied([64, 64], raw);
        let handle = ctx.load_texture("winshade_brand_64", img, TextureOptions::LINEAR);
        self.brand_tex = Some(handle.clone());
        handle
    }

    pub fn paint(
        &mut self,
        ui: &mut egui::Ui,
        icon: UiIcon,
        logical_size: f32,
        color: Color32,
    ) -> egui::Response {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(logical_size), egui::Sense::hover());
        self.paint_at(ui.ctx(), ui.painter(), icon, rect, color);
        resp
    }

    pub fn paint_at(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        icon: UiIcon,
        rect: egui::Rect,
        color: Color32,
    ) {
        if icon == UiIcon::BrandEclipse {
            let tex = self.brand_texture(ctx);
            painter.image(
                tex.id(),
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            return;
        }

        let ppp = ctx.pixels_per_point().clamp(1.0, 4.0);
        let px_size = ((rect.width().max(rect.height()) * ppp).round() as u32).clamp(12, 128);
        let rgba = color.to_srgba_unmultiplied();
        let key = IconCacheKey { icon, px_size, rgba };

        let tex = self.textures.entry(key).or_insert_with(|| {
            let svg = build_svg_markup(icon, rgba);
            let img = rasterize_svg(&svg, px_size);
            ctx.load_texture(
                format!("ico_{:?}_{}_{:02x}{:02x}{:02x}", icon, px_size, rgba[0], rgba[1], rgba[2]),
                img,
                TextureOptions::LINEAR,
            )
        });

        painter.image(
            tex.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

fn rasterize_svg(svg_str: &str, px_size: u32) -> ColorImage {
    let opt = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    if let Ok(tree) = resvg::usvg::Tree::from_str(svg_str, &opt, &resolvers) {
        if let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(px_size, px_size) {
            let sx = px_size as f32 / 24.0;
            let sy = px_size as f32 / 24.0;
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(sx, sy),
                &mut pixmap.as_mut(),
            );
            // Un-premultiply tiny_skia premultiplied RGBA for egui::ColorImage
            let mut straight = Vec::with_capacity((px_size * px_size * 4) as usize);
            for chunk in pixmap.data().chunks_exact(4) {
                let a = chunk[3];
                if a == 0 {
                    straight.extend_from_slice(&[0, 0, 0, 0]);
                } else {
                    let af = a as f32 / 255.0;
                    let r = ((chunk[0] as f32 / af).round() as u32).min(255) as u8;
                    let g = ((chunk[1] as f32 / af).round() as u32).min(255) as u8;
                    let b = ((chunk[2] as f32 / af).round() as u32).min(255) as u8;
                    straight.extend_from_slice(&[r, g, b, a]);
                }
            }
            return ColorImage::from_rgba_unmultiplied([px_size as usize, px_size as usize], &straight);
        }
    }
    let n = px_size as usize;
    ColorImage::new([n, n], vec![Color32::TRANSPARENT; n * n])
}

fn build_svg_markup(icon: UiIcon, rgba: [u8; 4]) -> String {
    let hex = format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2]);
    let op = rgba[3] as f32 / 255.0;
    let body = match icon {
        UiIcon::BrandEclipse => "",
        UiIcon::Dashboard => r#"
            <rect x="3" y="4" width="18" height="12.5" rx="2.5" stroke-width="1.8"/>
            <path d="M8.5 20h7M12 16.5V20" stroke-width="1.8" stroke-linecap="round"/>
            <path d="M7.5 13L15.5 7.5" stroke-width="1.6" stroke-linecap="round" stroke-opacity="0.75"/>
        "#,
        UiIcon::DisplayPrivacy => r#"
            <path d="M2.5 12S6 6 12 6s9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6Z" stroke-width="1.8" stroke-linejoin="round"/>
            <circle cx="12" cy="12" r="2.8" stroke-width="1.8"/>
            <path d="M4.2 19.8L19.8 4.2" stroke-width="1.6" stroke-linecap="round" stroke-opacity="0.55"/>
        "#,
        UiIcon::KeyboardSafety => r#"
            <rect x="2.5" y="5.5" width="19" height="13" rx="2.5" stroke-width="1.8"/>
            <path d="M6.5 9.5h1.2M10.2 9.5h1.2M13.8 9.5h1.2M17.3 9.5h.2M6.5 12.5h1.2M10.5 12.5h3M16.3 12.5h1.2M8 15.5h8" stroke-width="1.8" stroke-linecap="round"/>
        "#,
        UiIcon::PowerSystem => r#"
            <circle cx="12" cy="12" r="3.2" stroke-width="1.8"/>
            <path d="M12 2.8v2.1M12 19.1v2.1M4.9 4.9l1.5 1.5M17.6 17.6l1.5 1.5M2.8 12h2.1M19.1 12h2.1M4.9 19.1l1.5-1.5M17.6 6.4l1.5-1.5" stroke-width="1.8" stroke-linecap="round"/>
        "#,
        UiIcon::MoonEyeCare => r#"
            <path d="M20.2 14.6A8.4 8.4 0 0 1 9.4 3.8a8.4 8.4 0 1 0 10.8 10.8Z" stroke-width="1.8" stroke-linejoin="round"/>
            <path d="M16.8 4.5v2.6M15.5 5.8h2.6" stroke-width="1.6" stroke-linecap="round"/>
        "#,
        UiIcon::OledBattery => r#"
            <rect x="2.5" y="6.8" width="16.5" height="10.4" rx="2.3" stroke-width="1.8"/>
            <path d="M21.2 10.2v3.6" stroke-width="2" stroke-linecap="round"/>
            <path d="M11.6 9.3l-2.3 3.1h2.8l-1.9 2.9" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>
        "#,
        UiIcon::SpotlightAperture => r#"
            <circle cx="12" cy="12" r="8.8" stroke-width="1.8" stroke-dasharray="3.2 2.4"/>
            <circle cx="12" cy="12" r="4.2" stroke-width="1.8"/>
            <circle cx="12" cy="12" r="1.3" fill="currentColor"/>
        "#,
        UiIcon::PrivacyLock => r#"
            <rect x="4.8" y="10.5" width="14.4" height="9.8" rx="2.4" stroke-width="1.8"/>
            <path d="M8 10.5V7.6a4 4 0 0 1 8 0v2.9" stroke-width="1.8" stroke-linecap="round"/>
            <circle cx="12" cy="15.3" r="1.3" fill="currentColor"/>
        "#,
        UiIcon::SunBrightness => r#"
            <circle cx="12" cy="12" r="4.2" stroke-width="1.8"/>
            <path d="M12 3v2.2M12 18.8V21M5.6 5.6l1.5 1.5M16.9 16.9l1.5 1.5M3 12h2.2M18.8 12H21M5.6 18.4l1.5-1.5M16.9 7.1l1.5-1.5" stroke-width="1.8" stroke-linecap="round"/>
        "#,
        UiIcon::WaveSmooth => r#"
            <path d="M2.8 15.5c2.8 0 3.8-7 7.2-7s4.2 7 7.2 7c1.8 0 2.9-2.2 4-4" stroke-width="1.9" stroke-linecap="round"/>
            <circle cx="10" cy="8.5" r="1.4" fill="currentColor"/>
        "#,
        UiIcon::Monitors => r#"
            <rect x="2.5" y="4.5" width="13.5" height="9.5" rx="2" stroke-width="1.75"/>
            <rect x="9" y="8.5" width="12.5" height="8.5" rx="2" stroke-width="1.75"/>
            <path d="M12.5 19.8h5.5" stroke-width="1.75" stroke-linecap="round"/>
        "#,
        UiIcon::ShieldCheck => r#"
            <path d="M12 2.8l7.2 2.8v5.6c0 4.8-3.1 8.4-7.2 10-4.1-1.6-7.2-5.2-7.2-10V5.6L12 2.8Z" stroke-width="1.8" stroke-linejoin="round"/>
            <path d="M8.8 12.2l2.2 2.2 4.4-4.5" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>
        "#,
        UiIcon::ClockIdle => r#"
            <circle cx="12" cy="12" r="8.8" stroke-width="1.8"/>
            <path d="M12 7.2v5.1l3.4 2" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>
        "#,
        UiIcon::PaletteTheme => r#"
            <path d="M12 3.2a8.8 8.8 0 1 0 0 17.6c1.5 0 2.5-1.1 2.5-2.4 0-.7-.3-1.3-.7-1.8-.4-.5-.6-1-.6-1.5 0-1.2 1-2.1 2.3-2.1h1.7A3.6 3.6 0 0 0 20.8 9.4C20.8 5.9 16.9 3.2 12 3.2Z" stroke-width="1.75"/>
            <circle cx="8.2" cy="10.2" r="1.1" fill="currentColor"/>
            <circle cx="11.5" cy="7.5" r="1.1" fill="currentColor"/>
            <circle cx="15.5" cy="8.6" r="1.1" fill="currentColor"/>
        "#,
        UiIcon::RocketStartup => r#"
            <path d="M12 3.5v7.2" stroke-width="2" stroke-linecap="round"/>
            <path d="M7.2 6.3a7.8 7.8 0 1 0 9.6 0" stroke-width="1.85" stroke-linecap="round"/>
        "#,
        UiIcon::TrayDock => r#"
            <rect x="3" y="4.5" width="18" height="15" rx="2.5" stroke-width="1.8"/>
            <path d="M3.5 15h17" stroke-width="1.6"/>
            <circle cx="16.8" cy="17.2" r="1.1" fill="currentColor"/>
            <circle cx="13.5" cy="17.2" r="1.1" fill="currentColor"/>
        "#,
        UiIcon::PowerExit => r#"
            <path d="M10 4.5H6.5A2.5 2.5 0 0 0 4 7v10a2.5 2.5 0 0 0 2.5 2.5H10" stroke-width="1.8" stroke-linecap="round"/>
            <path d="M15.5 8.2L19.8 12l-4.3 3.8M9.8 12h9.6" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>
        "#,
        UiIcon::WinMinimize => r#"
            <path d="M6.5 12h11" stroke-width="1.5" stroke-linecap="round"/>
        "#,
        UiIcon::WinMaximize => r#"
            <rect x="7" y="7" width="10" height="10" rx="1.2" stroke-width="1.45"/>
        "#,
        UiIcon::WinClose => r#"
            <path d="M7.2 7.2l9.6 9.6M16.8 7.2l-9.6 9.6" stroke-width="1.55" stroke-linecap="round"/>
        "#,
    };

    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{hex}" color="{hex}" opacity="{op:.3}">{body}</svg>"#
    )
}
