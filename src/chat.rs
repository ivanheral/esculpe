//! Chat con IA local: cliente OpenAI-compatible (Ollama, LM Studio, etc.)
//! con adjuntos de imagen (vision), cancelación y llamada en hilo de fondo.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::settings::Settings;

/// Tiempo máximo de espera por respuesta del servidor LLM (segundos).
pub const REQUEST_TIMEOUT_SECS: u64 = 300;
/// Máximo de mensajes guardados en el historial local persistente.
const MAX_HISTORY_MESSAGES: usize = 100;

/// Rol de un mensaje.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
}

/// Parte de contenido: texto o imagen (data URL base64).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ContentPart {
    Text { text: String },
    ImageUrl { image_url: ImageUrl },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImageUrl {
    pub url: String,
}

/// Respuesta estructurada del LLM: contenido final y razonamiento opcional.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatReply {
    pub content: String,
    pub reasoning: Option<String>,
}

/// Mensaje del chat.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub parts: Vec<ContentPart>,
    /// Razonamiento devuelto por el modelo (`reasoning_content` o `<think>...</think>`).
    #[serde(default)]
    pub reasoning: Option<String>,
    /// Si es true, es un aviso local de error y no se reenvía al LLM.
    #[serde(default)]
    pub is_error: bool,
    /// Si es true, es un mensaje automático de auto-reparación o revisión visual.
    #[serde(default)]
    pub is_auto: bool,
}

impl ChatMessage {
    pub fn text(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            parts: vec![ContentPart::Text { text: text.into() }],
            reasoning: None,
            is_error: false,
            is_auto: false,
        }
    }

    pub fn assistant_with_reasoning(content: String, reasoning: Option<String>) -> Self {
        Self {
            role: Role::Assistant,
            parts: vec![ContentPart::Text { text: content }],
            reasoning,
            is_error: false,
            is_auto: false,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            role: Role::Assistant,
            parts: vec![ContentPart::Text { text: text.into() }],
            reasoning: None,
            is_error: true,
            is_auto: false,
        }
    }

    /// Texto plano concatenado (para display y parseo de acciones).
    pub fn plain(&self) -> String {
        self.parts
            .iter()
            .filter_map(|p| match p {
                ContentPart::Text { text } => Some(text.as_str()),
                ContentPart::ImageUrl { .. } => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Número de imágenes adjuntas en este mensaje.
    pub fn image_count(&self) -> usize {
        self.parts
            .iter()
            .filter(|p| matches!(p, ContentPart::ImageUrl { .. }))
            .count()
    }
}

/// Eventos incrementales recibidos desde el hilo de streaming SSE.
#[derive(Clone, Debug)]
pub enum StreamEvent {
    Progress { content: String, reasoning: String },
    Done(ChatReply),
    Error(String),
}

/// Estado del chat en la UI.
#[derive(Debug, Default)]
pub struct ChatState {
    pub messages: Vec<ChatMessage>,
    pub input: String,
    /// Imágenes adjuntas al próximo mensaje (data URLs).
    pub pending_images: Vec<String>,
    /// Recepción de eventos de streaming en curso (None = idle).
    pub pending: Option<Receiver<StreamEvent>>,
    /// Bandera de cancelación cooperativa para abortar la lectura SSE.
    pub cancel_flag: Option<Arc<AtomicBool>>,
    /// Texto visible acumulado mientras responde el modelo.
    pub streaming_content: String,
    /// Razonamiento acumulado mientras responde el modelo.
    pub streaming_reasoning: String,
    pub busy: bool,
}

/// Cancela la petición en curso abortando la lectura SSE lo antes posible.
pub fn cancel(chat: &mut ChatState) {
    if let Some(flag) = &chat.cancel_flag {
        flag.store(true, Ordering::Relaxed);
    }
    chat.cancel_flag = None;
    chat.pending = None;
    chat.streaming_content.clear();
    chat.streaming_reasoning.clear();
    chat.busy = false;
}

/// Vacía el historial de mensajes y cancela cualquier petición pendiente.
pub fn clear(chat: &mut ChatState) {
    cancel(chat);
    chat.messages.clear();
    chat.pending_images.clear();
}

/// Ruta del archivo de historial local persistente.
pub fn history_path() -> PathBuf {
    Settings::data_dir().join("chat_history.json")
}

/// Sanitiza el historial para disco omitiendo URLs base64 pesadas y acotando tamaño.
fn sanitize_history_for_disk(messages: &[ChatMessage]) -> Vec<ChatMessage> {
    let start = messages.len().saturating_sub(MAX_HISTORY_MESSAGES);
    messages[start..]
        .iter()
        .map(|m| {
            let parts = m
                .parts
                .iter()
                .map(|p| match p {
                    ContentPart::Text { text } => ContentPart::Text { text: text.clone() },
                    ContentPart::ImageUrl { image_url } => {
                        if image_url.url.starts_with("data:") {
                            ContentPart::Text {
                                text: "[imagen adjunta]".into(),
                            }
                        } else {
                            ContentPart::ImageUrl {
                                image_url: image_url.clone(),
                            }
                        }
                    }
                })
                .collect();
            ChatMessage {
                role: m.role,
                parts,
                reasoning: m.reasoning.clone(),
                is_error: m.is_error,
                is_auto: m.is_auto,
            }
        })
        .collect()
}

fn load_history_from(path: &Path) -> Vec<ChatMessage> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<ChatMessage>>(&raw).unwrap_or_default()
}

fn save_history_to(path: &Path, messages: &[ChatMessage]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("crear directorio historial: {e}"))?;
    }
    let clean = sanitize_history_for_disk(messages);
    let json = serde_json::to_string_pretty(&clean).map_err(|e| format!("serializar historial: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("escribir historial: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("guardar historial: {e}"));
    }
    Ok(())
}

/// Carga el historial persistido en `<data_dir>/chat_history.json`.
pub fn load_history() -> Vec<ChatMessage> {
    load_history_from(&history_path())
}

/// Guarda de forma atómica el historial en `<data_dir>/chat_history.json`.
pub fn save_history(messages: &[ChatMessage]) -> Result<(), String> {
    save_history_to(&history_path(), messages)
}

/// Recoge todos los eventos disponibles del stream SSE.
/// Devuelve `true` si llegó una respuesta final válida del asistente.
pub fn poll_pending(chat: &mut ChatState) -> bool {
    let mut events = Vec::new();
    let mut disconnected = false;
    if let Some(rx) = &chat.pending {
        loop {
            match rx.try_recv() {
                Ok(ev) => events.push(ev),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
    } else {
        return false;
    }

    let mut completed_ok = false;
    let mut finished = false;
    for ev in events {
        match ev {
            StreamEvent::Progress { content, reasoning } => {
                chat.streaming_content = content;
                chat.streaming_reasoning = reasoning;
            }
            StreamEvent::Done(reply) => {
                chat.messages.push(ChatMessage::assistant_with_reasoning(
                    reply.content,
                    reply.reasoning,
                ));
                completed_ok = true;
                finished = true;
                break;
            }
            StreamEvent::Error(e) => {
                chat.messages
                    .push(ChatMessage::error(format!("Error al contactar la IA: {e}")));
                finished = true;
                break;
            }
        }
    }

    if !finished && disconnected {
        chat.messages.push(ChatMessage::error(
            "Error al contactar la IA: el hilo de la IA terminó inesperadamente",
        ));
        finished = true;
    }

    if finished {
        chat.pending = None;
        chat.cancel_flag = None;
        chat.streaming_content.clear();
        chat.streaming_reasoning.clear();
        chat.busy = false;
    }

    completed_ok
}

/// Construye la URL final de `/chat/completions` sin duplicar la ruta.
pub fn completions_url(endpoint: &str) -> String {
    let trimmed = endpoint.trim().trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/chat/completions")
    }
}

/// Construye los mensajes para la API OpenAI-compatible:
/// - Omite mensajes de error locales (`is_error`).
/// - Solo incluye imágenes base64 en el último mensaje de usuario con adjuntos,
///   reemplazando adjuntos antiguos por una nota textual para no saturar el contexto.
fn build_api_messages(messages: &[ChatMessage], system: &str) -> Vec<serde_json::Value> {
    let last_img_idx = messages
        .iter()
        .enumerate()
        .rev()
        .find(|(_, m)| m.role == Role::User && !m.is_error && m.image_count() > 0)
        .map(|(i, _)| i);

    let mut api_messages = Vec::with_capacity(messages.len() + 1);
    api_messages.push(serde_json::json!({
        "role": "system",
        "content": system,
    }));

    for (idx, m) in messages.iter().enumerate() {
        if m.is_error {
            continue;
        }
        let include_images = last_img_idx == Some(idx);
        let content: Vec<serde_json::Value> = m
            .parts
            .iter()
            .map(|p| match p {
                ContentPart::Text { text } => serde_json::json!({
                    "type": "text",
                    "text": text,
                }),
                ContentPart::ImageUrl { image_url } => {
                    if include_images {
                        serde_json::json!({
                            "type": "image_url",
                            "image_url": { "url": image_url.url },
                        })
                    } else {
                        serde_json::json!({
                            "type": "text",
                            "text": "[imagen adjunta en un turno anterior]",
                        })
                    }
                }
            })
            .collect();

        // Los modelos puramente textuales aceptan mejor content como string.
        if m.image_count() == 0 && content.len() == 1 {
            if let Some(ContentPart::Text { text }) = m.parts.first() {
                api_messages.push(serde_json::json!({
                    "role": role_str(m.role),
                    "content": text,
                }));
                continue;
            }
        }
        api_messages.push(serde_json::json!({
            "role": role_str(m.role),
            "content": content,
        }));
    }

    api_messages
}

/// Separa etiquetas `<think>...</think>` si el modelo incluye el razonamiento en el propio `content`.
fn split_think_tags(raw: &str) -> (String, Option<String>) {
    let Some(start) = raw.find("<think>") else {
        return (raw.to_string(), None);
    };
    let after = &raw[start + "<think>".len()..];
    let Some(end_rel) = after.find("</think>") else {
        return (raw.to_string(), None);
    };
    let thought = after[..end_rel].trim();
    let rest_before = raw[..start].trim();
    let rest_after = after[end_rel + "</think>".len()..].trim();
    let mut clean = String::new();
    if !rest_before.is_empty() {
        clean.push_str(rest_before);
    }
    if !rest_after.is_empty() {
        if !clean.is_empty() {
            clean.push_str("\n\n");
        }
        clean.push_str(rest_after);
    }
    let reasoning = if thought.is_empty() {
        None
    } else {
        Some(thought.to_string())
    };
    (clean, reasoning)
}

/// Extrae `content` (string o array) y el razonamiento (`reasoning_content`, `reasoning` o `<think>`).
fn extract_assistant_reply(v: &serde_json::Value) -> Result<ChatReply, String> {
    let msg = &v["choices"][0]["message"];
    let content_val = &msg["content"];
    let raw_content = if let Some(s) = content_val.as_str() {
        s.to_string()
    } else if let Some(arr) = content_val.as_array() {
        let joined = arr
            .iter()
            .filter_map(|part| part.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n");
        if joined.is_empty() {
            return Err("respuesta sin contenido".to_string());
        }
        joined
    } else {
        return Err("respuesta sin contenido".to_string());
    };

    let field_reasoning = msg
        .get("reasoning_content")
        .or_else(|| msg.get("reasoning"))
        .and_then(|r| r.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let (clean_content, think_reasoning) = split_think_tags(&raw_content);
    let reasoning = match (field_reasoning, think_reasoning) {
        (Some(a), Some(b)) => Some(format!("{a}\n\n{b}")),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    Ok(ChatReply {
        content: clean_content,
        reasoning,
    })
}

/// Construye el bloque dinámico de motores disponibles, nivel de detalle y `spec` reales.
pub fn build_runtime_engine_context(
    available_ids: &[&str],
    specs: &BTreeMap<String, String>,
    engine_pref: &str,
) -> String {
    build_runtime_engine_context_with_detail(available_ids, specs, engine_pref, "standard")
}

/// Igual que `build_runtime_engine_context`, ajustando la exigencia de detalle (`draft`|`standard`|`hero`).
pub fn build_runtime_engine_context_with_detail(
    available_ids: &[&str],
    specs: &BTreeMap<String, String>,
    engine_pref: &str,
    detail_level: &str,
) -> String {
    if available_ids.is_empty() {
        return "Actualmente no hay motores externos detectados en esta máquina. Usa únicamente bloques ```esculpe con primitivas nativas.".into();
    }
    let mut out = String::from(
        "Motores externos REALMENTE instalados en esta máquina (NO uses motores fuera de esta lista):\n",
    );
    for id in available_ids {
        if let Some(meta) = crate::engine::engine_spec(id) {
            let note = match meta.id {
                "bob" => "scripts pipe rápidos con materiales/PBR (preferido en modo auto para CSG, biselados y booleanos)",
                "sculta" => "scripts pipe estrictos watertight con --critique (alternativa CSG/mecánica en modo auto)",
                "openscad" => "CSG paramétrico .scad (STL→GLB)",
                "build123d" => "Python OCCT B-Rep; asigna el sólido final a `result`",
                "cadquery" => "Python OCCT B-Rep fluido; asigna el sólido final a `result`",
                "kcl" => "Zoo/KCL paramétrico (exporta a GLB)",
                "blender" => "Python `bpy` headless para modelado artístico/PBR",
                "manifold" => "Python `manifold3d` (`m3d`); asigna `Manifold` a `result`",
                "libfive" => "Python SDF/F-Rep; asigna `Shape` a `result`",
                _ => "",
            };
            out.push_str(&format!("- ```{} : {}\n", meta.id, note));
        }
    }
    if available_ids.contains(&"bob") || available_ids.contains(&"sculta") {
        out.push_str(
            "\nREGLAS CRÍTICAS para Bob/Sculta:\n\
             - Usa exactamente ```bob o ```sculta (NO uses ```python ni ```pipe).\n\
             - Los nombres que empiezan por `_` son internos y NO se exportan: las piezas finales NO deben empezar por `_`.\n\
             - No hace falta incluir `light()`, `camera()` ni `render()`.\n",
        );
    }

    match detail_level {
        "draft" => {
            out.push_str("\nNIVEL DE DETALLE: RÁPIDO — geometría simple y directa con pocos segmentos.\n");
        }
        "hero" => {
            out.push_str(
                "\nNIVEL DE DETALLE: ALTO (HERO) — actúa como un modelador industrial senior:\n\
                 - Prohibido devolver 1–2 primitivas básicas apiladas. Descompón la pieza en 4–12 sub-piezas nombradas con siluetas reales (`extrude2d`, `fillet2d`, `revolve`, `sweep`, `loft` o `intersect()`).\n\
                 - Añade detalle secundario y terciario real: chaflanes/redondeos (`bevel`/`fillet`), rebajes/cajeados (`inset`/`shell`/`cut`), nervios/refuerzos, ranuras de ventilación, juntas, bridas, tapones o tornillería repetida (`at=[...]`, `radial`, `array`, `inst`).\n\
                 - Usa `segs=48` o `segs=64` en cilindros/arcos visibles y evita caras coplanares (los cortadores deben sobresalir ligeramente).\n\
                 - Separa materiales PBR distintos y realistas por sub-pieza con `mat(...)` (metales, polímeros, gomas, cristales, colores sobrios).\n\
                 - Asegúrate de que todas las sub-piezas estén en contacto firme (solapadas levemente si se unen) y apoyadas con coherencia.\n",
            );
        }
        _ => {
            out.push_str(
                "\nNIVEL DE DETALLE: ESTÁNDAR — incluye proporciones limpias, `bevel`/`fillet` en bordes visibles, `segs=32..48`, sub-piezas separadas y materiales PBR.\n",
            );
        }
    }

    if engine_pref != "auto" {
        if let Some(spec) = crate::engine::engine_spec(engine_pref) {
            out.push_str(&format!(
                "\nPreferencia del usuario: usa bloques ```{} ({}).\n",
                spec.id, spec.display_name
            ));
        }
    } else if available_ids.contains(&"bob") || available_ids.contains(&"sculta") {
        out.push_str(
            "\nRegla de elección en modo auto: usa ```bob (materiales PBR ricos) o ```sculta (watertight estricto) para cualquier modelo real. Reserva ```esculpe solo para primitivas triviales.\n",
        );
    }

    let include_bob = available_ids.contains(&"bob")
        && (engine_pref == "auto" || engine_pref == "bob");
    let include_sculta = available_ids.contains(&"sculta")
        && (engine_pref == "auto" || engine_pref == "sculta");

    if include_bob {
        if let Some(s) = specs.get("bob") {
            out.push_str("\n--- REFERENCIA EXACTA DE BOB (`bob spec`) ---\n");
            out.push_str(s);
            out.push('\n');
        }
        if detail_level != "draft" {
            if let Some(mats) = specs.get("bob:materials") {
                out.push_str("\n--- MATERIALES DE BOB (`bob spec materials`) ---\n");
                out.push_str(mats);
                out.push('\n');
            }
        }
    }
    if include_sculta {
        if let Some(s) = specs.get("sculta") {
            out.push_str("\n--- REFERENCIA EXACTA DE SCULTA (`sculta spec`) ---\n");
            out.push_str(s);
            out.push('\n');
        }
        if detail_level != "draft" {
            if let Some(patterns) = specs.get("sculta:patterns") {
                out.push_str("\n--- PATRONES DE ALTO DETALLE (`sculta spec --topic patterns`) ---\n");
                out.push_str(patterns);
                out.push('\n');
            }
        }
        if let Some(stdlib) = specs.get("sculta:stdlib") {
            out.push_str("\n--- MACROS MECÁNICAS DE SCULTA (`sculta spec --topic stdlib`) ---\n");
            out.push_str(stdlib);
            out.push('\n');
        }
    }
    out
}

/// Separa etiquetas `<think>...</think>` en modo streaming, enviando cualquier bloque abierto
/// a `reasoning` para no mostrar pensamiento crudo en el cuerpo visible.
fn split_think_tags_streaming(raw: &str) -> (String, String) {
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find("<think>") {
        let before = &rest[..start];
        if !before.is_empty() {
            content.push_str(before);
        }
        let after = &rest[start + "<think>".len()..];
        if let Some(end_rel) = after.find("</think>") {
            let thought = after[..end_rel].trim();
            if !thought.is_empty() {
                if !reasoning.is_empty() {
                    reasoning.push_str("\n\n");
                }
                reasoning.push_str(thought);
            }
            rest = &after[end_rel + "</think>".len()..];
        } else {
            let partial = after.trim_start();
            if !partial.is_empty() {
                if !reasoning.is_empty() {
                    reasoning.push_str("\n\n");
                }
                reasoning.push_str(partial);
            }
            return (content.trim().to_string(), reasoning);
        }
    }
    if !rest.is_empty() {
        content.push_str(rest);
    }
    (content.trim().to_string(), reasoning)
}

fn should_retry_without_reasoning(status_code: u16, has_reasoning_effort: bool) -> bool {
    status_code == 400 && has_reasoning_effort
}

#[derive(Debug, PartialEq, Eq)]
enum SseLine {
    Ignore,
    Done,
    Delta { content: String, reasoning: String },
    Error(String),
}

fn parse_sse_data_line(line: &str) -> SseLine {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return SseLine::Ignore;
    }
    let Some(payload) = trimmed.strip_prefix("data:") else {
        return SseLine::Ignore;
    };
    let data = payload.trim();
    if data.is_empty() {
        return SseLine::Ignore;
    }
    if data == "[DONE]" {
        return SseLine::Done;
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(data) else {
        return SseLine::Ignore;
    };
    if let Some(err) = val.get("error") {
        let msg = err
            .get("message")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| err.to_string());
        return SseLine::Error(msg);
    }
    let delta = &val["choices"][0]["delta"];
    let content = delta
        .get("content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let reasoning = delta
        .get("reasoning_content")
        .or_else(|| delta.get("reasoning"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if content.is_empty() && reasoning.is_empty() {
        // Algunos servidores envían `message` en lugar de `delta` dentro del stream.
        let msg = &val["choices"][0]["message"];
        let mc = msg
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let mr = msg
            .get("reasoning_content")
            .or_else(|| msg.get("reasoning"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if mc.is_empty() && mr.is_empty() {
            return SseLine::Ignore;
        }
        return SseLine::Delta {
            content: mc,
            reasoning: mr,
        };
    }
    SseLine::Delta { content, reasoning }
}

fn combine_reply(raw_content: &str, raw_reasoning: &str) -> Result<ChatReply, String> {
    let (clean_content, think_reasoning) = split_think_tags(raw_content);
    let field_r = raw_reasoning.trim();
    let reasoning = match (
        (!field_r.is_empty()).then(|| field_r.to_string()),
        think_reasoning,
    ) {
        (Some(a), Some(b)) => Some(format!("{a}\n\n{b}")),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    if clean_content.is_empty() && reasoning.is_none() {
        return Err("respuesta sin contenido".into());
    }
    Ok(ChatReply {
        content: clean_content,
        reasoning,
    })
}

fn read_sse_stream<R: BufRead>(
    mut reader: R,
    cancel_flag: &AtomicBool,
    tx: &Sender<StreamEvent>,
) -> Result<Option<ChatReply>, String> {
    let mut line = String::new();
    let mut raw_content = String::new();
    let mut raw_reasoning = String::new();
    let mut last_emit = Instant::now() - Duration::from_secs(1);

    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            return Ok(None);
        }
        line.clear();
        let read = reader.read_line(&mut line).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        match parse_sse_data_line(&line) {
            SseLine::Ignore => continue,
            SseLine::Done => break,
            SseLine::Error(msg) => return Err(msg),
            SseLine::Delta { content, reasoning } => {
                raw_content.push_str(&content);
                raw_reasoning.push_str(&reasoning);
                let should_emit = last_emit.elapsed() >= Duration::from_millis(35)
                    || content.contains("</think>");
                if should_emit {
                    let (vis_content, think_r) = split_think_tags_streaming(&raw_content);
                    let mut vis_reasoning = raw_reasoning.trim().to_string();
                    if !think_r.is_empty() {
                        if !vis_reasoning.is_empty() {
                            vis_reasoning.push_str("\n\n");
                        }
                        vis_reasoning.push_str(&think_r);
                    }
                    let _ = tx.send(StreamEvent::Progress {
                        content: vis_content,
                        reasoning: vis_reasoning,
                    });
                    last_emit = Instant::now();
                }
            }
        }
    }

    if cancel_flag.load(Ordering::Relaxed) {
        return Ok(None);
    }
    combine_reply(&raw_content, &raw_reasoning).map(Some)
}

/// Construye el cuerpo JSON de `/chat/completions`, omitiendo `reasoning_effort` si es `"auto"`.
pub fn build_request_body_with_stream(
    model: &str,
    api_messages: Vec<serde_json::Value>,
    temperature: f32,
    reasoning_effort: &str,
    stream: bool,
) -> serde_json::Value {
    let mut body = serde_json::json!({
        "model": model,
        "messages": api_messages,
        "temperature": temperature,
        "stream": stream,
    });
    let effort = reasoning_effort.trim().to_ascii_lowercase();
    if matches!(effort.as_str(), "none" | "low" | "medium" | "high" | "xhigh") {
        body["reasoning_effort"] = serde_json::Value::String(effort);
    }
    body
}

/// Construye el cuerpo JSON de `/chat/completions` en modo no-streaming.
pub fn build_request_body(
    model: &str,
    api_messages: Vec<serde_json::Value>,
    temperature: f32,
    reasoning_effort: &str,
) -> serde_json::Value {
    build_request_body_with_stream(model, api_messages, temperature, reasoning_effort, false)
}

/// Envía el historial + mensaje actual a la IA (sin contexto dinámico extra).
pub fn send(chat: &mut ChatState, settings: &Settings) {
    send_with_context(chat, settings, "");
}

/// Envía el historial + mensaje actual inyectando la referencia real de motores disponibles.
pub fn send_with_context(chat: &mut ChatState, settings: &Settings, runtime_context: &str) {
    let text = chat.input.trim().to_string();
    if chat.busy || (text.is_empty() && chat.pending_images.is_empty()) {
        return;
    }
    let mut user_parts = Vec::new();
    for img in &chat.pending_images {
        user_parts.push(ContentPart::ImageUrl {
            image_url: ImageUrl { url: img.clone() },
        });
    }
    if !text.is_empty() {
        user_parts.push(ContentPart::Text { text });
    } else {
        user_parts.push(ContentPart::Text {
            text: "Analiza la imagen adjunta y propón un modelo 3D.".into(),
        });
    }
    chat.messages.push(ChatMessage {
        role: Role::User,
        parts: user_parts,
        reasoning: None,
        is_error: false,
        is_auto: false,
    });
    chat.input.clear();
    chat.pending_images.clear();
    dispatch_request(chat, settings, runtime_context);
}

/// Envía un mensaje automático de auto-reparación o revisión visual con imagen opcional.
pub fn send_followup(
    chat: &mut ChatState,
    settings: &Settings,
    runtime_context: &str,
    text: String,
    image_data_url: Option<String>,
) {
    if chat.busy {
        return;
    }
    let mut parts = Vec::new();
    if let Some(url) = image_data_url {
        parts.push(ContentPart::ImageUrl {
            image_url: ImageUrl { url },
        });
    }
    parts.push(ContentPart::Text { text });
    chat.messages.push(ChatMessage {
        role: Role::User,
        parts,
        reasoning: None,
        is_error: false,
        is_auto: true,
    });
    dispatch_request(chat, settings, runtime_context);
}

fn compose_system_prompt(settings: &Settings, runtime_context: &str) -> String {
    let mut system = crate::settings::SYSTEM_PROMPT.to_string();
    let extra = settings.extra_instructions.trim();
    if !extra.is_empty() {
        system.push_str("\n\nPreferencias adicionales del usuario:\n");
        system.push_str(extra);
    }
    if !runtime_context.trim().is_empty() {
        system.push_str("\n\n");
        system.push_str(runtime_context.trim());
    } else if settings.engine_pref != "auto" {
        if let Some(spec) = crate::engine::engine_spec(&settings.engine_pref) {
            system.push_str(&format!(
                "\nEl usuario prefiere el motor {}: usa bloques ```{} para toda la geometría.",
                spec.display_name, spec.id
            ));
        }
    }
    system
}

/// Elimina el último mensaje de error local y reintenta la petición previa.
pub fn retry_last_error(chat: &mut ChatState, settings: &Settings, runtime_context: &str) -> bool {
    if chat.busy {
        return false;
    }
    if chat.messages.last().is_some_and(|m| m.is_error) {
        chat.messages.pop();
    }
    if !chat.messages.iter().any(|m| m.role == Role::User) {
        return false;
    }
    dispatch_request(chat, settings, runtime_context);
    true
}

fn dispatch_request(chat: &mut ChatState, settings: &Settings, runtime_context: &str) {
    chat.busy = true;
    chat.streaming_content.clear();
    chat.streaming_reasoning.clear();
    let system = compose_system_prompt(settings, runtime_context);

    let api_messages = build_api_messages(&chat.messages, &system);
    // Si Reasoning está en "auto" y el nivel de detalle es "hero", escalar a "high".
    let effective_effort = if settings.reasoning_effort == "auto" && settings.detail_level == "hero" {
        "high"
    } else {
        settings.reasoning_effort.as_str()
    };
    let body = build_request_body_with_stream(
        &settings.model,
        api_messages,
        settings.temperature,
        effective_effort,
        true,
    );
    let url = completions_url(&settings.endpoint);
    let api_key = settings.api_key.clone();

    let (tx, rx): (Sender<StreamEvent>, Receiver<StreamEvent>) = mpsc::channel();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_worker = Arc::clone(&cancel_flag);
    chat.pending = Some(rx);
    chat.cancel_flag = Some(cancel_flag);

    std::thread::spawn(move || {
        let client = match reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                if !cancel_worker.load(Ordering::Relaxed) {
                    let _ = tx.send(StreamEvent::Error(e.to_string()));
                }
                return;
            }
        };

        let send_post = |payload: &serde_json::Value| {
            let mut req = client.post(&url).json(payload);
            if !api_key.trim().is_empty() {
                req = req.bearer_auth(api_key.trim());
            }
            req.send()
        };

        let mut active_body = body;
        let mut resp = match send_post(&active_body) {
            Ok(r) => r,
            Err(e) => {
                if !cancel_worker.load(Ordering::Relaxed) {
                    let _ = tx.send(StreamEvent::Error(e.to_string()));
                }
                return;
            }
        };

        // Fallback automático: si el backend rechaza `reasoning_effort` con HTTP 400, reintentar una vez sin ese campo.
        if should_retry_without_reasoning(
            resp.status().as_u16(),
            active_body.get("reasoning_effort").is_some(),
        ) {
            let _ = resp.text();
            if let Some(obj) = active_body.as_object_mut() {
                obj.remove("reasoning_effort");
            }
            resp = match send_post(&active_body) {
                Ok(r) => r,
                Err(e) => {
                    if !cancel_worker.load(Ordering::Relaxed) {
                        let _ = tx.send(StreamEvent::Error(e.to_string()));
                    }
                    return;
                }
            };
        }

        if cancel_worker.load(Ordering::Relaxed) {
            return;
        }

        let status = resp.status();
        if !status.is_success() {
            let detail = resp.text().unwrap_or_default();
            let snippet: String = detail.trim().chars().take(400).collect();
            let msg = if snippet.is_empty() {
                format!("HTTP {status}")
            } else {
                format!("HTTP {status}: {snippet}")
            };
            let _ = tx.send(StreamEvent::Error(msg));
            return;
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if content_type.contains("application/json") {
            let res = resp
                .json::<serde_json::Value>()
                .map_err(|e| e.to_string())
                .and_then(|v| extract_assistant_reply(&v));
            if !cancel_worker.load(Ordering::Relaxed) {
                match res {
                    Ok(reply) => {
                        let _ = tx.send(StreamEvent::Done(reply));
                    }
                    Err(e) => {
                        let _ = tx.send(StreamEvent::Error(e));
                    }
                }
            }
            return;
        }

        match read_sse_stream(BufReader::new(resp), &cancel_worker, &tx) {
            Ok(Some(reply)) => {
                let _ = tx.send(StreamEvent::Done(reply));
            }
            Ok(None) => {}
            Err(e) => {
                if !cancel_worker.load(Ordering::Relaxed) {
                    let _ = tx.send(StreamEvent::Error(e));
                }
            }
        }
    });
}

fn role_str(role: Role) -> &'static str {
    match role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
    }
}

/// Codifica una imagen a data URL (base64) para el payload de vision.
pub fn image_to_data_url(bytes: &[u8], mime: &str) -> String {
    format!("data:{mime};base64,{}", base64_encode(bytes))
}

/// Codificación base64 estándar (RFC 4648) sin dependencia extra.
pub fn base64_encode(input: &[u8]) -> String {
    const CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for c in input.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = c.len();
        out.push(CHARS[(b[0] >> 2) as usize] as char);
        out.push(CHARS[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        if n > 1 {
            out.push(CHARS[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if n > 2 {
            out.push(CHARS[(b[2] & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(
            base64_encode(b"any carnal pleasure."),
            "YW55IGNhcm5hbCBwbGVhc3VyZS4="
        );
        assert_eq!(
            base64_encode(b"any carnal pleasur"),
            "YW55IGNhcm5hbCBwbGVhc3Vy"
        );
        assert_eq!(
            base64_encode(b"any carnal pleasu"),
            "YW55IGNhcm5hbCBwbGVhc3U="
        );
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn plain_text_extraction() {
        let m = ChatMessage::text(Role::User, "hola");
        assert_eq!(m.plain(), "hola");
    }

    #[test]
    fn poll_pending_idle_and_cancel() {
        let mut chat = ChatState::default();
        assert!(!poll_pending(&mut chat));
        chat.busy = true;
        cancel(&mut chat);
        assert!(!chat.busy);
        assert!(chat.pending.is_none());
    }

    #[test]
    fn completions_url_does_not_duplicate_suffix() {
        assert_eq!(
            completions_url("http://127.0.0.1:8080/v1/"),
            "http://127.0.0.1:8080/v1/chat/completions"
        );
        assert_eq!(
            completions_url("http://127.0.0.1:8080/v1/chat/completions"),
            "http://127.0.0.1:8080/v1/chat/completions"
        );
    }

    #[test]
    fn api_messages_skip_errors_and_older_images() {
        let messages = vec![
            ChatMessage {
                role: Role::User,
                parts: vec![
                    ContentPart::ImageUrl {
                        image_url: ImageUrl {
                            url: "data:image/png;base64,AAA".into(),
                        },
                    },
                    ContentPart::Text {
                        text: "primera".into(),
                    },
                ],
                reasoning: None,
                is_error: false,
                is_auto: false,
            },
            ChatMessage::error("fallo temporal"),
            ChatMessage {
                role: Role::User,
                parts: vec![
                    ContentPart::ImageUrl {
                        image_url: ImageUrl {
                            url: "data:image/png;base64,BBB".into(),
                        },
                    },
                    ContentPart::Text {
                        text: "segunda".into(),
                    },
                ],
                reasoning: None,
                is_error: false,
                is_auto: false,
            },
        ];
        let payload = build_api_messages(&messages, "sys");
        assert_eq!(payload.len(), 3); // system + 2 user (sin el error)
        let first_str = payload[1].to_string();
        assert!(!first_str.contains("AAA"));
        assert!(first_str.contains("turno anterior"));
        assert!(payload[2].to_string().contains("BBB"));
    }

    #[test]
    fn compose_system_prompt_always_uses_builtin_base_and_appends_extra() {
        let mut s = Settings::default();
        let base = compose_system_prompt(&s, "");
        assert!(base.contains("esculpe"));
        assert!(!base.contains("Preferencias adicionales"));
        s.extra_instructions = "Usa milímetros y paredes >= 2mm.".into();
        let with_extra = compose_system_prompt(&s, "CTX");
        assert!(with_extra.contains("Preferencias adicionales"));
        assert!(with_extra.contains("paredes >= 2mm"));
        assert!(with_extra.contains("CTX"));
    }

    #[test]
    fn request_body_respects_reasoning_effort() {
        let auto = build_request_body("m", vec![], 0.4, "auto");
        assert!(auto.get("reasoning_effort").is_none());
        let high = build_request_body("m", vec![], 0.4, "high");
        assert_eq!(high["reasoning_effort"], "high");
        let none = build_request_body("m", vec![], 0.4, "none");
        assert_eq!(none["reasoning_effort"], "none");
    }

    #[test]
    fn runtime_context_only_lists_available_engines_and_specs() {
        let mut specs = BTreeMap::new();
        specs.insert("bob".into(), "Bob-Pipe spec real".into());
        let ctx = build_runtime_engine_context(&["bob"], &specs, "auto");
        assert!(ctx.contains("```bob"));
        assert!(ctx.contains("Bob-Pipe spec real"));
        assert!(!ctx.contains("```blender"));
        assert!(!ctx.contains("```openscad"));

        specs.insert("sculta".into(), "Sculta spec real".into());
        specs.insert("sculta:stdlib".into(), "def cbore_hole".into());
        let ctx_sculta = build_runtime_engine_context(&["sculta"], &specs, "sculta");
        assert!(ctx_sculta.contains("def cbore_hole"));
    }

    #[test]
    fn extract_reply_handles_reasoning_field_and_think_tags() {
        let s = serde_json::json!({
            "choices": [{
                "message": {
                    "content": "hola",
                    "reasoning_content": "pensando proporciones"
                }
            }]
        });
        let r = extract_assistant_reply(&s).unwrap();
        assert_eq!(r.content, "hola");
        assert_eq!(r.reasoning.as_deref(), Some("pensando proporciones"));

        let think = serde_json::json!({
            "choices": [{
                "message": {
                    "content": "<think>paso 1</think>\n```bob\nmodelo = box(1)\n```"
                }
            }]
        });
        let rt = extract_assistant_reply(&think).unwrap();
        assert_eq!(rt.reasoning.as_deref(), Some("paso 1"));
        assert!(rt.content.starts_with("```bob"));
        assert!(!rt.content.contains("<think>"));

        let a = serde_json::json!({"choices":[{"message":{"content":[{"type":"text","text":"uno"},{"type":"text","text":"dos"}]}}]});
        assert_eq!(extract_assistant_reply(&a).unwrap().content, "uno\ndos");
        let empty = serde_json::json!({"choices":[{"message":{"content":null}}]});
        assert!(extract_assistant_reply(&empty).is_err());
    }

    #[test]
    fn sse_parser_and_stream_handle_deltas_think_and_cancel() {
        assert_eq!(parse_sse_data_line(""), SseLine::Ignore);
        assert_eq!(parse_sse_data_line(": keepalive"), SseLine::Ignore);
        assert_eq!(parse_sse_data_line("data: [DONE]"), SseLine::Done);
        assert_eq!(
            parse_sse_data_line(r#"data: {"choices":[{"delta":{"reasoning_content":"idea","content":""}}]}"#),
            SseLine::Delta {
                content: String::new(),
                reasoning: "idea".into(),
            }
        );

        let stream = "\
data: {\"choices\":[{\"delta\":{\"content\":\"<think>plan\"}}]}\n\
data: {\"choices\":[{\"delta\":{\"content\":\" ok</think>\\n```bob\\nbox(1)\\n```\"}}]}\n\
data: [DONE]\n";
        let (tx, rx) = mpsc::channel();
        let flag = AtomicBool::new(false);
        let reply = read_sse_stream(std::io::Cursor::new(stream), &flag, &tx)
            .unwrap()
            .unwrap();
        assert_eq!(reply.reasoning.as_deref(), Some("plan ok"));
        assert!(reply.content.starts_with("```bob"));
        assert!(rx.try_iter().any(|ev| matches!(ev, StreamEvent::Progress { .. })));

        let cancelled = AtomicBool::new(true);
        let (tx2, _) = mpsc::channel();
        assert!(
            read_sse_stream(std::io::Cursor::new(stream), &cancelled, &tx2)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn reasoning_retry_and_history_roundtrip() {
        assert!(should_retry_without_reasoning(400, true));
        assert!(!should_retry_without_reasoning(400, false));
        assert!(!should_retry_without_reasoning(500, true));

        let msgs = vec![
            ChatMessage {
                role: Role::User,
                parts: vec![
                    ContentPart::ImageUrl {
                        image_url: ImageUrl {
                            url: "data:image/png;base64,HEAVY".into(),
                        },
                    },
                    ContentPart::Text {
                        text: "haz una pieza".into(),
                    },
                ],
                reasoning: None,
                is_error: false,
                is_auto: false,
            },
            ChatMessage::assistant_with_reasoning("```bob\nbox(1)\n```".into(), Some("pensado".into())),
        ];
        let tmp = std::env::temp_dir().join(format!("esculpe-hist-test-{}.json", std::process::id()));
        save_history_to(&tmp, &msgs).unwrap();
        let loaded = load_history_from(&tmp);
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(loaded.len(), 2);
        assert!(!serde_json::to_string(&loaded).unwrap().contains("HEAVY"));
        assert_eq!(loaded[1].reasoning.as_deref(), Some("pensado"));
    }
}
