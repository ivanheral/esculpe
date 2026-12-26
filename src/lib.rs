//! esculpe — modelador 3D con chat de IA local.
//!
//! Visor GLB (1:1) estilo Blender, chat conectado a una IA local
//! (API OpenAI-compatible) y catálogo de modelos exportables
//! (GLB, STL, OBJ).

pub mod app;
pub mod catalog;
pub mod chat;
pub mod exporter;
pub mod generator;
pub mod mesh;
pub mod sculta;
pub mod settings;

pub use app::EsculpeApp;