fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 720.0]) // 16:9
            .with_min_inner_size([960.0, 540.0])
            .with_title("esculpe — modelador 3D con IA"),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "esculpe",
        options,
        Box::new(|cc| Ok(Box::new(esculpe::EsculpeApp::new(cc)))),
    )
}