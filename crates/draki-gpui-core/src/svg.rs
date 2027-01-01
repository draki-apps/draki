//! Zero-copy monochrome static SVG element backed by [`gpui::Window::paint_svg`].
//!
//! Avoids the per-frame `DefaultHasher` SipHash pass, `format!("__binary_svg__{hash}")`,
//! and `Arc::from(data)` memcpy performed by [`gpui::Svg::data`] for compile-time static icons.

use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, Hitbox, InspectorElementId,
    InteractiveElement, Interactivity, LayoutId, Pixels, SharedString, StyleRefinement, Styled,
    TransformationMatrix, Window,
};

/// Zero-copy static SVG element referencing compile-time bytes and a pre-assigned cache key.
pub struct DrakiStaticSvg {
    interactivity: Interactivity,
    key: SharedString,
    bytes: &'static [u8],
}

/// Creates a zero-copy [`DrakiStaticSvg`] element using a static cache `key` and `bytes`.
///
/// Mirrors [`gpui::svg`] styling and interactivity (`Styled` and `InteractiveElement`), so
/// `.w(...)`, `.h(...)`, `.size(...)`, `.text_color(...)`, `.opacity(...)`, `.flex_shrink_0()`,
/// and `.hover(...)` apply identically without hashing or copying the SVG XML on each frame.
#[inline]
pub fn static_svg(key: SharedString, bytes: &'static [u8]) -> DrakiStaticSvg {
    DrakiStaticSvg {
        interactivity: Interactivity::new(),
        key,
        bytes,
    }
}

impl Element for DrakiStaticSvg {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        self.interactivity.element_id.clone()
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        self.interactivity.source_location()
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = self.interactivity.request_layout(
            global_id,
            inspector_id,
            window,
            cx,
            |style, window, cx| window.request_layout(style, None, cx),
        );
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.interactivity.prepaint(
            global_id,
            inspector_id,
            bounds,
            bounds.size,
            window,
            cx,
            |_, _, hitbox, _, _| hitbox,
        )
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let key = self.key.clone();
        let bytes = self.bytes;
        self.interactivity.paint(
            global_id,
            inspector_id,
            bounds,
            hitbox.as_ref(),
            window,
            cx,
            |style, window, cx| {
                if let Some(color) = style.text.color {
                    let _ = window.paint_svg(
                        bounds,
                        key.clone(),
                        Some(bytes),
                        TransformationMatrix::unit(),
                        color,
                        cx,
                    );
                }
            },
        );
    }
}

impl Styled for DrakiStaticSvg {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.interactivity.base_style
    }
}

impl InteractiveElement for DrakiStaticSvg {
    fn interactivity(&mut self) -> &mut Interactivity {
        &mut self.interactivity
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, IntoElement, ParentElement as _, Render, TestAppContext, div, px, rgb};

    const SAMPLE_ICON: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="8" height="16"/></svg>"#;

    struct StaticSvgView;

    impl Render for StaticSvgView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().child(
                static_svg(SharedString::new_static("__draki_test_svg_0"), SAMPLE_ICON)
                    .size(px(16.0))
                    .flex_shrink_0()
                    .text_color(rgb(0xff0000))
                    .opacity(0.75)
                    .hover(|s| s.opacity(1.0)),
            )
        }
    }

    #[test]
    fn static_svg_supports_styling_interactivity_and_renders() {
        let mut cx = TestAppContext::single();
        let (_, visual_cx) = cx.add_window_view(|_, _| StaticSvgView);
        visual_cx.run_until_parked();
    }
}
