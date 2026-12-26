//! # `egui_model_viewer`
//!
//! A lightweight, self-contained 3D GLB/glTF model viewer widget for [`egui`](https://github.com/emilk/egui)
//! powered by [`wgpu`](https://github.com/gfx-rs/wgpu).
//!
//! ## Quick Start (with `eframe`)
//!
//! ```no_run
//! use eframe::{CreationContext, NativeOptions, egui};
//! use egui_model_viewer::ModelViewer;
//!
//! struct MyApp {
//!     viewer: ModelViewer,
//! }
//!
//! impl MyApp {
//!     pub fn new(cc: &CreationContext<'_>) -> Self {
//!         let viewer = ModelViewer::new_optional(cc.wgpu_render_state.as_ref());
//!         #[cfg(not(target_arch = "wasm32"))]
//!         let viewer = viewer.with_file("path/to/model.glb");
//!         Self { viewer }
//!     }
//! }
//!
//! impl eframe::App for MyApp {
//!     fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
//!         egui::CentralPanel::default().show(ui, |ui| {
//!             ui.add(&mut self.viewer);
//!         });
//!     }
//! }
//!
//! fn main() -> eframe::Result {
//!     eframe::run_native(
//!         "3D Viewer",
//!         NativeOptions {
//!             renderer: eframe::Renderer::Wgpu,
//!             ..Default::default()
//!         },
//!         Box::new(|cc| Ok(Box::new(MyApp::new(cc)))),
//!     )
//! }
//! ```

#![warn(missing_docs)]
#![warn(clippy::all)]

pub use egui;
pub use egui_wgpu;
pub use glam;

mod camera;
pub mod error;
pub mod loader;
mod renderer;
mod widget;

pub use camera::OrbitCamera;
pub use error::ModelError;
pub use loader::{
    AlphaMode, FilterMode, MeshData, ModelBounds, PrimitiveData, TextureImage, Vertex, WrapMode,
    load_glb, load_glb_bytes, normalize_primitives, normalize_vertices,
};
pub use widget::{ModelViewer, ModelViewerResponse};
