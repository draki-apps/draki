#[allow(clippy::all)]
pub mod generated;

use draki_runtime::TargetPlatform;
use draki_web_core::WebAppBuilder;

/// Constructs a fresh [`generated::App`] instance for SSR, testing, or WASM mounting.
pub fn create_app() -> generated::App {
    generated::App::new()
}

/// Renders the initial SSR inner HTML and scoped CSS for the Web Showcase app.
///
/// The resulting markup matches the initial client VDOM identically so browser hydration
/// reuses the server-rendered DOM nodes in place.
pub fn render_ssr_markup() -> (String, String) {
    let driver = WebAppBuilder::new(create_app())
        .mount_selector("#app")
        .sync_browser_history(false)
        .sync_system_theme(false)
        .target_platform(TargetPlatform::Wasm)
        .into_driver()
        .expect("failed to mount showcase-web driver for SSR snapshot");
    (driver.html().to_string(), driver.scoped_css().to_string())
}

/// Mounts the Draki Web Showcase app into the element `#<mount_id>`.
///
/// When `hydrate` is `true` and `#<mount_id>` already contains SSR-rendered children,
/// `draki-web-core` hydrates the existing DOM nodes in place instead of replacing them.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn mount_showcase(mount_id: &str, hydrate: bool) -> Result<(), wasm_bindgen::JsValue> {
    let selector = if mount_id.starts_with('#') {
        mount_id.to_string()
    } else {
        format!("#{mount_id}")
    };
    WebAppBuilder::new(create_app())
        .mount_selector(selector)
        .hydrate(hydrate)
        .sync_browser_history(false)
        .sync_system_theme(false)
        .run()
        .map_err(|err| wasm_bindgen::JsValue::from_str(&err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use draki_web_core::{VNode, WebTestDriver};

    fn mount_driver() -> WebTestDriver<generated::App> {
        WebAppBuilder::new(create_app())
            .mount_selector("#app")
            .sync_browser_history(false)
            .sync_system_theme(false)
            .target_platform(TargetPlatform::Wasm)
            .into_driver()
            .expect("showcase-web test driver should mount cleanly")
    }

    fn find_vdom_style_by_draki_id(nodes: &[VNode], target_id: &str) -> Option<String> {
        for node in nodes {
            match node {
                VNode::Element(el) => {
                    if el.draki_id.as_deref() == Some(target_id) {
                        return el.attrs.get("style").cloned();
                    }
                    if let Some(found) = find_vdom_style_by_draki_id(&el.children, target_id) {
                        return Some(found);
                    }
                }
                VNode::RawSvg {
                    draki_id, style, ..
                } if draki_id == target_id => {
                    return Some(style.clone());
                }
                VNode::Fragment(children) => {
                    if let Some(found) = find_vdom_style_by_draki_id(children, target_id) {
                        return Some(found);
                    }
                }
                VNode::Text(_) | VNode::RawSvg { .. } => {}
            }
        }
        None
    }

    fn element_style_by_test_id(driver: &WebTestDriver<generated::App>, test_id: &str) -> String {
        let el = driver
            .find_by_test_id(test_id)
            .unwrap_or_else(|| panic!("expected rendered element with data-testid=\"{test_id}\""));
        find_vdom_style_by_draki_id(&driver.rendered().vdom, &el.draki_id).unwrap_or_else(|| {
            panic!(
                "expected inline style attribute on element data-testid=\"{test_id}\" (draki_id={})",
                el.draki_id
            )
        })
    }

    #[test]
    fn initial_render_and_ssr_markup_match_contract() {
        let driver = mount_driver();
        assert_eq!(
            driver.find_by_test_id("engine-badge").map(|e| e.text_content.as_str()),
            Some("Engine: web")
        );
        assert_eq!(
            driver.find_by_test_id("theme-mode").map(|e| e.text_content.as_str()),
            Some("Theme: dark")
        );
        assert!(driver.find_by_test_id("qr-preview").is_some());
        assert_eq!(
            driver.find_by_test_id("counter-value").map(|e| e.text_content.as_str()),
            Some("Count: 0")
        );
        assert_eq!(
            driver.find_by_test_id("profile-summary").map(|e| e.text_content.as_str()),
            Some("Ada · level 1 · verified=false")
        );
        assert_eq!(
            driver.find_by_test_id("task-count").map(|e| e.text_content.as_str()),
            Some("Tasks: 0")
        );
        assert_eq!(
            driver.find_by_test_id("markdown-last-link").map(|e| e.text_content.as_str()),
            Some("Link: none")
        );
        assert_eq!(
            driver.find_by_test_id("virtual-metrics").map(|e| e.text_content.as_str()),
            Some("Scroll: 0 · Viewport: 240")
        );

        let (ssr_html, ssr_css) = render_ssr_markup();
        assert!(!ssr_html.is_empty());
        assert!(!ssr_css.is_empty());
        assert!(ssr_html.contains("data-testid=\"counter-value\""));
        assert!(ssr_html.contains("Count: 0"));
        assert!(ssr_html.contains("data-testid=\"virtual-list\""));
        assert!(ssr_css.contains(":hover"));
        assert!(ssr_css.contains("[data-theme=\"dark\"]"));
        assert_eq!(ssr_html, driver.html());
        assert_eq!(ssr_css, driver.scoped_css());
    }

    #[test]
    fn interactive_counter_profile_tasks_transforms_forms_and_markdown_links() {
        let mut driver = mount_driver();

        // Counter & Theme
        assert!(driver.click("counter-inc"));
        assert_eq!(
            driver.find_by_test_id("counter-value").map(|e| e.text_content.as_str()),
            Some("Count: 1")
        );
        assert!(driver.click("toggle-theme"));
        assert_eq!(
            driver.find_by_test_id("theme-mode").map(|e| e.text_content.as_str()),
            Some("Theme: light")
        );

        // Nested struct promote
        assert!(driver.click("profile-promote"));
        assert_eq!(
            driver.find_by_test_id("profile-summary").map(|e| e.text_content.as_str()),
            Some("Ada · level 2 · verified=true")
        );

        // Empty schema-backed struct list + keyed <For> local state
        assert!(driver.click("task-add-first"));
        assert!(driver.click("task-add-second"));
        assert_eq!(
            driver.find_by_test_id("task-count").map(|e| e.text_content.as_str()),
            Some("Tasks: 2")
        );
        let rows = driver.find_by_attr("data-testid", "task-row");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].attrs.get("data-key").map(String::as_str), Some("t-1"));
        assert_eq!(rows[1].attrs.get("data-key").map(String::as_str), Some("t-2"));

        // Bump second row's keyed clicks before removing the first row
        let bump_buttons = driver.find_by_attr("data-testid", "row-bump");
        let second_bump_id = bump_buttons[1].draki_id.clone();
        assert!(driver.click(&second_bump_id));
        assert!(driver.click("task-remove-first"));
        assert_eq!(
            driver.find_by_test_id("task-count").map(|e| e.text_content.as_str()),
            Some("Tasks: 1")
        );
        assert_eq!(
            driver.find_by_test_id("task-title").map(|e| e.text_content.as_str()),
            Some("Verify Hydration")
        );
        assert_eq!(
            driver.find_by_test_id("row-clicks").map(|e| e.text_content.as_str()),
            Some("Clicks: 1")
        );

        // Dynamic inline transforms: inspect dynamic-box directly before and after boost
        let initial_box_style = element_style_by_test_id(&driver, "dynamic-box");
        assert!(
            initial_box_style.contains("width: 160px"),
            "expected initial dynamic-box width: 160px, got: {initial_box_style}"
        );
        assert!(
            !initial_box_style.contains("width: 240px"),
            "dynamic-box should not report width: 240px before boost: {initial_box_style}"
        );

        assert!(driver.click("transform-boost"));
        let boosted_box_style = element_style_by_test_id(&driver, "dynamic-box");
        assert!(
            boosted_box_style.contains("width: 240px"),
            "expected boosted dynamic-box width: 240px, got: {boosted_box_style}"
        );
        assert!(
            boosted_box_style.contains("transform: scale(1.15) rotate(12deg) translateX(18px)"),
            "expected boosted dynamic-box transform, got: {boosted_box_style}"
        );

        // Forms & Markdown link click
        assert!(driver.select("select-box", "Gamma"));
        assert_eq!(
            driver.find_by_test_id("select-value").map(|e| e.text_content.as_str()),
            Some("Select: Gamma")
        );
        assert!(driver.slide("slider-control", 75.0));
        assert_eq!(
            driver.find_by_test_id("slider-value").map(|e| e.text_content.as_str()),
            Some("Slider: 75")
        );
        assert!(driver.click_markdown_link("markdown-viewer", "https://draki.dev/guide"));
        assert_eq!(
            driver.find_by_test_id("markdown-last-link").map(|e| e.text_content.as_str()),
            Some("Link: https://draki.dev/guide")
        );

        // Code editor input & virtual list scroll
        assert!(driver.input("code-editor", "fn ok() {}"));
        assert_eq!(
            driver.find_by_test_id("code-length").map(|e| e.text_content.as_str()),
            Some("Code chars: 10")
        );
        assert!(driver.scroll("showcase-vlist", 320.0));
        assert_eq!(
            driver.find_by_test_id("virtual-metrics").map(|e| e.text_content.as_str()),
            Some("Scroll: 320 · Viewport: 240")
        );

        // Expanding virtual list container height resizes virtual-list to 360px, while
        // virtual-metrics Viewport only updates when the ResizeObserver callback fires.
        let before_vlist_style = element_style_by_test_id(&driver, "virtual-list");
        assert!(
            before_vlist_style.contains("height: 240px"),
            "expected initial virtual-list height: 240px, got: {before_vlist_style}"
        );
        assert!(driver.click("virtual-resize-btn"));
        let after_vlist_style = element_style_by_test_id(&driver, "virtual-list");
        assert!(
            after_vlist_style.contains("height: 360px"),
            "expected expanded virtual-list height: 360px, got: {after_vlist_style}"
        );
        assert_eq!(
            driver.find_by_test_id("virtual-metrics").map(|e| e.text_content.as_str()),
            Some("Scroll: 320 · Viewport: 240")
        );
        assert!(driver.resize("showcase-vlist", 640.0, 360.0));
        assert_eq!(
            driver.find_by_test_id("virtual-metrics").map(|e| e.text_content.as_str()),
            Some("Scroll: 320 · Viewport: 360")
        );
    }
}
