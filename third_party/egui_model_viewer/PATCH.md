# Parche local de `egui_model_viewer` 0.1.0

Este directorio contiene una copia vendorizada de `egui_model_viewer` `0.1.0`
(`MIT OR Apache-2.0`; ver [LICENSE-MIT](LICENSE-MIT) y [LICENSE-APACHE](LICENSE-APACHE)).

## Cambios respecto al crate upstream

- `Cargo.toml`: manifiesto simplificado para uso como dependencia por `path`.
- `src/renderer.rs`:
  - Gizmo estático con cuadrícula en el plano base y ejes X (rojo), Y (verde) y Z (azul).
  - La altura `y` del plano base se ajusta automáticamente al `min_y` normalizado de la
    malla cargada (con `-1.0` como valor por defecto cuando no hay modelo).
  - El color de la cuadrícula se adapta al brillo del color de fondo (`clear_color`)
    convirtiendo sRGB → lineal antes de pasar por `shader.wgsl`.
  - Soporte opcional `set_show_grid(bool)` en `GpuRenderer` para mostrar u ocultar la cuadrícula y los ejes.
- `src/widget.rs`:
  - Expone `with_show_grid`, `set_show_grid` y `show_grid` en `ModelViewer`, marcando `dirty = true` al alternar.
- No se modifica `src/loader.rs`, `src/camera.rs` ni `src/shader.wgsl`.
