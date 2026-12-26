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

/// Elige el asset de release adecuado para esta plataforma.
fn pick_asset<'a>(assets: &'a [serde_json::Value], engine: &str) -> Option<&'a serde_json::Value> {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    let ok = |a: &serde_json::Value| {
        let n = a["name"].as_str().unwrap_or("").to_lowercase();
        n.starts_with(engine)
            && n.contains(os)
            && !n.contains("gpu")
            && !n.contains("fbx")
            && !n.contains("noavx")
    };
    assets
        .iter()
        .filter(|a| ok(a))
        .max_by_key(|a| {
            a["name"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .contains(arch) as u8
        })
}

/// Descarga e instala la última release del motor en <datos>/bin.
pub fn update(engine: &str) -> Result<String, String> {
    let (owner, repo) = match engine {
        "bob" => ("Bndrwe", "bob"),
        _ => ("wrong-nebula", "sculta"),
    };
    let client = reqwest::blocking::Client::builder()
        .user_agent("esculpe")
        .build()
        .map_err(|e| format!("cliente HTTP: {e}"))?;
    let rel: serde_json::Value = client
        .get(format!("https://api.github.com/repos/{owner}/{repo}/releases/latest"))
        .send()
        .map_err(|e| format!("GitHub API: {e}"))?
        .error_for_status()
        .map_err(|e| format!("GitHub API: {e}"))?
        .json()
        .map_err(|e| format!("JSON: {e}"))?;
    let tag = rel["tag_name"].as_str().unwrap_or("desconocida");
    let assets = rel["assets"].as_array().cloned().unwrap_or_default();
    let asset = pick_asset(&assets, engine).ok_or("no hay binario para esta plataforma")?;
    let name = asset["name"].as_str().unwrap_or("").to_string();
    let url = asset["browser_download_url"]
        .as_str()
        .ok_or("asset sin URL")?;
    let bytes = client
        .get(url)
        .send()
        .map_err(|e| format!("descarga: {e}"))?
        .error_for_status()
        .map_err(|e| format!("descarga: {e}"))?
        .bytes()
        .map_err(|e| format!("descarga: {e}"))?;

    let bin_dir = crate::settings::Settings::data_dir().join("bin");
    std::fs::create_dir_all(&bin_dir).map_err(|e| format!("crear <datos>/bin: {e}"))?;
    let exe_name = if cfg!(windows) {
        format!("{engine}.exe")
    } else {
        engine.to_string()
    };
    let dest = bin_dir.join(&exe_name);

    if name.ends_with(".zip") || name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        // Extraer con el tar del sistema (bsdtar en Windows/macOS maneja zip y gz).
        let dl_dir = bin_dir.join(format!("dl-{engine}"));
        let _ = std::fs::remove_dir_all(&dl_dir);
        std::fs::create_dir_all(&dl_dir).map_err(|e| format!("crear {dl_dir:?}: {e}"))?;
        let archive_path = dl_dir.join(&name);
        std::fs::write(&archive_path, &bytes).map_err(|e| format!("escribir: {e}"))?;
        let flag = if name.ends_with(".zip") { "-xf" } else { "-xzf" };
        let out = Command::new("tar")
            .args([flag, archive_path.to_str().unwrap_or(""), dl_dir.to_str().unwrap_or("")])
            .output()
            .map_err(|e| format!("tar no disponible: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "tar falló: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        // Buscar el ejecutable dentro de lo extraído.
        fn walk(
            dir: &std::path::Path,
            engine: &str,
            exclude: &str,
            found: &mut Option<std::path::PathBuf>,
        ) {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        walk(&p, engine, exclude, found);
                    } else if found.is_none() {
                        let fname =
                            p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                        if fname.starts_with(engine)
                            && !fname.ends_with(".md")
                            && !fname.ends_with(".sha256")
                            && fname != exclude
                        {
                            *found = Some(p);
                        }
                    }
                }
            }
        }
        let mut found: Option<std::path::PathBuf> = None;
        walk(&dl_dir, engine, &name.to_lowercase(), &mut found);
        let data = std::fs::read(found.ok_or("el archivo no trae el ejecutable")?)
            .map_err(|e| format!("leer ejecutable: {e}"))?;
        std::fs::write(&dest, data).map_err(|e| format!("escribir {dest:?}: {e}"))?;
        let _ = std::fs::remove_dir_all(&dl_dir);
    } else {
        std::fs::write(&dest, &bytes).map_err(|e| format!("escribir {dest:?}: {e}"))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod: {e}"))?;
    }
    Ok(format!("{engine} actualizado a {tag}"))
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