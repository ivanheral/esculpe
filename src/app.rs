//! UI principal: visor GLB 1:1 a la izquierda, chat a la derecha,
//! engranaje de ajustes arriba y catálogo de modelos guardados.

use eframe::CreationContext;
use egui_model_viewer::ModelViewer;

use crate::chat::{self, ChatState};
use crate::exporter;
use crate::generator;
use crate::mesh::Scene;
use crate::settings::Settings;

pub struct EsculpeApp {
    viewer: ModelViewer,
    scene: Scene,
    chat: ChatState,
    settings: Settings,
    show_settings: bool,
    status: String,
}

impl EsculpeApp {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        let settings = Settings::load();
        let viewer_bg = if settings.theme == "light" {
            egui::Color32::from_rgb(241, 241, 244)
        } else {
            egui::Color32::from_rgb(28, 31, 36)
        };
        let app = Self {
            viewer: ModelViewer::new_optional(cc.wgpu_render_state.as_ref())
                .with_background_color(viewer_bg),
            scene: Scene::default(),
            chat: ChatState::default(),
            settings,
            show_settings: false,
            status: String::new(),
        };
        app.apply_theme(cc.egui_ctx.clone());
        app
    }

    /// Aplica el tema a egui (redondeado y moderno).
    fn apply_theme(&self, ctx: egui::Context) {
        let mut visuals = if self.settings.theme == "light" {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        let accent = egui::Color32::from_rgb(47, 111, 222);
        visuals.window_corner_radius = egui::CornerRadius::same(12);
        visuals.menu_corner_radius = egui::CornerRadius::same(10);
        visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(8);
        visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(8);
        visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(8);
        visuals.widgets.active.corner_radius = egui::CornerRadius::same(8);
        visuals.selection.bg_fill = accent;
        ctx.set_visuals(visuals);
    }

    /// Color de fondo del visor: modo oscuro del visor (independiente del tema).
    fn viewer_bg(&self) -> egui::Color32 {
        if self.settings.viewer_bg_dark {
            egui::Color32::from_rgb(28, 31, 36)
        } else if self.settings.theme == "light" {
            egui::Color32::from_rgb(241, 241, 244)
        } else {
            egui::Color32::from_rgb(28, 31, 36)
        }
    }

    /// Reconstruye el GLB de la escena y lo carga en el visor.
    fn refresh_viewer(&mut self) {
        if self.scene.is_empty() {
            self.viewer.clear();
            return;
        }
        let glb = exporter::to_glb(&self.scene);
        self.viewer.load_bytes(glb);
    }

    /// Procesa la última respuesta de la IA: acciones nativas o script sculta.
    fn process_ai_reply(&mut self) {
        let Some(last) = self.chat.messages.last() else { return };
        if last.role != chat::Role::Assistant {
            return;
        }
        let text = last.plain();
        let reply = match generator::parse_reply(&text) {
            Ok(r) => r,
            Err(_) => return, // conversación normal, sin modelo
        };
        match reply {
            generator::Reply::Actions(actions) => match generator::apply(&mut self.scene, &actions) {
                Ok(n) => {
                    self.refresh_viewer();
                    self.status = format!("Escena actualizada: {n} primitiva(s).");
                }
                Err(e) => self.status = format!("Error al aplicar acciones: {e}"),
            },
            generator::Reply::Engine(engine, script) => {
                match crate::engine::run_script(&engine, &script) {
                    Ok((glb, summary)) => {
                        self.viewer.load_bytes(glb);
                        let first = summary.lines().next().unwrap_or("ok").to_string();
                        self.status = format!("{engine}: {first}");
                    }
                    Err(e) => self.status = e,
                }
            }
        }
    }

    /// Panel de ajustes inline (dentro de la ventana, sin popup).
    fn settings_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let accent = egui::Color32::from_rgb(47, 111, 222);
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(2.0);
            ui.colored_label(egui::Color32::GRAY, "IA local");
            ui.add_space(2.0);
            egui::Grid::new("settings-ia")
                .spacing([10.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Endpoint");
                    ui.add_sized([280.0, 0.0], egui::TextEdit::singleline(&mut self.settings.endpoint));
                    ui.end_row();
                    ui.label("Modelo");
                    ui.add_sized([280.0, 0.0], egui::TextEdit::singleline(&mut self.settings.model));
                    ui.end_row();
                    ui.label("API key");
                    ui.add_sized([280.0, 0.0], egui::TextEdit::singleline(&mut self.settings.api_key));
                    ui.end_row();
                    ui.label("Temperatura");
                    ui.add(egui::Slider::new(&mut self.settings.temperature, 0.0..=2.0).show_value(true));
                    ui.end_row();
                });

            ui.add_space(10.0);
            ui.colored_label(egui::Color32::GRAY, "Modelado");
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label("Motor preferido");
                egui::ComboBox::from_id_salt("engine_pref")
                    .selected_text(match self.settings.engine_pref.as_str() {
                        "bob" => "Bob",
                        "sculta" => "Sculta",
                        _ => "Auto",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.settings.engine_pref, "auto".into(), "Auto");
                        ui.selectable_value(&mut self.settings.engine_pref, "bob".into(), "Bob");
                        ui.selectable_value(&mut self.settings.engine_pref, "sculta".into(), "Sculta");
                    });
            });
            ui.add_space(4.0);
            for (label, engine, path_field) in [
                ("Bob", "bob", &mut self.settings.bob_path),
                ("Sculta", "sculta", &mut self.settings.sculta_path),
            ] {
                ui.horizontal(|ui| {
                    ui.label(label);
                    let found = crate::engine::find_binary(engine, path_field).is_some();
                    ui.colored_label(
                        if found { egui::Color32::from_rgb(120, 200, 120) } else { egui::Color32::from_rgb(220, 120, 120) },
                        if found { "detectado" } else { "no encontrado" },
                    );
                    if ui.small_button("⟳ actualizar").clicked() {
                        match crate::engine::update(engine) {
                            Ok(msg) => self.status = msg,
                            Err(e) => self.status = format!("{engine}: {e}"),
                        }
                    }
                });
                ui.add_sized(
                    [380.0, 0.0],
                    egui::TextEdit::singleline(path_field)
                        .hint_text(format!("ruta del binario {engine} (vacío = automático)")),
                );
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Tema");
                egui::ComboBox::from_id_salt("theme")
                    .selected_text(self.settings.theme.clone())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.settings.theme, "dark".into(), "dark");
                        ui.selectable_value(&mut self.settings.theme, "light".into(), "light");
                    });
            });

            ui.add_space(10.0);
            ui.colored_label(egui::Color32::GRAY, "Prompt de sistema");
            let mut prompt = self.settings.system_prompt.clone();
            ui.add(egui::TextEdit::multiline(&mut prompt).desired_rows(4));
            if prompt != self.settings.system_prompt {
                self.settings.system_prompt = prompt;
            }

            ui.add_space(10.0);
            if ui.add(egui::Button::new(egui::RichText::new("Guardar").color(accent))).clicked() {
                match self.settings.save() {
                    Ok(()) => {
                        self.status = "Ajustes guardados.".into();
                        self.apply_theme(ctx);
                        self.viewer.set_background_color(self.viewer_bg());
                    }
                    Err(e) => self.status = format!("Error al guardar ajustes: {e}"),
                }
            }
            ui.add_space(2.0);
        });
    }

    fn attach_image(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Imágenes", &["png", "jpg", "jpeg", "webp"])
            .pick_file()
        {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let mime = match path.extension().and_then(|e| e.to_str()) {
                        Some("jpg" | "jpeg") => "image/jpeg",
                        Some("webp") => "image/webp",
                        _ => "image/png",
                    };
                    self.chat.pending_images.push(chat::image_to_data_url(&bytes, mime));
                    self.status = format!("Imagen adjuntada: {}", path.display());
                }
                Err(e) => self.status = format!("No se pudo leer la imagen: {e}"),
            }
        }
    }

    fn chat_panel(&mut self, ui: &mut egui::Ui) {
        let light = self.settings.theme == "light";
        let accent = egui::Color32::from_rgb(47, 111, 222);
        let bubble_user = accent;
        let bubble_ai = if light {
            egui::Color32::WHITE
        } else {
            egui::Color32::from_rgb(33, 37, 44)
        };
        let ai_stroke = if light {
            egui::Stroke::new(1.0, egui::Color32::from_rgb(225, 228, 233))
        } else {
            egui::Stroke::NONE
        };

        // División explícita: historial arriba, entrada abajo.
        let area = ui.available_rect_before_wrap();
        let input_h = 96.0;
        let msgs_rect = egui::Rect::from_min_size(
            area.min,
            egui::vec2(area.width(), (area.height() - input_h).max(40.0)),
        );
        let input_rect = egui::Rect::from_min_size(
            egui::pos2(area.min.x, area.max.y - input_h),
            egui::vec2(area.width(), input_h),
        );

        // Historial: burbujas redondeadas, usuario a la derecha.
        let mut msgs_ui = ui.new_child(egui::UiBuilder::new().max_rect(msgs_rect));
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .show(&mut msgs_ui, |ui| {
                let screen = ui.available_width();
                for m in &self.chat.messages {
                    let is_user = m.role == chat::Role::User;
                    let (bg, align) = if is_user {
                        (bubble_user, egui::Align::RIGHT)
                    } else {
                        (bubble_ai, egui::Align::LEFT)
                    };
                    let text = m.plain();
                    let mut frame = egui::Frame::group(ui.style())
                        .fill(bg)
                        .corner_radius(egui::CornerRadius::same(14))
                        .inner_margin(egui::Margin::same(10));
                    frame.stroke = if is_user { egui::Stroke::NONE } else { ai_stroke };
                    let width = (screen * 0.82).max(160.0);
                    ui.with_layout(egui::Layout::top_down(align), |ui| {
                        frame.show(ui, |ui| {
                            ui.set_max_width(width);
                            let text_color = if is_user {
                                egui::Color32::WHITE
                            } else {
                                ui.visuals().text_color()
                            };
                            ui.label(egui::RichText::new(&text).size(13.5).color(text_color));
                        });
                        ui.add_space(6.0);
                    });
                }
            });

        // Zona de entrada.
        let mut input_ui = ui.new_child(egui::UiBuilder::new().max_rect(input_rect));
        if !self.chat.pending_images.is_empty() {
            let mut remove: Option<usize> = None;
            input_ui.horizontal_wrapped(|ui| {
                for (i, _) in self.chat.pending_images.iter().enumerate() {
                    let frame = egui::Frame::group(ui.style())
                        .fill(egui::Color32::from_rgb(45, 50, 60))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(8, 4));
                    frame.show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(format!("imagen {}", i + 1)).size(12.0));
                            if ui.small_button("✕").clicked() {
                                remove = Some(i);
                            }
                        });
                    });
                }
            });
            if let Some(i) = remove {
                self.chat.pending_images.remove(i);
            }
            input_ui.add_space(4.0);
        }
        // Textarea a todo el ancho; botones debajo.
        let text_response = input_ui.add_sized(
            egui::vec2(input_ui.available_width().max(120.0), 52.0),
            egui::TextEdit::multiline(&mut self.chat.input),
        );
        let enter_pressed = text_response.lost_focus()
            && input_ui.input(|i| i.key_pressed(egui::Key::Enter));
        input_ui.horizontal(|ui| {
            let send_btn = egui::Button::new(
                egui::RichText::new("✈  enviar").color(egui::Color32::WHITE).strong(),
            )
            .fill(accent)
            .min_size(egui::vec2(96.0, 28.0));
            if ui.add(send_btn).clicked() && !self.chat.busy {
                chat::send(&mut self.chat, &self.settings);
            }
            if ui.small_button("📎 imagen").clicked() {
                self.attach_image();
            }
            if ui.small_button("🗑 escena").clicked() {
                self.scene.clear();
                self.refresh_viewer();
                self.status = "Escena vaciada.".into();
            }
            if self.chat.busy {
                ui.colored_label(egui::Color32::GRAY, "escribiendo…");
            }
        });
        if enter_pressed && !self.chat.busy {
            chat::send(&mut self.chat, &self.settings);
        }
    }

}

impl eframe::App for EsculpeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Forzar ventana 16:9: si el usuario estira, corregir la altura.
        if let Some(rect) = ui.ctx().input(|i| i.viewport().inner_rect) {
            let size = rect.size();
            let target_h = size.x * 9.0 / 16.0;
            if (size.y - target_h).abs() > size.y * 0.01 {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(size.x, target_h)));
            }
        }

        if chat::poll_pending(&mut self.chat) {
            self.process_ai_reply();
        }
        // Mantener frames hasta que la IA responda y el visor termine de cargar.
        if self.chat.busy || self.viewer.is_loading() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        }

// Drop: imágenes van al chat como adjunto; el resto al visor.
        let dropped = ui.ctx().input(|i| i.raw.dropped_files.clone());
        if let Some(file) = dropped.first() {
            let ext = file
                .path
                .as_ref()
                .and_then(|p| p.extension().and_then(|e| e.to_str()))
                .or_else(|| file.name.rsplit('.').next())
                .map(str::to_lowercase);
            let is_image = matches!(ext.as_deref(), Some("png" | "jpg" | "jpeg" | "webp"));
            if is_image {
                let mime = match ext.as_deref() {
                    Some("jpg" | "jpeg") => "image/jpeg",
                    Some("webp") => "image/webp",
                    _ => "image/png",
                };
                let bytes: Option<Vec<u8>> = match (&file.bytes, &file.path) {
                    (Some(b), _) => Some(b.to_vec()),
                    (None, Some(p)) => std::fs::read(p).ok(),
                    _ => None,
                };
                match bytes {
                    Some(b) => {
                        self.chat.pending_images.push(chat::image_to_data_url(&b, mime));
                        self.status = "Imagen adjuntada al chat (arrastra y suelta).".into();
                    }
                    None => self.status = "No se pudo leer la imagen soltada.".into(),
                }
            } else if let Some(bytes) = &file.bytes {
                self.viewer.load_bytes(bytes.to_vec());
                self.status = format!("Cargado {} en el visor.", file.name.clone());
            } else if let Some(path) = &file.path {
                self.viewer.load_file(path);
                self.status = format!("Cargado {} en el visor.", path.display());
            }
        }

        // Visor 3D cuadrado (altura completa) + chat ocupando todo el resto.
        let mut gear_clicked = false;
        let mut viewer_dark_clicked = false;
        egui::CentralPanel::default().show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            let sep = 8.0;
            let side = area.height();
            let viewer_rect = egui::Rect::from_min_size(area.min, egui::vec2(side, side));
            let chat_rect = egui::Rect::from_min_size(
                egui::pos2(area.min.x + side + sep, area.min.y),
                egui::vec2((area.max.x - area.min.x - side - sep).max(80.0), area.height()),
            );
            let light = self.settings.theme == "light";

            self.viewer.set_size(Some(egui::vec2(side, side)));
            let mut viewer_ui = ui.new_child(egui::UiBuilder::new().max_rect(viewer_rect));
            if self.show_settings {
                // Ajustes inline en el área del visor (sin popup).
                let frame = egui::Frame::group(ui.style())
                    .fill(if light {
                        egui::Color32::WHITE
                    } else {
                        egui::Color32::from_rgb(30, 33, 38)
                    })
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(12));
                frame.show(&mut viewer_ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Ajustes");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("✕ cerrar").clicked() {
                                gear_clicked = true;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    self.settings_panel(ui);
                });
            } else {
                self.viewer.show(&mut viewer_ui);
                // Borde sutil redondeado, igual que el textarea del chat.
                let border = if light {
                    egui::Color32::from_gray(208)
                } else {
                    egui::Color32::from_gray(72)
                };
                ui.painter().rect_stroke(
                    viewer_rect.shrink(0.5),
                    egui::CornerRadius::same(8),
                    egui::Stroke::new(1.0, border),
                    egui::StrokeKind::Middle,
                );
            }

            let mut chat_ui = ui.new_child(egui::UiBuilder::new().max_rect(chat_rect));
            self.chat_panel(&mut chat_ui);

            // Controles flotantes arriba a la izquierda del visor: engranaje + fondo oscuro.
            egui::Area::new(egui::Id::new("viewer_controls"))
                .fixed_pos(viewer_rect.min + egui::vec2(10.0, 10.0))
                .show(ui.ctx(), |ui| {
                    let bg = if light {
                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 200)
                    } else {
                        egui::Color32::from_rgba_unmultiplied(30, 33, 38, 200)
                    };
                    let frame = egui::Frame::group(ui.style())
                        .fill(bg)
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(4, 2));
                    frame.show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .add(egui::Button::new(egui::RichText::new("⚙").size(15.0))
                                    .fill(egui::Color32::TRANSPARENT))
                                .clicked()
                            {
                                gear_clicked = true;
                            }
                            if ui
                                .add(egui::Button::new(egui::RichText::new(if self.settings.viewer_bg_dark { "☀" } else { "🌙" }).size(13.0))
                                    .fill(egui::Color32::TRANSPARENT))
                                .clicked()
                            {
                                viewer_dark_clicked = true;
                            }
                        });
                    });
                });

            // Toast de estado abajo a la izquierda del visor (solo si hay mensaje).
            if !self.status.is_empty() {
                let pos = viewer_rect.min + egui::vec2(12.0, (side - 40.0).max(0.0));
                egui::Area::new(egui::Id::new("status_toast"))
                    .fixed_pos(pos)
                    .show(ui.ctx(), |ui| {
                        let frame = egui::Frame::group(ui.style())
                            .fill(if light {
                                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 190)
                            } else {
                                egui::Color32::from_rgba_unmultiplied(30, 33, 38, 190)
                            })
                            .corner_radius(egui::CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(8, 4));
                        frame.show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(&self.status)
                                    .size(12.0)
                                    .color(egui::Color32::GRAY),
                            );
                        });
                    });
            }
        });
        if viewer_dark_clicked {
            self.settings.viewer_bg_dark = !self.settings.viewer_bg_dark;
            self.viewer.set_background_color(self.viewer_bg());
            let _ = self.settings.save();
        }
        if gear_clicked {
            self.show_settings = !self.show_settings;
        }

    }
}