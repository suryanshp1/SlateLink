use qrcode::render::svg;
use qrcode::{EcLevel, QrCode};

pub fn render_qr_svg(payload: &str) -> String {
    match QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M) {
        Ok(code) => code
            .render::<svg::Color<'_>>()
            .min_dimensions(220, 220)
            .quiet_zone(true)
            .dark_color(svg::Color("#14171a"))
            .light_color(svg::Color("#ffffff"))
            .build(),
        Err(_) => "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 120 120\"><rect width=\"120\" height=\"120\" fill=\"#f4f5f6\"/><text x=\"60\" y=\"64\" text-anchor=\"middle\" font-size=\"10\" fill=\"#14171a\">QR unavailable</text></svg>".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_svg() {
        let svg = render_qr_svg("http://192.168.1.10:8420?fp=abcd1234&nonce=9999");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("</svg>"));
    }
}
