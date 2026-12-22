use egui::{vec2, Color32, Rect, Rounding, Sense, Ui};

const QUIET_ZONE_MODULES: usize = 4;
// ! Fixed black-on-white rather than palette colors: phone scanners expect
// dark modules on a light background, and an inverted (dark theme) code
// fails to scan on many of them.
const LIGHT: Color32 = Color32::WHITE;
const DARK: Color32 = Color32::BLACK;

struct Matrix {
    width: usize,
    dark: Vec<bool>,
}

fn matrix(data: &str) -> Option<Matrix> {
    let code = qrcode::QrCode::new(data.as_bytes()).ok()?;
    let dark = code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect();
    Some(Matrix { width: code.width(), dark })
}

pub fn qr_code(ui: &mut Ui, data: &str, module_size: f32) {
    let Some(matrix) = matrix(data) else { return };
    let side = (matrix.width + 2 * QUIET_ZONE_MODULES) as f32 * module_size;
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::same(4.0), LIGHT);
    let origin = rect.min + vec2(1.0, 1.0) * QUIET_ZONE_MODULES as f32 * module_size;
    for (i, _) in matrix.dark.iter().enumerate().filter(|(_, dark)| **dark) {
        let (x, y) = ((i % matrix.width) as f32, (i / matrix.width) as f32);
        let min = origin + vec2(x, y) * module_size;
        painter.rect_filled(Rect::from_min_size(min, vec2(module_size, module_size)), Rounding::ZERO, DARK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_is_square_and_sized_for_a_login_url() {
        let m = matrix("https://login.tailscale.com/a/0123456789abcdef").unwrap();
        assert_eq!(m.width, 33);
        assert_eq!(m.dark.len(), m.width * m.width);
        assert!(m.dark[0], "top-left finder pattern starts with a dark module");
    }

    #[test]
    fn longer_data_needs_a_bigger_matrix() {
        let short = matrix("https://example.com/a/1").unwrap();
        let long = matrix(&format!("https://example.com/a/{}", "x".repeat(200))).unwrap();
        assert!(long.width > short.width);
        assert_eq!((short.width - 17) % 4, 0);
    }
}
