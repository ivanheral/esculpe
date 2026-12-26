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
        let app = Self {
            viewer: ModelViewer::new_optional(cc.wgpu_render_state.as_ref())
                .with_background_color(egui::Color32::from_rgb(30, 38, 51)),
            scene: Scene::default(),
            chat: ChatState::default(),
            settings,
            show_settings: false,
            status: "Listo. Pide una primitiva en el chat o arrastra un .glb al visor.".into(),
        };
        app.apply_theme(cc.egui_ctx.clone());
        app
    }

    fn apply_theme(&self, ctx: egui::Context) {
        let visuals = if self.settings.theme == "light" {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        ctx.set_visuals(visuals);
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

    /// Procesa la última respuesta de la IA: aplica acciones y refresca.
    fn process_ai_reply(&mut self) {
        let Some(last) = self.chat.messages.last() else { return };
        if last.role != chat::Role::Assistant {
            return;
        }
        let text = last.plain();
        if let Ok(actions) = generator::parse_actions(&text) {
            match generator::apply(&mut self.scene, &actions) {
                Ok(n) => {
                    self.refresh_viewer();
                    self.status = format!("Escena actualizada: {n} primitiva(s) aplicada(s).");
                }
                Err(e) => self.status = format!("Error al aplicar acciones: {e}"),
            }
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        egui::Window::new("⚙ Ajustes")
            .open(&mut open)
            .resizable(false)
            .default_width(440.0)
            .show(ctx, |ui| {
                egui::Grid::new("settings-grid")
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Endpoint IA:");
                        ui.text_edit_singleline(&mut self.settings.endpoint);
                        ui.end_row();
                        ui.label("Modelo:");
                        ui.text_edit_singleline(&mut self.settings.model);
                        ui.end_row();
                        ui.label("API key (opcional):");
                        ui.text_edit_singleline(&mut self.settings.api_key);
                        ui.end_row();
                        ui.label("Temperatura:");
                        ui.add(egui::Slider::new(&mut self.settings.temperature, 0.0..=2.0));
                        ui.end_row();
                        ui.label("Tema:");
                        egui::ComboBox::from_id_salt("theme")
                            .selected_text(self.settings.theme.clone())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.settings.theme, "dark".into(), "dark");
                                ui.selectable_value(&mut self.settings.theme, "light".into(), "light");
                            });
                        ui.end_row();
                    });
                ui.add_space(6.0);
                ui.label("Formatos de exportación al guardar:");
                ui.horizontal(|ui| {
                    for fmt in ["glb", "stl", "obj"] {
                        let mut on = self.settings.export_formats.iter().any(|f| f == fmt);
                        if ui.checkbox(&mut on, fmt).changed() {
                            self.settings.export_formats.retain(|f| f != fmt);
                            if on {
                                self.settings.export_formats.push(fmt.into());
                            }
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label("Prompt de sistema:");
                let mut prompt = self.settings.system_prompt.clone();
                ui.add(egui::TextEdit::multiline(&mut prompt).desired_rows(4));
                if prompt != self.settings.system_prompt {
                    self.settings.system_prompt = prompt;
                }
                ui.add_space(6.0);
                if ui.button("Guardar ajustes").clicked() {
                    match self.settings.save() {
                        Ok(()) => {
                            self.status = "Ajustes guardados.".into();
                            self.apply_theme(ctx.clone());
                            self.show_settings = false;
                        }
                        Err(e) => self.status = format!("Error al guardar ajustes: {e}"),
                    }
                }
            });
        self.show_settings = open;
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
        ui.heading("Chat con la IA");
        ui.separator();
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for m in &self.chat.messages {
                    let prefix = match m.role {
                        chat::Role::User => "🧑 ",
                        chat::Role::Assistant => "🤖 ",
                        chat::Role::System => "⚙ ",
                    };
                    ui.label(egui::RichText::new(format!("{prefix}{}", m.plain())));
                    ui.add_space(4.0);
                }
            });
        ui.separator();
        if !self.chat.pending_images.is_empty() {
            ui.horizontal_wrapped(|ui| {
                let mut remove: Option<usize> = None;
                for (i, _) in self.chat.pending_images.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("imagen {}", i + 1));
                        if ui.small_button("✕").clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    self.chat.pending_images.remove(i);
                }
            });
        }
        let text_response = ui.text_edit_multiline(&mut self.chat.input);
        let enter_pressed = text_response.lost_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let send = ui.button(if self.chat.busy { "Enviando…" } else { "Enviar" }).clicked();
        ui.horizontal(|ui| {
            if ui.button("📎 Adjuntar imagen").clicked() {
                self.attach_image();
            }
            if ui.button("🗑 Limpiar escena").clicked() {
                self.scene.clear();
                self.refresh_viewer();
                self.status = "Escena vaciada.".into();
            }
        });
        if (send || enter_pressed) && !self.chat.busy {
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

        // Barra superior con engranaje.
        egui::Panel::top("top_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("esculpe");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("⚙").clicked() {
                        self.show_settings = !self.show_settings;
                    }
                    ui.label(&self.status);
                });
            });
        });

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
        egui::CentralPanel::default().show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            let sep = 8.0;
            let side = area.height();
            let viewer_rect = egui::Rect::from_min_size(area.min, egui::vec2(side, side));
            let chat_rect = egui::Rect::from_min_size(
                egui::pos2(area.min.x + side + sep, area.min.y),
                egui::vec2((area.max.x - area.min.x - side - sep).max(80.0), area.height()),
            );

            self.viewer.set_size(Some(egui::vec2(side, side)));
            let mut viewer_ui = ui.new_child(egui::UiBuilder::new().max_rect(viewer_rect));
            self.viewer.show(&mut viewer_ui);

            let mut chat_ui = ui.new_child(egui::UiBuilder::new().max_rect(chat_rect));
            self.chat_panel(&mut chat_ui);
        });

        if self.show_settings {
            self.settings_window(ui.ctx());
        }
    }
}