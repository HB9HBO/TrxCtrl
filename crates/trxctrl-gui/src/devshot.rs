//! Developer aid (feature `dev-screenshot`): save a picture of the window.
//!
//! `TRXCTRL_SCREENSHOT=/path/shot.png` – take the picture after
//! `TRXCTRL_SCREENSHOT_DELAY` seconds (default 3), then quit.
//! `TRXCTRL_SCREENSHOT_SETTINGS=<tab>` – open the settings dialog on a tab first.
//! `TRXCTRL_SCREENSHOT_POPUP=mode|band` – open that selection list.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub struct DevShot {
    path: String,
    at: Instant,
    pub settings_tab: Option<String>,
    requested: bool,
    done: Arc<AtomicBool>,
}

impl DevShot {
    pub fn from_env() -> Option<DevShot> {
        let path = std::env::var("TRXCTRL_SCREENSHOT").ok()?;
        let delay = std::env::var("TRXCTRL_SCREENSHOT_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(3.0);
        Some(DevShot {
            path,
            at: Instant::now() + Duration::from_secs_f64(delay),
            settings_tab: std::env::var("TRXCTRL_SCREENSHOT_SETTINGS").ok(),
            requested: false,
            done: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Call every frame. Returns `true` when the program should quit.
    pub fn tick(&mut self, ctx: &egui::Context) -> bool {
        if self.done.load(Ordering::SeqCst) {
            return true;
        }
        if !self.requested && Instant::now() >= self.at {
            self.requested = true;
            let path = self.path.clone();
            let done = self.done.clone();
            let ctx2 = ctx.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                if let Err(e) = save(&path, &img) {
                    eprintln!("screenshot: {e}");
                }
                done.store(true, Ordering::SeqCst);
                ctx2.request_repaint();
            })));
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        false
    }
}

fn save(path: &str, img: &egui::ColorImage) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.size[0] as u32, img.size[1] as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    let data: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    w.write_image_data(&data).map_err(|e| e.to_string())
}

/// Keep the selection list `name` open for a screenshot (`TRXCTRL_SCREENSHOT_POPUP`).
pub fn open_popup(r: &egui::Response, name: &str) {
    if std::env::var("TRXCTRL_SCREENSHOT_POPUP").is_ok_and(|v| v == name) {
        egui::Popup::open_id(&r.ctx, egui::Popup::default_response_id(r));
    }
}
