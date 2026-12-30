//! Crisp vector SVG QR code matrix encoder for `draki-web-core`.

use std::fmt::Write as _;

const QUIET_ZONE_MODULES: usize = 4;
const DEFAULT_CELL_SIZE_PX: f32 = 4.0;

/// Encoded vector QR code geometry ready for `<svg>` rendering.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct QrSvgData {
    pub view_box_size: usize,
    pub pixel_size: f32,
    pub path_d: String,
}

/// Encodes `payload` into a vector QR matrix with a standard 4-module quiet zone and merged
/// horizontal dark-module runs. Returns `None` when `payload` exceeds QR code byte capacity.
pub(crate) fn encode_qr_svg_data(
    payload: &str,
    cell_size: Option<f32>,
    total_size: Option<f32>,
) -> Option<QrSvgData> {
    let code = qrcode::QrCode::new(payload.as_bytes()).ok()?;
    let modules = code.width();
    let view_box_size = modules + QUIET_ZONE_MODULES * 2;
    let pixel_size = resolve_qr_pixel_size(view_box_size, cell_size, total_size);

    let mut path_d = String::with_capacity(modules * modules * 4);
    for y in 0..modules {
        let mut x = 0;
        while x < modules {
            if code[(x, y)] == qrcode::Color::Dark {
                let start = x;
                while x < modules && code[(x, y)] == qrcode::Color::Dark {
                    x += 1;
                }
                let run = x - start;
                let _ = write!(
                    path_d,
                    "M{} {}h{}v1h-{}z",
                    start + QUIET_ZONE_MODULES,
                    y + QUIET_ZONE_MODULES,
                    run,
                    run
                );
            } else {
                x += 1;
            }
        }
    }

    Some(QrSvgData {
        view_box_size,
        pixel_size,
        path_d,
    })
}

fn resolve_qr_pixel_size(
    view_box_size: usize,
    cell_size: Option<f32>,
    total_size: Option<f32>,
) -> f32 {
    if let Some(total) = total_size
        && total.is_finite()
        && total > 0.0
    {
        return total;
    }
    if let Some(cell) = cell_size
        && cell.is_finite()
        && cell > 0.0
    {
        let computed = cell * (view_box_size as f32);
        if computed.is_finite() && computed > 0.0 {
            return computed;
        }
    }
    DEFAULT_CELL_SIZE_PX * (view_box_size as f32)
}
