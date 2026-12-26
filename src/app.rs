//! UI principal minimalista de estudio: visor GLB 1:1 a la izquierda,
//! conversación y composer unificado a la derecha, y popup modal de Ajustes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use eframe::CreationContext;
use egui::{CornerRadius, Pos2, Rect, Stroke, Vec2};
use egui_model_viewer::ModelViewer;

use crate::chat::{self, ChatState};
use crate::engine;
use crate::exporter;
use crate::generator;
use crate::mesh::Scene;
use crate::settings::Settings;
use crate::ui::chat_panel::{ChatPanelContext, show_chat_panel};
use crate::ui::icons::{Icon, icon_button};
use crate::ui::settings_modal::{
    EngineOp, SettingsModalContext, SettingsTab, show_settings_modal,
};
use crate::ui::theme::{Palette, StatusTone, VIEWER_BG, apply_theme};

/// Límite máximo de tamaño para imágenes adjuntas al chat (20 MiB).
const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
/// Máximo de reintentos automáticos cuando un script externo falla.
const MAX_AUTO_REPAIRS: u8 = 2;

type EngineJobResult = (String, Result<engine::EngineRunOutput, String>);
type EngineOpResult = (String, EngineOp, Result<String, String>);
type ProbeJobResult = (
    BTreeMap<String, Result<String, String>>,
    BTreeMap<String, String>,
    BTreeMap<String, bool>,
);
type ExportJobResult = (String, StatusTone);
type ImageBatchResult = (Vec<String>, Option<String>);
type PendingImageTask = (Option<PathBuf>, Option<Vec<u8>>, &'static str);
type DropModelResult = Result<(Vec<u8>, String, Option<usize>), String>;

pub struct EsculpeApp {
    viewer: ModelViewer,
    scene: Scene,
    last_glb: Option<Vec<u8>>,
    last_tri_count: Option<usize>,
    chat: ChatState,
    settings: Settings,
    /// Borrador aislado mientras el modal de Ajustes está abierto (`None` = cerrado).
    settings_draft: Option<Settings>,
    settings_tab: SettingsTab,
    status: String,
    status_tone: StatusTone,
    /// Motor actualmente ejecutándose: `(engine_id, cancel_flag, receiver)`.
    pending_engine: Option<(String, Arc<AtomicBool>, Receiver<EngineJobResult>)>,
    pending_update: Option<(String, EngineOp, Receiver<EngineOpResult>)>,
    pending_export: Option<Receiver<ExportJobResult>>,
    pending_images: Option<Receiver<ImageBatchResult>>,
    pending_drop_model: Option<Receiver<DropModelResult>>,
    engine_status: BTreeMap<String, Result<String, String>>,
    engine_specs: BTreeMap<String, String>,
    engine_managed: BTreeMap<String, bool>,
    pending_probe: Option<Receiver<ProbeJobResult>>,
    probed_once: bool,
    repair_attempts: u8,
    vision_reviewed: bool,
}

fn image_mime_for_ext(ext: Option<&str>) -> &'static str {
    match ext {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "image/png",
    }
}

fn read_image_file_as_data_url(path: &Path) -> Result<String, String> {
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len() > MAX_IMAGE_BYTES {
            return Err("La imagen supera 20 MiB".into());
        }
    }
    let bytes = std::fs::read(path).map_err(|e| format!("No se pudo leer: {e}"))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    Ok(chat::image_to_data_url(
        &bytes,
        image_mime_for_ext(ext.as_deref()),
    ))
}

/// Resuelve los formatos de exportación respetando una extensión explícita en la ruta elegida.
fn resolve_export_targets(base_path: &Path, configured: &[String]) -> Vec<String> {
    const SUPPORTED: &[&str] = &["glb", "stl", "obj", "3mf", "step"];
    if let Some(ext) = base_path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
    {
        if SUPPORTED.contains(&ext.as_str()) {
            return vec![ext];
        }
    }
    let selected: Vec<String> = configured
        .iter()
        .map(|f| f.trim().to_ascii_lowercase())
        .filter(|f| SUPPORTED.contains(&f.as_str()))
        .collect();
    if selected.is_empty() {
        vec!["glb".into()]
    } else {
        selected
    }
}

/// Extrae el conteo de caras/triángulos desde el resumen devuelto por los motores externos.
fn parse_face_count_from_summary(summary: &str) -> Option<usize> {
    let tokens: Vec<&str> = summary.split_whitespace().collect();
    for pair in tokens.windows(2) {
        let label = pair[1].trim_matches(|c: char| !c.is_alphabetic() && c != 'á');
        if label.starts_with("cara") || label.starts_with("tri") {
            if let Ok(n) = pair[0].parse::<usize>() {
                return Some(n);
            }
        }
    }
    None
}

fn scene_tri_count(scene: &Scene) -> usize {
    scene.meshes.iter().map(|m| m.indices.len() / 3).sum()
}

fn discard_settings_draft(draft: &mut Option<Settings>) {
    *draft = None;
}

fn commit_settings_draft(target: &mut Settings, draft: &mut Option<Settings>) -> Result<(), String> {
    let Some(next) = draft.clone() else {
        return Ok(());
    };
    next.save().map_err(|e| e.to_string())?;
    *target = next;
    *draft = None;
    Ok(())
}

impl EsculpeApp {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        let settings = Settings::load();
        let chat_state = ChatState {
            messages: chat::load_history(),
            ..Default::default()
        };
        let mut app = Self {
            viewer: ModelViewer::new_optional(cc.wgpu_render_state.as_ref())
                .with_background_color(VIEWER_BG),
            scene: Scene::default(),
            last_glb: None,
            last_tri_count: None,
            chat: chat_state,
            settings,
            settings_draft: None,
            settings_tab: SettingsTab::Connection,
            status: String::new(),
            status_tone: StatusTone::Info,
            pending_engine: None,
            pending_update: None,
            pending_export: None,
            pending_images: None,
            pending_drop_model: None,
            engine_status: BTreeMap::new(),
            engine_specs: BTreeMap::new(),
            engine_managed: BTreeMap::new(),
            pending_probe: None,
            probed_once: false,
            repair_attempts: 0,
            vision_reviewed: false,
        };
        apply_theme(&cc.egui_ctx);
        app.start_engine_probe();
        app
    }

    fn set_status(&mut self, msg: impl Into<String>, tone: StatusTone) {
        self.status = msg.into();
        self.status_tone = tone;
    }

    fn persist_chat(&self) {
        let _ = chat::save_history(&self.chat.messages);
    }

    fn load_glb_into_viewer(&mut self, glb: Vec<u8>, force_auto_frame: bool) {
        self.viewer
            .set_auto_frame(force_auto_frame || !self.viewer.has_model());
        self.last_glb = Some(glb.clone());
        self.viewer.load_bytes(glb);
    }

    fn refresh_viewer(&mut self) {
        if self.scene.is_empty() {
            self.last_glb = None;
            self.last_tri_count = None;
            self.viewer.clear();
            return;
        }
        self.last_tri_count = Some(scene_tri_count(&self.scene));
        let glb = exporter::to_glb(&self.scene);
        self.load_glb_into_viewer(glb, false);
    }

    fn clear_scene(&mut self) {
        self.scene.clear();
        self.last_glb = None;
        self.last_tri_count = None;
        self.viewer.clear();
        self.set_status("Escena vaciada", StatusTone::Info);
    }

    fn running_engine_id(&self) -> Option<&str> {
        self.pending_engine.as_ref().map(|(id, _, _)| id.as_str())
    }

    fn runtime_engine_context(&self) -> String {
        let available: Vec<&str> = if self.engine_status.is_empty() {
            engine::ENGINES
                .iter()
                .filter(|s| matches!(s.id, "bob" | "sculta"))
                .filter(|s| engine::find_binary(s.id, self.settings.engine_path(s.id)).is_some())
                .map(|s| s.id)
                .collect()
        } else {
            engine::ENGINES
                .iter()
                .filter(|s| self.engine_status.get(s.id).is_some_and(Result::is_ok))
                .map(|s| s.id)
                .collect()
        };
        let filtered_specs: BTreeMap<String, String> = if self.settings.include_stdlib_spec {
            self.engine_specs.clone()
        } else {
            self.engine_specs
                .iter()
                .filter(|(k, _)| k.as_str() != "sculta:stdlib")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        chat::build_runtime_engine_context_with_detail(
            &available,
            &filtered_specs,
            &self.settings.engine_pref,
            &self.settings.detail_level,
        )
    }

    fn send_user_message(&mut self) {
        self.repair_attempts = 0;
        self.vision_reviewed = false;
        let ctx = self.runtime_engine_context();
        chat::send_with_context(&mut self.chat, &self.settings, &ctx);
        self.persist_chat();
    }

    fn retry_last_error(&mut self) {
        self.repair_attempts = 0;
        let ctx = self.runtime_engine_context();
        if chat::retry_last_error(&mut self.chat, &self.settings, &ctx) {
            self.persist_chat();
        }
    }

    fn stop_running_engine(&mut self) {
        if let Some((eng, cancel_flag, _)) = &self.pending_engine {
            cancel_flag.store(true, Ordering::Relaxed);
            self.set_status(format!("Cancelando {eng}…"), StatusTone::Info);
        }
    }

    fn poll_background_jobs(&mut self) {
        // 1. Ejecución de motor 3D.
        let engine_outcome = if let Some((_, _, rx)) = &self.pending_engine {
            match rx.try_recv() {
                Ok(res) => Some(Ok(res)),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(())),
            }
        } else {
            None
        };
        if let Some(outcome) = engine_outcome {
            let frozen_eng = self
                .pending_engine
                .take()
                .map(|(id, _, _)| id)
                .unwrap_or_default();
            match outcome {
                Ok((eng, Ok(out))) => {
                    self.scene.clear();
                    self.last_tri_count = parse_face_count_from_summary(&out.summary);
                    self.load_glb_into_viewer(out.glb, false);
                    let first = out.summary.lines().next().unwrap_or("listo");
                    self.set_status(format!("{eng} · {first}"), StatusTone::Ok);

                    if self.settings.auto_vision_review
                        && !self.vision_reviewed
                        && !self.chat.busy
                    {
                        if let Some(png) = out.preview_png {
                            self.vision_reviewed = true;
                            let warn_txt = if out.warnings.is_empty() {
                                "Sin avisos del linter.".to_string()
                            } else {
                                format!("Avisos:\n- {}", out.warnings.join("\n- "))
                            };
                            let prompt = format!(
                                "Revisa visualmente este render de `{eng}` ({summary}). {warn_txt}\n\
                                 Si ves errores de proporción, piezas flotando, cortes mal orientados o huecos, responde con el bloque ```{eng} corregido. \
                                 Si el modelo ya está bien, confírmalo brevemente SIN bloque de código.",
                                summary = out.summary
                            );
                            let data_url = chat::image_to_data_url(&png, "image/png");
                            let ctx = self.runtime_engine_context();
                            self.set_status(
                                format!("Revisando render de {eng}…"),
                                StatusTone::Info,
                            );
                            chat::send_followup(
                                &mut self.chat,
                                &self.settings,
                                &ctx,
                                prompt,
                                Some(data_url),
                            );
                            self.persist_chat();
                        }
                    }
                }
                Ok((_eng, Err(e))) => {
                    let eng = frozen_eng;
                    let cancelled = e.contains("cancelado por el usuario");
                    if !cancelled
                        && self.settings.auto_repair
                        && self.repair_attempts < MAX_AUTO_REPAIRS
                        && !self.chat.busy
                        && !engine::executes_python(&eng)
                    {
                        self.repair_attempts += 1;
                        let attempt = self.repair_attempts;
                        self.set_status(
                            format!("Auto-reparando {eng} ({attempt}/{MAX_AUTO_REPAIRS})…"),
                            StatusTone::Info,
                        );
                        let ctx = self.runtime_engine_context();
                        let fix_prompt = format!(
                            "El script de `{eng}` falló con este error:\n{e}\n\n\
                             Corrige el script respetando exactamente la referencia de `{eng}` y devuelve solo la explicación breve más un bloque ```{eng} válido."
                        );
                        chat::send_followup(
                            &mut self.chat,
                            &self.settings,
                            &ctx,
                            fix_prompt,
                            None,
                        );
                        self.persist_chat();
                    } else {
                        let tone = if cancelled {
                            StatusTone::Info
                        } else {
                            StatusTone::Error
                        };
                        self.set_status(e, tone);
                    }
                }
                Err(()) => {
                    self.set_status(
                        "El hilo del motor terminó inesperadamente",
                        StatusTone::Error,
                    );
                }
            }
        }

        // 2. Instalación / actualización / desinstalación de motores.
        if let Some((_eng, _op, rx)) = &self.pending_update {
            match rx.try_recv() {
                Ok((eng, op, result)) => {
                    self.pending_update = None;
                    match result {
                        Ok(msg) => {
                            if op == EngineOp::Uninstall && self.settings.engine_pref == eng {
                                self.settings.engine_pref = "auto".into();
                                let _ = self.settings.save();
                            }
                            self.set_status(msg, StatusTone::Ok);
                            self.start_engine_probe();
                        }
                        Err(e) => self.set_status(format!("{eng}: {e}"), StatusTone::Error),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending_update = None;
                    self.set_status(
                        "Error inesperado en la operación del motor",
                        StatusTone::Error,
                    );
                }
            }
        }

        // 3. Sondeo de motores + lectura de `spec`.
        if let Some(rx) = &self.pending_probe {
            match rx.try_recv() {
                Ok((results, specs, managed)) => {
                    self.pending_probe = None;
                    self.engine_status = results;
                    self.engine_specs = specs;
                    self.engine_managed = managed;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending_probe = None;
                }
            }
        }

        // 4. Exportación en segundo plano.
        if let Some(rx) = &self.pending_export {
            match rx.try_recv() {
                Ok((msg, tone)) => {
                    self.pending_export = None;
                    self.set_status(msg, tone);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending_export = None;
                    self.set_status("Error inesperado al exportar", StatusTone::Error);
                }
            }
        }

        // 5. Carga de imágenes en segundo plano.
        if let Some(rx) = &self.pending_images {
            match rx.try_recv() {
                Ok((urls, err)) => {
                    self.pending_images = None;
                    let added = urls.len();
                    self.chat.pending_images.extend(urls);
                    if added > 0 {
                        self.set_status(
                            format!("{added} imagen(es) adjuntada(s)"),
                            StatusTone::Info,
                        );
                    } else if let Some(e) = err {
                        self.set_status(e, StatusTone::Error);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending_images = None;
                }
            }
        }

        // 6. Lectura/conversión de STL o GLB arrastrado al visor.
        if let Some(rx) = &self.pending_drop_model {
            match rx.try_recv() {
                Ok(res) => {
                    self.pending_drop_model = None;
                    match res {
                        Ok((glb, msg, tris)) => {
                            self.scene.clear();
                            self.last_tri_count = tris;
                            self.load_glb_into_viewer(glb, true);
                            self.set_status(msg, StatusTone::Ok);
                        }
                        Err(e) => self.set_status(e, StatusTone::Error),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending_drop_model = None;
                }
            }
        }
    }

    fn start_engine_probe(&mut self) {
        if self.pending_probe.is_some() {
            return;
        }
        let shared_py = self.settings.python_path.clone();
        let overrides: Vec<(&'static str, String)> = engine::ENGINES
            .iter()
            .map(|spec| (spec.id, self.settings.engine_path(spec.id).to_string()))
            .collect();
        let (tx, rx) = mpsc::channel();
        self.pending_probe = Some(rx);
        self.probed_once = true;
        std::thread::spawn(move || {
            let mut map = BTreeMap::new();
            let mut specs = BTreeMap::new();
            let mut managed = BTreeMap::new();
            for (id, ov) in overrides {
                let (res, is_managed) = engine::probe_engine(id, &ov, &shared_py);
                if res.is_ok() && matches!(id, "bob" | "sculta") {
                    if let Some(spec_txt) = engine::fetch_spec(id, &ov) {
                        specs.insert(id.to_string(), spec_txt);
                    }
                    if id == "bob" {
                        if let Some(mats_txt) = engine::fetch_spec_topic(id, "materials", &ov) {
                            specs.insert("bob:materials".to_string(), mats_txt);
                        }
                    }
                    if id == "sculta" {
                        if let Some(patterns_txt) = engine::fetch_spec_topic(id, "patterns", &ov) {
                            specs.insert("sculta:patterns".to_string(), patterns_txt);
                        }
                        if let Some(stdlib_txt) = engine::fetch_spec_topic(id, "stdlib", &ov) {
                            specs.insert("sculta:stdlib".to_string(), stdlib_txt);
                        }
                    }
                }
                managed.insert(id.to_string(), is_managed);
                map.insert(id.to_string(), res);
            }
            let _ = tx.send((map, specs, managed));
        });
    }

    fn launch_engine_script(&mut self, eng: String, script: String) {
        if self.pending_engine.is_some() {
            self.set_status("Ya hay un motor ejecutándose", StatusTone::Info);
            return;
        }
        let override_path = self.settings.engine_path(&eng).to_string();
        let shared_py = self.settings.python_path.clone();
        let want_preview = self.settings.auto_vision_review
            && !self.vision_reviewed
            && matches!(eng.as_str(), "bob" | "sculta");
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel_flag);
        let (tx, rx) = mpsc::channel();
        self.pending_engine = Some((eng.clone(), cancel_flag, rx));
        self.set_status(format!("Modelando con {eng}…"), StatusTone::Info);
        std::thread::spawn(move || {
            let res = engine::run_script_cancellable(
                &eng,
                &script,
                &override_path,
                &shared_py,
                want_preview,
                Some(cancel_worker),
            );
            let _ = tx.send((eng, res));
        });
    }

    fn process_ai_reply(&mut self) {
        let Some(last) = self.chat.messages.last() else {
            return;
        };
        if last.role != chat::Role::Assistant || last.is_error {
            return;
        }
        let text = last.plain();
        self.persist_chat();
        let reply = match generator::parse_reply_with_pref(&text, &self.settings.engine_pref) {
            Ok(r) => r,
            Err(_) => return,
        };
        match reply {
            generator::Reply::Actions(actions) => match generator::apply(&mut self.scene, &actions) {
                Ok(n) => {
                    self.refresh_viewer();
                    self.set_status(format!("Escena · {n} primitiva(s)"), StatusTone::Ok);
                }
                Err(e) => self.set_status(format!("Error: {e}"), StatusTone::Error),
            },
            generator::Reply::Engine(eng, script) => {
                if engine::executes_python(&eng) && !self.settings.allow_python_exec {
                    self.set_status(
                        format!("Script {eng} listo · pulsa Ejecutar tras revisarlo"),
                        StatusTone::Info,
                    );
                    return;
                }
                self.launch_engine_script(eng, script);
            }
        }
    }

    fn start_engine_op(&mut self, eng: &str, op: EngineOp) {
        if self.pending_update.is_some() {
            return;
        }
        if self.running_engine_id() == Some(eng) {
            self.set_status(
                format!("Detén la ejecución de {eng} antes de modificarlo"),
                StatusTone::Info,
            );
            return;
        }
        let engine_name = eng.to_string();
        let verb = match op {
            EngineOp::Install => "Instalando",
            EngineOp::Update => "Actualizando",
            EngineOp::Uninstall => "Desinstalando",
        };
        let (tx, rx) = mpsc::channel();
        self.pending_update = Some((engine_name.clone(), op, rx));
        self.set_status(format!("{verb} {engine_name}…"), StatusTone::Info);
        std::thread::spawn(move || {
            let res = match op {
                EngineOp::Install | EngineOp::Update => engine::install(&engine_name),
                EngineOp::Uninstall => engine::uninstall(&engine_name),
            };
            let _ = tx.send((engine_name, op, res));
        });
    }

    fn save_script_dialog(&mut self, tag: &str, code: &str) {
        let ext = engine::script_extension(tag);
        let default_name = format!("modelo.{ext}");
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .save_file()
        else {
            return;
        };
        match std::fs::write(&path, code) {
            Ok(()) => {
                let name = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or(default_name);
                self.set_status(format!("Script guardado · {name}"), StatusTone::Ok);
            }
            Err(e) => self.set_status(format!("Error al guardar script: {e}"), StatusTone::Error),
        }
    }

    fn export_current_model(&mut self) {
        if self.pending_export.is_some() {
            self.set_status("Ya hay una exportación en curso", StatusTone::Info);
            return;
        }
        if self.scene.is_empty() && self.last_glb.is_none() {
            self.set_status("No hay modelo que exportar", StatusTone::Info);
            return;
        }
        let Some(base_path) = rfd::FileDialog::new()
            .set_file_name("modelo")
            .save_file()
        else {
            return;
        };
        let targets = resolve_export_targets(&base_path, &self.settings.export_formats);
        let parent = base_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let stem = base_path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("modelo")
            .to_string();
        let scene_snapshot = if !self.scene.is_empty() {
            Some(self.scene.clone())
        } else {
            None
        };
        let last_glb = self.last_glb.clone();
        let bob_path = self.settings.bob_path.clone();
        let sculta_path = self.settings.sculta_path.clone();

        let (tx, rx) = mpsc::channel();
        self.pending_export = Some(rx);
        self.set_status("Exportando modelo…", StatusTone::Info);
        std::thread::spawn(move || {
            let mut exported: Vec<String> = Vec::new();
            let mut errors: Vec<String> = Vec::new();
            let glb_source = scene_snapshot
                .as_ref()
                .map(exporter::to_glb)
                .or(last_glb);

            for fmt in targets {
                match fmt.as_str() {
                    "glb" => {
                        if let Some(bytes) = &glb_source {
                            let p = parent.join(format!("{stem}.glb"));
                            match std::fs::write(&p, bytes) {
                                Ok(()) => exported.push(format!("{stem}.glb")),
                                Err(e) => errors.push(format!("GLB: {e}")),
                            }
                        }
                    }
                    "stl" => {
                        let data = if let Some(scene) = &scene_snapshot {
                            Ok(exporter::to_stl(scene))
                        } else if let Some(glb) = &glb_source {
                            engine::convert_glb(glb, "stl", &bob_path, &sculta_path)
                        } else {
                            Err("sin modelo".into())
                        };
                        match data.and_then(|b| {
                            std::fs::write(parent.join(format!("{stem}.stl")), b)
                                .map_err(|e| e.to_string())
                        }) {
                            Ok(()) => exported.push(format!("{stem}.stl")),
                            Err(e) => errors.push(format!("STL: {e}")),
                        }
                    }
                    "obj" => {
                        if let Some(scene) = &scene_snapshot {
                            let mtl_name = format!("{stem}.mtl");
                            let obj_path = parent.join(format!("{stem}.obj"));
                            let mtl_path = parent.join(&mtl_name);
                            match std::fs::write(&mtl_path, exporter::to_mtl(scene)).and_then(
                                |()| {
                                    std::fs::write(
                                        &obj_path,
                                        exporter::to_obj_with_mtl(scene, Some(&mtl_name)),
                                    )
                                },
                            ) {
                                Ok(()) => exported.push(format!("{stem}.obj")),
                                Err(e) => errors.push(format!("OBJ: {e}")),
                            }
                        } else if let Some(glb) = &glb_source {
                            match engine::convert_glb(glb, "obj", &bob_path, &sculta_path).and_then(
                                |b| {
                                    std::fs::write(parent.join(format!("{stem}.obj")), b)
                                        .map_err(|e| e.to_string())
                                },
                            ) {
                                Ok(()) => exported.push(format!("{stem}.obj")),
                                Err(e) => errors.push(format!("OBJ: {e}")),
                            }
                        }
                    }
                    ext @ ("3mf" | "step") => {
                        if let Some(glb) = &glb_source {
                            match engine::convert_glb(glb, ext, &bob_path, &sculta_path).and_then(
                                |b| {
                                    std::fs::write(parent.join(format!("{stem}.{ext}")), b)
                                        .map_err(|e| e.to_string())
                                },
                            ) {
                                Ok(()) => exported.push(format!("{stem}.{ext}")),
                                Err(e) => errors.push(format!("{}: {e}", ext.to_uppercase())),
                            }
                        }
                    }
                    _ => {}
                }
            }

            let outcome = if errors.is_empty() {
                (format!("Exportado · {}", exported.join(", ")), StatusTone::Ok)
            } else if exported.is_empty() {
                (format!("Error · {}", errors.join("; ")), StatusTone::Error)
            } else {
                (
                    format!("Exportado · {} ({})", exported.join(", "), errors.join("; ")),
                    StatusTone::Info,
                )
            };
            let _ = tx.send(outcome);
        });
    }

    fn attach_image(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Imágenes", &["png", "jpg", "jpeg", "webp"])
            .pick_file()
        else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.pending_images = Some(rx);
        self.set_status("Cargando imagen…", StatusTone::Info);
        std::thread::spawn(move || match read_image_file_as_data_url(&path) {
            Ok(url) => {
                let _ = tx.send((vec![url], None));
            }
            Err(e) => {
                let _ = tx.send((Vec::new(), Some(e)));
            }
        });
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        if self.settings_draft.is_some() {
            return;
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }

        let mut img_tasks: Vec<PendingImageTask> = Vec::new();
        let mut last_error: Option<String> = None;

        for file in dropped {
            let ext = file
                .path
                .as_ref()
                .and_then(|p| p.extension().and_then(|e| e.to_str()))
                .or_else(|| file.name.rsplit_once('.').map(|(_, e)| e))
                .map(str::to_ascii_lowercase);
            match ext.as_deref() {
                Some("png" | "jpg" | "jpeg" | "webp") => {
                    let mime = image_mime_for_ext(ext.as_deref());
                    img_tasks.push((
                        file.path.clone(),
                        file.bytes.as_ref().map(|b| b.to_vec()),
                        mime,
                    ));
                }
                Some("stl") => {
                    let raw_bytes = file.bytes.as_ref().map(|b| b.to_vec());
                    let path = file.path.clone();
                    let (tx, rx) = mpsc::channel();
                    self.pending_drop_model = Some(rx);
                    self.set_status("Cargando STL…", StatusTone::Info);
                    std::thread::spawn(move || {
                        let res = match (raw_bytes, path) {
                            (Some(b), _) => Ok(b),
                            (None, Some(p)) => {
                                std::fs::read(&p).map_err(|e| format!("Error: {e}"))
                            }
                            _ => Err("No se pudo leer el STL".into()),
                        }
                        .and_then(|b| exporter::stl_to_glb(&b, true))
                        .map(|(glb, tris)| (glb, format!("STL · {tris} triángulos"), Some(tris)));
                        let _ = tx.send(res);
                    });
                }
                Some("glb" | "gltf") => {
                    let name = if !file.name.is_empty() {
                        file.name.clone()
                    } else {
                        file.path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| "modelo".into())
                    };
                    if let Some(bytes) = file.bytes {
                        self.scene.clear();
                        self.last_tri_count = None;
                        self.load_glb_into_viewer(bytes.to_vec(), true);
                        self.set_status(format!("Abierto · {name}"), StatusTone::Ok);
                    } else if let Some(path) = file.path {
                        let (tx, rx) = mpsc::channel();
                        self.pending_drop_model = Some(rx);
                        self.set_status(format!("Abriendo {name}…"), StatusTone::Info);
                        std::thread::spawn(move || {
                            let res = std::fs::read(&path)
                                .map(|b| (b, format!("Abierto · {name}"), None))
                                .map_err(|e| format!("Error: {e}"));
                            let _ = tx.send(res);
                        });
                    }
                }
                _ => {
                    last_error = Some(format!(
                        "Formato no soportado: {}",
                        if !file.name.is_empty() {
                            file.name
                        } else {
                            ext.unwrap_or_else(|| "desconocido".into())
                        }
                    ));
                }
            }
        }

        if !img_tasks.is_empty() {
            let (tx, rx) = mpsc::channel();
            self.pending_images = Some(rx);
            self.set_status("Cargando imagen(es)…", StatusTone::Info);
            std::thread::spawn(move || {
                let mut urls = Vec::new();
                let mut err = None;
                for (path, bytes, mime) in img_tasks {
                    let res = match (bytes, path) {
                        (Some(b), _) if (b.len() as u64) > MAX_IMAGE_BYTES => {
                            Err("Imagen > 20 MiB".into())
                        }
                        (Some(b), _) => Ok(chat::image_to_data_url(&b, mime)),
                        (None, Some(p)) => read_image_file_as_data_url(&p),
                        _ => Err("No se pudo leer la imagen".into()),
                    };
                    match res {
                        Ok(u) => urls.push(u),
                        Err(e) => err = Some(e),
                    }
                }
                let _ = tx.send((urls, err));
            });
        } else if let Some(err) = last_error {
            self.set_status(err, StatusTone::Error);
        }
    }
}

impl eframe::App for EsculpeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let pal = Palette::dark();

        // Mantener 16:9 cuando la ventana no está maximizada ni en fullscreen.
        let (inner_rect, is_max, is_fs) = ui.ctx().input(|i| {
            let vp = i.viewport();
            (
                vp.inner_rect,
                vp.maximized.unwrap_or(false),
                vp.fullscreen.unwrap_or(false),
            )
        });
        if !is_max && !is_fs {
            if let Some(rect) = inner_rect {
                let size = rect.size();
                let target_h = (size.x * 9.0 / 16.0).max(540.0);
                if size.x >= 960.0 && (size.y - target_h).abs() > size.y * 0.02 {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::InnerSize(
                        Vec2::new(size.x, target_h),
                    ));
                }
            }
        }

        if chat::poll_pending(&mut self.chat) {
            self.process_ai_reply();
        }
        self.poll_background_jobs();

        if self.chat.busy
            || self.viewer.is_loading()
            || self.pending_engine.is_some()
            || self.pending_update.is_some()
            || self.pending_probe.is_some()
            || self.pending_export.is_some()
            || self.pending_images.is_some()
            || self.pending_drop_model.is_some()
        {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }

        self.handle_dropped_files(ui.ctx());
        let modal_open = self.settings_draft.is_some();
        let hovering_files =
            !modal_open && ui.ctx().input(|i| !i.raw.hovered_files.is_empty());

        let mut open_settings = false;
        let mut dismiss_status = false;
        let mut new_engine_pref: Option<&'static str> = None;
        let mut chat_out = None;

        let central_frame = egui::Frame::new()
            .fill(pal.canvas)
            .inner_margin(egui::Margin::same(12));

        egui::CentralPanel::default()
            .frame(central_frame)
            .show(ui, |ui| {
                let area = ui.available_rect_before_wrap();
                let gap = 12.0;
                let side = area.height().min((area.width() - 280.0).max(180.0));
                let viewer_rect = Rect::from_min_size(area.min, Vec2::new(side, area.height()));
                let chat_rect = Rect::from_min_size(
                    Pos2::new(area.min.x + side + gap, area.min.y),
                    Vec2::new((area.width() - side - gap).max(100.0), area.height()),
                );

                // Bloquear completamente la interacción de cámara del visor mientras el modal está abierto.
                let cam_snapshot = modal_open.then(|| *self.viewer.camera());
                self.viewer.set_size(Some(viewer_rect.size()));
                let mut viewer_ui = ui.new_child(egui::UiBuilder::new().max_rect(viewer_rect));
                let resp = self.viewer.show(&mut viewer_ui);
                if let Some(cam) = cam_snapshot {
                    *self.viewer.camera_mut() = cam;
                }
                if let Some(err) = resp.error {
                    self.set_status(format!("Error visor: {err}"), StatusTone::Error);
                } else if resp.model_loaded {
                    if let Some(b) = self.viewer.bounds() {
                        self.set_status(
                            format!("{:.2} × {:.2} × {:.2}", b.size[0], b.size[1], b.size[2]),
                            StatusTone::Ok,
                        );
                    }
                }

                let (border_c, border_w) = if hovering_files {
                    (pal.accent, 2.0)
                } else {
                    (pal.border, 1.0)
                };
                ui.painter().rect_stroke(
                    viewer_rect,
                    CornerRadius::same(14),
                    Stroke::new(border_w, border_c),
                    egui::StrokeKind::Inside,
                );

                // Pista sutil cuando el visor está vacío.
                if !self.viewer.has_model() && !self.viewer.is_loading() && self.status.is_empty() {
                    ui.painter().text(
                        Pos2::new(viewer_rect.center().x, viewer_rect.bottom() - 22.0),
                        egui::Align2::CENTER_CENTER,
                        "Arrastra .glb / .stl o describe una pieza",
                        egui::FontId::proportional(12.0),
                        pal.muted,
                    );
                }

                let mut chat_ui = ui.new_child(egui::UiBuilder::new().max_rect(chat_rect));
                let can_export = !self.scene.is_empty() || self.last_glb.is_some();
                let engine_busy = self.pending_engine.is_some();
                let running_id = self
                    .pending_engine
                    .as_ref()
                    .map(|(id, _, _)| id.as_str());
                chat_out = Some(show_chat_panel(
                    &mut chat_ui,
                    ChatPanelContext {
                        chat: &mut self.chat,
                        settings: &mut self.settings,
                        can_export,
                        engine_busy,
                        running_engine_id: running_id,
                    },
                ));

                // Cápsulas flotantes del visor (ocultas detrás del modal).
                if !modal_open {
                    // Superior izquierda: Ajustes + select compacto de motor.
                    egui::Area::new(egui::Id::new("viewer_controls"))
                        .fixed_pos(viewer_rect.min + Vec2::new(12.0, 12.0))
                        .show(ui.ctx(), |ui| {
                            egui::Frame::new()
                                .fill(pal.pill_bg)
                                .stroke(Stroke::new(1.0, pal.border))
                                .corner_radius(CornerRadius::same(255))
                                .inner_margin(egui::Margin::symmetric(5, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;
                                        if icon_button(
                                            ui,
                                            Icon::Settings,
                                            26.0,
                                            pal.text,
                                            pal.surface_alt,
                                            "Ajustes",
                                        )
                                        .clicked()
                                        {
                                            open_settings = true;
                                        }
                                        let (srect, _) = ui.allocate_exact_size(
                                            Vec2::new(7.0, 18.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().line_segment(
                                            [
                                                Pos2::new(srect.center().x, srect.top() + 2.0),
                                                Pos2::new(srect.center().x, srect.bottom() - 2.0),
                                            ],
                                            Stroke::new(1.0, pal.border),
                                        );
                                        let mut select_items: Vec<(&'static str, &'static str)> =
                                            vec![("auto", "Auto")];
                                        for spec in engine::ENGINES {
                                            let ready = self
                                                .engine_status
                                                .get(spec.id)
                                                .is_some_and(Result::is_ok);
                                            let is_selected = self.settings.engine_pref == spec.id;
                                            if ready || is_selected {
                                                select_items.push((spec.id, spec.display_name));
                                            }
                                        }
                                        let cur_label = if self.settings.engine_pref == "auto" {
                                            "Auto"
                                        } else {
                                            engine::engine_spec(&self.settings.engine_pref)
                                                .map(|s| s.display_name)
                                                .unwrap_or("Auto")
                                        };
                                        let cur_dot = if self.settings.engine_pref == "auto" {
                                            pal.accent
                                        } else if self
                                            .engine_status
                                            .get(&self.settings.engine_pref)
                                            .is_some_and(Result::is_ok)
                                        {
                                            pal.ok
                                        } else if self
                                            .engine_status
                                            .get(&self.settings.engine_pref)
                                            .is_some_and(Result::is_err)
                                        {
                                            pal.danger
                                        } else {
                                            pal.muted
                                        };
                                        let (drect, _) = ui.allocate_exact_size(
                                            Vec2::splat(10.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().circle_filled(drect.center(), 2.8, cur_dot);
                                        egui::ComboBox::from_id_salt("viewer_engine_select")
                                            .width(104.0)
                                            .selected_text(
                                                egui::RichText::new(cur_label)
                                                    .size(12.0)
                                                    .strong()
                                                    .color(pal.text),
                                            )
                                            .show_ui(ui, |ui| {
                                                for (id, label) in select_items {
                                                    let active = self.settings.engine_pref == id;
                                                    let tip = match self.engine_status.get(id) {
                                                        Some(Ok(path)) => {
                                                            format!("{label} listo ({path})")
                                                        }
                                                        Some(Err(err)) => {
                                                            format!("{label}: {err}")
                                                        }
                                                        None if id == "auto" => {
                                                            "Elección automática del motor".into()
                                                        }
                                                        None => format!("Comprobando {label}…"),
                                                    };
                                                    let dot_c = if id == "auto" {
                                                        pal.accent
                                                    } else if self
                                                        .engine_status
                                                        .get(id)
                                                        .is_some_and(Result::is_ok)
                                                    {
                                                        pal.ok
                                                    } else if self
                                                        .engine_status
                                                        .get(id)
                                                        .is_some_and(Result::is_err)
                                                    {
                                                        pal.danger
                                                    } else {
                                                        pal.muted
                                                    };
                                                    let resp = ui
                                                        .horizontal(|ui| {
                                                            let (dr, _) = ui.allocate_exact_size(
                                                                Vec2::splat(8.0),
                                                                egui::Sense::hover(),
                                                            );
                                                            ui.painter().circle_filled(
                                                                dr.center(),
                                                                2.5,
                                                                dot_c,
                                                            );
                                                            ui.selectable_label(active, label)
                                                        })
                                                        .inner;
                                                    if resp.on_hover_text(tip).clicked() && !active
                                                    {
                                                        new_engine_pref = Some(id);
                                                    }
                                                }
                                            });
                                    });
                                });
                        });

                    // Superior derecha: Cuadrícula + Restablecer cámara.
                    egui::Area::new(egui::Id::new("viewer_tools"))
                        .fixed_pos(Pos2::new(viewer_rect.right() - 78.0, viewer_rect.top() + 12.0))
                        .show(ui.ctx(), |ui| {
                            egui::Frame::new()
                                .fill(pal.pill_bg)
                                .stroke(Stroke::new(1.0, pal.border))
                                .corner_radius(CornerRadius::same(255))
                                .inner_margin(egui::Margin::symmetric(5, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;
                                        let grid_on = self.viewer.show_grid();
                                        let grid_fg = if grid_on { pal.text } else { pal.muted };
                                        let grid_tip = if grid_on {
                                            "Ocultar cuadrícula"
                                        } else {
                                            "Mostrar cuadrícula"
                                        };
                                        if icon_button(
                                            ui,
                                            Icon::Grid,
                                            26.0,
                                            grid_fg,
                                            pal.surface_alt,
                                            grid_tip,
                                        )
                                        .clicked()
                                        {
                                            self.viewer.set_show_grid(!grid_on);
                                        }
                                        if icon_button(
                                            ui,
                                            Icon::Reset,
                                            26.0,
                                            pal.text,
                                            pal.surface_alt,
                                            "Restablecer cámara",
                                        )
                                        .clicked()
                                        {
                                            self.viewer.reset_camera();
                                        }
                                    });
                                });
                        });

                    // Inferior derecha: métricas sutiles del modelo (triángulos y dimensiones).
                    let mut stats_reserve_w = 0.0_f32;
                    if let Some(b) = self.viewer.bounds() {
                        let stats_txt = if let Some(tris) = self.last_tri_count {
                            format!(
                                "{tris} tri · {:.2}×{:.2}×{:.2}",
                                b.size[0], b.size[1], b.size[2]
                            )
                        } else {
                            format!("{:.2}×{:.2}×{:.2}", b.size[0], b.size[1], b.size[2])
                        };
                        stats_reserve_w = (stats_txt.len() as f32 * 6.6 + 26.0).min(viewer_rect.width() * 0.45);
                        egui::Area::new(egui::Id::new("viewer_stats"))
                            .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::ZERO)
                            .fixed_pos(Pos2::new(
                                viewer_rect.right() - 12.0,
                                viewer_rect.bottom() - 12.0,
                            ))
                            .show(ui.ctx(), |ui| {
                                egui::Frame::new()
                                    .fill(pal.pill_bg)
                                    .stroke(Stroke::new(1.0, pal.border))
                                    .corner_radius(CornerRadius::same(255))
                                    .inner_margin(egui::Margin::symmetric(9, 4))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(stats_txt)
                                                .size(11.0)
                                                .color(pal.muted),
                                        );
                                    });
                            });
                    }

                    // Inferior izquierda: toast flotante discreto (truncado con tooltip completo).
                    if !self.status.is_empty() {
                        let max_w =
                            (viewer_rect.width() - stats_reserve_w - 36.0).max(110.0);
                        let dot = match self.status_tone {
                            StatusTone::Ok => pal.ok,
                            StatusTone::Error => pal.danger,
                            StatusTone::Info => pal.accent,
                        };
                        egui::Area::new(egui::Id::new("status_toast"))
                            .fixed_pos(Pos2::new(
                                viewer_rect.left() + 12.0,
                                viewer_rect.bottom() - 40.0,
                            ))
                            .show(ui.ctx(), |ui| {
                                egui::Frame::new()
                                    .fill(pal.pill_bg)
                                    .stroke(Stroke::new(1.0, pal.border))
                                    .corner_radius(CornerRadius::same(255))
                                    .inner_margin(egui::Margin::symmetric(10, 5))
                                    .show(ui, |ui| {
                                        ui.set_max_width(max_w);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let (drect, _) = ui.allocate_exact_size(
                                                Vec2::splat(8.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().circle_filled(drect.center(), 3.2, dot);
                                            let text_max = (max_w - 46.0).max(52.0);
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(text_max, 18.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(&self.status)
                                                                .size(11.5)
                                                                .color(pal.text),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(&self.status);
                                                },
                                            );
                                            if icon_button(
                                                ui,
                                                Icon::Close,
                                                16.0,
                                                pal.muted,
                                                pal.surface_alt,
                                                "Ocultar",
                                            )
                                            .clicked()
                                            {
                                                dismiss_status = true;
                                            }
                                        });
                                    });
                            });
                    }
                }
            });

        // Procesar eventos del panel de chat.
        if let Some(co) = chat_out {
            if let Some(msg) = co.copied_notice {
                self.set_status(msg, StatusTone::Info);
            }
            if co.reasoning_changed {
                let _ = self.settings.save();
            }
            if let Some(p) = co.quick_prompt {
                self.chat.input = p.into();
                self.send_user_message();
            }
            if co.send_user {
                self.send_user_message();
            }
            if co.retry_error {
                self.retry_last_error();
            }
            if co.attach_image {
                self.attach_image();
            }
            if co.export_model {
                self.export_current_model();
            }
            if co.clear_chat {
                chat::clear(&mut self.chat);
                self.persist_chat();
                self.set_status("Conversación limpiada", StatusTone::Info);
            }
            if co.clear_scene {
                self.clear_scene();
            }
            if co.cancel_chat {
                chat::cancel(&mut self.chat);
                self.set_status("Cancelado", StatusTone::Info);
            }
            if co.stop_engine {
                self.stop_running_engine();
            }
            if let Some((eng, script)) = co.run_engine {
                self.launch_engine_script(eng, script);
            }
            if let Some((tag, code)) = co.save_script {
                self.save_script_dialog(&tag, &code);
            }
        }

        if dismiss_status {
            self.status.clear();
        }
        if let Some(pref) = new_engine_pref {
            self.settings.engine_pref = pref.to_string();
            let _ = self.settings.save();
            let label = if pref == "auto" {
                "Auto"
            } else {
                engine::engine_spec(pref)
                    .map(|s| s.display_name)
                    .unwrap_or(pref)
            };
            self.set_status(format!("Motor · {label}"), StatusTone::Info);
        }
        if open_settings {
            self.settings_draft = Some(self.settings.clone());
        }

        // Mostrar modal de Ajustes trabajando sobre el borrador aislado.
        if self.settings_draft.is_some() {
            let running_id = self
                .pending_engine
                .as_ref()
                .map(|(id, _, _)| id.as_str());
            let mut m_out = None;
            if let Some(draft) = self.settings_draft.as_mut() {
                m_out = Some(show_settings_modal(
                    ui.ctx(),
                    SettingsModalContext {
                        tab: &mut self.settings_tab,
                        draft,
                        engine_status: &self.engine_status,
                        engine_specs: &self.engine_specs,
                        engine_managed: &self.engine_managed,
                        probe_busy: self.pending_probe.is_some(),
                        probed_once: self.probed_once,
                        updating: self.pending_update.is_some(),
                        running_engine_id: running_id,
                        status: &self.status,
                        status_tone: self.status_tone,
                    },
                ));
            }
            if let Some(mo) = m_out {
                if mo.probe_requested {
                    self.start_engine_probe();
                }
                if let Some((eng, op)) = mo.engine_op {
                    self.start_engine_op(eng, op);
                }
                if mo.save {
                    match commit_settings_draft(&mut self.settings, &mut self.settings_draft) {
                        Ok(()) => {
                            self.set_status("Ajustes guardados", StatusTone::Ok);
                            apply_theme(ui.ctx());
                            self.viewer.set_background_color(VIEWER_BG);
                            self.start_engine_probe();
                        }
                        Err(e) => {
                            self.set_status(format!("Error al guardar: {e}"), StatusTone::Error);
                        }
                    }
                } else if mo.close {
                    discard_settings_draft(&mut self.settings_draft);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_export_targets_respects_explicit_extension() {
        let cfg = vec!["glb".into(), "stl".into(), "obj".into()];
        assert_eq!(
            resolve_export_targets(Path::new("/tmp/pieza.step"), &cfg),
            vec!["step"]
        );
        assert_eq!(
            resolve_export_targets(Path::new("/tmp/pieza.STL"), &cfg),
            vec!["stl"]
        );
        assert_eq!(
            resolve_export_targets(Path::new("/tmp/pieza"), &cfg),
            vec!["glb", "stl", "obj"]
        );
        assert_eq!(
            resolve_export_targets(Path::new("/tmp/pieza.custom"), &[]),
            vec!["glb"]
        );
    }

    #[test]
    fn parse_face_count_reads_engine_summaries() {
        assert_eq!(
            parse_face_count_from_summary("2 pieza(s) · 460 caras · 4.5 ms · watertight"),
            Some(460)
        );
        assert_eq!(
            parse_face_count_from_summary("1200 triángulo(s) (STL→GLB)"),
            Some(1200)
        );
        assert_eq!(parse_face_count_from_summary("GLB exportado"), None);
    }

    #[test]
    fn settings_draft_rollback_preserves_original_settings() {
        let orig = Settings::default();
        let mut draft = Some(orig.clone());
        draft.as_mut().unwrap().model = "modelo-cancelado".into();
        draft.as_mut().unwrap().temperature = 1.9;
        discard_settings_draft(&mut draft);
        assert!(draft.is_none());
        assert_eq!(orig.model, Settings::default().model);
        assert!((orig.temperature - Settings::default().temperature).abs() < f32::EPSILON);
    }
}
