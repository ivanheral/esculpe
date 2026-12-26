//! Chat con IA local: cliente OpenAI-compatible (Ollama, LM Studio, etc.)
//! con adjuntos de imagen (vision) y llamada en hilo de fondo.

use std::sync::mpsc::{self, Receiver, Sender};

use serde::{Deserialize, Serialize};

use crate::settings::Settings;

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

/// Mensaje del chat.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub parts: Vec<ContentPart>,
}

impl ChatMessage {
    pub fn text(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            parts: vec![ContentPart::Text { text: text.into() }],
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
}

/// Estado del chat en la UI.
#[derive(Debug, Default)]
pub struct ChatState {
    pub messages: Vec<ChatMessage>,
    pub input: String,
    /// Imágenes adjuntas a la próxima mensaje (data URLs).
    pub pending_images: Vec<String>,
    /// Recepción de la respuesta en curso (None = idle).
    pub pending: Option<Receiver<Result<String, String>>>,
    pub busy: bool,
}

/// Recoge la respuesta si el hilo de fondo terminó. Devuelve true si había una.
pub fn poll_pending(chat: &mut ChatState) -> bool {
    if let Some(rx) = &chat.pending {
        match rx.try_recv() {
            Ok(result) => {
                chat.pending = None;
                chat.busy = false;
                match result {
                    Ok(text) => chat.messages.push(ChatMessage::text(Role::Assistant, text)),
                    Err(e) => chat.messages.push(ChatMessage::text(
                        Role::Assistant,
                        format!("⚠️ Error al contactar la IA: {e}"),
                    )),
                }
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                chat.pending = None;
                chat.busy = false;
                true
            }
        }
    } else {
        false
    }
}

/// Envía el historial + mensaje actual a la IA en un hilo de fondo.
pub fn send(chat: &mut ChatState, settings: &Settings) {
    if chat.busy || chat.input.trim().is_empty() {
        return;
    }
    let mut user_parts = Vec::new();
    for img in &chat.pending_images {
        user_parts.push(ContentPart::ImageUrl {
            image_url: ImageUrl { url: img.clone() },
        });
    }
    user_parts.push(ContentPart::Text {
        text: chat.input.trim().to_string(),
    });
    chat.messages
        .push(ChatMessage { role: Role::User, parts: user_parts });
    chat.input.clear();
    chat.pending_images.clear();
    chat.busy = true;

    let mut system = settings.system_prompt.clone();
    match settings.engine_pref.as_str() {
        "bob" => system.push_str(
            "\nEl usuario prefiere el motor BOB: usa bloques ```bob para toda la geometría compleja.",
        ),
        "sculta" => system.push_str(
            "\nEl usuario prefiere el motor SCULTA: usa bloques ```sculta para toda la geometría compleja.",
        ),
        _ => {}
    }
    let api_messages: Vec<serde_json::Value> = std::iter::once(serde_json::json!({
        "role": "system",
        "content": system,
    }))
    .chain(chat.messages.iter().map(|m| {
        let content: Vec<serde_json::Value> = m
            .parts
            .iter()
            .map(|p| match p {
                ContentPart::Text { text } => serde_json::json!({
                    "type": "text", "text": text,
                }),
                ContentPart::ImageUrl { image_url } => serde_json::json!({
                    "type": "image_url", "image_url": { "url": image_url.url },
                }),
            })
            .collect();
        // Los modelos puramente textuales aceptan mejor content como string.
        if content.len() == 1 {
            if let Some(ContentPart::Text { text }) = m.parts.first() {
                return serde_json::json!({ "role": role_str(m.role), "content": text });
            }
        }
        serde_json::json!({ "role": role_str(m.role), "content": content })
    }))
    .collect();

    let body = serde_json::json!({
        "model": settings.model,
        "messages": api_messages,
        "temperature": settings.temperature,
        "stream": false,
    });
    let url = format!("{}/chat/completions", settings.endpoint.trim_end_matches('/'));
    let api_key = settings.api_key.clone();

    type Reply = Result<String, String>;
    let (tx, rx): (Sender<Reply>, Receiver<Reply>) = mpsc::channel();
    chat.pending = Some(rx);

    std::thread::spawn(move || {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build();
        let result = match client {
            Ok(client) => {
                let mut req = client.post(&url).json(&body);
                if !api_key.is_empty() {
                    req = req.bearer_auth(api_key);
                }
                match req.send() {
                    Ok(resp) => match resp.status().is_success() {
                        true => resp
                            .json::<serde_json::Value>()
                            .map_err(|e| e.to_string())
                            .and_then(|v| {
                                v["choices"][0]["message"]["content"]
                                    .as_str()
                                    .map(str::to_string)
                                    .ok_or_else(|| "respuesta sin contenido".to_string())
                            }),
                        false => Err(format!("HTTP {}", resp.status())),
                    },
                    Err(e) => Err(e.to_string()),
                }
            }
            Err(e) => Err(e.to_string()),
        };
        let _ = tx.send(result);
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
        assert_eq!(base64_encode(b"any carnal pleasure."), "YW55IGNhcm5hbCBwbGVhc3VyZS4=");
        assert_eq!(base64_encode(b"any carnal pleasur"), "YW55IGNhcm5hbCBwbGVhc3Vy");
        assert_eq!(base64_encode(b"any carnal pleasu"), "YW55IGNhcm5hbCBwbGVhc3U=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn plain_text_extraction() {
        let m = ChatMessage::text(Role::User, "hola");
        assert_eq!(m.plain(), "hola");
    }

    #[test]
    fn poll_pending_idle() {
        let mut chat = ChatState::default();
        assert!(!poll_pending(&mut chat));
    }
}