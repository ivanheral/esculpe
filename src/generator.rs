//! Parseo de las respuestas de la IA: bloques ```esculpe {...}``` con acciones
//! de modelado, aplicadas a la escena.

use serde::Deserialize;

use crate::mesh::{PrimitiveKind, PrimitiveSpec, Scene};

/// Acción declarada por la IA.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Action {
    Add {
        kind: PrimitiveKind,
        #[serde(default = "default_name")]
        name: String,
        #[serde(default = "default_size")]
        size: f32,
        #[serde(default)]
        height: f32,
        #[serde(default = "default_position")]
        position: [f32; 3],
        #[serde(default = "default_color")]
        color: [u8; 3],
        #[serde(default = "default_segments")]
        segments: u32,
    },
    Clear,
}

fn default_name() -> String {
    "pieza".into()
}
fn default_size() -> f32 {
    1.0
}
fn default_position() -> [f32; 3] {
    [0.0, 0.0, 0.0]
}
fn default_color() -> [u8; 3] {
    [180, 180, 190]
}
fn default_segments() -> u32 {
    24
}

/// Respuesta de la IA: acciones nativas o script de un motor externo.
#[derive(Debug)]
pub enum Reply {
    Actions(Vec<Action>),
    /// (motor: "bob" | "sculta", script pipe)
    Engine(String, String),
}

/// Extrae un bloque ```<motor> ...``` (script pipe completo).
pub fn extract_fence<'a>(text: &'a str, engine: &str) -> Option<&'a str> {
    let tag = format!("```{engine}");
    let start = text.find(&tag)?;
    let after = &text[start + tag.len()..];
    let end = after.find("```")?;
    Some(after[..end].trim())
}

/// Parsea la respuesta de la IA: script de motor (bob/sculta) si lo hay, si no acciones esculpe.
pub fn parse_reply(text: &str) -> Result<Reply, String> {
    for engine in ["bob", "sculta"] {
        if let Some(script) = extract_fence(text, engine) {
            if script.is_empty() {
                return Err(format!("bloque {engine} vacío"));
            }
            return Ok(Reply::Engine(engine.to_string(), script.to_string()));
        }
    }
    Ok(Reply::Actions(parse_actions(text)?))
}

/// Extrae el JSON del bloque ```esculpe ...``` (o un JSON suelto con "actions").
pub fn extract_block(text: &str) -> Option<&str> {
    let mut rest = text;
    while let Some(start) = rest.find("```esculpe") {
        let after = &rest[start + "```esculpe".len()..];
        if let Some(end) = after.find("```") {
            return Some(after[..end].trim());
        }
        rest = &rest[start + 3..];
    }
    // Fallback: bloque JSON con clave "actions" en cualquier fence.
    let idx = text.find("{\"actions\"")?;
    // Balanceo de llaves para cerrar el objeto exterior.
    let mut depth = 0usize;
    for (i, ch) in text[idx..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[idx..idx + i + ch.len_utf8()]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Parsea acciones desde el texto de la IA. Err con mensaje legible.
pub fn parse_actions(text: &str) -> Result<Vec<Action>, String> {
    let json = extract_block(text).ok_or("la respuesta no incluye un bloque esculpe")?;
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("JSON inválido: {e}"))?;
    let actions: Vec<Action> =
        serde_json::from_value(value.get("actions").cloned().unwrap_or(value.clone()))
            .map_err(|e| format!("acciones inválidas: {e}"))?;
    Ok(actions)
}

/// Aplica las acciones a la escena. Devuelve número de primitivas añadidas.
pub fn apply(scene: &mut Scene, actions: &[Action]) -> Result<usize, String> {
    let mut added = 0;
    for action in actions {
        match action {
            Action::Clear => scene.clear(),
            Action::Add {
                kind,
                name,
                size,
                height,
                position,
                color,
                segments,
            } => {
                if *size <= 0.0 {
                    return Err(format!("size debe ser > 0 (pieza '{name}')"));
                }
                let spec = PrimitiveSpec {
                    kind: kind.clone(),
                    name: name.clone(),
                    size: *size,
                    height: *height,
                    position: *position,
                    color: *color,
                    segments: *segments,
                };
                scene.add(crate::mesh::build_primitive(&spec));
                added += 1;
            }
        }
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_esculpe_block() {
        let text = "Claro, aquí tienes:\n```esculpe\n{\"actions\":[{\"op\":\"add\",\"kind\":\"cube\",\"name\":\"base\",\"size\":2.0,\"position\":[0,0,0],\"color\":[200,50,50]}]}\n```\nlisto!";
        let actions = parse_actions(text).unwrap();
        assert_eq!(actions.len(), 1);
        let mut scene = Scene::default();
        assert_eq!(apply(&mut scene, &actions).unwrap(), 1);
        assert_eq!(scene.meshes[0].name, "base");
    }

    #[test]
    fn parses_bare_actions_array() {
        let text = "{\"actions\":[{\"op\":\"clear\"}]}";
        let actions = parse_actions(text).unwrap();
        let mut scene = Scene::default();
        scene.add(crate::mesh::build_primitive(&PrimitiveSpec::default()));
        apply(&mut scene, &actions).unwrap();
        assert!(scene.is_empty());
    }

    #[test]
    fn missing_block_is_error() {
        assert!(parse_actions("solo texto, sin modelo").is_err());
    }

    #[test]
    fn invalid_json_is_error() {
        assert!(parse_actions("```esculpe\n{no json}\n```").is_err());
    }

    #[test]
    fn engine_blocks_detected() {
        let text = "```sculta\nbox(2,2,2) | bevel(vertical, 0.2)\n```";
        match parse_reply(text).unwrap() {
            Reply::Engine(engine, script) => {
                assert_eq!(engine, "sculta");
                assert!(script.contains("bevel"));
            }
            other => panic!("se esperaba Engine, got {other:?}"),
        }
        let text = "```bob\nplate = box(1) | cut(cyl(0.3, 2))\n```";
        match parse_reply(text).unwrap() {
            Reply::Engine(engine, script) => {
                assert_eq!(engine, "bob");
                assert!(script.contains("cut"));
            }
            other => panic!("se esperaba Engine, got {other:?}"),
        }
    }

    #[test]
    fn esculpe_block_still_actions() {
        let text = "```esculpe\n{\"actions\":[{\"op\":\"add\",\"kind\":\"cube\"}]}\n```";
        assert!(matches!(parse_reply(text).unwrap(), Reply::Actions(_)));
    }

    #[test]
    fn glb_exportado_se_parsea_en_el_visor() {
        // El visor (egui_model_viewer) debe poder cargar nuestro GLB exportado.
        let mut scene = crate::mesh::Scene::default();
        let actions = parse_actions(
            "```esculpe\n{\"actions\":[{\"op\":\"add\",\"kind\":\"cube\",\"size\":1.0}]}\n```",
        )
        .unwrap();
        apply(&mut scene, &actions).unwrap();
        let glb = crate::exporter::to_glb(&scene);
        let parsed = egui_model_viewer::loader::load_glb_bytes(glb)
            .expect("el GLB exportado debe parsearse en el visor");
        assert!(!parsed.primitives.is_empty(), "el GLB debe contener primitivas");
    }

    #[test]
    fn rejects_zero_size() {
        let text = "```esculpe\n{\"actions\":[{\"op\":\"add\",\"kind\":\"sphere\",\"size\":0.0}]}\n```";
        let actions = parse_actions(text).unwrap();
        let mut scene = Scene::default();
        assert!(apply(&mut scene, &actions).is_err());
    }
}