//! Typed error definitions for model loading and processing.

use thiserror::Error;

/// Errors that can occur when loading or processing a 3D model.
#[non_exhaustive]
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum ModelError {
    /// Failed to parse or load the GLB / glTF data or its referenced resources.
    #[error("Failed to parse GLB/glTF: {0}")]
    Gltf(String),

    /// A model file, buffer, texture, or mesh exceeded configured resource limits.
    #[error("Model resource limit exceeded: {0}")]
    ResourceLimit(String),

    /// The model file contains no scenes.
    #[error("No scenes found in model")]
    NoScenes,

    /// The model contains no valid triangle mesh vertices.
    #[error("No valid triangle mesh vertices found in model")]
    EmptyMesh,

    /// Background loading thread panicked.
    #[error("Loading thread panicked")]
    ThreadPanicked,
}
