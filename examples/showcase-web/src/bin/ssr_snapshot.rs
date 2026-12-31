#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let (html, css) = showcase_web::render_ssr_markup();
    match std::env::args().nth(1).as_deref() {
        Some("--html") => print!("{html}"),
        Some("--css") => print!("{css}"),
        _ => {
            println!("<!--DRAKI_SSR_HTML_START-->");
            println!("{html}");
            println!("<!--DRAKI_SSR_HTML_END-->");
            println!("<!--DRAKI_SSR_CSS_START-->");
            println!("{css}");
            println!("<!--DRAKI_SSR_CSS_END-->");
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {}
