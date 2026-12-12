//! Render QR sebagai SVG untuk konsol host (qrcode 0.15: pixel `svg::Color`).

pub fn svg_for(payload: &str) -> String {
    let Ok(code) = qrcode::QrCode::new(payload.as_bytes()) else {
        return String::new();
    };
    code.render::<qrcode::render::svg::Color>()
        .dark_color(qrcode::render::svg::Color("#16130f"))
        .light_color(qrcode::render::svg::Color("#f7f2e7"))
        .build()
}
