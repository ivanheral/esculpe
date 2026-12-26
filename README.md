# esculpe

Modelador 3D multiplataforma (Windows / Linux / macOS) con chat de IA local.

- **Ventana 16:9** (1280×720 por defecto).
- **Visor GLB 1:1** estilo Blender: órbita (arrastre izquierdo), pan (derecho/medio), zoom (rueda), doble clic para reset; arrastra `.glb`/`.gltf` desde el explorador para cargarlos.
- **Chat** conectado a cualquier IA local con API OpenAI-compatible (Ollama, LM Studio, llama.cpp, …). Admite **adjuntar imágenes** (vision) para proponer cómo modelarlas.
- **Engranaje ⚙** arriba a la derecha: endpoint, modelo, API key, temperatura, tema, formatos de exportación y prompt de sistema. Todo se persiste. Por defecto apunta a basalt (`http://127.0.0.1:8080/v1`, modelo `swift-qwen4-35b-a3b-nvfp4`).
- La IA responde con bloques ` ```esculpe ` que la app traduce en primitivas 3D (cube, sphere, cylinder, cone) con tamaño, posición, color y subdivisión.
- **Catálogo**: guarda la escena con nombre y descripción, exporta en **GLB, STL y OBJ** (configurable) y vuelve a cargarla desde el catálogo.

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