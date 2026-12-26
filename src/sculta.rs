//! Integración con Sculta (motor 3D headless GPL-3.0, programa externo):
//! localiza el binario y ejecuta scripts `.pipe` exportando GLB.
//!
//! Sculta es un proceso separado (no se enlaza), por lo que esculpe
//! puede mantener su licencia MIT.

use std::path::PathBuf;
use std::process::Command;

/// Localiza el binario de sculta: override → ESCULPE_SCULTA → PATH → data_dir/bin.
pub fn find_binary() -> Option<PathBuf> {
    let override_path = crate::settings::Settings::load().sculta_path;
    if !override_path.trim().is_empty() {
        let p = PathBuf::from(override_path.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(env) = std::env::var("ESCULPE_SCULTA") {
        let p = PathBuf::from(env);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(out) = Command::new("where").args(["sculta"]).output() {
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
    for name in ["sculta.exe", "sculta"] {
        let p = local.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Ejecuta un script pipe de Sculta y devuelve el GLB resultante.
/// `Err` contiene un mensaje legible; `Ok` = (glb, resumen de sculta).
pub fn run_script(script: &str) -> Result<(Vec<u8>, String), String> {
    let bin = find_binary().ok_or_else(|| {
        "Sculta no encontrado: instala sculta (github.com/wrong-nebula/sculta) \
         o pon el binario en PATH / ESCULPE_SCULTA / <datos>/bin".to_string()
    })?;

    let dir = std::env::temp_dir();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pipe_path = dir.join(format!("esculpe-{stamp}.pipe"));
    let glb_path = dir.join(format!("esculpe-{stamp}.glb"));
    std::fs::write(&pipe_path, script).map_err(|e| format!("no se pudo escribir el .pipe: {e}"))?;

    let out = Command::new(&bin)
        .args(["eval", "--scene", "--out"])
        .arg(&glb_path)
        .arg(&pipe_path)
        .output()
        .map_err(|e| format!("no se pudo ejecutar sculta: {e}"))?;

    let _ = std::fs::remove_file(&pipe_path);

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let _ = std::fs::remove_file(&glb_path);
        return Err(format!("sculta falló: {}", err.trim()));
    }
    let glb = std::fs::read(&glb_path).map_err(|e| format!("no se pudo leer el GLB: {e}"))?;
    let _ = std::fs::remove_file(&glb_path);
    let summary = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((glb, summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_binary_returns_option() {
        // Solo se comprueba que no panique; la presencia depende de la máquina.
        let _ = find_binary();
    }
}