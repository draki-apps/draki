//! Stack-safe `#[inline(never)]` GPUI media builders (`Svg`, `Img`) and Tokio-style
//! large-future executor helpers.
//!
//! Unlike `gpui::Div` (`120 B`, which boxes its `Interactivity`), `gpui::Svg` (`1,456 B`)
//! and `gpui::Img` (`1,392 B`) store `Interactivity` inline on the stack. In unoptimized
//! Debug builds (`opt-level = 0`), chaining by-value builder methods directly in a view
//! allocates ~14 KiB per icon in the caller's stack frame.
//!
//! Building `Svg` / `Img` behind these `#[inline(never)]` boundaries and mutating
//! `el.style()` in place cuts caller-frame cost from ~14.1 KiB per icon to < 64 B.

use std::future::Future;

use draki_runtime::with_boxed_future_if_large;
use gpui::{
    AbsoluteLength, AnyElement, BackgroundExecutor, ForegroundExecutor, Hsla, ImageSource,
    IntoElement as _, Length, ObjectFit, Pixels, SharedString, Styled as _, StyledImage as _, Task,
};

/// Compact, stack-safe, zero-copy GPUI static SVG icon builder (`#[inline(never)]`).
///
/// Builds a [`crate::svg::DrakiStaticSvg`] (zero per-frame SipHash/`format!`/`Arc` copy)
/// behind a `#[inline(never)]` boundary and sets `flex_shrink = 0.0`, `text.color = color`,
/// and optional `width`, `height`, and `opacity` by mutating `StyleRefinement` in place.
#[inline(never)]
pub fn render_svg_icon(
    key: &'static str,
    data: &'static [u8],
    color: Hsla,
    width: Option<Length>,
    height: Option<Length>,
    opacity: Option<f32>,
) -> AnyElement {
    let mut el = crate::svg::static_svg(SharedString::new_static(key), data);
    {
        let style = el.style();
        style.flex_shrink = Some(0.0);
        style.text.color = Some(color);
        if let Some(w) = width {
            style.size.width = Some(w);
        }
        if let Some(h) = height {
            style.size.height = Some(h);
        }
        if let Some(op) = opacity {
            style.opacity = Some(op);
        }
    }
    el.into_any_element()
}

/// DevTools-instrumented variant of [`render_svg_icon`], applying DevTools overrides in place
/// inside the same `#[inline(never)]` boundary.
#[cfg(feature = "devtools")]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub fn render_svg_icon_devtools(
    key: &'static str,
    data: &'static [u8],
    color: Hsla,
    width: Option<Length>,
    height: Option<Length>,
    opacity: Option<f32>,
    uid: u32,
    active: bool,
    hub: &draki_devtools::DevToolsHub,
) -> AnyElement {
    let mut el = crate::svg::static_svg(SharedString::new_static(key), data);
    {
        let style = el.style();
        style.flex_shrink = Some(0.0);
        style.text.color = Some(color);
        if let Some(w) = width {
            style.size.width = Some(w);
        }
        if let Some(h) = height {
            style.size.height = Some(h);
        }
        if let Some(op) = opacity {
            style.opacity = Some(op);
        }
    }
    crate::devtools::apply_devtools_style_uid_in_place(&mut el, uid, active, hub);
    el.into_any_element()
}

/// Compact, stack-safe GPUI image builder (`#[inline(never)]`).
///
/// Constructs `gpui::img(source)` behind a `#[inline(never)]` boundary and mutates
/// `StyleRefinement` in place to avoid ~13 KiB of chained by-value `gpui::Img` moves.
#[inline(never)]
pub fn render_img_compact(
    source: ImageSource,
    fit: Option<ObjectFit>,
    width: Option<Length>,
    height: Option<Length>,
    radius: Option<Pixels>,
    opacity: Option<f32>,
) -> AnyElement {
    let mut el = gpui::img(source);
    if let Some(fit) = fit {
        el = el.object_fit(fit);
    }
    {
        let style = el.style();
        if let Some(w) = width {
            style.size.width = Some(w);
        }
        if let Some(h) = height {
            style.size.height = Some(h);
        }
        if let Some(r) = radius {
            let r: AbsoluteLength = r.into();
            style.corner_radii.top_left = Some(r);
            style.corner_radii.top_right = Some(r);
            style.corner_radii.bottom_right = Some(r);
            style.corner_radii.bottom_left = Some(r);
        }
        if let Some(op) = opacity {
            style.opacity = Some(op);
        }
    }
    el.into_any_element()
}

/// DevTools-instrumented variant of [`render_img_compact`].
#[cfg(feature = "devtools")]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub fn render_img_compact_devtools(
    source: ImageSource,
    fit: Option<ObjectFit>,
    width: Option<Length>,
    height: Option<Length>,
    radius: Option<Pixels>,
    opacity: Option<f32>,
    uid: u32,
    active: bool,
    hub: &draki_devtools::DevToolsHub,
) -> AnyElement {
    let mut el = gpui::img(source);
    if let Some(fit) = fit {
        el = el.object_fit(fit);
    }
    {
        let style = el.style();
        if let Some(w) = width {
            style.size.width = Some(w);
        }
        if let Some(h) = height {
            style.size.height = Some(h);
        }
        if let Some(r) = radius {
            let r: AbsoluteLength = r.into();
            style.corner_radii.top_left = Some(r);
            style.corner_radii.top_right = Some(r);
            style.corner_radii.bottom_right = Some(r);
            style.corner_radii.bottom_left = Some(r);
        }
        if let Some(op) = opacity {
            style.opacity = Some(op);
        }
    }
    crate::devtools::apply_devtools_style_uid_in_place(&mut el, uid, active, hub);
    el.into_any_element()
}

/// Spawns `future` on GPUI's foreground executor, automatically wrapping it in `Box::pin`
/// when `size_of::<F>() > BOX_FUTURE_THRESHOLD` (Tokio-style Debug stack protection).
#[inline]
pub fn spawn_foreground_boxed_if_large<F, R>(
    executor: &ForegroundExecutor,
    future: F,
) -> Task<R>
where
    F: Future<Output = R> + 'static,
    R: 'static,
{
    with_boxed_future_if_large(
        future,
        |f| executor.spawn(f),
        |boxed| executor.spawn(boxed),
    )
}

/// Spawns `future` on GPUI's background executor, automatically wrapping it in `Box::pin`
/// when `size_of::<F>() > BOX_FUTURE_THRESHOLD` (Tokio-style Debug stack protection).
#[inline]
pub fn spawn_background_boxed_if_large<F, R>(
    executor: &BackgroundExecutor,
    future: F,
) -> Task<R>
where
    F: Future<Output = R> + Send + 'static,
    R: Send + 'static,
{
    with_boxed_future_if_large(
        future,
        |f| executor.spawn(f),
        |boxed| executor.spawn(boxed),
    )
}
