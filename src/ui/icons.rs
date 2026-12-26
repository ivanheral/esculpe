//! Iconos vectoriales propios y utilidades de UI minimalista.

use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, Vec2};

use super::theme::Palette;

#[derive(Clone, Copy)]
pub enum Icon {
    Settings,
    Close,
    Send,
    Stop,
    Paperclip,
    Export,
    More,
    Refresh,
    Copy,
    Save,
    Grid,
    Reset,
    Check,
}

pub fn draw_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, icon: Icon) {
    let r = size * 0.42;
    let stroke = Stroke::new((size * 0.105).max(1.25), color);
    match icon {
        Icon::Settings => {
            painter.circle_stroke(center, r * 0.48, stroke);
            for i in 0..6 {
                let a = (i as f32) * std::f32::consts::TAU / 6.0;
                let dir = Vec2::new(a.cos(), a.sin());
                painter.line_segment([center + dir * r * 0.64, center + dir * r * 1.02], stroke);
            }
        }
        Icon::Close => {
            let d = r * 0.68;
            painter.line_segment([center + Vec2::new(-d, -d), center + Vec2::new(d, d)], stroke);
            painter.line_segment([center + Vec2::new(d, -d), center + Vec2::new(-d, d)], stroke);
        }
        Icon::Send => {
            let top = center + Vec2::new(0.0, -r * 0.85);
            let bot = center + Vec2::new(0.0, r * 0.85);
            painter.line_segment([bot, top], stroke);
            painter.line_segment([top, top + Vec2::new(-r * 0.58, r * 0.58)], stroke);
            painter.line_segment([top, top + Vec2::new(r * 0.58, r * 0.58)], stroke);
        }
        Icon::Stop => {
            let rect = Rect::from_center_size(center, Vec2::splat(r * 1.05));
            painter.rect_filled(rect, CornerRadius::same(2), color);
        }
        Icon::Paperclip => {
            let pts = vec![
                center + Vec2::new(-r * 0.15, -r * 0.15),
                center + Vec2::new(r * 0.35, -r * 0.65),
                center + Vec2::new(r * 0.75, -r * 0.25),
                center + Vec2::new(-r * 0.20, r * 0.70),
                center + Vec2::new(-r * 0.72, r * 0.18),
                center + Vec2::new(r * 0.05, -r * 0.58),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        Icon::Export => {
            let top = center + Vec2::new(0.0, -r * 0.75);
            let mid = center + Vec2::new(0.0, r * 0.35);
            painter.line_segment([top, mid], stroke);
            painter.line_segment([mid, mid + Vec2::new(-r * 0.48, -r * 0.45)], stroke);
            painter.line_segment([mid, mid + Vec2::new(r * 0.48, -r * 0.45)], stroke);
            let y = center.y + r * 0.8;
            painter.line_segment(
                [Pos2::new(center.x - r * 0.75, y), Pos2::new(center.x + r * 0.75, y)],
                stroke,
            );
        }
        Icon::More => {
            for dx in [-r * 0.68, 0.0, r * 0.68] {
                painter.circle_filled(center + Vec2::new(dx, 0.0), (size * 0.085).max(1.2), color);
            }
        }
        Icon::Refresh => {
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let a = -0.3 + (i as f32 / 12.0) * (std::f32::consts::TAU * 0.78);
                    center + Vec2::new(a.cos(), a.sin()) * r * 0.72
                })
                .collect();
            if let Some(&last) = pts.last() {
                painter.line_segment([last, last + Vec2::new(-r * 0.36, -r * 0.10)], stroke);
                painter.line_segment([last, last + Vec2::new(r * 0.08, r * 0.36)], stroke);
            }
            painter.add(egui::Shape::line(pts, stroke));
        }
        Icon::Copy => {
            let back = Rect::from_center_size(
                center + Vec2::new(-r * 0.22, -r * 0.22),
                Vec2::new(r * 0.96, r * 1.12),
            );
            let front = Rect::from_center_size(
                center + Vec2::new(r * 0.22, r * 0.22),
                Vec2::new(r * 0.96, r * 1.12),
            );
            painter.rect_stroke(back, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            painter.rect_stroke(front, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
        }
        Icon::Save => {
            let box_rect = Rect::from_center_size(center, Vec2::splat(r * 1.48));
            painter.rect_stroke(box_rect, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            let slot = Rect::from_min_max(
                Pos2::new(box_rect.left() + r * 0.28, box_rect.top()),
                Pos2::new(box_rect.right() - r * 0.28, box_rect.top() + r * 0.50),
            );
            painter.rect_stroke(slot, CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(box_rect.left() + r * 0.30, box_rect.bottom() - r * 0.42),
                    Pos2::new(box_rect.right() - r * 0.30, box_rect.bottom() - r * 0.42),
                ],
                stroke,
            );
        }
        Icon::Grid => {
            let outer = Rect::from_center_size(center, Vec2::splat(r * 1.50));
            painter.rect_stroke(outer, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            painter.line_segment(
                [Pos2::new(center.x, outer.top()), Pos2::new(center.x, outer.bottom())],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(outer.left(), center.y), Pos2::new(outer.right(), center.y)],
                stroke,
            );
        }
        Icon::Reset => {
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * 0.25 + (i as f32 / 12.0) * (std::f32::consts::TAU * 0.78);
                    center + Vec2::new(-a.cos(), a.sin()) * r * 0.70
                })
                .collect();
            if let Some(&first) = pts.first() {
                painter.line_segment([first, first + Vec2::new(r * 0.40, -r * 0.05)], stroke);
                painter.line_segment([first, first + Vec2::new(r * 0.08, r * 0.38)], stroke);
            }
            painter.add(egui::Shape::line(pts, stroke));
        }
        Icon::Check => {
            painter.line_segment(
                [
                    center + Vec2::new(-r * 0.65, r * 0.05),
                    center + Vec2::new(-r * 0.15, r * 0.55),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + Vec2::new(-r * 0.15, r * 0.55),
                    center + Vec2::new(r * 0.72, -r * 0.45),
                ],
                stroke,
            );
        }
    }
}

pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    side: f32,
    fg: Color32,
    hover_bg: Color32,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::click());
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(8), hover_bg);
    }
    let color = if resp.hovered() {
        fg
    } else {
        fg.linear_multiply(0.85)
    };
    draw_icon(ui.painter(), rect.center(), side * 0.62, color, icon);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

pub fn section_label(ui: &mut egui::Ui, pal: Palette, text: &str) {
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .size(10.5)
            .strong()
            .color(pal.muted),
    );
}
