//! Paleta oscura minimalista, tonos de estado y configuración visual global de egui.

use egui::{Color32, CornerRadius, Stroke, Vec2};

/// Color de fondo del visor 3D (gris carbón suave).
pub const VIEWER_BG: Color32 = Color32::from_rgb(24, 27, 33);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    Info,
    Ok,
    Error,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub canvas: Color32,
    pub surface: Color32,
    pub surface_alt: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub user_bubble: Color32,
    pub user_text: Color32,
    pub error_bg: Color32,
    pub error_text: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub danger: Color32,
    pub pill_bg: Color32,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            canvas: Color32::from_rgb(16, 18, 22),
            surface: Color32::from_rgb(23, 26, 32),
            surface_alt: Color32::from_rgb(31, 35, 43),
            border: Color32::from_rgb(43, 49, 60),
            text: Color32::from_rgb(232, 236, 242),
            muted: Color32::from_rgb(138, 147, 164),
            accent: Color32::from_rgb(76, 130, 246),
            accent_text: Color32::WHITE,
            user_bubble: Color32::from_rgb(42, 49, 64),
            user_text: Color32::from_rgb(242, 245, 250),
            error_bg: Color32::from_rgb(56, 26, 28),
            error_text: Color32::from_rgb(248, 174, 174),
            ok: Color32::from_rgb(74, 200, 118),
            warn: Color32::from_rgb(240, 176, 68),
            danger: Color32::from_rgb(228, 92, 92),
            pill_bg: Color32::from_rgba_unmultiplied(23, 26, 32, 228),
        }
    }
}

/// Aplica el sistema visual minimalista oscuro a egui.
pub fn apply_theme(ctx: &egui::Context) {
    let pal = Palette::dark();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = pal.canvas;
    visuals.window_fill = pal.surface;
    visuals.extreme_bg_color = pal.surface_alt;
    visuals.faint_bg_color = pal.surface_alt;
    visuals.override_text_color = Some(pal.text);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.window_stroke = Stroke::new(1.0, pal.border);
    visuals.selection.bg_fill = pal.accent.linear_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0, pal.accent);

    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.text);

    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    visuals.widgets.inactive.bg_fill = pal.surface_alt;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::TRANSPARENT);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.text);

    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    visuals.widgets.hovered.bg_fill = pal.surface_alt;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.border);

    visuals.widgets.active.corner_radius = CornerRadius::same(8);
    visuals.widgets.active.bg_fill = pal.surface_alt;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, pal.accent);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.scroll.bar_width = 5.0;
    style.spacing.scroll.floating = true;
    ctx.set_global_style(style);
}
