//! Graphical user interface of TrxCtrl, based on egui/eframe.

mod app;
#[cfg(feature = "dev-screenshot")]
mod devshot;
mod settings;
mod theme;
mod widgets;

use std::path::PathBuf;

use trxctrl_core::Settings;

/// Start the GUI. `settings` is `None` on first start (spec S-1).
pub fn run(path: PathBuf, settings: Option<Settings>, profile: Option<String>) -> Result<(), String> {
    // The window grows with the configured scaling.
    let scale = settings.as_ref().map(|s| s.ui.scale).unwrap_or(1.0);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("TrxCtrl")
            .with_app_id("trxctrl")
            .with_inner_size([(900.0 * scale).min(1900.0), (660.0 * scale).min(1300.0)])
            .with_min_inner_size([480.0, 360.0]),
        ..Default::default()
    };
    eframe::run_native(
        "TrxCtrl",
        options,
        Box::new(move |cc| Ok(Box::new(app::TrxApp::new(cc, path, settings, profile)))),
    )
    .map_err(|e| e.to_string())
}
