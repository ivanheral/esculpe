# `egui_model_viewer`

[![Crates.io](https://img.shields.io/crates/v/egui_model_viewer.svg)](https://crates.io/crates/egui_model_viewer)
[![Documentation](https://docs.rs/egui_model_viewer/badge.svg)](https://docs.rs/egui_model_viewer)
[![License](https://img.shields.io/crates/l/egui_model_viewer.svg)](LICENSE-MIT)

A lightweight, self-contained 3D GLB/glTF model viewer widget for [egui](https://github.com/emilk/egui) powered by [wgpu](https://github.com/gfx-rs/wgpu).

Works with both `eframe` and standalone `egui` + `egui-wgpu` applications across Linux, Windows, macOS, and WebAssembly (`wasm32`).

---

## Features

- **Drop-In Ergonomics**: Implements `egui::Widget` (`ui.add(&mut self.viewer)`), blends transparently into Dark & Light `egui` themes out of the box, and auto-frames newly loaded models.
- **Multi-Material GLB / glTF Rendering**: Flattens scene hierarchies, handles per-primitive base color textures (`LINEAR` & `NEAREST` samplers), vertex colors (`COLOR_0`), `doubleSided` meshes, `MASK` / `BLEND` alpha modes, `emissiveFactor`, `KHR_materials_unlit`, and true per-face flat normals.
- **Crisp 4x MSAA & HiDPI Scaling**: Automatically matches offscreen render resolution to physical screen pixels (`pixels_per_point`) and resolves 4x multisampling with premultiplied sRGB gamma encoding.
- **Zero Idle CPU / GPU Overhead**: Re-renders the offscreen attachment only when the camera, viewport size, background color, or model changes, and wakes `egui` from background loading via `Context::request_repaint`.
- **Hardened & Bounded Loader**: Enforces memory, vertex/index, image-decoding, and directory-confinement limits so untrusted or malformed `.glb`/`.gltf` files return typed `ModelError`s without panicking.
- **Interactive Orbit Camera**:
  - **Left Drag**: Orbit around the 3D target point (yaw & pitch).
  - **Right / Middle Drag**: 1:1 world-space panning scaled by zoom distance.
  - **Scroll Wheel / Trackpad Pinch**: Smooth zoom with adaptive near/far clipping planes.
  - **Double Click**: Reset camera to the auto-framed or custom home pose.

---

## Compatibility

| `egui_model_viewer` | `egui` / `egui-wgpu` | `wgpu` | Minimum Rust Version |
|:-------------------:|:--------------------:|:------:|:--------------------:|
| `0.1.0`             | `0.35`               | `29.0` | `1.92` (Rust 2024)   |

---

## Installation

Add to your `Cargo.toml`:

```toml
[dependencies]
egui_model_viewer = "0.1"
eframe = { version = "0.35", features = ["wgpu"] } # if using eframe
```

---

## Quick Start (`eframe`)

```rust
use eframe::{CreationContext, NativeOptions, egui};
use egui_model_viewer::ModelViewer;

struct MyApp {
    viewer: ModelViewer,
}

impl MyApp {
    fn new(cc: &CreationContext<'_>) -> Self {
        // Transparent background + auto-framing out of the box:
        let viewer = ModelViewer::new_optional(cc.wgpu_render_state.as_ref())
            .with_file("assets/model.glb"); // or .with_bytes(include_bytes!(...))

        Self { viewer }
    }
}

impl eframe::App for MyApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("My 3D App");

            // Standard egui Widget syntax (`ui.add(&mut self.viewer)`),
            // or call `self.viewer.show(ui)` to inspect `model_loaded` / `error`:
            ui.add(&mut self.viewer);
        });
    }
}

fn main() -> eframe::Result {
    eframe::run_native(
        "My 3D App",
        NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(MyApp::new(cc)))),
    )
}
```

### Lazy Initialization (`#[derive(Default)]` / Tabs / Modals)

If you prefer `#[derive(Default)]` on your application state or create viewports dynamically inside tabs/modals without threading `CreationContext`:

```rust
#[derive(Default)]
struct InspectorTab {
    viewer: egui_model_viewer::ModelViewer,
}

impl InspectorTab {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, frame: &eframe::Frame) {
        if let Some(render_state) = frame.wgpu_render_state() {
            self.viewer.init_renderer(render_state);
        }
        ui.add(&mut self.viewer);
    }
}
```

---

## Running the Example

Run the bundled interactive viewer example:

```bash
cargo run --example viewer --release
```

Controls in the example:
- **Left click + drag**: Orbit camera around the model.
- **Right / Middle click + drag**: Pan in 3D world space.
- **Scroll wheel / Pinch**: Zoom in / out.
- **Double click**: Reset camera view.
- **Browse / Drag & Drop**: Use the file dialog or drop a `.glb` / `.gltf` file into the window *(Note: on Linux Wayland sessions, `winit` does not yet emit OS file-drop events — run with `WINIT_UNIX_BACKEND=x11 cargo run --example viewer --release` if you want XWayland file drag-and-drop)*.

---

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.
