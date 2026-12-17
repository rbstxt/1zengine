#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    rw_i18n::force_english();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("1zengine")
            .with_app_id("1zengine")
            .with_inner_size([1280.0, 720.0])
            .with_min_inner_size([480.0, 320.0]),
        ..Default::default()
    };
    eframe::run_native(
        "1zengine",
        options,
        Box::new(|cc| Ok(Box::new(ez_app::EditorApp::new(cc)))),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {}
