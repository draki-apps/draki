/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Button,
  Container,
  Show,
  StaticEvalError,
  Text,
  batch,
  focus,
  useId,
  type BoolInput,
  type ButtonProps,
  type ContainerProps,
  type DrakiChild,
  type DrakiElement,
  type StrInput,
} from "@draki/core";
import { a11y, type AnnouncementPoliteness } from "./effects.ts";
import { a11yProps } from "./props.ts";

export type LandmarkRole =
  | "main"
  | "navigation"
  | "banner"
  | "complementary"
  | "contentinfo"
  | "region";

const VALID_LANDMARK_ROLES = new Set<string>([
  "main",
  "navigation",
  "banner",
  "complementary",
  "contentinfo",
  "region",
]);

export interface LandmarkProps {
  as: LandmarkRole;
  label?: StrInput;
  description?: StrInput;
  class?: string;
  className?: string;
  style?: ContainerProps["style"];
  children?: DrakiChild;
}

export function Landmark({
  as,
  label,
  description,
  class: classAttr,
  className,
  style,
  children,
}: LandmarkProps): DrakiElement {
  if (!VALID_LANDMARK_ROLES.has(as)) {
    throw new StaticEvalError(
      `<Landmark as="${String(as)}"> must be one of: main, navigation, banner, complementary, contentinfo, region.`,
      { tag: "Landmark", prop: "as" },
    );
  }
  const attrs = a11yProps({ role: as, label, description });
  return (
    <Container
      {...attrs}
      {...(classAttr !== undefined ? { class: classAttr } : {})}
      {...(className !== undefined ? { className } : {})}
      {...(style !== undefined ? { style } : {})}
    >
      {children}
    </Container>
  );
}

export interface FocusTrapProps {
  /** Optional static trap ID; auto-generated via `useId("focus_trap")` when omitted. */
  id?: string;
  active?: BoolInput;
  label?: StrInput;
  modal?: boolean;
  class?: string;
  className?: string;
  style?: ContainerProps["style"];
  children?: DrakiChild;
}

export function FocusTrap({
  id,
  active,
  label,
  modal,
  class: classAttr,
  className,
  style,
  children,
}: FocusTrapProps): DrakiElement {
  let cleanId: string;
  if (id === undefined) {
    cleanId = useId("focus_trap");
  } else {
    if (typeof id !== "string" || id.trim().length === 0) {
      throw new StaticEvalError(`<FocusTrap id="..."> requires a non-empty static id string.`, {
        tag: "FocusTrap",
        prop: "id",
      });
    }
    cleanId = id.trim();
  }
  const attrs = a11yProps({
    ...(modal ? { role: "dialog" as const, modal: true } : { role: "group" as const }),
    ...(label !== undefined ? { label } : {}),
  });

  const container = (
    <Container
      {...attrs}
      data-a11y-focus-trap={cleanId}
      data-a11y-trap-active={
        active === undefined ? "true" : typeof active === "boolean" ? String(active) : active
      }
      {...(classAttr !== undefined ? { class: classAttr } : {})}
      {...(className !== undefined ? { className } : {})}
      {...(style !== undefined ? { style } : {})}
    >
      {children}
    </Container>
  );

  if (active !== undefined) {
    return <Show when={active}>{container}</Show>;
  }
  return container;
}

export interface LiveRegionProps {
  politeness?: AnnouncementPoliteness;
  role?: "status" | "alert";
  label?: StrInput;
  class?: string;
  className?: string;
  style?: ContainerProps["style"];
  children?: DrakiChild;
}

export function LiveRegion({
  politeness = "polite",
  role,
  label,
  class: classAttr,
  className,
  style,
  children,
}: LiveRegionProps): DrakiElement {
  if (politeness !== "polite" && politeness !== "assertive") {
    throw new StaticEvalError(
      `<LiveRegion politeness="${String(politeness)}"> must be "polite" or "assertive".`,
      { tag: "LiveRegion", prop: "politeness" },
    );
  }
  const resolvedRole = role ?? (politeness === "assertive" ? "alert" : "status");
  const attrs = a11yProps({ role: resolvedRole, live: politeness, label });
  return (
    <Container
      {...attrs}
      data-a11y-atomic="true"
      {...(classAttr !== undefined ? { class: classAttr } : {})}
      {...(className !== undefined ? { className } : {})}
      {...(style !== undefined ? { style } : {})}
    >
      {children}
    </Container>
  );
}

export interface VisuallyHiddenProps {
  class?: string;
  className?: string;
  style?: ContainerProps["style"];
  children?: DrakiChild;
}

/**
 * Clips content to a 1x1 logical pixel container while keeping it exposed to screen readers.
 */
export function VisuallyHidden({
  class: classAttr,
  className,
  style,
  children,
}: VisuallyHiddenProps): DrakiElement {
  const mergedStyle: NonNullable<ContainerProps["style"]> = {
    width: 1,
    height: 1,
    overflow: "hidden",
    ...style,
  };
  return (
    <Container
      data-a11y-visually-hidden="true"
      style={mergedStyle}
      {...(classAttr !== undefined ? { class: classAttr } : {})}
      {...(className !== undefined ? { className } : {})}
    >
      {children}
    </Container>
  );
}

export interface SkipLinkProps {
  targetId: string;
  label?: string;
  class?: string;
  className?: string;
  style?: ButtonProps["style"];
}

export function SkipLink({
  targetId,
  label = "Skip to main content",
  class: classAttr,
  className,
  style,
}: SkipLinkProps): DrakiElement {
  if (typeof targetId !== "string" || targetId.trim().length === 0) {
    throw new StaticEvalError(`<SkipLink targetId="..."> requires a non-empty static targetId.`, {
      tag: "SkipLink",
      prop: "targetId",
    });
  }
  if (typeof label !== "string" || label.trim().length === 0) {
    throw new StaticEvalError(`<SkipLink label="..."> requires a non-empty label.`, {
      tag: "SkipLink",
      prop: "label",
    });
  }
  const cleanTarget = targetId.trim();
  const cleanLabel = label.trim();
  const attrs = a11yProps({ role: "link", label: cleanLabel });

  return (
    <Button
      {...attrs}
      data-a11y-skip-target={cleanTarget}
      onClick={batch(focus(cleanTarget), a11y.focusNode(cleanTarget))}
      {...(classAttr !== undefined ? { class: classAttr } : {})}
      {...(className !== undefined ? { className } : {})}
      {...(style !== undefined ? { style } : {})}
    >
      <Text>{cleanLabel}</Text>
    </Button>
  );
}
