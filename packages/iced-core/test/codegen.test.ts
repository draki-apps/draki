import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { describe, test } from "node:test";
import {
  Button,
  Column,
  Container,
  Input,
  StaticEvalError,
  Text,
  TextEditor,
  batch,
  localLottie,
  navigate,
  runWithEvalContext,
  useRoute,
  useShortcut,
  useShortcuts,
  useTextEditor,
  useTheme,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type IrDocument,
  type RustContractSpec,
} from "@draki/core";
import { jsx } from "@draki/core/jsx-runtime";
import { emitContractRustModule } from "../src/contract_emit.ts";
import { formatRustCode, generateAppRouterRs, iced } from "../src/index.ts";

function assertValidRustSyntax(code: string): void {
  const res = spawnSync("rustfmt", ["--edition", "2024"], {
    input: code,
    encoding: "utf8",
  });
  if (res.error && (res.error as NodeJS.ErrnoException).code === "ENOENT") {
    return;
  }
  assert.equal(
    res.status,
    0,
    `Generated Rust failed rustfmt syntax check:\n${res.stderr}`,
  );
}

function emitSinglePageApp(
  doc: IrDocument,
  contractOrNames?: RustContractSpec | { structName: string; messageName: string },
): string {
  const effectiveContract: RustContractSpec | undefined =
    contractOrNames && "methods" in contractOrNames
      ? contractOrNames
      : !doc.local_states || doc.local_states.length === 0
        ? {
            rsPath: "app/page.rs",
            genTsPath: "app/.draki/page.gen.ts",
            structName: contractOrNames?.structName ?? "State",
            messageName: contractOrNames?.messageName ?? "Message",
            enums: [],
            fields: [],
            methods: [{ name: "noop", kind: "action", params: [] }],
          }
        : undefined;
  const tree: AppIrTree = {
    appDir: "/tmp/app",
    layouts: [],
    parallelSlots: [],
    pages: [
      {
        segments: [],
        tsxPath: doc.source,
        variantName: "Home",
        moduleName: "page_home",
        appMsgVariant: "PageHome",
        viewFnName: "view_page_home",
        params: [],
        layoutIndices: [],
        ...(effectiveContract ? { contract: effectiveContract } : {}),
        ir: doc,
      },
    ],
  };
  return formatRustCode(generateAppRouterRs(tree, "/tmp/out"));
}

describe("@draki/iced-core codegen", () => {
  test("emits Section 5.3 native iced Rust view with disabled & clip", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/profile/page.tsx",
      root: {
        tag: "Container",
        props: {
          padding: { kind: "padding", top: 24, right: 24, bottom: 24, left: 24 },
          width: { kind: "length", mode: "fill" },
          radius: { kind: "number", value: 6 },
          border_width: { kind: "number", value: 1 },
          bg: { kind: "color", r: 23, g: 23, b: 23 },
          border_color: { kind: "color", r: 38, g: 38, b: 38 },
          clip: { kind: "boolean", value: true },
        },
        children: [
          {
            kind: "node",
            node: {
              tag: "Column",
              props: { spacing: { kind: "number", value: 12 } },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Text",
                    props: {
                      size: { kind: "number", value: 20 },
                      weight: { kind: "string", value: "bold" },
                    },
                    children: [{ kind: "state", path: ["username"] }],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Show",
                    props: { when: { kind: "state", path: ["isEditing"] } },
                    children: [
                      {
                        kind: "node",
                        node: {
                          tag: "Button",
                          props: {
                            on_press: {
                              kind: "contract_action",
                              variant: "Save",
                            },
                            disabled: { kind: "state", path: ["isBusy"] },
                          },
                          children: [{ kind: "text", value: "保存修改" }],
                        },
                      },
                    ],
                  },
                },
              ],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc, { structName: "ProfileState", messageName: "ProfileMsg" });
    assert.match(code, /fn view_page_home<'a>\(\s*state: &'a page_home::ProfileState/);
    assert.match(code, /iced::widget::text\(&state\.username\)/);
    assert.match(code, /\.size\(20\)/);
    assert.match(code, /iced::font::Weight::Bold/);
    assert.match(code, /\.extend\(/);
    assert.match(code, /if state\.is_editing/);
    assert.match(
      code,
      /\.on_press_maybe\(\s*\(!state\.is_busy\)\s*\.then_some\(\s*RouteEvent::Local\(\s*page_home_msg::ProfileMsg::Save,?\s*\),?\s*\),?\s*\)/,
    );
    assert.match(code, /\.clip\(true\)/);
    assert.match(code, /iced::Color::from_rgb8\(23, 23, 23\)/);
  });

  test("emits iced button::Status match for hover, pressed, and disabled pseudo-classes", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Button",
        props: {
          on_press: { kind: "contract_action", variant: "Submit" },
          bg: { kind: "color", r: 37, g: 99, b: 235 },
          color: { kind: "color", r: 255, g: 255, b: 255 },
          radius: { kind: "number", value: 6 },
        },
        states: {
          hovered: {
            bg: { kind: "color", r: 59, g: 130, b: 246 },
            border_color: { kind: "color", r: 147, g: 197, b: 253 },
          },
          pressed: {
            bg: { kind: "color", r: 29, g: 78, b: 216 },
          },
          disabled: {
            bg: { kind: "color", r: 64, g: 64, b: 64 },
          },
        },
        children: [{ kind: "text", value: "Submit" }],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /match status/);
    assert.match(code, /iced::widget::button::Status::Hovered/);
    assert.match(code, /iced::widget::button::Status::Pressed/);
    assert.match(code, /iced::widget::button::Status::Disabled/);
    assert.match(code, /\.\.base\.border/);
    assert.match(code, /\.\.base/);
  });

  test("emits theme.extended_palette().is_dark branches for dark: and dark:hover: overrides", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Container",
        props: {
          bg: { kind: "color", r: 255, g: 255, b: 255 },
        },
        dark: {
          props: {
            bg: { kind: "color", r: 23, g: 23, b: 23 },
          },
        },
        children: [
          {
            kind: "node",
            node: {
              tag: "Text",
              props: { color: { kind: "color", r: 23, g: 23, b: 23 } },
              dark: {
                props: { color: { kind: "color", r: 255, g: 255, b: 255 } },
              },
              children: [{ kind: "text", value: "Hello" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: { kind: "contract_action", variant: "Submit" },
                bg: { kind: "color", r: 245, g: 245, b: 245 },
              },
              states: {
                hovered: { bg: { kind: "color", r: 229, g: 229, b: 229 } },
              },
              dark: {
                props: { bg: { kind: "color", r: 38, g: 38, b: 38 } },
                states: {
                  hovered: { bg: { kind: "color", r: 64, g: 64, b: 64 } },
                },
              },
              children: [{ kind: "text", value: "Click" }],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /theme\.extended_palette\(\)\.is_dark/);
    assert.match(code, /iced::widget::text::Style/);
    assert.match(code, /iced::widget::button::Status::Hovered/);
    assert.match(code, /if is_dark/);
  });

  test("emits deduplicated Svg constants, animate-spin/pulse/bounce, and transition-colors interpolation", () => {
    const svgXml =
      '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10" /></svg>';
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Container",
        props: {
          bg: { kind: "color", r: 255, g: 255, b: 255 },
          transition: { kind: "string", value: "colors" },
          duration: { kind: "number", value: 200 },
        },
        dark: {
          props: {
            bg: { kind: "color", r: 23, g: 23, b: 23 },
          },
        },
        children: [
          {
            kind: "node",
            node: {
              tag: "Svg",
              props: {
                content: { kind: "string", value: svgXml },
                width: { kind: "length", mode: "fixed", value: 16 },
                height: { kind: "length", mode: "fixed", value: 16 },
                animate: { kind: "string", value: "spin" },
              },
              children: [],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Text",
              props: {
                animate: { kind: "string", value: "bounce" },
              },
              children: [{ kind: "text", value: "Bounce" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Text",
              props: {
                color: { kind: "color", r: 16, g: 185, b: 129 },
                animate: { kind: "string", value: "pulse" },
              },
              children: [{ kind: "text", value: "Pulse" }],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /const SVG_ICON_0: &\[u8\]/);
    assert.match(code, /iced::widget::svg::Handle::from_memory\(SVG_ICON_0\)/);
    assert.match(code, /anim\.spin_radians\(\)/);
    assert.match(code, /anim\.bounce_offset\(\)/);
    assert.match(code, /anim\.pulse\(\)/);
    assert.match(code, /draki_lerp_color/);
  });

  test("emits iced::font::Family::Name with weight and italic style", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Text",
        props: {
          font_family: { kind: "string", value: "JetBrains Mono" },
          weight: { kind: "string", value: "bold" },
          font_style: { kind: "string", value: "italic" },
        },
        children: [{ kind: "text", value: "code" }],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /iced::font::Family::Name\("JetBrains Mono"\)/);
    assert.match(code, /iced::font::Weight::Bold/);
    assert.match(code, /iced::font::Style::Italic/);
  });

  test("emits DrakiMotion widget and deduplicated MOTION_CURVE_0 LUT for <Motion>", () => {
    const linearCurve = Array.from({ length: 65 }, (_, i) => i / 64);
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Motion",
              props: {
                motion: {
                  kind: "motion",
                  initial: { x: 0, y: 16, scale: 0.96 },
                  animate: { x: 0, y: 0, scale: 1 },
                  while_hover: { x: 0, y: -2, scale: 1.03 },
                  while_tap: { x: 0, y: 0, scale: 0.97 },
                  duration: 0.45,
                  delay: 0,
                  repeat: 0,
                  repeat_type: "loop",
                  curve: linearCurve,
                },
              },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Text",
                    props: {},
                    children: [{ kind: "text", value: "Animated A" }],
                  },
                },
              ],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Motion",
              props: {
                motion: {
                  kind: "motion",
                  initial: { x: 0, y: 8, scale: 1 },
                  animate: { x: 0, y: 0, scale: 1 },
                  duration: 0.3,
                  delay: 0,
                  repeat: 0,
                  repeat_type: "loop",
                  curve: linearCurve,
                },
              },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Text",
                    props: {},
                    children: [{ kind: "text", value: "Animated B" }],
                  },
                },
              ],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /const MOTION_CURVE_0: \[f32; 65\]/);
    assert.doesNotMatch(code, /MOTION_CURVE_1/);
    assert.doesNotMatch(code, /struct DrakiMotion<'a, Message>/);
    assert.equal((code.match(/draki_iced_core::motion::DrakiMotion::new\(/g) ?? []).length, 2);
    assert.match(code, /draki_iced_core::motion::DrakiMotionConfig/);
    assert.match(code, /duration:\s*0\.45_f32/);
    assert.match(code, /while_hover:\s*Some\(draki_iced_core::motion::DrakiMotionPose\s*\{[^}]*scale_x:\s*1\.03_f32,\s*scale_y:\s*1\.03_f32/);
    assert.match(code, /while_tap:\s*Some\(draki_iced_core::motion::DrakiMotionPose\s*\{[^}]*scale_x:\s*0\.97_f32,\s*scale_y:\s*0\.97_f32/);
    assert.match(code, /curve:\s*&MOTION_CURVE_0/);
  });

  test("emits real-time TransitionDriver::Spring, animated layout width, clip, exit, and layout_id for Iced <Motion>", () => {
    const linearCurve = Array.from({ length: 65 }, (_, i) => i / 64);
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Motion",
        props: {
          motion: {
            kind: "motion",
            initial: { x: -12, y: 0, scale: 1, opacity: 0, width: 48 },
            animate: { x: 0, y: 0, scale: 1, opacity: 1, width: 224 },
            exit: { x: -12, y: 0, scale: 1, opacity: 0, width: 0 },
            duration: 0.35,
            delay: 0,
            repeat: 0,
            repeat_type: "loop",
            curve: linearCurve,
            spring: { stiffness: 380, damping: 36, mass: 1 },
            clip: true,
            unmount_on_exit: true,
            layout: true,
            layout_id: "sidebar-dock",
          },
        },
        children: [
          {
            kind: "node",
            node: {
              tag: "Text",
              props: {},
              children: [{ kind: "text", value: "Spring Sidebar" }],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.doesNotMatch(code, /MOTION_CURVE_0/);
    assert.match(code, /draki_iced_core::motion::TransitionDriver::Spring\(/);
    assert.match(code, /SpringParams::new\(380\.0_f32,\s*36\.0_f32,\s*1\.0_f32\)/);
    assert.match(code, /initial:\s*draki_iced_core::motion::DrakiMotionPose\s*\{[^}]*opacity:\s*0\.0_f32,\s*width:\s*Some\(48\.0_f32\)/);
    assert.match(code, /width:\s*Some\(224\.0_f32\)/);
    assert.match(code, /exit:\s*Some\(draki_iced_core::motion::DrakiMotionPose\s*\{[^}]*x:\s*-12\.0_f32[^}]*opacity:\s*0\.0_f32,\s*width:\s*Some\(0\.0_f32\)/);
    assert.match(code, /clip:\s*true/);
    assert.match(code, /unmount_on_exit:\s*true/);
    assert.match(code, /layout:\s*true/);
    assert.match(code, /layout_id:\s*Some\("sidebar-dock"\)/);
  });

  test("emits MOTION_TRACK_0 for keyframe arrays and elides pure stagger orchestrator <Motion>", () => {
    const linearCurve = Array.from({ length: 65 }, (_, i) => i / 64);
    const track = Array.from({ length: 65 }, (_, i) => ({
      x: i,
      y: 0,
      scale: 1,
    }));
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Motion",
        props: {
          motion: {
            kind: "motion",
            initial: { x: 0, y: 0, scale: 1 },
            animate: { x: 0, y: 0, scale: 1 },
            duration: 0.35,
            delay: 0,
            repeat: 0,
            repeat_type: "loop",
            curve: linearCurve,
            orchestrator_only: true,
          },
        },
        children: [
          {
            kind: "node",
            node: {
              tag: "Motion",
              props: {
                motion: {
                  kind: "motion",
                  initial: { x: 0, y: 0, scale: 1 },
                  animate: { x: 64, y: 0, scale: 1 },
                  duration: 1,
                  delay: 0.1,
                  repeat: -1,
                  repeat_type: "loop",
                  curve: linearCurve,
                  keyframes: track,
                },
              },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Text",
                    props: {},
                    children: [{ kind: "text", value: "Keyframed" }],
                  },
                },
              ],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(
      code,
      /const MOTION_TRACK_0: \[draki_iced_core::motion::DrakiMotionPose; 65\]/,
    );
    assert.match(code, /keyframes: Some\(&MOTION_TRACK_0\)/);
    assert.match(code, /delay: 0\.1_f32/);
    // Orchestrator wrapper was elided -> only ONE DrakiMotion::new call!
    const newMatches = code.match(/draki_iced_core::motion::DrakiMotion::new\(/g) ?? [];
    assert.equal(newMatches.length, 1);
  });

  test("emits Iced native Input, Checkbox, Switch, Slider, Progress, Select, Radio, Divider, Spacer, ScrollArea and <For>", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/widgets/page.tsx",
      root: {
        tag: "ScrollArea",
        props: { width: { kind: "length", mode: "fill" } },
        children: [
          {
            kind: "node",
            node: {
              tag: "Column",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Input",
                    props: {
                      placeholder: { kind: "string", value: "Type..." },
                      value: { kind: "state", path: ["query"] },
                      on_change: { kind: "contract_action", variant: "SetQuery", acceptsPayload: true },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Checkbox",
                    props: {
                      label: { kind: "string", value: "Agree" },
                      checked: { kind: "state", path: ["agree"] },
                      on_toggle: { kind: "contract_action", variant: "ToggleAgree", acceptsPayload: true },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Switch",
                    props: {
                      label: { kind: "string", value: "Notify" },
                      checked: { kind: "state", path: ["notify"] },
                      on_toggle: { kind: "contract_action", variant: "ToggleNotify", acceptsPayload: true },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Slider",
                    props: {
                      min: { kind: "number", value: 0 },
                      max: { kind: "number", value: 100 },
                      value: { kind: "state", path: ["volume"] },
                      on_change: { kind: "contract_action", variant: "SetVolume", acceptsPayload: true },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Progress",
                    props: {
                      min: { kind: "number", value: 0 },
                      max: { kind: "number", value: 100 },
                      value: { kind: "state", path: ["volume"] },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Select",
                    props: {
                      options: { kind: "string_list", values: ["Rust", "Go"] },
                      value: { kind: "state", path: ["lang"] },
                      on_change: { kind: "contract_action", variant: "SetLang", acceptsPayload: true },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Radio",
                    props: {
                      label: { kind: "string", value: "Compact" },
                      value: { kind: "string", value: "compact" },
                      selected: { kind: "state", path: ["density"] },
                      on_select: { kind: "contract_action", variant: "SetDensity", acceptsPayload: true },
                    },
                    children: [],
                  },
                },
                { kind: "node", node: { tag: "Divider", props: {}, children: [] } },
                { kind: "node", node: { tag: "Spacer", props: {}, children: [] } },
                {
                  kind: "node",
                  node: {
                    tag: "For",
                    props: { each: { kind: "state", path: ["items"] } },
                    children: [
                      {
                        kind: "node",
                        node: {
                          tag: "Text",
                          props: {},
                          children: [{ kind: "loop_item", var_name: "item", path: [] }],
                        },
                      },
                    ],
                  },
                },
              ],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /iced::widget::scrollable\(/);
    assert.match(code, /iced::widget::text_input\(/);
    assert.match(code, /iced::widget::checkbox\(/);
    assert.match(code, /iced::widget::toggler\(/);
    assert.match(code, /iced::widget::slider\(/);
    assert.match(code, /iced::widget::progress_bar\(/);
    assert.match(code, /iced::widget::pick_list\(/);
    assert.match(code, /iced::widget::radio\(/);
    assert.match(code, /iced::widget::rule::horizontal\(/);
    assert.match(code, /iced::widget::Space::new\(\)\.width\(iced::Length::Fill\)/);
    assert.match(code, /state\s*\.items[\s\S]*?\.iter\(\)[\s\S]*?\.map\(/);
  });

  test("emits iced::Shadow for container and button shadow / hover:shadow / dark:shadow", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Container",
        props: {
          bg: { kind: "color", r: 255, g: 255, b: 255 },
          shadow: {
            kind: "shadow",
            r: 0,
            g: 0,
            b: 0,
            a: 0.18,
            offset_x: 0,
            offset_y: 4,
            blur_radius: 8,
          },
        },
        dark: {
          props: {
            shadow: {
              kind: "shadow",
              r: 0,
              g: 0,
              b: 0,
              a: 0.3,
              offset_x: 0,
              offset_y: 12,
              blur_radius: 24,
            },
          },
        },
        children: [
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                bg: { kind: "color", r: 37, g: 99, b: 235 },
                shadow: {
                  kind: "shadow",
                  r: 0,
                  g: 0,
                  b: 0,
                  a: 0.08,
                  offset_x: 0,
                  offset_y: 1,
                  blur_radius: 2,
                },
              },
              states: {
                hovered: {
                  shadow: {
                    kind: "shadow",
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 0.24,
                    offset_x: 0,
                    offset_y: 8,
                    blur_radius: 16,
                  },
                },
              },
              children: [{ kind: "text", value: "Shadow" }],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /iced::Shadow \{/);
    assert.match(code, /blur_radius: 8\.0_f32/);
    assert.match(code, /blur_radius: 24\.0_f32/);
    assert.match(code, /blur_radius: 16\.0_f32/);
  });

  test("emits linear gradient backgrounds and all extended native Iced widgets", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Container",
        props: {
          gradient: {
            kind: "gradient",
            angle_deg: 90,
            stops: [
              { offset: 0, r: 37, g: 99, b: 235 },
              { offset: 0.5, r: 79, g: 70, b: 229 },
              { offset: 1, r: 147, g: 51, b: 234 },
            ],
          },
        },
        children: [
          {
            kind: "node",
            node: {
              tag: "Column",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Tooltip",
                    props: {
                      content: { kind: "string", value: "Hint" },
                      position: { kind: "string", value: "right" },
                    },
                    children: [
                      {
                        kind: "node",
                        node: {
                          tag: "Text",
                          props: {},
                          children: [{ kind: "text", value: "Target" }],
                        },
                      },
                    ],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Image",
                    props: {
                      src: { kind: "image_asset", file_name: "demo-1234.png" },
                      content_fit: { kind: "string", value: "cover" },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Markdown",
                    props: {
                      items: { kind: "state", path: ["md"] },
                      on_link_click: { kind: "contract_action", variant: "OpenUrl", acceptsPayload: true },
                      size: { kind: "number", value: 14 },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Stack",
                    props: {},
                    children: [
                      {
                        kind: "node",
                        node: {
                          tag: "Pin",
                          props: { x: { kind: "number", value: 10 }, y: { kind: "number", value: 8 } },
                          children: [],
                        },
                      },
                    ],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Grid",
                    props: { columns: { kind: "number", value: 3 }, spacing: { kind: "number", value: 8 } },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "MouseArea",
                    props: {
                      on_press: { kind: "contract_action", variant: "Click" },
                      on_right_press: { kind: "contract_action", variant: "RightClick" },
                      cursor: { kind: "string", value: "pointer" },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "VerticalSlider",
                    props: {
                      min: { kind: "number", value: 0 },
                      max: { kind: "number", value: 100 },
                      value: { kind: "state", path: ["level"] },
                      on_change: { kind: "contract_action", variant: "SetLevel", acceptsPayload: true },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "QrCode",
                    props: { data: { kind: "state", path: ["qr"] }, cell_size: { kind: "number", value: 4 } },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "TextEditor",
                    props: {
                      content: { kind: "state", path: ["editor"] },
                      on_action: { kind: "contract_action", variant: "Edit", acceptsPayload: true },
                    },
                    children: [],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "ComboBox",
                    props: {
                      state: { kind: "state", path: ["combo"] },
                      value: { kind: "state", path: ["selected"] },
                      on_select: { kind: "contract_action", variant: "Select", acceptsPayload: true },
                    },
                    children: [],
                  },
                },
              ],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /iced::Background::Gradient\(iced::Gradient::Linear\(/);
    assert.match(code, /iced::Degrees\(90\.0_f32\)/);
    assert.match(code, /static IMG_ASSET_0: std::sync::LazyLock<iced::widget::image::Handle>/);
    assert.match(code, /iced::widget::tooltip\(/);
    assert.match(code, /iced::widget::image\(IMG_ASSET_0\.clone\(\)\)/);
    assert.match(code, /iced::widget::markdown::view\(/);
    assert.match(code, /iced::widget::Stack::new\(\)/);
    assert.match(code, /iced::widget::pin\(/);
    assert.match(code, /iced::widget::Grid::new\(\)/);
    assert.match(code, /iced::widget::mouse_area\(/);
    assert.match(code, /iced::widget::vertical_slider\(/);
    assert.match(code, /iced::widget::qr_code\(/);
    assert.match(code, /iced::widget::text_editor\(/);
    assert.match(code, /iced::widget::combo_box\(/);
  });

  test("emits auto-generated State, Message, and update() for useUiState + auto-managed widget state", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/auto/page.tsx",
      local_states: [
        { id: "open", kind: "bool", initial: true },
        { id: "count", kind: "int", initial: 0 },
        { id: "volume", kind: "float", initial: 50 },
        { id: "w0", kind: "markdown_items", source: "# Hi" },
        { id: "w1", kind: "text_editor", initial: "fn main() {}" },
      ],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    { op: "toggle", field: "open" },
                    { op: "inc", field: "count", by: 1 },
                  ],
                },
              },
              children: [{ kind: "text", value: "Go" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Slider",
              props: {
                min: { kind: "number", value: 0 },
                max: { kind: "number", value: 100 },
                value: { kind: "state", path: ["volume"] },
                on_change: { kind: "local_setter", field: "volume", valueKind: "number" },
              },
              children: [],
            },
          },
          {
            kind: "node",
            node: {
              tag: "TextEditor",
              props: {
                content: { kind: "state", path: ["w1"] },
                on_action: {
                  kind: "local_widget_action",
                  field: "w1",
                  widgetKind: "text_editor",
                },
              },
              children: [],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /pub mod page_home \{/);
    assert.match(code, /pub open: bool,/);
    assert.match(code, /pub count: i32,/);
    assert.match(code, /pub volume: f32,/);
    assert.match(code, /pub w0: Vec<iced::widget::markdown::Item>,/);
    assert.match(code, /pub w1: iced::widget::text_editor::Content,/);
    assert.match(code, /self\.open = !self\.open;/);
    assert.match(code, /self\.count \+= 1;/);
    assert.match(code, /self\.w1\.perform\(v\);/);
  });

  test("emits iced::clipboard write/read tasks in auto UI state modules", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/clipboard/page.tsx",
      local_states: [{ id: "title", kind: "string", initial: "Note" }],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    { op: "clipboard_write", value: { kind: "state", field: "title" } },
                    { op: "clipboard_read", target_field: "title" },
                  ],
                },
              },
              children: [{ kind: "text", value: "Clipboard" }],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /iced::clipboard::write\(self\.title\.clone\(\)\)/);
    assert.match(code, /iced::clipboard::read\(\)\.map\(/);
  });

  test("emits alpha colors, per-corner radius, FillPortion, max_width/max_height, Row::wrap, and Text line_height/wrapping", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/settings/[section]/page.tsx",
      local_states: [{ id: "description", kind: "string", initial: "" }],
      root: {
        tag: "Container",
        props: {
          width: { kind: "length", mode: "portion", value: 2 },
          max_width: { kind: "number", value: 512 },
          max_height: { kind: "number", value: 420 },
          bg: { kind: "color", r: 59, g: 130, b: 246, a: 0.2 },
          border_color: { kind: "color", r: 0, g: 0, b: 0, a: 0 },
          radius: { kind: "radius", top_left: 12, top_right: 12, bottom_right: 0, bottom_left: 0 },
        },
        children: [
          {
            kind: "node",
            node: {
              tag: "Row",
              props: {
                wrap: { kind: "boolean", value: true },
                clip: { kind: "boolean", value: true },
              },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Text",
                    props: {
                      line_height: { kind: "number", value: 1.625 },
                      wrapping: { kind: "string", value: "word-or-glyph" },
                      align_y: { kind: "string", value: "center" },
                    },
                    children: [{ kind: "state", path: ["description"] }],
                  },
                },
              ],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /iced::Length::FillPortion\(2\)/);
    assert.match(code, /\.max_width\(512\.0_f32\)/);
    assert.match(code, /\.max_height\(420\.0_f32\)/);
    assert.match(code, /iced::Color::from_rgba8\(59, 130, 246, 0\.2_f32\)/);
    assert.match(code, /iced::Color::TRANSPARENT/);
    assert.match(code, /iced::border::Radius \{/);
    assert.match(code, /\.clip\(true\)\s*\.wrap\(\)/);
    assert.match(code, /\.line_height\(1\.625_f32\)/);
    assert.match(code, /\.wrapping\(iced::widget::text::Wrapping::WordOrGlyph\)/);
    assert.match(code, /\.align_y\(iced::alignment::Vertical::Center\)/);
  });

  test("emits native Iced 0.14 Table, PaneGrid, Opaque, Float, focus ops, and styled Input/Progress", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/native/page.tsx",
      local_states: [
        { id: "query", kind: "string", initial: "" },
        { id: "w0", kind: "pane_grid", axis: "vertical", ratio: 0.45, paneCount: 2 },
      ],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Input",
              props: {
                id: { kind: "string", value: "search-box" },
                value: { kind: "state", path: ["query"] },
                on_change: { kind: "local_setter", field: "query", valueKind: "string" },
                bg: { kind: "color", r: 255, g: 255, b: 255 },
                border_color: { kind: "color", r: 59, g: 130, b: 246 },
                radius: { kind: "number", value: 6 },
              },
              children: [],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    { op: "widget_focus", target_id: "search-box" },
                    { op: "widget_focus_next" },
                    { op: "widget_snap_to_end", target_id: "feed" },
                  ],
                },
              },
              children: [{ kind: "text", value: "Focus" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Table",
              props: {
                padding_x: { kind: "number", value: 8 },
                separator: { kind: "number", value: 1 },
                table_spec: {
                  kind: "table_spec",
                  static_row_count: 1,
                  columns: [
                    {
                      header_text: "Col",
                      static_cells: [{ tag: "Text", props: {}, children: [{ kind: "text", value: "Val" }] }],
                    },
                  ],
                },
              },
              children: [],
            },
          },
          {
            kind: "node",
            node: {
              tag: "PaneGrid",
              props: {
                state: { kind: "state", path: ["w0"] },
                on_resize: { kind: "local_widget_action", field: "w0", widgetKind: "pane_grid_resize" },
                on_drag: { kind: "local_widget_action", field: "w0", widgetKind: "pane_grid_drag" },
                pane_grid_spec: {
                  kind: "pane_grid_spec",
                  panes: [
                    { title: "Left", body: { tag: "Text", props: {}, children: [{ kind: "text", value: "A" }] } },
                    { title: "Right", body: { tag: "Text", props: {}, children: [{ kind: "text", value: "B" }] } },
                  ],
                },
              },
              children: [],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Float",
              props: { scale: { kind: "number", value: 1.05 }, translate_x: { kind: "number", value: 4 } },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Opaque",
                    props: {},
                    children: [{ kind: "text", value: "Overlay" }],
                  },
                },
              ],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /iced::widget::Id::new\("search-box"\)/);
    assert.match(code, /iced::widget::text_input::default\(theme, status\)/);
    assert.match(code, /iced::widget::operation::focus\(iced::widget::Id::new\("search-box"\)\)/);
    assert.match(code, /iced::widget::operation::focus_next\(\)/);
    assert.match(code, /iced::widget::operation::snap_to_end\(iced::widget::Id::new\("feed"\)\)/);
    assert.match(code, /iced::widget::table\(/);
    assert.match(code, /iced::widget::pane_grid\(/);
    assert.match(code, /iced::widget::pane_grid::State::with_configuration\(/);
    assert.match(code, /self\.w0\.resize\(v\.split, v\.ratio\);/);
    assert.match(code, /self\.w0\.drop\(pane, target\);/);
    assert.match(code, /iced::widget::float\(/);
    assert.match(code, /iced::widget::opaque\(/);
  });

  test("emits idiomatic zero-warning Rust for draki_ops expressions, loop index, and removeAt(idx)", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/ops/page.tsx",
      local_states: [
        { id: "loading", kind: "bool", initial: false },
        { id: "title", kind: "string", initial: "" },
        { id: "volume", kind: "float", initial: 80 },
        { id: "items", kind: "string_list", initial: ["a", "b"] },
      ],
      root: {
        tag: "Column",
        props: { spacing: { kind: "number", value: 8 } },
        children: [
          {
            kind: "node",
            node: {
              tag: "Text",
              props: {},
              children: [
                { kind: "text", value: "Count: " },
                { kind: "expr", expr: { kind: "op_call", op: "len", args: [{ kind: "state", path: ["items"] }] } },
              ],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Show",
              props: {
                when: {
                  kind: "expr",
                  expr: {
                    kind: "op_call",
                    op: "num_gte",
                    args: [
                      { kind: "state", path: ["volume"] },
                      { kind: "literal_number", value: 80 },
                    ],
                  },
                },
              },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Button",
                    props: {
                      disabled: {
                        kind: "expr",
                        expr: {
                          kind: "op_call",
                          op: "or",
                          args: [
                            { kind: "state", path: ["loading"] },
                            { kind: "op_call", op: "str_is_empty", args: [{ kind: "state", path: ["title"] }] },
                          ],
                        },
                      },
                      on_press: {
                        kind: "local_action",
                        ops: [{ op: "toggle", field: "loading" }],
                      },
                    },
                    children: [{ kind: "text", value: "Loud" }],
                  },
                },
              ],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Show",
              props: {
                when: {
                  kind: "expr",
                  expr: { kind: "op_call", op: "is_empty", args: [{ kind: "state", path: ["items"] }] },
                },
                fallback: {
                  kind: "node",
                  node: {
                    tag: "For",
                    props: { each: { kind: "state", path: ["items"] } },
                    children: [
                      {
                        kind: "node",
                        node: {
                          tag: "Row",
                          props: {},
                          children: [
                            {
                              kind: "node",
                              node: {
                                tag: "Text",
                                props: {},
                                children: [
                                  { kind: "text", value: "#" },
                                  { kind: "loop_index", var_name: "index" },
                                  { kind: "text", value: " " },
                                  { kind: "loop_item", var_name: "item", path: [] },
                                ],
                              },
                            },
                            {
                              kind: "node",
                              node: {
                                tag: "Button",
                                props: {
                                  on_press: {
                                    kind: "local_action",
                                    ops: [{ op: "remove_at", field: "items", index_var: "index" }],
                                  },
                                },
                                children: [{ kind: "text", value: "x" }],
                              },
                            },
                          ],
                        },
                      },
                    ],
                  },
                },
              },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Text",
                    props: {},
                    children: [{ kind: "text", value: "Empty" }],
                  },
                },
              ],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /format!\(\s*"Count: \{\}",\s*draki_ops::len\(&state\.items\)\s*\)/);
    assert.match(code, /if draki_ops::num_gte\(\(state\.volume\) as f64, 80\.0_f64\)/);
    assert.match(code, /!draki_ops::or\(state\.loading, draki_ops::str_is_empty\(&state\.title\)\)/);
    assert.match(code, /if draki_ops::is_empty\(&state\.items\)/);
    assert.match(code, /\.iter\(\)\s*\.enumerate\(\)\s*\.map\(\|\(index, item\)\|/);
    assert.match(code, /RouteEvent::Local\(page_home::Message::RemoveItems\(index\)\)/);
    assert.match(code, /RemoveItems\(usize\)/);
    assert.match(code, /if v < self\.items\.len\(\) \{/);
    assert.match(code, /self\.items\.remove\(v\);/);
  });

  test("emits highlighted TextEditor with cached text shadow, live preview sync, and draki_ops filter iteration", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/editor/page.tsx",
      local_states: [
        { id: "query", kind: "string", initial: "" },
        { id: "files", kind: "string_list", initial: ["README.md"] },
        { id: "dirty", kind: "bool", initial: false },
        { id: "hl_theme", kind: "string", initial: "base16-ocean" },
        { id: "editor", kind: "text_editor", initial: "# Hi" },
        { id: "preview", kind: "markdown_items", source: "# Hi" },
      ],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Text",
              props: {},
              children: [
                {
                  kind: "expr",
                  expr: {
                    kind: "op_call",
                    op: "str_len",
                    args: [{ kind: "state", path: ["editor"] }],
                  },
                },
              ],
            },
          },
          {
            kind: "node",
            node: {
              tag: "For",
              props: {
                each: {
                  kind: "expr",
                  expr: {
                    kind: "op_call",
                    op: "filter",
                    is_list: true,
                    args: [
                      { kind: "state", path: ["files"] },
                      {
                        kind: "op_lambda",
                        params: ["f"],
                        body: {
                          kind: "op_call",
                          op: "str_contains_ci",
                          args: [
                            { kind: "op_var", name: "f" },
                            { kind: "state", path: ["query"] },
                          ],
                        },
                      },
                    ],
                  },
                },
              },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Text",
                    props: {},
                    children: [{ kind: "loop_item", var_name: "item", path: [] }],
                  },
                },
              ],
            },
          },
          {
            kind: "node",
            node: {
              tag: "TextEditor",
              props: {
                content: { kind: "state", path: ["editor"] },
                highlight: { kind: "string", value: "md" },
                highlight_theme: { kind: "state", path: ["hl_theme"] },
                on_action: {
                  kind: "local_widget_action",
                  field: "editor",
                  widgetKind: "text_editor",
                  syncMarkdownField: "preview",
                  dirtyField: "dirty",
                },
              },
              children: [],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(code, /pub __draki_text_editor: String/);
    assert.match(code, /draki_ops::str_len\(&state\.__draki_text_editor\)/);
    assert.match(
      code,
      /draki_ops::filter\(\s*&state\.files,\s*\|f\|\s*(?:draki_ops::str_contains_ci\(f,\s*&state\.query\)|\{\s*draki_ops::str_contains_ci\(f,\s*&state\.query\)\s*\}),?\s*\)\s*\.into_iter\(\)/,
    );
    assert.match(code, /\.highlight\(\s*"md"/);
    assert.match(code, /iced::highlighter::Theme::SolarizedDark/);
    assert.match(code, /self\.__draki_text_editor = self\.editor\.text\(\);/);
    assert.match(code, /self\.preview =\s*iced::widget::markdown::parse\(&self\.__draki_text_editor\)\.collect\(\);/);
    assert.match(code, /self\.dirty = true;/);
  });

  test("emits native Iced GPU Canvas DrakiChartProgram for static and dynamic contract getter charts", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/charts/page.tsx",
      local_states: [{ id: "projects", kind: "string_list", initial: ["a", "b"] }],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Chart",
              props: {
                height: { kind: "length", mode: "fixed", value: 210 },
                chart_spec: {
                  kind: "chart_spec",
                  chart_type: "bar",
                  labels_expr: { kind: "state", path: ["projects"] },
                  series: [
                    {
                      label: "Words",
                      values_expr: {
                        kind: "method_call",
                        method: "word_counts",
                        args: [],
                      },
                      color: { r: 99, g: 102, b: 241 },
                      dark_color: { r: 129, g: 140, b: 248 },
                    },
                  ],
                  show_grid: true,
                  show_axes: true,
                  show_tooltip: true,
                  animate: true,
                  bar_radius: 5,
                },
              },
              children: [],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Chart",
              props: {
                chart_spec: {
                  kind: "chart_spec",
                  chart_type: "donut",
                  labels: ["Rust", "TSX"],
                  series: [
                    {
                      label: "LOC",
                      values: [70, 30],
                      color: { r: 16, g: 185, b: 129 },
                    },
                  ],
                  donut_ratio: 0.62,
                  show_legend: true,
                  show_tooltip: true,
                  animate: false,
                },
              },
              children: [],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.doesNotMatch(code, /struct DrakiChartProgram/);
    assert.match(code, /draki_iced_core::chart::DrakiChartProgram::new/);
    assert.match(code, /draki_iced_core::chart::ChartSpec/);
    assert.match(code, /draki_iced_core::chart::ChartSeries/);
    assert.match(code, /draki_iced_core::chart::ChartKind::Bar/);
    assert.match(code, /draki_iced_core::chart::ChartKind::Donut/);
    assert.match(code, /bar_radius:\s*5(?:\.0)?_f32/);
    assert.match(code, /donut_ratio:\s*0\.62_f32/);
    assert.match(code, /show_legend:\s*true/);
    assert.match(code, /state\.word_counts\(\)/);
    assert.doesNotMatch(code, /elapsed: anim\.elapsed/);
  });

  test("emits zero-JSON-runtime LOTTIE_ASSET_0 and DrakiLottieProgram GPU Canvas player", () => {
    const baked = localLottie({
      v: "5.7.4",
      fr: 30,
      ip: 0,
      op: 15,
      w: 80,
      h: 80,
      layers: [
        {
          ind: 1,
          ty: 4,
          ks: { o: { a: 0, k: 100 }, r: { a: 0, k: 0 }, p: { a: 0, k: [40, 40, 0] }, a: { a: 0, k: [0, 0, 0] }, s: { a: 0, k: [100, 100, 100] } },
          shapes: [
            {
              ty: "gr",
              it: [
                { ty: "rc", p: { a: 0, k: [0, 0] }, s: { a: 0, k: [40, 40] }, r: { a: 0, k: 8 } },
                { ty: "fl", c: { a: 0, k: [0.3, 0.4, 0.95, 1] }, o: { a: 0, k: 100 } },
                { ty: "tr", p: { a: 0, k: [0, 0] }, a: { a: 0, k: [0, 0] }, s: { a: 0, k: [100, 100] }, r: { a: 0, k: 0 }, o: { a: 0, k: 100 } },
              ],
            },
          ],
          ip: 0,
          op: 15,
        },
      ],
    });

    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/lottie/page.tsx",
      local_states: [{ id: "playing", kind: "bool", initial: true }],
      root: {
        tag: "Lottie",
        props: {
          src: { kind: "lottie_asset", asset_id: baked.assetId },
          width: { kind: "length", mode: "fixed", value: 96 },
          height: { kind: "length", mode: "fixed", value: 96 },
          loop: { kind: "boolean", value: true },
          speed: { kind: "number", value: 1.2 },
          playing: { kind: "state", path: ["playing"] },
        },
        children: [],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(
      code,
      /const LOTTIE_ASSET_0: draki_iced_core::lottie::DrakiLottieSpec/,
    );
    assert.doesNotMatch(code, /struct DrakiLottieProgram/);
    assert.match(code, /draki_iced_core::lottie::DrakiLottieProgram/);
    assert.match(code, /spec:\s*&LOTTIE_ASSET_0/);
    assert.match(code, /looping:\s*true/);
    assert.match(code, /fps:\s*30(?:\.0)?_f32/);
    assert.match(code, /playing: state\.playing/);
    assert.match(code, /speed: 1\.2_f32/);
    assert.doesNotMatch(code, /elapsed: anim\.elapsed/);
  });

  test("hoists repeated draki_ops op_call expressions once per view() via CSE let bindings", () => {
    const filterExpr = {
      kind: "op_call" as const,
      op: "filter",
      is_list: true,
      args: [
        { kind: "state" as const, path: ["items"] },
        {
          kind: "op_lambda" as const,
          params: ["it"],
          body: {
            kind: "op_call" as const,
            op: "str_contains_ci",
            args: [
              { kind: "op_var" as const, name: "it" },
              { kind: "state" as const, path: ["query"] },
            ],
          },
        },
      ],
    };
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/cse/page.tsx",
      local_states: [
        { id: "items", kind: "string_list", initial: ["a", "b"] },
        { id: "query", kind: "string", initial: "" },
      ],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Text",
              props: {},
              children: [{ kind: "expr", expr: { kind: "op_call", op: "len", args: [filterExpr] } }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Show",
              props: {
                when: {
                  kind: "expr",
                  expr: { kind: "op_call", op: "is_empty", args: [filterExpr] },
                },
                fallback: {
                  kind: "node",
                  node: {
                    tag: "For",
                    props: { each: { kind: "expr", expr: filterExpr } },
                    children: [
                      {
                        kind: "node",
                        node: {
                          tag: "Text",
                          props: {},
                          children: [{ kind: "loop_item", var_name: "item", path: [] }],
                        },
                      },
                    ],
                  },
                },
              },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Text",
                    props: {},
                    children: [{ kind: "text", value: "Empty" }],
                  },
                },
              ],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assert.match(
      code,
      /let __draki_c0 = draki_ops::filter\(&state\.items, \|it\|\s*\{?\s*draki_ops::str_contains_ci\(it, &state\.query\)\s*\}?\);/,
    );
    assert.equal(code.match(/draki_ops::filter\(/g)?.length, 1);
    assert.match(code, /draki_ops::is_empty\(&__draki_c0\)/);
    assert.match(code, /__draki_c0\s*\.iter\(\)/);
  });

  test("emits data_styles conditional overrides, method_call CSE hoisting, and Rust contract Message/update()", () => {
    const visibleCall = {
      kind: "method_call" as const,
      method: "visible_files",
      args: [],
      is_list: true,
    };

    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                bg: { kind: "color", r: 244, g: 244, b: 245 },
                on_press: {
                  kind: "contract_action",
                  variant: "SetViewMode",
                  args: [{ kind: "literal_string", value: "split" }],
                  enumType: "ViewMode",
                },
              },
              data_styles: [
                {
                  attr: "active",
                  cond: {
                    kind: "expr",
                    expr: { kind: "method_call", method: "is_split", args: [] },
                  },
                  props: { bg: { kind: "color", r: 255, g: 255, b: 255 } },
                  dark_props: { bg: { kind: "color", r: 39, g: 39, b: 42 } },
                },
                {
                  attr: "mode",
                  value: "split",
                  cond: { kind: "state", path: ["view_mode"] },
                  props: { border_color: { kind: "color", r: 79, g: 70, b: 229 } },
                },
              ],
              children: [{ kind: "text", value: "Split" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Text",
              props: {},
              children: [{ kind: "expr", expr: { kind: "op_call", op: "len", args: [visibleCall] } }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "For",
              props: { each: { kind: "expr", expr: visibleCall } },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Button",
                    props: {
                      on_press: {
                        kind: "contract_action",
                        variant: "OpenFile",
                        args: [{ kind: "loop_index", var_name: "index" }],
                      },
                    },
                    data_styles: [
                      {
                        attr: "active",
                        cond: {
                          kind: "expr",
                          expr: {
                            kind: "method_call",
                            method: "is_active_file",
                            args: [{ kind: "loop_index", var_name: "index" }],
                          },
                        },
                        props: { bg: { kind: "color", r: 79, g: 70, b: 229 } },
                      },
                    ],
                    children: [{ kind: "loop_item", var_name: "item", path: [] }],
                  },
                },
              ],
            },
          },
        ],
      },
    };

    const viewCode = emitSinglePageApp(doc);
    assert.match(viewCode, /let __draki_c0 = state\.visible_files\(\);/);
    assert.equal(viewCode.match(/state\.visible_files\(\)/g)?.length, 1);
    assert.match(viewCode, /let __draki_d0: bool = state\.is_split\(\);/);
    assert.match(viewCode, /AsRef::<str>::as_ref\(&state\.view_mode\) == "split"/);
    assert.match(
      viewCode,
      /RouteEvent::Local\(page_home_msg::Message::SetViewMode\(\s*page_home::ViewMode::Split,?\s*\)\)/,
    );
    assert.match(viewCode, /\.enumerate\(\)/);
    assert.match(viewCode, /RouteEvent::Local\(page_home_msg::Message::OpenFile\(index\)\)/);

    const spec: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [
        {
          name: "ViewMode",
          variants: [
            { name: "Editor", value: "editor" },
            { name: "Split", value: "split" },
          ],
        },
      ],
      fields: [
        { name: "sidebar_open", rustType: "bool", tsType: "boolean", autoSet: true, autoToggle: true },
        { name: "view_mode", rustType: "ViewMode", tsType: "ViewMode", autoSet: true, autoToggle: false, enumName: "ViewMode" },
      ],
      methods: [
        { name: "copy_all", kind: "action", params: [], returnsTask: true },
        { name: "save", kind: "async_action", params: [], thenMethod: "on_saved", thenPayloadRustType: "Result<String, String>", onMount: true },
        { name: "on_saved", kind: "callback", params: [{ name: "res", rustType: "Result<String, String>", tsType: "unknown" }] },
      ],
    };

    const emitted = emitContractRustModule("page_home", spec);
    assert.equal(emitted.hasMsg, true);
    assert.equal(emitted.hasOnMount, true);
    assert.equal(emitted.msgModName, "page_home_msg");
    assert.match(emitted.code, /pub fn on_mount\(&mut self\) -> iced::Task<page_home_msg::Message>/);
    assert.match(emitted.code, /self\.update\(page_home_msg::Message::Save\)/);
    assert.match(emitted.code, /impl AsRef<str> for page_home::ViewMode/);
    assert.match(emitted.code, /SetViewMode\(super::page_home::ViewMode\)/);
    assert.match(emitted.code, /self\.sidebar_open = !self\.sidebar_open;/);
    assert.match(emitted.code, /self\.copy_all\(\)\.discard\(\)/);
    assert.match(emitted.code, /iced::Task::perform\(self\.save\(\), page_home_msg::Message::OnSaved\)/);
  });

  test("emits 1-to-1 draki_ops::* calls with CSE hoisting and data/ui source routing", () => {
    const filterExpr = {
      kind: "op_call" as const,
      op: "filter",
      is_list: true,
      args: [
        { kind: "state" as const, path: ["files"], source: "data" as const },
        {
          kind: "op_lambda" as const,
          params: ["__u0"],
          body: {
            kind: "op_call" as const,
            op: "str_contains_ci",
            args: [
              { kind: "op_var" as const, name: "__u0" },
              { kind: "state" as const, path: ["query"], source: "ui" as const },
            ],
          },
        },
      ],
    };

    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/ops/page.tsx",
      local_states: [{ id: "query", kind: "string", initial: "" }],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Text",
              props: {},
              children: [
                {
                  kind: "expr",
                  expr: {
                    kind: "op_call",
                    op: "select_str",
                    args: [
                      { kind: "state", path: ["dirty"], source: "data" },
                      { kind: "literal_string", value: "Unsaved" },
                      { kind: "literal_string", value: "Saved" },
                    ],
                  },
                },
              ],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Show",
              props: {
                when: {
                  kind: "expr",
                  expr: { kind: "op_call", op: "is_empty", args: [filterExpr] },
                },
                fallback: {
                  kind: "node",
                  node: {
                    tag: "For",
                    props: { each: { kind: "expr", expr: filterExpr } },
                    children: [
                      {
                        kind: "node",
                        node: {
                          tag: "Text",
                          props: {},
                          children: [{ kind: "loop_item", var_name: "item", path: [] }],
                        },
                      },
                    ],
                  },
                },
              },
              children: [],
            },
          },
        ],
      },
    };

    const contract: RustContractSpec = {
      rsPath: "app/ops/page.rs",
      genTsPath: "app/ops/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      fields: [
        { name: "files", rustType: "Vec<String>", tsType: "readonly string[]", autoSet: false, autoToggle: false },
        { name: "dirty", rustType: "bool", tsType: "boolean", autoSet: false, autoToggle: false },
      ],
      methods: [],
    };

    const code = emitSinglePageApp(doc, contract);
    assert.match(
      code,
      /let __draki_c0 = draki_ops::filter\(&state\.data\.files, \|__u0\|\s*\{?\s*draki_ops::str_contains_ci\(__u0, &state\.ui\.query\)\s*\}?\);/,
    );
    assert.equal(code.match(/draki_ops::filter\(/g)?.length, 1);
    assert.match(code, /draki_ops::select_str\(\s*state\.data\.dirty,\s*"Unsaved",\s*"Saved",?\s*\)/);
    assert.match(code, /draki_ops::is_empty\(&__draki_c0\)/);
    assert.match(code, /__draki_c0\s*\.iter\(\)/);
  });

  test("emits combined #[draki_model] + useUiState modules for parallel slots and rejects unannotated .rs", () => {
    const slotContract: RustContractSpec = {
      rsPath: "/tmp/app/@inspector/page.rs",
      genTsPath: "/tmp/app/@inspector/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      fields: [{ name: "status", rustType: "String", tsType: "string", autoSet: false, autoToggle: false }],
      methods: [
        {
          name: "load",
          kind: "async_action",
          params: [],
          thenMethod: "on_loaded",
          thenPayloadRustType: "String",
          onMount: true,
        },
        {
          name: "on_loaded",
          kind: "callback",
          params: [{ name: "s", rustType: "String", tsType: "string" }],
        },
      ],
    };
    const tree: AppIrTree = {
      appDir: "/tmp/app",
      layouts: [
        {
          segments: [],
          tsxPath: "/tmp/app/layout.tsx",
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: ["inspector"],
          parallelSlotIndices: [0],
          ir: {
            version: 1,
            kind: "layout",
            source: "/tmp/app/layout.tsx",
            root: {
              tag: "Row",
              props: {},
              children: [
                { kind: "node", node: { tag: "Slot", props: { name: { kind: "string", value: "children" } }, children: [] } },
                { kind: "node", node: { tag: "Slot", props: { name: { kind: "string", value: "inspector" } }, children: [] } },
              ],
            },
          },
        },
      ],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/app/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Home" }] },
          },
        },
      ],
      parallelSlots: [
        {
          name: "inspector",
          layoutIndex: 0,
          baseSegments: [],
          pascalId: "RootInspector",
          fieldName: "root_inspector",
          pages: [
            {
              segments: [],
              tsxPath: "/tmp/app/@inspector/page.tsx",
              rsPath: "/tmp/app/@inspector/page.rs",
              variantName: "Home",
              moduleName: "slot_root_inspector_home",
              appMsgVariant: "SlotRootInspectorHome",
              viewFnName: "view_slot_root_inspector_home",
              params: [],
              contract: slotContract,
              ir: {
                version: 1,
                kind: "page",
                source: "/tmp/app/@inspector/page.tsx",
                local_states: [{ id: "expanded", kind: "bool", initial: false }],
                root: {
                  tag: "Column",
                  props: {},
                  children: [
                    {
                      kind: "node",
                      node: {
                        tag: "Text",
                        props: {},
                        children: [{ kind: "state", path: ["status"], source: "data" }],
                      },
                    },
                    {
                      kind: "node",
                      node: {
                        tag: "Button",
                        props: {
                          on_press: {
                            kind: "local_action",
                            ops: [{ op: "toggle", field: "expanded" }],
                          },
                        },
                        children: [{ kind: "text", value: "Toggle" }],
                      },
                    },
                  ],
                },
              },
            },
          ],
        },
      ],
    };

    const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out"));
    assert.match(code, /pub mod slot_root_inspector_home_msg \{/);
    assert.match(code, /pub mod slot_root_inspector_home_ui \{/);
    assert.match(code, /pub mod slot_root_inspector_home_combined \{/);
    assert.match(code, /Home\(slot_root_inspector_home_combined::State\)/);
    assert.match(code, /state\s*\.on_mount\(\)\s*\.into_app_task\(AppMessage::SlotRootInspectorHome\)/);
    assert.match(code, /iced::widget::text\(&state\.data\.status\)/);

    const legacyTree: AppIrTree = {
      ...tree,
      parallelSlots: [],
      layouts: [],
      pages: [
        {
          ...tree.pages[0]!,
          rsPath: "/tmp/app/page.rs",
          layoutIndices: [],
        },
      ],
    };
    assert.throws(
      () => generateAppRouterRs(legacyTree, "/tmp/out"),
      (err: unknown) =>
        err instanceof StaticEvalError && err.message.includes("#[draki_model]"),
    );
  });

  test("emits App::builder(), AppBuilder, AppMessage::HostCommand, WindowCommand tasks, and lifecycle subscription bridge", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: [{ id: "count", kind: "int", initial: 0 }],
      root: {
        tag: "Text",
        props: {},
        children: [{ kind: "state", path: ["count"] }],
      },
    };

    const code = emitSinglePageApp(doc);
    assertValidRustSyntax(code);

    // AppBuilder fluent API
    assert.match(code, /pub struct AppBuilder/);
    assert.match(code, /pub fn builder\(\) -> AppBuilder/);
    assert.match(code, /pub fn app_name\(self, name: impl Into<String>\) -> Self/);
    assert.match(code, /pub fn app_id\(self, id: impl Into<String>\) -> Self/);
    assert.match(code, /AppBuilder::app_name\(\) must be called before handle\(\)/);
    assert.match(code, /AppBuilder::app_id\(\) must be called before handle\(\)/);
    assert.doesNotMatch(code, /drop\(pending\);/);
    assert.match(code, /eprintln!\("draki iced on_window_ready \(\{label\}\) failed: \{err\}"\)/);
    assert.match(code, /pub fn window_size\(mut self, width: f32, height: f32\) -> Self/);
    assert.match(code, /pub fn title\(mut self, title: impl Into<String>\) -> Self/);
    assert.match(code, /pub fn decorations\(mut self, enabled: bool\) -> Self/);
    assert.match(code, /pub fn resizable\(mut self, enabled: bool\) -> Self/);
    assert.match(code, /pub fn always_on_top\(mut self, enabled: bool\) -> Self/);
    assert.match(code, /pub fn transparent_titlebar\(mut self, enabled: bool\) -> Self/);
    assert.match(code, /pub fn blurred_background\(mut self, enabled: bool\) -> Self/);
    assert.match(code, /title_hidden: window_cfg\.transparent_titlebar/);
    assert.match(code, /titlebar_transparent: window_cfg\.transparent_titlebar/);
    assert.match(code, /fullsize_content_view: window_cfg\.transparent_titlebar/);
    assert.match(code, /pub fn plugin<P: DrakiPlugin>\(self, plugin: P\) -> Result<Self, PluginError>/);
    assert.match(code, /pub fn plugin_if_supported<P: DrakiPlugin>\(self, plugin: P\) -> Result<Self, PluginError>/);
    assert.match(code, /pub fn on_boot<F>\(self, hook: F\) -> Self/);
    assert.match(code, /pub fn on_window_ready<F>\(self, hook: F\) -> Self/);
    assert.match(code, /pub fn on_event<F>\(self, hook: F\) -> Self/);
    assert.match(code, /pub fn on_shutdown<F>\(self, hook: F\) -> Self/);
    assert.match(code, /pub fn handle\(&self\) -> AppHandle/);
    assert.match(code, /pub fn run\(self\) -> iced::Result/);

    // AppMessage::HostCommand & lifecycle wiring
    assert.match(code, /HostCommand\(AppCommand\)/);
    assert.match(code, /AppCommand::Navigate\(loc\)/);
    assert.match(code, /AppCommand::Window\(win_cmd\)/);
    assert.match(code, /AppCommand::Plugin\(event\)/);
    assert.match(code, /AppCommand::Exit/);
    assert.match(code, /iced::exit\(\)/);
    assert.match(code, /iced::Subscription::run_with\(key, __draki_command_stream\)/);
    assert.match(code, /SystemEvent::RouteChanged/);
    assert.match(code, /SystemEvent::ThemeChanged/);
    assert.match(code, /impl Drop for App \{\s*fn drop\(&mut self\) \{\s*self\.shutdown_lifecycle\(\);\s*\}\s*\}/);

    // Backwards-compatible surface preserved
    assert.match(code, /pub fn boot\(\) -> \(Self, iced::Task<AppMessage>\)/);
    assert.match(code, /pub fn run\(\) -> iced::Result/);
    assert.match(code, /pub fn settings\(\) -> iced::Settings/);
    assert.match(code, /pub fn fonts\(\) -> Vec<std::borrow::Cow<'static, \[u8\]>>/);
  });

  test("emits declarative draki.json window config into Iced AppBuilder::default and App::run", () => {
    const code = generateAppRouterRs(
      {
        appDir: "/tmp/app",
        layouts: [],
        parallelSlots: [],
        pages: [
          {
            segments: [],
            tsxPath: "/tmp/app/page.tsx",
            variantName: "Home",
            moduleName: "page_home",
            appMsgVariant: "PageHome",
            viewFnName: "view_page_home",
            params: [],
            layoutIndices: [],
            ir: {
              version: 1,
              kind: "page",
              source: "app/page.tsx",
              root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Hi" }] },
            },
          },
        ],
      },
      "/tmp/src/generated",
      {
        defaultTheme: "light",
        window: {
          title: "Iced Studio",
          width: 1360,
          height: 860,
          minWidth: 700,
          minHeight: 500,
          decorations: true,
          resizable: true,
          alwaysOnTop: false,
          transparentTitlebar: true,
          blurredBackground: false,
        },
      },
    );

    assert.match(code, /title: Some\("Iced Studio"\.to_string\(\)\)/);
    assert.match(code, /width: 1360\.0_f32/);
    assert.match(code, /height: 860\.0_f32/);
    assert.match(code, /min_size: Some\(\(700\.0_f32, 500\.0_f32\)\)/);
    assert.match(code, /decorations: true/);
    assert.match(code, /transparent_titlebar: true/);
    assert.match(code, /blurred_background: false/);
    assert.match(code, /transparent: window_cfg\.blurred_background/);
    assert.match(code, /pub fn run\(\) -> iced::Result/);
  });

  test("emits plugin_effect host PluginEvent dispatches, JSON notify, result routing, and sanitized identifiers across stateful, combined, and stateless pages", () => {
    const statefulDoc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/effects/page.tsx",
      local_states: [
        { id: "picked", kind: "string", initial: "" },
        { id: "shot", kind: "string", initial: "" },
        { id: "count", kind: "int", initial: 3 },
      ],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "opener",
                      command: "open_url",
                      args: [{ kind: "string", value: "https://draki.dev" }],
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Docs" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "notification",
                      command: "send",
                      args: [
                        { kind: "string", value: "Done" },
                        { kind: "state", field: "count" },
                      ],
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Notify" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "dialog",
                      command: "pick_file",
                      args: [],
                      target_field: "picked",
                    },
                    {
                      op: "plugin_effect",
                      plugin: "screenshot",
                      command: "capture_primary",
                      args: [],
                      target_field: "shot",
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Dialog & Capture" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "fs",
                      command: "file.read",
                      args: [{ kind: "string", value: "/tmp/a.txt" }],
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Read" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "rpc",
                      command: "ns:call",
                      args: [],
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Call" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [{ op: "widget_focus", target_id: "email.input" }],
                },
              },
              children: [{ kind: "text", value: "Focus Email" }],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(statefulDoc);
    assertValidRustSyntax(code);
    assert.match(
      code,
      /EmitPluginEvent\(\s*draki_runtime::PluginEvent,\s*Option<fn\(Option<String>\) -> Message>,?\s*\)/,
    );
    assert.match(code, /PluginResultPicked\(Option<String>\)/);
    assert.match(code, /PluginResultShot\(Option<String>\)/);
    assert.match(code, /PluginFsFileRead/);
    assert.match(code, /PluginRpcNsCall/);
    assert.match(code, /FocusEmailInput/);
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"opener",\s*"open_url",\s*"https:\/\/draki\.dev"\.to_string\(\),?\s*\)/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"notification",\s*"send",\s*format!\(\s*"\{\{\\"title\\":\{\},\\"body\\":\{\}\}\}",\s*super::__draki_json_string\("Done"\),\s*super::__draki_json_string\(&self\.count\.to_string\(\)\),?\s*\),?\s*\)/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"dialog",\s*"pick_file",\s*"\{\}"\.to_string\(\),?\s*\),\s*Some\(Message::PluginResultPicked\)/,
    );
    assert.match(
      code,
      /AppMessage::PageHome\(page_home::Message::EmitPluginEvent\(event, on_result\)\)/,
    );
    assert.match(code, /self\.pending_plugin_results\.push\(/);
    assert.match(code, /__draki_is_plugin_result_kind\(&event\.kind\)/);
    assert.match(code, /fn __draki_is_plugin_error_kind\(kind: &str\) -> bool/);
    assert.match(code, /__draki_is_plugin_error_kind\(&event\.kind\)/);
    assert.match(code, /__draki_parse_plugin_result_payload\(&event\.payload\)/);
    assert.match(code, /self\.notify_lifecycle_event\(&SystemEvent::Plugin\(event\)\)/);

    // Combined page (#[draki_model] + useUiState + plugin_effect) exercises router/helpers.ts combined arm!
    const combinedContract: RustContractSpec = {
      rsPath: "/tmp/app/page.rs",
      genTsPath: "/tmp/app/.draki/page.gen.ts",
      structName: "State",
      messageName: "Message",
      enums: [],
      fields: [{ name: "title", rustType: "String", tsType: "string", autoSet: true, autoToggle: false }],
      methods: [{ name: "save", kind: "action", params: [] }],
    };
    const combinedDoc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: [{ id: "picked", kind: "string", initial: "" }],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "combined_action",
                  actions: [
                    { kind: "contract_action", variant: "Save" },
                    {
                      kind: "local_action",
                      ops: [
                        {
                          op: "plugin_effect",
                          plugin: "dialog",
                          command: "pick_file",
                          args: [],
                          target_field: "picked",
                        },
                      ],
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Save & Pick" }],
            },
          },
        ],
      },
    };
    const combinedCode = emitSinglePageApp(combinedDoc, combinedContract);
    assertValidRustSyntax(combinedCode);
    assert.match(
      combinedCode,
      /AppMessage::PageHome\(\s*page_home_combined::Message::Ui\(\s*page_home_ui::UiMessage::EmitPluginEvent\(\s*event,\s*on_result,?\s*\),?\s*\),?\s*\)/,
    );
    assert.match(
      combinedCode,
      /AppMessage::PageHome\(\s*page_home_combined::Message::Ui\(cb\(val\)\),?\s*\)/,
    );
    assert.match(combinedCode, /Some\(UiMessage::PluginResultPicked\)/);

    // Non-Display Iced widget state kinds passed as pluginEffect string args must fail fast!
    for (const badState of [
      { id: "md", kind: "markdown_items" as const, source: "# hi" },
      { id: "qr", kind: "qr_data" as const, payload: "https://draki.dev" },
      { id: "cb", kind: "combo_box" as const, options: ["a"] },
      { id: "pg", kind: "pane_grid" as const, axis: "vertical" as const, ratio: 0.5, paneCount: 2 },
    ]) {
      const badDoc: IrDocument = {
        version: 1,
        kind: "page",
        source: "app/bad/page.tsx",
        local_states: [badState],
        root: {
          tag: "Button",
          props: {
            on_press: {
              kind: "local_action",
              ops: [
                {
                  op: "plugin_effect",
                  plugin: "custom",
                  command: "send",
                  args: [{ kind: "state", field: badState.id }],
                },
              ],
            },
          },
          children: [{ kind: "text", value: "Bad" }],
        },
      };
      assert.throws(
        () => emitSinglePageApp(badDoc),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          err.message.includes(badState.kind) &&
          err.message.includes("cannot be converted to a string effect argument"),
      );
    }

    // Stateless page (no local_states) with a plugin_effect still synthesizes an auto-state module!
    const statelessTree: AppIrTree = {
      appDir: "/tmp/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          tsxPath: "app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "app/page.tsx",
            root: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "opener",
                      command: "open_url",
                      args: [{ kind: "string", value: "https://draki.dev" }],
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Open" }],
            },
          },
        },
      ],
    };
    const statelessCode = formatRustCode(generateAppRouterRs(statelessTree, "/tmp/out"));
    assertValidRustSyntax(statelessCode);
    assert.match(statelessCode, /pub struct State \{\}/);
    assert.match(statelessCode, /PluginOpenerOpenUrl/);
    assert.match(
      statelessCode,
      /EmitPluginEvent\(\s*draki_runtime::PluginEvent,\s*Option<fn\(Option<String>\) -> Message>,?\s*\)/,
    );
  });

  test("default devtools: false emits zero DevTools overhead while supporting RouterMessage::Jump and AnimClock::effective", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Container",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Chart",
              props: {
                chart_spec: {
                  kind: "chart_spec",
                  chart_type: "line",
                  labels: ["Jan", "Feb"],
                  series: [
                    {
                      label: "Sales",
                      color: { r: 56, g: 189, b: 248 },
                      values: [10, 25],
                    },
                  ],
                  smooth: true,
                  show_grid: true,
                  show_axes: true,
                  show_legend: true,
                  show_tooltip: true,
                  animate: true,
                },
              },
              children: [],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    // Unconditional runtime upgrades
    assert.match(code, /RouterMessage::Jump\(index\) => self\.router\.jump_to_checked\(index\)\.did_navigate\(\)/);
    assert.match(code, /AnimClock::effective\(elapsed,\s*dark_t\)/);
    assert.match(code, /draki_runtime::anim_debug::is_anim_paused\(\)/);

    // Zero DevTools overhead when disabled
    assert.doesNotMatch(code, /DRAKI_DEVTOOLS_MANIFEST_JSON/);
    assert.doesNotMatch(code, /IcedDevTools/);
    assert.doesNotMatch(code, /DevToolsPoll/);
    assert.doesNotMatch(code, /DevToolsInput/);
    assert.doesNotMatch(code, /DevToolsFrame/);
    assert.doesNotMatch(code, /wrap_with_pointer_overlay/);
    assert.doesNotMatch(code, /record_iced_event/);
    assert.doesNotMatch(code, /capture_frame_task/);
    assert.doesNotMatch(code, /with_debug_id/);
    assert.doesNotMatch(code, /wrap_element/);
    assert.doesNotMatch(code, /maybe_explain/);
  });

  test("devtools: true emits manifest, IcedDevTools bridge, DrakiDebugChartProgram, wrap_element, maybe_explain, and DevToolsPoll across layouts and slots", () => {
    const linearCurve = Array.from({ length: 65 }, (_, i) => i / 64);
    const makeTree = (): AppIrTree => ({
      appDir: "/tmp/demo/app",
      layouts: [
        {
          segments: [],
          tsxPath: "/tmp/demo/app/layout.tsx",
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: ["inspector"],
          parallelSlotIndices: [0],
          ir: {
            version: 1,
            kind: "layout",
            source: "/tmp/demo/app/layout.tsx",
            window_title: [{ kind: "text", value: "DevTools Studio" }],
            root: {
              tag: "Row",
              props: {},
              children: [
                { kind: "node", node: { tag: "Slot", props: { name: { kind: "string", value: "children" } }, children: [] } },
                { kind: "node", node: { tag: "Slot", props: { name: { kind: "string", value: "inspector" } }, children: [] } },
              ],
            },
          },
        },
      ],
      parallelSlots: [
        {
          name: "inspector",
          fieldName: "inspector",
          pascalId: "Inspector",
          ownerLayoutIndex: 0,
          pages: [
            {
              segments: [],
              tsxPath: "/tmp/demo/app/@inspector/page.tsx",
              variantName: "Home",
              moduleName: "slot_inspector_home",
              appMsgVariant: "SlotInspectorHome",
              viewFnName: "view_slot_inspector_home",
              params: [],
              ir: {
                version: 1,
                kind: "page",
                source: "/tmp/demo/app/@inspector/page.tsx",
                root: {
                  tag: "Text",
                  props: {},
                  children: [{ kind: "text", value: "Inspector" }],
                },
              },
            },
          ],
          fallback: {
            tsxPath: "/tmp/demo/app/@inspector/default.tsx",
            moduleName: "slot_inspector_default",
            appMsgVariant: "SlotInspectorDefault",
            viewFnName: "view_slot_inspector_default",
            ir: {
              version: 1,
              kind: "page",
              source: "/tmp/demo/app/@inspector/default.tsx",
              root: {
                tag: "Text",
                props: {},
                children: [{ kind: "text", value: "Fallback" }],
              },
            },
          },
        },
      ],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/demo/app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/demo/app/page.tsx",
            local_states: [
              { id: "visible", kind: "bool", initial: true },
              { id: "items", kind: "string_list", initial: ["Alpha", "Beta"] },
            ],
            root: {
              tag: "Column",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Show",
                    props: { when: { kind: "state", path: ["visible"], source: "ui" } },
                    children: [
                      {
                        kind: "node",
                        node: {
                          tag: "Motion",
                          props: {
                            motion: {
                              kind: "motion",
                              initial: { x: 0, y: 12, scale: 0.95 },
                              animate: { x: 0, y: 0, scale: 1 },
                              duration: 0.4,
                              delay: 0,
                              repeat: 0,
                              repeat_type: "loop",
                              curve: linearCurve,
                            },
                          },
                          children: [
                            {
                              kind: "node",
                              node: {
                                tag: "Chart",
                                props: {
                                  chart_spec: {
                                    kind: "chart_spec",
                                    chart_type: "bar",
                                    labels: ["Q1", "Q2"],
                                    series: [
                                      {
                                        label: "ARR",
                                        color: { r: 99, g: 102, b: 241 },
                                        values: [120, 180],
                                      },
                                    ],
                                    smooth: false,
                                    show_grid: true,
                                    show_axes: true,
                                    show_legend: true,
                                    show_tooltip: true,
                                    animate: true,
                                  },
                                },
                                children: [],
                              },
                            },
                          ],
                        },
                      },
                    ],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "For",
                    props: { each: { kind: "state", path: ["items"], source: "ui" } },
                    children: [
                      {
                        kind: "node",
                        node: {
                          tag: "Text",
                          props: {},
                          children: [{ kind: "loop_item", var_name: "item", path: [] }],
                        },
                      },
                    ],
                  },
                },
              ],
            },
          },
        },
      ],
    });

    const code = formatRustCode(
      generateAppRouterRs(makeTree(), "/tmp/demo/src/generated", "dark", {
        devtools: true,
        projectDir: "/tmp/demo",
      }),
    );

    assert.match(code, /const DRAKI_DEVTOOLS_MANIFEST_JSON: &str =/);
    assert.match(code, /devtools: draki_iced_core::devtools::IcedDevTools/);
    assert.match(code, /draki_iced_core::devtools::IcedDevTools::new\(\s*&initial_title,\s*DRAKI_DEVTOOLS_MANIFEST_JSON,?\s*\)/);
    assert.match(code, /AppMessage::DevToolsPoll/);
    assert.match(code, /DevToolsInput\(iced::Event\)/);
    assert.match(code, /DevToolsFrame\(iced::window::Screenshot\)/);
    assert.match(code, /self\.devtools\.poll_subscription\(\|\| AppMessage::DevToolsPoll\)/);
    assert.match(code, /draki_runtime::anim_debug::anim_scrub_secs\(\)\.is_some\(\)/);
    assert.match(code, /draki_iced_core::recorder::needs_overlay_redraw\(/);
    assert.match(code, /draki_iced_core::recorder::record_iced_event\(/);
    assert.match(code, /draki_iced_core::recorder::record_screenshot\(/);
    assert.match(code, /draki_iced_core::recorder::capture_frame_task\(/);
    assert.match(code, /draki_iced_core::recorder::should_capture_next_frame\(/);
    assert.match(code, /draki_iced_core::recorder::wrap_with_pointer_overlay\(/);
    assert.match(code, /self\.devtools\.hub\(\)\.drain_commands\(\)/);
    assert.match(code, /draki_iced_core::devtools::map_command\(cmd\)/);
    assert.match(code, /self\.devtools\.hub\(\)\.record_action\(/);
    assert.match(code, /self\.sync_devtools\(\)/);
    assert.match(code, /draki_iced_core::devtools::maybe_explain\(root_el,\s*devtools_hub\)/);
    assertValidRustSyntax(code);
    assert.match(code, /\.with_debug_id\(\s*"page:Home#3"\s*\)/);
    assert.match(code, /draki_iced_core::devtools::wrap_element\(/);
    assert.match(code, /devtools_hub: &'a draki_iced_core::draki_devtools::DevToolsHub/);

    // Verify Slot / Show / For structural wrappers are NOT passed to wrap_element.
    assert.doesNotMatch(code, /wrap_element\(\s*iced::Element::from\(children\)/);
    assert.doesNotMatch(code, /wrap_element\(\s*iced::Element::from\(inspector\)/);
    assert.doesNotMatch(code, /wrap_element\([^)]*"page:Home#1"/); // Show node
    assert.doesNotMatch(code, /wrap_element\([^)]*"page:Home#4"/); // For node

    // Verify manifest JSON embedded in constant is valid and reflects engine/routes/charts/motions.
    const manifestMatch = code.match(/const DRAKI_DEVTOOLS_MANIFEST_JSON: &str =\s*("[\s\S]*?");/);
    assert.ok(manifestMatch, "DRAKI_DEVTOOLS_MANIFEST_JSON string literal must exist");
    const manifest = JSON.parse(JSON.parse(manifestMatch[1]!)) as {
      version: number;
      engine: string;
      routes: Array<{ pattern: string; layoutIds: string[]; slots: string[] }>;
      motions: Array<{ nodeId: string }>;
      charts: Array<{ nodeId: string; chartType: string }>;
    };
    assert.equal(manifest.version, 1);
    assert.equal(manifest.engine, "iced");
    assert.equal(manifest.routes[0]?.pattern, "/");
    assert.deepEqual(manifest.routes[0]?.layoutIds, ["Root"]);
    assert.deepEqual(manifest.routes[0]?.slots, ["inspector"]);
    assert.equal(manifest.motions[0]?.nodeId, "page:Home#2");
    assert.equal(manifest.charts[0]?.nodeId, "page:Home#3");
    assert.equal(manifest.charts[0]?.chartType, "bar");

    // Verify `iced()` target respects both `ctx.devtools` and `options.devtools`.
    const viaCtx = iced({ outDir: "./src/generated", format: false }).emitAppRouter(makeTree(), {
      projectDir: "/tmp/demo",
      devtools: true,
    });
    assert.match(String(viaCtx[0]!.content), /DRAKI_DEVTOOLS_MANIFEST_JSON/);

    const viaOptOverride = iced({
      outDir: "./src/generated",
      format: false,
      devtools: false,
    }).emitAppRouter(makeTree(), {
      projectDir: "/tmp/demo",
      devtools: true,
    });
    assert.doesNotMatch(String(viaOptOverride[0]!.content), /DRAKI_DEVTOOLS_MANIFEST_JSON/);
  });

  test("emits Iced 0.14 RichText, nested Span styles, monospace font, decorated Text, and per-side Container borders", () => {
    const doc: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: [{ id: "count", kind: "int", initial: 1 }],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Container",
              props: {
                border_left: { kind: "number", value: 4 },
                border_color: { kind: "color", r: 212, g: 212, b: 216 },
                width: { kind: "length", mode: "fill" },
              },
              dark: {
                props: {
                  border_color: { kind: "color", r: 63, g: 63, b: 70 },
                },
              },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "RichText",
                    props: {
                      size: { kind: "number", value: 15 },
                      font_family: { kind: "string", value: "__monospace__" },
                    },
                    children: [
                      { kind: "text", value: "Count: " },
                      {
                        kind: "node",
                        node: {
                          tag: "Span",
                          props: {
                            weight: { kind: "string", value: "bold" },
                            color: { kind: "color", r: 215, g: 58, b: 73 },
                            underline: { kind: "boolean", value: true },
                            href: { kind: "string", value: "/" },
                          },
                          dark: {
                            props: {
                              color: { kind: "color", r: 249, g: 117, b: 131 },
                            },
                          },
                          children: [{ kind: "state", path: ["count"], source: "ui" }],
                        },
                      },
                    ],
                  },
                },
              ],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Text",
              props: {
                strikethrough: { kind: "boolean", value: true },
              },
              children: [{ kind: "text", value: "Deprecated" }],
            },
          },
        ],
      },
    };

    const code = emitSinglePageApp(doc);
    assertValidRustSyntax(code);

    // Per-side left border bar (4px) with dark/light color switch, without full-box iced::Border
    assert.ok(code.includes("iced::widget::Stack::new()"));
    assert.match(code, /width\(iced::Length::Fixed\(4\.0_f32\)\)/);
    assert.match(
      code,
      /if theme\.extended_palette\(\)\.is_dark\s*\{\s*iced::Color::from_rgb8\(63, 63, 70\)\s*\}\s*else\s*\{\s*iced::Color::from_rgb8\(212, 212, 216\)\s*\}/,
    );
    assert.doesNotMatch(code, /iced::Border\s*\{/);

    // Bold Span inside monospace RichText preserves Family::Monospace alongside Weight::Bold
    assert.match(
      code,
      /iced::Font\s*\{\s*family:\s*iced::font::Family::Monospace,\s*weight:\s*iced::font::Weight::Bold,\s*\.\.iced::Font::DEFAULT\s*\}/,
    );
    assert.match(
      code,
      /\.color\(\s*if theme_mode\.is_dark\(\)\s*\{\s*iced::Color::from_rgb8\(249, 117, 131\)\s*\}\s*else\s*\{\s*iced::Color::from_rgb8\(215, 58, 73\)\s*\}\s*\)/,
    );
    assert.ok(code.includes(".underline(true)"));
    assert.ok(code.includes(".link(0usize)"));
    assert.match(
      code,
      /\.on_link_click\(move \|__draki_link_idx: usize\| match __draki_link_idx \{\s*0usize => RouteEvent::Router\(RouterMessage::Push\(Location::parse\("\/"\)\)\),\s*_ => RouteEvent::Noop,?\s*\}\)/,
    );

    // Decorated <Text strikethrough> lowers via emitDecoratedTextAsRich
    assert.match(
      code,
      /iced::widget::rich_text::<\(\), _, _, _>\(\s*vec!\[\s*iced::widget::span\("Deprecated"\)\s*\.strikethrough\(true\),?\s*\],?\s*\)/,
    );
  });

  test("rejects broken Iced <Span href> and emits Span bg/border/padding, dark-only bg, and all per-side borders", () => {
    assert.throws(
      () =>
        emitSinglePageApp({
          version: 1,
          kind: "page",
          source: "app/page.tsx",
          root: {
            tag: "RichText",
            props: {},
            children: [
              {
                kind: "node",
                node: {
                  tag: "Span",
                  props: { href: { kind: "string", value: "/broken" } },
                  children: [{ kind: "text", value: "Broken" }],
                },
              },
            ],
          },
        }),
      (err) =>
        err instanceof StaticEvalError &&
        err.tag === "Span" &&
        err.prop === "href" &&
        /does not match any route/.test(err.message),
    );

    const code = emitSinglePageApp({
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      root: {
        tag: "Container",
        props: {
          border_top: { kind: "number", value: 2 },
          border_right: { kind: "number", value: 3 },
          border_bottom: { kind: "number", value: 1 },
          border_color: { kind: "color", r: 200, g: 200, b: 200 },
        },
        children: [
          {
            kind: "node",
            node: {
              tag: "RichText",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Span",
                    props: {
                      padding: { kind: "padding", top: 1, right: 5, bottom: 1, left: 5 },
                      radius: { kind: "number", value: 4 },
                      border_width: { kind: "number", value: 1 },
                    },
                    dark: {
                      props: {
                        bg: { kind: "color", r: 38, g: 38, b: 38 },
                        border_color: { kind: "color", r: 82, g: 82, b: 82 },
                      },
                    },
                    children: [{ kind: "text", value: "code" }],
                  },
                },
              ],
            },
          },
        ],
      },
    });
    assertValidRustSyntax(code);
    assert.ok(code.includes(".background_maybe("));
    assert.ok(code.includes(".padding([1.0_f32, 5.0_f32])"));
    assert.ok(code.includes("iced::alignment::Horizontal::Right"));
    assert.ok(code.includes("height(iced::Length::Fixed(2.0_f32))"));
    assert.ok(code.includes("height(iced::Length::Fixed(1.0_f32))"));
  });

  test("emits Iced multi-window daemon, SecondaryWindowState, targeted commands, and all multi-window JSON payloads", () => {
    const code = emitSinglePageApp({
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: [
        { id: "status", kind: "string", initial: "" },
        { id: "target_label", kind: "string", initial: "inspector" },
        { id: "win_width", kind: "int", initial: 640 },
        { id: "win_height", kind: "int", initial: 480 },
        { id: "pinned", kind: "bool", initial: true },
      ],
      root: {
        tag: "Column",
        props: {},
        children: [
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "multi-window",
                      command: "open",
                      args: [
                        { kind: "state", field: "target_label" },
                        { kind: "string", value: "/inspector" },
                        { kind: "string", value: "Inspector" },
                        { kind: "state", field: "win_width" },
                        { kind: "state", field: "win_height" },
                        { kind: "boolean", value: true },
                        { kind: "boolean", value: true },
                        { kind: "state", field: "pinned" },
                        { kind: "boolean", value: true },
                      ],
                      target_field: "status",
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Open" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "multi-window",
                      command: "navigate",
                      args: [
                        { kind: "state", field: "target_label" },
                        { kind: "string", value: "/settings" },
                      ],
                      target_field: "status",
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Navigate" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "multi-window",
                      command: "set_title",
                      args: [
                        { kind: "state", field: "target_label" },
                        { kind: "string", value: "Renamed" },
                      ],
                      target_field: "status",
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "SetTitle" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "multi-window",
                      command: "set_size",
                      args: [
                        { kind: "state", field: "target_label" },
                        { kind: "state", field: "win_width" },
                        { kind: "state", field: "win_height" },
                      ],
                      target_field: "status",
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "SetSize" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "multi-window",
                      command: "broadcast",
                      args: [
                        { kind: "string", value: "main" },
                        { kind: "string", value: "sync" },
                        { kind: "state", field: "status" },
                      ],
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Broadcast" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "multi-window",
                      command: "send_message",
                      args: [
                        { kind: "string", value: "main" },
                        { kind: "state", field: "target_label" },
                        { kind: "string", value: "ping" },
                        { kind: "state", field: "status" },
                      ],
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Send" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "multi-window",
                      command: "close",
                      args: [{ kind: "state", field: "target_label" }],
                      target_field: "status",
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Close" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "multi-window",
                      command: "close_all",
                      args: [],
                      target_field: "status",
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "CloseAll" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "multi-window",
                      command: "focus",
                      args: [{ kind: "state", field: "target_label" }],
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Focus" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "multi-window",
                      command: "list",
                      args: [],
                      target_field: "status",
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "List" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action",
                  ops: [
                    {
                      op: "plugin_effect",
                      plugin: "multi-window",
                      command: "count",
                      args: [],
                      target_field: "status",
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Count" }],
            },
          },
        ],
      },
    });
    assertValidRustSyntax(code);
    assert.ok(code.includes("pub struct SecondaryWindowState"));
    assert.ok(code.includes("iced::daemon("));
    assert.ok(code.includes("App::view_for_window"));
    assert.ok(code.includes("App::title_for_window"));
    assert.ok(code.includes("App::theme_for_window"));
    assert.ok(code.includes("pub fn window_id(&self, label: &str) -> Option<iced::window::Id>"));
    assert.ok(code.includes("WindowMessage(iced::window::Id, Box<AppMessage>)"));
    assert.ok(code.includes("WindowClosed(iced::window::Id)"));
    assert.ok(code.includes("WindowFocused(iced::window::Id)"));
    assert.ok(code.includes("WindowCommand::Open(opts)"));
    assert.ok(code.includes("WindowCommand::Target { label, command }"));
    assert.ok(code.includes("WindowCommand::NavigateWindow { label, location }"));

    // Verify exact per-command PluginEvent construction and result callback binding.
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"open",\s*format!\(\s*"\{\{\\"label\\":\{\},\\"route\\":\{\},\\"title\\":\{\},\\"width\\":\{\},\\"height\\":\{\},\\"decorations\\":\{\},\\"resizable\\":\{\},\\"alwaysOnTop\\":\{\},\\"focusIfExists\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),\s*super::__draki_json_string\("\/inspector"\),\s*super::__draki_json_string\("Inspector"\),\s*self\.win_width,\s*self\.win_height,\s*true,\s*true,\s*self\.pinned,\s*true,?\s*\),?\s*\),\s*Some\(Message::PluginResultStatus\)/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"navigate",\s*format!\(\s*"\{\{\\"label\\":\{\},\\"route\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),\s*super::__draki_json_string\("\/settings"\),?\s*\),?\s*\),\s*Some\(Message::PluginResultStatus\)/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"set_title",\s*format!\(\s*"\{\{\\"label\\":\{\},\\"title\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),\s*super::__draki_json_string\("Renamed"\),?\s*\),?\s*\),\s*Some\(Message::PluginResultStatus\)/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"set_size",\s*format!\(\s*"\{\{\\"label\\":\{\},\\"width\\":\{\},\\"height\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),\s*self\.win_width,\s*self\.win_height,?\s*\),?\s*\),\s*Some\(Message::PluginResultStatus\)/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"broadcast",\s*format!\(\s*"\{\{\\"from\\":\{\},\\"topic\\":\{\},\\"payload\\":\{\}\}\}",\s*super::__draki_json_string\("main"\),\s*super::__draki_json_string\("sync"\),\s*super::__draki_json_string\(&self\.status\),?\s*\),?\s*\),\s*None/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"send_message",\s*format!\(\s*"\{\{\\"from\\":\{\},\\"to\\":\{\},\\"topic\\":\{\},\\"payload\\":\{\}\}\}",\s*super::__draki_json_string\("main"\),\s*super::__draki_json_string\(&self\.target_label\),\s*super::__draki_json_string\("ping"\),\s*super::__draki_json_string\(&self\.status\),?\s*\),?\s*\),\s*None/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"close",\s*self\.target_label\.clone\(\),?\s*\),\s*Some\(Message::PluginResultStatus\)/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"close_all",\s*String::new\(\),?\s*\),\s*Some\(Message::PluginResultStatus\)/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"focus",\s*self\.target_label\.clone\(\),?\s*\),\s*None/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"list",\s*String::new\(\),?\s*\),\s*Some\(Message::PluginResultStatus\)/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"count",\s*String::new\(\),?\s*\),\s*Some\(Message::PluginResultStatus\)/,
    );
  });

  test("emits catch-all, optional catch-all, specificity order, route groups, boundary files, useRoute boundary controls, and guarded router dispatch", () => {
    const tree: AppIrTree = {
      appDir: "/tmp/adv-app",
      layouts: [
        {
          segments: [],
          fsSegments: [],
          tsxPath: "/tmp/adv-app/layout.tsx",
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: [],
          parallelSlotIndices: [],
          ir: {
            version: 1,
            kind: "layout",
            source: "/tmp/adv-app/layout.tsx",
            root: {
              tag: "Column",
              props: {},
              children: [{ kind: "node", node: { tag: "Slot", props: { name: { kind: "string", value: "children" } }, children: [] } }],
            },
          },
        },
        {
          segments: [],
          fsSegments: [{ kind: "group", name: "marketing" }],
          tsxPath: "/tmp/adv-app/(marketing)/layout.tsx",
          moduleName: "layout_group_marketing",
          fieldName: "group_marketing",
          appMsgVariant: "LayoutGroupMarketing",
          viewFnName: "view_layout_group_marketing",
          params: [],
          slotNames: [],
          parallelSlotIndices: [],
          ir: {
            version: 1,
            kind: "layout",
            source: "/tmp/adv-app/(marketing)/layout.tsx",
            root: {
              tag: "Container",
              props: {},
              children: [{ kind: "node", node: { tag: "Slot", props: { name: { kind: "string", value: "children" } }, children: [] } }],
            },
          },
        },
      ],
      parallelSlots: [],
      notFoundEntries: [
        {
          kind: "not_found",
          segments: [],
          fsSegments: [],
          tsxPath: "/tmp/adv-app/not-found.tsx",
          moduleName: "not_found_root",
          fieldName: "not_found_root",
          appMsgVariant: "NotFoundRoot",
          viewFnName: "view_not_found_root",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-app/not-found.tsx",
            root: {
              tag: "Text",
              props: {},
              children: [{ kind: "text", value: "Custom Root 404" }],
            },
          },
        },
        {
          kind: "not_found",
          segments: [{ kind: "static", name: "docs" }],
          fsSegments: [{ kind: "static", name: "docs" }],
          tsxPath: "/tmp/adv-app/docs/not-found.tsx",
          moduleName: "not_found_docs",
          fieldName: "not_found_docs",
          appMsgVariant: "NotFoundDocs",
          viewFnName: "view_not_found_docs",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-app/docs/not-found.tsx",
            root: {
              tag: "Text",
              props: {},
              children: [{ kind: "text", value: "Docs 404" }],
            },
          },
        },
      ],
      loadingEntries: [
        {
          kind: "loading",
          segments: [{ kind: "static", name: "docs" }],
          fsSegments: [{ kind: "static", name: "docs" }],
          tsxPath: "/tmp/adv-app/docs/loading.tsx",
          moduleName: "loading_docs",
          fieldName: "loading_docs",
          appMsgVariant: "LoadingDocs",
          viewFnName: "view_loading_docs",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-app/docs/loading.tsx",
            root: {
              tag: "Text",
              props: {},
              children: [{ kind: "text", value: "Loading docs..." }],
            },
          },
        },
      ],
      errorEntries: [
        {
          kind: "error",
          segments: [{ kind: "static", name: "docs" }],
          fsSegments: [{ kind: "static", name: "docs" }],
          tsxPath: "/tmp/adv-app/docs/error.tsx",
          moduleName: "error_docs",
          fieldName: "error_docs",
          appMsgVariant: "ErrorDocs",
          viewFnName: "view_error_docs",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-app/docs/error.tsx",
            local_states: [{ id: "retries", kind: "int", initial: 0 }],
            root: {
              tag: "Column",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Text",
                    props: {},
                    children: [{ kind: "route_error_message" }],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Button",
                    props: { on_press: { kind: "router_action", action: "clear_error" } },
                    children: [{ kind: "text", value: "Retry" }],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Button",
                    props: {
                      on_press: { kind: "local_action", ops: [{ op: "inc", field: "retries", by: 1 }] },
                    },
                    children: [{ kind: "state", path: ["retries"], source: "ui" }],
                  },
                },
              ],
            },
          },
        },
      ],
      pages: [
        {
          segments: [{ kind: "static", name: "about" }],
          fsSegments: [
            { kind: "group", name: "marketing" },
            { kind: "static", name: "about" },
          ],
          tsxPath: "/tmp/adv-app/(marketing)/about/page.tsx",
          variantName: "About",
          moduleName: "page_about",
          appMsgVariant: "PageAbout",
          viewFnName: "view_page_about",
          params: [],
          layoutIndices: [0, 1],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-app/(marketing)/about/page.tsx",
            root: {
              tag: "Column",
              props: {},
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Show",
                    props: { when: { kind: "route_is_loading" } },
                    children: [{ kind: "node", node: { tag: "Text", props: {}, children: [{ kind: "text", value: "Busy" }] } }],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Button",
                    props: { on_press: { kind: "router_action", action: "set_loading", value: true } },
                    children: [{ kind: "text", value: "Load" }],
                  },
                },
                {
                  kind: "node",
                  node: {
                    tag: "Button",
                    props: {
                      on_press: { kind: "router_action", action: "set_error", message: "Boom" },
                    },
                    children: [{ kind: "text", value: "Trigger Error" }],
                  },
                },
              ],
            },
          },
        },
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "optional_catch_all", name: "slug" },
          ],
          fsSegments: [
            { kind: "static", name: "docs" },
            { kind: "optional_catch_all", name: "slug" },
          ],
          tsxPath: "/tmp/adv-app/docs/[[...slug]]/page.tsx",
          variantName: "DocsOptionalCatchAllSlug",
          moduleName: "page_docs_optional_catch_all_slug",
          appMsgVariant: "PageDocsOptionalCatchAllSlug",
          viewFnName: "view_page_docs_optional_catch_all_slug",
          params: ["slug"],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-app/docs/[[...slug]]/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "slug" }] },
          },
        },
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "catch_all", name: "slug" },
          ],
          fsSegments: [
            { kind: "static", name: "docs" },
            { kind: "catch_all", name: "slug" },
          ],
          tsxPath: "/tmp/adv-app/docs/[...slug]/page.tsx",
          variantName: "DocsCatchAllSlug",
          moduleName: "page_docs_catch_all_slug",
          appMsgVariant: "PageDocsCatchAllSlug",
          viewFnName: "view_page_docs_catch_all_slug",
          params: ["slug"],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-app/docs/[...slug]/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "slug" }] },
          },
        },
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "dynamic", name: "slug" },
          ],
          fsSegments: [
            { kind: "static", name: "docs" },
            { kind: "dynamic", name: "slug" },
          ],
          tsxPath: "/tmp/adv-app/docs/[slug]/page.tsx",
          variantName: "DocsSlug",
          moduleName: "page_docs_slug",
          appMsgVariant: "PageDocsSlug",
          viewFnName: "view_page_docs_slug",
          params: ["slug"],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-app/docs/[slug]/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "slug" }] },
          },
        },
        {
          segments: [
            { kind: "static", name: "docs" },
            { kind: "static", name: "intro" },
          ],
          fsSegments: [
            { kind: "static", name: "docs" },
            { kind: "static", name: "intro" },
          ],
          tsxPath: "/tmp/adv-app/docs/intro/page.tsx",
          variantName: "DocsIntro",
          moduleName: "page_docs_intro",
          appMsgVariant: "PageDocsIntro",
          viewFnName: "view_page_docs_intro",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-app/docs/intro/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Intro" }] },
          },
        },
      ],
    };

    const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out"));
    assertValidRustSyntax(code);

    // Route matching specificity order: static > dynamic > catch_all > optional_catch_all
    const idxIntro = code.indexOf("return Some(Route::DocsIntro)");
    const idxDyn = code.indexOf("return Some(Route::DocsSlug");
    const idxCatchAll = code.indexOf("return Some(Route::DocsCatchAllSlug");
    const idxOptCatchAll = code.indexOf("return Some(Route::DocsOptionalCatchAllSlug");
    assert.ok(idxIntro > 0 && idxDyn > idxIntro && idxCatchAll > idxDyn && idxOptCatchAll > idxCatchAll);

    // Exact catch-all vs optional catch-all match predicates (1+ vs 0+ segments)
    assert.match(
      code,
      /if segments\.len\(\) > 1\s*&&\s*segments\[0\] == "docs"[\s\S]*?return Some\(Route::DocsCatchAllSlug\s*\{\s*slug:\s*segments\[1\.\.\]\.join\("\/"\),?\s*\}\)/,
    );
    assert.match(
      code,
      /if !segments\.is_empty\(\)\s*&&\s*segments\[0\] == "docs"[\s\S]*?return Some\(Route::DocsOptionalCatchAllSlug\s*\{\s*slug:\s*segments\[1\.\.\]\.join\("\/"\),?\s*\}\)/,
    );

    // Optional catch-all to_pathname omits trailing slash when empty
    assert.match(code, /if __draki_rest\.is_empty\(\)\s*\{\s*"\/docs"\.to_string\(\)/);

    // Route group layout wraps About only; DocsIntro gets docs error > loading boundaries, not marketing layout
    const surfaceFnStart = code.indexOf("fn render_surface");
    const viewFnStart = code.indexOf("pub fn view(");
    const surfaceFnBlock = code.slice(surfaceFnStart, viewFnStart);
    const aboutArm = surfaceFnBlock.match(/PageState::About\s*=>[\s\S]*?PageState::DocsOptionalCatchAllSlug/);
    assert.ok(aboutArm);
    assert.ok(aboutArm[0].includes("view_layout_group_marketing("));
    assert.ok(!aboutArm[0].includes("view_error_docs("));
    assert.ok(!aboutArm[0].includes("view_loading_docs("));

    const docsIntroArm = surfaceFnBlock.match(/PageState::DocsIntro\s*=>[\s\S]*$/);
    assert.ok(docsIntroArm);
    assert.ok(!docsIntroArm[0].includes("view_layout_group_marketing("));
    assert.match(
      docsIntroArm[0],
      /if router\.error\(\)\.is_some\(\)\s*\{[\s\S]*?view_error_docs\([\s\S]*?\}\s*else if router\.is_loading\(\)\s*\{[\s\S]*?view_loading_docs\(/,
    );

    // render_not_found checks scoped docs boundary before root fallback
    const renderNotFoundBlock = code.slice(code.indexOf("fn render_not_found"), surfaceFnStart);
    const nfDocsIdx = renderNotFoundBlock.indexOf("view_not_found_docs(");
    const nfRootIdx = renderNotFoundBlock.indexOf("view_not_found_root(");
    assert.ok(nfDocsIdx > 0 && nfRootIdx > nfDocsIdx);
    assert.match(renderNotFoundBlock, /!segments\.is_empty\(\)\s*&&\s*segments\[0\] == "docs"/);

    // Boundary local state & useRoute() controls
    assert.ok(code.includes("pub boundaries: BoundaryStates"));
    assert.match(code, /self\s*\.boundaries\s*\.error_docs\s*\.update\(/);
    assert.ok(code.includes("router.current_route::<Route>().is_none()"));
    assert.ok(code.includes('router.error().unwrap_or("")'));
    assert.ok(code.includes("router.is_loading()"));
    assert.match(code, /RouteEvent::Router\(\s*RouterMessage::ClearError\s*\)/);
    assert.match(code, /RouteEvent::Router\(\s*RouterMessage::SetLoading\(true\)\s*\)/);
    assert.match(
      code,
      /RouteEvent::Router\(\s*RouterMessage::SetError\(\s*Some\("Boom"\.to_string\(\)\),?\s*\),?\s*\)/,
    );

    // Guard-checked navigation (including history ops) + boundary RouterMessage handler bodies & re-exports
    assert.ok(code.includes("self.router.navigate_checked(loc).did_navigate()"));
    assert.ok(code.includes("self.router.replace_checked(loc).did_navigate()"));
    assert.ok(code.includes("self.router.back_checked().did_navigate()"));
    assert.ok(code.includes("self.router.forward_checked().did_navigate()"));
    assert.ok(code.includes("self.router.jump_to_checked(index).did_navigate()"));
    assert.ok(code.includes("std::convert::Infallible"));
    assert.ok(!renderNotFoundBlock.includes("unreachable!()"));
    assert.match(
      code,
      /RouterMessage::SetLoading\(loading\)\s*=>\s*\{\s*self\.router\.set_loading\(loading\);\s*false\s*\}/,
    );
    assert.match(
      code,
      /RouterMessage::SetError\(err\)\s*=>\s*\{\s*self\.router\.set_error\(err\);\s*false\s*\}/,
    );
    assert.match(
      code,
      /RouterMessage::ClearError\s*=>\s*\{\s*self\.router\.clear_error\(\);\s*false\s*\}/,
    );
    assert.match(
      code,
      /pub use draki_runtime::\{[\s\S]*\bGuardDecision\b[\s\S]*\bNavigationResult\b[\s\S]*\bRouteGuard\b[\s\S]*\};/,
    );
  });

  test("emits Iced root optional catch-all, dynamic-prefix catch-all, parameterized not-found, SetError(None), built-in 404, and omits BoundaryStates when stateless", () => {
    const tree: AppIrTree = {
      appDir: "/tmp/adv-edge",
      layouts: [],
      parallelSlots: [],
      notFoundEntries: [
        {
          kind: "not_found",
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          tsxPath: "/tmp/adv-edge/orgs/[org]/not-found.tsx",
          moduleName: "not_found_orgs_org",
          fieldName: "not_found_orgs_org",
          appMsgVariant: "NotFoundOrgsOrg",
          viewFnName: "view_not_found_orgs_org",
          params: ["org"],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-edge/orgs/[org]/not-found.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "org" }] },
          },
        },
      ],
      pages: [
        {
          segments: [{ kind: "optional_catch_all", name: "slug" }],
          tsxPath: "/tmp/adv-edge/[[...slug]]/page.tsx",
          variantName: "OptionalCatchAllSlug",
          moduleName: "page_optional_catch_all_slug",
          appMsgVariant: "PageOptionalCatchAllSlug",
          viewFnName: "view_page_optional_catch_all_slug",
          params: ["slug"],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-edge/[[...slug]]/page.tsx",
            root: {
              tag: "Button",
              props: { on_press: { kind: "router_action", action: "set_error", message: null } },
              children: [{ kind: "param", name: "slug" }],
            },
          },
        },
        {
          segments: [
            { kind: "dynamic", name: "org" },
            { kind: "catch_all", name: "path" },
          ],
          tsxPath: "/tmp/adv-edge/[org]/[...path]/page.tsx",
          variantName: "OrgCatchAllPath",
          moduleName: "page_org_catch_all_path",
          appMsgVariant: "PageOrgCatchAllPath",
          viewFnName: "view_page_org_catch_all_path",
          params: ["org", "path"],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/adv-edge/[org]/[...path]/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "path" }] },
          },
        },
      ],
    };

    const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out-edge"));
    assertValidRustSyntax(code);
    assert.ok(!code.includes("struct BoundaryStates"));
    assert.match(code, /RouteEvent::Router\(\s*RouterMessage::SetError\(None\)\s*\)/);
    assert.match(code, /if __draki_rest\.is_empty\(\)\s*\{\s*"\/"\.to_string\(\)/);
    assert.match(code, /format!\("\/\{\}\/\{\}", org, __draki_rest\)/);
    const renderNotFound = code.slice(code.indexOf("fn render_not_found"), code.indexOf("pub fn view("));
    assert.match(renderNotFound, /let org = segments\[1\];/);
    assert.ok(renderNotFound.includes("NotFoundOrgsOrgParams { org }"));
    assert.ok(renderNotFound.includes("404 — Page Not Found"));
  });

  test("prioritizes static not-found prefix over deeper dynamic not-found prefix and supports zero-not-found fallback", () => {
    const tree: AppIrTree = {
      appDir: "/tmp/nf-spec",
      layouts: [],
      parallelSlots: [],
      notFoundEntries: [
        {
          kind: "not_found",
          segments: [
            { kind: "dynamic", name: "org" },
            { kind: "dynamic", name: "repo" },
          ],
          tsxPath: "/tmp/nf-spec/[org]/[repo]/not-found.tsx",
          moduleName: "not_found_org_repo",
          fieldName: "not_found_org_repo",
          appMsgVariant: "NotFoundOrgRepo",
          viewFnName: "view_not_found_org_repo",
          params: ["org", "repo"],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/nf-spec/[org]/[repo]/not-found.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "param", name: "org" }] },
          },
        },
        {
          kind: "not_found",
          segments: [{ kind: "static", name: "docs" }],
          tsxPath: "/tmp/nf-spec/docs/not-found.tsx",
          moduleName: "not_found_docs",
          fieldName: "not_found_docs",
          appMsgVariant: "NotFoundDocs",
          viewFnName: "view_not_found_docs",
          params: [],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/nf-spec/docs/not-found.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Docs 404" }] },
          },
        },
      ],
      pages: [
        {
          segments: [],
          tsxPath: "/tmp/nf-spec/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          ir: {
            version: 1,
            kind: "page",
            source: "/tmp/nf-spec/page.tsx",
            root: { tag: "Text", props: {}, children: [{ kind: "text", value: "Home" }] },
          },
        },
      ],
    };

    const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out-nf-spec"));
    assertValidRustSyntax(code);
    const nfBlock = code.slice(code.indexOf("fn render_not_found"), code.indexOf("pub fn view("));
    const docsIdx = nfBlock.indexOf("view_not_found_docs(");
    const orgRepoIdx = nfBlock.indexOf("view_not_found_org_repo(");
    assert.ok(docsIdx > 0 && orgRepoIdx > docsIdx, "static docs not-found must precede [org]/[repo] not-found");

    // Zero notFoundEntries falls back cleanly to built-in 404 view.
    const emptyNfCode = formatRustCode(
      generateAppRouterRs({ ...tree, notFoundEntries: [] }, "/tmp/out-nf-empty"),
    );
    assertValidRustSyntax(emptyNfCode);
    assert.ok(emptyNfCode.includes("404 — Page Not Found"));
  });

  test("emits platform-portable Iced in-app shortcuts with LIFO precedence, input focus probes, and zero-shortcut omission", () => {
    const layoutEval = runWithEvalContext({}, (ctx) => {
      const [sidebarOpen, setSidebarOpen] = useUiState(true, "sidebarOpen");
      const theme = useTheme();
      const route = useRoute();
      useShortcuts({
        "CmdOrCtrl+B": setSidebarOpen.toggle,
        "CmdOrCtrl+Shift+D": theme.toggle,
        "Alt+2": route.push("/settings"),
      });
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Text, { children: sidebarOpen.select("open", "closed") }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/layout.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root,
      };
    });

    const homeEval = runWithEvalContext({}, (ctx) => {
      const [count, setCount] = useUiState(0, "count");
      const [modalOpen, setModalOpen] = useUiState(false, "modalOpen");
      const [query, setQuery] = useUiState("", "query");
      const editor = useTextEditor("", "editor");

      useShortcut("Escape", setQuery.clear, { when: query.isEmpty().not() });
      useShortcut("Escape", setModalOpen(false), { when: modalOpen, allowInInput: true });
      useShortcut("CmdOrCtrl+K", batch(setCount.inc(1), setModalOpen.toggle));
      useShortcut("Alt+1", navigate("/"));

      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Input, { value: query, onChange: setQuery, placeholder: "Search" }),
            jsx(TextEditor, { content: editor, placeholder: "Notes" }),
            jsx(Text, { children: count }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root,
      };
    });

    const settingsEval = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/settings/page.tsx",
      root: validateAndLowerNode(jsx(Text, { children: "Settings" })),
    }));

    const inspectorEval = runWithEvalContext({}, (ctx) => {
      const [pinned, setPinned] = useUiState(false, "pinned");
      const [slotFilter, setSlotFilter] = useUiState("", "slotFilter");
      useShortcut("CmdOrCtrl+Shift+I", setPinned.toggle, { repeat: true });
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Input, { id: "slot-filter", value: slotFilter, onChange: setSlotFilter }),
            jsx(Text, { children: pinned.select("yes", "no") }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/@inspector/default.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root,
      };
    });

    const tree: AppIrTree = {
      appDir: "/tmp/app",
      layouts: [
        {
          segments: [],
          tsxPath: "app/layout.tsx",
          moduleName: "layout_root",
          fieldName: "root",
          appMsgVariant: "LayoutRoot",
          viewFnName: "view_layout_root",
          params: [],
          slotNames: ["inspector"],
          parallelSlotIndices: [0],
          ir: layoutEval,
        },
      ],
      parallelSlots: [
        {
          name: "inspector",
          fieldName: "inspector",
          pascalId: "Inspector",
          pages: [],
          fallback: {
            tsxPath: "app/@inspector/default.tsx",
            moduleName: "slot_inspector_default",
            appMsgVariant: "SlotInspectorDefault",
            viewFnName: "view_slot_inspector_default",
            ir: inspectorEval,
          },
        },
      ],
      pages: [
        {
          segments: [],
          tsxPath: "app/page.tsx",
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [0],
          ir: homeEval,
        },
        {
          segments: [{ kind: "static", name: "settings" }],
          tsxPath: "app/settings/page.tsx",
          variantName: "Settings",
          moduleName: "page_settings",
          appMsgVariant: "PageSettings",
          viewFnName: "view_page_settings",
          params: [],
          layoutIndices: [0],
          ir: settingsEval,
        },
      ],
    };

    // Verify both devtools: false and devtools: true branches emit valid, complete shortcut wiring.
    for (const devtools of [false, true]) {
      const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out", { devtools }));
      assertValidRustSyntax(code);
      assert.ok(code.includes("const DRAKI_DECLARED_SHORTCUTS:"));
      assert.ok(code.includes("ShortcutKey(draki_runtime::shortcut::ShortcutKeyEvent)"));
      assert.ok(code.includes("ShortcutFocusProbe(u64, bool)"));
      assert.ok(code.includes("ShortcutFocusComplete(u64)"));
      assert.ok(code.includes("iced::widget::operation::is_focused"));
      assert.ok(code.includes("fn match_slot_inspector_shortcut("));
      assert.ok(code.includes("fn slot_inspector_input_ids("));

      // Verify platform-portable ShortcutBinding emissions (cmd_or_ctrl: true, exact modifiers & flags).
      assert.match(
        code,
        /ShortcutBinding::new\(\s*draki_runtime::shortcut::ShortcutModifiers::NONE,\s*true,\s*draki_runtime::shortcut::KeyCode::KeyK,\s*false,\s*false,?\s*\)/,
      );
      assert.match(
        code,
        /ShortcutBinding::new\(\s*draki_runtime::shortcut::ShortcutModifiers::NONE,\s*true,\s*draki_runtime::shortcut::KeyCode::KeyB,\s*false,\s*false,?\s*\)/,
      );
      assert.match(
        code,
        /ShortcutBinding::new\(\s*draki_runtime::shortcut::ShortcutModifiers::SHIFT,\s*true,\s*draki_runtime::shortcut::KeyCode::KeyD,\s*false,\s*false,?\s*\)\s*\.matches_event\(event,\s*input_focused\)\s*\{\s*return Some\(AppMessage::Theme\(ThemeMessage::Toggle\)\);/,
      );
      assert.match(
        code,
        /ShortcutBinding::new\(\s*draki_runtime::shortcut::ShortcutModifiers::SHIFT,\s*true,\s*draki_runtime::shortcut::KeyCode::KeyI,\s*false,\s*true,?\s*\)/,
      );
      assert.match(code, /RouterMessage::Push\(\s*Location::parse\(\s*"\/settings",?\s*\),?\s*\)/);

      // Correlate widget .id(...) emissions with active_shortcut_input_ids() and slot_inspector_input_ids().
      assert.match(code, /text_input\([\s\S]*?\.id\(iced::widget::Id::new\("__draki_in_page_home_0"\)\)/);
      assert.match(code, /text_editor\([\s\S]*?\.id\(iced::widget::Id::new\("__draki_ed_page_home_1"\)\)/);
      assert.match(code, /text_input\([\s\S]*?\.id\(iced::widget::Id::new\("slot-filter"\)\)/);
      const idsStart = code.indexOf("fn active_shortcut_input_ids(");
      const idsEnd = code.indexOf("fn handle_shortcut_key(", idsStart);
      assert.ok(idsStart > 0 && idsEnd > idsStart);
      const idsBody = code.slice(idsStart, idsEnd);
      assert.match(idsBody, /vec!\["__draki_in_page_home_0",\s*"__draki_ed_page_home_1"\]/);
      assert.ok(idsBody.includes("slot_inspector_input_ids(&self.slots.inspector)"));

      // Scope LIFO + when-guard + page-before-slot-before-layout assertions strictly to fn match_shortcut.
      const matchStart = code.indexOf("fn match_shortcut(");
      const matchEnd = code.indexOf("fn active_shortcut_input_ids(", matchStart);
      assert.ok(matchStart > 0 && matchEnd > matchStart);
      const matchBody = code.slice(matchStart, matchEnd);

      const modalEscIdx = matchBody.search(
        /KeyCode::Escape,\s*true,\s*false,?\s*\)\s*\.matches_event\(event,\s*input_focused\)\s*&&\s*\(state\.modal_open\)/,
      );
      const queryEscIdx = matchBody.search(
        /KeyCode::Escape,\s*false,\s*false,?\s*\)\s*\.matches_event\(event,\s*input_focused\)\s*&&\s*\(draki_ops::not\(draki_ops::str_is_empty\(&state\.query\)\)\)/,
      );
      const slotIdx = matchBody.search(/match_slot_inspector_shortcut\(\s*&self\.slots\.inspector/);
      const layoutIdx = matchBody.indexOf("self.match_layout_root_shortcut(event, input_focused)");
      assert.ok(modalEscIdx > 0 && queryEscIdx > 0 && modalEscIdx < queryEscIdx);
      assert.ok(slotIdx > queryEscIdx && layoutIdx > slotIdx);
      assert.match(
        matchBody,
        /PageState::Settings => \{\s*if let Some\(msg\) = match_slot_inspector_shortcut\([\s\S]*?if let Some\(msg\) = self\.match_layout_root_shortcut/,
      );
    }

    // Negative control: app where all shortcuts set allowInInput: true skips input ID tracking.
    const allowInInputPage = runWithEvalContext({}, (ctx) => {
      const [val, setVal] = useUiState("", "val");
      useShortcut("Escape", setVal.clear, { allowInInput: true });
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Input, { value: val, onChange: setVal })),
      };
    });
    const allowAllCode = formatRustCode(
      generateAppRouterRs(
        {
          appDir: "/tmp/app",
          layouts: [],
          parallelSlots: [],
          pages: [
            {
              segments: [],
              tsxPath: "app/page.tsx",
              variantName: "Home",
              moduleName: "page_home",
              appMsgVariant: "PageHome",
              viewFnName: "view_page_home",
              params: [],
              layoutIndices: [],
              ir: allowInInputPage,
            },
          ],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(allowAllCode);
    assert.ok(!allowAllCode.includes("__draki_in_"));

    // Negative control: app without shortcuts emits zero shortcut runtime boilerplate.
    const plainCode = formatRustCode(
      generateAppRouterRs(
        {
          appDir: "/tmp/app",
          layouts: [],
          parallelSlots: [],
          pages: [
            {
              segments: [],
              tsxPath: "app/settings/page.tsx",
              variantName: "Settings",
              moduleName: "page_settings",
              appMsgVariant: "PageSettings",
              viewFnName: "view_page_settings",
              params: [],
              layoutIndices: [],
              ir: settingsEval,
            },
          ],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(plainCode);
    assert.ok(!plainCode.includes("DRAKI_DECLARED_SHORTCUTS"));
    assert.ok(!plainCode.includes("ShortcutKey("));
    assert.ok(!plainCode.includes("fn match_shortcut("));
  });

  test("emits wrap_tracked_element with live text when data-testid is present under devtools", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [name, setName] = useUiState("", "name");
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Button, { "data-testid": "submit-btn", children: "Save" }),
            jsx(Text, { "data-testid": "status-label", children: "Ready" }),
            jsx(Input, { "data-testid": "name-input", value: name, onChange: setName }),
            jsx(Container, { "data-testid": "panel-box", children: jsx(Text, { children: "Untagged" }) }),
          ],
        }),
      );
      return { root, ctx };
    });
    const tree = {
      appDir: "/tmp/draki-iced-bounds/app",
      layouts: [],
      parallelSlots: [],
      pages: [
        {
          segments: [],
          variantName: "Home",
          moduleName: "page_home",
          appMsgVariant: "PageHome",
          viewFnName: "view_page_home",
          params: [],
          layoutIndices: [],
          tsxPath: "app/page.tsx",
          ir: {
            version: 1 as const,
            kind: "page" as const,
            source: "app/page.tsx",
            root: evalRes.root,
            local_states: evalRes.ctx.localStates.decls,
          },
        },
      ],
    };
    const code = generateAppRouterRs(tree, "/tmp/src/generated", { devtools: true });
    assertValidRustSyntax(code);
    assert.doesNotMatch(code, /\bfn undefined\b/);
    assert.match(
      code,
      /wrap_tracked_element\([\s\S]*?Some\("submit-btn"\),\s*"Button",\s*Some\(\("Save"\)\.to_string\(\)\),\s*devtools_hub\)/,
    );
    assert.match(
      code,
      /wrap_tracked_element\([\s\S]*?Some\("status-label"\),\s*"Text",\s*Some\(\("Ready"\)\.to_string\(\)\),\s*devtools_hub\)/,
    );
    assert.match(
      code,
      /wrap_tracked_element\([\s\S]*?Some\("name-input"\),\s*"Input",\s*Some\(\(AsRef::<str>::as_ref\(&state\.name\)\)\.to_string\(\)\),\s*devtools_hub\)/,
    );
    assert.match(
      code,
      /wrap_tracked_element\([\s\S]*?Some\("panel-box"\),\s*"Container",\s*None,\s*devtools_hub\)/,
    );

    const prodCode = generateAppRouterRs(tree, "/tmp/src/generated", { devtools: false });
    assertValidRustSyntax(prodCode);
    assert.doesNotMatch(prodCode, /wrap_tracked_element\(/);
  });
});
