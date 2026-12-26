//! esculpe — modelador 3D con chat de IA local.
//!
//! Visor GLB (1:1) estilo Blender, chat conectado a una IA local
//! (API OpenAI-compatible), motores externos y exportación (GLB, STL, OBJ, 3MF, STEP).

pub mod app;
pub mod chat;
pub mod engine;
pub mod exporter;
pub mod generator;
pub mod mesh;
pub mod settings;
mod ui;

pub use app::EsculpeApp;