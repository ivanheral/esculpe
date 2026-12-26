//! Popup modal de Ajustes con borrador (`draft`) para rollback limpio al cancelar.

use std::collections::BTreeMap;

use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, Vec2};

use crate::engine;
use crate::settings::Settings;

use super::icons::{Icon, draw_icon, icon_button, section_label};
use super::theme::{Palette, StatusTone};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    Connection,
    Engines,
    Export,
    Advanced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineOp {
    Install,
    Update,
    Uninstall,
}

pub struct SettingsModalContext<'a> {
    pub tab: &'a mut SettingsTab,
    pub draft: &'a mut Settings,
    pub engine_status: &'a BTreeMap<String, Result<String, String>>,
    pub engine_specs: &'a BTreeMap<String, String>,
    pub engine_managed: &'a BTreeMap<String, bool>,
    pub probe_busy: bool,
    pub probed_once: bool,
    pub updating: bool,
    pub running_engine_id: Option<&'a str>,
    pub status: &'a str,
    pub status_tone: StatusTone,
}

#[derive(Default)]
pub struct SettingsModalOutput {
    pub close: bool,
    pub save: bool,
    pub probe_requested: bool,
    pub engine_op: Option<(&'static str, EngineOp)>,
}

fn toggle_export_format(settings: &mut Settings, fmt: &str, checked: bool) {
    settings.export_formats.retain(|f| f != fmt);
    if checked {
        settings.export_formats.push(fmt.to_string());
    }
}

pub fn show_settings_modal(
    ctx: &egui::Context,
    m: SettingsModalContext<'_>,
) -> SettingsModalOutput {
    let pal = Palette::dark();
    let screen = ctx.content_rect();
    let modal_w = (screen.width() - 64.0).clamp(520.0, 720.0);
    let modal_h = (screen.height() - 56.0).clamp(380.0, 520.0);

    let mut out = SettingsModalOutput {
        close: ctx.input(|i| i.key_pressed(egui::Key::Escape)),
        probe_requested: !m.probed_once && !m.probe_busy,
        ..Default::default()
    };

    // Backdrop semitransparente que captura clics/arrastres detrás del modal y cierra al clicar fuera.
    egui::Area::new(egui::Id::new("settings_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (_, resp) =
                ui.allocate_exact_size(screen.size(), egui::Sense::click_and_drag());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(6, 8, 12, 165),
            );
            if resp.clicked() {
                out.close = true;
            }
        });

    egui::Area::new(egui::Id::new("settings_modal"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            let frame = egui::Frame::new()
                .fill(pal.surface)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(16))
                .shadow(egui::Shadow {
                    offset: [0, 14],
                    blur: 40,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
                })
                .inner_margin(egui::Margin::ZERO);

            frame.show(ui, |ui| {
                ui.set_min_size(Vec2::new(modal_w, modal_h));
                ui.set_max_size(Vec2::new(modal_w, modal_h));
                let total = ui.max_rect();
                let sidebar_w = 166.0;
                let footer_h = 54.0;
                let sidebar_rect = Rect::from_min_size(
                    total.min,
                    Vec2::new(sidebar_w, total.height() - footer_h),
                );
                let content_rect = Rect::from_min_size(
                    Pos2::new(total.left() + sidebar_w, total.top()),
                    Vec2::new(total.width() - sidebar_w, total.height() - footer_h),
                );
                let footer_rect = Rect::from_min_size(
                    Pos2::new(total.left(), total.bottom() - footer_h),
                    Vec2::new(total.width(), footer_h),
                );

                // Fondo sutil de la barra lateral + divisores finos.
                ui.painter().rect_filled(
                    sidebar_rect,
                    CornerRadius {
                        nw: 16,
                        sw: 0,
                        ne: 0,
                        se: 0,
                    },
                    pal.canvas.linear_multiply(0.85),
                );
                ui.painter().line_segment(
                    [
                        Pos2::new(sidebar_rect.right(), total.top()),
                        Pos2::new(sidebar_rect.right(), footer_rect.top()),
                    ],
                    Stroke::new(1.0, pal.border),
                );
                ui.painter().line_segment(
                    [
                        Pos2::new(total.left(), footer_rect.top()),
                        Pos2::new(total.right(), footer_rect.top()),
                    ],
                    Stroke::new(1.0, pal.border),
                );

                // Sidebar de pestañas.
                let mut sb_ui = ui.new_child(
                    egui::UiBuilder::new().max_rect(sidebar_rect.shrink2(Vec2::new(12.0, 16.0))),
                );
                sb_ui.label(
                    egui::RichText::new("Ajustes")
                        .size(16.0)
                        .strong()
                        .color(pal.text),
                );
                sb_ui.add_space(12.0);
                let ready_count = m.engine_status.values().filter(|r| r.is_ok()).count();
                let engines_label = if m.engine_status.is_empty() {
                    "Motores".to_string()
                } else {
                    format!("Motores  {ready_count}/{}", engine::ENGINES.len())
                };
                for (tab, label) in [
                    (SettingsTab::Connection, "Conexión".to_string()),
                    (SettingsTab::Engines, engines_label),
                    (SettingsTab::Export, "Exportación".to_string()),
                    (SettingsTab::Advanced, "Avanzado".to_string()),
                ] {
                    let active = *m.tab == tab;
                    let bg = if active {
                        pal.surface_alt
                    } else {
                        Color32::TRANSPARENT
                    };
                    let fg = if active { pal.text } else { pal.muted };
                    let stroke = if active {
                        Stroke::new(1.0, pal.border)
                    } else {
                        Stroke::NONE
                    };
                    let btn = egui::Button::new(
                        egui::RichText::new(label).size(12.5).strong().color(fg),
                    )
                    .fill(bg)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(sidebar_w - 24.0, 32.0));
                    if sb_ui
                        .add(btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        *m.tab = tab;
                    }
                    sb_ui.add_space(2.0);
                }

                // Contenido principal de la pestaña seleccionada.
                let mut ct_ui = ui.new_child(
                    egui::UiBuilder::new().max_rect(content_rect.shrink2(Vec2::new(22.0, 18.0))),
                );
                ct_ui.horizontal(|ui| {
                    let title = match *m.tab {
                        SettingsTab::Connection => "Conexión IA",
                        SettingsTab::Engines => "Motores y comportamiento",
                        SettingsTab::Export => "Formatos de exportación",
                        SettingsTab::Advanced => "Opciones avanzadas",
                    };
                    ui.label(
                        egui::RichText::new(title)
                            .size(15.0)
                            .strong()
                            .color(pal.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_button(
                            ui,
                            Icon::Close,
                            26.0,
                            pal.muted,
                            pal.surface_alt,
                            "Cerrar sin guardar (Esc)",
                        )
                        .clicked()
                        {
                            out.close = true;
                        }
                        if *m.tab == SettingsTab::Engines
                            && icon_button(
                                ui,
                                Icon::Refresh,
                                26.0,
                                pal.muted,
                                pal.surface_alt,
                                "Comprobar motores",
                            )
                            .clicked()
                            && !m.probe_busy
                        {
                            out.probe_requested = true;
                        }
                    });
                });
                ct_ui.add_space(10.0);

                egui::ScrollArea::vertical()
                    .id_salt(("settings_tab_scroll", *m.tab as u8))
                    .show(&mut ct_ui, |ui| {
                        let w = ui.available_width();
                        match *m.tab {
                            SettingsTab::Connection => {
                                let field_w = (w - 4.0).max(160.0);
                                section_label(ui, pal, "Servidor OpenAI-compatible");
                                ui.add_space(4.0);
                                ui.label(egui::RichText::new("Endpoint").size(12.0).color(pal.muted));
                                ui.add_sized(
                                    [field_w, 30.0],
                                    egui::TextEdit::singleline(&mut m.draft.endpoint),
                                );
                                ui.add_space(8.0);
                                ui.label(egui::RichText::new("Modelo").size(12.0).color(pal.muted));
                                ui.add_sized(
                                    [field_w, 30.0],
                                    egui::TextEdit::singleline(&mut m.draft.model),
                                );
                                ui.add_space(8.0);
                                ui.label(
                                    egui::RichText::new("API key (opcional)")
                                        .size(12.0)
                                        .color(pal.muted),
                                );
                                ui.add_sized(
                                    [field_w, 30.0],
                                    egui::TextEdit::singleline(&mut m.draft.api_key).password(true),
                                );
                                if m.draft.is_insecure_remote_endpoint() {
                                    ui.add_space(6.0);
                                    ui.colored_label(
                                        pal.warn,
                                        "Aviso: HTTP sin cifrar fuera de localhost",
                                    );
                                }

                                ui.add_space(16.0);
                                section_label(ui, pal, "Generación");
                                ui.add_space(6.0);
                                egui::Grid::new("conn_gen_grid")
                                    .num_columns(2)
                                    .spacing([16.0, 10.0])
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new("Temperatura")
                                                .size(12.5)
                                                .color(pal.muted),
                                        );
                                        ui.add(egui::Slider::new(
                                            &mut m.draft.temperature,
                                            0.0..=2.0,
                                        ));
                                        ui.end_row();
                                        ui.label(
                                            egui::RichText::new("Reasoning")
                                                .size(12.5)
                                                .color(pal.muted),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            for (val, label) in [
                                                ("auto", "Auto"),
                                                ("none", "No"),
                                                ("low", "Bajo"),
                                                ("high", "Alto"),
                                                ("xhigh", "Máx"),
                                            ] {
                                                let active = m.draft.reasoning_effort == val;
                                                let fill = if active {
                                                    pal.accent
                                                } else {
                                                    pal.surface_alt
                                                };
                                                let fg = if active {
                                                    pal.accent_text
                                                } else {
                                                    pal.muted
                                                };
                                                let b = egui::Button::new(
                                                    egui::RichText::new(label)
                                                        .size(11.5)
                                                        .strong()
                                                        .color(fg),
                                                )
                                                .fill(fill)
                                                .corner_radius(CornerRadius::same(255))
                                                .min_size(Vec2::new(44.0, 24.0));
                                                if ui
                                                    .add(b)
                                                    .on_hover_cursor(
                                                        egui::CursorIcon::PointingHand,
                                                    )
                                                    .clicked()
                                                {
                                                    m.draft.reasoning_effort = val.into();
                                                }
                                            }
                                        });
                                        ui.end_row();
                                    });
                            }
                            SettingsTab::Engines => {
                                egui::Frame::new()
                                    .fill(pal.surface_alt)
                                    .stroke(Stroke::new(1.0, pal.border))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(egui::Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new("Nivel de detalle")
                                                    .size(12.0)
                                                    .color(pal.muted),
                                            );
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            for (val, label) in [
                                                ("draft", "Rápido"),
                                                ("standard", "Estándar"),
                                                ("hero", "Alto"),
                                            ] {
                                                let active = m.draft.detail_level == val;
                                                let fill = if active {
                                                    pal.accent
                                                } else {
                                                    pal.surface
                                                };
                                                let fg = if active {
                                                    pal.accent_text
                                                } else {
                                                    pal.muted
                                                };
                                                let b = egui::Button::new(
                                                    egui::RichText::new(label)
                                                        .size(11.5)
                                                        .strong()
                                                        .color(fg),
                                                )
                                                .fill(fill)
                                                .stroke(if active {
                                                    Stroke::NONE
                                                } else {
                                                    Stroke::new(1.0, pal.border)
                                                })
                                                .corner_radius(CornerRadius::same(255))
                                                .min_size(Vec2::new(62.0, 24.0));
                                                if ui
                                                    .add(b)
                                                    .on_hover_cursor(
                                                        egui::CursorIcon::PointingHand,
                                                    )
                                                    .clicked()
                                                {
                                                    m.draft.detail_level = val.into();
                                                }
                                            }
                                        });
                                        ui.add_space(6.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.checkbox(
                                                &mut m.draft.auto_repair,
                                                "Auto-reparar errores (máx. 2)",
                                            );
                                            ui.checkbox(
                                                &mut m.draft.auto_vision_review,
                                                "Revisión visual (Vision)",
                                            );
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            ui.checkbox(
                                                &mut m.draft.include_stdlib_spec,
                                                "Incluir stdlib mecánica (Sculta)",
                                            );
                                            ui.checkbox(
                                                &mut m.draft.allow_python_exec,
                                                "Auto-ejecutar Python",
                                            );
                                        });
                                        ui.add_space(6.0);
                                        ui.add_sized(
                                            [(w - 28.0).max(160.0), 26.0],
                                            egui::TextEdit::singleline(&mut m.draft.python_path)
                                                .hint_text(
                                                    "Python / venv compartido (vacío = automático)",
                                                ),
                                        );
                                    });

                                ui.add_space(12.0);
                                section_label(ui, pal, "Instalación y rutas");
                                ui.add_space(6.0);

                                let mut ordered: Vec<&engine::EngineSpec> =
                                    engine::ENGINES.iter().collect();
                                ordered.sort_by_key(|s| {
                                    if m.engine_status.get(s.id).is_some_and(Result::is_ok) {
                                        0u8
                                    } else {
                                        1u8
                                    }
                                });
                                for spec in ordered {
                                    let status = m.engine_status.get(spec.id);
                                    let is_ready = status.is_some_and(Result::is_ok);
                                    let managed =
                                        m.engine_managed.get(spec.id).copied().unwrap_or(false);
                                    let has_spec = m.engine_specs.contains_key(spec.id);
                                    let is_running = m.running_engine_id == Some(spec.id);
                                    let op_enabled = !m.updating && !is_running;
                                    let busy_tip = if is_running {
                                        "Detén la ejecución antes de modificar este motor"
                                    } else if m.updating {
                                        "Hay otra operación de motor en curso"
                                    } else {
                                        ""
                                    };
                                    let dot_color = match status {
                                        Some(Ok(_)) => pal.ok,
                                        Some(Err(_)) => pal.danger,
                                        None => pal.muted,
                                    };
                                    egui::Frame::new()
                                        .fill(pal.surface_alt)
                                        .stroke(Stroke::new(1.0, pal.border))
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(egui::Margin::symmetric(12, 8))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let (drect, dresp) = ui.allocate_exact_size(
                                                    Vec2::splat(10.0),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter()
                                                    .circle_filled(drect.center(), 3.5, dot_color);
                                                match status {
                                                    Some(Err(reason)) => {
                                                        dresp.on_hover_text(reason);
                                                    }
                                                    Some(Ok(path)) => {
                                                        dresp.on_hover_text(path);
                                                    }
                                                    None => {}
                                                }
                                                ui.label(
                                                    egui::RichText::new(spec.display_name)
                                                        .size(13.0)
                                                        .strong(),
                                                );
                                                ui.label(
                                                    egui::RichText::new(spec.license)
                                                        .size(11.0)
                                                        .color(pal.muted),
                                                );
                                                if has_spec {
                                                    ui.label(
                                                        egui::RichText::new("spec")
                                                            .size(10.5)
                                                            .color(pal.ok),
                                                    );
                                                }
                                                if is_running {
                                                    ui.label(
                                                        egui::RichText::new("en uso")
                                                            .size(10.5)
                                                            .color(pal.warn),
                                                    );
                                                }
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        if is_ready {
                                                            if managed {
                                                                let r = ui.add_enabled(
                                                                    op_enabled,
                                                                    egui::Button::new(
                                                                        egui::RichText::new(
                                                                            "Desinstalar",
                                                                        )
                                                                        .size(11.0)
                                                                        .color(pal.danger),
                                                                    )
                                                                    .fill(Color32::TRANSPARENT),
                                                                );
                                                                let r = if !busy_tip.is_empty() {
                                                                    r.on_disabled_hover_text(
                                                                        busy_tip,
                                                                    )
                                                                } else {
                                                                    r.on_hover_cursor(
                                                                        egui::CursorIcon::PointingHand,
                                                                    )
                                                                };
                                                                if r.clicked() {
                                                                    out.engine_op = Some((
                                                                        spec.id,
                                                                        EngineOp::Uninstall,
                                                                    ));
                                                                }
                                                            }
                                                            let r = ui.add_enabled(
                                                                op_enabled,
                                                                egui::Button::new(
                                                                    egui::RichText::new(
                                                                        "Actualizar",
                                                                    )
                                                                    .size(11.0),
                                                                )
                                                                .fill(pal.surface)
                                                                .stroke(Stroke::new(
                                                                    1.0, pal.border,
                                                                ))
                                                                .corner_radius(CornerRadius::same(
                                                                    255,
                                                                )),
                                                            );
                                                            let r = if !busy_tip.is_empty() {
                                                                r.on_disabled_hover_text(busy_tip)
                                                            } else {
                                                                r.on_hover_cursor(
                                                                    egui::CursorIcon::PointingHand,
                                                                )
                                                            };
                                                            if r.clicked() {
                                                                out.engine_op = Some((
                                                                    spec.id,
                                                                    EngineOp::Update,
                                                                ));
                                                            }
                                                        } else {
                                                            let r = ui.add_enabled(
                                                                op_enabled,
                                                                egui::Button::new(
                                                                    egui::RichText::new("Instalar")
                                                                        .size(11.0)
                                                                        .strong()
                                                                        .color(pal.accent_text),
                                                                )
                                                                .fill(pal.accent)
                                                                .corner_radius(CornerRadius::same(
                                                                    255,
                                                                ))
                                                                .min_size(Vec2::new(66.0, 22.0)),
                                                            );
                                                            let r = if !busy_tip.is_empty() {
                                                                r.on_disabled_hover_text(busy_tip)
                                                            } else {
                                                                r.on_hover_cursor(
                                                                    egui::CursorIcon::PointingHand,
                                                                )
                                                            };
                                                            if r.clicked() {
                                                                out.engine_op = Some((
                                                                    spec.id,
                                                                    EngineOp::Install,
                                                                ));
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                            let path_field = m.draft.engine_path_mut(spec.id);
                                            ui.add_sized(
                                                [(w - 28.0).max(160.0), 25.0],
                                                egui::TextEdit::singleline(path_field)
                                                    .hint_text(spec.install_hint),
                                            );
                                        });
                                    ui.add_space(6.0);
                                }
                            }
                            SettingsTab::Export => {
                                section_label(ui, pal, "Selecciona los formatos al exportar");
                                ui.add_space(8.0);
                                for (fmt, desc) in [
                                    (
                                        "glb",
                                        "glTF 2.0 binario — recomendado para web y visores 3D",
                                    ),
                                    ("stl", "Malla triangulada — estándar para impresión 3D"),
                                    ("obj", "Geometría universal (+ .mtl en escenas nativas)"),
                                    ("3mf", "Formato moderno de impresión 3D (vía Bob/Sculta)"),
                                    ("step", "Intercambio CAD de caras planas (vía Bob)"),
                                ] {
                                    let active = m.draft.export_formats.iter().any(|x| x == fmt);
                                    let card_stroke = if active {
                                        Stroke::new(1.2, pal.accent)
                                    } else {
                                        Stroke::new(1.0, pal.border)
                                    };
                                    let resp = egui::Frame::new()
                                        .fill(if active {
                                            pal.accent.linear_multiply(0.12)
                                        } else {
                                            pal.surface_alt
                                        })
                                        .stroke(card_stroke)
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(egui::Margin::symmetric(12, 9))
                                        .show(ui, |ui| {
                                            ui.set_min_width(w - 28.0);
                                            ui.horizontal(|ui| {
                                                let (crect, _) = ui.allocate_exact_size(
                                                    Vec2::splat(16.0),
                                                    egui::Sense::hover(),
                                                );
                                                let box_fill = if active {
                                                    pal.accent
                                                } else {
                                                    pal.surface
                                                };
                                                let box_stroke = if active {
                                                    Stroke::NONE
                                                } else {
                                                    Stroke::new(1.0, pal.border)
                                                };
                                                ui.painter().rect_filled(
                                                    crect,
                                                    CornerRadius::same(4),
                                                    box_fill,
                                                );
                                                ui.painter().rect_stroke(
                                                    crect,
                                                    CornerRadius::same(4),
                                                    box_stroke,
                                                    egui::StrokeKind::Inside,
                                                );
                                                if active {
                                                    draw_icon(
                                                        ui.painter(),
                                                        crect.center(),
                                                        11.0,
                                                        pal.accent_text,
                                                        Icon::Check,
                                                    );
                                                }
                                                ui.label(
                                                    egui::RichText::new(fmt.to_uppercase())
                                                        .size(12.5)
                                                        .strong()
                                                        .color(if active {
                                                            pal.text
                                                        } else {
                                                            pal.muted
                                                        }),
                                                );
                                                ui.label(
                                                    egui::RichText::new(desc)
                                                        .size(12.0)
                                                        .color(pal.muted),
                                                );
                                            });
                                        })
                                        .response
                                        .interact(egui::Sense::click())
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if resp.clicked() {
                                        toggle_export_format(m.draft, fmt, !active);
                                    }
                                    ui.add_space(6.0);
                                }
                            }
                            SettingsTab::Advanced => {
                                section_label(ui, pal, "Instrucciones extra (opcional)");
                                ui.add_space(6.0);
                                ui.add_sized(
                                    [(w - 4.0).max(160.0), 150.0],
                                    egui::TextEdit::multiline(&mut m.draft.extra_instructions)
                                        .desired_rows(6)
                                        .hint_text(
                                            "Ej.: prioriza piezas para impresión 3D, usa milímetros y paredes mínimas de 2 mm…",
                                        ),
                                );
                                ui.add_space(8.0);
                                ui.label(
                                    egui::RichText::new(
                                        "El prompt base del sistema y las especificaciones reales de los motores instalados (bob spec, sculta spec y stdlib) se gestionan automáticamente en código.",
                                    )
                                    .size(12.0)
                                    .color(pal.muted),
                                );
                            }
                        }
                    });

                // Footer fijo: estado truncado con tooltip a la izquierda, botones protegidos a la derecha.
                let ft_inner = footer_rect.shrink2(Vec2::new(18.0, 10.0));
                let actions_w = 216.0;
                let status_rect = Rect::from_min_size(
                    ft_inner.min,
                    Vec2::new(
                        (ft_inner.width() - actions_w - 12.0).max(80.0),
                        ft_inner.height(),
                    ),
                );
                let actions_rect = Rect::from_min_size(
                    Pos2::new(ft_inner.right() - actions_w, ft_inner.top()),
                    Vec2::new(actions_w, ft_inner.height()),
                );

                let mut st_ui = ui.new_child(egui::UiBuilder::new().max_rect(status_rect));
                st_ui.set_clip_rect(status_rect);
                if !m.status.is_empty() {
                    let dot = match m.status_tone {
                        StatusTone::Ok => pal.ok,
                        StatusTone::Error => pal.danger,
                        StatusTone::Info => pal.accent,
                    };
                    st_ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (drect, _) =
                            ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter().circle_filled(drect.center(), 3.2, dot);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(m.status).size(11.5).color(
                                    if m.status_tone == StatusTone::Error {
                                        pal.error_text
                                    } else {
                                        pal.muted
                                    },
                                ),
                            )
                            .truncate(),
                        )
                        .on_hover_text(m.status);
                    });
                }

                let mut ac_ui = ui.new_child(egui::UiBuilder::new().max_rect(actions_rect));
                ac_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_btn = egui::Button::new(
                        egui::RichText::new("Guardar cambios")
                            .size(12.5)
                            .strong()
                            .color(pal.accent_text),
                    )
                    .fill(pal.accent)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(126.0, 32.0));
                    if ui
                        .add(save_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        out.save = true;
                    }
                    let cancel_btn = egui::Button::new(
                        egui::RichText::new("Cerrar").size(12.5).color(pal.text),
                    )
                    .fill(pal.surface_alt)
                    .stroke(Stroke::new(1.0, pal.border))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(74.0, 32.0));
                    if ui
                        .add(cancel_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        out.close = true;
                    }
                });
            });
        });

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_export_format_adds_and_removes_cleanly() {
        let mut s = Settings {
            export_formats: vec!["glb".into()],
            ..Default::default()
        };
        toggle_export_format(&mut s, "stl", true);
        assert_eq!(s.export_formats, vec!["glb", "stl"]);
        toggle_export_format(&mut s, "glb", false);
        assert_eq!(s.export_formats, vec!["stl"]);
        // No duplica si se activa dos veces.
        toggle_export_format(&mut s, "stl", true);
        assert_eq!(s.export_formats, vec!["stl"]);
    }
}
