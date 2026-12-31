//! Integration tests for `<Markdown onLinkClick size>`, interactive `<PaneGrid>` splitters,
//! syntax-highlighted `<TextEditor>`, `WebStyle` composable transforms / `hover_style` / `dark_style`,
//! and border-box per-item `ResizeObserver` deduplication.

use draki_runtime::ThemeMode;
use draki_web_core::{
    DomPatch, SyntaxTokenKind, VNode, WebApplication, WebColor, WebEffect, WebNode, WebStyle,
    WebTestDriver, column, compute_pane_resize_ratios, container, diff_vdom, markdown,
    markdown_with_size, normalize_language, pane_grid, pane_grid_axis, render_document_html,
    render_tree, render_tree_with_theme, resize_dims_changed, text, text_editor,
    text_editor_with_language, tokenize_code, tokenize_to_vnodes,
};

#[derive(Debug, Clone, PartialEq)]
enum AppMsg {
    LinkClicked(String),
    EditorChanged(String),
    ItemResized(usize, f32),
    MappedLink(String),
}

struct FeatureTestApp {
    markdown_src: String,
    markdown_size: f32,
    clicked_links: Vec<String>,
    code: String,
    item_sizes: Vec<(usize, f32)>,
    theme: ThemeMode,
}

impl WebApplication for FeatureTestApp {
    type Message = AppMsg;

    fn title(&self) -> String {
        "Feature Test App".to_string()
    }

    fn theme_mode(&self) -> ThemeMode {
        self.theme
    }

    fn update(&mut self, msg: Self::Message) -> WebEffect<Self::Message> {
        match msg {
            AppMsg::LinkClicked(href) | AppMsg::MappedLink(href) => {
                self.clicked_links.push(href);
            }
            AppMsg::EditorChanged(next) => self.code = next,
            AppMsg::ItemResized(idx, size) => self.item_sizes.push((idx, size)),
        }
        WebEffect::None
    }

    fn view(&self) -> WebNode<Self::Message> {
        column(vec![
            markdown(&self.markdown_src)
                .id("docs-md")
                .markdown_size(self.markdown_size)
                .on_link_click(AppMsg::LinkClicked),
            text_editor(&self.code, "Write Rust...")
                .id("rust-editor")
                .language("rust")
                .on_input(AppMsg::EditorChanged),
            container(text("Measured Item"))
                .id("measured-row-3")
                .on_item_resize(3, false, |h| AppMsg::ItemResized(3, h)),
            container(text("Filtered Item"))
                .id("filtered-row")
                .on_resize_opt(|_w, h| (h >= 50.0).then_some(AppMsg::ItemResized(9, h))),
        ])
    }
}

#[test]
fn markdown_on_link_click_size_inline_links_sanitization_vdom_diff_and_map() {
    let md_src = "Read [Draki Docs](https://draki.dev/docs) or [Unsafe](javascript:alert(1)).\n\n\
                  [Standalone](https://example.org/guide)\n\n\
                  Literal [brackets] stay plain text.";

    let mut driver = WebTestDriver::mount(FeatureTestApp {
        markdown_src: md_src.to_string(),
        markdown_size: 18.0,
        clicked_links: Vec::new(),
        code: String::new(),
        item_sizes: Vec::new(),
        theme: ThemeMode::Dark,
    })
    .expect("mount feature app");

    // Verify markdown container attributes, font-size, inline & standalone links, and XSS sanitization.
    let md_el = driver.find_by_id("docs-md").expect("markdown container");
    assert_eq!(
        md_el.attrs.get("data-widget").map(String::as_str),
        Some("markdown")
    );
    assert!(md_el.classes.iter().any(|c| c == "draki-markdown"));
    assert!(driver.html().contains("font-size: 18px"));
    assert!(driver.html().contains("href=\"https://draki.dev/docs\""));
    assert!(driver.html().contains("href=\"https://example.org/guide\""));
    assert!(driver.html().contains("href=\"#\">Unsafe</a>"));
    assert!(!driver.html().contains("javascript:"));
    assert!(driver.html().contains("Literal [brackets] stay plain text."));

    // Dispatch link clicks via id and `#id` selector.
    assert!(driver.click_markdown_link("docs-md", "https://draki.dev/docs"));
    assert!(driver.click_markdown_link("#docs-md", "https://example.org/guide"));
    assert!(!driver.click_markdown_link("missing-md", "https://draki.dev"));
    assert!(!driver.click_markdown_link("rust-editor", "https://draki.dev"));
    assert_eq!(
        driver.app().clicked_links,
        vec![
            "https://draki.dev/docs".to_string(),
            "https://example.org/guide".to_string(),
        ]
    );

    // `markdown_with_size` and `.font_size(...)` emit exact `font-size`.
    let sized = render_tree::<AppMsg>(&markdown_with_size("Hello", 20.0), None);
    assert!(sized.html.contains("font-size: 20px"));

    // VDOM diff detects toggling `on_link_click` via `UpdateHandlers`.
    let without_handler = render_tree::<AppMsg>(&markdown("[A](https://a.test)").id("m"), None);
    let with_handler = render_tree::<AppMsg>(
        &markdown("[A](https://a.test)")
            .id("m")
            .on_link_click(AppMsg::LinkClicked),
        None,
    );
    let patches = diff_vdom(&without_handler.vdom, &with_handler.vdom);
    assert!(
        patches.iter().any(|p| matches!(
            p,
            DomPatch::UpdateHandlers { handlers, .. } if handlers.link_click
        )),
        "expected UpdateHandlers with link_click=true, got {patches:?}"
    );

    // `WebNode::map` transforms `on_link_click` handler cleanly.
    let mapped_node: WebNode<AppMsg> = markdown("[A](https://mapped.test)")
        .id("mapped-md")
        .on_link_click(|href| href)
        .map(AppMsg::MappedLink);
    let mapped_tree = render_tree(&mapped_node, None);
    let mapped_id = &mapped_tree.find_by_id("mapped-md").unwrap().draki_id;
    let cb = mapped_tree
        .handlers
        .get(mapped_id)
        .and_then(|h| h.on_link_click.as_ref())
        .expect("mapped on_link_click handler");
    assert_eq!(
        cb("https://mapped.test".to_string()),
        AppMsg::MappedLink("https://mapped.test".to_string())
    );
}

#[test]
fn pane_grid_renders_vertical_and_horizontal_draggable_splitters_and_clamps_ratios() {
    // Default `pane_grid` -> vertical splitter bar dividing left/right panes (`flex-direction: row`).
    let v_grid: WebNode<AppMsg> = pane_grid(vec![text("Left"), text("Right")]).id("split-v");
    let v_tree = render_tree(&v_grid, None);
    let root = v_tree.find_by_id("split-v").expect("pane-grid root");
    assert_eq!(
        root.attrs.get("data-widget").map(String::as_str),
        Some("pane-grid")
    );
    assert_eq!(
        root.attrs.get("data-axis").map(String::as_str),
        Some("vertical")
    );
    assert!(v_tree.html.contains("flex-direction: row"));
    assert!(v_tree.html.contains("flex: 1 1 0%"));
    assert!(v_tree.html.contains("min-width: 0"));
    assert!(v_tree.html.contains("min-height: 0"));
    assert!(v_tree.html.contains("overflow: auto"));

    let panes = v_tree.find_by_attr("data-draki-pane", "true");
    assert_eq!(panes.len(), 2);
    assert_eq!(
        panes[0].attrs.get("data-pane-ratio").map(String::as_str),
        Some("0.5000")
    );

    let splitters = v_tree.find_by_attr("data-draki-splitter", "true");
    assert_eq!(splitters.len(), 1);
    assert_eq!(
        splitters[0]
            .attrs
            .get("data-draki-splitter-index")
            .map(String::as_str),
        Some("0")
    );
    assert_eq!(
        splitters[0].attrs.get("role").map(String::as_str),
        Some("separator")
    );
    assert_eq!(
        splitters[0]
            .attrs
            .get("aria-orientation")
            .map(String::as_str),
        Some("vertical")
    );
    assert!(v_tree.html.contains("cursor: col-resize"));
    assert!(v_tree.scoped_css.contains(&format!(
        "[data-draki-id=\"{}\"]:hover",
        splitters[0].draki_id
    )));

    // Horizontal axis (`pane_grid_axis(..., true)`) with 3 panes -> 2 horizontal splitters.
    let h_grid: WebNode<AppMsg> =
        pane_grid_axis(vec![text("Top"), text("Mid"), text("Bot")], true).id("split-h");
    let h_tree = render_tree(&h_grid, None);
    let h_root = h_tree.find_by_id("split-h").expect("horizontal pane-grid");
    assert_eq!(
        h_root.attrs.get("data-axis").map(String::as_str),
        Some("horizontal")
    );
    assert!(h_tree.html.contains("flex-direction: column"));
    let h_panes = h_tree.find_by_attr("data-draki-pane", "true");
    assert_eq!(h_panes.len(), 3);
    assert_eq!(
        h_panes[0].attrs.get("data-pane-ratio").map(String::as_str),
        Some("0.3333")
    );
    let h_splitters = h_tree.find_by_attr("data-draki-splitter", "true");
    assert_eq!(h_splitters.len(), 2);
    assert_eq!(
        h_splitters[1]
            .attrs
            .get("data-draki-splitter-index")
            .map(String::as_str),
        Some("1")
    );
    assert_eq!(
        h_splitters[0]
            .attrs
            .get("aria-orientation")
            .map(String::as_str),
        Some("horizontal")
    );
    assert!(h_tree.html.contains("cursor: row-resize"));

    // `.pane_axis(true)` dynamically converts a default vertical pane_grid to horizontal.
    let flipped = render_tree(
        &pane_grid::<AppMsg>(vec![text("A"), text("B")]).pane_axis(true),
        None,
    );
    assert!(flipped.html.contains("data-axis=\"horizontal\""));
    assert!(flipped.html.contains("aria-orientation=\"horizontal\""));
    assert!(flipped.html.contains("cursor: row-resize"));

    // Pure splitter resize math: normal drag, clamping [0.1, 0.9], and invalid inputs.
    let (r0, r1, p0, p1) =
        compute_pane_resize_ratios(497.0, 497.0, 100.0, 1000.0).expect("valid drag");
    assert!((r0 - (597.0 / 994.0)).abs() < 1e-6);
    assert!((r1 - (397.0 / 994.0)).abs() < 1e-6);
    assert!((r0 + r1 - 1.0).abs() < 1e-9);
    assert!((p0 + p1 - 99.4).abs() < 1e-6);

    let (max_r0, max_r1, _, _) =
        compute_pane_resize_ratios(500.0, 500.0, 10_000.0, 1006.0).expect("max clamp");
    assert!((max_r0 - 0.9).abs() < 1e-9);
    assert!((max_r1 - 0.1).abs() < 1e-9);

    let (min_r0, min_r1, _, _) =
        compute_pane_resize_ratios(500.0, 500.0, -10_000.0, 1006.0).expect("min clamp");
    assert!((min_r0 - 0.1).abs() < 1e-9);
    assert!((min_r1 - 0.9).abs() < 1e-9);

    assert!(compute_pane_resize_ratios(500.0, 500.0, 0.0, 0.0).is_none());
    assert!(compute_pane_resize_ratios(f64::NAN, 500.0, 10.0, 1000.0).is_none());
    assert!(compute_pane_resize_ratios(0.0, 0.0, 10.0, 1000.0).is_none());

    // Boundary cases: 0 panes and 1 pane both render 0 splitters.
    let empty_grid: WebNode<AppMsg> = pane_grid(Vec::new()).id("split-empty");
    let empty_tree = render_tree(&empty_grid, None);
    assert_eq!(
        empty_tree
            .find_by_id("split-empty")
            .expect("empty pane-grid root")
            .attrs
            .get("data-widget")
            .map(String::as_str),
        Some("pane-grid")
    );
    assert!(empty_tree.find_by_attr("data-draki-pane", "true").is_empty());
    assert!(
        empty_tree
            .find_by_attr("data-draki-splitter", "true")
            .is_empty()
    );

    let single_grid: WebNode<AppMsg> = pane_grid(vec![text("Solo")]).id("split-one");
    let single_tree = render_tree(&single_grid, None);
    let solo_panes = single_tree.find_by_attr("data-draki-pane", "true");
    assert_eq!(solo_panes.len(), 1);
    assert_eq!(
        solo_panes[0]
            .attrs
            .get("data-pane-ratio")
            .map(String::as_str),
        Some("1.0000")
    );
    assert!(
        single_tree
            .find_by_attr("data-draki-splitter", "true")
            .is_empty()
    );
}

#[test]
fn syntax_highlighted_text_editor_tokenizes_all_languages_safely_and_preserves_plain_compat() {
    // 1. Plain `text_editor` without `.language(...)` or with blank `.language("   ")` remains plain `<textarea>`.
    let plain = render_tree::<AppMsg>(&text_editor("hello", "type here").id("plain-ed"), None);
    assert!(plain.html.starts_with("<textarea "));
    assert!(!plain.html.contains("data-draki-syntax-layer"));
    assert!(!plain.scoped_css.contains(".draki-tok-keyword"));

    let blank_lang = render_tree::<AppMsg>(
        &text_editor("hello", "type here")
            .id("blank-lang-ed")
            .language("   "),
        None,
    );
    assert!(blank_lang.html.starts_with("<textarea "));
    assert!(!blank_lang.html.contains("data-draki-syntax-layer"));
    assert!(!blank_lang.scoped_css.contains(".draki-tok-keyword"));

    let blank_lang_ctor = render_tree::<AppMsg>(
        &text_editor_with_language("hello", "type here", "   ").id("blank-ctor-ed"),
        None,
    );
    assert!(blank_lang_ctor.html.starts_with("<textarea "));
    assert!(!blank_lang_ctor.html.contains("data-draki-syntax-layer"));
    assert!(!blank_lang_ctor.scoped_css.contains(".draki-tok-keyword"));

    // 2. Language-tagged `text_editor` mounts wrapper + `<pre>` backdrop + overlaid `<textarea>` + CSS.
    let mut driver = WebTestDriver::mount(FeatureTestApp {
        markdown_src: String::new(),
        markdown_size: 16.0,
        clicked_links: Vec::new(),
        code: "fn main() {\n    // greet\n    let n: usize = 42;\n    println!(\"hi\");\n}"
            .to_string(),
        item_sizes: Vec::new(),
        theme: ThemeMode::Dark,
    })
    .expect("mount syntax app");

    let wrappers = driver.find_by_attr("data-widget", "text-editor");
    assert_eq!(wrappers.len(), 1);
    assert_eq!(
        wrappers[0].attrs.get("data-language").map(String::as_str),
        Some("rust")
    );
    let syntax_layers = driver.find_by_attr("data-draki-syntax-layer", "true");
    assert_eq!(syntax_layers.len(), 1);
    assert_eq!(
        syntax_layers[0].attrs.get("aria-hidden").map(String::as_str),
        Some("true")
    );

    let html = driver.html();
    assert!(html.contains("<span class=\"draki-tok-keyword\">fn</span>"));
    assert!(html.contains("<span class=\"draki-tok-fn\">main</span>"));
    assert!(html.contains("<span class=\"draki-tok-comment\">// greet</span>"));
    assert!(html.contains("<span class=\"draki-tok-type\">usize</span>"));
    assert!(html.contains("<span class=\"draki-tok-number\">42</span>"));
    assert!(html.contains("<span class=\"draki-tok-fn\">println!</span>"));
    assert!(html.contains("<span class=\"draki-tok-string\">\"hi\"</span>"));
    assert!(html.contains("color: transparent"));
    assert!(html.contains("caret-color: var(--draki-editor-caret, #f4f4f5)"));
    assert!(html.contains("background: transparent"));
    assert!(html.contains("z-index: 1"));
    assert!(driver.scoped_css().contains(".draki-tok-keyword"));
    assert!(driver.scoped_css().contains("[data-theme=\"light\"]"));

    // Editing through `driver.input` updates tokens and strictly escapes XSS payloads.
    assert!(driver.input(
        "rust-editor",
        "let x = \"<script>alert(1)</script>\";\n"
    ));
    let updated_html = driver.html();
    assert!(!updated_html.contains("<script>alert(1)</script>"));
    assert!(updated_html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));

    // Multiple syntax editors inject `SYNTAX_HIGHLIGHT_CSS` only once.
    let multi = render_tree::<AppMsg>(
        &column(vec![
            text_editor_with_language("const a = 1;", "TS", "ts"),
            text_editor_with_language("{\"k\": true}", "JSON", "json"),
        ]),
        None,
    );
    assert_eq!(
        multi.scoped_css.matches(".draki-tok-keyword {").count(),
        1,
        "syntax CSS should be injected once per tree"
    );

    // VDOM diff on syntax text editor updates `<pre>` tokens + `SetInputValue` without replacing wrapper.
    let before = render_tree::<AppMsg>(&text_editor_with_language("let a = 1;", "", "rust").id("e"), None);
    let after = render_tree::<AppMsg>(&text_editor_with_language("let a = 2;", "", "rust").id("e"), None);
    let patches = diff_vdom(&before.vdom, &after.vdom);
    assert!(!patches.iter().any(|p| matches!(p, DomPatch::ReplaceNode { path, .. } if path.len() <= 1)));
    assert!(patches
        .iter()
        .any(|p| matches!(p, DomPatch::SetInputValue { value, .. } if value == "let a = 2;")));

    // 3. Exhaustive lossless & semantic checks across every supported language + UTF-8/unclosed edges.
    let samples = [
        (
            "rs",
            "#[derive(Debug)]\nfn foo<'a>(s: &'a str) -> Option<String> { /* /* nested */ */ let r = r#\"🚀你好\"#; Some(r.into()) }",
        ),
        (
            "tsx",
            "@Component\nexport const App = (n: number): string => `val=${n}`; // ok",
        ),
        ("js", "function run(x) { return x + 0xff; /* block */ }"),
        ("json", "{\n  \"name\": \"draki\",\n  \"count\": -42.5,\n  \"ok\": true,\n  \"nil\": null\n}"),
        ("css", "@media screen { .btn { color: #38bdf8; padding: 12px; width: calc(100% - 4px); } }"),
        ("html", "<!DOCTYPE html><!-- c --><div data-x=\"<unsafe>\">Hi</div>"),
        ("md", "# Title\n\n> Quote\n- **Bold** `code` [Draki](https://draki.dev)\n```rs\nlet x = 1;\n```"),
        ("rust", "\"unclosed string with 你好 and /* unclosed comment"),
    ];

    fn assert_no_raw_html(nodes: &[VNode]) {
        for node in nodes {
            match node {
                VNode::Element(el) => {
                    assert!(
                        el.raw_html.is_none(),
                        "syntax vnode element <{}> must have raw_html == None",
                        el.tag
                    );
                    assert_no_raw_html(&el.children);
                }
                VNode::Fragment(children) => assert_no_raw_html(children),
                VNode::Text(_) => {}
                VNode::RawSvg { .. } => panic!("syntax vnode must not produce RawSvg"),
            }
        }
    }

    for (lang, src) in samples {
        let tokens = tokenize_code(src, lang);
        let reconstructed: String = tokens.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(reconstructed, src, "lossless tokenization failed for {lang}");
        let vnodes = tokenize_to_vnodes(src, lang);
        assert!(!vnodes.is_empty(), "expected non-empty vnodes for {lang}");
        assert_no_raw_html(&vnodes);
    }

    // Boundary cases: empty source and unknown language.
    assert!(tokenize_code("", "rust").is_empty());
    assert!(tokenize_to_vnodes("", "rust").is_empty());
    let empty_syntax_ed = render_tree::<AppMsg>(&text_editor_with_language("", "Code", "rust"), None);
    assert_eq!(
        empty_syntax_ed
            .find_by_attr("data-draki-syntax-layer", "true")
            .len(),
        1
    );

    assert_eq!(normalize_language("unknown"), "plain");
    assert_eq!(normalize_language("   "), "plain");
    let unknown_tokens = tokenize_code("let x = 1;", "unknown");
    assert_eq!(unknown_tokens.len(), 1);
    assert_eq!(unknown_tokens[0].kind, SyntaxTokenKind::Plain);
    assert_eq!(unknown_tokens[0].text, "let x = 1;");
    let unknown_vnodes = tokenize_to_vnodes("let x = 1;", "unknown");
    assert_eq!(unknown_vnodes, vec![VNode::Text("let x = 1;".to_string())]);
    assert_no_raw_html(&unknown_vnodes);

    assert_eq!(normalize_language("rs"), "rust");
    assert_eq!(normalize_language("TSX"), "typescript");
    assert_eq!(normalize_language("js"), "javascript");
    assert_eq!(normalize_language("md"), "markdown");
    assert_eq!(normalize_language("json"), "json");
    assert_eq!(normalize_language("css"), "css");
    assert_eq!(normalize_language("html"), "html");

    let json_tokens = tokenize_code("{\"key\": \"val\", \"n\": 3, \"ok\": true}", "json");
    assert!(json_tokens
        .iter()
        .any(|t| t.kind == SyntaxTokenKind::Attr && t.text == "\"key\""));
    assert!(json_tokens
        .iter()
        .any(|t| t.kind == SyntaxTokenKind::String && t.text == "\"val\""));
    assert!(json_tokens
        .iter()
        .any(|t| t.kind == SyntaxTokenKind::Number && t.text == "3"));
    assert!(json_tokens
        .iter()
        .any(|t| t.kind == SyntaxTokenKind::Keyword && t.text == "true"));

    let html_tokens = tokenize_code("<!-- note --><a href=\"/\">x</a>", "html");
    assert!(html_tokens
        .iter()
        .any(|t| t.kind == SyntaxTokenKind::Comment && t.text == "<!-- note -->"));
    assert!(html_tokens
        .iter()
        .any(|t| t.kind == SyntaxTokenKind::Attr && t.text == "href"));
}

#[test]
fn web_style_composable_transforms_and_dynamic_hover_dark_styles() {
    let transformed = WebStyle::new()
        .translate_x(12.0)
        .translate_y(-4.5)
        .scale(1.1)
        .rotate_deg(15.0);
    assert_eq!(
        transformed.to_inline_css(),
        "transform: translateX(12px) translateY(-4.5px) scale(1.1) rotate(15deg)"
    );

    let extra_transforms = WebStyle::new()
        .scale_x(2.0)
        .scale_y(0.5)
        .scale_xy(1.5, 2.0)
        .translate(8.0, 16.0);
    assert_eq!(
        extra_transforms.to_inline_css(),
        "transform: scaleX(2) scaleY(0.5) scale(1.5, 2) translate(8px, 16px)"
    );

    // Non-finite floats degrade safely without producing NaN/inf CSS.
    let guarded = WebStyle::new()
        .scale(f32::NAN)
        .rotate_deg(f32::INFINITY)
        .translate_x(f32::NEG_INFINITY);
    assert_eq!(
        guarded.to_inline_css(),
        "transform: scale(1) rotate(0deg) translateX(0)"
    );

    // Dynamic `hover_style` & `dark_style` on BOTH `WebStyle` and `WebNode`.
    let card_style = WebStyle::new()
        .bg(WebColor::rgb(255, 255, 255))
        .hover_style(WebStyle::new().translate_y(-2.0))
        .dark_style(
            WebStyle::new()
                .bg(WebColor::rgb(24, 24, 27))
                .hover_style(WebStyle::new().scale(1.03)),
        );
    assert!(!WebStyle::new().dark_style(WebStyle::new().opacity(0.9)).is_empty());

    let node: WebNode<AppMsg> = container(text("Card"))
        .id("themed-card")
        .style(card_style)
        .dark_style(WebStyle::new().text_color(WebColor::rgb(244, 244, 245)));

    let light_tree = render_tree_with_theme(&node, ThemeMode::Light, None);
    assert!(light_tree.html.contains("background-color: #ffffff"));
    assert!(!light_tree.html.contains("background-color: #18181b"));
    assert!(
        light_tree
            .scoped_css
            .contains("[data-theme=\"dark\"] [data-draki-id=\"dk-themed-card-1\"]")
    );
    assert!(
        light_tree
            .scoped_css
            .contains("background-color: #18181b !important")
    );
    assert!(
        light_tree
            .scoped_css
            .contains("color: #f4f4f5 !important")
    );
    assert!(
        light_tree
            .scoped_css
            .contains(":hover { transform: translateY(-2px) !important; }")
    );
    assert!(
        light_tree
            .scoped_css
            .contains("[data-theme=\"dark\"] [data-draki-id=\"dk-themed-card-1\"]:hover { transform: scale(1.03) !important; }")
    );

    let dark_tree = render_tree_with_theme(&node, ThemeMode::Dark, None);
    assert!(dark_tree.html.contains("background-color: #18181b"));
    assert!(dark_tree.html.contains("color: #f4f4f5"));

    let doc = render_document_html(&dark_tree, "Themed", ThemeMode::Dark, "app");
    assert!(doc.contains("--draki-editor-caret: #f4f4f5"));

    // `WebNode::map` preserves dark inline styles and `[data-theme="dark"]` scoped CSS across distinct message types.
    let mapped: WebNode<u8> = node.map(|_| 1u8);
    let mapped_dark_tree = render_tree_with_theme(&mapped, ThemeMode::Dark, None);
    assert!(mapped_dark_tree.html.contains("background-color: #18181b"));
    assert!(mapped_dark_tree.html.contains("color: #f4f4f5"));
    assert!(
        mapped_dark_tree
            .scoped_css
            .contains("[data-theme=\"dark\"] [data-draki-id=\"dk-themed-card-1\"]")
    );
    assert!(
        mapped_dark_tree
            .scoped_css
            .contains("background-color: #18181b !important")
    );
    assert!(
        mapped_dark_tree
            .scoped_css
            .contains("color: #f4f4f5 !important")
    );
    assert!(
        mapped_dark_tree
            .scoped_css
            .contains("[data-theme=\"dark\"] [data-draki-id=\"dk-themed-card-1\"]:hover { transform: scale(1.03) !important; }")
    );
}

#[test]
fn per_item_resize_observer_helpers_and_half_pixel_deduplication() {
    // Half-pixel epsilon deduplication prevents subpixel oscillation even across 0.5 boundaries.
    assert!(resize_dims_changed(None, 300.0, 49.49));
    assert!(!resize_dims_changed(Some((300.0, 49.49)), 300.0, 49.51));
    assert!(!resize_dims_changed(Some((300.0, 49.49)), 300.49, 49.98));
    assert!(resize_dims_changed(Some((300.0, 49.49)), 300.0, 50.0));
    assert!(resize_dims_changed(Some((300.0, 49.49)), 300.5, 49.49));
    assert!(!resize_dims_changed(None, f32::NAN, 40.0));
    assert!(!resize_dims_changed(None, 100.0, -1.0));

    let mut driver = WebTestDriver::mount(FeatureTestApp {
        markdown_src: String::new(),
        markdown_size: 16.0,
        clicked_links: Vec::new(),
        code: String::new(),
        item_sizes: Vec::new(),
        theme: ThemeMode::Dark,
    })
    .expect("mount resize app");

    let item = driver
        .find_by_id("measured-row-3")
        .expect("measured item wrapper");
    assert_eq!(
        item.attrs.get("data-virtual-item-index").map(String::as_str),
        Some("3")
    );
    assert_eq!(
        item.attrs.get("data-resize-box").map(String::as_str),
        Some("border-box")
    );

    assert!(driver.resize("measured-row-3", 420.0, 84.5));
    assert_eq!(driver.app().item_sizes, vec![(3, 84.5)]);

    // `on_resize_opt` returning `None` suppresses dispatch cleanly.
    assert!(!driver.resize("filtered-row", 420.0, 30.0));
    assert_eq!(driver.app().item_sizes, vec![(3, 84.5)]);
    assert!(driver.resize("filtered-row", 420.0, 75.0));
    assert_eq!(driver.app().item_sizes, vec![(3, 84.5), (9, 75.0)]);
}
