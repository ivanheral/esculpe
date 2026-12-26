//! Ejecución de motores externos con timeout, cancelación cooperativa,
//! wrappers Python/Blender, lectura de `spec` y conversión universal GLB.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::discovery::{configure_hidden_console, find_binary, find_binary_with_python};
use super::{EngineKind, canonical_engine_id, engine_spec};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Resultado completo de ejecutar un motor externo.
#[derive(Clone, Debug)]
pub struct EngineRunOutput {
    pub glb: Vec<u8>,
    pub summary: String,
    pub warnings: Vec<String>,
    pub preview_png: Option<Vec<u8>>,
}

struct TempFileGuard(PathBuf);
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn unique_temp_id() -> String {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{ts}-{seq}", std::process::id())
}

/// Comprueba si un buffer tiene cabecera mínima de GLB binario válido.
pub fn is_valid_glb(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[0..4] == b"glTF"
}

pub(super) fn normalize_cli_text(raw: &str) -> String {
    raw.replace("\r\n", "\n")
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|l| !l.is_empty() && !matches!(*l, "-" | "\\" | "|" | "/"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn format_cmd_error(label: &str, out: &std::process::Output) -> String {
    let err_raw = String::from_utf8_lossy(&out.stderr);
    let out_raw = String::from_utf8_lossy(&out.stdout);
    for candidate in [out_raw.trim(), err_raw.trim()] {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(candidate) {
            if let Some(msg) = val.get("error").and_then(|v| v.as_str()) {
                return format!("{label}: {msg}");
            }
        }
    }
    let err = normalize_cli_text(&err_raw);
    let summary = normalize_cli_text(&out_raw);
    let main = if err.is_empty() { &summary } else { &err };
    let extra = if summary.is_empty() || err == summary {
        String::new()
    } else {
        format!(" / {summary}")
    };
    format!("{label} falló: {main}{extra}")
}

/// Ejecuta un `Command` capturando stdout/stderr con límite de tiempo y cancelación cooperativa.
pub(super) fn run_command_bounded(
    cmd: &mut Command,
    label: &str,
    timeout: Duration,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<std::process::Output, String> {
    configure_hidden_console(cmd);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("no se pudo ejecutar {label}: {e}"))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stdout_pipe.take() {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stderr_pipe.take() {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    let status = loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_reader.join();
            let _ = err_reader.join();
            return Err(format!("{label} cancelado por el usuario"));
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_reader.join();
                    let _ = err_reader.join();
                    return Err(format!(
                        "{label} superó el tiempo máximo ({} s)",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err(format!("error esperando a {label}: {e}"));
            }
        }
    };

    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn default_timeout_for(engine: &str) -> Duration {
    match engine {
        "bob" | "sculta" => Duration::from_secs(60),
        _ => Duration::from_secs(180),
    }
}

/// Obtiene la especificación oficial integrada (`<bin> spec [--topic TOPIC]`).
pub fn fetch_spec_topic(engine: &str, topic: &str, override_path: &str) -> Option<String> {
    let id = canonical_engine_id(engine)?;
    if !matches!(id, "bob" | "sculta") {
        return None;
    }
    let bin = find_binary(id, override_path)?;
    let mut cmd = Command::new(bin);
    cmd.arg("spec");
    if !topic.trim().is_empty() {
        if id == "sculta" {
            cmd.args(["--topic", topic.trim()]);
        } else {
            cmd.arg(topic.trim());
        }
    }
    let out = run_command_bounded(&mut cmd, id, Duration::from_secs(10), None).ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        return None;
    }
    Some(text.chars().take(4500).collect())
}

/// Obtiene la especificación base oficial (`<bin> spec`).
pub fn fetch_spec(engine: &str, override_path: &str) -> Option<String> {
    fetch_spec_topic(engine, "", override_path)
}

/// Convierte un GLB a `stl`, `obj`, `3mf` o `step` usando `bob convert` / `sculta convert`.
pub fn convert_glb(
    glb_bytes: &[u8],
    target_ext: &str,
    bob_override: &str,
    sculta_override: &str,
) -> Result<Vec<u8>, String> {
    let ext = target_ext.trim().trim_start_matches('.').to_ascii_lowercase();
    let converter = if ext == "step" {
        find_binary("bob", bob_override)
            .map(|p| ("bob", p))
            .ok_or("exportar a STEP requiere Bob instalado")?
    } else if let Some(p) = find_binary("bob", bob_override) {
        ("bob", p)
    } else if let Some(p) = find_binary("sculta", sculta_override) {
        ("sculta", p)
    } else {
        return Err(format!("exportar a {ext} desde un GLB requiere Bob o Sculta"));
    };

    let id = unique_temp_id();
    let dir = std::env::temp_dir();
    let in_glb = dir.join(format!("esculpe-conv-in-{id}.glb"));
    let out_file = dir.join(format!("esculpe-conv-out-{id}.{ext}"));
    std::fs::write(&in_glb, glb_bytes).map_err(|e| format!("escribir GLB temporal: {e}"))?;
    let _in_guard = TempFileGuard(in_glb.clone());
    let _out_guard = TempFileGuard(out_file.clone());

    let mut cmd = Command::new(&converter.1);
    cmd.arg("convert").arg(&in_glb).arg(&out_file);
    let out = run_command_bounded(
        &mut cmd,
        &format!("{} convert", converter.0),
        Duration::from_secs(60),
        None,
    )?;
    if !out.status.success() {
        return Err(format_cmd_error(&format!("{} convert", converter.0), &out));
    }
    std::fs::read(&out_file).map_err(|e| format!("no se pudo leer salida .{ext}: {e}"))
}

pub(super) fn parse_pipe_json_report(engine: &str, stdout: &str) -> (String, Vec<String>) {
    let trimmed = stdout.trim();
    let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        let first = trimmed.lines().next().unwrap_or("listo").to_string();
        return (first, Vec::new());
    };
    let mut warnings = Vec::new();
    if let Some(arr) = val.get("warnings").and_then(|v| v.as_array()) {
        for w in arr {
            if let Some(s) = w.as_str() {
                warnings.push(s.to_string());
            }
        }
    }
    if let Some(findings) = val
        .get("lint")
        .and_then(|l| l.get("findings"))
        .and_then(|f| f.as_array())
    {
        for f in findings {
            if let Some(msg) = f
                .get("message")
                .or_else(|| f.get("text"))
                .and_then(|v| v.as_str())
            {
                warnings.push(msg.to_string());
            } else {
                warnings.push(f.to_string());
            }
        }
    }
    let elapsed = val
        .get("elapsed_ms")
        .and_then(|v| v.as_f64())
        .map(|ms| format!("{ms:.1} ms"))
        .unwrap_or_default();
    let parts_obj = val.get("parts").and_then(|v| v.as_object());
    let part_count = parts_obj.map(|m| m.len()).unwrap_or(0);
    let total_faces: u64 = parts_obj
        .map(|m| {
            m.values()
                .filter_map(|p| p.get("tris").or_else(|| p.get("faces")).and_then(|v| v.as_u64()))
                .sum()
        })
        .unwrap_or(0);
    let all_wt = parts_obj
        .map(|m| {
            !m.is_empty()
                && m.values()
                    .all(|p| p.get("watertight").and_then(|v| v.as_bool()).unwrap_or(true))
        })
        .unwrap_or(false);

    let mut summary = format!("{part_count} pieza(s)");
    if total_faces > 0 {
        summary.push_str(&format!(" · {total_faces} caras"));
    }
    if !elapsed.is_empty() {
        summary.push_str(&format!(" · {elapsed}"));
    }
    if all_wt {
        summary.push_str(" · watertight");
    }
    if !warnings.is_empty() {
        summary.push_str(&format!(" · {} aviso(s)", warnings.len()));
    }
    if part_count == 0 && total_faces == 0 {
        summary = format!("{engine} listo");
    }
    (summary, warnings)
}

/// Compatibilidad con la firma simple.
pub fn run_script(engine: &str, script: &str, override_path: &str) -> Result<(Vec<u8>, String), String> {
    let out = run_script_detailed(engine, script, override_path, "", false)?;
    Ok((out.glb, out.summary))
}

/// Ejecuta un script devolviendo `(glb_bytes, resumen)`.
pub fn run_script_with_python(
    engine: &str,
    script: &str,
    override_path: &str,
    shared_python_path: &str,
) -> Result<(Vec<u8>, String), String> {
    let out = run_script_detailed(engine, script, override_path, shared_python_path, false)?;
    Ok((out.glb, out.summary))
}

/// Ejecuta un script sin flag externo de cancelación.
pub fn run_script_detailed(
    engine: &str,
    script: &str,
    override_path: &str,
    shared_python_path: &str,
    want_preview: bool,
) -> Result<EngineRunOutput, String> {
    run_script_cancellable(engine, script, override_path, shared_python_path, want_preview, None)
}

/// Ejecuta un script con timeout y cancelación cooperativa.
pub fn run_script_cancellable(
    engine: &str,
    script: &str,
    override_path: &str,
    shared_python_path: &str,
    want_preview: bool,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<EngineRunOutput, String> {
    let spec = engine_spec(engine).ok_or_else(|| format!("motor no soportado: {engine}"))?;
    let bin = find_binary_with_python(spec.id, override_path, shared_python_path)
        .ok_or_else(|| format!("{} no encontrado: {}", spec.display_name, spec.install_hint))?;
    let timeout = default_timeout_for(spec.id);
    let cancel_ref = cancel.as_ref();

    match spec.kind {
        EngineKind::Pipe => run_pipe(&bin, spec.id, script, want_preview, timeout, cancel_ref),
        EngineKind::OpenScad => run_openscad(&bin, script, timeout, cancel_ref).map(|(glb, summary)| {
            EngineRunOutput {
                glb,
                summary,
                warnings: Vec::new(),
                preview_png: None,
            }
        }),
        EngineKind::ZooKcl => run_zoo_kcl(&bin, script, timeout, cancel_ref).map(|(glb, summary)| {
            EngineRunOutput {
                glb,
                summary,
                warnings: Vec::new(),
                preview_png: None,
            }
        }),
        EngineKind::Blender => run_blender(&bin, script, timeout, cancel_ref).map(|(glb, summary)| {
            EngineRunOutput {
                glb,
                summary,
                warnings: Vec::new(),
                preview_png: None,
            }
        }),
        EngineKind::Python { module } => {
            run_python_engine(&bin, spec.id, module, script, timeout, cancel_ref).map(
                |(glb, summary)| EngineRunOutput {
                    glb,
                    summary,
                    warnings: Vec::new(),
                    preview_png: None,
                },
            )
        }
    }
}

fn run_pipe(
    bin: &Path,
    engine: &str,
    script: &str,
    want_preview: bool,
    timeout: Duration,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<EngineRunOutput, String> {
    let id = unique_temp_id();
    let dir = std::env::temp_dir();
    let pipe = dir.join(format!("esculpe-{engine}-{id}.pipe"));
    let glb = dir.join(format!("esculpe-{engine}-{id}.glb"));
    let png = dir.join(format!("esculpe-{engine}-{id}.png"));
    std::fs::write(&pipe, script).map_err(|e| format!("no se pudo escribir el script: {e}"))?;
    let _pipe_guard = TempFileGuard(pipe.clone());
    let _glb_guard = TempFileGuard(glb.clone());
    let _png_guard = TempFileGuard(png.clone());

    let mut cmd = Command::new(bin);
    cmd.args(["eval", "--scene", "--json"]);
    if engine == "sculta" {
        cmd.args(["--no-fs", "--critique", "--profile", "visual"]);
        if want_preview {
            cmd.args(["--view", "quad", "--size", "768", "--aa", "--render"])
                .arg(&png);
        }
    } else if want_preview {
        cmd.args(["--preview", "--render"]).arg(&png);
    }
    cmd.arg("--out").arg(&glb).arg(&pipe);

    let out = run_command_bounded(&mut cmd, engine, timeout, cancel)?;
    if !out.status.success() {
        return Err(format_cmd_error(engine, &out));
    }
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(stdout.trim()) {
        if val.get("ok").and_then(|v| v.as_bool()) == Some(false) {
            let msg = val
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("error desconocido");
            return Err(format!("{engine}: {msg}"));
        }
        let empty_parts = val
            .get("parts")
            .and_then(|v| v.as_object())
            .is_some_and(|m| m.is_empty());
        if empty_parts {
            return Err(format!(
                "{engine} no exportó ninguna pieza (¿el sólido final empieza por '_'?)"
            ));
        }
    }
    let (summary, warnings) = parse_pipe_json_report(engine, &stdout);
    let bytes = std::fs::read(&glb).map_err(|e| format!("no se pudo leer el GLB: {e}"))?;
    if !is_valid_glb(&bytes) {
        return Err(format!("{engine} no devolvió un GLB válido: {summary}"));
    }
    let preview_png = if want_preview && png.is_file() {
        std::fs::read(&png).ok()
    } else {
        None
    };
    Ok(EngineRunOutput {
        glb: bytes,
        summary,
        warnings,
        preview_png,
    })
}

fn run_openscad(
    bin: &Path,
    script: &str,
    timeout: Duration,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<(Vec<u8>, String), String> {
    let id = unique_temp_id();
    let dir = std::env::temp_dir();
    let scad = dir.join(format!("esculpe-openscad-{id}.scad"));
    let stl = dir.join(format!("esculpe-openscad-{id}.stl"));
    std::fs::write(&scad, script).map_err(|e| format!("no se pudo escribir el .scad: {e}"))?;
    let _scad_guard = TempFileGuard(scad.clone());
    let _stl_guard = TempFileGuard(stl.clone());

    let mut cmd = Command::new(bin);
    cmd.args(["--backend", "manifold", "--export-format", "binstl", "-o"])
        .arg(&stl)
        .arg(&scad);
    let mut out = run_command_bounded(&mut cmd, "openscad", timeout, cancel)?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
        if stderr.contains("unrecognized") || stderr.contains("unknown") || stderr.contains("backend") {
            let mut fallback = Command::new(bin);
            fallback.arg("-o").arg(&stl).arg(&scad);
            out = run_command_bounded(&mut fallback, "openscad", timeout, cancel)?;
        }
    }
    if !out.status.success() {
        return Err(format_cmd_error("openscad", &out));
    }
    let stl_bytes = std::fs::read(&stl).map_err(|e| format!("no se pudo leer el STL: {e}"))?;
    let (glb, tris) = crate::exporter::stl_to_glb(&stl_bytes, true)?;
    Ok((glb, format!("{tris} triángulo(s) (STL→GLB)")))
}

fn find_first_glb(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let p = e.path();
        if p.is_file()
            && p.extension()
                .and_then(|s| s.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("glb"))
        {
            return Some(p);
        }
    }
    None
}

fn run_zoo_kcl(
    bin: &Path,
    script: &str,
    timeout: Duration,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<(Vec<u8>, String), String> {
    let id = unique_temp_id();
    let dir = std::env::temp_dir();
    let kcl = dir.join(format!("esculpe-kcl-{id}.kcl"));
    let out_dir = dir.join(format!("esculpe-kcl-out-{id}"));
    std::fs::write(&kcl, script).map_err(|e| format!("no se pudo escribir el .kcl: {e}"))?;
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("no se pudo crear directorio: {e}"))?;
    let _kcl_guard = TempFileGuard(kcl.clone());
    let _dir_guard = TempDirGuard(out_dir.clone());

    let mut cmd = Command::new(bin);
    cmd.args(["kcl", "export", "--output-format", "glb"])
        .arg(&kcl)
        .arg(&out_dir);
    let out = run_command_bounded(&mut cmd, "zoo/kcl", timeout, cancel)?;
    if !out.status.success() {
        return Err(format_cmd_error("zoo/kcl", &out));
    }
    let glb_path = find_first_glb(&out_dir).ok_or("zoo kcl export no generó ningún archivo .glb")?;
    let bytes = std::fs::read(&glb_path).map_err(|e| format!("no se pudo leer el GLB: {e}"))?;
    if !is_valid_glb(&bytes) {
        return Err("zoo/kcl devolvió un GLB inválido".into());
    }
    let summary = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((
        bytes,
        if summary.is_empty() {
            "GLB exportado".into()
        } else {
            summary
        },
    ))
}

pub(super) fn blender_wrapper_source() -> &'static str {
    r#"
import os, sys, bpy

argv = sys.argv
idx = argv.index("--")
user_script = argv[idx + 1]
out_glb = argv[idx + 2]

bpy.ops.wm.read_factory_settings(use_empty=True)

ns = {"__name__": "__main__", "bpy": bpy, "OUT_GLB": out_glb}
with open(user_script, "r", encoding="utf-8") as f:
    code = f.read()
exec(compile(code, user_script, "exec"), ns)

if not os.path.exists(out_glb):
    bpy.ops.export_scene.gltf(
        filepath=out_glb,
        export_format="GLB",
        export_apply=True,
        export_yup=True,
    )
"#
}

fn run_blender(
    bin: &Path,
    script: &str,
    timeout: Duration,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<(Vec<u8>, String), String> {
    let id = unique_temp_id();
    let dir = std::env::temp_dir();
    let user_py = dir.join(format!("esculpe-blender-user-{id}.py"));
    let wrap_py = dir.join(format!("esculpe-blender-wrap-{id}.py"));
    let glb = dir.join(format!("esculpe-blender-{id}.glb"));
    std::fs::write(&user_py, script).map_err(|e| format!("no se pudo escribir script Blender: {e}"))?;
    std::fs::write(&wrap_py, blender_wrapper_source())
        .map_err(|e| format!("no se pudo escribir wrapper Blender: {e}"))?;
    let _u = TempFileGuard(user_py.clone());
    let _w = TempFileGuard(wrap_py.clone());
    let _g = TempFileGuard(glb.clone());

    let mut cmd = Command::new(bin);
    cmd.args(["--background", "--factory-startup", "--python-exit-code", "1", "--python"])
        .arg(&wrap_py)
        .arg("--")
        .arg(&user_py)
        .arg(&glb);
    let out = run_command_bounded(&mut cmd, "blender", timeout, cancel)?;
    if !out.status.success() {
        return Err(format_cmd_error("blender", &out));
    }
    let bytes = std::fs::read(&glb).map_err(|e| format!("no se pudo leer el GLB de Blender: {e}"))?;
    if !is_valid_glb(&bytes) {
        return Err("Blender no generó un GLB válido".into());
    }
    Ok((bytes, "GLB exportado desde Blender".into()))
}

pub(super) fn python_wrapper_source(engine: &str) -> &'static str {
    match engine {
        "build123d" => r#"
import os, sys
user_script, out_glb, out_stl = sys.argv[1], sys.argv[2], sys.argv[3]
ns = {"__name__": "__main__", "OUT_GLB": out_glb, "OUT_STL": out_stl}
with open(user_script, "r", encoding="utf-8") as f:
    exec(compile(f.read(), user_script, "exec"), ns)
if not os.path.exists(out_glb) and not os.path.exists(out_stl):
    import build123d as bd
    obj = None
    for key in ("result", "model", "part", "assembly", "solid", "shape"):
        if key in ns and ns[key] is not None:
            obj = ns[key]
            break
    if obj is None:
        raise RuntimeError("Asigna el sólido final a la variable 'result' o exporta a OUT_GLB/OUT_STL.")
    if hasattr(bd, "export_gltf"):
        try:
            bd.export_gltf(obj, out_glb, binary=True)
        except Exception:
            bd.export_stl(obj, out_stl)
    else:
        bd.export_stl(obj, out_stl)
"#,
        "cadquery" => r#"
import os, sys
user_script, out_glb, out_stl = sys.argv[1], sys.argv[2], sys.argv[3]
import cadquery as cq
ns = {"__name__": "__main__", "cq": cq, "OUT_GLB": out_glb, "OUT_STL": out_stl}
with open(user_script, "r", encoding="utf-8") as f:
    exec(compile(f.read(), user_script, "exec"), ns)
if not os.path.exists(out_glb) and not os.path.exists(out_stl):
    obj = None
    for key in ("result", "model", "part", "assembly", "solid", "shape"):
        if key in ns and ns[key] is not None:
            obj = ns[key]
            break
    if obj is None:
        raise RuntimeError("Asigna el sólido final a la variable 'result' o exporta a OUT_GLB/OUT_STL.")
    if isinstance(obj, cq.Assembly):
        obj.save(out_glb)
    else:
        cq.exporters.export(obj, out_stl, exportType="STL")
"#,
        "manifold" => r#"
import os, struct, sys
user_script, out_glb, out_stl = sys.argv[1], sys.argv[2], sys.argv[3]
import manifold3d as m3d
ns = {"__name__": "__main__", "m3d": m3d, "manifold3d": m3d, "OUT_GLB": out_glb, "OUT_STL": out_stl}
with open(user_script, "r", encoding="utf-8") as f:
    exec(compile(f.read(), user_script, "exec"), ns)
if not os.path.exists(out_glb) and not os.path.exists(out_stl):
    obj = None
    for key in ("result", "model", "part", "solid", "shape"):
        if key in ns and ns[key] is not None:
            obj = ns[key]
            break
    if obj is None:
        raise RuntimeError("Asigna el Manifold final a la variable 'result' o exporta a OUT_GLB/OUT_STL.")
    mesh = obj.to_mesh()
    verts = mesh.vert_properties
    tris = mesh.tri_verts
    with open(out_stl, "wb") as f:
        header = b"esculpe manifold STL" + b"\0" * 60
        f.write(header[:80])
        f.write(struct.pack("<I", len(tris)))
        for t in tris:
            a, b, c = verts[int(t[0])], verts[int(t[1])], verts[int(t[2])]
            f.write(struct.pack("<12fH",
                0.0, 0.0, 0.0,
                float(a[0]), float(a[1]), float(a[2]),
                float(b[0]), float(b[1]), float(b[2]),
                float(c[0]), float(c[1]), float(c[2]),
                0))
"#,
        _ => r#"
import os, sys
user_script, out_glb, out_stl = sys.argv[1], sys.argv[2], sys.argv[3]
ns = {"__name__": "__main__", "OUT_GLB": out_glb, "OUT_STL": out_stl}
with open(user_script, "r", encoding="utf-8") as f:
    exec(compile(f.read(), user_script, "exec"), ns)
if not os.path.exists(out_glb) and not os.path.exists(out_stl):
    obj = None
    for key in ("result", "shape", "model", "part", "solid"):
        if key in ns and ns[key] is not None:
            obj = ns[key]
            break
    if obj is None:
        raise RuntimeError("Asigna el Shape de libfive a la variable 'result' o exporta a OUT_GLB/OUT_STL.")
    bounds = ns.get("BOUNDS", ((-2.0, -2.0, -2.0), (2.0, 2.0, 2.0)))
    res = float(ns.get("RESOLUTION", 16.0))
    if hasattr(obj, "save_stl"):
        obj.save_stl(out_stl, bounds=bounds, resolution=res)
    else:
        from libfive.stdlib import *
        obj.get_mesh(bounds[0], bounds[1], res).save_stl(out_stl)
"#,
    }
}

fn run_python_engine(
    python_bin: &Path,
    engine: &str,
    module: &str,
    script: &str,
    timeout: Duration,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<(Vec<u8>, String), String> {
    let id = unique_temp_id();
    let dir = std::env::temp_dir();
    let user_py = dir.join(format!("esculpe-{engine}-user-{id}.py"));
    let wrap_py = dir.join(format!("esculpe-{engine}-wrap-{id}.py"));
    let glb = dir.join(format!("esculpe-{engine}-{id}.glb"));
    let stl = dir.join(format!("esculpe-{engine}-{id}.stl"));
    std::fs::write(&user_py, script).map_err(|e| format!("no se pudo escribir script {engine}: {e}"))?;
    std::fs::write(&wrap_py, python_wrapper_source(engine))
        .map_err(|e| format!("no se pudo escribir wrapper {engine}: {e}"))?;
    let _u = TempFileGuard(user_py.clone());
    let _w = TempFileGuard(wrap_py.clone());
    let _g = TempFileGuard(glb.clone());
    let _s = TempFileGuard(stl.clone());

    let mut cmd = Command::new(python_bin);
    cmd.arg(&wrap_py)
        .arg(&user_py)
        .arg(&glb)
        .arg(&stl)
        .env("ESCULPE_OUT_GLB", &glb)
        .env("ESCULPE_OUT_STL", &stl);
    let out = run_command_bounded(&mut cmd, module, timeout, cancel)?;
    if !out.status.success() {
        return Err(format_cmd_error(engine, &out));
    }

    if glb.is_file() {
        let bytes = std::fs::read(&glb).map_err(|e| format!("no se pudo leer el GLB: {e}"))?;
        if is_valid_glb(&bytes) {
            return Ok((bytes, format!("GLB generado con {engine}")));
        }
    }
    if stl.is_file() {
        let stl_bytes = std::fs::read(&stl).map_err(|e| format!("no se pudo leer el STL: {e}"))?;
        let (glb_bytes, tris) = crate::exporter::stl_to_glb(&stl_bytes, true)?;
        return Ok((glb_bytes, format!("{tris} triángulo(s) (STL→GLB)")));
    }
    Err(format!("{engine} no generó ni GLB ni STL"))
}
