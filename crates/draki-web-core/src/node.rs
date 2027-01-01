//! Declarative virtual DOM node tree and widget builders for `draki-web-core`.

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::style::{WebColor, WebLength, WebOverflow, WebSpacing, WebStyle};

/// Typed pointer payload passed to pointer callbacks on [`WebNode`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WebPointerEvent {
    pub x: f32,
    pub y: f32,
    pub button: i16,
}

/// Typed keyboard payload passed to keydown callbacks on [`WebNode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebKeyEvent {
    pub key: String,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

/// Resize callback signature receiving `(width, height)` in CSS pixels.
pub type WebResizeHandler<M> = Rc<dyn Fn((f32, f32)) -> M>;

/// Multi-message / optional resize callback signature receiving `(width, height)` in CSS pixels.
pub type WebResizeManyHandler<M> = Rc<dyn Fn((f32, f32)) -> Vec<M>>;

/// Event callback set attached to any [`WebNode`].
pub struct WebHandlers<M> {
    pub on_click: Option<M>,
    pub on_input: Option<Rc<dyn Fn(String) -> M>>,
    pub on_submit: Option<M>,
    pub on_toggle: Option<Rc<dyn Fn(bool) -> M>>,
    pub on_slide: Option<Rc<dyn Fn(f32) -> M>>,
    pub on_select: Option<Rc<dyn Fn(String) -> M>>,
    pub on_mouse_enter: Option<M>,
    pub on_mouse_leave: Option<M>,
    pub on_pointer_down: Option<Rc<dyn Fn(WebPointerEvent) -> M>>,
    pub on_pointer_move: Option<Rc<dyn Fn(WebPointerEvent) -> M>>,
    pub on_pointer_up: Option<Rc<dyn Fn(WebPointerEvent) -> M>>,
    pub on_key_down: Option<Rc<dyn Fn(WebKeyEvent) -> M>>,
    pub on_pointer_down_many: Option<Rc<dyn Fn(WebPointerEvent) -> Vec<M>>>,
    pub on_pointer_move_many: Option<Rc<dyn Fn(WebPointerEvent) -> Vec<M>>>,
    pub on_pointer_up_many: Option<Rc<dyn Fn(WebPointerEvent) -> Vec<M>>>,
    pub on_key_down_many: Option<Rc<dyn Fn(WebKeyEvent) -> Vec<M>>>,
    pub on_scroll: Option<Rc<dyn Fn(f32) -> M>>,
    pub on_resize: Option<WebResizeHandler<M>>,
    pub on_resize_many: Option<WebResizeManyHandler<M>>,
    pub on_link_click: Option<Rc<dyn Fn(String) -> M>>,
}

impl<M> Default for WebHandlers<M> {
    fn default() -> Self {
        Self {
            on_click: None,
            on_input: None,
            on_submit: None,
            on_toggle: None,
            on_slide: None,
            on_select: None,
            on_mouse_enter: None,
            on_mouse_leave: None,
            on_pointer_down: None,
            on_pointer_move: None,
            on_pointer_up: None,
            on_key_down: None,
            on_pointer_down_many: None,
            on_pointer_move_many: None,
            on_pointer_up_many: None,
            on_key_down_many: None,
            on_scroll: None,
            on_resize: None,
            on_resize_many: None,
            on_link_click: None,
        }
    }
}

impl<M: Clone> Clone for WebHandlers<M> {
    fn clone(&self) -> Self {
        Self {
            on_click: self.on_click.clone(),
            on_input: self.on_input.clone(),
            on_submit: self.on_submit.clone(),
            on_toggle: self.on_toggle.clone(),
            on_slide: self.on_slide.clone(),
            on_select: self.on_select.clone(),
            on_mouse_enter: self.on_mouse_enter.clone(),
            on_mouse_leave: self.on_mouse_leave.clone(),
            on_pointer_down: self.on_pointer_down.clone(),
            on_pointer_move: self.on_pointer_move.clone(),
            on_pointer_up: self.on_pointer_up.clone(),
            on_key_down: self.on_key_down.clone(),
            on_pointer_down_many: self.on_pointer_down_many.clone(),
            on_pointer_move_many: self.on_pointer_move_many.clone(),
            on_pointer_up_many: self.on_pointer_up_many.clone(),
            on_key_down_many: self.on_key_down_many.clone(),
            on_scroll: self.on_scroll.clone(),
            on_resize: self.on_resize.clone(),
            on_resize_many: self.on_resize_many.clone(),
            on_link_click: self.on_link_click.clone(),
        }
    }
}

impl<M: 'static> WebHandlers<M> {
    pub fn map<U: 'static>(self, f: fn(M) -> U) -> WebHandlers<U> {
        WebHandlers {
            on_click: self.on_click.map(f),
            on_input: self.on_input.map(|cb| -> Rc<dyn Fn(String) -> U> {
                Rc::new(move |s| f(cb(s)))
            }),
            on_submit: self.on_submit.map(f),
            on_toggle: self.on_toggle.map(|cb| -> Rc<dyn Fn(bool) -> U> {
                Rc::new(move |b| f(cb(b)))
            }),
            on_slide: self.on_slide.map(|cb| -> Rc<dyn Fn(f32) -> U> {
                Rc::new(move |v| f(cb(v)))
            }),
            on_select: self.on_select.map(|cb| -> Rc<dyn Fn(String) -> U> {
                Rc::new(move |s| f(cb(s)))
            }),
            on_mouse_enter: self.on_mouse_enter.map(f),
            on_mouse_leave: self.on_mouse_leave.map(f),
            on_pointer_down: self.on_pointer_down.map(|cb| -> Rc<dyn Fn(WebPointerEvent) -> U> {
                Rc::new(move |ev| f(cb(ev)))
            }),
            on_pointer_move: self.on_pointer_move.map(|cb| -> Rc<dyn Fn(WebPointerEvent) -> U> {
                Rc::new(move |ev| f(cb(ev)))
            }),
            on_pointer_up: self.on_pointer_up.map(|cb| -> Rc<dyn Fn(WebPointerEvent) -> U> {
                Rc::new(move |ev| f(cb(ev)))
            }),
            on_key_down: self.on_key_down.map(|cb| -> Rc<dyn Fn(WebKeyEvent) -> U> {
                Rc::new(move |ev| f(cb(ev)))
            }),
            on_pointer_down_many: self.on_pointer_down_many.map(
                |cb| -> Rc<dyn Fn(WebPointerEvent) -> Vec<U>> {
                    Rc::new(move |ev| cb(ev).into_iter().map(f).collect())
                },
            ),
            on_pointer_move_many: self.on_pointer_move_many.map(
                |cb| -> Rc<dyn Fn(WebPointerEvent) -> Vec<U>> {
                    Rc::new(move |ev| cb(ev).into_iter().map(f).collect())
                },
            ),
            on_pointer_up_many: self.on_pointer_up_many.map(
                |cb| -> Rc<dyn Fn(WebPointerEvent) -> Vec<U>> {
                    Rc::new(move |ev| cb(ev).into_iter().map(f).collect())
                },
            ),
            on_key_down_many: self.on_key_down_many.map(
                |cb| -> Rc<dyn Fn(WebKeyEvent) -> Vec<U>> {
                    Rc::new(move |ev| cb(ev).into_iter().map(f).collect())
                },
            ),
            on_scroll: self.on_scroll.map(|cb| -> Rc<dyn Fn(f32) -> U> {
                Rc::new(move |v| f(cb(v)))
            }),
            on_resize: self.on_resize.map(|cb| -> Rc<dyn Fn((f32, f32)) -> U> {
                Rc::new(move |size| f(cb(size)))
            }),
            on_resize_many: self.on_resize_many.map(
                |cb| -> Rc<dyn Fn((f32, f32)) -> Vec<U>> {
                    Rc::new(move |size| cb(size).into_iter().map(f).collect())
                },
            ),
            on_link_click: self.on_link_click.map(|cb| -> Rc<dyn Fn(String) -> U> {
                Rc::new(move |href| f(cb(href)))
            }),
        }
    }
}

/// Inline styled span used by [`rich_text`].
#[derive(Debug, Clone, PartialEq)]
pub struct WebTextSpan {
    pub text: String,
    pub style: WebStyle,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub color: Option<WebColor>,
    pub href: Option<String>,
    /// When set, the span renders as an `<img>` instead of styled text.
    pub image_src: Option<String>,
}

impl WebTextSpan {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: WebStyle::new(),
            bold: false,
            italic: false,
            code: false,
            underline: false,
            strikethrough: false,
            color: None,
            href: None,
            image_src: None,
        }
    }

    pub fn image_src(mut self, src: impl Into<String>) -> Self {
        self.image_src = Some(src.into());
        self
    }

    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    pub fn code(mut self) -> Self {
        self.code = true;
        self
    }

    pub fn underline(mut self) -> Self {
        self.underline = true;
        self
    }

    pub fn strikethrough(mut self) -> Self {
        self.strikethrough = true;
        self
    }

    pub fn color(mut self, color: WebColor) -> Self {
        self.color = Some(color);
        self
    }

    pub fn style(mut self, style: WebStyle) -> Self {
        self.style.merge_from(&style);
        self
    }

    pub fn href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(href.into());
        self
    }
}

/// Kind of declarative node in the Draki Web virtual DOM tree.
pub enum WebNodeKind<M> {
    Empty,
    Fragment(Vec<WebNode<M>>),
    Element {
        tag: String,
        children: Vec<WebNode<M>>,
    },
    Text(String),
    RichText(Vec<WebTextSpan>),
    RawHtml {
        tag: String,
        html: String,
    },
    Input {
        input_type: String,
        value: String,
        placeholder: String,
        disabled: bool,
    },
    TextArea {
        value: String,
        placeholder: String,
        rows: Option<u32>,
        disabled: bool,
        language: Option<String>,
    },
    Checkbox {
        checked: bool,
        label: String,
        disabled: bool,
    },
    Switch {
        checked: bool,
        label: String,
        disabled: bool,
    },
    Slider {
        min: f32,
        max: f32,
        step: f32,
        value: f32,
        disabled: bool,
    },
    Progress {
        value: f32,
        max: f32,
    },
    Select {
        options: Vec<String>,
        selected: Option<String>,
        placeholder: String,
        disabled: bool,
    },
    ComboBox {
        options: Vec<String>,
        selected: Option<String>,
        placeholder: String,
        disabled: bool,
    },
    Tooltip {
        trigger: Box<WebNode<M>>,
        content: Box<WebNode<M>>,
        position: String,
        delay_ms: u32,
    },
    Radio {
        name: String,
        value: String,
        checked: bool,
        label: String,
        disabled: bool,
    },
    Image {
        src: String,
        alt: String,
    },
    Svg {
        markup: String,
    },
    QrCode {
        payload: String,
        cell_size: Option<f32>,
        total_size: Option<f32>,
    },
    Lottie {
        program: Box<crate::lottie::WebLottieProgram>,
    },
    Canvas {
        width: Option<u32>,
        height: Option<u32>,
    },
    Portal {
        target: String,
        children: Vec<WebNode<M>>,
    },
    #[cfg(feature = "motion")]
    Motion {
        spec: Box<crate::motion::WebMotionSpec>,
        child: Box<WebNode<M>>,
    },
    #[cfg(feature = "chart")]
    Chart {
        spec: Box<draki_chart::ChartSpec>,
        width: f32,
        height: f32,
    },
}

/// Declarative Web virtual DOM node emitted by `@draki/web-core` and custom Draki web apps.
pub struct WebNode<M> {
    pub kind: WebNodeKind<M>,
    pub id: Option<String>,
    pub test_id: Option<String>,
    pub classes: Vec<String>,
    pub style: WebStyle,
    pub hover_style: Option<Box<WebStyle>>,
    pub active_style: Option<Box<WebStyle>>,
    pub focus_style: Option<Box<WebStyle>>,
    pub dark_style: Option<Box<WebStyle>>,
    pub attrs: BTreeMap<String, String>,
    pub handlers: WebHandlers<M>,
}

impl<M> WebNode<M> {
    pub fn from_kind(kind: WebNodeKind<M>) -> Self {
        Self {
            kind,
            id: None,
            test_id: None,
            classes: Vec::new(),
            style: WebStyle::default(),
            hover_style: None,
            active_style: None,
            focus_style: None,
            dark_style: None,
            attrs: BTreeMap::new(),
            handlers: WebHandlers::default(),
        }
    }

    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn test_id(mut self, test_id: impl Into<String>) -> Self {
        let value = test_id.into();
        self.attrs.insert("data-testid".to_string(), value.clone());
        self.test_id = Some(value);
        self
    }

    pub fn class(mut self, class_name: impl Into<String>) -> Self {
        for token in class_name.into().split_whitespace() {
            if !token.is_empty() {
                self.classes.push(token.to_string());
            }
        }
        self
    }

    pub fn style(mut self, style: WebStyle) -> Self {
        self.style.merge_from(&style);
        self
    }

    pub fn hover_style(mut self, style: WebStyle) -> Self {
        match &mut self.hover_style {
            Some(existing) => existing.merge_from(&style),
            None => self.hover_style = Some(Box::new(style)),
        }
        self
    }

    pub fn active_style(mut self, style: WebStyle) -> Self {
        match &mut self.active_style {
            Some(existing) => existing.merge_from(&style),
            None => self.active_style = Some(Box::new(style)),
        }
        self
    }

    pub fn focus_style(mut self, style: WebStyle) -> Self {
        match &mut self.focus_style {
            Some(existing) => existing.merge_from(&style),
            None => self.focus_style = Some(Box::new(style)),
        }
        self
    }

    pub fn dark_style(mut self, style: WebStyle) -> Self {
        match &mut self.dark_style {
            Some(existing) => existing.merge_from(&style),
            None => self.dark_style = Some(Box::new(style)),
        }
        self
    }

    pub fn font_size(mut self, px: f32) -> Self {
        self.style = self.style.font_size(px);
        self
    }

    pub fn markdown_size(self, px: f32) -> Self {
        self.font_size(px)
    }

    pub fn language(mut self, language: impl Into<String>) -> Self {
        let lang = language.into();
        let trimmed = lang.trim();
        if let WebNodeKind::TextArea { language: slot, .. } = &mut self.kind {
            *slot = (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        self
    }

    pub fn pane_axis(mut self, horizontal: bool) -> Self {
        let axis = if horizontal { "horizontal" } else { "vertical" };
        let direction = if horizontal { "column" } else { "row" };
        self.style = self.style.display("flex").flex_direction(direction);
        self.attrs.insert("data-axis".to_string(), axis.to_string());
        if let WebNodeKind::Element { children, .. } = &mut self.kind {
            for child in children.iter_mut() {
                if child
                    .attrs
                    .get("data-draki-splitter")
                    .map(String::as_str)
                    == Some("true")
                {
                    let idx = child
                        .attrs
                        .get("data-draki-splitter-index")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(0);
                    *child = build_pane_splitter(idx, horizontal);
                }
            }
        }
        self
    }

    pub fn attr(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.attrs.insert(key.into(), value.into());
        self
    }

    pub fn aria(mut self, name: impl AsRef<str>, value: impl Into<String>) -> Self {
        let raw = name.as_ref();
        let key = if raw.starts_with("aria-") || raw == "role" {
            raw.to_string()
        } else {
            format!("aria-{raw}")
        };
        self.attrs.insert(key, value.into());
        self
    }

    pub fn data(mut self, name: impl AsRef<str>, value: impl Into<String>) -> Self {
        let raw = name.as_ref();
        let key = if raw.starts_with("data-") {
            raw.to_string()
        } else {
            format!("data-{raw}")
        };
        self.attrs.insert(key, value.into());
        self
    }

    pub fn role(self, role: impl Into<String>) -> Self {
        self.attr("role", role)
    }

    pub fn title_attr(self, title: impl Into<String>) -> Self {
        self.attr("title", title)
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        match &mut self.kind {
            WebNodeKind::Input { disabled: d, .. }
            | WebNodeKind::TextArea { disabled: d, .. }
            | WebNodeKind::Checkbox { disabled: d, .. }
            | WebNodeKind::Switch { disabled: d, .. }
            | WebNodeKind::Slider { disabled: d, .. }
            | WebNodeKind::Select { disabled: d, .. }
            | WebNodeKind::ComboBox { disabled: d, .. }
            | WebNodeKind::Radio { disabled: d, .. } => {
                *d = disabled;
            }
            _ => {}
        }
        if disabled {
            self.attrs.insert("disabled".to_string(), "true".to_string());
            self.attrs
                .insert("aria-disabled".to_string(), "true".to_string());
        } else {
            self.attrs.remove("disabled");
            self.attrs.remove("aria-disabled");
        }
        self
    }

    pub fn tooltip_position(mut self, pos: impl Into<String>) -> Self {
        if let WebNodeKind::Tooltip { position, .. } = &mut self.kind {
            *position = normalize_tooltip_position(&pos.into()).to_string();
        }
        self
    }

    pub fn tooltip_delay_ms(mut self, delay_ms: u32) -> Self {
        if let WebNodeKind::Tooltip { delay_ms: d, .. } = &mut self.kind {
            *d = delay_ms;
        }
        self
    }

    pub fn on_click(mut self, msg: M) -> Self {
        self.handlers.on_click = Some(msg);
        self
    }

    pub fn on_input<F>(mut self, f: F) -> Self
    where
        F: Fn(String) -> M + 'static,
    {
        self.handlers.on_input = Some(Rc::new(f));
        self
    }

    pub fn on_submit(mut self, msg: M) -> Self {
        self.handlers.on_submit = Some(msg);
        self
    }

    pub fn on_toggle<F>(mut self, f: F) -> Self
    where
        F: Fn(bool) -> M + 'static,
    {
        self.handlers.on_toggle = Some(Rc::new(f));
        self
    }

    pub fn on_slide<F>(mut self, f: F) -> Self
    where
        F: Fn(f32) -> M + 'static,
    {
        self.handlers.on_slide = Some(Rc::new(f));
        self
    }

    pub fn on_select<F>(mut self, f: F) -> Self
    where
        F: Fn(String) -> M + 'static,
    {
        self.handlers.on_select = Some(Rc::new(f));
        self
    }

    pub fn on_mouse_enter(mut self, msg: M) -> Self {
        self.handlers.on_mouse_enter = Some(msg);
        self
    }

    pub fn on_mouse_leave(mut self, msg: M) -> Self {
        self.handlers.on_mouse_leave = Some(msg);
        self
    }

    pub fn on_pointer_down<F>(mut self, f: F) -> Self
    where
        F: Fn(WebPointerEvent) -> M + 'static,
    {
        self.handlers.on_pointer_down = Some(Rc::new(f));
        self
    }

    pub fn on_pointer_move<F>(mut self, f: F) -> Self
    where
        F: Fn(WebPointerEvent) -> M + 'static,
    {
        self.handlers.on_pointer_move = Some(Rc::new(f));
        self
    }

    pub fn on_pointer_up<F>(mut self, f: F) -> Self
    where
        F: Fn(WebPointerEvent) -> M + 'static,
    {
        self.handlers.on_pointer_up = Some(Rc::new(f));
        self
    }

    pub fn on_key_down<F>(mut self, f: F) -> Self
    where
        F: Fn(WebKeyEvent) -> M + 'static,
    {
        self.handlers.on_key_down = Some(Rc::new(f));
        self
    }

    pub fn on_pointer_down_many<F>(mut self, f: F) -> Self
    where
        F: Fn(WebPointerEvent) -> Vec<M> + 'static,
    {
        self.handlers.on_pointer_down_many = Some(Rc::new(f));
        self
    }

    pub fn on_pointer_move_many<F>(mut self, f: F) -> Self
    where
        F: Fn(WebPointerEvent) -> Vec<M> + 'static,
    {
        self.handlers.on_pointer_move_many = Some(Rc::new(f));
        self
    }

    pub fn on_pointer_up_many<F>(mut self, f: F) -> Self
    where
        F: Fn(WebPointerEvent) -> Vec<M> + 'static,
    {
        self.handlers.on_pointer_up_many = Some(Rc::new(f));
        self
    }

    pub fn on_key_down_many<F>(mut self, f: F) -> Self
    where
        F: Fn(WebKeyEvent) -> Vec<M> + 'static,
    {
        self.handlers.on_key_down_many = Some(Rc::new(f));
        self
    }

    pub fn on_scroll<F>(mut self, f: F) -> Self
    where
        F: Fn(f32) -> M + 'static,
    {
        self.handlers.on_scroll = Some(Rc::new(f));
        self
    }

    pub fn on_resize(mut self, f: impl Fn(f32, f32) -> M + 'static) -> Self {
        self.handlers.on_resize = Some(Rc::new(move |(w, h)| f(w, h)));
        self
    }

    /// Attaches a filtered resize handler that only dispatches a message when `f` returns `Some`.
    pub fn on_resize_opt(mut self, f: impl Fn(f32, f32) -> Option<M> + 'static) -> Self {
        self.handlers.on_resize_many = Some(Rc::new(move |(w, h)| f(w, h).into_iter().collect()));
        self
    }

    /// Convenience resize handler reporting only the primary axis (`width` when `horizontal`, else `height`).
    pub fn on_resize_axis(self, horizontal: bool, f: impl Fn(f32) -> M + 'static) -> Self {
        self.on_resize(move |w, h| f(if horizontal { w } else { h }))
    }

    /// Attaches a border-box `ResizeObserver` on a virtualized item wrapper, tagging
    /// `data-virtual-item-index` and reporting the item's main-axis extent.
    pub fn on_item_resize(
        self,
        index: usize,
        horizontal: bool,
        f: impl Fn(f32) -> M + 'static,
    ) -> Self {
        self.data("virtual-item-index", index.to_string())
            .data("resize-box", "border-box")
            .on_resize(move |w, h| f(if horizontal { w } else { h }))
    }

    /// Attaches a delegated link-click handler (`<a href="...">` inside containers such as [`markdown`]).
    pub fn on_link_click<F>(mut self, f: F) -> Self
    where
        F: Fn(String) -> M + 'static,
    {
        self.handlers.on_link_click = Some(Rc::new(f));
        self
    }

    /// Maps every message emitted by this node and its descendants using `f`.
    pub fn map<U: 'static>(self, f: fn(M) -> U) -> WebNode<U>
    where
        M: 'static,
    {
        let kind = match self.kind {
            WebNodeKind::Empty => WebNodeKind::Empty,
            WebNodeKind::Fragment(children) => {
                WebNodeKind::Fragment(children.into_iter().map(|c| c.map(f)).collect())
            }
            WebNodeKind::Element { tag, children } => WebNodeKind::Element {
                tag,
                children: children.into_iter().map(|c| c.map(f)).collect(),
            },
            WebNodeKind::Text(s) => WebNodeKind::Text(s),
            WebNodeKind::RichText(spans) => WebNodeKind::RichText(spans),
            WebNodeKind::RawHtml { tag, html } => WebNodeKind::RawHtml { tag, html },
            WebNodeKind::Input {
                input_type,
                value,
                placeholder,
                disabled,
            } => WebNodeKind::Input {
                input_type,
                value,
                placeholder,
                disabled,
            },
            WebNodeKind::TextArea {
                value,
                placeholder,
                rows,
                disabled,
                language,
            } => WebNodeKind::TextArea {
                value,
                placeholder,
                rows,
                disabled,
                language,
            },
            WebNodeKind::Checkbox {
                checked,
                label,
                disabled,
            } => WebNodeKind::Checkbox {
                checked,
                label,
                disabled,
            },
            WebNodeKind::Switch {
                checked,
                label,
                disabled,
            } => WebNodeKind::Switch {
                checked,
                label,
                disabled,
            },
            WebNodeKind::Slider {
                min,
                max,
                step,
                value,
                disabled,
            } => WebNodeKind::Slider {
                min,
                max,
                step,
                value,
                disabled,
            },
            WebNodeKind::Progress { value, max } => WebNodeKind::Progress { value, max },
            WebNodeKind::Select {
                options,
                selected,
                placeholder,
                disabled,
            } => WebNodeKind::Select {
                options,
                selected,
                placeholder,
                disabled,
            },
            WebNodeKind::ComboBox {
                options,
                selected,
                placeholder,
                disabled,
            } => WebNodeKind::ComboBox {
                options,
                selected,
                placeholder,
                disabled,
            },
            WebNodeKind::Tooltip {
                trigger,
                content,
                position,
                delay_ms,
            } => WebNodeKind::Tooltip {
                trigger: Box::new(trigger.map(f)),
                content: Box::new(content.map(f)),
                position,
                delay_ms,
            },
            WebNodeKind::Radio {
                name,
                value,
                checked,
                label,
                disabled,
            } => WebNodeKind::Radio {
                name,
                value,
                checked,
                label,
                disabled,
            },
            WebNodeKind::Image { src, alt } => WebNodeKind::Image { src, alt },
            WebNodeKind::Svg { markup } => WebNodeKind::Svg { markup },
            WebNodeKind::QrCode {
                payload,
                cell_size,
                total_size,
            } => WebNodeKind::QrCode {
                payload,
                cell_size,
                total_size,
            },
            WebNodeKind::Lottie { program } => WebNodeKind::Lottie { program },
            WebNodeKind::Canvas { width, height } => WebNodeKind::Canvas { width, height },
            WebNodeKind::Portal { target, children } => WebNodeKind::Portal {
                target,
                children: children.into_iter().map(|c| c.map(f)).collect(),
            },
            #[cfg(feature = "motion")]
            WebNodeKind::Motion { spec, child } => WebNodeKind::Motion {
                spec,
                child: Box::new(child.map(f)),
            },
            #[cfg(feature = "chart")]
            WebNodeKind::Chart {
                spec,
                width,
                height,
            } => WebNodeKind::Chart {
                spec,
                width,
                height,
            },
        };

        WebNode {
            kind,
            id: self.id,
            test_id: self.test_id,
            classes: self.classes,
            style: self.style,
            hover_style: self.hover_style,
            active_style: self.active_style,
            focus_style: self.focus_style,
            dark_style: self.dark_style,
            attrs: self.attrs,
            handlers: self.handlers.map(f),
        }
    }
}

pub fn empty<M>() -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Empty)
}

pub fn fragment<M>(children: Vec<WebNode<M>>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Fragment(children))
}

pub fn container<M>(child: WebNode<M>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Element {
        tag: "div".to_string(),
        children: vec![child],
    })
    .style(WebStyle::new().display("flex").flex_direction("column"))
}

pub fn column<M>(children: Vec<WebNode<M>>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Element {
        tag: "div".to_string(),
        children,
    })
    .style(WebStyle::new().display("flex").flex_direction("column"))
}

pub fn row<M>(children: Vec<WebNode<M>>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Element {
        tag: "div".to_string(),
        children,
    })
    .style(WebStyle::new().display("flex").flex_direction("row"))
}

pub fn stack<M>(children: Vec<WebNode<M>>) -> WebNode<M> {
    let wrapped = children
        .into_iter()
        .enumerate()
        .map(|(idx, child)| {
            if idx == 0 {
                child
            } else {
                child.style(
                    WebStyle::new()
                        .position("absolute")
                        .custom_prop("inset", "0"),
                )
            }
        })
        .collect();
    WebNode::from_kind(WebNodeKind::Element {
        tag: "div".to_string(),
        children: wrapped,
    })
    .style(WebStyle::new().position("relative"))
}

pub fn grid<M>(columns: u16, children: Vec<WebNode<M>>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Element {
        tag: "div".to_string(),
        children,
    })
    .style(WebStyle::new().display("grid").grid_cols(columns))
}

pub fn scroll_area<M>(child: WebNode<M>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Element {
        tag: "div".to_string(),
        children: vec![child],
    })
    .style(WebStyle::new().overflow(WebOverflow::Auto))
}

pub fn divider<M>() -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Element {
        tag: "hr".to_string(),
        children: Vec::new(),
    })
    .style(
        WebStyle::new()
            .width(WebLength::Fill)
            .height(WebLength::Px(1.0))
            .bg(WebColor::rgba(148, 163, 184, 0.25))
            .custom_prop("border", "none"),
    )
}

pub fn spacer<M>() -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Element {
        tag: "div".to_string(),
        children: Vec::new(),
    })
    .style(WebStyle::new().flex_grow(1.0))
}

pub fn text<M>(content: impl Into<String>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Text(content.into()))
}

pub fn rich_text<M>(spans: Vec<WebTextSpan>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::RichText(spans))
}

pub fn button<M>(child: WebNode<M>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Element {
        tag: "button".to_string(),
        children: vec![child],
    })
    .attr("type", "button")
    .style(
        WebStyle::new()
            .display("inline-flex")
            .align_items(crate::style::WebAlign::Center)
            .justify_content(crate::style::WebJustify::Center)
            .cursor("pointer"),
    )
}

pub fn link<M>(href: impl Into<String>, child: WebNode<M>) -> WebNode<M> {
    let raw = href.into();
    let safe_href = crate::render::sanitize_url(&raw, false).unwrap_or_else(|| "#".to_string());
    WebNode::from_kind(WebNodeKind::Element {
        tag: "a".to_string(),
        children: vec![child],
    })
    .attr("href", safe_href)
    .style(WebStyle::new().cursor("pointer"))
}

pub fn input<M>(value: impl Into<String>, placeholder: impl Into<String>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Input {
        input_type: "text".to_string(),
        value: value.into(),
        placeholder: placeholder.into(),
        disabled: false,
    })
}

pub fn password_input<M>(value: impl Into<String>, placeholder: impl Into<String>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Input {
        input_type: "password".to_string(),
        value: value.into(),
        placeholder: placeholder.into(),
        disabled: false,
    })
}

pub fn text_editor<M>(value: impl Into<String>, placeholder: impl Into<String>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::TextArea {
        value: value.into(),
        placeholder: placeholder.into(),
        rows: Some(6),
        disabled: false,
        language: None,
    })
}

pub fn text_editor_with_language<M>(
    value: impl Into<String>,
    placeholder: impl Into<String>,
    language: impl Into<String>,
) -> WebNode<M> {
    text_editor(value, placeholder).language(language)
}

pub fn checkbox<M>(checked: bool, label: impl Into<String>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Checkbox {
        checked,
        label: label.into(),
        disabled: false,
    })
}

pub fn switch<M>(checked: bool, label: impl Into<String>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Switch {
        checked,
        label: label.into(),
        disabled: false,
    })
}

pub fn slider<M>(min: f32, max: f32, step: f32, value: f32) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Slider {
        min,
        max,
        step: if step > 0.0 { step } else { 1.0 },
        value,
        disabled: false,
    })
}

pub fn progress<M>(value: f32, max: f32) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Progress {
        value,
        max: if max > 0.0 { max } else { 100.0 },
    })
}

pub fn select<M>(options: Vec<String>, selected: Option<String>, placeholder: impl Into<String>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Select {
        options,
        selected,
        placeholder: placeholder.into(),
        disabled: false,
    })
}

pub fn radio<M>(
    name: impl Into<String>,
    value: impl Into<String>,
    checked: bool,
    label: impl Into<String>,
) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Radio {
        name: name.into(),
        value: value.into(),
        checked,
        label: label.into(),
        disabled: false,
    })
}

pub fn combo_box<M>(
    options: Vec<String>,
    selected: Option<String>,
    placeholder: impl Into<String>,
) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::ComboBox {
        options,
        selected,
        placeholder: placeholder.into(),
        disabled: false,
    })
    .data("widget", "combobox")
}

pub fn table<M>(headers: Vec<String>, rows: Vec<Vec<WebNode<M>>>) -> WebNode<M> {
    let head_cells = headers
        .into_iter()
        .map(|h| {
            web_html("th", vec![text(h)]).style(
                WebStyle::new()
                    .padding(WebSpacing::xy(10.0, 8.0))
                    .font_weight(600),
            )
        })
        .collect();
    let thead = web_html("thead", vec![web_html("tr", head_cells)]);
    let body_rows = rows
        .into_iter()
        .map(|cells| {
            let tds = cells
                .into_iter()
                .map(|cell| {
                    web_html("td", vec![cell])
                        .style(WebStyle::new().padding(WebSpacing::xy(10.0, 8.0)))
                })
                .collect();
            web_html("tr", tds)
        })
        .collect();
    let tbody = web_html("tbody", body_rows);
    web_html("table", vec![thead, tbody]).style(
        WebStyle::new()
            .width(WebLength::Fill)
            .custom_prop("border-collapse", "collapse"),
    )
}

pub fn tooltip<M>(child: WebNode<M>, tip: impl Into<String>) -> WebNode<M> {
    container(child).title_attr(tip).data("widget", "tooltip")
}

/// Builds a rich hover/focus popover tooltip wrapping `trigger` with an arbitrary `content` node.
pub fn tooltip_node<M>(trigger: WebNode<M>, content: WebNode<M>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Tooltip {
        trigger: Box::new(trigger),
        content: Box::new(content),
        position: "top".to_string(),
        delay_ms: 0,
    })
    .data("widget", "tooltip")
}

pub(crate) fn normalize_tooltip_position(pos: &str) -> &'static str {
    match pos.trim().to_ascii_lowercase().as_str() {
        "top" => "top",
        "bottom" => "bottom",
        "left" => "left",
        "right" => "right",
        "follow" => "follow",
        _ => "top",
    }
}

pub fn markdown<M: Clone + 'static>(source: impl AsRef<str>) -> WebNode<M> {
    crate::markdown::parse_markdown(source.as_ref())
}

pub fn markdown_with_size<M: Clone + 'static>(source: impl AsRef<str>, size: f32) -> WebNode<M> {
    markdown(source).font_size(size)
}

pub fn mouse_area<M>(child: WebNode<M>) -> WebNode<M> {
    container(child).data("widget", "mouse-area")
}

/// Builds a resizable split-pane grid with vertical splitters (side-by-side panes).
pub fn pane_grid<M>(children: Vec<WebNode<M>>) -> WebNode<M> {
    pane_grid_axis(children, false)
}

/// Builds a resizable split-pane grid along the requested axis:
/// - `horizontal == false` (`data-axis="vertical"`): vertical splitter bars dividing left/right panes (`flex-direction: row`).
/// - `horizontal == true` (`data-axis="horizontal"`): horizontal splitter bars dividing top/bottom panes (`flex-direction: column`).
pub fn pane_grid_axis<M>(children: Vec<WebNode<M>>, horizontal: bool) -> WebNode<M> {
    let pane_count = children.len();
    let initial_ratio = if pane_count > 0 {
        format!("{:.4}", 1.0 / pane_count as f64)
    } else {
        "1.0000".to_string()
    };

    let mut nodes = Vec::with_capacity(pane_count.saturating_mul(2));
    for (idx, child) in children.into_iter().enumerate() {
        if idx > 0 {
            nodes.push(build_pane_splitter(idx - 1, horizontal));
        }
        let pane_wrapper = WebNode::from_kind(WebNodeKind::Element {
            tag: "div".to_string(),
            children: vec![child],
        })
        .data("draki-pane", "true")
        .data("pane-index", idx.to_string())
        .data("pane-ratio", initial_ratio.clone())
        .data("key", format!("pane-{idx}"))
        .style(
            WebStyle::new()
                .display("flex")
                .flex_direction("column")
                .custom_prop("flex", "1 1 0%")
                .min_width(WebLength::Px(0.0))
                .min_height(WebLength::Px(0.0))
                .overflow(WebOverflow::Auto),
        );
        nodes.push(pane_wrapper);
    }

    let axis = if horizontal { "horizontal" } else { "vertical" };
    let direction = if horizontal { "column" } else { "row" };

    WebNode::from_kind(WebNodeKind::Element {
        tag: "div".to_string(),
        children: nodes,
    })
    .data("widget", "pane-grid")
    .data("axis", axis)
    .style(
        WebStyle::new()
            .display("flex")
            .flex_direction(direction)
            .width(WebLength::Fill)
            .height(WebLength::Fill)
            .min_width(WebLength::Px(0.0))
            .min_height(WebLength::Px(0.0)),
    )
}

fn build_pane_splitter<M>(index: usize, horizontal: bool) -> WebNode<M> {
    let (orientation, cursor) = if horizontal {
        ("horizontal", "row-resize")
    } else {
        ("vertical", "col-resize")
    };
    let mut style = WebStyle::new()
        .cursor(cursor)
        .bg(WebColor::rgba(148, 163, 184, 0.35))
        .custom_prop("flex", "0 0 6px")
        .custom_prop("align-self", "stretch")
        .custom_prop("touch-action", "none")
        .custom_prop("user-select", "none");
    style = if horizontal {
        style.height(WebLength::Px(6.0))
    } else {
        style.width(WebLength::Px(6.0))
    };

    WebNode::from_kind(WebNodeKind::Element {
        tag: "div".to_string(),
        children: Vec::new(),
    })
    .data("draki-splitter", "true")
    .data("draki-splitter-index", index.to_string())
    .data("axis", orientation)
    .data("key", format!("splitter-{index}"))
    .role("separator")
    .aria("orientation", orientation)
    .attr("tabindex", "0")
    .style(style)
    .hover_style(WebStyle::new().bg(WebColor::rgba(96, 165, 250, 0.7)))
}

/// Computes clamped adjacent pane ratios and flex percentages for a live `<PaneGrid>` splitter drag.
///
/// Returns `Some((prev_ratio, next_ratio, prev_pct, next_pct))` where `prev_ratio` and `next_ratio`
/// are clamped within `[0.1, 0.9]` and sum to `1.0`, and `prev_pct` / `next_pct` scale those
/// ratios into the pair's share of `parent_px` so splitters never cause container overflow.
pub fn compute_pane_resize_ratios(
    prev_px: f64,
    next_px: f64,
    delta_px: f64,
    parent_px: f64,
) -> Option<(f64, f64, f64, f64)> {
    if !prev_px.is_finite()
        || !next_px.is_finite()
        || !delta_px.is_finite()
        || !parent_px.is_finite()
        || parent_px <= 0.0
    {
        return None;
    }
    let pair_total = prev_px + next_px;
    if pair_total <= 0.0 {
        return None;
    }
    let raw_prev_ratio = (prev_px + delta_px) / pair_total;
    let prev_ratio = raw_prev_ratio.clamp(0.1, 0.9);
    let next_ratio = 1.0 - prev_ratio;
    let pair_pct = ((pair_total / parent_px) * 100.0).clamp(0.0, 100.0);
    Some((
        prev_ratio,
        next_ratio,
        prev_ratio * pair_pct,
        next_ratio * pair_pct,
    ))
}

/// Returns `true` when `(width, height)` is valid and differs from `prev` by at least `0.5px`
/// along either axis, preventing subpixel `ResizeObserver` oscillation loops.
pub fn resize_dims_changed(prev: Option<(f32, f32)>, width: f32, height: f32) -> bool {
    if !width.is_finite() || !height.is_finite() || width < 0.0 || height < 0.0 {
        return false;
    }
    match prev {
        None => true,
        Some((pw, ph)) => (width - pw).abs() >= 0.5 || (height - ph).abs() >= 0.5,
    }
}

pub fn opaque<M>(child: WebNode<M>) -> WebNode<M> {
    container(child).data("widget", "opaque")
}

pub fn image<M>(src: impl Into<String>, alt: impl Into<String>) -> WebNode<M> {
    let raw = src.into();
    let safe_src = crate::render::sanitize_url(&raw, true).unwrap_or_default();
    WebNode::from_kind(WebNodeKind::Image {
        src: safe_src,
        alt: alt.into(),
    })
}

pub fn svg<M>(markup: impl Into<String>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Svg {
        markup: markup.into(),
    })
}

pub fn qr_code<M>(data: impl Into<String>) -> WebNode<M> {
    qr_code_with_size(data, None, None)
}

pub fn qr_code_with_size<M>(
    data: impl Into<String>,
    cell_size: Option<f32>,
    total_size: Option<f32>,
) -> WebNode<M> {
    let payload = data.into();
    WebNode::from_kind(WebNodeKind::QrCode {
        payload: payload.clone(),
        cell_size,
        total_size,
    })
    .data("widget", "qrcode")
    .data("qr-value", payload)
    .role("img")
    .aria("label", "QR code")
}

pub fn lottie<M>(program: crate::lottie::WebLottieProgram) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Lottie {
        program: Box::new(program),
    })
    .data("widget", "lottie")
    .role("img")
}

#[cfg(feature = "motion")]
pub fn motion<M>(spec: crate::motion::WebMotionSpec, child: WebNode<M>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Motion {
        spec: Box::new(spec),
        child: Box::new(child),
    })
}

#[cfg(feature = "chart")]
pub fn chart<M>(spec: draki_chart::ChartSpec, width: f32, height: f32) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Chart {
        spec: Box::new(spec),
        width,
        height,
    })
}

/// Web-specific semantic HTML element node (e.g. `header`, `nav`, `main`, `section`, `article`, `footer`).
pub fn web_html<M>(tag: impl Into<String>, children: Vec<WebNode<M>>) -> WebNode<M> {
    let raw = tag.into();
    let safe_tag = crate::sanitize::sanitize_html_tag(&raw);
    WebNode::from_kind(WebNodeKind::Element {
        tag: safe_tag,
        children,
    })
}

/// Web-specific `<canvas>` node.
pub fn web_canvas<M>(width: Option<u32>, height: Option<u32>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Canvas { width, height })
}

/// Web-specific `<a>` anchor node with optional target/rel attributes.
pub fn web_anchor<M>(href: impl Into<String>, children: Vec<WebNode<M>>) -> WebNode<M> {
    let raw = href.into();
    let safe_href = crate::render::sanitize_url(&raw, false).unwrap_or_else(|| "#".to_string());
    WebNode::from_kind(WebNodeKind::Element {
        tag: "a".to_string(),
        children,
    })
    .attr("href", safe_href)
}

/// Web-specific portal node targeting an external DOM selector (e.g. `#modal-root`).
pub fn web_portal<M>(target: impl Into<String>, children: Vec<WebNode<M>>) -> WebNode<M> {
    WebNode::from_kind(WebNodeKind::Portal {
        target: target.into(),
        children,
    })
}
