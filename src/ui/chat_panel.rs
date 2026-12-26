//! Panel de conversación con streaming SSE en vivo, razonamiento colapsable,
//! botones Copiar / Guardar / Reintentar y composer unificado.

use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, Vec2};

use crate::chat::{ChatState, Role};
use crate::engine;
use crate::generator;
use crate::settings::Settings;

use super::icons::{Icon, draw_icon, icon_button};
use super::theme::Palette;

pub struct ChatPanelContext<'a> {
    pub chat: &'a mut ChatState,
    pub settings: &'a mut Settings,
    pub can_export: bool,
    pub engine_busy: bool,
    pub running_engine_id: Option<&'a str>,
}

#[derive(Default)]
pub struct ChatPanelOutput {
    pub send_user: bool,
    pub quick_prompt: Option<&'static str>,
    pub cancel_chat: bool,
    pub retry_error: bool,
    pub attach_image: bool,
    pub export_model: bool,
    pub clear_chat: bool,
    pub clear_scene: bool,
    pub run_engine: Option<(String, String)>,
    pub save_script: Option<(String, String)>,
    pub stop_engine: bool,
    pub copied_notice: Option<&'static str>,
    pub reasoning_changed: bool,
}

pub fn show_chat_panel(ui: &mut egui::Ui, c: ChatPanelContext<'_>) -> ChatPanelOutput {
    let pal = Palette::dark();
    let mut out = ChatPanelOutput::default();

    let chips_h = if c.chat.pending_images.is_empty() {
        0.0
    } else {
        28.0 * c.chat.pending_images.len().div_ceil(4) as f32 + 6.0
    };
    let composer_h = 104.0 + chips_h;

    let area = ui.available_rect_before_wrap();
    let msgs_rect = Rect::from_min_size(
        area.min,
        Vec2::new(area.width(), (area.height() - composer_h - 10.0).max(40.0)),
    );
    let composer_rect = Rect::from_min_size(
        Pos2::new(area.min.x, area.max.y - composer_h),
        Vec2::new(area.width(), composer_h),
    );

    let last_idx = c.chat.messages.len().saturating_sub(1);
    let has_user_msg = c.chat.messages.iter().any(|m| m.role == Role::User);

    // Historial o estado vacío de bienvenida.
    let mut msgs_ui = ui.new_child(egui::UiBuilder::new().max_rect(msgs_rect));
    if c.chat.messages.is_empty() && !c.chat.busy {
        msgs_ui.vertical_centered(|ui| {
            let top_pad = (msgs_rect.height() * 0.30).max(20.0);
            ui.add_space(top_pad);
            ui.label(
                egui::RichText::new("esculpe")
                    .size(26.0)
                    .strong()
                    .color(pal.text),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Describe una pieza o arrastra una imagen de referencia")
                    .size(13.0)
                    .color(pal.muted),
            );
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                let row_w = 340.0_f32.min(ui.available_width());
                let pad = ((ui.available_width() - row_w) * 0.5).max(0.0);
                ui.add_space(pad);
                for (label, prompt) in [
                    (
                        "Cubo biselado",
                        "Crea una placa de 4×2×0.4 con esquinas biseladas y agujero central.",
                    ),
                    (
                        "Soporte",
                        "Modela un soporte en L mecánico con refuerzos y dos taladros.",
                    ),
                    (
                        "Torre",
                        "Haz una torre minimalista con base cilíndrica, cuerpo y cúpula.",
                    ),
                ] {
                    let chip = egui::Button::new(
                        egui::RichText::new(label).size(12.0).color(pal.text),
                    )
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0, pal.border))
                    .corner_radius(CornerRadius::same(255))
                    .min_size(Vec2::new(84.0, 28.0));
                    if ui
                        .add(chip)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        out.quick_prompt = Some(prompt);
                    }
                }
            });
        });
    } else {
        egui::ScrollArea::vertical()
            .id_salt("chat_history")
            .stick_to_bottom(true)
            .show(&mut msgs_ui, |ui| {
                ui.add_space(4.0);
                let screen = ui.available_width();
                for (idx, m) in c.chat.messages.iter().enumerate() {
                    let is_user = m.role == Role::User;
                    let (bg, border, align, fg) = if is_user {
                        (pal.user_bubble, Stroke::NONE, egui::Align::RIGHT, pal.user_text)
                    } else if m.is_error {
                        (
                            pal.error_bg,
                            Stroke::new(1.0, pal.danger.linear_multiply(0.35)),
                            egui::Align::LEFT,
                            pal.error_text,
                        )
                    } else {
                        (pal.surface, Stroke::new(1.0, pal.border), egui::Align::LEFT, pal.text)
                    };
                    let text = m.plain();
                    let img_count = m.image_count();
                    let width = (screen * 0.86).max(160.0);

                    if m.is_auto {
                        ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                            let label = if img_count > 0 {
                                "Revisión visual automática"
                            } else {
                                "Auto-reparación"
                            };
                            egui::CollapsingHeader::new(
                                egui::RichText::new(label).size(11.0).color(pal.muted),
                            )
                            .id_salt(("auto_msg", idx))
                            .default_open(false)
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(&text).size(11.5).color(pal.muted));
                            });
                            ui.add_space(4.0);
                        });
                        continue;
                    }

                    ui.with_layout(egui::Layout::top_down(align), |ui| {
                        egui::Frame::new()
                            .fill(bg)
                            .stroke(border)
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(egui::Margin::symmetric(13, 10))
                            .show(ui, |ui| {
                                ui.set_max_width(width);
                                if img_count > 0 {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{img_count} imagen(es) adjunta(s)"
                                        ))
                                        .size(11.0)
                                        .color(fg.linear_multiply(0.75)),
                                    );
                                    ui.add_space(2.0);
                                }
                                if !is_user && !m.is_error {
                                    if let Some(reasoning) =
                                        m.reasoning.as_deref().filter(|s| !s.is_empty())
                                    {
                                        ui.horizontal(|ui| {
                                            egui::CollapsingHeader::new(
                                                egui::RichText::new("Razonamiento")
                                                    .size(11.0)
                                                    .color(pal.muted),
                                            )
                                            .id_salt(("msg_reasoning", idx))
                                            .default_open(false)
                                            .show(ui, |ui| {
                                                egui::Frame::new()
                                                    .fill(pal.surface_alt)
                                                    .corner_radius(CornerRadius::same(8))
                                                    .inner_margin(egui::Margin::same(8))
                                                    .show(ui, |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(reasoning)
                                                                    .size(11.5)
                                                                    .color(pal.muted),
                                                            )
                                                            .selectable(true),
                                                        );
                                                    });
                                            });
                                            if icon_button(
                                                ui,
                                                Icon::Copy,
                                                20.0,
                                                pal.muted,
                                                pal.surface_alt,
                                                "Copiar razonamiento",
                                            )
                                            .clicked()
                                            {
                                                ui.ctx().copy_text(reasoning.to_string());
                                                out.copied_notice = Some("Razonamiento copiado");
                                            }
                                        });
                                        ui.add_space(4.0);
                                    }
                                    let (prose, code_opt) =
                                        generator::split_code_fence(&text, &c.settings.engine_pref);
                                    if !prose.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&prose).size(13.5).color(fg),
                                            )
                                            .selectable(true),
                                        );
                                    }
                                    if let Some((tag, code)) = code_opt {
                                        let is_py = engine::executes_python(&tag);
                                        if !prose.is_empty() {
                                            ui.add_space(6.0);
                                        }
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(tag.to_uppercase())
                                                    .size(10.5)
                                                    .strong()
                                                    .color(pal.muted),
                                            );
                                            if tag != "esculpe" {
                                                let label = if is_py
                                                    && !c.settings.allow_python_exec
                                                {
                                                    "Ejecutar (Python)"
                                                } else {
                                                    "Ejecutar"
                                                };
                                                let btn = egui::Button::new(
                                                    egui::RichText::new(label)
                                                        .size(11.5)
                                                        .strong()
                                                        .color(pal.accent_text),
                                                )
                                                .fill(pal.accent)
                                                .corner_radius(CornerRadius::same(255))
                                                .min_size(Vec2::new(66.0, 22.0));
                                                if ui
                                                    .add_enabled(!c.engine_busy, btn)
                                                    .on_hover_cursor(
                                                        egui::CursorIcon::PointingHand,
                                                    )
                                                    .clicked()
                                                {
                                                    out.run_engine =
                                                        Some((tag.clone(), code.clone()));
                                                }
                                            }
                                            if icon_button(
                                                ui,
                                                Icon::Copy,
                                                22.0,
                                                pal.muted,
                                                pal.surface_alt,
                                                "Copiar código",
                                            )
                                            .clicked()
                                            {
                                                ui.ctx().copy_text(code.clone());
                                                out.copied_notice = Some("Código copiado");
                                            }
                                            if icon_button(
                                                ui,
                                                Icon::Save,
                                                22.0,
                                                pal.muted,
                                                pal.surface_alt,
                                                "Guardar script",
                                            )
                                            .clicked()
                                            {
                                                out.save_script = Some((tag.clone(), code.clone()));
                                            }
                                        });
                                        egui::CollapsingHeader::new(
                                            egui::RichText::new("Ver código")
                                                .size(11.5)
                                                .color(pal.muted),
                                        )
                                        .id_salt(("msg_code", idx))
                                        .default_open(is_py && !c.settings.allow_python_exec)
                                        .show(ui, |ui| {
                                            egui::Frame::new()
                                                .fill(pal.surface_alt)
                                                .corner_radius(CornerRadius::same(8))
                                                .inner_margin(egui::Margin::same(8))
                                                .show(ui, |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(code)
                                                                .monospace()
                                                                .size(11.5)
                                                                .color(pal.text),
                                                        )
                                                        .selectable(true),
                                                    );
                                                });
                                        });
                                    }
                                } else {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&text).size(13.5).color(fg),
                                        )
                                        .selectable(true),
                                    );
                                    if m.is_error && idx == last_idx && has_user_msg && !c.chat.busy
                                    {
                                        ui.add_space(6.0);
                                        let retry_btn = egui::Button::new(
                                            egui::RichText::new("Reintentar")
                                                .size(11.5)
                                                .color(pal.text),
                                        )
                                        .fill(pal.surface_alt)
                                        .stroke(Stroke::new(1.0, pal.border))
                                        .corner_radius(CornerRadius::same(255));
                                        if ui
                                            .add(retry_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            out.retry_error = true;
                                        }
                                    }
                                }
                            });
                    });
                    ui.add_space(6.0);
                }

                // Burbuja de respuesta en streaming SSE en tiempo real.
                if c.chat.busy {
                    let width = (screen * 0.86).max(160.0);
                    ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                        egui::Frame::new()
                            .fill(pal.surface)
                            .stroke(Stroke::new(1.0, pal.border))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(egui::Margin::symmetric(13, 10))
                            .show(ui, |ui| {
                                ui.set_max_width(width);
                                let has_r = !c.chat.streaming_reasoning.trim().is_empty();
                                let has_c = !c.chat.streaming_content.trim().is_empty();
                                if has_r {
                                    egui::CollapsingHeader::new(
                                        egui::RichText::new("Razonando…")
                                            .size(11.0)
                                            .color(pal.muted),
                                    )
                                    .id_salt("streaming_reasoning_hdr")
                                    .default_open(!has_c)
                                    .show(ui, |ui| {
                                        egui::Frame::new()
                                            .fill(pal.surface_alt)
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(egui::Margin::same(8))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(
                                                            &c.chat.streaming_reasoning,
                                                        )
                                                        .size(11.5)
                                                        .color(pal.muted),
                                                    )
                                                    .selectable(true),
                                                );
                                            });
                                    });
                                    if has_c {
                                        ui.add_space(4.0);
                                    }
                                }
                                if has_c {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&c.chat.streaming_content)
                                                .size(13.0)
                                                .color(pal.text),
                                        )
                                        .selectable(true),
                                    );
                                } else if !has_r {
                                    ui.label(
                                        egui::RichText::new("Generando…")
                                            .size(12.5)
                                            .color(pal.muted),
                                    );
                                }
                            });
                    });
                }
            });
    }

    // Composer unificado en una sola tarjeta limpia.
    let mut composer_ui = ui.new_child(egui::UiBuilder::new().max_rect(composer_rect));
    let input_id = egui::Id::new("chat_input_box");
    let had_focus = composer_ui.memory(|mem| mem.has_focus(input_id));
    let send_via_enter = had_focus
        && composer_ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let can_send = !c.chat.input.trim().is_empty() || !c.chat.pending_images.is_empty();
    let card_stroke = if had_focus {
        Stroke::new(1.2, pal.accent.linear_multiply(0.8))
    } else {
        Stroke::new(1.0, pal.border)
    };

    egui::Frame::new()
        .fill(pal.surface)
        .stroke(card_stroke)
        .corner_radius(CornerRadius::same(14))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(&mut composer_ui, |ui| {
            ui.set_min_size(Vec2::new(
                composer_rect.width() - 22.0,
                composer_rect.height() - 18.0,
            ));
            if !c.chat.pending_images.is_empty() {
                let mut remove: Option<usize> = None;
                ui.horizontal_wrapped(|ui| {
                    for (i, _) in c.chat.pending_images.iter().enumerate() {
                        egui::Frame::new()
                            .fill(pal.surface_alt)
                            .stroke(Stroke::new(1.0, pal.border))
                            .corner_radius(CornerRadius::same(255))
                            .inner_margin(egui::Margin::symmetric(9, 3))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.label(
                                        egui::RichText::new(format!("Imagen {}", i + 1))
                                            .size(11.5)
                                            .color(pal.text),
                                    );
                                    if icon_button(
                                        ui,
                                        Icon::Close,
                                        14.0,
                                        pal.muted,
                                        pal.surface,
                                        "Quitar",
                                    )
                                    .clicked()
                                    {
                                        remove = Some(i);
                                    }
                                });
                            });
                    }
                });
                if let Some(i) = remove {
                    c.chat.pending_images.remove(i);
                }
                ui.add_space(4.0);
            }

            let text_edit = egui::TextEdit::multiline(&mut c.chat.input)
                .id(input_id)
                .frame(egui::Frame::NONE)
                .hint_text("Describe un modelo 3D…  (Enter envía, Shift+Enter nueva línea)")
                .desired_rows(2)
                .desired_width(f32::INFINITY);
            ui.add_sized(Vec2::new(ui.available_width(), 48.0), text_edit);

            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if icon_button(
                    ui,
                    Icon::Paperclip,
                    28.0,
                    pal.muted,
                    pal.surface_alt,
                    "Adjuntar imagen",
                )
                .clicked()
                {
                    out.attach_image = true;
                }
                if c.can_export
                    && icon_button(
                        ui,
                        Icon::Export,
                        28.0,
                        pal.muted,
                        pal.surface_alt,
                        "Exportar modelo",
                    )
                    .clicked()
                {
                    out.export_model = true;
                }
                let (more_rect, more_resp) =
                    ui.allocate_exact_size(Vec2::splat(28.0), egui::Sense::click());
                if more_resp.hovered() {
                    ui.painter()
                        .rect_filled(more_rect, CornerRadius::same(8), pal.surface_alt);
                }
                draw_icon(ui.painter(), more_rect.center(), 17.0, pal.muted, Icon::More);
                egui::Popup::menu(&more_resp.on_hover_cursor(egui::CursorIcon::PointingHand)).show(
                    |ui| {
                        if ui.button("Limpiar conversación").clicked() {
                            out.clear_chat = true;
                            ui.close();
                        }
                        if ui.button("Vaciar escena 3D").clicked() {
                            out.clear_scene = true;
                            ui.close();
                        }
                    },
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if c.chat.busy {
                        let (brect, bresp) =
                            ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::click());
                        ui.painter().circle_filled(brect.center(), 14.0, pal.danger);
                        draw_icon(ui.painter(), brect.center(), 15.0, Color32::WHITE, Icon::Stop);
                        if bresp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Detener respuesta")
                            .clicked()
                        {
                            out.cancel_chat = true;
                        }
                    } else {
                        let bg = if can_send { pal.accent } else { pal.surface_alt };
                        let fg = if can_send { pal.accent_text } else { pal.muted };
                        let (brect, bresp) =
                            ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::click());
                        ui.painter().circle_filled(brect.center(), 14.0, bg);
                        draw_icon(ui.painter(), brect.center(), 16.0, fg, Icon::Send);
                        if bresp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Enviar (Enter)")
                            .clicked()
                            && can_send
                        {
                            out.send_user = true;
                        }
                    }

                    if c.engine_busy {
                        if icon_button(
                            ui,
                            Icon::Stop,
                            24.0,
                            pal.danger,
                            pal.surface_alt,
                            "Detener motor",
                        )
                        .clicked()
                        {
                            out.stop_engine = true;
                        }
                        let eng_lbl = c
                            .running_engine_id
                            .map(|id| format!("Modelando ({id})…"))
                            .unwrap_or_else(|| "Modelando…".into());
                        ui.label(egui::RichText::new(eng_lbl).size(11.5).color(pal.muted));
                    } else {
                        // Selector rápido de esfuerzo de razonamiento en el propio chat.
                        let r_label = match c.settings.reasoning_effort.as_str() {
                            "none" => "Sin razon.",
                            "low" => "Bajo",
                            "medium" => "Medio",
                            "high" => "Alto",
                            "xhigh" => "Máx",
                            _ => {
                                if c.settings.detail_level == "hero" {
                                    "Auto·Alto"
                                } else {
                                    "Auto"
                                }
                            }
                        };
                        egui::ComboBox::from_id_salt("chat_reasoning_select")
                            .width(78.0)
                            .selected_text(egui::RichText::new(r_label).size(11.0).color(pal.muted))
                            .show_ui(ui, |ui| {
                                for (val, label) in [
                                    ("auto", "Auto"),
                                    ("none", "Ninguno"),
                                    ("low", "Bajo"),
                                    ("high", "Alto"),
                                    ("xhigh", "Máximo"),
                                ] {
                                    if ui
                                        .selectable_value(
                                            &mut c.settings.reasoning_effort,
                                            val.into(),
                                            label,
                                        )
                                        .changed()
                                    {
                                        out.reasoning_changed = true;
                                    }
                                }
                            });
                        let model_tag: String = c.settings.model.chars().take(18).collect();
                        ui.label(egui::RichText::new(model_tag).size(11.0).color(pal.muted));
                    }
                });
            });
        });

    if send_via_enter && !c.chat.busy && can_send {
        out.send_user = true;
    }

    out
}
