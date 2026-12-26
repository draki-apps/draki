/** @jsxRuntime automatic */
/** @jsxImportSource @draki/core */
import { Column, Row, type BoolInput, type DrakiChild } from "@draki/core";
import { GpuiGlass, GpuiSidebar } from "@draki/gpui-core";
import { cn } from "./utils.ts";

export interface GlassSidebarProps {
  side?: "left" | "right";
  collapsed?: BoolInput;
  className?: string;
  children?: DrakiChild;
}

/** Translucent frosted iOS 26 Liquid Glass sidebar panel with crisp hairline rim. */
export function GlassSidebar({
  side = "left",
  collapsed,
  className,
  children,
}: GlassSidebarProps) {
  return (
    <GpuiSidebar
      side={side}
      collapsed={collapsed}
      class={cn(
        "w-64 h-full bg-[#f6f7f8]/84 dark:bg-[#090a0b]/86 border-[#151618]/8 dark:border-white/7",
        className,
      )}
    >
      <Column class="w-full h-full">{children}</Column>
    </GpuiSidebar>
  );
}

export interface GlassToolbarProps {
  className?: string;
  children?: DrakiChild;
}

/** Frosted translucent top chrome toolbar aligned with macOS 26 / iOS 26 unified titlebars. */
export function GlassToolbar({ className, children }: GlassToolbarProps) {
  return (
    <GpuiGlass
      variant="chrome"
      class={cn(
        "w-full px-4 py-2 bg-[#f0f1f2]/82 dark:bg-[#020202]/82 border border-[#151618]/7 dark:border-white/8",
        className,
      )}
    >
      <Row class="w-full items-center gap-2">{children}</Row>
    </GpuiGlass>
  );
}

export interface GlassCapsuleProps {
  className?: string;
  children?: DrakiChild;
}

/** Floating iOS 26 Liquid Glass pill capsule for grouped toolbar controls or status telemetry. */
export function GlassCapsule({ className, children }: GlassCapsuleProps) {
  return (
    <GpuiGlass
      variant="capsule"
      class={cn(
        "px-1.5 py-1 rounded-full bg-[#fdfdfe]/78 dark:bg-[#121314]/72 border border-[#151618]/8 dark:border-white/10 shadow-md dark:shadow-none",
        className,
      )}
    >
      <Row class="items-center gap-1">{children}</Row>
    </GpuiGlass>
  );
}

export interface GlassStatusBarProps {
  className?: string;
  children?: DrakiChild;
}

/** Translucent bottom status strip for document metrics, sync state, and cursor info. */
export function GlassStatusBar({ className, children }: GlassStatusBarProps) {
  return (
    <GpuiGlass
      variant="chrome"
      class={cn(
        "w-full px-4 py-1.5 bg-[#fdfdfe]/78 dark:bg-[#121314]/72 border border-[#151618]/8 dark:border-white/10",
        className,
      )}
    >
      <Row class="w-full items-center gap-3">{children}</Row>
    </GpuiGlass>
  );
}
