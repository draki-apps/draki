/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import {
  Column,
  Row,
  type BoolInput,
  type DrakiChild,
  type StrInput,
  type WindowControlRegionProps,
} from "@draki/core";
import { GpuiGlass, GpuiSidebar } from "@draki/gpui-core";
import { cn, type ExtraHtmlAttrs } from "./utils.ts";

export interface GlassSidebarProps extends ExtraHtmlAttrs {
  side?: "left" | "right";
  collapsed?: BoolInput;
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Translucent frosted iOS 26 Liquid Glass sidebar panel with crisp hairline rim. */
export function GlassSidebar({
  side = "left",
  collapsed,
  role = "navigation",
  className,
  class: klass,
  children,
  ...rest
}: GlassSidebarProps) {
  return (
    <GpuiSidebar
      {...rest}
      role={role}
      side={side}
      collapsed={collapsed}
      class={cn(
        "w-64 h-full bg-[#f6f7f8]/84 dark:bg-[#090a0b]/86 border border-[#151618]/8 dark:border-white/7",
        className,
        klass,
      )}
    >
      <Column class="w-full h-full">{children}</Column>
    </GpuiSidebar>
  );
}

export interface GlassToolbarProps extends ExtraHtmlAttrs, WindowControlRegionProps {
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Frosted translucent top chrome toolbar aligned with macOS 26 / iOS 26 unified titlebars. */
export function GlassToolbar({
  role = "toolbar",
  className,
  class: klass,
  windowControlArea,
  windowDrag,
  "data-window-drag": dataWindowDrag,
  children,
  ...rest
}: GlassToolbarProps) {
  return (
    <GpuiGlass
      {...rest}
      role={role}
      variant="chrome"
      class={cn(
        "w-full px-4 py-2 bg-[#f0f1f2]/82 dark:bg-[#020202]/82 border border-[#151618]/7 dark:border-white/8",
        className,
        klass,
      )}
    >
      <Row
        windowControlArea={windowControlArea}
        windowDrag={windowDrag}
        data-window-drag={dataWindowDrag}
        class="w-full items-center gap-2"
      >
        {children}
      </Row>
    </GpuiGlass>
  );
}

export interface GlassCapsuleProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Floating iOS 26 Liquid Glass pill capsule for grouped toolbar controls or status telemetry. */
export function GlassCapsule({
  role = "group",
  className,
  class: klass,
  children,
  ...rest
}: GlassCapsuleProps) {
  return (
    <GpuiGlass
      {...rest}
      role={role}
      variant="capsule"
      class={cn(
        "px-1.5 py-1 rounded-full bg-[#fdfdfe]/78 dark:bg-[#121314]/72 border border-[#151618]/8 dark:border-white/10 shadow-md dark:shadow-none",
        className,
        klass,
      )}
    >
      <Row class="items-center gap-1">{children}</Row>
    </GpuiGlass>
  );
}

export interface GlassStatusBarProps extends ExtraHtmlAttrs {
  role?: StrInput;
  className?: string;
  class?: string;
  children?: DrakiChild;
}

/** Translucent bottom status strip for document metrics, sync state, and cursor info. */
export function GlassStatusBar({
  role = "status",
  className,
  class: klass,
  children,
  ...rest
}: GlassStatusBarProps) {
  return (
    <GpuiGlass
      {...rest}
      role={role}
      variant="chrome"
      class={cn(
        "w-full px-4 py-1.5 bg-[#fdfdfe]/78 dark:bg-[#121314]/72 border border-[#151618]/8 dark:border-white/10",
        className,
        klass,
      )}
    >
      <Row class="w-full items-center gap-3">{children}</Row>
    </GpuiGlass>
  );
}
