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

/// Tags de bloques fence reconocidos para motores externos (incluye alias).
pub const ENGINE_FENCE_TAGS: &[&str] = &[
    "bob",
    "sculta",
    "openscad",
    "scad",
    "build123d",
    "b123d",
    "cadquery",
    "cq",
    "kcl",
    "zoo",
    "blender",
    "bpy",
    "manifold",
    "manifold3d",
    "libfive",
];

/// Alias genéricos de fallback cuando el modelo usa fences pipe sin nombre explícito de motor.
const PIPE_FALLBACK_TAGS: &[&str] = &["bob-pipe", "sculta-pipe", "pipe"];

/// Localiza todos los bloques fence Markdown ```<tag> al inicio de línea (insensible a mayúsculas).
/// Devuelve `(start, end_exclusive, content)` para cada coincidencia.
fn find_all_fence_blocks<'a>(text: &'a str, tag: &str) -> Vec<(usize, usize, &'a str)> {
    let tag_lower = tag.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut offset = 0usize;
    while offset < text.len() {
        let line_end = text[offset..]
            .find('\n')
            .map(|i| offset + i + 1)
            .unwrap_or(text.len());
        let raw_line = &text[offset..line_end];
        let trimmed = raw_line.trim_start();
        if let Some(after_ticks) = trimmed.strip_prefix("```") {
            let token_len = after_ticks
                .find(['\n', '\r', ' ', '\t'])
                .unwrap_or(after_ticks.len());
            let token = &after_ticks[..token_len];
            if token.eq_ignore_ascii_case(&tag_lower) {
                let content_start = line_end;
                let mut scan = content_start;
                let mut closed = None;
                while scan < text.len() {
                    let next_end = text[scan..]
                        .find('\n')
                        .map(|i| scan + i + 1)
                        .unwrap_or(text.len());
                    if text[scan..next_end].trim_start().starts_with("```") {
                        closed = Some((scan, next_end));
                        break;
                    }
                    scan = next_end;
                }
                if let Some((close_start, close_end)) = closed {
                    found.push((offset, close_end, text[content_start..close_start].trim()));
                    offset = close_end;
                    continue;
                }
            }
        }
        offset = line_end;
    }
    found
}

/// Extrae un bloque ```<motor> ...``` (si hay varios del mismo tag, prefiere el último no vacío).
pub fn extract_fence<'a>(text: &'a str, engine: &str) -> Option<&'a str> {
    let blocks = find_all_fence_blocks(text, engine);
    blocks
        .iter()
        .rev()
        .find(|(_, _, content)| !content.is_empty())
        .or_else(|| blocks.first())
        .map(|(_, _, content)| *content)
}

fn resolve_pipe_fallback_tag(tag: &str, engine_pref: &str) -> &'static str {
    match tag {
        "sculta-pipe" => "sculta",
        "bob-pipe" => "bob",
        _ => match crate::engine::canonical_engine_id(engine_pref) {
            Some("sculta") => "sculta",
            _ => "bob",
        },
    }
}

/// Localiza el bloque principal (`esculpe`, motores externos o alias fallback `pipe`).
/// Si el mismo motor aparece varias veces (p. ej. borrador + corrección), devuelve el último bloque no vacío.
/// Si aparecen motores distintos, respeta el orden del primero en el texto.
pub fn find_primary_fence<'a>(
    text: &'a str,
    engine_pref: &str,
) -> Option<(&'static str, usize, usize, &'a str)> {
    let mut candidates: Vec<(usize, usize, &'static str, &'a str)> = Vec::new();
    for tag in ENGINE_FENCE_TAGS {
        if let Some(canon) = crate::engine::canonical_engine_id(tag) {
            for (start, end, content) in find_all_fence_blocks(text, tag) {
                candidates.push((start, end, canon, content));
            }
        }
    }
    for (start, end, content) in find_all_fence_blocks(text, "esculpe") {
        candidates.push((start, end, "esculpe", content));
    }
    if candidates.is_empty() {
        for tag in PIPE_FALLBACK_TAGS {
            let canon = resolve_pipe_fallback_tag(tag, engine_pref);
            for (start, end, content) in find_all_fence_blocks(text, tag) {
                candidates.push((start, end, canon, content));
            }
        }
    }
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|(start, _, _, _)| *start);
    let chosen_tag = candidates[0].2;
    let same_tag_last = candidates
        .iter()
        .rev()
        .find(|(_, _, tag, content)| *tag == chosen_tag && !content.is_empty())
        .or_else(|| candidates.first())?;
    Some((same_tag_last.2, same_tag_last.0, same_tag_last.1, same_tag_last.3))
}

/// Localiza el primer bloque de motor externo presente en el texto: `(engine_id, start, end_exclusive, code)`.
pub fn find_first_engine_fence(text: &str) -> Option<(&'static str, usize, usize, &str)> {
    let (tag, start, end, code) = find_primary_fence(text, "auto")?;
    if tag == "esculpe" {
        return None;
    }
    Some((tag, start, end, code))
}

/// Separa la prosa de la respuesta y el bloque de código principal (case-insensitive y sin duplicar lógica en la UI).
pub fn split_code_fence(text: &str, engine_pref: &str) -> (String, Option<(String, String)>) {
    let Some((tag, start, end, code)) = find_primary_fence(text, engine_pref) else {
        return (text.to_string(), None);
    };
    let before = text[..start].trim();
    let after = text[end..].trim();
    let mut prose = String::new();
    if !before.is_empty() {
        prose.push_str(before);
    }
    if !after.is_empty() {
        if !prose.is_empty() {
            prose.push_str("\n\n");
        }
        prose.push_str(after);
    }
    (prose, Some((tag.to_string(), code.to_string())))
}

/// Parsea la respuesta de la IA respetando la preferencia de motor para alias `pipe`.
pub fn parse_reply_with_pref(text: &str, engine_pref: &str) -> Result<Reply, String> {
    if let Some((tag, _, _, content)) = find_primary_fence(text, engine_pref) {
        if tag == "esculpe" {
            return Ok(Reply::Actions(parse_actions_from_json(content)?));
        }
        if content.is_empty() {
            return Err(format!("bloque {tag} vacío"));
        }
        return Ok(Reply::Engine(tag.to_string(), content.to_string()));
    }

    Ok(Reply::Actions(parse_actions(text)?))
}

/// Parsea la respuesta de la IA con preferencia por defecto `"auto"`.
pub fn parse_reply(text: &str) -> Result<Reply, String> {
    parse_reply_with_pref(text, "auto")
}

/// Localiza el cierre de un objeto JSON balanceando llaves e ignorando contenido dentro de strings.
fn find_balanced_object(input: &str) -> Option<&str> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (i, ch) in input.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(&input[..i + ch.len_utf8()]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Extrae el JSON del bloque ```esculpe ...``` (o un JSON suelto con clave "actions").
pub fn extract_block(text: &str) -> Option<&str> {
    if let Some(content) = extract_fence(text, "esculpe") {
        return Some(content);
    }
    // Fallback: objeto JSON con clave "actions" tolerando espacios/saltos de línea.
    for (idx, _) in text.match_indices('{') {
        if let Some(obj) = find_balanced_object(&text[idx..]) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(obj) {
                if val.get("actions").is_some() {
                    return Some(obj);
                }
            }
        }
    }
    None
}

fn parse_actions_from_json(json: &str) -> Result<Vec<Action>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("JSON inválido: {e}"))?;
    let actions: Vec<Action> =
        serde_json::from_value(value.get("actions").cloned().unwrap_or(value))
            .map_err(|e| format!("acciones inválidas: {e}"))?;
    Ok(actions)
}

/// Parsea acciones desde el texto de la IA. Err con mensaje legible.
pub fn parse_actions(text: &str) -> Result<Vec<Action>, String> {
    let json = extract_block(text).ok_or("la respuesta no incluye un bloque esculpe")?;
    parse_actions_from_json(json)
}

/// Aplica las acciones de forma transaccional a la escena. Devuelve número de primitivas añadidas.
pub fn apply(scene: &mut Scene, actions: &[Action]) -> Result<usize, String> {
    let mut working = scene.clone();
    let mut added = 0;
    for action in actions {
        match action {
            Action::Clear => working.clear(),
            Action::Add {
                kind,
                name,
                size,
                height,
                position,
                color,
                segments,
            } => {
                if !size.is_finite() || *size <= 0.0 {
                    return Err(format!("size debe ser un número finito > 0 (pieza '{name}')"));
                }
                if !height.is_finite() || *height < 0.0 {
                    return Err(format!("height debe ser un número finito >= 0 (pieza '{name}')"));
                }
                if !position.iter().all(|c| c.is_finite()) {
                    return Err(format!("position contiene valores no finitos (pieza '{name}')"));
                }
                if *segments < crate::mesh::MIN_SEGMENTS || *segments > crate::mesh::MAX_SEGMENTS {
                    return Err(format!(
                        "segments debe estar entre {} y {} (pieza '{name}')",
                        crate::mesh::MIN_SEGMENTS,
                        crate::mesh::MAX_SEGMENTS
                    ));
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
                working.add(crate::mesh::build_primitive(&spec));
                added += 1;
            }
        }
    }
    *scene = working;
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
    fn recognizes_all_new_engine_fences_and_aliases() {
        let cases = [
            ("openscad", "cube([1,1,1]);", "openscad"),
            ("scad", "sphere(1);", "openscad"),
            ("OpenSCAD", "cylinder(h=2, r=1);", "openscad"),
            ("build123d", "result = Box(1,1,1)", "build123d"),
            ("cadquery", "result = cq.Workplane('XY').box(1,1,1)", "cadquery"),
            ("cq", "result = cq.Workplane('XY').box(1,1,1)", "cadquery"),
            ("kcl", "part = startSketchAt([0,0])", "kcl"),
            ("zoo", "part = startSketchAt([0,0])", "kcl"),
            ("blender", "bpy.ops.mesh.primitive_cube_add()", "blender"),
            ("bpy", "bpy.ops.mesh.primitive_cube_add()", "blender"),
            ("manifold", "result = m3d.Manifold.cube([1,1,1])", "manifold"),
            ("libfive", "result = sphere(1)", "libfive"),
        ];
        for (tag, code, expected_id) in cases {
            let reply = format!("Mira:\n```{tag}\n{code}\n```\nFin");
            match parse_reply(&reply).unwrap() {
                Reply::Engine(engine, body) => {
                    assert_eq!(engine, expected_id, "tag={tag}");
                    assert_eq!(body, code);
                }
                other => panic!("se esperaba Engine({expected_id}), got {other:?}"),
            }
        }
    }

    #[test]
    fn rejects_zero_size() {
        let text = "```esculpe\n{\"actions\":[{\"op\":\"add\",\"kind\":\"sphere\",\"size\":0.0}]}\n```";
        let actions = parse_actions(text).unwrap();
        let mut scene = Scene::default();
        assert!(apply(&mut scene, &actions).is_err());
    }

    #[test]
    fn ignores_prefix_mismatch_fences_and_respects_order() {
        let text = "Nota: no uses ```bob2.\n```sculta\nbox(1,1,1)\n```\nLuego ```bob\nbox(2,2,2)\n```";
        match parse_reply(text).unwrap() {
            Reply::Engine(engine, _) => assert_eq!(engine, "sculta"),
            other => panic!("se esperaba sculta primero, got {other:?}"),
        }
        assert!(extract_fence("```bob2\nbox(1)\n```", "bob").is_none());
    }

    #[test]
    fn parses_spaced_json_and_braces_in_strings() {
        let text = "Aquí:\n{ \"actions\": [ { \"op\": \"add\", \"kind\": \"cube\", \"name\": \"a}b{c\" } ] }";
        let actions = parse_actions(text).unwrap();
        let mut scene = Scene::default();
        assert_eq!(apply(&mut scene, &actions).unwrap(), 1);
        assert_eq!(scene.meshes[0].name, "a}b{c");
    }

    #[test]
    fn apply_is_transactional_and_validates_bounds() {
        let mut scene = Scene::default();
        scene.add(crate::mesh::build_primitive(&PrimitiveSpec::default()));
        // La segunda acción excede MAX_SEGMENTS: la escena original no debe alterarse.
        let bad = "```esculpe\n{\"actions\":[{\"op\":\"clear\"},{\"op\":\"add\",\"kind\":\"sphere\",\"segments\":99999}]}\n```";
        let actions = parse_actions(bad).unwrap();
        assert!(apply(&mut scene, &actions).is_err());
        assert_eq!(scene.meshes.len(), 1);

        let nan_action = vec![Action::Add {
            kind: PrimitiveKind::Cube,
            name: "nan".into(),
            size: f32::NAN,
            height: 0.0,
            position: [0.0; 3],
            color: [100, 100, 100],
            segments: 16,
        }];
        assert!(apply(&mut scene, &nan_action).is_err());

        let neg_h = vec![Action::Add {
            kind: PrimitiveKind::Cylinder,
            name: "neg".into(),
            size: 1.0,
            height: -2.0,
            position: [0.0; 3],
            color: [100, 100, 100],
            segments: 16,
        }];
        assert!(apply(&mut scene, &neg_h).is_err());
    }

    #[test]
    fn prefers_last_nonempty_block_for_same_engine_and_pipe_fallbacks() {
        let repeated = "Borrador:\n```bob\nbox(1)\n```\nFinal:\n```bob\nplate = box(2,2,0.2)\n```";
        match parse_reply(repeated).unwrap() {
            Reply::Engine(eng, code) => {
                assert_eq!(eng, "bob");
                assert!(code.contains("plate"));
            }
            other => panic!("se esperaba Engine(bob), got {other:?}"),
        }

        let pipe = "```pipe\nbody = box(1)\n```";
        match parse_reply_with_pref(pipe, "sculta").unwrap() {
            Reply::Engine(eng, _) => assert_eq!(eng, "sculta"),
            other => panic!("se esperaba Engine(sculta), got {other:?}"),
        }
        match parse_reply_with_pref("```bob-pipe\nbody = box(1)\n```", "sculta").unwrap() {
            Reply::Engine(eng, _) => assert_eq!(eng, "bob"),
            other => panic!("se esperaba Engine(bob), got {other:?}"),
        }

        let (prose, code) = split_code_fence("Hola\n```ESCULPE\n{\"actions\":[]}\n```\nAdiós", "auto");
        assert_eq!(prose, "Hola\n\nAdiós");
        assert_eq!(code.unwrap().0, "esculpe");
    }
}