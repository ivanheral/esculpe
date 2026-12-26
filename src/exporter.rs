//! Exportación de la escena a GLB (glTF 2.0 binario), STL binario y OBJ.

use crate::mesh::Scene;

fn color_factor(color: [u8; 3]) -> [f32; 4] {
    [
        color[0] as f32 / 255.0,
        color[1] as f32 / 255.0,
        color[2] as f32 / 255.0,
        1.0,
    ]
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

    let gltf = serde_json::json!({
        "asset": { "version": "2.0", "generator": "esculpe" },
        "scene": 0,
        "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": bin.len() }],
    });

    let mut json_str = serde_json::to_string(&gltf).expect("glTF JSON válido");
    while !json_str.len().is_multiple_of(4) {
        json_str.push(' ');
    }
    let json_bytes = json_str.as_bytes();

    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF"); // magic
    glb.extend_from_slice(&2u32.to_le_bytes()); // version
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    // Chunk JSON.
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes()); // JSON
    glb.extend_from_slice(json_bytes);
    // Chunk BIN.
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942u32.to_le_bytes()); // BIN
    glb.extend_from_slice(&bin);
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
    out.extend_from_slice(format!("esculpe STL ({} triángulos)\0", tris.len()).as_bytes());
    // Rellenar cabecera de 80 bytes.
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

/// Exporta la escena a OBJ (texto), con grupos por primitiva.
pub fn to_obj(scene: &Scene) -> String {
    let mut out = String::from("# esculpe OBJ\n");
    let mut v_offset = 1usize;
    for mesh in &scene.meshes {
        out.push_str(&format!("g {}\n", mesh.name));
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
        out.push_str(&format!("usemtl {}\n", mesh.name));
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
    }
}