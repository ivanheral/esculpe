//! Ajustes configurables (engranaje): endpoint de IA, modelo, prompt, tema.
//! Persistencia JSON en el directorio de datos del proyecto, escritura atómica.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Ajustes de la aplicación.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// URL base de la API OpenAI-compatible (p. ej. Ollama o LM Studio).
    pub endpoint: String,
    /// Nombre del modelo a usar.
    pub model: String,
    /// Clave API opcional (Bearer token).
    pub api_key: String,
    /// Temperatura del modelo (0.0..=2.0).
    pub temperature: f32,
    /// Esfuerzo de razonamiento para backends que lo soportan: "auto"|"none"|"low"|"high"|"xhigh".
    pub reasoning_effort: String,
    /// Instrucciones adicionales opcionales del usuario (el prompt base lo gestiona esculpe).
    pub extra_instructions: String,
    /// Formatos de exportación al guardar (glb, stl, obj).
    pub export_formats: Vec<String>,
    /// Ruta del binario sculta (vacía = búsqueda automática).
    pub sculta_path: String,
    /// Ruta del binario bob (vacía = búsqueda automática).
    pub bob_path: String,
    /// Rutas configurables para el resto de motores externos (`openscad`, `kcl`, `blender`, etc.).
    pub engine_paths: BTreeMap<String, String>,
    /// Ruta compartida del intérprete Python/venv para `build123d`, `cadquery`, `manifold` y `libfive`.
    pub python_path: String,
    /// Si es true, ejecuta automáticamente scripts Python generados por la IA (desactivado por seguridad).
    pub allow_python_exec: bool,
    /// Si es true, reenvía errores del motor al LLM para auto-corregir el script (máx. 2 intentos).
    pub auto_repair: bool,
    /// Si es true, envía una previsualización PNG de Bob/Sculta al LLM (vision) para una revisión visual.
    pub auto_vision_review: bool,
    /// Si es true, inyecta también `sculta spec --topic stdlib` (macros mecánicas watertight).
    pub include_stdlib_spec: bool,
    /// Nivel de detalle del modelado: "draft" | "standard" | "hero".
    pub detail_level: String,
    /// Motor preferido por la IA: "auto" o id del motor externo.
    pub engine_pref: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            endpoint: "http://127.0.0.1:8080/v1".into(),
            model: "swift-qwen4-35b-a3b-nvfp4".into(),
            api_key: String::new(),
            temperature: 0.4,
            reasoning_effort: "auto".into(),
            extra_instructions: String::new(),
            export_formats: vec!["glb".into(), "stl".into(), "obj".into()],
            sculta_path: String::new(),
            bob_path: String::new(),
            engine_paths: BTreeMap::new(),
            python_path: String::new(),
            allow_python_exec: false,
            auto_repair: true,
            auto_vision_review: false,
            include_stdlib_spec: true,
            detail_level: "hero".into(),
            engine_pref: "auto".into(),
        }
    }
}

/// Prompt base de persona y primitivas nativas. Las especificaciones reales de los motores
/// externos instalados (p. ej. `bob spec`, `sculta spec`) se inyectan dinámicamente al enviar.
pub const SYSTEM_PROMPT: &str = "Eres el diseñador 3D de esculpe. \
Ayudas al usuario a construir modelos 3D limpios, proporcionados y estancos (watertight). \
Si el usuario solo charla o pregunta, responde sin bloque de código. \
Si el usuario adjunta una imagen, descríbela y propón cómo modelarla. \
Para geometría muy simple sin booleanos puedes usar primitivas nativas (Y arriba, metros): \
```esculpe\n{\"actions\":[{\"op\":\"add\",\"kind\":\"cube|sphere|cylinder|cone\",\"name\":\"pieza1\",\"size\":1.0,\"height\":0.0,\"position\":[0,0,0],\"color\":[180,180,190],\"segments\":24}]}\n```\n \
Operaciones nativas: add, clear ({\"actions\":[{\"op\":\"clear\"}]}). size > 0; height >= 0 (0 = usa size); segments entre 3 y 256. \
Cuando tengas motores externos disponibles (indicados abajo con su especificación real), úsalos para sólidos, booleanos, biselados, piezas mecánicas o materiales.";

impl Settings {
    /// Devuelve la ruta personalizada del motor (`bob` y `sculta` usan sus campos heredados).
    pub fn engine_path(&self, id: &str) -> &str {
        match id {
            "bob" => &self.bob_path,
            "sculta" => &self.sculta_path,
            other => self.engine_paths.get(other).map(String::as_str).unwrap_or(""),
        }
    }

    /// Acceso mutable a la ruta personalizada del motor.
    pub fn engine_path_mut(&mut self, id: &str) -> &mut String {
        match id {
            "bob" => &mut self.bob_path,
            "sculta" => &mut self.sculta_path,
            other => self.engine_paths.entry(other.to_string()).or_default(),
        }
    }

    /// Directorio de datos de esculpe (según XDG/AppData/Roaming).
    pub fn data_dir() -> PathBuf {
        directories::ProjectDirs::from("", "", "esculpe")
            .map(|p| p.data_dir().to_path_buf())
            .unwrap_or_else(std::env::temp_dir)
    }

    fn path() -> PathBuf {
        Self::data_dir().join("settings.json")
    }

    /// Deserializa desde JSON preservando defaults para campos nuevos ausentes.
    pub fn load_from_str(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str::<Settings>(json)
    }

    /// Carga los ajustes; si no existen o son inválidos, usa los valores por defecto.
    pub fn load() -> Self {
        match std::fs::read_to_string(Self::path()) {
            Ok(content) => Self::load_from_str(&content).unwrap_or_else(|e| {
                eprintln!("esculpe: settings.json inválido ({e}); se usan valores por defecto");
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    /// Devuelve true si el endpoint usa HTTP plano hacia un host que no es loopback.
    pub fn is_insecure_remote_endpoint(&self) -> bool {
        let ep = self.endpoint.trim().to_ascii_lowercase();
        if let Some(rest) = ep.strip_prefix("http://") {
            let host = rest.split('/').next().unwrap_or("");
            let host_only = if host.starts_with('[') {
                host.split(']').next().unwrap_or("").trim_start_matches('[')
            } else {
                host.split(':').next().unwrap_or("")
            };
            return !matches!(host_only, "localhost" | "127.0.0.1" | "::1");
        }
        false
    }

    /// Guarda de forma atómica (temp + rename en el mismo directorio).
    pub fn save(&self) -> std::io::Result<()> {
        let dir = Self::data_dir();
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join("settings.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).expect("Settings serializable"))?;
        std::fs::rename(&tmp, Self::path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_roundtrip() {
        let s = Settings::default();
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.endpoint, s.endpoint);
        assert_eq!(back.export_formats, s.export_formats);
    }

    #[test]
    fn partial_legacy_json_keeps_user_values() {
        let legacy = r#"{"endpoint":"http://localhost:11434/v1","model":"qwen3","api_key":"sk-test"}"#;
        let s = Settings::load_from_str(legacy).unwrap();
        assert_eq!(s.endpoint, "http://localhost:11434/v1");
        assert_eq!(s.model, "qwen3");
        assert_eq!(s.api_key, "sk-test");
        assert_eq!(s.engine_pref, "auto");
        assert!(!s.allow_python_exec);
    }

    #[test]
    fn detects_insecure_remote_http_endpoint() {
        let mut s = Settings::default();
        assert!(!s.is_insecure_remote_endpoint());
        s.endpoint = "http://localhost:11434/v1".into();
        assert!(!s.is_insecure_remote_endpoint());
        s.endpoint = "http://[::1]:8080/v1".into();
        assert!(!s.is_insecure_remote_endpoint());
        s.endpoint = "https://api.example.com/v1".into();
        assert!(!s.is_insecure_remote_endpoint());
        s.endpoint = "http://192.168.1.50:8080/v1".into();
        assert!(s.is_insecure_remote_endpoint());
    }
}