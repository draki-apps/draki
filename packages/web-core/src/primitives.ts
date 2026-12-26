import {
  CSS_STYLE_IR_PROPS,
  INTERACTIVE_STYLE_PROPS,
  StaticEvalError,
  definePrimitive,
  type BaseStyleSugarProps,
  type BoolInput,
  type EventHandler,
  type IrValue,
  type NumInput,
  type PrimitiveLowerContext,
  type StrInput,
} from "@draki/core";

const COMMON_WEB_STYLE_PROPS = Array.from(CSS_STYLE_IR_PROPS);

const VALID_HTML_TAG_RE = /^[a-zA-Z][a-zA-Z0-9-]*$/;

export interface WebCommonAttrsProps extends BaseStyleSugarProps {
  /** Explicit DOM `id` attribute. */
  id?: StrInput;
  /** Testing selector lowered to `data-testid="..."`. */
  testId?: StrInput;
  /** WAI-ARIA landmark or widget `role` attribute. */
  role?: StrInput;
  /** Accessible label lowered to `aria-label="..."`. */
  ariaLabel?: StrInput;
  /** Native tooltip `title` attribute. */
  title?: StrInput;
  /** Native keyboard `tabindex` attribute. */
  tabIndex?: number;
  /** Additional arbitrary `aria-*` attributes. */
  [key: `aria-${string}`]: BoolInput | StrInput | NumInput | undefined;
}

function lowerWebCommonAttrs(
  rawProps: Record<string, unknown>,
  props: Record<string, IrValue>,
  ctx: PrimitiveLowerContext,
  consumed: Set<string>,
): void {
  if (rawProps.id !== undefined) {
    if (typeof rawProps.id === "string" && rawProps.id.trim().length === 0) {
      throw new StaticEvalError(`<${ctx.tag} id={...}> must be a non-empty string.`, {
        tag: ctx.tag,
        prop: "id",
      });
    }
    props.id = ctx.lowerValue("id", rawProps.id);
    consumed.add("id");
  }

  for (const key of ["testId", "test_id"] as const) {
    if (rawProps[key] !== undefined) {
      props.test_id = ctx.lowerValue(key, rawProps[key]);
      consumed.add(key);
    }
  }

  if (rawProps.role !== undefined) {
    if (typeof rawProps.role === "string" && rawProps.role.trim().length === 0) {
      throw new StaticEvalError(`<${ctx.tag} role={...}> must be a non-empty string.`, {
        tag: ctx.tag,
        prop: "role",
      });
    }
    props.role = ctx.lowerValue("role", rawProps.role);
    consumed.add("role");
  }

  if (rawProps.ariaLabel !== undefined) {
    props["aria-label"] = ctx.lowerValue("ariaLabel", rawProps.ariaLabel);
    consumed.add("ariaLabel");
  }

  if (rawProps.title !== undefined) {
    props.title_attr = ctx.lowerValue("title", rawProps.title);
    consumed.add("title");
  }

  if (rawProps.tabIndex !== undefined) {
    if (typeof rawProps.tabIndex !== "number" || !Number.isInteger(rawProps.tabIndex)) {
      throw new StaticEvalError(`<${ctx.tag} tabIndex={...}> must be an integer.`, {
        tag: ctx.tag,
        prop: "tabIndex",
      });
    }
    props.tab_index = { kind: "number", value: rawProps.tabIndex };
    consumed.add("tabIndex");
  }

  for (const [rawKey, value] of Object.entries(rawProps)) {
    if (value === undefined) continue;
    if (rawKey.startsWith("aria-")) {
      props[rawKey] = ctx.lowerValue(rawKey, value);
      consumed.add(rawKey);
    } else if (rawKey.startsWith("data-")) {
      props[rawKey] = ctx.lowerValue(rawKey, value);
      consumed.add(rawKey);
    }
  }
}

export interface WebHtmlProps extends WebCommonAttrsProps {
  /** Semantic HTML tag name (e.g. `"header"`, `"nav"`, `"main"`, `"section"`, `"article"`, `"footer"`). */
  tag?: string;
  onClick?: EventHandler;
  onPress?: EventHandler;
}

/** Web-specific semantic HTML element primitive (`draki_web_core::web_html`). */
export const WebHtml = definePrimitive<WebHtmlProps>({
  tag: "WebHtml",
  allowedProps: new Set([
    ...COMMON_WEB_STYLE_PROPS,
    "tag",
    "id",
    "test_id",
    "role",
    "title_attr",
    "tab_index",
    "on_press",
  ]),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowStateChild: true,
  allowWidgetChild: true,
  crossAxisProp: "align_x",
  lowerProps(rawProps, props, ctx) {
    const consumed = new Set<string>();
    lowerWebCommonAttrs(rawProps, props, ctx, consumed);

    if (rawProps.tag !== undefined) {
      if (typeof rawProps.tag !== "string" || !VALID_HTML_TAG_RE.test(rawProps.tag.trim())) {
        throw new StaticEvalError(
          `<WebHtml tag={...}> must be a valid HTML tag name (letters, digits, hyphens starting with a letter).`,
          { tag: "WebHtml", prop: "tag" },
        );
      }
      props.html_tag = { kind: "string", value: rawProps.tag.trim().toLowerCase() };
      consumed.add("tag");
    }

    if (rawProps.onClick !== undefined) {
      props.on_press = ctx.lowerEventHandler("onClick", rawProps.onClick);
      consumed.add("onClick");
    }
    if (rawProps.onPress !== undefined) {
      props.on_press = ctx.lowerEventHandler("onPress", rawProps.onPress);
      consumed.add("onPress");
    }

    return consumed;
  },
});

export interface WebCanvasProps extends WebCommonAttrsProps {
  /** Intrinsic HTML `<canvas>` pixel buffer width. */
  width?: NumInput;
  /** Intrinsic HTML `<canvas>` pixel buffer height. */
  height?: NumInput;
  onClick?: EventHandler;
  onPointerDown?: EventHandler;
  onPointerMove?: EventHandler;
  onPointerUp?: EventHandler;
  onKeyDown?: EventHandler;
}

/** Web-specific `<canvas>` element primitive (`draki_web_core::web_canvas`). */
export const WebCanvas = definePrimitive<WebCanvasProps>({
  tag: "WebCanvas",
  allowedProps: new Set([
    ...COMMON_WEB_STYLE_PROPS,
    "id",
    "test_id",
    "role",
    "title_attr",
    "tab_index",
    "canvas_width",
    "canvas_height",
    "on_press",
    "on_pointer_down",
    "on_pointer_move",
    "on_pointer_up",
    "on_key_down",
  ]),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowWidgetChild: false,
  lowerProps(rawProps, props, ctx) {
    const consumed = new Set<string>();
    lowerWebCommonAttrs(rawProps, props, ctx, consumed);

    for (const [rawKey, irKey] of [
      ["width", "canvas_width"],
      ["height", "canvas_height"],
    ] as const) {
      const val = rawProps[rawKey];
      if (val === undefined) continue;
      if (typeof val === "number") {
        if (!Number.isFinite(val) || val < 0) {
          throw new StaticEvalError(
            `<WebCanvas ${rawKey}={...}> must be a non-negative finite number.`,
            { tag: "WebCanvas", prop: rawKey },
          );
        }
        props[irKey] = { kind: "number", value: Math.round(val) };
      } else {
        props[irKey] = ctx.lowerValue(rawKey, val);
      }
      consumed.add(rawKey);
    }

    const eventMappings: Array<[string, string]> = [
      ["onClick", "on_press"],
      ["onPress", "on_press"],
      ["onPointerDown", "on_pointer_down"],
      ["onPointerMove", "on_pointer_move"],
      ["onPointerUp", "on_pointer_up"],
      ["onKeyDown", "on_key_down"],
    ];
    for (const [rawKey, irKey] of eventMappings) {
      if (rawProps[rawKey] !== undefined) {
        props[irKey] = ctx.lowerEventHandler(rawKey, rawProps[rawKey]);
        consumed.add(rawKey);
      }
    }

    return consumed;
  },
});

export interface WebAnchorProps extends WebCommonAttrsProps {
  /** Destination URL (external `https://...`, `mailto:...`, hash, or internal path). */
  href: StrInput;
  /** Optional HTML anchor target (e.g. `"_blank"`, `"_self"`). */
  target?: StrInput;
  /** Optional HTML anchor rel attribute (e.g. `"noopener noreferrer"`). */
  rel?: StrInput;
  /** Optional download filename or boolean flag. */
  download?: StrInput | boolean;
  onClick?: EventHandler;
  onPress?: EventHandler;
}

/** Web-specific `<a>` anchor primitive (`draki_web_core::web_anchor`). */
export const WebAnchor = definePrimitive<WebAnchorProps>({
  tag: "WebAnchor",
  allowedProps: new Set([
    ...COMMON_WEB_STYLE_PROPS,
    "href",
    "target",
    "rel",
    "download",
    "id",
    "test_id",
    "role",
    "title_attr",
    "tab_index",
    "on_press",
  ]),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowStateChild: true,
  allowWidgetChild: true,
  lowerProps(rawProps, props, ctx) {
    const consumed = new Set<string>();
    lowerWebCommonAttrs(rawProps, props, ctx, consumed);

    if (rawProps.href === undefined) {
      throw new StaticEvalError(`<WebAnchor> requires an "href" prop.`, {
        tag: "WebAnchor",
        prop: "href",
      });
    }
    if (typeof rawProps.href === "string" && rawProps.href.trim().length === 0) {
      throw new StaticEvalError(`<WebAnchor href={...}> must be a non-empty string.`, {
        tag: "WebAnchor",
        prop: "href",
      });
    }
    props.href = ctx.lowerValue("href", rawProps.href);
    consumed.add("href");

    if (rawProps.target !== undefined) {
      props.target = ctx.lowerValue("target", rawProps.target);
      consumed.add("target");
    }
    if (rawProps.rel !== undefined) {
      props.rel = ctx.lowerValue("rel", rawProps.rel);
      consumed.add("rel");
    }
    if (rawProps.download !== undefined) {
      props.download = ctx.lowerValue("download", rawProps.download);
      consumed.add("download");
    }
    if (rawProps.onClick !== undefined) {
      props.on_press = ctx.lowerEventHandler("onClick", rawProps.onClick);
      consumed.add("onClick");
    }
    if (rawProps.onPress !== undefined) {
      props.on_press = ctx.lowerEventHandler("onPress", rawProps.onPress);
      consumed.add("onPress");
    }

    return consumed;
  },
});

export interface WebPortalProps extends WebCommonAttrsProps {
  /** Target CSS selector where portal children mount (defaults to `"#draki-portal"`). */
  target?: StrInput;
}

/** Web-specific DOM portal primitive (`draki_web_core::web_portal`). */
export const WebPortal = definePrimitive<WebPortalProps>({
  tag: "WebPortal",
  allowedProps: new Set([
    ...COMMON_WEB_STYLE_PROPS,
    "target",
    "id",
    "test_id",
    "role",
    "title_attr",
    "tab_index",
  ]),
  interactiveStyleProps: INTERACTIVE_STYLE_PROPS,
  allowStateChild: true,
  allowWidgetChild: true,
  lowerProps(rawProps, props, ctx) {
    const consumed = new Set<string>();
    lowerWebCommonAttrs(rawProps, props, ctx, consumed);

    if (rawProps.target !== undefined) {
      if (typeof rawProps.target === "string" && rawProps.target.trim().length === 0) {
        throw new StaticEvalError(`<WebPortal target={...}> must be a non-empty CSS selector.`, {
          tag: "WebPortal",
          prop: "target",
        });
      }
      props.target = ctx.lowerValue("target", rawProps.target);
      consumed.add("target");
    }

    return consumed;
  },
});
