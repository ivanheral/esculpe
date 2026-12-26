//! Instalación, actualización y desinstalación real de motores externos.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::discovery::{
    candidate_names, configure_hidden_console, find_system_python, find_tool_on_path,
    managed_bin_path, managed_venv_dir, managed_venv_python,
};
use super::runners::format_cmd_error;
use super::sha256::sha256_hex;
use super::{InstallMode, engine_spec};

/// Límite máximo para descargas de binarios desde GitHub Releases (200 MiB).
const MAX_DOWNLOAD_BYTES: u64 = 200 * 1024 * 1024;

fn engine_repo(engine: &str) -> Result<(&'static str, &'static str, &'static str), String> {
    let spec = engine_spec(engine).ok_or_else(|| format!("motor no soportado: {engine}"))?;
    match spec.install_mode {
        InstallMode::GitHubRelease {
            owner,
            repo,
            asset_prefix,
        } => Ok((owner, repo, asset_prefix)),
        _ => Err(format!("'{}' no se descarga desde GitHub Releases", spec.display_name)),
    }
}

fn asset_matches_os(name_lower: &str, os_kind: &str) -> bool {
    match os_kind {
        "windows" => name_lower.contains("windows"),
        "macos" => name_lower.contains("macos") || name_lower.contains("apple-darwin"),
        _ => name_lower.contains("linux"),
    }
}

fn asset_matches_arch(name_lower: &str, is_arm64: bool) -> bool {
    if is_arm64 {
        name_lower.contains("arm64") || name_lower.contains("aarch64")
    } else {
        name_lower.contains("x86_64") || name_lower.contains("amd64")
    }
}

pub(super) fn pick_asset_for_platform<'a>(
    assets: &'a [serde_json::Value],
    asset_prefix: &str,
    os_kind: &str,
    is_arm64: bool,
) -> Option<&'a serde_json::Value> {
    let prefix = asset_prefix.to_lowercase();
    let ok = |a: &serde_json::Value| {
        let n = a["name"].as_str().unwrap_or("").to_lowercase();
        let excluded_variant = n.contains("gpu")
            || n.contains("fbx")
            || n.contains("noavx")
            || n.contains("-server-")
            || n.contains("-sandbox-")
            || n.ends_with(".sha256")
            || n.ends_with(".sha256sum")
            || n.ends_with(".md5")
            || n.ends_with(".sig")
            || n.ends_with(".asc")
            || n.ends_with(".deb")
            || n.ends_with(".rpm");
        n.starts_with(&format!("{prefix}-")) && asset_matches_os(&n, os_kind) && !excluded_variant
    };
    assets
        .iter()
        .filter(|a| ok(a))
        .max_by_key(|a| {
            let n = a["name"].as_str().unwrap_or("").to_lowercase();
            let arch_score = u8::from(asset_matches_arch(&n, is_arm64)) * 2;
            let archive_score = u8::from(
                n.ends_with(".zip")
                    || n.ends_with(".tar.gz")
                    || n.ends_with(".tgz")
                    || n.ends_with(".exe"),
            );
            arch_score + archive_score
        })
}

pub(super) fn pick_asset<'a>(
    assets: &'a [serde_json::Value],
    asset_prefix: &str,
) -> Option<&'a serde_json::Value> {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    pick_asset_for_platform(assets, asset_prefix, os, cfg!(target_arch = "aarch64"))
}

pub(super) fn pick_checksum_asset<'a>(
    assets: &'a [serde_json::Value],
    asset_name: &str,
) -> Option<&'a serde_json::Value> {
    let lower_target = asset_name.to_lowercase();
    let stem = lower_target
        .strip_suffix(".tar.gz")
        .or_else(|| lower_target.strip_suffix(".tgz"))
        .or_else(|| lower_target.strip_suffix(".zip"))
        .unwrap_or(&lower_target);
    assets.iter().find(|a| {
        let n = a["name"].as_str().unwrap_or("").to_lowercase();
        n == format!("{lower_target}.sha256")
            || n == format!("{lower_target}.sha256sum")
            || n == format!("{stem}.sha256")
            || n == "sha256sums"
            || n == "sha256sums.txt"
            || n == "checksums.txt"
    })
}

pub(super) fn parse_expected_sha256(text: &str, asset_name: &str) -> Option<String> {
    let target = asset_name.to_lowercase();
    let mut fallback: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        if let Some(fname) = parts.next() {
            let clean = fname.trim_start_matches('*').to_lowercase();
            let base = Path::new(&clean)
                .file_name()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or(clean);
            if base == target {
                return Some(hash.to_ascii_lowercase());
            }
        } else if fallback.is_none() {
            fallback = Some(hash.to_ascii_lowercase());
        }
    }
    fallback
}

pub(super) fn extract_tar_args(archive_name: &str, archive_path: &str, dest_dir: &str) -> Vec<String> {
    let flag = if archive_name.to_lowercase().ends_with(".zip") {
        "-xf"
    } else {
        "-xzf"
    };
    vec![
        flag.to_string(),
        archive_path.to_string(),
        "-C".to_string(),
        dest_dir.to_string(),
    ]
}

fn should_skip_extracted_file(fname_lower: &str, exclude_lower: &str) -> bool {
    const IGNORED_EXTS: &[&str] = &[
        ".md", ".txt", ".sha256", ".sha256sum", ".md5", ".sig", ".asc", ".pdb", ".json", ".toml",
        ".log", ".zip", ".tgz", ".gz",
    ];
    fname_lower == exclude_lower || IGNORED_EXTS.iter().any(|ext| fname_lower.ends_with(ext))
}

pub(super) fn pick_extracted_binary(dir: &Path, engine: &str, exclude: &str) -> Option<PathBuf> {
    let exact_names: Vec<String> = candidate_names(engine);
    let exclude_lower = exclude.to_lowercase();
    let mut exact: Option<PathBuf> = None;
    let mut fallback: Option<PathBuf> = None;

    fn walk(
        dir: &Path,
        engine: &str,
        exact_names: &[String],
        exclude_lower: &str,
        exact: &mut Option<PathBuf>,
        fallback: &mut Option<PathBuf>,
    ) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk(&p, engine, exact_names, exclude_lower, exact, fallback);
                continue;
            }
            let fname_lower = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            if should_skip_extracted_file(&fname_lower, exclude_lower) {
                continue;
            }
            if exact_names.iter().any(|n| n == &fname_lower) {
                *exact = Some(p);
                return;
            }
            if fallback.is_none() && fname_lower.starts_with(engine) {
                *fallback = Some(p);
            }
        }
    }

    walk(dir, engine, &exact_names, &exclude_lower, &mut exact, &mut fallback);
    exact.or(fallback)
}

/// Instala o actualiza un motor según su `InstallMode`.
pub fn install(engine: &str) -> Result<String, String> {
    let spec = engine_spec(engine).ok_or_else(|| format!("motor no soportado: {engine}"))?;
    match spec.install_mode {
        InstallMode::GitHubRelease { .. } => update(spec.id),
        InstallMode::PythonPackage { package } => install_python_package(spec.display_name, package),
        InstallMode::SystemPackage {
            winget_id,
            brew_cask,
        } => install_system_package(spec.display_name, winget_id, brew_cask),
    }
}

/// Desinstala un motor gestionado por esculpe.
pub fn uninstall(engine: &str) -> Result<String, String> {
    let spec = engine_spec(engine).ok_or_else(|| format!("motor no soportado: {engine}"))?;
    match spec.install_mode {
        InstallMode::GitHubRelease { .. } => {
            let dest = managed_bin_path(spec);
            if !dest.is_file() {
                return Err(format!(
                    "{} no está instalado en <datos>/bin (si está en PATH, bórralo desde el sistema)",
                    spec.display_name
                ));
            }
            std::fs::remove_file(&dest)
                .map_err(|e| format!("no se pudo borrar {}: {e}", dest.display()))?;
            Ok(format!("{} desinstalado", spec.display_name))
        }
        InstallMode::PythonPackage { package } => {
            uninstall_python_package(spec.display_name, package)
        }
        InstallMode::SystemPackage {
            winget_id,
            brew_cask,
        } => uninstall_system_package(spec.display_name, winget_id, brew_cask),
    }
}

fn ensure_managed_venv() -> Result<PathBuf, String> {
    let py = managed_venv_python();
    if py.is_file() {
        return Ok(py);
    }
    let venv_dir = managed_venv_dir();
    if let Some(parent) = venv_dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("crear <datos>: {e}"))?;
    }
    let mut cmd = if let Some(uv) = find_tool_on_path("uv") {
        let mut c = Command::new(uv);
        c.arg("venv").arg(&venv_dir);
        c
    } else if let Some(sys_py) = find_system_python() {
        let mut c = Command::new(sys_py);
        c.args(["-m", "venv"]).arg(&venv_dir);
        c
    } else {
        return Err("se necesita Python o uv en PATH para crear el entorno aislado".into());
    };
    configure_hidden_console(&mut cmd);
    let out = cmd.output().map_err(|e| format!("crear venv: {e}"))?;
    if !out.status.success() {
        return Err(format_cmd_error("crear venv", &out));
    }
    if !py.is_file() {
        return Err("el entorno venv se creó pero falta el ejecutable Python".into());
    }
    Ok(py)
}

fn ensure_pip_in_venv(py: &Path) -> Result<(), String> {
    let mut check = Command::new(py);
    check.args(["-m", "pip", "--version"]);
    configure_hidden_console(&mut check);
    if check.output().is_ok_and(|o| o.status.success()) {
        return Ok(());
    }
    let mut ensure = Command::new(py);
    ensure.args(["-m", "ensurepip", "--upgrade"]);
    configure_hidden_console(&mut ensure);
    let out = ensure
        .output()
        .map_err(|e| format!("pip no disponible y ensurepip falló: {e}"))?;
    if !out.status.success() {
        return Err("ni uv ni pip están disponibles en el venv aislado".into());
    }
    Ok(())
}

fn install_python_package(label: &str, package: &str) -> Result<String, String> {
    if package == "libfive" && (cfg!(windows) || cfg!(target_os = "macos")) {
        return Err(
            "libfive en PyPI solo publica wheel para Linux x86_64 Python 3.9 (en Windows/macOS requiere compilación C++ manual)"
                .into(),
        );
    }
    let py = ensure_managed_venv()?;
    let mut cmd = if let Some(uv) = find_tool_on_path("uv") {
        let mut c = Command::new(uv);
        c.args(["pip", "install", "--python"]).arg(&py).arg(package);
        c
    } else {
        ensure_pip_in_venv(&py)?;
        let mut c = Command::new(&py);
        c.args(["-m", "pip", "install", "--upgrade", package]);
        c
    };
    configure_hidden_console(&mut cmd);
    let out = cmd.output().map_err(|e| format!("instalar {label}: {e}"))?;
    if !out.status.success() {
        return Err(format_cmd_error(&format!("instalar {label}"), &out));
    }
    Ok(format!("{label} instalado en el venv de esculpe"))
}

fn uninstall_python_package(label: &str, package: &str) -> Result<String, String> {
    let py = managed_venv_python();
    if !py.is_file() {
        return Err(format!("{label} no está instalado en el venv de esculpe"));
    }
    let mut cmd = if let Some(uv) = find_tool_on_path("uv") {
        let mut c = Command::new(uv);
        c.args(["pip", "uninstall", "--python"])
            .arg(&py)
            .arg(package);
        c
    } else {
        ensure_pip_in_venv(&py)?;
        let mut c = Command::new(&py);
        c.args(["-m", "pip", "uninstall", "-y", package]);
        c
    };
    configure_hidden_console(&mut cmd);
    let out = cmd
        .output()
        .map_err(|e| format!("desinstalar {label}: {e}"))?;
    if !out.status.success() {
        return Err(format_cmd_error(&format!("desinstalar {label}"), &out));
    }
    Ok(format!("{label} desinstalado"))
}

pub(super) fn is_winget_already_up_to_date(code: Option<i32>, combined_lower: &str) -> bool {
    const UPDATE_NOT_APPLICABLE: i32 = -1978335189; // 0x8A15002B
    const ALREADY_INSTALLED: i32 = -1978335135; // 0x8A150061
    matches!(code, Some(UPDATE_NOT_APPLICABLE | ALREADY_INSTALLED))
        || combined_lower.contains("no se ha encontrado ninguna actualización")
        || combined_lower.contains("no hay versiones más recientes")
        || combined_lower.contains("no applicable update found")
        || combined_lower.contains("no available upgrade found")
        || combined_lower.contains("no newer package versions")
        || combined_lower.contains("already installed")
}

fn install_system_package(label: &str, winget_id: &str, brew_cask: &str) -> Result<String, String> {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("winget");
        c.args([
            "install",
            "--id",
            winget_id,
            "-e",
            "--accept-source-agreements",
            "--accept-package-agreements",
            "--silent",
        ]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("brew");
        c.args(["install", "--cask", brew_cask]);
        c
    } else {
        return Err(format!(
            "en Linux instala {label} con tu gestor de paquetes (p. ej. apt/dnf)"
        ));
    };
    configure_hidden_console(&mut cmd);
    let out = cmd.output().map_err(|e| format!("instalar {label}: {e}"))?;
    if !out.status.success() {
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
        .to_lowercase();
        if cfg!(windows) && is_winget_already_up_to_date(out.status.code(), &combined) {
            return Ok(format!("{label} ya está instalado y actualizado"));
        }
        return Err(format_cmd_error(&format!("instalar {label}"), &out));
    }
    Ok(format!("{label} instalado"))
}

fn uninstall_system_package(
    label: &str,
    winget_id: &str,
    brew_cask: &str,
) -> Result<String, String> {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("winget");
        c.args(["uninstall", "--id", winget_id, "-e", "--silent"]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("brew");
        c.args(["uninstall", "--cask", brew_cask]);
        c
    } else {
        return Err(format!(
            "en Linux desinstala {label} con tu gestor de paquetes (p. ej. apt/dnf)"
        ));
    };
    configure_hidden_console(&mut cmd);
    let out = cmd
        .output()
        .map_err(|e| format!("desinstalar {label}: {e}"))?;
    if !out.status.success() {
        return Err(format_cmd_error(&format!("desinstalar {label}"), &out));
    }
    Ok(format!("{label} desinstalado"))
}

/// Descarga con límite explícito de tamaño para evitar agotar RAM.
fn download_bounded(
    client: &reqwest::blocking::Client,
    url: &str,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("descarga: {e}"))?
        .error_for_status()
        .map_err(|e| format!("descarga: {e}"))?;
    if let Some(len) = resp.content_length() {
        if len > max_bytes {
            return Err(format!(
                "descarga rechazada: tamaño ({len} bytes) supera {} MiB",
                max_bytes / (1024 * 1024)
            ));
        }
    }
    let mut buf = Vec::new();
    resp.take(max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("descarga: {e}"))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "descarga rechazada: supera el límite de {} MiB",
            max_bytes / (1024 * 1024)
        ));
    }
    Ok(buf)
}

/// Descarga e instala la última release de un motor GitHub en `<datos>/bin` de forma atómica.
pub fn update(engine: &str) -> Result<String, String> {
    let spec = engine_spec(engine).ok_or_else(|| format!("motor no soportado: {engine}"))?;
    let (owner, repo, asset_prefix) = engine_repo(spec.id)?;
    let api_client = reqwest::blocking::Client::builder()
        .user_agent("esculpe")
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("cliente HTTP: {e}"))?;
    let dl_client = reqwest::blocking::Client::builder()
        .user_agent("esculpe")
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| format!("cliente HTTP: {e}"))?;

    let rel: serde_json::Value = api_client
        .get(format!(
            "https://api.github.com/repos/{owner}/{repo}/releases/latest"
        ))
        .send()
        .map_err(|e| format!("GitHub API: {e}"))?
        .error_for_status()
        .map_err(|e| format!("GitHub API: {e}"))?
        .json()
        .map_err(|e| format!("JSON: {e}"))?;
    let tag = rel["tag_name"].as_str().unwrap_or("desconocida");
    let assets = rel["assets"].as_array().cloned().unwrap_or_default();
    let asset = pick_asset(&assets, asset_prefix).ok_or("no hay binario para esta plataforma")?;
    let name = asset["name"].as_str().unwrap_or("").to_string();
    let url = asset["browser_download_url"]
        .as_str()
        .ok_or("asset sin URL")?;
    let bytes = download_bounded(&dl_client, url, MAX_DOWNLOAD_BYTES)?;

    let mut verified_note = " (sin checksum en el release)";
    if let Some(cs_asset) = pick_checksum_asset(&assets, &name) {
        if let Some(cs_url) = cs_asset["browser_download_url"].as_str() {
            let cs_text = api_client
                .get(cs_url)
                .send()
                .map_err(|e| format!("checksum: {e}"))?
                .error_for_status()
                .map_err(|e| format!("checksum: {e}"))?
                .text()
                .map_err(|e| format!("checksum: {e}"))?;
            if let Some(expected) = parse_expected_sha256(&cs_text, &name) {
                let actual = sha256_hex(&bytes);
                if actual != expected {
                    return Err(format!(
                        "checksum SHA-256 no coincide (esperado {expected}, obtenido {actual})"
                    ));
                }
                verified_note = " (SHA-256 verificado)";
            }
        }
    }

    let dest = managed_bin_path(spec);
    let bin_dir = dest.parent().ok_or("ruta de binario inválida")?;
    std::fs::create_dir_all(bin_dir).map_err(|e| format!("crear <datos>/bin: {e}"))?;
    let exe_name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(asset_prefix);
    let tmp_dest = bin_dir.join(format!("{exe_name}.tmp"));

    let lower = name.to_lowercase();
    if lower.ends_with(".zip") || lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        let dl_dir = bin_dir.join(format!("dl-{}-{}", spec.id, std::process::id()));
        let _ = std::fs::remove_dir_all(&dl_dir);
        std::fs::create_dir_all(&dl_dir).map_err(|e| format!("crear {dl_dir:?}: {e}"))?;
        let archive_path = dl_dir.join(&name);
        std::fs::write(&archive_path, &bytes).map_err(|e| format!("escribir: {e}"))?;

        let args = extract_tar_args(
            &name,
            archive_path.to_str().ok_or("ruta de archivo inválida")?,
            dl_dir.to_str().ok_or("ruta de extracción inválida")?,
        );
        let mut cmd = Command::new("tar");
        cmd.args(&args);
        configure_hidden_console(&mut cmd);
        let out = cmd
            .output()
            .map_err(|e| format!("tar no disponible: {e}"))?;
        if !out.status.success() {
            let _ = std::fs::remove_dir_all(&dl_dir);
            return Err(format!(
                "tar falló: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }

        let Some(found_path) = pick_extracted_binary(&dl_dir, asset_prefix, &name) else {
            let _ = std::fs::remove_dir_all(&dl_dir);
            return Err("el archivo no trae el ejecutable".into());
        };
        let data = std::fs::read(&found_path).map_err(|e| format!("leer ejecutable: {e}"))?;
        std::fs::write(&tmp_dest, data).map_err(|e| format!("escribir {tmp_dest:?}: {e}"))?;
        let _ = std::fs::remove_dir_all(&dl_dir);
    } else {
        std::fs::write(&tmp_dest, &bytes).map_err(|e| format!("escribir {tmp_dest:?}: {e}"))?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp_dest, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod: {e}"))?;
    }
    if let Err(e) = std::fs::rename(&tmp_dest, &dest) {
        let _ = std::fs::remove_file(&tmp_dest);
        return Err(format!("instalar {dest:?}: {e}"));
    }
    Ok(format!("{} instalado/actualizado a {tag}{verified_note}", spec.display_name))
}
