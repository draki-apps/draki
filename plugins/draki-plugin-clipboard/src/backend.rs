use std::sync::{Arc, Mutex};

use draki_runtime::mock_io::{self, MockIoHub};
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, DESKTOP_ENGINES, DESKTOP_TARGETS, EngineKind, TargetPlatform,
};

use crate::{ClipboardError, MAX_CLIPBOARD_IMAGE_BYTES, MAX_CLIPBOARD_TEXT_BYTES};

pub(crate) fn validate_clipboard_text_len(text: &str) -> Result<(), ClipboardError> {
    if text.len() > MAX_CLIPBOARD_TEXT_BYTES {
        return Err(ClipboardError::Backend(format!(
            "clipboard text length ({} bytes) exceeds maximum allowed size ({MAX_CLIPBOARD_TEXT_BYTES} bytes)",
            text.len()
        )));
    }
    Ok(())
}

/// Validated RGBA8 image payload exchanged with a [`ClipboardBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardImage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl ClipboardImage {
    /// Creates an RGBA8 clipboard image after verifying dimensions, byte cap, and exact buffer length.
    pub fn new(width: usize, height: usize, rgba: Vec<u8>) -> Result<Self, ClipboardError> {
        let image = Self {
            width,
            height,
            rgba,
        };
        image.validate()?;
        Ok(image)
    }

    /// Validates non-zero dimensions, `MAX_CLIPBOARD_IMAGE_BYTES` bound, and `rgba.len() == width * height * 4`.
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
            .filter(|&bytes| bytes <= MAX_CLIPBOARD_IMAGE_BYTES)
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

    /// Reads clipboard text for background change polling ([`crate::ClipboardWatcher`]).
    ///
    /// Defaults to [`Self::read_text`]. Backends that journal reads (such as
    /// [`MockIoClipboardBackend`]) override this with a side-effect-free snapshot so polling
    /// never pollutes deterministic journals.
    fn peek_text(&self) -> Result<String, ClipboardError> {
        self.read_text()
    }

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

    fn peek_text(&self) -> Result<String, ClipboardError> {
        (**self).peek_text()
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
        let guard = draki_runtime::lock_or_recover(&self.slot);
        match &*guard {
            ClipboardSlot::Text(text) => {
                validate_clipboard_text_len(text)?;
                Ok(text.clone())
            }
            ClipboardSlot::Empty | ClipboardSlot::Image(_) => Err(ClipboardError::Empty),
        }
    }

    fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        validate_clipboard_text_len(text)?;
        let owned = text.to_owned();
        let mut guard = draki_runtime::lock_or_recover(&self.slot);
        *guard = ClipboardSlot::Text(owned);
        Ok(())
    }

    fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
        let guard = draki_runtime::lock_or_recover(&self.slot);
        match &*guard {
            ClipboardSlot::Image(img) => {
                img.validate()?;
                Ok(img.clone())
            }
            ClipboardSlot::Empty | ClipboardSlot::Text(_) => Err(ClipboardError::Empty),
        }
    }

    fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
        image.validate()?;
        let cloned = image.clone();
        let mut guard = draki_runtime::lock_or_recover(&self.slot);
        *guard = ClipboardSlot::Image(cloned);
        Ok(())
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        let mut guard = draki_runtime::lock_or_recover(&self.slot);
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

    let window = web_sys::window()
        .ok_or_else(|| ClipboardError::Unsupported("browser window is unavailable".to_string()))?;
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
        validate_clipboard_text_len(text)?;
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

/// [`ClipboardBackend`] routing text through a shared [`MockIoHub`] (journaled) and holding
/// RGBA images in a local slot, so the OS pasteboard is never touched.
///
/// Text and image remain mutually exclusive like a real pasteboard: writing one replaces the
/// other. An empty hub clipboard text reads back as [`ClipboardError::Empty`].
#[derive(Debug)]
pub struct MockIoClipboardBackend {
    hub: Arc<MockIoHub>,
    image: Mutex<Option<ClipboardImage>>,
}

impl MockIoClipboardBackend {
    pub fn new(hub: Arc<MockIoHub>) -> Self {
        Self {
            hub,
            image: Mutex::new(None),
        }
    }

    /// Returns a backend bound to [`mock_io::global_hub`] when Mock IO is active.
    pub fn from_global() -> Option<Self> {
        mock_io::global_hub().map(Self::new)
    }

    pub fn hub(&self) -> &Arc<MockIoHub> {
        &self.hub
    }

    fn image_slot(&self) -> std::sync::MutexGuard<'_, Option<ClipboardImage>> {
        draki_runtime::lock_or_recover(&self.image)
    }
}

impl ClipboardBackend for MockIoClipboardBackend {
    fn read_text(&self) -> Result<String, ClipboardError> {
        let text = self.hub.clipboard_read();
        if text.is_empty() {
            Err(ClipboardError::Empty)
        } else {
            validate_clipboard_text_len(&text)?;
            Ok(text)
        }
    }

    fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        validate_clipboard_text_len(text)?;
        *self.image_slot() = None;
        self.hub.clipboard_write(text);
        Ok(())
    }

    fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
        let img = self.image_slot().clone().ok_or(ClipboardError::Empty)?;
        img.validate()?;
        Ok(img)
    }

    fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
        image.validate()?;
        *self.image_slot() = Some(image.clone());
        self.hub.clipboard_clear();
        Ok(())
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        *self.image_slot() = None;
        self.hub.clipboard_clear();
        Ok(())
    }

    fn peek_text(&self) -> Result<String, ClipboardError> {
        let snapshot = self.hub.clipboard_snapshot();
        if snapshot.text.is_empty() {
            Err(ClipboardError::Empty)
        } else {
            validate_clipboard_text_len(&snapshot.text)?;
            Ok(snapshot.text)
        }
    }
}

enum SystemClipboardInner {
    /// Deterministic Mock IO clipboard selected when a [`MockIoHub`] is active at construction.
    Mock(MockIoClipboardBackend),
    #[cfg(not(target_arch = "wasm32"))]
    Os(Mutex<arboard::Clipboard>),
    #[cfg(target_arch = "wasm32")]
    Unsupported,
}

/// Native OS clipboard adapter backed by `arboard` on desktop and a stub adapter on WASM.
///
/// When `draki_runtime::mock_io::global_hub()` is active at construction (e.g.
/// `DRAKI_MOCK_IO=1`), [`SystemClipboard::new`] selects a [`MockIoClipboardBackend`] instead, so
/// `arboard` and the OS pasteboard are never touched.
pub struct SystemClipboard {
    inner: SystemClipboardInner,
}

impl SystemClipboard {
    /// Target platforms supported by [`SystemClipboard`].
    pub const SUPPORTED_TARGETS: &'static [TargetPlatform] = DESKTOP_TARGETS;

    /// Rendering engines supported by [`SystemClipboard`].
    pub const SUPPORTED_ENGINES: &'static [EngineKind] = DESKTOP_ENGINES;

    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> Result<Self, ClipboardError> {
        if let Some(mock) = MockIoClipboardBackend::from_global() {
            return Ok(Self {
                inner: SystemClipboardInner::Mock(mock),
            });
        }
        let clipboard = arboard::Clipboard::new().map_err(map_arboard_error)?;
        Ok(Self {
            inner: SystemClipboardInner::Os(Mutex::new(clipboard)),
        })
    }

    #[cfg(target_arch = "wasm32")]
    pub fn new() -> Result<Self, ClipboardError> {
        Ok(Self {
            inner: match MockIoClipboardBackend::from_global() {
                Some(mock) => SystemClipboardInner::Mock(mock),
                None => SystemClipboardInner::Unsupported,
            },
        })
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
        match &self.inner {
            SystemClipboardInner::Mock(mock) => mock.read_text(),
            SystemClipboardInner::Os(os) => {
                let text = {
                    let mut guard = draki_runtime::lock_or_recover(os);
                    guard.get_text().map_err(map_arboard_error)?
                };
                validate_clipboard_text_len(&text)?;
                Ok(text)
            }
        }
    }

    fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        validate_clipboard_text_len(text)?;
        match &self.inner {
            SystemClipboardInner::Mock(mock) => mock.write_text(text),
            SystemClipboardInner::Os(os) => {
                let mut guard = draki_runtime::lock_or_recover(os);
                guard.set_text(text).map_err(map_arboard_error)
            }
        }
    }

    fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
        match &self.inner {
            SystemClipboardInner::Mock(mock) => mock.read_image(),
            SystemClipboardInner::Os(os) => {
                let image = {
                    let mut guard = draki_runtime::lock_or_recover(os);
                    guard.get_image().map_err(map_arboard_error)?
                };
                let expected = image
                    .width
                    .checked_mul(image.height)
                    .and_then(|p| p.checked_mul(4))
                    .filter(|&bytes| bytes <= MAX_CLIPBOARD_IMAGE_BYTES)
                    .ok_or(ClipboardError::ImageSizeOverflow {
                        width: image.width,
                        height: image.height,
                    })?;
                if image.bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES || image.bytes.len() != expected {
                    return Err(ClipboardError::InvalidImageBuffer {
                        width: image.width,
                        height: image.height,
                        actual_bytes: image.bytes.len(),
                        expected_bytes: expected,
                    });
                }
                ClipboardImage::new(image.width, image.height, image.bytes.into_owned())
            }
        }
    }

    fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
        image.validate()?;
        match &self.inner {
            SystemClipboardInner::Mock(mock) => mock.write_image(image),
            SystemClipboardInner::Os(os) => {
                let data = arboard::ImageData {
                    width: image.width,
                    height: image.height,
                    bytes: std::borrow::Cow::Borrowed(&image.rgba),
                };
                let mut guard = draki_runtime::lock_or_recover(os);
                guard.set_image(data).map_err(map_arboard_error)
            }
        }
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        match &self.inner {
            SystemClipboardInner::Mock(mock) => mock.clear(),
            SystemClipboardInner::Os(os) => {
                let mut guard = draki_runtime::lock_or_recover(os);
                guard.clear().map_err(map_arboard_error)
            }
        }
    }

    fn peek_text(&self) -> Result<String, ClipboardError> {
        match &self.inner {
            SystemClipboardInner::Mock(mock) => mock.peek_text(),
            SystemClipboardInner::Os(_) => self.read_text(),
        }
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
        if let SystemClipboardInner::Mock(mock) = &self.inner {
            return mock.read_text();
        }
        Err(ClipboardError::Unsupported(
            "synchronous system clipboard read is unavailable on wasm32".to_string(),
        ))
    }

    fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        validate_clipboard_text_len(text)?;
        if let SystemClipboardInner::Mock(mock) = &self.inner {
            return mock.write_text(text);
        }
        Err(ClipboardError::Unsupported(
            "synchronous system clipboard write is unavailable on wasm32".to_string(),
        ))
    }

    fn read_image(&self) -> Result<ClipboardImage, ClipboardError> {
        if let SystemClipboardInner::Mock(mock) = &self.inner {
            return mock.read_image();
        }
        Err(ClipboardError::Unsupported(
            "synchronous system clipboard image read is unavailable on wasm32".to_string(),
        ))
    }

    fn write_image(&self, image: &ClipboardImage) -> Result<(), ClipboardError> {
        image.validate()?;
        if let SystemClipboardInner::Mock(mock) = &self.inner {
            return mock.write_image(image);
        }
        Err(ClipboardError::Unsupported(
            "synchronous system clipboard image write is unavailable on wasm32".to_string(),
        ))
    }

    fn clear(&self) -> Result<(), ClipboardError> {
        if let SystemClipboardInner::Mock(mock) = &self.inner {
            return mock.clear();
        }
        Err(ClipboardError::Unsupported(
            "synchronous system clipboard clear is unavailable on wasm32".to_string(),
        ))
    }

    fn peek_text(&self) -> Result<String, ClipboardError> {
        if let SystemClipboardInner::Mock(mock) = &self.inner {
            return mock.peek_text();
        }
        self.read_text()
    }

    fn supported_targets(&self) -> &'static [TargetPlatform] {
        Self::SUPPORTED_TARGETS
    }

    fn supported_engines(&self) -> &'static [EngineKind] {
        Self::SUPPORTED_ENGINES
    }
}
