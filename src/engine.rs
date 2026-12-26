//! Integración con motores 3D externos (Bob y Sculta), programas aparte:
//! localiza el binario y ejecuta scripts `.pipe` exportando GLB.
//!
//! Ambos son procesos separados (no se enlaza), por lo que esculpe
//! puede mantener su licencia MIT. Bob (MIT) y Sculta (GPL-3.0).

use std::path::PathBuf;
use std::process::Command;

/// Localiza el binario de un motor: override → ESCULPE_<ENGINE> → PATH → data_dir/bin.
pub fn find_binary(engine: &str, override_path: &str) -> Option<PathBuf> {
    if !override_path.trim().is_empty() {
        let p = PathBuf::from(override_path.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let env_name = format!("ESCULPE_{}", engine.to_uppercase());
    if let Ok(env) = std::env::var(env_name) {
        let p = PathBuf::from(env);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(out) = Command::new("where").args([engine]).output() {
        if out.status.success() {
            if let Some(line) = String::from_utf8_lossy(&out.stdout).lines().next() {
                let p = PathBuf::from(line.trim());
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let local = crate::settings::Settings::data_dir().join("bin");
    for name in [format!("{engine}.exe"), engine.to_string()] {
        let p = local.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Ejecuta un script pipe en el motor indicado y devuelve el GLB resultante.
/// `Err` contiene un mensaje para mostrar en el chat.
pub fn run_script(engine: &str, script: &str) -> Result<(Vec<u8>, String), String> {
    let override_path = match engine {
        "bob" => crate::settings::Settings::load().bob_path,
        _ => crate::settings::Settings::load().sculta_path,
    };
    let bin = find_binary(engine, &override_path).ok_or_else(|| {
        format!(
            "{engine} no encontrado: instala {engine} o pon el binario en PATH / \
             ESCULPE_{upper} / <datos>/bin / Ajustes",
            upper = engine.to_uppercase()
        )
    })?;

    // Script y salida a ficheros temporales; ambos motores leen .pipe de disco.
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir();
    let pipe = dir.join(format!("esculpe-{engine}-{id}.pipe"));
    let glb = dir.join(format!("esculpe-{engine}-{id}.glb"));
    std::fs::write(&pipe, script).map_err(|e| format!("no se pudo escribir el script: {e}"))?;

    let out = Command::new(&bin)
        .args(["eval", "--scene", "--out"])
        .arg(&glb)
        .arg(&pipe)
        .output()
        .map_err(|e| format!("no se pudo ejecutar {engine}: {e}"))?;

    let summary = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let _ = std::fs::remove_file(&pipe);

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let _ = std::fs::remove_file(&glb);
        return Err(format!(
            "{engine} falló: {}{}",
            if err.is_empty() { &summary } else { &err },
            if summary.is_empty() || err == summary {
                String::new()
            } else {
                format!(" / {summary}")
            }
        ));
    }
    let bytes = std::fs::read(&glb).map_err(|e| format!("no se pudo leer el GLB: {e}"))?;
    let _ = std::fs::remove_file(&glb);
    if bytes.len() < 8 || &bytes[0..4] != b"glTF" {
        return Err(format!("{engine} no devolvió un GLB válido: {summary}"));
    }
    Ok((bytes, summary))
}