use std::sync::{Arc, Mutex};

use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, DESKTOP_ENGINES, DESKTOP_TARGETS, EngineKind, TargetPlatform,
};

use crate::ClipboardError;

/// Validated RGBA8 image payload exchanged with a [`ClipboardBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardImage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl ClipboardImage {
    /// Creates an RGBA8 clipboard image after verifying dimensions and exact buffer length.
    pub fn new(width: usize, height: usize, rgba: Vec<u8>) -> Result<Self, ClipboardError> {
        let image = Self {
            width,
            height,
            rgba,
        };
        image.validate()?;
        Ok(image)
    }

    /// Validates non-zero dimensions and that `rgba.len() == width * height * 4`.
    pub fn validate(&self) -> Result<(), ClipboardError> {
        if self.width == 0 || self.height == 0 {
            return Err(ClipboardError::ZeroImageDimensions {
                width: self.width,
                height: self.height,
            });
        }
        let expected_bytes = self
            .width
            .checked_mul(self.height)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or(ClipboardError::ImageSizeOverflow {
                width: self.width,
                height: self.height,
            })?;
        if self.rgba.len() != expected_bytes {
            return Err(ClipboardError::InvalidImageBuffer {
                width: self.width,
                height: self.height,
                actual_bytes: self.rgba.len(),
                expected_bytes,
            });
        }
        Ok(())
    }
}

/// Cross-platform clipboard storage interface supporting text and RGBA8 image payloads.
pub trait ClipboardBackend: Send + Sync {
    fn read_text(&self) -> Result<String, ClipboardError>;
    fn write_text(&self, text: &str) -> Result<(), ClipboardError>;
    fn read_image(&self) -> Result<ClipboardImage, ClipboardError>;
    fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError>;
    fn clear(&self) -> Result<(), ClipboardError>;

    /// Declares the target platforms supported by this backend.
    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    /// Declares the rendering engines supported by this backend.
    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}

impl<B: ClipboardBackend + ?Sized> ClipboardBackend for Arc<B> {
    fn read_text(&self) -> Result<String, ClipboardError> {
        (**self).read_text()
    }

    fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        (**self).write_text(text)
    }

    fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
        (**self).read_image()
    }

    fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
        (**self).write_image(image)
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        (**self).clear()
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        (**self).supported_targets()
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        (**self).supported_engines()
    }
}

#[derive(Debug, Default)]
enum ClipboardSlot {
    #[default]
    Empty,
    Text(String),
    Image(ClipboardImage),
}

/// Thread-safe in-memory [`ClipboardBackend`] for headless environments and deterministic tests.
#[derive(Debug, Default)]
pub struct InMemoryClipboard {
    slot: Mutex<ClipboardSlot>,
}

impl InMemoryClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_text(text: impl Into<String>) -> Self {
        Self {
            slot: Mutex::new(ClipboardSlot::Text(text.into())),
        }
    }
}

impl ClipboardBackend for InMemoryClipboard {
    fn read_text(&self) -> Result<String, ClipboardError> {
        let guard = self
            .slot
            .lock()
            .expect("in-memory clipboard mutex poisoned");
        match &*guard {
            ClipboardSlot::Text(text) => Ok(text.clone()),
            ClipboardSlot::Empty | ClipboardSlot::Image(_) => Err(ClipboardError::Empty),
        }
    }

    fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        let owned = text.to_owned();
        let mut guard = self
            .slot
            .lock()
            .expect("in-memory clipboard mutex poisoned");
        *guard = ClipboardSlot::Text(owned);
        Ok(())
    }

    fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
        let guard = self
            .slot
            .lock()
            .expect("in-memory clipboard mutex poisoned");
        match &*guard {
            ClipboardSlot::Image(img) => Ok(img.clone()),
            ClipboardSlot::Empty | ClipboardSlot::Text(_) => Err(ClipboardError::Empty),
        }
    }

    fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
        image.validate()?;
        let cloned = image.clone();
        let mut guard = self
            .slot
            .lock()
            .expect("in-memory clipboard mutex poisoned");
        *guard = ClipboardSlot::Image(cloned);
        Ok(())
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        let mut guard = self
            .slot
            .lock()
            .expect("in-memory clipboard mutex poisoned");
        *guard = ClipboardSlot::Empty;
        Ok(())
    }
}

/// Web / browser [`ClipboardBackend`] combining a thread-safe synchronized buffer with
/// `navigator.clipboard.writeText(...)` mirroring on `wasm32`.
#[derive(Debug, Default)]
pub struct WebClipboard {
    buffer: InMemoryClipboard,
}

impl WebClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_text(text: impl Into<String>) -> Self {
        Self {
            buffer: InMemoryClipboard::with_text(text),
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn browser_clipboard() -> Result<web_sys::Clipboard, ClipboardError> {
    use wasm_bindgen::{JsCast, JsValue};

    let window = web_sys::window().ok_or_else(|| {
        ClipboardError::Unsupported("browser window is unavailable".to_string())
    })?;
    let navigator = window.navigator();
    let raw = js_sys::Reflect::get(&navigator, &JsValue::from_str("clipboard")).map_err(|_| {
        ClipboardError::Unsupported("navigator.clipboard property access failed".to_string())
    })?;
    if raw.is_undefined() || raw.is_null() {
        return Err(ClipboardError::Unsupported(
            "navigator.clipboard is unavailable in this browser context".to_string(),
        ));
    }
    raw.dyn_into::<web_sys::Clipboard>().map_err(|_| {
        ClipboardError::Unsupported("navigator.clipboard does not implement Clipboard".to_string())
    })
}

#[cfg(target_arch = "wasm32")]
fn mirror_browser_clipboard_text(text: &str) -> Result<(), ClipboardError> {
    let clipboard = browser_clipboard()?;
    let promise = clipboard.write_text(text);
    // Await via JsFuture so browser permission denials are handled cleanly without triggering
    // unhandled Promise rejections or leaking JS closures.
    wasm_bindgen_futures::spawn_local(async move {
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    });
    Ok(())
}

impl ClipboardBackend for WebClipboard {
    fn read_text(&self) -> Result<String, ClipboardError> {
        self.buffer.read_text()
    }

    fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        #[cfg(target_arch = "wasm32")]
        mirror_browser_clipboard_text(text)?;
        self.buffer.write_text(text)
    }

    fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
        self.buffer.read_image()
    }

    fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
        self.buffer.write_image(image)
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        #[cfg(target_arch = "wasm32")]
        mirror_browser_clipboard_text("")?;
        self.buffer.clear()
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        ALL_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        ALL_ENGINES
    }
}

/// Native OS clipboard adapter backed by `arboard` on desktop and a stub adapter on WASM.
pub struct SystemClipboard {
    #[cfg(not(target_arch = "wasm32"))]
    inner: Mutex<arboard::Clipboard>,
}

impl SystemClipboard {
    /// Target platforms supported by [`SystemClipboard`].
    pub const SUPPORTED_TARGETS: &'static [TargetPlatform] = DESKTOP_TARGETS;

    /// Rendering engines supported by [`SystemClipboard`].
    pub const SUPPORTED_ENGINES: &'static [EngineKind] = DESKTOP_ENGINES;

    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> Result<Self, ClipboardError> {
        let clipboard = arboard::Clipboard::new().map_err(map_arboard_error)?;
        Ok(Self {
            inner: Mutex::new(clipboard),
        })
    }

    #[cfg(target_arch = "wasm32")]
    pub fn new() -> Result<Self, ClipboardError> {
        Ok(Self {})
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn map_arboard_error(err: arboard::Error) -> ClipboardError {
    match err {
        arboard::Error::ContentNotAvailable => ClipboardError::Empty,
        arboard::Error::ClipboardOccupied => ClipboardError::Occupied,
        arboard::Error::ClipboardNotSupported => ClipboardError::Unsupported(err.to_string()),
        other => ClipboardError::Backend(other.to_string()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl ClipboardBackend for SystemClipboard {
    fn read_text(&self) -> Result<String, ClipboardError> {
        let mut guard = self.inner.lock().expect("system clipboard mutex poisoned");
        guard.get_text().map_err(map_arboard_error)
    }

    fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        let mut guard = self.inner.lock().expect("system clipboard mutex poisoned");
        guard.set_text(text).map_err(map_arboard_error)
    }

    fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
        let image = {
            let mut guard = self.inner.lock().expect("system clipboard mutex poisoned");
            guard.get_image().map_err(map_arboard_error)?
        };
        ClipboardImage::new(image.width, image.height, image.bytes.into_owned())
    }

    fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
        image.validate()?;
        let data = arboard::ImageData {
            width: image.width,
            height: image.height,
            bytes: std::borrow::Cow::Borrowed(&image.rgba),
        };
        let mut guard = self.inner.lock().expect("system clipboard mutex poisoned");
        guard.set_image(data).map_err(map_arboard_error)
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        let mut guard = self.inner.lock().expect("system clipboard mutex poisoned");
        guard.clear().map_err(map_arboard_error)
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        Self::SUPPORTED_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        Self::SUPPORTED_ENGINES
    }
}

#[cfg(target_arch = "wasm32")]
impl ClipboardBackend for SystemClipboard {
    fn read_text(&self) -> Result<String, ClipboardError> {
        Err(ClipboardError::Unsupported(
            "synchronous system clipboard read is unavailable on wasm32".to_string(),
        ))
    }

    fn write_text(&self, _text: &str) -> Result<(), ClipboardError> {
        Err(ClipboardError::Unsupported(
            "synchronous system clipboard write is unavailable on wasm32".to_string(),
        ))
    }

    fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
        Err(ClipboardError::Unsupported(
            "synchronous system clipboard image read is unavailable on wasm32".to_string(),
        ))
    }

    fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
        image.validate()?;
        Err(ClipboardError::Unsupported(
            "synchronous system clipboard image write is unavailable on wasm32".to_string(),
        ))
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        Err(ClipboardError::Unsupported(
            "synchronous system clipboard clear is unavailable on wasm32".to_string(),
        ))
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        Self::SUPPORTED_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        Self::SUPPORTED_ENGINES
    }
}
