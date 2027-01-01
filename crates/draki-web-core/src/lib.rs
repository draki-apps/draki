//! Draki Web / DOM / WebAssembly rendering engine runtime (`draki-web-core`).
//!
//! Provides a pure-Rust declarative virtual DOM tree ([`WebNode`]), keyed virtual DOM diff/patch
//! engine ([`vdom`]), CSS style model ([`WebStyle`]), HTML/SSR renderer ([`render_tree`]),
//! vector SVG QR code & baked-frame Lottie players, optional `draki-motion` and `draki-chart`
//! integrations, browser DOM mounting on `wasm32-unknown-unknown`, native SSR preview serving,
//! and a deterministic headless [`WebTestDriver`].

#[cfg(feature = "chart")]
pub mod chart;
#[cfg(feature = "devtools")]
pub mod devtools;
#[cfg(target_arch = "wasm32")]
pub mod dom;
pub mod error;
pub mod lottie;
pub mod markdown;
#[cfg(feature = "motion")]
pub mod motion;
pub mod node;
#[cfg(not(target_arch = "wasm32"))]
pub mod preview;
mod qr;
pub mod render;
pub mod runtime;
mod sanitize;
pub mod style;
pub mod syntax;
pub mod vdom;

#[cfg(feature = "chart")]
pub use draki_chart;
#[cfg(feature = "devtools")]
pub use draki_devtools;
#[cfg(feature = "motion")]
pub use draki_motion;
pub use draki_runtime;

#[cfg(feature = "chart")]
pub use chart::{
    render_chart_svg, render_chart_svg_with_debug_id, render_static_chart_svg,
    render_static_chart_svg_with_debug_id,
};
#[cfg(feature = "devtools")]
pub use devtools::{WebDevTools, WebDevToolsAction};
pub use error::WebError;
pub use lottie::{
    WebLottieManager, WebLottieProgram, WebLottieShape, WebLottieSpec, render_lottie_frame_svg,
};
pub use markdown::parse_markdown;
#[cfg(feature = "motion")]
pub use motion::{WebMotionManager, WebMotionSpec, pose_to_web_style};
pub use node::{
    WebHandlers, WebKeyEvent, WebNode, WebNodeKind, WebPointerEvent, WebResizeHandler,
    WebTextSpan, button, checkbox, column, combo_box, compute_pane_resize_ratios, container,
    divider, empty, fragment, grid, image, input, link, lottie, markdown, markdown_with_size,
    mouse_area, opaque, pane_grid, pane_grid_axis, password_input, progress, qr_code,
    qr_code_with_size, radio, resize_dims_changed, rich_text, row, scroll_area, select, slider,
    spacer, stack, svg, switch, table, text, text_editor, text_editor_with_language, tooltip,
    tooltip_node, web_anchor, web_canvas, web_html, web_portal,
};
#[cfg(feature = "chart")]
pub use node::chart;
#[cfg(feature = "motion")]
pub use node::motion;
pub use render::{
    RenderedElement, RenderedTree, render_document_html, render_tree, render_tree_full,
    render_tree_with_theme,
};
pub use runtime::{
    DEFAULT_WEB_EVENT_CAPACITY, DummyWebEventListener, WEB_ENGINE_NAME, WebApp, WebAppBuilder,
    WebAppConfig, WebApplication, WebController, WebEffect, WebEvent, WebEventListener,
    WebTestDriver,
};
pub use style::{
    WebAlign, WebBorder, WebColor, WebJustify, WebLength, WebOverflow, WebShadow, WebSpacing,
    WebStyle, WebTextAlign,
};
pub use syntax::{
    SYNTAX_HIGHLIGHT_CSS, SyntaxToken, SyntaxTokenKind, normalize_language, tokenize_code,
    tokenize_to_vnodes,
};
pub use vdom::{
    DomPatch, HydrateMatch, SsrDomSummary, VElement, VHandlerFlags, VNamespace, VNode,
    classify_ssr_node_match, diff_vdom, flatten_vnodes, serialize_vnodes_to_html,
};
