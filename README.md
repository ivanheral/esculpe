# esculpe

Modelador 3D multiplataforma (Windows / Linux / macOS) con chat de IA local.

- **Ventana 16:9** (1280×720 por defecto).
- **Visor GLB 1:1** estilo Blender: órbita (arrastre izquierdo), pan (derecho/medio), zoom (rueda), doble clic para reset; arrastra `.glb`/`.gltf` desde el explorador para cargarlos.
- **Chat** conectado a cualquier IA local con API OpenAI-compatible (Ollama, LM Studio, llama.cpp, …). Admite **adjuntar imágenes** (vision) para proponer cómo modelarlas.
- **Engranaje ⚙** arriba a la derecha: endpoint, modelo, API key, temperatura, tema, formatos de exportación y prompt de sistema. Todo se persiste. Por defecto apunta a basalt (`http://127.0.0.1:8080/v1`, modelo `swift-qwen4-35b-a3b-nvfp4`).
- La IA responde con bloques ` ```esculpe ` (primitivas nativas) o scripts pipe para motores externos: ` ```bob ` ([Bob](https://github.com/Bndrwe/bob), MIT) y ` ```sculta ` ([Sculta](https://github.com/wrong-nebula/sculta), GPL-3.0). Son procesos aparte (esculpe sigue MIT). Se buscan en Ajustes → `ESCULPE_<MOTOR>` → PATH → `<datos>/bin` (descárgalos de sus releases; en Windows el binario de Bob es `bob.exe`).
- **Drag & drop**: suelta imágenes (png/jpg/webp) sobre la ventana para adjuntarlas al chat, y `.glb`/`.gltf` para cargarlas en el visor.

## Desarrollo

```sh
cargo run            # launches the app (debug)
cargo test --lib     # unit tests (mesh, exporters, catalog, chat, generator)
cargo clippy --all-targets -- -D warnings
```

Requiere Rust 1.85+ y un GPU con WebGL2/Vulkan/Metal (wgpu).

## Instaladores

- **Windows**: `installer/windows/` — plantilla WiX (`esculpe.wxs`) + `build.ps1` (genera MSI con instalación/desinstalación y opción de elegir carpeta).
- **Linux**: `installer/linux/` — `install.sh` / `uninstall.sh` + fichero `.desktop` (integra en el menú de aplicaciones).
- **macOS**: `installer/macos/` — `bundle.sh` crea el bundle `.app` y `build-dmg.sh` el imagen de disco.

Los scripts de cada plataforma incluyen sus opciones de desinstalación.

## Estructura

```
src/
  main.rs        # entrada: ventana 16:9, renderer wgpu
  app.rs         # UI: visor 1:1, chat, catálogo, ajustes (⚙)
  mesh.rs        # primitivas (cube/sphere/cylinder/cone) y escena
  exporter.rs    # GLB (glTF 2.0 binario), STL binario, OBJ
  generator.rs   # parseo de bloques ```esculpe de la IA -> acciones
  chat.rs        # cliente OpenAI-compatible + adjuntos de imagen
  catalog.rs     # índice JSON de modelos guardados
  settings.rs    # ajustes persistentes (escritura atómica)
```

## Licencia

MIT — ver [LICENSE](LICENSE).