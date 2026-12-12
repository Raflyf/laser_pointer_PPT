//! Render QR sebagai SVG untuk konsol host (qrcode 0.15: pixel `svg::Color`).
//! Hasil di-cache per payload: panel host mem-poll berkala, QR tak perlu digambar ulang.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

pub fn svg_for(payload: &str) -> String {
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock() {
        if let Some(svg) = map.get(payload) {
            return svg.clone();
        }
    }
    let svg = render(payload);
    if !svg.is_empty() {
        if let Ok(mut map) = cache.lock() {
            if map.len() < 64 {
                map.insert(payload.to_string(), svg.clone());
            }
        }
    }
    svg
}

fn render(payload: &str) -> String {
    let Ok(code) = qrcode::QrCode::new(payload.as_bytes()) else {
        return String::new();
    };
    code.render::<qrcode::render::svg::Color>()
        .dark_color(qrcode::render::svg::Color("#16130f"))
        .light_color(qrcode::render::svg::Color("#f7f2e7"))
        .build()
}
