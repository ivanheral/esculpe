//! Localización multiplataforma de binarios, entornos Python aislados y rutas estándar.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::{EngineKind, EngineSpec, InstallMode, engine_spec};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) fn configure_hidden_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

pub(crate) fn candidate_names(bin_name: &str) -> Vec<String> {
    if cfg!(windows) {
        vec![format!("{bin_name}.exe"), bin_name.to_string()]
    } else {
        vec![bin_name.to_string(), format!("{bin_name}.exe")]
    }
}

#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_file()
        && std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

fn find_in_dir(dir: &Path, bin_name: &str) -> Option<PathBuf> {
    for name in candidate_names(bin_name) {
        let p = dir.join(name);
        if is_executable_file(&p) {
            return Some(p);
        }
    }
    None
}

pub(crate) fn managed_venv_dir() -> PathBuf {
    crate::settings::Settings::data_dir().join("venv")
}

pub(crate) fn managed_venv_python() -> PathBuf {
    if cfg!(windows) {
        managed_venv_dir().join("Scripts").join("python.exe")
    } else {
        managed_venv_dir().join("bin").join("python")
    }
}

pub(crate) fn managed_bin_path(spec: &EngineSpec) -> PathBuf {
    let bin_name = spec.binaries.first().copied().unwrap_or(spec.id);
    let exe_name = if cfg!(windows) {
        format!("{bin_name}.exe")
    } else {
        bin_name.to_string()
    };
    crate::settings::Settings::data_dir().join("bin").join(exe_name)
}

pub(crate) fn python_has_module(py_bin: &Path, module: &str) -> bool {
    let probe = format!(
        "import importlib.util, sys; sys.exit(0 if importlib.util.find_spec('{module}') else 1)"
    );
    let mut cmd = Command::new(py_bin);
    cmd.args(["-c", &probe]);
    configure_hidden_console(&mut cmd);
    cmd.output().is_ok_and(|out| out.status.success())
}

pub(crate) fn find_tool_on_path(name: &str) -> Option<PathBuf> {
    let path_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|raw| std::env::split_paths(&raw).collect())
        .unwrap_or_default();
    for dir in path_dirs {
        if let Some(found) = find_in_dir(&dir, name) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn find_system_python() -> Option<PathBuf> {
    let path_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|raw| std::env::split_paths(&raw).collect())
        .unwrap_or_default();
    let names: &[&str] = if cfg!(windows) {
        &["python", "python3", "py"]
    } else {
        &["python3", "python"]
    };
    for name in names {
        for dir in &path_dirs {
            if let Some(found) = find_in_dir(dir, name) {
                return Some(found);
            }
        }
    }
    None
}

fn resolve_python(override_path: &str, shared_python_path: &str) -> Option<PathBuf> {
    for candidate in [override_path.trim(), shared_python_path.trim()] {
        if !candidate.is_empty() {
            let p = PathBuf::from(candidate);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Ok(env) = std::env::var("ESCULPE_PYTHON") {
        let p = PathBuf::from(env.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let venv_py = managed_venv_python();
    if venv_py.is_file() {
        return Some(venv_py);
    }
    find_system_python()
}

pub(crate) fn find_binary_in_dirs(
    engine: &str,
    override_path: &str,
    env_path: Option<&str>,
    path_dirs: &[PathBuf],
    local_bin_dir: &Path,
) -> Option<PathBuf> {
    let spec = engine_spec(engine)?;
    if !override_path.trim().is_empty() {
        let p = PathBuf::from(override_path.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(env) = env_path {
        let p = PathBuf::from(env.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    for bin_name in spec.binaries {
        for dir in path_dirs {
            if let Some(found) = find_in_dir(dir, bin_name) {
                return Some(found);
            }
        }
        if let Some(found) = find_in_dir(local_bin_dir, bin_name) {
            return Some(found);
        }
    }
    None
}

fn find_standard_install(engine: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let pf = std::env::var_os("ProgramFiles").map(PathBuf::from);
        let pf86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        match engine {
            "openscad" => {
                let mut candidates = Vec::new();
                for root in [pf.as_ref(), pf86.as_ref()].into_iter().flatten() {
                    candidates.push(root.join("OpenSCAD").join("openscad.exe"));
                    candidates.push(root.join("OpenSCAD (Nightly)").join("openscad.exe"));
                }
                if let Some(l) = &local {
                    candidates.push(l.join("Programs").join("OpenSCAD").join("openscad.exe"));
                }
                return candidates.into_iter().find(|p| p.is_file());
            }
            "blender" => {
                let mut found: Vec<PathBuf> = Vec::new();
                for root in [
                    pf.as_ref().map(|r| r.join("Blender Foundation")),
                    local
                        .as_ref()
                        .map(|r| r.join("Programs").join("Blender Foundation")),
                ]
                .into_iter()
                .flatten()
                {
                    if let Ok(entries) = std::fs::read_dir(&root) {
                        for e in entries.flatten() {
                            let exe = e.path().join("blender.exe");
                            if exe.is_file() {
                                found.push(exe);
                            }
                        }
                    }
                }
                found.sort_by(|a, b| b.cmp(a));
                return found.into_iter().next();
            }
            _ => {}
        }
    }
    #[cfg(target_os = "macos")]
    {
        let candidates: &[&str] = match engine {
            "openscad" => &[
                "/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD",
                "/Applications/OpenSCAD-2021.01.app/Contents/MacOS/OpenSCAD",
            ],
            "blender" => &["/Applications/Blender.app/Contents/MacOS/Blender"],
            _ => &[],
        };
        for c in candidates {
            let p = PathBuf::from(c);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        let candidates: &[&str] = match engine {
            "openscad" => &["/usr/bin/openscad", "/snap/bin/openscad"],
            "blender" => &["/usr/bin/blender", "/snap/bin/blender"],
            _ => &[],
        };
        for c in candidates {
            let p = PathBuf::from(c);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let _ = engine;
    None
}

/// Localiza el binario de un motor CLI (para motores Python devuelve el intérprete Python).
pub fn find_binary(engine: &str, override_path: &str) -> Option<PathBuf> {
    find_binary_with_python(engine, override_path, "")
}

/// Localiza el ejecutable teniendo en cuenta Python compartido y rutas estándar.
pub fn find_binary_with_python(
    engine: &str,
    override_path: &str,
    shared_python_path: &str,
) -> Option<PathBuf> {
    let spec = engine_spec(engine)?;
    if matches!(spec.kind, EngineKind::Python { .. }) {
        return resolve_python(override_path, shared_python_path);
    }
    let env_name = format!("ESCULPE_{}", spec.id.to_uppercase());
    let env_val = std::env::var(env_name).ok();
    let path_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|raw| std::env::split_paths(&raw).collect())
        .unwrap_or_default();
    let local = crate::settings::Settings::data_dir().join("bin");
    find_binary_in_dirs(spec.id, override_path, env_val.as_deref(), &path_dirs, &local)
        .or_else(|| find_standard_install(spec.id))
}

/// Comprueba si un paquete `winget` está realmente instalado (evita falsos `Desinstalar`).
#[cfg(windows)]
fn is_winget_package_installed(winget_id: &str) -> bool {
    let mut cmd = Command::new("winget");
    cmd.args(["list", "--id", winget_id, "-e", "--accept-source-agreements"]);
    configure_hidden_console(&mut cmd);
    cmd.output().is_ok_and(|o| o.status.success())
}

#[cfg(not(windows))]
fn is_winget_package_installed(_winget_id: &str) -> bool {
    false
}

/// Comprueba disponibilidad y si está gestionado por esculpe en una sola pasada
/// (evita lanzar `python -c` duplicados por cada módulo Python).
pub fn probe_engine(
    engine: &str,
    override_path: &str,
    shared_python_path: &str,
) -> (Result<String, String>, bool) {
    let Some(spec) = engine_spec(engine) else {
        return (Err(format!("motor no soportado: {engine}")), false);
    };
    let Some(bin) = find_binary_with_python(spec.id, override_path, shared_python_path) else {
        return (Err(format!("no encontrado ({})", spec.install_hint)), false);
    };

    match spec.kind {
        EngineKind::Python { module } => {
            if !python_has_module(&bin, module) {
                return (
                    Err(format!("falta módulo Python '{module}' ({})", spec.install_hint)),
                    false,
                );
            }
            let managed = bin == managed_venv_python();
            (Ok(bin.display().to_string()), managed)
        }
        _ => {
            let managed = match spec.install_mode {
                InstallMode::GitHubRelease { .. } => managed_bin_path(spec).is_file(),
                InstallMode::SystemPackage { winget_id, .. } => {
                    if cfg!(windows) {
                        is_winget_package_installed(winget_id)
                    } else {
                        cfg!(target_os = "macos")
                    }
                }
                InstallMode::PythonPackage { .. } => false,
            };
            (Ok(bin.display().to_string()), managed)
        }
    }
}

/// Comprueba disponibilidad real de un motor.
pub fn check_engine(
    engine: &str,
    override_path: &str,
    shared_python_path: &str,
) -> Result<String, String> {
    probe_engine(engine, override_path, shared_python_path).0
}

/// Indica si el motor tiene una instalación gestionada por esculpe.
pub fn is_managed_install(engine: &str) -> bool {
    probe_engine(engine, "", "").1
}
