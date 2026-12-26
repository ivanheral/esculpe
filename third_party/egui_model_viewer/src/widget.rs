//! The egui 3D model viewport widget.

use std::fmt;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};

use egui_wgpu::wgpu;
use glam::Mat4;

use crate::camera::OrbitCamera;
use crate::error::ModelError;
use crate::loader::{self, MeshData, ModelBounds};
use crate::renderer::{GpuRenderer, color32_to_wgpu, premultiply_rgba_f64};

// ---------------------------------------------------------------------------
// Bounded single-worker background loader (native targets)
// ---------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
enum LoadRequest {
    File(PathBuf),
    Bytes(Vec<u8>),
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct LoaderShared {
    latest_id: u64,
    active_id: Option<u64>,
    pending: Option<(u64, LoadRequest)>,
    completed: Option<(u64, Result<MeshData, ModelError>)>,
    egui_ctx: Option<egui::Context>,
    worker_running: bool,
    abandoned: bool,
}

#[cfg(not(target_arch = "wasm32"))]
struct BackgroundLoader {
    shared: Arc<Mutex<LoaderShared>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for BackgroundLoader {
    fn default() -> Self {
        Self {
            shared: Arc::new(Mutex::new(LoaderShared::default())),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for BackgroundLoader {
    fn drop(&mut self) {
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        state.abandoned = true;
        state.pending = None;
        state.completed = None;
        state.egui_ctx = None;
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl BackgroundLoader {
    fn set_context(&self, ctx: &egui::Context) {
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if state.egui_ctx.as_ref() != Some(ctx) {
            state.egui_ctx = Some(ctx.clone());
        }
    }

    fn submit(&self, request: LoadRequest) {
        let ctx_to_wake = {
            let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            state.latest_id = state.latest_id.wrapping_add(1);
            let id = state.latest_id;
            state.pending = Some((id, request));
            state.completed = None;

            if !state.worker_running {
                state.worker_running = true;
                let shared = Arc::clone(&self.shared);
                std::thread::spawn(move || Self::worker_loop(shared));
            }
            state.egui_ctx.clone()
        };

        if let Some(ctx) = ctx_to_wake {
            ctx.request_repaint();
        }
    }

    fn cancel(&self) {
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        state.latest_id = state.latest_id.wrapping_add(1);
        state.pending = None;
        state.completed = None;
    }

    fn is_loading(&self) -> bool {
        let state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        state.pending.is_some()
            || state.active_id == Some(state.latest_id) && state.worker_running
            || state
                .completed
                .as_ref()
                .is_some_and(|(id, _)| *id == state.latest_id)
    }

    fn take_completed(&self) -> Option<Result<MeshData, ModelError>> {
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((id, outcome)) = state.completed.take()
            && id == state.latest_id
        {
            return Some(outcome);
        }
        None
    }

    fn worker_loop(shared: Arc<Mutex<LoaderShared>>) {
        loop {
            let next_job = {
                let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
                if state.abandoned {
                    state.pending = None;
                    state.active_id = None;
                    state.worker_running = false;
                    return;
                }
                match state.pending.take() {
                    Some((id, req)) => {
                        state.active_id = Some(id);
                        (id, req)
                    }
                    None => {
                        state.active_id = None;
                        state.worker_running = false;
                        return;
                    }
                }
            };

            let (id, req) = next_job;
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match req {
                LoadRequest::File(path) => loader::load_glb(path),
                LoadRequest::Bytes(bytes) => loader::load_glb_bytes(bytes),
            }))
            .unwrap_or(Err(ModelError::ThreadPanicked));

            let ctx_to_wake = {
                let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
                state.active_id = None;
                if state.abandoned {
                    state.pending = None;
                    state.worker_running = false;
                    return;
                }
                if id == state.latest_id && state.pending.is_none() {
                    state.completed = Some((id, outcome));
                    state.egui_ctx.clone()
                } else {
                    None
                }
            };

            if let Some(ctx) = ctx_to_wake {
                ctx.request_repaint();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Public response & widget
// ---------------------------------------------------------------------------

/// Information returned by [`ModelViewer::show`] each frame.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct ModelViewerResponse {
    /// The underlying [`egui::Response`] for the viewport area (hover, click, context menus, etc.).
    pub response: egui::Response,
    /// `true` if a model finished loading and GPU upload during this frame.
    pub model_loaded: bool,
    /// An error that occurred during the most recent load attempt, if it completed this frame.
    pub error: Option<ModelError>,
}

/// A self-contained, interactive 3D GLB/glTF model viewport widget for `egui` + `wgpu`.
///
/// By default, the viewport background is transparent (`Color32::TRANSPARENT`) so the 3D model
/// blends seamlessly into any `egui` theme (Dark Mode, Light Mode, cards, or floating windows),
/// and the orbit camera automatically frames each newly loaded model.
///
/// # Example
/// ```no_run
/// use egui_model_viewer::{egui, egui_wgpu, ModelViewer};
///
/// fn setup(render_state: &egui_wgpu::RenderState, glb_bytes: &[u8]) -> ModelViewer {
///     ModelViewer::new(render_state).with_bytes(glb_bytes)
/// }
///
/// fn ui(viewer: &mut ModelViewer, ui: &mut egui::Ui) {
///     // Use `ui.add(&mut *viewer)` for standard Widget layout, or `viewer.show(ui)` for load events:
///     let resp = viewer.show(ui);
///     if let Some(err) = resp.error {
///         ui.colored_label(egui::Color32::RED, err.to_string());
///     }
/// }
/// ```
pub struct ModelViewer {
    renderer: Option<GpuRenderer>,
    clear_color: wgpu::Color,
    pending_gpu_mesh: Option<MeshData>,
    camera: OrbitCamera,
    home_camera: OrbitCamera,
    auto_frame: bool,
    #[cfg(not(target_arch = "wasm32"))]
    loader: BackgroundLoader,
    pending_sync_outcome: Option<Result<MeshData, ModelError>>,
    bounds: Option<ModelBounds>,
    last_error: Option<ModelError>,
    fixed_size: Option<egui::Vec2>,
    last_mvp: Option<Mat4>,
    show_grid: bool,
    dirty: bool,
}

impl Default for ModelViewer {
    /// Creates an uninitialized / headless [`ModelViewer`].
    ///
    /// Call [`Self::init_renderer`] (e.g. with `frame.wgpu_render_state()`) to attach `wgpu`
    /// rendering lazily, or construct directly via [`Self::new`] / [`Self::new_optional`].
    fn default() -> Self {
        Self::headless()
    }
}

impl fmt::Debug for ModelViewer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelViewer")
            .field("has_renderer", &self.renderer.is_some())
            .field("camera", &self.camera)
            .field("auto_frame", &self.auto_frame)
            .field("has_model", &self.has_model())
            .field("is_loading", &self.is_loading())
            .field("bounds", &self.bounds)
            .field("fixed_size", &self.fixed_size)
            .finish()
    }
}

impl egui::Widget for &mut ModelViewer {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        self.show(ui).response
    }
}

impl ModelViewer {
    /// Create a responsive model viewport that expands to [`egui::Ui::available_size`].
    ///
    /// Starts with a minimal `1×1` GPU attachment and automatically resizes to the exact
    /// physical pixel dimensions of the UI allocation on the first visible [`Self::show`] call.
    pub fn new(render_state: &egui_wgpu::RenderState) -> Self {
        Self::new_optional(Some(render_state))
    }

    /// Create a model viewport from an optional [`egui_wgpu::RenderState`].
    ///
    /// Accepts `cc.wgpu_render_state.as_ref()` (or `frame.wgpu_render_state()`) directly without
    /// `.expect(...)`. When `render_state` is `None` (for example in headless `egui_kittest`
    /// tests or non-`wgpu` backends), the widget degrades gracefully without panicking.
    pub fn new_optional(render_state: Option<&egui_wgpu::RenderState>) -> Self {
        let clear_color = wgpu::Color::TRANSPARENT;
        let camera = OrbitCamera::default();
        Self {
            renderer: render_state.map(|rs| GpuRenderer::new(rs, 1, 1, clear_color)),
            clear_color,
            pending_gpu_mesh: None,
            camera,
            home_camera: camera,
            auto_frame: true,
            #[cfg(not(target_arch = "wasm32"))]
            loader: BackgroundLoader::default(),
            pending_sync_outcome: None,
            bounds: None,
            last_error: None,
            fixed_size: None,
            last_mvp: None,
            show_grid: true,
            dirty: true,
        }
    }

    /// Create a headless [`ModelViewer`] without a GPU renderer (useful for `#[derive(Default)]`
    /// app structs or headless UI tests). Call [`Self::init_renderer`] later to attach `wgpu`.
    pub fn headless() -> Self {
        Self::new_optional(None)
    }

    /// Lazily attach a [`egui_wgpu::RenderState`] if this viewer was created via [`Self::default`]
    /// or [`Self::headless`]. No-op if the GPU renderer is already initialized.
    pub fn init_renderer(&mut self, render_state: &egui_wgpu::RenderState) {
        if self.renderer.is_none() {
            let mut gpu = GpuRenderer::new(render_state, 1, 1, self.clear_color);
            gpu.set_show_grid(self.show_grid);
            if let Some(mesh) = self.pending_gpu_mesh.take() {
                gpu.upload_mesh(&mesh);
            }
            self.renderer = Some(gpu);
            self.dirty = true;
        }
    }

    /// Create a model viewport with a fixed logical size (`width × height` in egui points).
    pub fn with_size(render_state: &egui_wgpu::RenderState, width: f32, height: f32) -> Self {
        Self::new(render_state).with_fixed_size(egui::vec2(width, height))
    }

    /// Configure a fixed logical viewport size (builder pattern).
    pub fn with_fixed_size(mut self, size: impl Into<egui::Vec2>) -> Self {
        self.set_size(Some(size.into()));
        self
    }

    /// Set a fixed logical size in egui points, or `None` to fill [`egui::Ui::available_size`].
    pub fn set_size(&mut self, size: Option<egui::Vec2>) {
        self.fixed_size = size.map(|s| {
            let w = if s.x.is_finite() { s.x.max(1.0) } else { 320.0 };
            let h = if s.y.is_finite() { s.y.max(1.0) } else { 240.0 };
            egui::vec2(w, h)
        });
        if let Some(sz) = self.fixed_size {
            self.camera.aspect_ratio = sz.x / sz.y;
        }
        self.dirty = true;
    }

    /// Configure the initial and home [`OrbitCamera`] pose (builder pattern).
    pub fn with_camera(mut self, camera: OrbitCamera) -> Self {
        self.set_home_camera(camera);
        self
    }

    /// Set both the active camera and the home camera restored on double-click / [`Self::reset_camera`].
    pub fn set_home_camera(&mut self, camera: OrbitCamera) {
        let current_aspect = self.camera.aspect_ratio;
        self.home_camera = camera;
        self.camera = camera;
        self.camera.aspect_ratio = current_aspect;
        self.dirty = true;
    }

    /// Reset the orbit camera to its configured/auto-framed home pose.
    pub fn reset_camera(&mut self) {
        self.camera.reset_to(&self.home_camera);
        self.dirty = true;
    }

    /// Enable or disable the base grid and X/Y/Z axes overlay (default: `true`).
    pub fn with_show_grid(mut self, show_grid: bool) -> Self {
        self.set_show_grid(show_grid);
        self
    }

    /// Show or hide the base grid and X/Y/Z axes overlay.
    pub fn set_show_grid(&mut self, show_grid: bool) {
        if self.show_grid != show_grid {
            self.show_grid = show_grid;
            if let Some(ref mut gpu) = self.renderer {
                gpu.set_show_grid(show_grid);
            }
            self.dirty = true;
        }
    }

    /// Whether the base grid and axes overlay is currently visible.
    pub fn show_grid(&self) -> bool {
        self.show_grid
    }

    /// Enable or disable automatic camera framing when a new model finishes loading (default: `true`).
    pub fn with_auto_frame(mut self, auto_frame: bool) -> Self {
        self.auto_frame = auto_frame;
        self
    }

    /// Enable or disable automatic camera framing when a new model finishes loading.
    pub fn set_auto_frame(&mut self, auto_frame: bool) {
        self.auto_frame = auto_frame;
    }

    /// Begin loading a `.glb` or `.gltf` file immediately upon construction (builder pattern).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.load_file(path);
        self
    }

    /// Begin loading in-memory `.glb` or embedded `.gltf` bytes upon construction (builder pattern).
    pub fn with_bytes(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.load_bytes(bytes);
        self
    }

    /// Upload pre-parsed [`MeshData`] immediately upon construction (builder pattern).
    pub fn with_mesh_data(mut self, mesh: &MeshData) -> Self {
        self.load_mesh_data(mesh);
        self
    }

    /// Set the viewport background color from any `egui` color (`Color32::TRANSPARENT`,
    /// `Color32::from_rgb(...)`, `ui.visuals().extreme_bg_color`, etc.).
    pub fn set_background_color(&mut self, color: impl Into<egui::Color32>) {
        let wgpu_color = color32_to_wgpu(color.into());
        self.clear_color = wgpu_color;
        if let Some(ref mut gpu) = self.renderer {
            gpu.set_clear_color(wgpu_color);
        }
        self.dirty = true;
    }

    /// Set the viewport background color using the builder pattern.
    pub fn with_background_color(mut self, color: impl Into<egui::Color32>) -> Self {
        self.set_background_color(color);
        self
    }

    /// Set the viewport background clear color (`[r, g, b, a]` in `0.0..=1.0` sRGB).
    ///
    /// Set alpha (`color[3]`) to `0.0` for a transparent background that blends seamlessly
    /// with the underlying `egui` panel.
    pub fn set_clear_color(&mut self, color: [f64; 4]) {
        let wgpu_color = premultiply_rgba_f64(color);
        self.clear_color = wgpu_color;
        if let Some(ref mut gpu) = self.renderer {
            gpu.set_clear_color(wgpu_color);
        }
        self.dirty = true;
    }

    /// Set the viewport background clear color using the builder pattern.
    pub fn with_clear_color(mut self, color: [f64; 4]) -> Self {
        self.set_clear_color(color);
        self
    }

    /// Begin loading a `.glb` or `.gltf` file from disk on a bounded background worker.
    ///
    /// Rapid consecutive calls coalesce so intermediate queued files are skipped rather than
    /// spawning unbounded threads. When parsing finishes, the worker automatically wakes `egui`
    /// via `Context::request_repaint`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_file(&mut self, path: impl Into<PathBuf>) {
        self.pending_sync_outcome = None;
        self.last_error = None;
        self.dirty = true;
        self.loader.submit(LoadRequest::File(path.into()));
    }

    /// Load a self-contained `.glb` (or embedded `data:` `.gltf`) model from raw bytes in memory.
    ///
    /// On native targets, parsing runs on a bounded background worker; on `wasm32`, parsing runs
    /// synchronously and reports completion on the next [`Self::show`] call.
    pub fn load_bytes(&mut self, bytes: impl Into<Vec<u8>>) {
        let bytes: Vec<u8> = bytes.into();
        self.last_error = None;
        self.dirty = true;

        #[cfg(not(target_arch = "wasm32"))]
        {
            self.pending_sync_outcome = None;
            self.loader.submit(LoadRequest::Bytes(bytes));
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.pending_sync_outcome = Some(loader::load_glb_bytes(bytes));
        }
    }

    /// Synchronously upload pre-parsed [`MeshData`] to the GPU, cancelling any pending async load.
    pub fn load_mesh_data(&mut self, mesh: &MeshData) {
        #[cfg(not(target_arch = "wasm32"))]
        self.loader.cancel();
        self.pending_sync_outcome = None;
        self.apply_loaded_mesh(mesh.clone());
    }

    /// Unload the current model from the GPU, cancel any pending load, and clear active errors.
    pub fn clear(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.loader.cancel();
        self.pending_sync_outcome = None;
        self.pending_gpu_mesh = None;
        if let Some(ref mut gpu) = self.renderer {
            gpu.clear_mesh();
        }
        self.bounds = None;
        self.last_error = None;
        self.dirty = true;
    }

    /// Whether a GPU renderer is attached to this viewport.
    pub fn has_renderer(&self) -> bool {
        self.renderer.is_some()
    }

    /// Whether a model is currently loading or awaiting upload on the next frame.
    pub fn is_loading(&self) -> bool {
        if self.pending_sync_outcome.is_some() {
            return true;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.loader.is_loading()
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    /// Whether a valid model is currently loaded.
    pub fn has_model(&self) -> bool {
        self.bounds.is_some()
    }

    /// Original axis-aligned bounding box of the loaded model (before `[-1, 1]` normalization).
    pub fn bounds(&self) -> Option<ModelBounds> {
        self.bounds
    }

    /// Returns the error from the most recent failed load attempt, if any.
    pub fn last_error(&self) -> Option<&ModelError> {
        self.last_error.as_ref()
    }

    /// Shared read-only access to the orbit camera.
    pub fn camera(&self) -> &OrbitCamera {
        &self.camera
    }

    /// Mutable access to the orbit camera for external configuration.
    pub fn camera_mut(&mut self) -> &mut OrbitCamera {
        self.dirty = true;
        &mut self.camera
    }

    /// Render and display the 3D viewport inside any `egui` layout.
    pub fn show(&mut self, ui: &mut egui::Ui) -> ModelViewerResponse {
        #[cfg(not(target_arch = "wasm32"))]
        self.loader.set_context(ui.ctx());

        let mut model_loaded = false;
        let mut error = None;

        // 1. Poll completed background/sync load outcome
        self.poll_loading(&mut model_loaded, &mut error);

        // 2. Determine logical size (fixed or responsive without overflowing collapsed containers)
        let desired_size = self.fixed_size.unwrap_or_else(|| {
            let avail = ui.available_size();
            let w = if avail.x.is_finite() {
                avail.x.max(1.0)
            } else {
                320.0
            };
            let h = if avail.y.is_finite() {
                avail.y.max(1.0)
            } else {
                240.0
            };
            egui::vec2(w, h)
        });

        // 3. Allocate viewport space and process camera interaction
        let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::click_and_drag());

        let safe_w = rect.width().max(1.0);
        let safe_h = rect.height().max(1.0);
        let new_aspect = safe_w / safe_h;
        if (self.camera.aspect_ratio - new_aspect).abs() > 1e-4 {
            self.camera.aspect_ratio = new_aspect;
            self.dirty = true;
        }

        if self
            .camera
            .handle_interaction_with_home(&response, ui, &self.home_camera)
        {
            self.dirty = true;
        }

        let is_visible = ui.is_rect_visible(rect) && !ui.ctx().will_discard();

        // 4. Match offscreen render target resolution to HiDPI physical pixels & render when dirty
        if let Some(ref mut gpu) = self.renderer {
            if is_visible {
                let raw_ppp = ui.ctx().pixels_per_point();
                let ppp = if raw_ppp.is_finite() {
                    raw_ppp.clamp(0.5, 8.0)
                } else {
                    1.0
                };
                let width_px = (safe_w * ppp).round().clamp(1.0, u32::MAX as f32) as u32;
                let height_px = (safe_h * ppp).round().clamp(1.0, u32::MAX as f32) as u32;
                if gpu.resize(width_px, height_px) {
                    self.dirty = true;
                }

                let mvp = self.camera.view_projection_matrix();
                if self.dirty || self.last_mvp != Some(mvp) {
                    let (key_dir, fill_dir) = self.camera.headlight_directions();
                    gpu.render(&mvp, key_dir, fill_dir);
                    self.last_mvp = Some(mvp);
                    self.dirty = false;
                }
            }

            // 5. Paint the resolved texture into the allocated egui rect
            ui.painter().image(
                gpu.texture_id(),
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        } else if is_visible {
            ui.painter()
                .rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
        }

        // 6. Overlay loading spinner or non-intrusive error message inside the viewport rect
        if self.is_loading() {
            if rect.width() >= 8.0 && rect.height() >= 8.0 {
                let side = rect.width().min(rect.height()).min(28.0);
                let spinner_rect =
                    egui::Rect::from_center_size(rect.center(), egui::vec2(side, side));
                egui::Spinner::new().paint_at(ui, spinner_rect);
            }
        } else if let Some(ref err) = self.last_error {
            ui.painter().with_clip_rect(rect).text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("Error: {err}"),
                egui::FontId::proportional(13.0),
                egui::Color32::from_rgb(240, 90, 90),
            );
        }

        ModelViewerResponse {
            response,
            model_loaded,
            error,
        }
    }

    fn apply_loaded_mesh(&mut self, mesh: MeshData) {
        self.bounds = Some(mesh.bounds);
        self.last_error = None;
        if self.auto_frame {
            self.home_camera.frame_radius(mesh.bounding_radius);
            self.camera.reset_to(&self.home_camera);
        }
        if let Some(ref mut gpu) = self.renderer {
            gpu.upload_mesh(&mesh);
            self.pending_gpu_mesh = None;
        } else {
            self.pending_gpu_mesh = Some(mesh);
        }
        self.dirty = true;
    }

    fn poll_loading(&mut self, model_loaded: &mut bool, error: &mut Option<ModelError>) {
        let outcome = if let Some(sync_out) = self.pending_sync_outcome.take() {
            Some(sync_out)
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.loader.take_completed()
            }
            #[cfg(target_arch = "wasm32")]
            {
                None
            }
        };

        let Some(outcome) = outcome else {
            return;
        };

        match outcome {
            Ok(mesh) => {
                self.apply_loaded_mesh(mesh);
                *model_loaded = true;
            }
            Err(err) => {
                self.pending_gpu_mesh = None;
                if let Some(ref mut gpu) = self.renderer {
                    gpu.clear_mesh();
                }
                self.bounds = None;
                self.last_error = Some(err.clone());
                self.dirty = true;
                *error = Some(err);
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn test_background_loader_coalesces_wakes_egui_and_cancels() {
        let loader = BackgroundLoader::default();
        let wake_count = Arc::new(AtomicUsize::new(0));
        let wake_clone = Arc::clone(&wake_count);

        let ctx = egui::Context::default();
        ctx.set_request_repaint_callback(move |_info| {
            wake_clone.fetch_add(1, Ordering::SeqCst);
        });
        loader.set_context(&ctx);

        // Rapidly submit 50 invalid requests; only the latest should complete.
        for i in 0..50 {
            loader.submit(LoadRequest::Bytes(format!("invalid-{i}").into_bytes()));
        }

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut final_result = None;
        while Instant::now() < deadline {
            if let Some(res) = loader.take_completed() {
                final_result = Some(res);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(matches!(final_result, Some(Err(ModelError::Gltf(_)))));
        assert!(!loader.is_loading());
        assert!(
            wake_count.load(Ordering::SeqCst) >= 1,
            "Worker must call Context::request_repaint upon completion"
        );

        // Cancel immediately clears loading state
        loader.submit(LoadRequest::Bytes(b"invalid".to_vec()));
        loader.cancel();
        assert!(!loader.is_loading());
        assert!(loader.take_completed().is_none());
    }

    #[test]
    fn test_headless_widget_and_collapsed_layout_do_not_panic() {
        let ctx = egui::Context::default();
        let mut viewer = ModelViewer::default().with_background_color(egui::Color32::TRANSPARENT);

        // Render inside both a normal panel and a 0x0 collapsed container
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.add(&mut viewer);
            ui.allocate_ui(egui::Vec2::ZERO, |ui| {
                let resp = viewer.show(ui);
                assert!(resp.response.rect.width() <= 2.0);
            });
        });
    }
}
