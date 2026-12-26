//! Integración modular con motores 3D externos como subprocesos independientes
//! (mantiene la licencia MIT de esculpe):
//! Bob, Sculta, OpenSCAD, build123d, CadQuery, Zoo/KCL, Blender, Manifold y libfive.

mod discovery;
mod installer;
mod runners;
mod sha256;

pub use discovery::{
    check_engine, find_binary, find_binary_with_python, is_managed_install, probe_engine,
};
pub use installer::{install, uninstall, update};
pub use runners::{
    EngineRunOutput, convert_glb, fetch_spec, fetch_spec_topic, is_valid_glb, run_script,
    run_script_cancellable, run_script_detailed, run_script_with_python,
};

/// Tipo de ejecución de un motor externo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineKind {
    Pipe,
    OpenScad,
    ZooKcl,
    Blender,
    Python { module: &'static str },
}

/// Estrategia real de instalación y desinstalación para cada motor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallMode {
    GitHubRelease {
        owner: &'static str,
        repo: &'static str,
        asset_prefix: &'static str,
    },
    PythonPackage { package: &'static str },
    SystemPackage {
        winget_id: &'static str,
        brew_cask: &'static str,
    },
}

/// Metadatos declarativos de cada motor externo soportado.
#[derive(Clone, Copy, Debug)]
pub struct EngineSpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub license: &'static str,
    pub binaries: &'static [&'static str],
    pub kind: EngineKind,
    pub install_mode: InstallMode,
    pub executes_python: bool,
    pub install_hint: &'static str,
}

/// Registro oficial de motores externos soportados por esculpe.
pub const ENGINES: &[EngineSpec] = &[
    EngineSpec {
        id: "bob",
        display_name: "Bob",
        license: "MIT",
        binaries: &["bob"],
        kind: EngineKind::Pipe,
        install_mode: InstallMode::GitHubRelease {
            owner: "Bndrwe",
            repo: "bob",
            asset_prefix: "bob",
        },
        executes_python: false,
        install_hint: "GitHub Bndrwe/bob",
    },
    EngineSpec {
        id: "sculta",
        display_name: "Sculta",
        license: "GPL-3.0",
        binaries: &["sculta"],
        kind: EngineKind::Pipe,
        install_mode: InstallMode::GitHubRelease {
            owner: "wrong-nebula",
            repo: "sculta",
            asset_prefix: "sculta",
        },
        executes_python: false,
        install_hint: "GitHub wrong-nebula/sculta",
    },
    EngineSpec {
        id: "openscad",
        display_name: "OpenSCAD",
        license: "GPL-2.0+",
        binaries: &["openscad", "openscad-nightly"],
        kind: EngineKind::OpenScad,
        install_mode: InstallMode::SystemPackage {
            winget_id: "OpenSCAD.OpenSCAD",
            brew_cask: "openscad",
        },
        executes_python: false,
        install_hint: "openscad.org / winget / brew",
    },
    EngineSpec {
        id: "build123d",
        display_name: "build123d",
        license: "Apache-2.0",
        binaries: &["python3", "python", "py"],
        kind: EngineKind::Python {
            module: "build123d",
        },
        install_mode: InstallMode::PythonPackage {
            package: "build123d",
        },
        executes_python: true,
        install_hint: "venv aislado: pip install build123d",
    },
    EngineSpec {
        id: "cadquery",
        display_name: "CadQuery",
        license: "Apache-2.0",
        binaries: &["python3", "python", "py"],
        kind: EngineKind::Python { module: "cadquery" },
        install_mode: InstallMode::PythonPackage {
            package: "cadquery",
        },
        executes_python: true,
        install_hint: "venv aislado: pip install cadquery",
    },
    EngineSpec {
        id: "kcl",
        display_name: "Zoo / KCL",
        license: "CLI/API",
        binaries: &["zoo"],
        kind: EngineKind::ZooKcl,
        install_mode: InstallMode::GitHubRelease {
            owner: "KittyCAD",
            repo: "cli",
            asset_prefix: "zoo",
        },
        executes_python: false,
        install_hint: "GitHub KittyCAD/cli (zoo)",
    },
    EngineSpec {
        id: "blender",
        display_name: "Blender",
        license: "GPL-3.0",
        binaries: &["blender"],
        kind: EngineKind::Blender,
        install_mode: InstallMode::SystemPackage {
            winget_id: "BlenderFoundation.Blender",
            brew_cask: "blender",
        },
        executes_python: true,
        install_hint: "blender.org / winget / brew",
    },
    EngineSpec {
        id: "manifold",
        display_name: "Manifold",
        license: "Apache-2.0",
        binaries: &["python3", "python", "py"],
        kind: EngineKind::Python {
            module: "manifold3d",
        },
        install_mode: InstallMode::PythonPackage {
            package: "manifold3d",
        },
        executes_python: true,
        install_hint: "venv aislado: pip install manifold3d",
    },
    EngineSpec {
        id: "libfive",
        display_name: "libfive",
        license: "MPL-2.0",
        binaries: &["python3", "python", "py"],
        kind: EngineKind::Python { module: "libfive" },
        install_mode: InstallMode::PythonPackage { package: "libfive" },
        executes_python: true,
        install_hint: "requiere compilación C++ (sin wheel Windows en PyPI)",
    },
];

/// Normaliza alias de bloques fence (`zoo` → `kcl`, `scad` → `openscad`, etc.).
pub fn canonical_engine_id(tag: &str) -> Option<&'static str> {
    match tag.trim().to_ascii_lowercase().as_str() {
        "bob" => Some("bob"),
        "sculta" => Some("sculta"),
        "openscad" | "scad" => Some("openscad"),
        "build123d" | "b123d" => Some("build123d"),
        "cadquery" | "cq" => Some("cadquery"),
        "kcl" | "zoo" => Some("kcl"),
        "blender" | "bpy" => Some("blender"),
        "manifold" | "manifold3d" => Some("manifold"),
        "libfive" => Some("libfive"),
        _ => None,
    }
}

/// Extensión recomendada para guardar el script de un motor.
pub fn script_extension(engine: &str) -> &'static str {
    match canonical_engine_id(engine) {
        Some("openscad") => "scad",
        Some("kcl") => "kcl",
        Some("build123d" | "cadquery" | "blender" | "manifold" | "libfive") => "py",
        Some("bob" | "sculta") => "pipe",
        _ => "json",
    }
}

/// Obtiene los metadatos de un motor por ID o alias.
pub fn engine_spec(engine: &str) -> Option<&'static EngineSpec> {
    let id = canonical_engine_id(engine)?;
    ENGINES.iter().find(|s| s.id == id)
}

/// Indica si un motor es válido/soportado.
pub fn is_supported_engine(engine: &str) -> bool {
    engine_spec(engine).is_some()
}

/// Indica si el motor ejecuta código Python arbitrario.
pub fn executes_python(engine: &str) -> bool {
    engine_spec(engine).is_some_and(|s| s.executes_python)
}

#[cfg(test)]
mod tests {
    use super::*;
    use discovery::{find_binary_in_dirs, managed_bin_path};
    use installer::{
        extract_tar_args, is_winget_already_up_to_date, parse_expected_sha256, pick_asset,
        pick_asset_for_platform, pick_checksum_asset, pick_extracted_binary,
    };
    use runners::{
        blender_wrapper_source, normalize_cli_text, parse_pipe_json_report, python_wrapper_source,
        unique_temp_id,
    };
    use sha256::sha256_hex;

    #[test]
    fn canonical_aliases_and_registry_complete() {
        assert_eq!(canonical_engine_id("zoo"), Some("kcl"));
        assert_eq!(canonical_engine_id("scad"), Some("openscad"));
        assert_eq!(canonical_engine_id("cq"), Some("cadquery"));
        assert_eq!(canonical_engine_id("b123d"), Some("build123d"));
        assert_eq!(canonical_engine_id("bpy"), Some("blender"));
        assert_eq!(canonical_engine_id("manifold3d"), Some("manifold"));
        assert_eq!(canonical_engine_id("libfive"), Some("libfive"));
        assert_eq!(ENGINES.len(), 9);
        assert_eq!(script_extension("openscad"), "scad");
        assert_eq!(script_extension("bob"), "pipe");
        assert_eq!(script_extension("blender"), "py");
        assert!(executes_python("blender"));
        assert!(!executes_python("openscad"));
    }

    #[test]
    fn supported_engine_rejects_unknown() {
        assert!(is_supported_engine("bob"));
        assert!(is_supported_engine("sculta"));
        assert!(is_supported_engine("openscad"));
        assert!(!is_supported_engine("otro"));
        assert!(run_script("otro", "box(1,1,1)", "").is_err());
    }

    #[test]
    fn extract_tar_args_includes_dest_flag() {
        assert_eq!(
            extract_tar_args("bob.zip", "/tmp/bob.zip", "/tmp/out"),
            vec!["-xf", "/tmp/bob.zip", "-C", "/tmp/out"]
        );
        assert_eq!(
            extract_tar_args("bob.tar.gz", "/tmp/bob.tar.gz", "/tmp/out"),
            vec!["-xzf", "/tmp/bob.tar.gz", "-C", "/tmp/out"]
        );
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn parse_checksum_file_matches_target_asset() {
        let h1 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let h2 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let text = format!("{h1}  bob-linux-x86_64.tar.gz\n{h2} *bob-windows-x86_64.zip\n");
        assert_eq!(
            parse_expected_sha256(&text, "bob-windows-x86_64.zip"),
            Some(h2.to_string())
        );
        assert_eq!(
            parse_expected_sha256(&format!("{h1}\n"), "bob-windows-x86_64.zip"),
            Some(h1.to_string())
        );
    }

    #[test]
    fn pick_asset_skips_gpu_and_checksums() {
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
        let assets = vec![
            serde_json::json!({"name": format!("bob-{os}-{arch}-gpu.zip")}),
            serde_json::json!({"name": format!("bob-{os}-{arch}.zip.sha256")}),
            serde_json::json!({"name": format!("bob-{os}-{arch}.zip")}),
        ];
        let picked = pick_asset(&assets, "bob").unwrap();
        assert_eq!(picked["name"], format!("bob-{os}-{arch}.zip"));
        assert!(pick_checksum_asset(&assets, picked["name"].as_str().unwrap()).is_some());
    }

    #[test]
    fn find_binary_and_extracted_priority() {
        let base = std::env::temp_dir().join(format!("esculpe-engine-test-{}", unique_temp_id()));
        std::fs::create_dir_all(&base).unwrap();
        let readme = base.join("bob.md");
        let notes = base.join("bob-notes.txt");
        let pdb = base.join("bob.pdb");
        let exe = base.join(if cfg!(windows) { "bob.exe" } else { "bob" });
        let other = base.join("bob-extra");
        std::fs::write(&readme, b"doc").unwrap();
        std::fs::write(&notes, b"txt").unwrap();
        std::fs::write(&pdb, b"pdb").unwrap();
        std::fs::write(&other, b"extra").unwrap();
        std::fs::write(&exe, b"bin").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let picked = pick_extracted_binary(&base, "bob", "bob.zip").unwrap();
        assert_eq!(picked, exe);
        let found = find_binary_in_dirs("bob", "", None, std::slice::from_ref(&base), &base.join("empty"));
        assert_eq!(found, Some(exe));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn pick_asset_matches_real_github_releases() {
        let sculta = vec![
            serde_json::json!({"name": "sculta-server-windows-x86_64.zip"}),
            serde_json::json!({"name": "sculta-windows-x86_64.sha256"}),
            serde_json::json!({"name": "sculta-windows-x86_64.zip"}),
            serde_json::json!({"name": "sculta-sandbox-linux-x86_64.zip"}),
            serde_json::json!({"name": "sculta-linux-aarch64-musl.tar.gz"}),
            serde_json::json!({"name": "sculta-linux-x86_64-musl.tar.gz"}),
            serde_json::json!({"name": "sculta-macos-aarch64.tar.gz"}),
            serde_json::json!({"name": "sculta-macos-x86_64.tar.gz"}),
        ];
        assert_eq!(
            pick_asset_for_platform(&sculta, "sculta", "windows", false).unwrap()["name"],
            "sculta-windows-x86_64.zip"
        );
        assert_eq!(
            pick_checksum_asset(&sculta, "sculta-windows-x86_64.zip").unwrap()["name"],
            "sculta-windows-x86_64.sha256"
        );
        assert_eq!(
            pick_asset_for_platform(&sculta, "sculta", "macos", true).unwrap()["name"],
            "sculta-macos-aarch64.tar.gz"
        );
        assert_eq!(
            pick_asset_for_platform(&sculta, "sculta", "linux", false).unwrap()["name"],
            "sculta-linux-x86_64-musl.tar.gz"
        );

        let zoo = vec![
            serde_json::json!({"name": "zoo-aarch64-apple-darwin"}),
            serde_json::json!({"name": "zoo-x86_64-apple-darwin"}),
            serde_json::json!({"name": "zoo-x86_64-pc-windows-gnu.md5"}),
            serde_json::json!({"name": "zoo-x86_64-pc-windows-gnu.sha256"}),
            serde_json::json!({"name": "zoo-x86_64-pc-windows-gnu"}),
            serde_json::json!({"name": "zoo-aarch64-unknown-linux-musl"}),
        ];
        assert_eq!(
            pick_asset_for_platform(&zoo, "zoo", "windows", false).unwrap()["name"],
            "zoo-x86_64-pc-windows-gnu"
        );
        assert_eq!(
            pick_asset_for_platform(&zoo, "zoo", "macos", true).unwrap()["name"],
            "zoo-aarch64-apple-darwin"
        );
        assert_eq!(
            pick_asset_for_platform(&zoo, "zoo", "linux", true).unwrap()["name"],
            "zoo-aarch64-unknown-linux-musl"
        );
    }

    #[test]
    fn detects_winget_up_to_date_and_dedups_messages() {
        assert!(is_winget_already_up_to_date(Some(-1978335189), "cualquier texto"));
        assert!(is_winget_already_up_to_date(Some(1), "no se ha encontrado ninguna actualización disponible."));
        assert!(!is_winget_already_up_to_date(Some(1), "error de red"));
        assert_eq!(normalize_cli_text("-\r\nLinea 1\r\nLinea 2\n"), "Linea 1 Linea 2");
    }

    #[test]
    fn install_modes_and_zoo_prefix_configured() {
        let kcl = engine_spec("kcl").unwrap();
        assert_eq!(
            kcl.install_mode,
            InstallMode::GitHubRelease {
                owner: "KittyCAD",
                repo: "cli",
                asset_prefix: "zoo",
            }
        );
        let b123 = engine_spec("build123d").unwrap();
        assert!(matches!(b123.install_mode, InstallMode::PythonPackage { package: "build123d" }));
        assert!(managed_bin_path(kcl).file_name().unwrap().to_string_lossy().starts_with("zoo"));
    }

    #[test]
    fn parse_pipe_json_report_extracts_stats_and_warnings() {
        let sculta_json = r#"{"ok":true,"elapsed_ms":1.44,"lint":{"clean":false,"findings":[{"message":"gap detectado"}]},"parts":{"plate":{"tris":240,"watertight":true}},"warnings":["aviso 1"]}"#;
        let (summary, warnings) = parse_pipe_json_report("sculta", sculta_json);
        assert!(summary.contains("1 pieza(s)"));
        assert!(summary.contains("240 caras"));
        assert!(summary.contains("watertight"));
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn python_wrappers_contain_output_contract() {
        for eng in ["build123d", "cadquery", "manifold", "libfive"] {
            let src = python_wrapper_source(eng);
            assert!(src.contains("OUT_GLB"));
            assert!(src.contains("OUT_STL"));
            assert!(src.contains("result"));
        }
        assert!(blender_wrapper_source().contains("export_scene.gltf"));
    }

    #[test]
    fn command_respects_cancel_flag() {
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let mut cmd = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "ping -n 4 127.0.0.1 >nul"]);
            c
        } else {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", "sleep 3"]);
            c
        };
        let err = runners::run_command_bounded(
            &mut cmd,
            "test-cancel",
            std::time::Duration::from_secs(5),
            Some(&cancel),
        )
        .unwrap_err();
        assert!(err.contains("cancelado"), "error inesperado: {err}");
    }

    #[test]
    fn command_respects_timeout() {
        let mut cmd = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "ping -n 4 127.0.0.1 >nul"]);
            c
        } else {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", "sleep 3"]);
            c
        };
        let err = runners::run_command_bounded(
            &mut cmd,
            "test-timeout",
            std::time::Duration::from_millis(120),
            None,
        )
        .unwrap_err();
        assert!(err.contains("tiempo máximo"), "error inesperado: {err}");
    }
}
