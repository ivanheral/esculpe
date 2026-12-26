//! Prueba de integración real contra el endpoint local (basalt).
//! Se marca #[ignore]: solo corre explícitamente con `cargo test -- --ignored`.

use esculpe::catalog::Catalog;
use esculpe::chat::{self, ChatState};
use esculpe::exporter;
use esculpe::generator;
use esculpe::mesh::Scene;
use esculpe::settings::Settings;

#[test]
#[ignore = "descarga de la release (red)"]
fn update_descarga_instala_motor() {
    let msg = esculpe::engine::update("bob").expect("update bob");
    assert!(msg.contains("actualizado"), "{msg}");
    assert!(esculpe::engine::find_binary("bob", "").is_some());
}

#[test]
fn motores_externos_ejecutan_script_y_devuelven_glb() {
    // Bob y Sculta son binarios externos; si no están instalados, la prueba se salta.
    for engine in ["bob", "sculta"] {
        let override_path = String::new();
        if esculpe::engine::find_binary(engine, &override_path).is_none() {
            eprintln!("{engine} no encontrado, se salta");
            continue;
        }
        let script = "plate = box(1, 1, 1) | bevel(vertical, 0.1)";
        let (glb, summary) = esculpe::engine::run_script(engine, script)
            .unwrap_or_else(|e| panic!("{engine} falló: {e}"));
        assert_eq!(&glb[0..4], b"glTF", "{engine} debe devolver GLB");
        assert!(!summary.is_empty(), "{engine} sin resumen");
    }
}

#[test]
#[ignore = "requiere basalt en http://127.0.0.1:8080/v1"]
fn chat_construye_cubo_contra_basalt() {
    let settings = Settings::default();
    assert_eq!(settings.endpoint, "http://127.0.0.1:8080/v1");

    let mut chat = ChatState {
        input: "Haz un cubo rojo de tamaño 2 en el origen.".into(),
        ..Default::default()
    };
    chat::send(&mut chat, &settings);

    // Espera a que el hilo de fondo termine (hasta 180 s).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
    while chat.busy && std::time::Instant::now() < deadline {
        chat::poll_pending(&mut chat);
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert!(!chat.busy, "la IA no respondió en 180 s");

    let reply = chat.messages.last().expect("respuesta de la IA").plain();
    assert!(!reply.contains("Error al contactar"), "fallo de conexión: {reply}");

    let actions = generator::parse_actions(&reply)
        .unwrap_or_else(|e| panic!("la respuesta sin acciones de modelado: {e}\n---\n{reply}"));
    let mut scene = Scene::default();
    let n = generator::apply(&mut scene, &actions).expect("acciones aplicables");
    assert!(n >= 1, "se esperaba al menos 1 primitiva");

    // Exportación funcional de la escena resultante.
    let glb = exporter::to_glb(&scene);
    assert_eq!(&glb[0..4], b"glTF");
    let stl = exporter::to_stl(&scene);
    assert!(stl.len() > 84);
    let obj = exporter::to_obj(&scene);
    assert!(obj.contains("f "));

    // El catálogo puede serializar la entrada sin tocar disco.
    let mut catalog = Catalog::default();
    catalog.entries.push(esculpe::catalog::CatalogEntry {
        id: "test".into(),
        name: "cubo".into(),
        description: String::new(),
        tags: Vec::new(),
        files: vec!["cubo.glb".into()],
        created: "2026-12-26".into(),
    });
    let json = serde_json::to_string(&catalog).unwrap();
    assert!(json.contains("cubo"));

    println!(
        "Respuesta de la IA (recortada): {}",
        reply.chars().take(400).collect::<String>()
    );
}