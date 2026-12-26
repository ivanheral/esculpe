# esculpe

[![CI](https://github.com/ivanheral/esculpe/actions/workflows/ci.yml/badge.svg)](https://github.com/ivanheral/esculpe/actions/workflows/ci.yml)
[![Release](https://github.com/ivanheral/esculpe/actions/workflows/release.yml/badge.svg)](https://github.com/ivanheral/esculpe/releases/latest)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-blue.svg)](LICENSE)

Modelador 3D multiplataforma (Windows / Linux / macOS) impulsado por **IA local**. Combina un visor GLB interactivo 1:1, un chat OpenAI-compatible con streaming SSE y razonamiento visible, y 9 motores 3D externos ejecutados como subprocesos independientes.

## Características principales

- **Interfaz oscura minimalista 16:9** (1280×720 por defecto, mínimo 960×540; libre al maximizar o en pantalla completa).
- **Visor 3D PBR (`wgpu`)**:
  - Órbita, pan, zoom y doble clic para restablecer la cámara.
  - Cuadrícula base con ajuste automático a la base del modelo y ejes X/Y/Z.
  - Preserva la órbita al iterar sobre una pieza y ofrece controles flotantes para **cuadrícula**, **restablecer cámara** e indicador discreto de **triángulos y dimensiones**.
  - Cápsula superior izquierda con **Ajustes** (`⚙`) y desplegable compacto **`Auto` + motores instalados**.
- **Chat con IA local en vivo**:
  - Compatible con cualquier API **OpenAI-compatible** (Ollama, LM Studio, llama.cpp, basalt, etc.).
  - **Streaming SSE** (`stream: true`) con visualización incremental de **razonamiento** (`reasoning_content`, `reasoning` y `<think>…</think>`).
  - Fallback automático si el servidor rechaza `reasoning_effort` con HTTP 400 o responde JSON sin SSE.
  - Cancelación inmediata del stream y de los motores en ejecución.
  - **Historial persistente** en `<datos>/chat_history.json` (escritura atómica, sin guardar imágenes base64 pesadas).
  - Acciones rápidas por bloque: **Ejecutar**, **Copiar**, **Guardar script** y **Reintentar** en errores.
  - Adjuntos de **imagen** (vision, hasta 20 MiB) enviados únicamente en el turno activo para no saturar el contexto.
- **Prompt dinámico con especificaciones reales**:
  - Al arrancar, `esculpe` detecta en segundo plano qué motores están realmente instalados y extrae `bob spec` / `sculta spec` (incluyendo `materials`, `patterns` y `stdlib` según configuración) para reducir alucinaciones de sintaxis.
  - Nivel de detalle configurable: **Rápido**, **Estándar** o **Alto** (por defecto), con **auto-reparación** (máx. 2 intentos) y **revisión visual** opcional con Vision.
- **Exportación en segundo plano**:
  - Formatos soportados: `GLB`, `STL`, `OBJ` (+ `.mtl` en escenas nativas), `3MF` y `STEP` (vía Bob/Sculta).
  - Si escribes una extensión explícita en el diálogo de guardado (por ejemplo `pieza.stl`), exporta únicamente ese formato.
- **Ajustes en popup modal con rollback**:
  - Pestañas: **Conexión**, **Motores**, **Exportación** y **Avanzado**.
  - Edita sobre un borrador aislado: `Cerrar`, `Esc` o clic fuera descartan cambios sin modificar la configuración guardada.

## Instalación

### Desde GitHub Releases (recomendado)

Descarga la última versión desde [Releases](https://github.com/ivanheral/esculpe/releases/latest) (todos los binarios incluyen `SHA256SUMS.txt`):

| Plataforma | Archivo | Notas |
| --- | --- | --- |
| **Windows x86_64** | `esculpe-*-windows-x86_64.msi` | Instalador con menú Inicio, selección de carpeta y desinstalador |
| **Windows x86_64** | `esculpe-windows-x86_64.zip` / `.exe` | Versión portable sin instalación |
| **macOS ARM64** | `esculpe-*-macos-arm64.dmg` | Imagen de disco (`esculpe.app` → `/Applications`) |
| **macOS ARM64** | `esculpe-macos-arm64.tar.gz` | Bundle `esculpe.app` comprimido |
| **Linux x86_64** | `esculpe-linux-x86_64.tar.gz` | Binario y scripts de integración de escritorio (`installer/linux/`) |

### Compilar desde el código fuente

Requiere **Rust 1.92+** (edición 2024 en el visor vendorizado) y una GPU compatible con Vulkan, Metal, DX12 o WebGL2 (`wgpu`).

```sh
git clone https://github.com/ivanheral/esculpe.git
cd esculpe
cargo build --release
```

En Linux, instala antes las dependencias de sistema:

```sh
sudo apt-get install -y libgtk-3-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev pkg-config
```

## Uso rápido

| Acción | Control |
| --- | --- |
| **Orbitar / Pan / Zoom** | Arrastre izquierdo / derecho o medio / rueda o pellizco |
| **Restablecer cámara** | Doble clic en el visor o botón superior derecho |
| **Mostrar/ocultar cuadrícula** | Botón de cuadrícula en la esquina superior derecha del visor |
| **Enviar / Nueva línea** | `Enter` / `Shift+Enter` |
| **Cargar modelo o imagen** | Arrastrar `.glb`, `.gltf`, `.stl` o imágenes (`png`, `jpg`, `webp`) a la ventana |
| **Cambiar motor activo** | Selector `Auto ▾` en la cápsula superior izquierda del visor |

### Configuración de IA local

Abre **Ajustes (`⚙`) → Conexión** y configura tu servidor OpenAI-compatible:

- **Endpoint**: URL base (por ejemplo `http://127.0.0.1:8080/v1`, `http://localhost:11434/v1` para Ollama o `http://localhost:1234/v1` para LM Studio).
- **Modelo**: identificador exacto servido por tu backend.
- **API key**: opcional (se envía como `Bearer`).
- **Reasoning**: `Auto`, `No`, `Bajo`, `Alto` o `Máx` (con `Auto` y detalle `Alto`, escala a `high`; si el servidor no lo admite y devuelve HTTP 400, reintenta automáticamente sin ese campo).

## Motores de modelado

Todos los motores externos se ejecutan como **subprocesos independientes**, preservando la licencia MIT de `esculpe`. Puedes instalarlos, actualizarlos, desinstalarlos o elegir su ruta desde **Ajustes → Motores**.

| Motor | Bloques / Alias | Licencia | Tipo | Gestión desde esculpe |
| --- | --- | --- | --- | --- |
| **Nativo** | `` ```esculpe `` | MIT | Primitivas (`cube`, `sphere`, `cylinder`, `cone`, eje Y arriba) | Integrado |
| **Bob** | `` ```bob `` | MIT | Scripts `.pipe` rápidos con materiales PBR y `convert` | GitHub Releases → `<datos>/bin` |
| **Sculta** | `` ```sculta `` | GPL-3.0 | Scripts `.pipe` watertight con `--no-fs` y `--critique` | GitHub Releases → `<datos>/bin` |
| **OpenSCAD** | `` ```openscad ``, `` ```scad `` | GPL-2.0+ | CSG paramétrico (Manifold o clásico, STL → GLB) | `winget` (Win) / `brew` (macOS) |
| **build123d** | `` ```build123d ``, `` ```b123d `` | Apache-2.0 | Python / OCCT B-Rep (`result`, `OUT_GLB` o `OUT_STL`) | `<datos>/venv` (`uv` o `pip`) |
| **CadQuery** | `` ```cadquery ``, `` ```cq `` | Apache-2.0 | Python / OCCT B-Rep fluido | `<datos>/venv` (`uv` o `pip`) |
| **Zoo / KCL** | `` ```kcl ``, `` ```zoo `` | CLI/API | `zoo kcl export --output-format glb` | GitHub Releases → `<datos>/bin` |
| **Blender** | `` ```blender ``, `` ```bpy `` | GPL-3.0 | Python `bpy` headless → GLB PBR | `winget` (Win) / `brew` (macOS) |
| **Manifold** | `` ```manifold ``, `` ```manifold3d `` | Apache-2.0 | Python `manifold3d` (`result.to_mesh()`, STL → GLB) | `<datos>/venv` (`uv` o `pip`) |
| **libfive** | `` ```libfive `` | MPL-2.0 | Python SDF/F-Rep (`result`, STL → GLB) | `<datos>/venv` (solo wheel Linux Py 3.9; en Win/macOS requiere compilación C++) |

> Fallback adicional: si el LLM devuelve fences `` ```pipe ``, `` ```bob-pipe `` o `` ```sculta-pipe ``, se enrutan al motor pipe activo (Bob o Sculta).

**Orden de búsqueda de binarios**: Ajustes → `ESCULPE_<MOTOR>` (o `ESCULPE_PYTHON`) → `<datos>/venv` → `PATH` → `<datos>/bin` → rutas estándar del sistema (OpenSCAD / Blender).

## Seguridad y privacidad

- **Python sin auto-ejecución**: los scripts de `build123d`, `cadquery`, `blender`, `manifold` y `libfive` muestran el código desplegado y requieren pulsar **Ejecutar** (configurable en Ajustes).
- **Sculta en sandbox**: se ejecuta siempre con `--no-fs`.
- **Descargas verificadas**: las instalaciones desde GitHub Releases comprueban `SHA-256` cuando el release publica checksums y aplican un límite máximo de **200 MiB**.
- **Control de subprocesos**: timeout automático y cancelación cooperativa con cierre del proceso hijo.
- **Conexiones y datos**: avisa cuando se usa HTTP sin cifrar fuera de `localhost` y omite imágenes base64 al persistir `chat_history.json`.

## Desarrollo

```sh
cargo run                                                                # lanza la app en debug
cargo test --lib                                                         # tests unitarios de esculpe
cargo test --manifest-path third_party/egui_model_viewer/Cargo.toml --lib # tests del visor vendorizado
cargo clippy --all-targets -- -D warnings                                # lint estricto
cargo test --test chat_basalt                                            # integración con motores instalados
```

Los tests marcados con `#[ignore]` en [chat_basalt.rs](tests/chat_basalt.rs) requieren un servidor local activo en `http://127.0.0.1:8080/v1` o acceso a red.

### Publicar una nueva release

Al subir un tag `v*`, el workflow [release.yml](.github/workflows/release.yml) compila los binarios e instaladores para Windows, Linux y macOS, genera `SHA256SUMS.txt` y publica automáticamente la GitHub Release:

```sh
git tag -a v0.2.0 -m "esculpe v0.2.0"
git push origin v0.2.0
```

## Estructura del proyecto

```text
src/
  main.rs        # entrada: ventana 16:9 y renderer wgpu
  lib.rs         # módulos públicos e internos
  app.rs         # estado global, hilos de fondo, drag & drop y ciclo eframe::App
  ui/            # interfaz oscura modular (theme, icons, settings_modal, chat_panel)
  mesh.rs        # primitivas procedurales (cube/sphere/cylinder/cone) y escena
  exporter.rs    # GLB (glTF 2.0 lineal), STL binario/ASCII + parser STL→GLB y OBJ (+ MTL)
  generator.rs   # parseo de fences (incl. alias pipe), split_code_fence y validación transaccional
  engine/        # registro, discovery, installer (SHA-256 + 200 MiB), runners con timeout/cancel y sha256
  chat.rs        # cliente OpenAI-compatible con streaming SSE, razonamiento, fallback HTTP 400 e historial
  settings.rs    # ajustes persistentes (serde default + escritura atómica)
third_party/
  egui_model_viewer/  # visor GLB vendorizado (MIT OR Apache-2.0) — ver PATCH.md
tests/
  chat_basalt.rs # integración con motores externos y endpoint local basalt
installer/       # instaladores Windows (WiX v3/v4+), Linux (.desktop/script) y macOS (.app/DMG)
.github/
  workflows/     # CI multiplataforma (ci.yml) y publicación automática (release.yml)
```

## Licencias

**MIT** — ver [LICENSE](LICENSE).

- El visor vendorizado en [`third_party/egui_model_viewer/`](third_party/egui_model_viewer/) se distribuye bajo licencia dual `MIT OR Apache-2.0` ([LICENSE-MIT](third_party/egui_model_viewer/LICENSE-MIT), [LICENSE-APACHE](third_party/egui_model_viewer/LICENSE-APACHE) y [PATCH.md](third_party/egui_model_viewer/PATCH.md)).
- Los motores externos (incluidos los GPL como Sculta, OpenSCAD y Blender) no se enlazan ni se redistribuyen con `esculpe`: se ejecutan como subprocesos independientes.
