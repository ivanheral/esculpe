# esculpe

Modelador 3D multiplataforma (Windows / Linux / macOS) con chat de IA local.

- **Ventana 16:9** (1280×720 por defecto, mínimo 960×540; no se fuerza si está maximizada o en pantalla completa).
- **Visor GLB 1:1** estilo Blender: órbita (arrastre izquierdo), pan (derecho/medio), zoom (rueda/pellizco), doble clic para reset; cuadrícula base que se ajusta a la base del modelo y se adapta al brillo del fondo. Preserva la órbita al iterar sobre un modelo cargado y añade botones flotantes para **mostrar/ocultar cuadrícula** y **restablecer cámara**, además de un indicador discreto de triángulos y dimensiones.
- **Cápsula flotante** arriba a la izquierda del visor: botón de **Ajustes** (`⚙`) y desplegable **`select`** compacto con **`Auto` + motores instalados** (indicador de estado y persistencia automática). La aplicación usa exclusivamente tema oscuro minimalista.
- **Chat** conectado a cualquier IA local con API OpenAI-compatible (Ollama, LM Studio, llama.cpp, basalt, …).
  - **Streaming SSE en vivo** (`stream: true`) con visualización incremental de **razonamiento** (`reasoning_content` / `<think>…</think>`), fallback automático si el backend rechaza `reasoning_effort` con HTTP 400, fallback JSON si no envía SSE y cancelación real inmediata (`AtomicBool`).
  - **Historial persistente** en `<datos>/chat_history.json` (escritura atómica, omitiendo imágenes base64 pesadas) y botones de **Copiar**, **Guardar script** y **Reintentar** en errores.
  - Admite **adjuntar imágenes** (vision, hasta 20 MiB) — botón adjuntar o arrastrar y soltar — procesadas en hilos de fondo y enviadas solo en el turno activo para no saturar el contexto.
  - `Enter` envía, `Shift+Enter` inserta nueva línea; soporta cancelar peticiones y motores en curso, limpiar historial y texto seleccionable.
- **Exportación** en hilo de fondo: guarda la escena desde el chat en los formatos seleccionados en Ajustes (`GLB`, `STL`, `OBJ`, `3MF`, `STEP`; respeta la extensión explícita si la escribes en el diálogo; los modelos de Bob/Sculta se convierten automáticamente con `bob convert` / `sculta convert`).
- **Ajustes persistentes** (`⚙`): popup modal con borrador (`draft`) y rollback limpio al cancelar (`Cerrar`, `Esc` o clic fuera), pestañas (`Conexión`, `Motores`, `Exportación`, `Avanzado`), **nivel de detalle** (`Rápido`, `Estándar`, `Alto` — por defecto `Alto`, que inyecta `sculta spec --topic patterns` + `stdlib` + `bob spec materials` y escala `reasoning_effort` a `high` cuando está en `auto`), auto-reparación, revisión visual opcional (`--profile visual --size 768 --aa` en Sculta, `--preview` en Bob) e instrucciones extra opcionales.
- **Prompt dinámico con specs reales**: al arrancar, `esculpe` sondea en segundo plano qué motores están **realmente** instalados y extrae la referencia oficial de `bob spec` / `sculta spec`, inyectando únicamente esos motores y su sintaxis exacta al LLM (cero alucinaciones de motores ausentes o sintaxis obsoleta).
- **Motores de modelado** (todos como subprocesos independientes, manteniendo la licencia MIT de esculpe):
  - Primitivas nativas: ` ```esculpe ` (`cube`, `sphere`, `cylinder`, `cone`, eje **Y arriba**).
  - **Bob** (` ```bob `, MIT) y **Sculta** (` ```sculta `, GPL-3.0) — scripts `.pipe` con `--json`, sandbox `--no-fs` y `--critique` en Sculta, más actualización desde GitHub.
  - **OpenSCAD** (` ```openscad ` / ` ```scad `, GPL-2.0+) — CLI con backend Manifold y fallback clásico (conversión automática STL → GLB en Rust).
  - **build123d** (` ```build123d `, Apache-2.0) — Python/OCCT B-Rep (exporta `result`, `OUT_GLB` o `OUT_STL`).
  - **CadQuery** (` ```cadquery ` / ` ```cq `, Apache-2.0) — Python/OCCT B-Rep fluido (exporta `result`, `OUT_GLB` o `OUT_STL`).
  - **Zoo / KCL** (` ```kcl ` / ` ```zoo `) — CLI `zoo kcl export --output-format glb`.
  - **Blender** (` ```blender ` / ` ```bpy `, GPL-3.0) — headless `bpy` exportando GLB con materiales PBR.
  - **Manifold** (` ```manifold `, Apache-2.0) — Python `manifold3d` (exporta `result.to_mesh()` a STL → GLB sin `trimesh`).
  - **libfive** (` ```libfive `, MPL-2.0) — Python SDF/F-Rep (exporta `result` a STL → GLB).
  - Por seguridad, los scripts Python (`build123d`, `cadquery`, `blender`, `manifold`, `libfive`) **no se auto-ejecutan**: muestran el código desplegado y un botón `▶ Ejecutar <motor> (Python)` en el chat (se puede activar la auto-ejecución en Ajustes).
  - **Instalación y desinstalación desde Ajustes → Motores externos**:
    - `Bob`, `Sculta` y `Zoo/KCL` (`zoo`) se instalan, actualizan y desinstalan desde GitHub Releases en `<datos>/bin` (SHA-256 si el release publica checksums).
    - `build123d`, `CadQuery`, `Manifold` y `libfive` se instalan y desinstalan en un entorno Python aislado `<datos>/venv` (vía `uv` o `pip`).
    - `OpenSCAD` y `Blender` se instalan y desinstalan con `winget` (Windows) o `brew` (macOS).
  - Búsqueda de binarios: **Ajustes → `ESCULPE_<MOTOR>` (o `ESCULPE_PYTHON`) → `<datos>/venv` → `PATH` → `<datos>/bin`**. La detección, instalación, ejecución y actualización corren en hilos de fondo sin bloquear la UI.
- **Drag & drop**: suelta una o varias imágenes (`png`/`jpg`/`webp`) para adjuntarlas al chat, o archivos `.glb`/`.gltf`/`.stl` (binario o ASCII) para cargarlos en el visor.

## Desarrollo

```sh
cargo run                                   # lanza la app (debug)
cargo test --lib                            # tests unitarios de esculpe
cargo test --manifest-path third_party/egui_model_viewer/Cargo.toml --lib
cargo clippy --all-targets -- -D warnings   # lint estricto
```

Requiere **Rust 1.92+** (por `egui_model_viewer`, edición 2024) y una GPU compatible con Vulkan/Metal/DX12/WebGL2 (`wgpu`).

## Instaladores

- **Windows**: `installer/windows/` — `esculpe.wxs` (WiX v3), `esculpe.v4.wxs` (WiX v4+) y `build.ps1` (genera MSI con instalación/desinstalación y selección de carpeta).
- **Linux**: `installer/linux/` — `install.sh` / `uninstall.sh` + plantilla `esculpe.desktop` (actualiza `Exec=` según `--prefix`).
- **macOS**: `installer/macos/` — `bundle.sh` crea `esculpe.app` y `build-dmg.sh` empaqueta `esculpe-0.1.0.dmg`.

## Estructura

```text
src/
  main.rs        # entrada: ventana 16:9, renderer wgpu
  lib.rs         # módulos públicos e internos
  app.rs         # estado global, hilos de fondo, drag & drop y ciclo eframe::App
  ui/            # interfaz modular oscura (theme, icons, settings_modal, chat_panel)
  mesh.rs        # primitivas procedurales (cube/sphere/cylinder/cone) y escena
  exporter.rs    # GLB (glTF 2.0 lineal), STL binario/ASCII + parser STL→GLB y OBJ (+ MTL)
  generator.rs   # parseo de fences (incl. alias pipe), split_code_fence y validación
  engine/        # registro, discovery, installer (SHA-256 + 200 MiB), runners con timeout/cancel y sha256
  chat.rs        # cliente OpenAI-compatible con streaming SSE, razonamiento e historial
  settings.rs    # ajustes persistentes (serde default + escritura atómica)
third_party/
  egui_model_viewer/  # visor GLB vendorizado (MIT OR Apache-2.0) — ver PATCH.md
tests/
  chat_basalt.rs # integración con motores externos y endpoint local basalt (#[ignore])
installer/       # instaladores Windows / Linux / macOS
```

## Licencias

MIT — ver [LICENSE](LICENSE).
El visor vendorizado en `third_party/egui_model_viewer/` se distribuye bajo licencia dual `MIT OR Apache-2.0` (ver sus ficheros `LICENSE-MIT`, `LICENSE-APACHE` y `PATCH.md`).
