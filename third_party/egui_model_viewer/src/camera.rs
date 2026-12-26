//! Orbital camera implementation for 3D viewport navigation.

use egui::PointerButton;
use glam::{Mat4, Vec3};

/// An orbital camera that rotates, pans, and zooms around a 3D target point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitCamera {
    /// Horizontal rotation angle in radians around the world Y axis.
    pub yaw: f32,
    /// Vertical elevation angle in radians (clamped to prevent gimbal flipping).
    pub pitch: f32,
    /// Distance from the camera eye to [`Self::target`].
    pub distance: f32,
    /// 3D world-space point that the camera looks at and orbits around.
    pub target: Vec3,
    /// Minimum vertical/horizontal field of view in radians.
    pub fov_y_radians: f32,
    /// Viewport aspect ratio (`width / height`).
    pub aspect_ratio: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.15,
            distance: 3.5,
            target: Vec3::ZERO,
            fov_y_radians: 45.0_f32.to_radians(),
            aspect_ratio: 1.0,
        }
    }
}

impl OrbitCamera {
    /// Construct a new [`OrbitCamera`] with default orbital settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Configure initial `yaw` and `pitch` angles in radians (builder pattern).
    pub fn with_yaw_pitch(mut self, yaw: f32, pitch: f32) -> Self {
        self.yaw = yaw;
        self.pitch = pitch;
        self
    }

    /// Configure initial orbital `distance` from [`Self::target`] (builder pattern).
    pub fn with_distance(mut self, distance: f32) -> Self {
        self.distance = distance;
        self
    }

    /// Configure initial 3D look-at `target` (builder pattern).
    pub fn with_target(mut self, target: Vec3) -> Self {
        self.target = target;
        self
    }

    /// Configure field of view in radians (builder pattern).
    pub fn with_fov_y(mut self, fov_y_radians: f32) -> Self {
        self.fov_y_radians = fov_y_radians;
        self
    }

    /// Adjust [`Self::distance`] and center [`Self::target`] at the origin so a bounding sphere
    /// of `radius` fits comfortably inside the viewport at any orbit angle.
    pub fn frame_radius(&mut self, radius: f32) {
        let r = if radius.is_finite() && radius > 1e-4 {
            radius
        } else {
            1.0
        };
        let half_fov = (self.safe_fov() * 0.5).clamp(0.05, 1.4);
        self.distance = ((r / half_fov.sin()) * 1.12).clamp(0.05, 1.0e5);
        self.target = Vec3::ZERO;
    }

    /// Reset the camera to its default orbital orientation, distance, and target.
    pub fn reset(&mut self) {
        self.reset_to(&Self::default());
    }

    /// Restore orbital orientation, distance, and target from a reference `home` camera
    /// while preserving the current viewport [`Self::aspect_ratio`].
    pub fn reset_to(&mut self, home: &Self) {
        self.yaw = home.safe_yaw();
        self.pitch = home.safe_pitch();
        self.distance = home.safe_distance();
        self.target = home.safe_target();
        self.fov_y_radians = home.safe_fov();
    }

    fn safe_yaw(&self) -> f32 {
        if self.yaw.is_finite() { self.yaw } else { 0.0 }
    }

    fn safe_pitch(&self) -> f32 {
        if self.pitch.is_finite() {
            self.pitch.clamp(-1.54, 1.54)
        } else {
            0.15
        }
    }

    fn safe_distance(&self) -> f32 {
        if self.distance.is_finite() {
            self.distance.clamp(1e-3, 1.0e5)
        } else {
            3.5
        }
    }

    fn safe_target(&self) -> Vec3 {
        if self.target.is_finite() {
            self.target
        } else {
            Vec3::ZERO
        }
    }

    fn safe_fov(&self) -> f32 {
        if self.fov_y_radians.is_finite() {
            self.fov_y_radians
                .clamp(1.0_f32.to_radians(), 179.0_f32.to_radians())
        } else {
            45.0_f32.to_radians()
        }
    }

    fn safe_aspect(&self) -> f32 {
        if self.aspect_ratio.is_finite() && self.aspect_ratio > 1e-4 {
            self.aspect_ratio
        } else {
            1.0
        }
    }

    /// Effective vertical FOV: widens vertical FOV when `aspect_ratio < 1.0` so narrow portrait
    /// or sidebar viewports never clip models horizontally.
    fn effective_fov_y(&self) -> f32 {
        let fov = self.safe_fov();
        let aspect = self.safe_aspect();
        if aspect < 1.0 {
            let widened = 2.0 * ((fov * 0.5).tan() / aspect).atan();
            widened.clamp(1.0_f32.to_radians(), 150.0_f32.to_radians())
        } else {
            fov
        }
    }

    /// Update yaw and pitch from an egui primary drag interaction.
    pub fn handle_drag(&mut self, response: &egui::Response) -> bool {
        if response.dragged_by(PointerButton::Primary) {
            let delta = response.drag_delta();
            if delta.is_finite() && (delta.x != 0.0 || delta.y != 0.0) {
                self.yaw = self.safe_yaw() - delta.x * 0.01;
                self.pitch = (self.safe_pitch() + delta.y * 0.01).clamp(-1.54, 1.54);
                return true;
            }
        }
        false
    }

    /// Pan [`Self::target`] in world space perpendicular to the view direction so the
    /// model tracks 1:1 with pointer movement at any zoom distance and aspect ratio.
    pub fn pan_by_points(&mut self, delta_points: egui::Vec2, viewport_height_points: f32) {
        if !delta_points.is_finite() || !viewport_height_points.is_finite() {
            return;
        }
        let (_, right, up) = self.basis_vectors();
        let dist = self.safe_distance();
        let fov = self.effective_fov_y();
        let world_per_point = 2.0 * dist * (fov * 0.5).tan() / viewport_height_points.max(1.0);
        self.target =
            self.safe_target() + (-right * delta_points.x + up * delta_points.y) * world_per_point;
    }

    /// Handles complete camera interaction, resetting to [`OrbitCamera::default`] on double-click.
    pub fn handle_interaction(&mut self, response: &egui::Response, ui: &egui::Ui) -> bool {
        self.handle_interaction_with_home(response, ui, &Self::default())
    }

    /// Handles complete camera interaction:
    /// - **Primary Drag**: Orbit around [`Self::target`] (yaw & pitch)
    /// - **Secondary or Middle Drag**: World-space pan perpendicular to view direction
    /// - **Scroll Wheel / Trackpad Pinch**: Smooth zoom in / out (consumes scroll delta so parent `ScrollArea`s do not scroll)
    /// - **Double Click**: Reset camera to `home`
    ///
    /// Returns `true` if any camera parameter changed.
    pub fn handle_interaction_with_home(
        &mut self,
        response: &egui::Response,
        ui: &egui::Ui,
        home: &Self,
    ) -> bool {
        let mut changed = false;

        // 1. Primary drag: Orbit around target
        if self.handle_drag(response) {
            changed = true;
        }

        // 2. Secondary or middle button drag: World-space pan
        if response.dragged_by(PointerButton::Secondary)
            || response.dragged_by(PointerButton::Middle)
        {
            let delta = response.drag_delta();
            if delta.is_finite() && (delta.x != 0.0 || delta.y != 0.0) {
                self.pan_by_points(delta, response.rect.height());
                changed = true;
            }
        }

        // 3. Scroll wheel & trackpad pinch zoom when hovering over viewport
        if response.hovered() {
            let (scroll_y, zoom_delta) = ui.input_mut(|i| {
                let sy = i.smooth_scroll_delta.y;
                if sy != 0.0 {
                    i.smooth_scroll_delta.y = 0.0;
                }
                let zd = i.zoom_delta();
                (sy, zd)
            });

            let mut dist = self.safe_distance();
            if scroll_y.is_finite() && scroll_y.abs() > 0.0 {
                let factor = 1.0 - (scroll_y * 0.002).clamp(-0.5, 0.5);
                dist = (dist * factor).clamp(0.05, 500.0);
            }
            if zoom_delta.is_finite() && zoom_delta > 0.0 && (zoom_delta - 1.0).abs() > 1e-4 {
                dist = (dist / zoom_delta.clamp(0.2, 5.0)).clamp(0.05, 500.0);
            }

            if (dist - self.distance).abs() > f32::EPSILON {
                self.distance = dist;
                changed = true;
            }
        }

        // 4. Double click resets camera view to home pose
        if response.double_clicked() {
            self.reset_to(home);
            changed = true;
        }

        changed
    }

    /// Offset vector from [`Self::target`] to the camera eye.
    fn eye_offset(&self) -> Vec3 {
        let dist = self.safe_distance();
        let pitch = self.safe_pitch();
        let yaw = self.safe_yaw();
        Vec3::new(
            dist * pitch.cos() * yaw.sin(),
            dist * pitch.sin(),
            dist * pitch.cos() * yaw.cos(),
        )
    }

    /// Orthonormal `(forward, right, up)` basis vectors for the current camera orientation.
    pub fn basis_vectors(&self) -> (Vec3, Vec3, Vec3) {
        let forward = (-self.eye_offset()).try_normalize().unwrap_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);
        let up = right.cross(forward).try_normalize().unwrap_or(Vec3::Y);
        (forward, right, up)
    }

    /// Camera-relative `(key_light_dir, fill_light_dir)` unit vectors pointing toward the lights.
    pub fn headlight_directions(&self) -> (Vec3, Vec3) {
        let (forward, right, up) = self.basis_vectors();
        let key = (-forward + right * 0.6 + up * 0.8)
            .try_normalize()
            .unwrap_or(Vec3::Y);
        let fill = (-forward * 0.4 - right * 0.7 - up * 0.2)
            .try_normalize()
            .unwrap_or(Vec3::Z);
        (key, fill)
    }

    /// Calculate the current camera eye position in world space.
    pub fn eye_position(&self) -> Vec3 {
        self.safe_target() + self.eye_offset()
    }

    /// Compute the combined `projection × view` matrix for `wgpu` (`[0, 1]` depth range).
    pub fn view_projection_matrix(&self) -> Mat4 {
        let target = self.safe_target();
        let eye = target + self.eye_offset();
        let (_, _, up) = self.basis_vectors();
        let view = glam::camera::rh::view::look_at_mat4(eye, target, up);

        let dist = self.safe_distance();
        let z_near = (dist * 0.01).clamp(0.001, 0.1);
        let z_far = (dist * 100.0).max(100.0);
        let proj = glam::camera::rh::proj::directx::perspective(
            self.effective_fov_y(),
            self.safe_aspect(),
            z_near,
            z_far,
        );
        proj * view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_camera_default_and_builders() {
        let camera = OrbitCamera::new()
            .with_yaw_pitch(0.5, -0.2)
            .with_distance(6.0)
            .with_target(Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(camera.yaw, 0.5);
        assert_eq!(camera.pitch, -0.2);
        assert_eq!(camera.distance, 6.0);
        assert_eq!(camera.target, Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn test_camera_reset_to_home() {
        let home = OrbitCamera::new()
            .with_yaw_pitch(0.4, 0.2)
            .with_distance(5.2);
        let mut camera = OrbitCamera {
            yaw: 1.9,
            pitch: 0.8,
            distance: 15.0,
            target: Vec3::new(2.0, -1.0, 0.5),
            fov_y_radians: 1.0,
            aspect_ratio: 1.75,
        };
        camera.reset_to(&home);
        assert!((camera.yaw - 0.4).abs() < 1e-6);
        assert!((camera.pitch - 0.2).abs() < 1e-6);
        assert!((camera.distance - 5.2).abs() < 1e-6);
        assert_eq!(camera.target, Vec3::ZERO);
        assert_eq!(camera.aspect_ratio, 1.75);
    }

    #[test]
    fn test_frame_radius_and_narrow_sidebar_projection_fits_cube() {
        let mut camera = OrbitCamera {
            yaw: std::f32::consts::FRAC_PI_4,
            pitch: 0.6,
            aspect_ratio: 0.35, // Narrow right-hand inspector sidebar!
            ..Default::default()
        };
        camera.frame_radius(3.0_f32.sqrt()); // Worst-case [-1, 1]^3 cube diagonal

        let mvp = camera.view_projection_matrix();
        for &x in &[-1.0_f32, 1.0] {
            for &y in &[-1.0_f32, 1.0] {
                for &z in &[-1.0_f32, 1.0] {
                    let clip = mvp * glam::Vec4::new(x, y, z, 1.0);
                    let ndc = clip.truncate() / clip.w;
                    assert!(
                        ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0 && (0.0..=1.0).contains(&ndc.z),
                        "Cube corner ({x}, {y}, {z}) clipped in narrow sidebar: NDC = {ndc:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_view_projection_matrix_adversarial_inputs() {
        let adversarial_cameras = [
            OrbitCamera::default(),
            OrbitCamera {
                distance: 0.0,
                ..Default::default()
            },
            OrbitCamera {
                distance: -50.0,
                ..Default::default()
            },
            OrbitCamera {
                pitch: std::f32::consts::FRAC_PI_2,
                ..Default::default()
            },
            OrbitCamera {
                pitch: -std::f32::consts::FRAC_PI_2,
                ..Default::default()
            },
            OrbitCamera {
                yaw: f32::NAN,
                pitch: f32::INFINITY,
                distance: f32::NAN,
                target: Vec3::splat(f32::NAN),
                fov_y_radians: 0.0,
                aspect_ratio: -1.0,
            },
        ];

        for camera in adversarial_cameras {
            let matrix = camera.view_projection_matrix();
            for val in matrix.to_cols_array() {
                assert!(
                    val.is_finite(),
                    "Matrix contains non-finite value: {matrix:?}"
                );
            }
            let (key, fill) = camera.headlight_directions();
            assert!(key.is_finite());
            assert!(fill.is_finite());
        }
    }

    #[test]
    fn test_eye_position_and_pan() {
        let mut camera = OrbitCamera {
            yaw: 0.0,
            pitch: 0.0,
            distance: 4.0,
            ..Default::default()
        };
        let eye = camera.eye_position();
        assert!((eye.x).abs() < 1e-5);
        assert!((eye.y).abs() < 1e-5);
        assert!((eye.z - 4.0).abs() < 1e-5);

        camera.pan_by_points(egui::vec2(50.0, -25.0), 500.0);
        assert!(camera.target.x < 0.0, "Dragging right moves target left");
        assert!(camera.target.y < 0.0, "Dragging up moves target down");
    }
}
