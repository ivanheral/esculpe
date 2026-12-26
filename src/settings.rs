//! Ajustes configurables (engranaje): endpoint de IA, modelo, prompt, tema.
//! Persistencia JSON en el directorio de datos del proyecto, escritura atómica.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Ajustes de la aplicación.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    /// URL base de la API OpenAI-compatible (p. ej. Ollama o LM Studio).
    pub endpoint: String,
    /// Nombre del modelo a usar.
    pub model: String,
    /// Clave API opcional (Bearer token).
    pub api_key: String,
    pub temperature: f32,
    /// Prompt de sistema que instruye a la IA a generar acciones de modelado.
    pub system_prompt: String,
    /// Tema: "dark" o "light".
    pub theme: String,
    /// Formatos de exportación al guardar (glb, stl, obj).
    pub export_formats: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            endpoint: "http://127.0.0.1:8080/v1".into(),
            model: "swift-qwen4-35b-a3b-nvfp4".into(),
            api_key: String::new(),
            temperature: 0.7,
            system_prompt: SYSTEM_PROMPT.into(),
            theme: "dark".into(),
            export_formats: vec!["glb".into(), "stl".into(), "obj".into()],
        }
    }
}

/// Prompt de sistema: la IA debe responder con un bloque JSON de acciones.
pub const SYSTEM_PROMPT: &str = "Eres el motor de modelado 3D de esculpe. \
Ayudas al usuario a construir modelos 3D con primitivas. \
Cuando el usuario pida crear/modificar geometría, responde con texto breve Y un bloque de código así: \
```esculpe\n{\"actions\":[{\"op\":\"add\",\"kind\":\"cube|sphere|cylinder|cone\",\"name\":\"pieza1\",\"size\":1.0,\"height\":0.0,\"position\":[0,0,0],\"color\":[180,180,190],\"segments\":24}]}\n```\n \
Operaciones: add (añadir primitiva), clear (vaciar la escena: {\"actions\":[{\"op\":\"clear\"}]}). \
size = arista/radio; height solo para cylinder/cone (0 = usa size); position = [x,y,z]; color = RGB 0-255; segments = subdivisión (opcional). \
Si el usuario solo charla o pregunta, responde sin bloque esculpe. \
Si el usuario adjunta una imagen, descríbela y propón cómo modelarla con primitivas.";

impl Settings {
    /// Directorio de datos de esculpe (según XDG/AppData/Roaming).
    pub fn data_dir() -> PathBuf {
        directories::ProjectDirs::from("", "", "esculpe")
            .map(|p| p.data_dir().to_path_buf())
            .unwrap_or_else(std::env::temp_dir)
    }

    fn path() -> PathBuf {
        Self::data_dir().join("settings.json")
    }

    /// Carga los ajustes; si no existen o son inválidos, usa los valores por defecto.
    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
            .unwrap_or_default()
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
}