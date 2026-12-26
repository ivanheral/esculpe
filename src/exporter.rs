//! Exportación de la escena a GLB (glTF 2.0 binario), STL binario y OBJ.

use crate::mesh::Scene;

/// Convierte un canal sRGB `[0, 1]` a espacio lineal (especificación glTF 2.0).
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn color_factor(color: [u8; 3]) -> [f32; 4] {
    [
        srgb_to_linear(color[0] as f32 / 255.0),
        srgb_to_linear(color[1] as f32 / 255.0),
        srgb_to_linear(color[2] as f32 / 255.0),
        1.0,
    ]
}

fn sanitize_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = clean.trim_matches('_');
    if trimmed.is_empty() {
        "pieza".into()
    } else {
        trimmed.into()
    }
}

/// Exporta la escena a un GLB autocontenido (una malla por primitiva).
pub fn to_glb(scene: &Scene) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<serde_json::Value> = Vec::new();
    let mut accessors: Vec<serde_json::Value> = Vec::new();
    let mut meshes: Vec<serde_json::Value> = Vec::new();
    let mut nodes: Vec<serde_json::Value> = Vec::new();
    let mut materials: Vec<serde_json::Value> = Vec::new();

    let mut push_buf = |bin: &mut Vec<u8>, data: &[u8], target: u32| -> usize {
        // Alinear a 4 bytes.
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let offset = bin.len();
        bin.extend_from_slice(data);
        buffer_views.push(serde_json::json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": data.len(),
            "target": target,
        }));
        buffer_views.len() - 1
    };

    for mesh in &scene.meshes {
        let pos_bytes: Vec<u8> = mesh
            .vertices
            .iter()
            .flat_map(|v| v.pos.to_vec())
            .flat_map(|f| f.to_le_bytes())
            .collect();
        let nrm_bytes: Vec<u8> = mesh
            .vertices
            .iter()
            .flat_map(|v| v.normal.to_vec())
            .flat_map(|f| f.to_le_bytes())
            .collect();
        let idx_bytes: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();

        let pos_view = push_buf(&mut bin, &pos_bytes, 34962);
        let nrm_view = push_buf(&mut bin, &nrm_bytes, 34962);
        let idx_view = push_buf(&mut bin, &idx_bytes, 34963);

        let mut mn = [f32::MAX; 3];
        let mut mx = [f32::MIN; 3];
        for v in &mesh.vertices {
            for k in 0..3 {
                mn[k] = mn[k].min(v.pos[k]);
                mx[k] = mx[k].max(v.pos[k]);
            }
        }

        accessors.push(serde_json::json!({
            "bufferView": pos_view,
            "componentType": 5126,
            "count": mesh.vertices.len(),
            "type": "VEC3",
            "min": mn,
            "max": mx,
        }));
        let pos_acc = accessors.len() - 1;
        accessors.push(serde_json::json!({
            "bufferView": nrm_view,
            "componentType": 5126,
            "count": mesh.vertices.len(),
            "type": "VEC3",
        }));
        let nrm_acc = accessors.len() - 1;
        accessors.push(serde_json::json!({
            "bufferView": idx_view,
            "componentType": 5125,
            "count": mesh.indices.len(),
            "type": "SCALAR",
        }));
        let idx_acc = accessors.len() - 1;

        materials.push(serde_json::json!({
            "name": format!("{}-mat", mesh.name),
            "pbrMetallicRoughness": {
                "baseColorFactor": color_factor(mesh.color),
                "metallicFactor": 0.1,
                "roughnessFactor": 0.8,
            },
        }));
        let mat = materials.len() - 1;

        meshes.push(serde_json::json!({
            "name": mesh.name,
            "primitives": [{
                "attributes": { "POSITION": pos_acc, "NORMAL": nrm_acc },
                "indices": idx_acc,
                "material": mat,
            }],
        }));
        nodes.push(serde_json::json!({ "mesh": meshes.len() - 1, "name": mesh.name }));
    }

    // glTF 2.0 prohíbe buffers con byteLength == 0.
    let gltf = if nodes.is_empty() {
        serde_json::json!({
            "asset": { "version": "2.0", "generator": "esculpe" },
        })
    } else {
        serde_json::json!({
            "asset": { "version": "2.0", "generator": "esculpe" },
            "scene": 0,
            "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
            "nodes": nodes,
            "meshes": meshes,
            "materials": materials,
            "accessors": accessors,
            "bufferViews": buffer_views,
            "buffers": [{ "byteLength": bin.len() }],
        })
    };

    let mut json_str = serde_json::to_string(&gltf).expect("glTF JSON válido");
    while !json_str.len().is_multiple_of(4) {
        json_str.push(' ');
    }
    let json_bytes = json_str.as_bytes();

    let bin_chunk_len = if bin.is_empty() { 0 } else { 8 + bin.len() };
    let total = 12 + 8 + json_bytes.len() + bin_chunk_len;
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF"); // magic
    glb.extend_from_slice(&2u32.to_le_bytes()); // version
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    // Chunk JSON.
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes()); // JSON
    glb.extend_from_slice(json_bytes);
    // Chunk BIN solo si hay geometría.
    if !bin.is_empty() {
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E4942u32.to_le_bytes()); // BIN
        glb.extend_from_slice(&bin);
    }
    glb
}

/// Exporta la escena a STL binario (una malla por primitiva, triángulos del mundo).
pub fn to_stl(scene: &Scene) -> Vec<u8> {
    let tris: Vec<[Vertex3; 3]> = scene
        .meshes
        .iter()
        .flat_map(|m| m.indices.chunks(3).filter_map(|t| {
            if t.len() == 3 {
                Some([
                    m.vertices[t[0] as usize],
                    m.vertices[t[1] as usize],
                    m.vertices[t[2] as usize],
                ])
            } else {
                None
            }
        }))
        .collect();
    let mut out = Vec::new();
    let header = format!("esculpe STL ({} triángulos)", tris.len());
    out.extend_from_slice(&header.as_bytes()[..header.len().min(79)]);
    // Rellenar cabecera a exactamente 80 bytes.
    while out.len() < 80 {
        out.push(0);
    }
    out.extend_from_slice(&(tris.len() as u32).to_le_bytes());
    for [a, b, c] in tris {
        let n = face_normal(a, b, c);
        for x in n {
            out.extend_from_slice(&x.to_le_bytes());
        }
        for v in [a, b, c] {
            for x in v.pos {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out
}

type Vertex3 = crate::mesh::Vertex;

fn face_normal(a: Vertex3, b: Vertex3, c: Vertex3) -> [f32; 3] {
    let u = [b.pos[0] - a.pos[0], b.pos[1] - a.pos[1], b.pos[2] - a.pos[2]];
    let v = [c.pos[0] - a.pos[0], c.pos[1] - a.pos[1], c.pos[2] - a.pos[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 1e-9 {
        [n[0] / len, n[1] / len, n[2] / len]
    } else {
        a.normal
    }
}

/// Exporta los materiales de la escena a un fichero MTL complementario del OBJ.
pub fn to_mtl(scene: &Scene) -> String {
    let mut out = String::from("# esculpe MTL\n");
    for (idx, mesh) in scene.meshes.iter().enumerate() {
        let mat_name = format!("{}_{}", sanitize_name(&mesh.name), idx);
        let c = color_factor(mesh.color);
        out.push_str(&format!("newmtl {mat_name}\n"));
        out.push_str(&format!("Kd {:.6} {:.6} {:.6}\n", c[0], c[1], c[2]));
        out.push_str("d 1.0\n\n");
    }
    out
}

/// Exporta la escena a OBJ (texto), con grupos y materiales opcionalmente enlazados a `mtl_file`.
pub fn to_obj_with_mtl(scene: &Scene, mtl_file: Option<&str>) -> String {
    let mut out = String::from("# esculpe OBJ\n");
    if let Some(mtl) = mtl_file {
        out.push_str(&format!("mtllib {mtl}\n"));
    }
    let mut v_offset = 1usize;
    for (idx, mesh) in scene.meshes.iter().enumerate() {
        let safe = sanitize_name(&mesh.name);
        out.push_str(&format!("g {safe}\n"));
        for v in &mesh.vertices {
            out.push_str(&format!("v {:.6} {:.6} {:.6}\n", v.pos[0], v.pos[1], v.pos[2]));
        }
        for v in &mesh.vertices {
            out.push_str(&format!(
                "vn {:.6} {:.6} {:.6}\n",
                v.normal[0], v.normal[1], v.normal[2]
            ));
        }
        let c = mesh.color;
        if mtl_file.is_some() {
            out.push_str(&format!("usemtl {safe}_{idx}\n"));
        }
        out.push_str(&format!("# color: {},{},{}\n", c[0], c[1], c[2]));
        for t in mesh.indices.chunks(3) {
            if t.len() == 3 {
                let (a, b, c2) = (t[0] as usize + v_offset, t[1] as usize + v_offset, t[2] as usize + v_offset);
                out.push_str(&format!("f {a}//{a} {b}//{b} {c2}//{c2}\n"));
            }
        }
        v_offset += mesh.vertices.len();
    }
    out
}

/// Exporta la escena a OBJ (texto), con grupos por primitiva.
pub fn to_obj(scene: &Scene) -> String {
    to_obj_with_mtl(scene, None)
}

const MAX_STL_TRIANGLES: usize = 5_000_000;

fn compute_or_normalize_normal(raw: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let cr = [
        e1[1] * e2[2] - e1[2] * e2[1],
        e1[2] * e2[0] - e1[0] * e2[2],
        e1[0] * e2[1] - e1[1] * e2[0],
    ];
    let clen = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
    if clen > 1e-12 && clen.is_finite() {
        return [cr[0] / clen, cr[1] / clen, cr[2] / clen];
    }
    let rlen = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
    if rlen > 1e-9 && rlen.is_finite() {
        [raw[0] / rlen, raw[1] / rlen, raw[2] / rlen]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn rotate_z_up_to_y_up(v: [f32; 3]) -> [f32; 3] {
    // Rotación propia de -90° sobre X: det = +1, preserva winding CCW.
    [v[0], v[2], -v[1]]
}

fn read_f32_le(slice: &[u8]) -> f32 {
    f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])
}

fn parse_stl_binary(bytes: &[u8], tri_count: usize, z_up_to_y_up: bool) -> Result<crate::mesh::Mesh, String> {
    if tri_count > MAX_STL_TRIANGLES {
        return Err(format!("STL demasiado grande ({tri_count} triángulos)"));
    }
    let mut vertices = Vec::with_capacity(tri_count * 3);
    let mut indices = Vec::with_capacity(tri_count * 3);
    for i in 0..tri_count {
        let base = 84 + i * 50;
        let raw_n = [
            read_f32_le(&bytes[base..base + 4]),
            read_f32_le(&bytes[base + 4..base + 8]),
            read_f32_le(&bytes[base + 8..base + 12]),
        ];
        let mut pts = [[0.0_f32; 3]; 3];
        for (k, pt) in pts.iter_mut().enumerate() {
            let off = base + 12 + k * 12;
            let p = [
                read_f32_le(&bytes[off..off + 4]),
                read_f32_le(&bytes[off + 4..off + 8]),
                read_f32_le(&bytes[off + 8..off + 12]),
            ];
            if !p.iter().all(|c| c.is_finite()) {
                return Err("STL contiene vértices no finitos".into());
            }
            *pt = if z_up_to_y_up { rotate_z_up_to_y_up(p) } else { p };
        }
        let n_in = if z_up_to_y_up { rotate_z_up_to_y_up(raw_n) } else { raw_n };
        let normal = compute_or_normalize_normal(n_in, pts[0], pts[1], pts[2]);
        let start = vertices.len() as u32;
        for pos in pts {
            vertices.push(Vertex3 { pos, normal });
        }
        indices.extend_from_slice(&[start, start + 1, start + 2]);
    }
    Ok(crate::mesh::Mesh {
        name: "modelo".into(),
        vertices,
        indices,
        color: [190, 195, 205],
    })
}

fn parse_stl_ascii(text: &str, z_up_to_y_up: bool) -> Result<crate::mesh::Mesh, String> {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut current_normal = [0.0_f32, 0.0, 0.0];
    let mut tri_pts: Vec<[f32; 3]> = Vec::with_capacity(3);

    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(keyword) = parts.next() else { continue };
        if keyword.eq_ignore_ascii_case("facet") {
            if parts.next().is_some_and(|w| w.eq_ignore_ascii_case("normal")) {
                let x = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                let y = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                let z = parts.next().and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                current_normal = if z_up_to_y_up {
                    rotate_z_up_to_y_up([x, y, z])
                } else {
                    [x, y, z]
                };
            }
            tri_pts.clear();
        } else if keyword.eq_ignore_ascii_case("vertex") {
            let x = parts.next().and_then(|s| s.parse::<f32>().ok()).ok_or("vértice STL inválido")?;
            let y = parts.next().and_then(|s| s.parse::<f32>().ok()).ok_or("vértice STL inválido")?;
            let z = parts.next().and_then(|s| s.parse::<f32>().ok()).ok_or("vértice STL inválido")?;
            if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                return Err("STL ASCII contiene vértices no finitos".into());
            }
            let p = if z_up_to_y_up {
                rotate_z_up_to_y_up([x, y, z])
            } else {
                [x, y, z]
            };
            tri_pts.push(p);
            if tri_pts.len() == 3 {
                if indices.len() / 3 >= MAX_STL_TRIANGLES {
                    return Err("STL ASCII excede el límite de triángulos".into());
                }
                let normal = compute_or_normalize_normal(current_normal, tri_pts[0], tri_pts[1], tri_pts[2]);
                let start = vertices.len() as u32;
                for pos in tri_pts.drain(..) {
                    vertices.push(Vertex3 { pos, normal });
                }
                indices.extend_from_slice(&[start, start + 1, start + 2]);
            }
        }
    }

    if indices.is_empty() {
        return Err("STL vacío o sin triángulos válidos".into());
    }
    Ok(crate::mesh::Mesh {
        name: "modelo".into(),
        vertices,
        indices,
        color: [190, 195, 205],
    })
}

/// Parsea un archivo STL (binario o ASCII) a una `Scene`.
/// Si `z_up_to_y_up` es true, rota -90° sobre X para mostrar modelos CAD Z-up en visores Y-up.
pub fn parse_stl_bytes(bytes: &[u8], z_up_to_y_up: bool) -> Result<Scene, String> {
    if bytes.len() >= 84 {
        let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if count > 0 && count.checked_mul(50).and_then(|n| n.checked_add(84)) == Some(bytes.len()) {
            let mesh = parse_stl_binary(bytes, count, z_up_to_y_up)?;
            let mut scene = Scene::default();
            scene.add(mesh);
            return Ok(scene);
        }
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "STL inválido (no binario ni UTF-8)")?;
    let mesh = parse_stl_ascii(text, z_up_to_y_up)?;
    let mut scene = Scene::default();
    scene.add(mesh);
    Ok(scene)
}

/// Convierte un STL (binario o ASCII) directamente a GLB para cargarlo en el visor.
pub fn stl_to_glb(bytes: &[u8], z_up_to_y_up: bool) -> Result<(Vec<u8>, usize), String> {
    let scene = parse_stl_bytes(bytes, z_up_to_y_up)?;
    let tri_count = scene.meshes.iter().map(|m| m.indices.len() / 3).sum();
    Ok((to_glb(&scene), tri_count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{PrimitiveKind, PrimitiveSpec};

    fn sample_scene() -> Scene {
        let mut scene = Scene::default();
        scene.add(crate::mesh::build_primitive(&PrimitiveSpec {
            kind: PrimitiveKind::Cube,
            name: "cubo".into(),
            ..Default::default()
        }));
        scene.add(crate::mesh::build_primitive(&PrimitiveSpec {
            kind: PrimitiveKind::Sphere,
            name: "esfera".into(),
            size: 0.5,
            segments: 8,
            ..Default::default()
        }));
        scene
    }

    #[test]
    fn glb_has_magic_and_valid_json_chunk() {
        let glb = to_glb(&sample_scene());
        assert_eq!(&glb[0..4], b"glTF");
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let json: serde_json::Value =
            serde_json::from_slice(&glb[20..20 + json_len]).expect("JSON del chunk válido");
        assert_eq!(json["asset"]["version"], "2.0");
        assert_eq!(json["meshes"].as_array().unwrap().len(), 2);
        // Longitud total coherente.
        let total = u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize;
        assert_eq!(total, glb.len());
    }

    #[test]
    fn stl_header_and_count() {
        let stl = to_stl(&sample_scene());
        assert_eq!(&stl[0..7], b"esculpe");
        let count = u32::from_le_bytes(stl[80..84].try_into().unwrap()) as usize;
        assert_eq!(stl.len(), 84 + count * 50);
    }

    #[test]
    fn obj_has_groups_and_faces() {
        let obj = to_obj(&sample_scene());
        assert!(obj.contains("g cubo"));
        assert!(obj.contains("g esfera"));
        assert!(obj.lines().filter(|l| l.starts_with('f')).count() > 0);
        // Sin mtl_file no debe emitir referencias rotas a usemtl.
        assert!(!obj.contains("usemtl "));
    }

    #[test]
    fn obj_with_mtl_and_sanitized_names() {
        let mut scene = Scene::default();
        scene.add(crate::mesh::build_primitive(&PrimitiveSpec {
            kind: PrimitiveKind::Cube,
            name: "pieza principal 1".into(),
            color: [128, 64, 255],
            ..Default::default()
        }));
        let obj = to_obj_with_mtl(&scene, Some("modelo.mtl"));
        let mtl = to_mtl(&scene);
        assert!(obj.contains("mtllib modelo.mtl"));
        assert!(obj.contains("g pieza_principal_1"));
        assert!(obj.contains("usemtl pieza_principal_1_0"));
        assert!(mtl.contains("newmtl pieza_principal_1_0"));
    }

    #[test]
    fn empty_glb_has_no_zero_byte_buffer() {
        let glb = to_glb(&Scene::default());
        assert_eq!(&glb[0..4], b"glTF");
        let total = u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize;
        assert_eq!(total, glb.len());
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
        assert!(json.get("buffers").is_none());
    }

    #[test]
    fn srgb_to_linear_matches_gltf_spec() {
        assert!((srgb_to_linear(0.0) - 0.0).abs() < 1e-6);
        assert!((srgb_to_linear(1.0) - 1.0).abs() < 1e-6);
        // 0.5 sRGB ≈ 0.2140 lineal.
        assert!((srgb_to_linear(0.5) - 0.21404114).abs() < 1e-4);
        assert!(color_factor([128, 128, 128])[0] < 0.25);
    }

    #[test]
    fn stl_binary_roundtrip_to_glb() {
        let orig = sample_scene();
        let stl = to_stl(&orig);
        let (glb, tris) = stl_to_glb(&stl, true).unwrap();
        assert!(tris > 0);
        assert_eq!(&glb[0..4], b"glTF");
        let parsed = egui_model_viewer::loader::load_glb_bytes(glb).unwrap();
        assert!(!parsed.primitives.is_empty());
    }

    #[test]
    fn stl_ascii_parses_to_glb() {
        let ascii = "\
solid tri
  facet normal 0 0 1
    outer loop
      vertex 0 0 0
      vertex 1 0 0
      vertex 0 1 0
    endloop
  endfacet
endsolid tri
";
        let (glb, tris) = stl_to_glb(ascii.as_bytes(), true).unwrap();
        assert_eq!(tris, 1);
        assert_eq!(&glb[0..4], b"glTF");
        let parsed = egui_model_viewer::loader::load_glb_bytes(glb).unwrap();
        assert_eq!(parsed.triangle_count(), 1);
    }
}