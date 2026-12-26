//! Primitivas y escena del modelador.
//!
//! La escena se compone de mallas (una por primitiva) con posición,
//! color y normals. Las primitivas se generan proceduralmente.

use serde::{Deserialize, Serialize};

/// Vértice de una malla: posición y normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
}

/// Una malla de la escena: triángulos indexados + color de material.
#[derive(Clone, Debug)]
pub struct Mesh {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub color: [u8; 3],
}

/// Primitiva pedida por el usuario (o por la IA en el chat).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrimitiveKind {
    Cube,
    Sphere,
    Cylinder,
    Cone,
}

/// Petición de construcción de una primitiva.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrimitiveSpec {
    pub kind: PrimitiveKind,
    pub name: String,
    /// Tamaño/arista (cube), radio (sphere/cylinder/cone).
    pub size: f32,
    /// Alturaextra para cilindro/cono (0 = usa `size`).
    #[serde(default)]
    pub height: f32,
    pub position: [f32; 3],
    /// Color RGB 0-255.
    pub color: [u8; 3],
    #[serde(default = "default_segments")]
    pub segments: u32,
}

fn default_segments() -> u32 {
    24
}

impl Default for PrimitiveSpec {
    fn default() -> Self {
        Self {
            kind: PrimitiveKind::Cube,
            name: "pieza".into(),
            size: 1.0,
            height: 0.0,
            position: [0.0, 0.0, 0.0],
            color: [180, 180, 190],
            segments: default_segments(),
        }
    }
}

/// Escena completa: lista de mallas.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub meshes: Vec<Mesh>,
}

impl Scene {
    pub fn add(&mut self, mesh: Mesh) {
        self.meshes.push(mesh);
    }

    pub fn clear(&mut self) {
        self.meshes.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.meshes.is_empty()
    }
}

fn translate(v: &Vertex, p: [f32; 3]) -> Vertex {
    Vertex {
        pos: [v.pos[0] + p[0], v.pos[1] + p[1], v.pos[2] + p[2]],
        normal: v.normal,
    }
}

/// Construye la malla de una primitiva situada en `spec.position`.
pub fn build_primitive(spec: &PrimitiveSpec) -> Mesh {
    let (mut vertices, indices) = match spec.kind {
        PrimitiveKind::Cube => cube(spec.size),
        PrimitiveKind::Sphere => uv_sphere(spec.size, spec.segments),
        PrimitiveKind::Cylinder => {
            let h = if spec.height > 0.0 { spec.height } else { spec.size };
            cylinder(spec.size, h, spec.segments)
        }
        PrimitiveKind::Cone => {
            let h = if spec.height > 0.0 { spec.height } else { spec.size };
            cone(spec.size, h, spec.segments)
        }
    };
    for v in &mut vertices {
        *v = translate(v, spec.position);
    }
    Mesh {
        name: spec.name.clone(),
        vertices,
        indices,
        color: spec.color,
    }
}

fn cube(s: f32) -> (Vec<Vertex>, Vec<u32>) {
    let h = s / 2.0;
    // 6 caras × 4 vértices, normals por cara.
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([0.0, 0.0, h], [[-h, -h, h], [h, -h, h], [h, h, h], [-h, h, h]]),   // +Z
        ([0.0, 0.0, -h], [[h, -h, -h], [-h, -h, -h], [-h, h, -h], [h, h, -h]]), // -Z
        ([h, 0.0, 0.0], [[h, -h, h], [h, -h, -h], [h, h, -h], [h, h, h]]),   // +X
        ([-h, 0.0, 0.0], [[-h, -h, -h], [-h, -h, h], [-h, h, h], [-h, h, -h]]), // -X
        ([0.0, h, 0.0], [[-h, h, h], [h, h, h], [h, h, -h], [-h, h, -h]]),   // +Y
        ([0.0, -h, 0.0], [[-h, -h, -h], [h, -h, -h], [h, -h, h], [-h, -h, h]]), // -Y
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (normal, corners) in faces {
        let base = vertices.len() as u32;
        for c in corners {
            vertices.push(Vertex { pos: c, normal });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (vertices, indices)
}

fn uv_sphere(r: f32, segments: u32) -> (Vec<Vertex>, Vec<u32>) {
    let segs = segments.max(3) as usize;
    let rings = (segs / 2).max(2);
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for ring in 0..=rings {
        let phi = std::f32::consts::PI * ring as f32 / rings as f32;
        for seg in 0..segs {
            let theta = 2.0 * std::f32::consts::PI * seg as f32 / segs as f32;
            let normal = [
                phi.sin() * theta.cos(),
                phi.cos(),
                phi.sin() * theta.sin(),
            ];
            vertices.push(Vertex {
                pos: [normal[0] * r, normal[1] * r, normal[2] * r],
                normal,
            });
        }
    }
    for ring in 0..rings {
        for seg in 0..segs {
            let a = ring * segs + seg;
            let b = ring * segs + (seg + 1) % segs;
            let c = (ring + 1) * segs + seg;
            let d = (ring + 1) * segs + (seg + 1) % segs;
            indices.extend_from_slice(&[a as u32, c as u32, b as u32]);
            indices.extend_from_slice(&[b as u32, c as u32, d as u32]);
        }
    }
    (vertices, indices)
}

fn cylinder(r: f32, h: f32, segments: u32) -> (Vec<Vertex>, Vec<u32>) {
    let segs = segments.max(3) as usize;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    // Cuerpo lateral: dos vértices por segmento (abajo/arriba), emparejados.
    for seg in 0..segs {
        let theta = 2.0 * std::f32::consts::PI * seg as f32 / segs as f32;
        let (cx, cz) = (theta.cos(), theta.sin());
        vertices.push(Vertex { pos: [cx * r, -h / 2.0, cz * r], normal: [cx, 0.0, cz] });
        vertices.push(Vertex { pos: [cx * r, h / 2.0, cz * r], normal: [cx, 0.0, cz] });
    }
    // Triangulación del cuerpo: vértices pares = abajo, impares = arriba.
    for seg in 0..segs {
        let a = (2 * seg) as u32;
        let b = (2 * seg + 1) as u32;
        let c = (2 * ((seg + 1) % segs)) as u32;
        let d = (2 * ((seg + 1) % segs) + 1) as u32;
        indices.extend_from_slice(&[a, c, b, b, c, d]);
    }
    // Tapas (fan desde el centro).
    let top_center = vertices.len() as u32;
    vertices.push(Vertex { pos: [0.0, h / 2.0, 0.0], normal: [0.0, 1.0, 0.0] });
    let bottom_center = vertices.len() as u32;
    vertices.push(Vertex { pos: [0.0, -h / 2.0, 0.0], normal: [0.0, -1.0, 0.0] });
    for seg in 0..segs {
        let theta = 2.0 * std::f32::consts::PI * seg as f32 / segs as f32;
        let theta2 = 2.0 * std::f32::consts::PI * ((seg + 1) % segs) as f32 / segs as f32;
        let (x1, z1) = (theta.cos() * r, theta.sin() * r);
        let (x2, z2) = (theta2.cos() * r, theta2.sin() * r);
        let t1 = vertices.len() as u32;
        vertices.push(Vertex { pos: [x1, h / 2.0, z1], normal: [0.0, 1.0, 0.0] });
        let t2 = vertices.len() as u32;
        vertices.push(Vertex { pos: [x2, h / 2.0, z2], normal: [0.0, 1.0, 0.0] });
        indices.extend_from_slice(&[top_center, t1, t2]);
        let b1 = vertices.len() as u32;
        vertices.push(Vertex { pos: [x1, -h / 2.0, z1], normal: [0.0, -1.0, 0.0] });
        let b2 = vertices.len() as u32;
        vertices.push(Vertex { pos: [x2, -h / 2.0, z2], normal: [0.0, -1.0, 0.0] });
        indices.extend_from_slice(&[bottom_center, b2, b1]);
    }
    (vertices, indices)
}

fn cone(r: f32, h: f32, segments: u32) -> (Vec<Vertex>, Vec<u32>) {
    let segs = segments.max(3) as usize;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let slope = (r * r + h * h).sqrt();
    let ny = r / slope;
    let nr = h / slope;
    // Lateral: vértice base y ápice por segmento.
    for seg in 0..segs {
        let theta = 2.0 * std::f32::consts::PI * seg as f32 / segs as f32;
        let theta2 = 2.0 * std::f32::consts::PI * ((seg + 1) % segs) as f32 / segs as f32;
        let (cx, cz) = (theta.cos(), theta.sin());
        let (cx2, cz2) = (theta2.cos(), theta2.sin());
        let n1 = [cx * nr, ny, cz * nr];
        let n2 = [cx2 * nr, ny, cz2 * nr];
        let b1 = vertices.len() as u32;
        vertices.push(Vertex { pos: [cx * r, -h / 2.0, cz * r], normal: n1 });
        let b2 = vertices.len() as u32;
        vertices.push(Vertex { pos: [cx2 * r, -h / 2.0, cz2 * r], normal: n2 });
        let apex = vertices.len() as u32;
        vertices.push(Vertex { pos: [0.0, h / 2.0, 0.0], normal: n1 });
        indices.extend_from_slice(&[b1, b2, apex]);
    }
    // Tapa inferior.
    let center = vertices.len() as u32;
    vertices.push(Vertex { pos: [0.0, -h / 2.0, 0.0], normal: [0.0, -1.0, 0.0] });
    for seg in 0..segs {
        let theta = 2.0 * std::f32::consts::PI * seg as f32 / segs as f32;
        let theta2 = 2.0 * std::f32::consts::PI * ((seg + 1) % segs) as f32 / segs as f32;
        let t1 = vertices.len() as u32;
        vertices.push(Vertex { pos: [theta.cos() * r, -h / 2.0, theta.sin() * r], normal: [0.0, -1.0, 0.0] });
        let t2 = vertices.len() as u32;
        vertices.push(Vertex { pos: [theta2.cos() * r, -h / 2.0, theta2.sin() * r], normal: [0.0, -1.0, 0.0] });
        indices.extend_from_slice(&[center, t2, t1]);
    }
    (vertices, indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_has_24_vertices_36_indices() {
        let spec = PrimitiveSpec { kind: PrimitiveKind::Cube, ..Default::default() };
        let mesh = build_primitive(&spec);
        assert_eq!(mesh.vertices.len(), 24);
        assert_eq!(mesh.indices.len(), 36);
    }

    #[test]
    fn sphere_indices_valid() {
        let spec = PrimitiveSpec { kind: PrimitiveKind::Sphere, size: 1.0, segments: 8, ..Default::default() };
        let mesh = build_primitive(&spec);
        assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.vertices.len()));
        assert!(!mesh.indices.is_empty());
    }

    #[test]
    fn cylinder_and_cone_indices_valid() {
        for kind in [PrimitiveKind::Cylinder, PrimitiveKind::Cone] {
            let spec = PrimitiveSpec { kind, size: 1.0, height: 2.0, segments: 12, ..Default::default() };
            let mesh = build_primitive(&spec);
            assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.vertices.len()));
            assert_eq!(mesh.indices.len() % 3, 0);
        }
    }

    #[test]
    fn position_translation_applied() {
        let spec = PrimitiveSpec {
            kind: PrimitiveKind::Cube,
            position: [10.0, 0.0, 0.0],
            ..Default::default()
        };
        let mesh = build_primitive(&spec);
        assert!(mesh.vertices.iter().all(|v| v.pos[0] >= 10.0 - 0.5 - 1e-6));
    }
}