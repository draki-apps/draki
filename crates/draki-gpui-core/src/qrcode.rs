//! Native vector QR code element backed by the `qrcode` crate and GPUI quad painting.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    App, Bounds, IntoElement, ParentElement, Refineable as _, RenderOnce, StyleRefinement, Styled,
    Window, canvas, div, fill, point, px, size,
};

use crate::color::{rgb_u8, rgba_f32};

/// Standard ISO/IEC 18004 quiet-zone margin (4 modules on each side).
const QUIET_ZONE_MODULES: usize = 4;
const DEFAULT_CELL_SIZE: f32 = 4.0;
const DEFAULT_TOTAL_SIZE: f32 = 160.0;
const MAX_QR_CACHE_ENTRIES: usize = 128;

/// Pre-encoded QR matrix metadata with coalesced horizontal dark `(row, col_start, col_end)` runs.
#[doc(hidden)]
pub struct CachedQrRuns {
    pub matrix_width: usize,
    pub runs: Box<[(u16, u16, u16)]>,
}

struct QrLruCache {
    stamp: u64,
    entries: HashMap<String, (u64, Option<Arc<CachedQrRuns>>)>,
}

impl QrLruCache {
    fn new() -> Self {
        Self {
            stamp: 0,
            entries: HashMap::new(),
        }
    }

    fn next_stamp(&mut self) -> u64 {
        self.stamp = self.stamp.wrapping_add(1);
        self.stamp
    }

    fn get_or_encode(&mut self, payload: &str) -> Option<Arc<CachedQrRuns>> {
        let stamp = self.next_stamp();
        if let Some((entry_stamp, cached)) = self.entries.get_mut(payload) {
            *entry_stamp = stamp;
            return cached.clone();
        }
        let encoded = encode_qr_runs(payload).map(Arc::new);
        if self.entries.len() >= MAX_QR_CACHE_ENTRIES
            && let Some(evict_key) = self
                .entries
                .iter()
                .min_by_key(|(_, (entry_stamp, _))| *entry_stamp)
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&evict_key);
        }
        self.entries
            .insert(payload.to_string(), (stamp, encoded.clone()));
        encoded
    }
}

thread_local! {
    static QR_CACHE: RefCell<QrLruCache> = RefCell::new(QrLruCache::new());
}

fn encode_qr_runs(payload: &str) -> Option<CachedQrRuns> {
    let code = ::qrcode::QrCode::new(payload.as_bytes()).ok()?;
    let width = code.width();
    let colors = code.into_colors();
    let mut runs = Vec::new();
    for row in 0..width {
        let row_offset = row * width;
        let mut col = 0;
        while col < width {
            if colors[row_offset + col] != ::qrcode::Color::Dark {
                col += 1;
                continue;
            }
            let run_start = col;
            while col < width && colors[row_offset + col] == ::qrcode::Color::Dark {
                col += 1;
            }
            runs.push((row as u16, run_start as u16, col as u16));
        }
    }
    Some(CachedQrRuns {
        matrix_width: width,
        runs: runs.into_boxed_slice(),
    })
}

/// Looks up or encodes `payload` in the bounded thread-local LRU QR cache.
#[doc(hidden)]
pub fn cached_qr_runs(payload: &str) -> Option<Arc<CachedQrRuns>> {
    QR_CACHE.with(|cache| cache.borrow_mut().get_or_encode(payload))
}

#[doc(hidden)]
pub fn qr_cache_len() -> usize {
    QR_CACHE.with(|cache| cache.borrow().entries.len())
}

#[doc(hidden)]
pub fn clear_qr_cache() {
    QR_CACHE.with(|cache| {
        let mut c = cache.borrow_mut();
        c.entries.clear();
        c.stamp = 0;
    });
}

/// Encodes `payload` into a square QR module matrix `(width, modules)` where
/// `modules.len() == width * width` and `true` marks a dark module.
///
/// Returns `None` if `payload` exceeds the maximum QR code capacity.
pub fn encode_qr_matrix(payload: &str) -> Option<(usize, Vec<bool>)> {
    let code = ::qrcode::QrCode::new(payload.as_bytes()).ok()?;
    let width = code.width();
    let modules = code
        .into_colors()
        .into_iter()
        .map(|color| color == ::qrcode::Color::Dark)
        .collect();
    Some((width, modules))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum QrSizing {
    CellSize(f32),
    TotalSize(f32),
}

impl QrSizing {
    fn resolve_side_px(self, matrix_width: usize) -> f32 {
        let total_modules = matrix_width + QUIET_ZONE_MODULES * 2;
        match self {
            Self::CellSize(cell) => cell * total_modules as f32,
            Self::TotalSize(total) => total,
        }
    }
}

/// Computes coalesced horizontal dark-module quad bounds centered inside `bounds` with a 4-module
/// ISO quiet zone. Coalescing horizontal runs cuts GPU quad count and prevents sub-pixel seams.
#[cfg(test)]
fn compute_qr_module_quads(
    matrix_width: usize,
    modules: &[bool],
    bounds: Bounds<gpui::Pixels>,
) -> Vec<Bounds<gpui::Pixels>> {
    let avail_w = bounds.size.width.as_f32();
    let avail_h = bounds.size.height.as_f32();
    let square = avail_w.min(avail_h).max(0.0);
    if square <= 0.0 || matrix_width == 0 || modules.len() < matrix_width * matrix_width {
        return Vec::new();
    }

    let origin_x = bounds.origin.x.as_f32() + (avail_w - square) * 0.5;
    let origin_y = bounds.origin.y.as_f32() + (avail_h - square) * 0.5;
    let total_f = (matrix_width + QUIET_ZONE_MODULES * 2) as f32;
    let mut quads = Vec::new();

    for row in 0..matrix_width {
        let y0 = origin_y + ((row + QUIET_ZONE_MODULES) as f32 * square / total_f);
        let y1 = origin_y + ((row + 1 + QUIET_ZONE_MODULES) as f32 * square / total_f);
        let row_offset = row * matrix_width;
        let mut col = 0;
        while col < matrix_width {
            if !modules[row_offset + col] {
                col += 1;
                continue;
            }
            let run_start = col;
            while col < matrix_width && modules[row_offset + col] {
                col += 1;
            }
            let x0 = origin_x + ((run_start + QUIET_ZONE_MODULES) as f32 * square / total_f);
            let x1 = origin_x + ((col + QUIET_ZONE_MODULES) as f32 * square / total_f);
            quads.push(Bounds {
                origin: point(px(x0), px(y0)),
                size: size(px(x1 - x0), px(y1 - y0)),
            });
        }
    }

    quads
}

/// Native GPUI vector QR code element rendered with crisp GPU quads via [`gpui::canvas`].
#[derive(IntoElement)]
pub struct DrakiQrCode {
    payload: String,
    is_dark: bool,
    sizing: QrSizing,
    style: StyleRefinement,
}

impl DrakiQrCode {
    /// Creates a new QR code element encoding `payload`.
    ///
    /// Uses high-contrast dark modules on a light quiet-zone card in both light and dark
    /// themes so optical scanners decode reliably, adjusting surface framing for `is_dark`.
    pub fn new(payload: impl Into<String>, is_dark: bool) -> Self {
        Self {
            payload: payload.into(),
            is_dark,
            sizing: QrSizing::CellSize(DEFAULT_CELL_SIZE),
            style: StyleRefinement::default(),
        }
    }

    /// Sets the logical pixel size of each individual QR module (excluding quiet-zone padding).
    ///
    /// Non-finite or non-positive values fall back to the default module size (`4.0` px).
    pub fn cell_size(mut self, cell_px: f32) -> Self {
        let clamped = if cell_px.is_finite() && cell_px > 0.0 {
            cell_px
        } else {
            DEFAULT_CELL_SIZE
        };
        self.sizing = QrSizing::CellSize(clamped);
        self
    }

    /// Sets the total rendered square side length (including the 4-module quiet zone).
    ///
    /// Non-finite or non-positive values fall back to `160.0` px.
    pub fn total_size(mut self, total_px: f32) -> Self {
        let clamped = if total_px.is_finite() && total_px > 0.0 {
            total_px
        } else {
            DEFAULT_TOTAL_SIZE
        };
        self.sizing = QrSizing::TotalSize(clamped);
        self
    }
}

impl Styled for DrakiQrCode {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for DrakiQrCode {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let bg_color = if self.is_dark {
            rgb_u8(248, 250, 252)
        } else {
            rgb_u8(255, 255, 255)
        };
        let fg_color = if self.is_dark {
            rgb_u8(9, 9, 11)
        } else {
            rgb_u8(15, 23, 42)
        };
        let border_color = if self.is_dark {
            rgba_f32(255, 255, 255, 0.16)
        } else {
            rgba_f32(24, 24, 27, 0.12)
        };

        let Some(cached) = cached_qr_runs(&self.payload) else {
            let fallback_side = match self.sizing {
                QrSizing::CellSize(cell) => (cell * 29.0).max(96.0),
                QrSizing::TotalSize(total) => total,
            };
            let mut fallback = div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(fallback_side))
                .h(px(fallback_side))
                .rounded(px(8.0))
                .bg(bg_color)
                .border(px(1.0))
                .border_color(border_color)
                .text_color(fg_color)
                .text_size(px(12.0))
                .child("QR payload too large");
            fallback.style().refine(&self.style);
            return fallback;
        };

        let side_px = self.sizing.resolve_side_px(cached.matrix_width);

        let qr_canvas = canvas(
            |_bounds, _window, _cx| (),
            move |bounds, _prepaint, window, _cx| {
                window.paint_quad(fill(bounds, bg_color));
                let avail_w = bounds.size.width.as_f32();
                let avail_h = bounds.size.height.as_f32();
                let square = avail_w.min(avail_h).max(0.0);
                if square <= 0.0 || cached.matrix_width == 0 {
                    return;
                }
                let origin_x = bounds.origin.x.as_f32() + (avail_w - square) * 0.5;
                let origin_y = bounds.origin.y.as_f32() + (avail_h - square) * 0.5;
                let total_f = (cached.matrix_width + QUIET_ZONE_MODULES * 2) as f32;
                let step = square / total_f;
                for &(row, col_start, col_end) in cached.runs.iter() {
                    let y0 = origin_y + (row as usize + QUIET_ZONE_MODULES) as f32 * step;
                    let y1 = origin_y + (row as usize + 1 + QUIET_ZONE_MODULES) as f32 * step;
                    let x0 = origin_x + (col_start as usize + QUIET_ZONE_MODULES) as f32 * step;
                    let x1 = origin_x + (col_end as usize + QUIET_ZONE_MODULES) as f32 * step;
                    window.paint_quad(fill(
                        Bounds {
                            origin: point(px(x0), px(y0)),
                            size: size(px(x1 - x0), px(y1 - y0)),
                        },
                        fg_color,
                    ));
                }
            },
        )
        .size_full();

        let mut container = div()
            .w(px(side_px))
            .h(px(side_px))
            .rounded(px(8.0))
            .overflow_hidden()
            .border(px(1.0))
            .border_color(border_color)
            .bg(bg_color)
            .child(qr_canvas);
        container.style().refine(&self.style);
        container
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_dark_at(width: usize, modules: &[bool], row: usize, col: usize) -> bool {
        modules[row * width + col]
    }

    fn assert_finder_pattern(width: usize, modules: &[bool], top: usize, left: usize) {
        for r in 0..7 {
            for c in 0..7 {
                let on_outer_border = r == 0 || r == 6 || c == 0 || c == 6;
                let in_inner_center = (2..=4).contains(&r) && (2..=4).contains(&c);
                let expected = on_outer_border || in_inner_center;
                assert_eq!(
                    is_dark_at(width, modules, top + r, left + c),
                    expected,
                    "finder mismatch at ({top}+{r}, {left}+{c}) in {width}x{width} QR"
                );
            }
        }
    }

    #[test]
    fn encodes_url_with_valid_square_matrix_and_finder_patterns() {
        let (width, modules) =
            encode_qr_matrix("https://draki.dev/docs/gpui").expect("valid URL QR");
        assert!(width >= 21);
        assert_eq!(modules.len(), width * width);
        assert!(modules.iter().any(|&m| m));
        assert!(modules.iter().any(|&m| !m));

        // Verify all three 7x7 ISO finder patterns (top-left, top-right, bottom-left).
        assert_finder_pattern(width, &modules, 0, 0);
        assert_finder_pattern(width, &modules, 0, width - 7);
        assert_finder_pattern(width, &modules, width - 7, 0);
    }

    #[test]
    fn encodes_empty_string_as_version_1_matrix() {
        let (width, modules) = encode_qr_matrix("").expect("empty string encodes as V1 QR");
        assert_eq!(width, 21);
        assert_eq!(modules.len(), 21 * 21);
        assert_finder_pattern(width, &modules, 0, 0);
    }

    #[test]
    fn encodes_long_payload_into_larger_version_and_rejects_overflow() {
        let long_payload = "https://example.com/session?token=".to_string() + &"a".repeat(220);
        let (width, modules) = encode_qr_matrix(&long_payload).expect("long payload encodes");
        assert!(
            width > 21,
            "expected larger QR version for long payload, got width={width}"
        );
        assert_eq!(modules.len(), width * width);
        assert_finder_pattern(width, &modules, 0, 0);

        let too_large = "x".repeat(5000);
        assert!(encode_qr_matrix(&too_large).is_none());
    }

    #[test]
    fn sizing_helpers_resolve_cell_and_total_sizes_and_guard_invalid_inputs() {
        let cell_qr = DrakiQrCode::new("draki", true).cell_size(6.0);
        assert_eq!(cell_qr.sizing.resolve_side_px(21), 29.0 * 6.0);

        let total_qr = DrakiQrCode::new("draki", true).total_size(220.0);
        assert_eq!(total_qr.sizing.resolve_side_px(21), 220.0);
        assert_eq!(total_qr.sizing.resolve_side_px(37), 220.0);

        for bad in [0.0, -0.0, -5.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                DrakiQrCode::new("draki", false)
                    .cell_size(bad)
                    .sizing
                    .resolve_side_px(21),
                29.0 * DEFAULT_CELL_SIZE,
                "cell_size({bad:?}) must fall back to default"
            );
            assert_eq!(
                DrakiQrCode::new("draki", false)
                    .total_size(bad)
                    .sizing
                    .resolve_side_px(21),
                DEFAULT_TOTAL_SIZE,
                "total_size({bad:?}) must fall back to default"
            );
        }
    }

    #[test]
    fn compute_qr_module_quads_coalesces_runs_centers_non_square_bounds_and_handles_zero_area() {
        // 3x3 matrix:
        // row 0: [1, 1, 0] -> 1 coalesced quad spanning cols 0..2
        // row 1: [1, 0, 1] -> 2 separate quads at col 0 and col 2
        // row 2: [0, 0, 0] -> 0 quads
        let modules = vec![
            true, true, false,
            true, false, true,
            false, false, false,
        ];
        // total_modules = 3 + 4*2 = 11. In 220x110 bounds, square=110 centered at x=55, y=0 (10px/module).
        let bounds = Bounds {
            origin: point(px(10.0), px(20.0)),
            size: size(px(220.0), px(110.0)),
        };
        let quads = compute_qr_module_quads(3, &modules, bounds);
        assert_eq!(quads.len(), 3);

        // Origin of square is (10 + 55, 20) = (65, 20); quiet zone is 4*10 = 40px.
        assert_eq!(quads[0].origin, point(px(105.0), px(60.0)));
        assert_eq!(quads[0].size, size(px(20.0), px(10.0)));
        assert_eq!(quads[1].origin, point(px(105.0), px(70.0)));
        assert_eq!(quads[1].size, size(px(10.0), px(10.0)));
        assert_eq!(quads[2].origin, point(px(125.0), px(70.0)));
        assert_eq!(quads[2].size, size(px(10.0), px(10.0)));

        // Zero-area bounds and empty/short matrices return no quads.
        let zero = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(0.0), px(100.0)),
        };
        assert!(compute_qr_module_quads(3, &modules, zero).is_empty());
        assert!(compute_qr_module_quads(0, &[], bounds).is_empty());
        assert!(compute_qr_module_quads(3, &[true], bounds).is_empty());
    }
}
