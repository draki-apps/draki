import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { describe, test } from "node:test";
import {
  Button,
  Checkbox,
  Column,
  ComboBox,
  Container,
  For,
  Input,
  Markdown,
  Progress,
  Radio,
  RichText,
  Row,
  ScrollArea,
  Select,
  Show,
  Slider,
  Spacer,
  Span,
  StaticEvalError,
  Svg,
  Switch,
  Table,
  Text,
  TextEditor,
  Tooltip,
  batch,
  clipboard,
  createContractAction,
  createContractModelProxy,
  dialog,
  localLottie,
  navigate,
  resolveCodeMapOutputPath,
  runWithEvalContext,
  setActiveStylePlugin,
  structSchema,
  useMarkdown,
  useParams,
  useRoute,
  useShortcut,
  useShortcuts,
  useTextEditor,
  useTheme,
  useUiState,
  validateAndLowerNode,
  type AppIrTree,
  type BoolExpr,
  type IrDocument,
  type ListExpr,
  type NumExpr,
  type RustContractSpec,
  type StrExpr,
} from "@draki/core";
import { jsx } from "@draki/core/jsx-runtime";
import { registerTailwindStylePlugin } from "@draki/tailwind";
import { emitContractRustModule } from "../src/contract_emit.ts";
import { formatRustCode, generateAppRouterRs, iced } from "../src/index.ts";
import { estimateIrNodeWeight, shouldBoxStateUnit } from "../src/emit/outline.ts";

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

function extractBraceBlock(src: string, openIdx: number): { body: string; endIdx: number } {
  assert.equal(src[openIdx], "{");
  let depth = 0;
  for (let i = openIdx; i < src.length; i++) {
    if (src[i] === "{") depth++;
    else if (src[i] === "}") {
      depth--;
      if (depth === 0) {
        return { body: src.slice(openIdx + 1, i), endIdx: i + 1 };
      }
    }
  }
  throw new Error("unbalanced braces in generated Rust block");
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
    assert.match(
      code,
      /static SVG_ICON_[0-9A-F]{8}: std::sync::LazyLock<iced::widget::svg::Handle>/,
    );
    assert.match(code, /iced::widget::svg\(SVG_ICON_[0-9A-F]{8}\.clone\(\)\)/);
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
    assert.match(
      code,
      /let __draki_clip_val: String = self\.title\.clone\(\);[\s\S]*?iced::clipboard::write\(__draki_clip_val\)/,
    );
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
      /draki_ops::filter_ref\(\s*&state\.files,\s*\|f\|\s*(?:draki_ops::str_contains_ci\(f,\s*&state\.query\)|\{\s*draki_ops::str_contains_ci\(f,\s*&state\.query\)\s*\}),?\s*\)\s*\.into_iter\(\)/,
    );
    // Read-only <For each={filter}> borrows `&String` items: zero clones.
    assert.match(code, /\.map\(\|item\| iced::Element::from\(iced::widget::text\(item\)\)\)/);
    assert.doesNotMatch(code, /draki_ops::filter\(/);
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
      /let __draki_c0 = draki_ops::filter_ref\(&state\.items, \|it\|\s*\{?\s*draki_ops::str_contains_ci\(it, &state\.query\)\s*\}?\);/,
    );
    assert.equal(code.match(/draki_ops::filter_ref\(/g)?.length, 1);
    assert.doesNotMatch(code, /draki_ops::filter\(/);
    assert.match(code, /draki_ops::is_empty\(&__draki_c0\)/);
    assert.match(code, /__draki_c0\s*\.iter\(\)\s*\.copied\(\)\s*\.map\(\|item\| iced::Element::from\(iced::widget::text\(item\)\)\)/);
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
      /let __draki_c0 = draki_ops::filter_ref\(&state\.data\.files, \|__u0\|\s*\{?\s*draki_ops::str_contains_ci\(__u0, &state\.ui\.query\)\s*\}?\);/,
    );
    assert.equal(code.match(/draki_ops::filter_ref\(/g)?.length, 1);
    assert.doesNotMatch(code, /draki_ops::filter\(/);
    // Static-arm select_str is emitted as a zero-alloc borrowed `if`.
    assert.match(code, /if\s+state\.data\.dirty\s*\{\s*"Unsaved"\s*\}\s*else\s*\{\s*"Saved"\s*\}/);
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
    assert.match(code, /self\.pending_plugin_results\s*\.push\(/);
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
    assert.doesNotMatch(code, /DRAKI_DEVTOOLS_BUILD_ID/);
    assert.doesNotMatch(code, /DRAKI_DEVTOOLS_MANIFEST_JSON/);
    assert.doesNotMatch(code, /IcedDevTools/);
    assert.doesNotMatch(code, /DevToolsPoll/);
    assert.doesNotMatch(code, /DevToolsInput/);
    assert.doesNotMatch(code, /DevToolsFrame/);
    assert.doesNotMatch(code, /wrap_with_pointer_overlay/);
    assert.doesNotMatch(code, /record_iced_event/);
    assert.doesNotMatch(code, /capture_(?:checked_)?frame_task/);
    assert.doesNotMatch(code, /with_debug_id/);
    assert.doesNotMatch(code, /track_node_if_active/);
    assert.doesNotMatch(code, /wrap_element/);
    assert.doesNotMatch(code, /maybe_explain/);
  });

  test("devtools: true emits build_id, sidecar CodeMap, dormant gates, IcedDevTools bridge, DrakiDebugChartProgram, track_node_if_active, maybe_explain, and DevToolsPoll across layouts and slots", () => {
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
              debug: {
                source: {
                  file: "/tmp/demo/app/page.tsx",
                  line: 12,
                  col: 5,
                },
              },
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

    const prevIncludeAbs = process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS;
    delete process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS;
    let viaCtx: ReturnType<ReturnType<typeof iced>["emitAppRouter"]>;
    try {
      viaCtx = iced({ outDir: "./src/generated", format: false }).emitAppRouter(makeTree(), {
        projectDir: "/tmp/demo",
        devtools: true,
      });
    } finally {
      if (prevIncludeAbs !== undefined) {
        process.env.DRAKI_DEVTOOLS_INCLUDE_ABS_PATHS = prevIncludeAbs;
      }
    }
    assert.equal(viaCtx.length, 2);
    const code = formatRustCode(String(viaCtx[0]!.content));
    const codemapFile = viaCtx[1]!;
    assert.equal(codemapFile.path, resolveCodeMapOutputPath("/tmp/demo", "iced"));

    // Compact build_id constant embedded; full manifest JSON moved to sidecar CodeMap.
    assert.doesNotMatch(code, /DRAKI_DEVTOOLS_MANIFEST_JSON/);
    const buildIdMatch = code.match(/const DRAKI_DEVTOOLS_BUILD_ID: u64 = 0x([0-9a-f]{16})_u64;/);
    assert.ok(buildIdMatch, "DRAKI_DEVTOOLS_BUILD_ID hex literal must exist");
    assert.match(code, /devtools: draki_iced_core::devtools::IcedDevTools/);
    assert.match(
      code,
      /draki_iced_core::devtools::IcedDevTools::with_build_id\(\s*&initial_title,\s*DRAKI_DEVTOOLS_BUILD_ID,?\s*\)/,
    );
    assert.match(code, /AppMessage::DevToolsPoll/);
    assert.match(code, /DevToolsInput\(iced::Event\)/);
    assert.match(code, /DevToolsFrame\(iced::window::Screenshot\)/);
    assert.match(code, /DevToolsFrameSkipped/);
    assert.match(code, /self\.devtools\.poll_subscription\(\|\| AppMessage::DevToolsPoll\)/);
    assert.match(code, /draki_runtime::anim_debug::anim_scrub_secs\(\)\.is_some\(\)/);
    assert.match(code, /draki_iced_core::recorder::needs_overlay_redraw\(/);
    assert.match(code, /draki_iced_core::recorder::record_iced_event\(/);
    assert.match(code, /draki_iced_core::recorder::record_screenshot\(/);
    assert.match(code, /draki_iced_core::recorder::capture_checked_frame_task\(/);
    assert.match(code, /draki_iced_core::recorder::should_capture_next_frame\(/);
    assert.match(code, /draki_iced_core::recorder::wrap_with_pointer_overlay\(/);
    assert.match(code, /self\.devtools\.hub\(\)\.drain_commands\(\)/);
    assert.match(code, /draki_iced_core::devtools::map_command\(cmd\)/);
    assert.match(code, /self\.devtools\.hub\(\)\.record_action\(/);
    assert.match(code, /self\.sync_devtools\(\)/);
    assert.match(code, /if !self\.devtools\.hub\(\)\.is_active\(\)/);
    assert.match(code, /let devtools_active = devtools_hub\.is_active\(\);/);
    assert.match(code, /draki_iced_core::devtools::maybe_explain\(root_el,\s*devtools_hub\)/);
    assertValidRustSyntax(code);
    assert.doesNotMatch(code, /page:Home#/);
    assert.match(code, /\.with_debug_id\(\s*"u:\d+"\s*\)/);
    assert.match(code, /pub surface_sync: std::sync::Arc<draki_iced_core::devtools::IcedSurfaceSync>/);
    assert.match(code, /sec\.surface_sync\.as_ref\(\)/);
    assert.match(code, /fn resolve_devtools_capture_target\(/);
    assert.match(code, /fn fallback_secondary_window\(/);
    assert.match(code, /track_node_if_active as __dt_track_dyn/);
    assert.match(
      code,
      /\b(?:__dt_n|__dt_s|__draki_dt_node|__draki_dt_text|__dt_track_dyn)\(\s*devtools_active\b/,
    );
    assert.match(code, /\|\| Some\(format!\("\{\}", index\)\)/);
    assert.match(code, /devtools_hub: &'a draki_iced_core::draki_devtools::DevToolsHub/);

    // Verify `options.projectDir` overrides `ctx.projectDir` for CodeMap output path.
    const customDirFiles = iced({
      outDir: "./src/generated",
      projectDir: "/tmp/custom-root",
      format: false,
    }).emitAppRouter(makeTree(), {
      projectDir: "/tmp/demo",
      devtools: true,
    });
    assert.equal(customDirFiles[1]!.path, resolveCodeMapOutputPath("/tmp/custom-root", "iced"));

    // Verify sidecar CodeMap JSON reflects engine/routes/charts/motions/nodes, matches buildId,
    // preserves relative source.file, and strips host absFile paths by default.
    const codemapJson = String(codemapFile.content);
    assert.ok(!codemapJson.includes('"absFile"'), "sidecar CodeMap must strip absFile by default");
    assert.ok(!codemapJson.includes("/tmp/demo"), "sidecar CodeMap must not leak host projectDir");
    const codemap = JSON.parse(codemapJson) as {
      version: number;
      engine: string;
      buildId: string;
      routes: Array<{ pattern: string; layoutIds: string[]; slots: string[] }>;
      motions: Array<{ nodeId: string }>;
      charts: Array<{ nodeId: string; chartType: string }>;
      nodes: Array<{
        uid: number;
        id: string;
        tag: string;
        source?: { file: string; line: number; col?: number; absFile?: string };
      }>;
    };
    assert.equal(codemap.version, 1);
    assert.equal(codemap.engine, "iced");
    assert.equal(codemap.buildId, buildIdMatch[1]);
    assert.equal(codemap.routes[0]?.pattern, "/");
    assert.deepEqual(codemap.routes[0]?.layoutIds, ["Root"]);
    assert.deepEqual(codemap.routes[0]?.slots, ["inspector"]);
    assert.equal(codemap.motions[0]?.nodeId, "page:Home#2");
    assert.equal(codemap.charts[0]?.nodeId, "page:Home#3");
    assert.equal(codemap.charts[0]?.chartType, "bar");
    assert.ok(
      codemap.nodes.some(
        (n) => n.id === "page:Home#0" && n.source?.file === "app/page.tsx" && n.source.line === 12,
      ),
      "expected relative source location in CodeMap",
    );
    assert.ok(codemap.nodes.every((n) => n.source?.absFile === undefined));

    // Positive control: rendered widgets emit matching compact u32 UIDs from the sidecar CodeMap.
    const columnUid = codemap.nodes.find((n) => n.id === "page:Home#0")?.uid;
    const chartUid = codemap.nodes.find((n) => n.id === "page:Home#3")?.uid;
    assert.ok(columnUid && chartUid);
    assert.match(
      code,
      new RegExp(`(?:uid:\\s*${columnUid}(?:u32)?\\b|,\\s*${columnUid},\\s*"Column")`),
    );
    assert.match(
      code,
      new RegExp(`(?:uid:\\s*${chartUid}(?:u32)?\\b|,\\s*${chartUid},\\s*(?:Some\\([^)]*\\),\\s*)?"Chart")`),
    );

    // Negative control: Slot / Show / For structural wrappers are NEVER passed to track_node_if_active.
    const slotChildrenUid = codemap.nodes.find((n) => n.id === "layout:Root#1")?.uid;
    const slotInspectorUid = codemap.nodes.find((n) => n.id === "layout:Root#2")?.uid;
    const showUid = codemap.nodes.find((n) => n.id === "page:Home#1")?.uid;
    const forUid = codemap.nodes.find((n) => n.id === "page:Home#4")?.uid;
    assert.ok(slotChildrenUid && slotInspectorUid && showUid && forUid);
    assert.doesNotMatch(
      code,
      /(?:track_node_if_active|__dt_n|__draki_dt_node)\(\s*devtools_active,\s*(?:iced::Element::from\()?(?:children|inspector)\b/,
    );
    for (const excludedUid of [slotChildrenUid, slotInspectorUid, showUid, forUid]) {
      assert.doesNotMatch(code, new RegExp(`uid:\\s*${excludedUid}(?:u32)?\\b`));
      assert.doesNotMatch(
        code,
        new RegExp(`(?:__dt_n|__dt_s|__draki_dt_node|__draki_dt_text)\\([\\s\\S]*?,\\s*${excludedUid},\\s*(?:Some|None|"(?:Slot|Show|For)")`),
      );
    }

    // Verify `iced()` target respects options.devtools override (emits only mod.rs, no CodeMap).
    const viaOptOverride = iced({
      outDir: "./src/generated",
      format: false,
      devtools: false,
    }).emitAppRouter(makeTree(), {
      projectDir: "/tmp/demo",
      devtools: true,
    });
    assert.equal(viaOptOverride.length, 1);
    assert.doesNotMatch(String(viaOptOverride[0]!.content), /DRAKI_DEVTOOLS_BUILD_ID/);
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
      /iced::widget::rich_text::<\(\), _, _, _>\(\s*\[\s*iced::widget::span\("Deprecated"\)\s*\.strikethrough\(true\),?\s*\],?\s*\)/,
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
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"close",\s*format!\(\s*"\{\{\\"label\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),?\s*\),?\s*\),\s*Some\(Message::PluginResultStatus\)/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"close_all",\s*String::new\(\),?\s*\),\s*Some\(Message::PluginResultStatus\)/,
    );
    assert.match(
      code,
      /draki_runtime::PluginEvent::new\(\s*"multi-window",\s*"focus",\s*format!\(\s*"\{\{\\"label\\":\{\}\}\}",\s*super::__draki_json_string\(&self\.target_label\),?\s*\),?\s*\),\s*None/,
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
    assert.match(
      renderNotFoundBlock,
      /!__draki_segments\.is_empty\(\)\s*&&\s*__draki_segments\[0\] == "docs"/,
    );

    // Boundary local state & useRoute() controls
    assert.ok(code.includes("pub boundaries: BoundaryStates"));
    assert.match(code, /self\s*\.boundaries\s*\.error_docs\s*\.update\(/);
    assert.ok(code.includes("!Route::is_known_pathname(router.pathname())"));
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
    assert.match(code, /format!\("\/\{\}\/\{\}", __draki_param_org, __draki_rest\)/);
    const renderNotFound = code.slice(code.indexOf("fn render_not_found"), code.indexOf("pub fn view("));
    assert.match(renderNotFound, /let __draki_param_org = __draki_segments\[1\];/);
    assert.match(renderNotFound, /NotFoundOrgsOrgParams\s*\{\s*org:\s*__draki_param_org,?\s*\}/);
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
          layoutIndex: 0,
          baseSegments: [],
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
      assert.match(
        code,
        /ShortcutKey\(\s*iced::window::Id,\s*draki_runtime::shortcut::ShortcutKeyEvent,?\s*\)/,
      );
      assert.match(
        code,
        /ShortcutFocusResolved\(\s*iced::window::Id,\s*draki_runtime::shortcut::ShortcutKeyEvent,\s*bool,?\s*\)/,
      );
      // Old broken static-ID probing machinery must be completely gone.
      assert.ok(!code.includes("ShortcutFocusProbe("));
      assert.ok(!code.includes("ShortcutFocusComplete("));
      assert.ok(!code.includes("fn active_shortcut_input_ids("));
      assert.ok(!code.includes("fn slot_inspector_input_ids("));
      assert.ok(!code.includes("__draki_in_"));
      assert.ok(!code.includes("__draki_ed_"));
      assert.ok(code.includes("fn match_slot_inspector_shortcut("));
      assert.ok(code.includes("fn match_not_found_shortcut("));
      assert.ok(code.includes("fn dispatch_shortcut_for_window("));

      // Verify single Iced 0.14 focusable::count() probe (with multi-window operation::scope)
      // and primary_window_closed guard in BOTH handle_shortcut_key and dispatch_shortcut_for_window.
      const dispatchStart = code.indexOf("fn dispatch_shortcut_for_window(");
      const handleStart = code.indexOf("fn handle_shortcut_key(", dispatchStart);
      const handleEnd = code.indexOf("pub fn subscription(", handleStart);
      assert.ok(dispatchStart > 0 && handleStart > dispatchStart && handleEnd > handleStart);
      const dispatchBody = code.slice(dispatchStart, handleStart);
      const handleBody = code.slice(handleStart, handleEnd);
      assert.match(
        dispatchBody,
        /if self\.primary_window_closed\s*\|\|\s*\(self\.primary_window\.is_some\(\)\s*&&\s*self\.primary_window\s*!=\s*Some\(window_id\)\)\s*\{\s*return iced::Task::none\(\);/,
      );
      assert.match(
        handleBody,
        /if !self\.secondary_windows\.contains_key\(&window_id\)\s*&&\s*\(self\.primary_window_closed\s*\|\|\s*\(self\.primary_window\.is_some\(\)\s*&&\s*self\.primary_window\s*!=\s*Some\(window_id\)\)\)\s*\{\s*return iced::Task::none\(\);/,
      );
      assert.ok(handleBody.includes("iced::advanced::widget::operate("));
      assert.ok(handleBody.includes("iced::advanced::widget::operation::focusable::count()"));
      assert.ok(handleBody.includes("iced::advanced::widget::operation::scope("));
      assert.ok(handleBody.includes("__draki_window_root_id(window_id)"));
      assert.ok(handleBody.includes("count.focused.is_some()"));

      // Verify view_for_window tags window root containers with __draki_window_root_id(window),
      // strictly scoped to pub fn view_for_window's own function body.
      const appImplStart = code.indexOf("impl App {");
      assert.ok(appImplStart > 0);
      const viewWinStart = code.indexOf("pub fn view_for_window(", appImplStart);
      assert.ok(viewWinStart > appImplStart);
      const viewWinBody = extractBraceBlock(code, code.indexOf("{", viewWinStart)).body;
      assert.ok(viewWinBody.includes(".id(__draki_window_root_id(window))"));

      // Verify App::update routes ShortcutKey & ShortcutFocusResolved cleanly in both devtools modes.
      const updateStart = code.indexOf("pub fn update(", appImplStart);
      assert.ok(updateStart > appImplStart);
      const updateBody = extractBraceBlock(code, code.indexOf("{", updateStart)).body;
      assert.match(
        updateBody,
        /AppMessage::ShortcutKey\(win_id,\s*event\)\s*=>\s*self\.handle_shortcut_key\(win_id,\s*event\)/,
      );
      assert.match(
        updateBody,
        /AppMessage::ShortcutFocusResolved\(win_id,\s*event,\s*focused\)\s*=>\s*\{\s*self\.dispatch_shortcut_for_window\(win_id,\s*event,\s*focused\)\s*\}/,
      );
      if (devtools) {
        const applyStart = code.indexOf("fn apply_message(", appImplStart);
        assert.ok(applyStart > appImplStart && updateStart > applyStart);
        const applyBody = extractBraceBlock(code, code.indexOf("{", applyStart)).body;
        assert.match(
          applyBody,
          /AppMessage::ShortcutKey\(win_id,\s*event\)\s*=>\s*self\.handle_shortcut_key\(win_id,\s*event\)/,
        );
        assert.match(
          applyBody,
          /AppMessage::ShortcutFocusResolved\(win_id,\s*event,\s*focused\)\s*=>\s*\{\s*self\.dispatch_shortcut_for_window\(win_id,\s*event,\s*focused\)\s*\}/,
        );
        assert.match(updateBody, /self\.apply_message\(other\)/);
      }

      // Verify TextEditor Escape unfocus capture wrapper is emitted when shortcuts exist.
      const viewHomeStart = code.indexOf("fn view_page_home");
      assert.ok(viewHomeStart > 0);
      const viewHomeCompact = extractBraceBlock(code, code.indexOf("{", viewHomeStart))
        .body.replace(/\s+/g, " ");
      assert.match(
        viewHomeCompact,
        /iced::widget::text_editor\(\s*&state\.editor,?\s*\).*\.key_binding\(\s*\|key_press\|\s*(?:\{\s*)?match iced::widget::text_editor::Binding::from_key_press\(\s*key_press,?\s*\)\s*\{\s*Some\(\s*iced::widget::text_editor::Binding::Unfocus,?\s*\)\s*=>\s*(?:\{\s*)?Some\(\s*iced::widget::text_editor::Binding::Sequence\(\s*vec!\[\s*iced::widget::text_editor::Binding::Unfocus,?\s*\],?\s*\),?\s*\),?\s*(?:\}\s*)?other\s*=>\s*other,?\s*\},?\s*(?:\}\s*)?,?\s*\)/,
      );
      // Explicit user `id` on <Input> is strictly preserved inside fn view_slot_inspector_default.
      const viewSlotStart = code.indexOf("fn view_slot_inspector_default");
      assert.ok(viewSlotStart > 0);
      const viewSlotBody = extractBraceBlock(code, code.indexOf("{", viewSlotStart)).body;
      assert.match(
        viewSlotBody,
        /text_input\([\s\S]*?\.id\(iced::widget::Id::new\("slot-filter"\)\)/,
      );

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

      // Scope LIFO + when-guard + page-before-slot-before-layout assertions strictly to fn match_shortcut.
      const matchStart = code.indexOf("fn match_shortcut(");
      const matchEnd = code.indexOf("fn dispatch_shortcut_for_window(", matchStart);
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
      // 404 branch delegates to match_not_found_shortcut so layout & slot shortcuts still work on 404.
      assert.ok(matchBody.includes("self.match_not_found_shortcut(event, input_focused)"));
    }

    // Control: app where all shortcuts set allowInInput: true still probes focus (to guard
    // built-in Alt+ArrowLeft/Right history nav in inputs) and intercepts allowInInput shortcuts
    // in capture phase via __DrakiShortcutCapture.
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
    assert.ok(allowAllCode.includes("const DRAKI_DECLARED_SHORTCUTS:"));
    const allowHandleStart = allowAllCode.indexOf("fn handle_shortcut_key(");
    const allowHandleEnd = allowAllCode.indexOf("pub fn subscription(", allowHandleStart);
    assert.ok(allowHandleStart > 0 && allowHandleEnd > allowHandleStart);
    const allowHandleBody = allowAllCode.slice(allowHandleStart, allowHandleEnd);
    assert.match(
      allowHandleBody,
      /if event\.captured \{\s*return self\.dispatch_shortcut_for_window\(window_id, event, true\);\s*\}/,
    );
    assert.ok(allowHandleBody.includes("focusable::count()"));
    assert.ok(allowAllCode.includes("ShortcutFocusResolved"));
    assert.ok(allowAllCode.includes("__draki_window_root_id"));
    assert.ok(
      allowAllCode.includes(
        "__DrakiShortcutCapture::new(el, |key_ev| self.match_shortcut(key_ev, true))",
      ),
    );

    // Negative control: app without shortcuts emits zero shortcut runtime boilerplate and no TextEditor key_binding.
    const plainWithEditorEval = runWithEvalContext({}, (ctx) => {
      const ed = useTextEditor("", "ed");
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/settings/page.tsx",
        local_states: ctx.localStates.decls,
        root: validateAndLowerNode(jsx(TextEditor, { content: ed, placeholder: "Plain" })),
      };
    });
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
              ir: plainWithEditorEval,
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
    assert.ok(!plainCode.includes("iced::advanced"));
    assert.ok(!plainCode.includes(".key_binding("));
  });

  test("emits dynamic layout useParams() shortcuts, dynamic layout param reset, updateParams filtering, and <For> input focus safety", () => {
    const orgContract: RustContractSpec = {
      rsPath: "app/orgs/[org]/layout.rs",
      genTsPath: "app/orgs/[org]/.draki/layout.gen.ts",
      structName: "OrgLayoutState",
      messageName: "Message",
      enums: [],
      fields: [],
      methods: [
        { name: "load_org", kind: "action", params: [], onMount: true },
        {
          name: "pin_org",
          kind: "action",
          params: [{ name: "org", rustType: "&str", tsType: "string" }],
        },
      ],
    };

    const orgLayoutEval: IrDocument = runWithEvalContext({ allowedParams: ["org"] }, (ctx) => {
      const { org } = useParams<{ org: string }>();
      const [targetOrg] = useUiState("acme", "targetOrg");
      const [drawerOpen, setDrawerOpen] = useUiState(false, "drawerOpen");
      const pinOrg = createContractAction<[string]>("PinOrg", { payload: true });
      useShortcut("CmdOrCtrl+P", setDrawerOpen.toggle, { when: targetOrg.eq(org) });
      useShortcut("Alt+P", pinOrg(org));
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Text, { children: org }),
            jsx(Text, { children: drawerOpen.select("open", "closed") }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/orgs/[org]/layout.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root,
      };
    });

    // Page under dynamic layout with NO shortcuts of its own + <For> inputs/editors
    const orgDetailEval: IrDocument = runWithEvalContext({}, (ctx) => {
      const [items] = useUiState(["a", "b"], "items");
      const [query, setQuery] = useUiState("", "query");
      const ed = useTextEditor("", "ed");
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(For, {
              each: items,
              children: () => jsx(Input, { value: query, onChange: setQuery }),
            }),
            jsx(For, {
              each: items.filter((s) => s.isEmpty().not()),
              children: () => jsx(TextEditor, { content: ed }),
            }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/orgs/[org]/detail/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const tree: AppIrTree = {
      appDir: "/tmp/app",
      layouts: [
        {
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          tsxPath: "app/orgs/[org]/layout.tsx",
          rsPath: "app/orgs/[org]/layout.rs",
          contract: orgContract,
          moduleName: "layout_orgs_org",
          fieldName: "orgs_org",
          appMsgVariant: "LayoutOrgsOrg",
          viewFnName: "view_layout_orgs_org",
          params: ["org"],
          slotNames: [],
          parallelSlotIndices: [],
          ir: orgLayoutEval,
        },
      ],
      parallelSlots: [
        {
          name: "inspector",
          layoutIndex: 0,
          baseSegments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          fieldName: "inspector",
          pascalId: "Inspector",
          pages: [],
          fallback: {
            tsxPath: "app/orgs/[org]/@inspector/default.tsx",
            moduleName: "slot_inspector_default",
            appMsgVariant: "SlotInspectorDefault",
            viewFnName: "view_slot_inspector_default",
            ir: {
              version: 1,
              kind: "page",
              source: "app/orgs/[org]/@inspector/default.tsx",
              root: validateAndLowerNode(jsx(Text, { children: "Inspector" })),
            },
          },
        },
      ],
      pages: [
        {
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
            { kind: "static", name: "detail" },
          ],
          tsxPath: "app/orgs/[org]/detail/page.tsx",
          variantName: "OrgsOrgDetail",
          moduleName: "page_orgs_org_detail",
          appMsgVariant: "PageOrgsOrgDetail",
          viewFnName: "view_page_orgs_org_detail",
          params: ["org"],
          layoutIndices: [0],
          ir: orgDetailEval,
        },
      ],
    };

    const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out", { devtools: true }));
    assertValidRustSyntax(code);

    // 1. Dynamic layout shortcut helper takes params: LayoutOrgsOrgParams<'_> and converts param arg with .to_string().
    const helperStart = code.indexOf("fn match_layout_orgs_org_shortcut(");
    const helperEnd = code.indexOf("fn match_not_found_shortcut(", helperStart);
    assert.ok(helperStart > 0 && helperEnd > helperStart);
    const helperBody = code.slice(helperStart, helperEnd);
    assert.match(helperBody, /params:\s*LayoutOrgsOrgParams<'_>/);
    assert.match(helperBody, /draki_ops::str_eq\(\s*&state\.ui\.target_org,\s*params\.org,?\s*\)/);
    assert.ok(helperBody.includes("params.org.to_string()"));

    // 2. Child page without its own shortcuts still binds `org` hygienically in match_shortcut to call the dynamic layout helper.
    const matchStart = code.indexOf("fn match_shortcut(");
    assert.ok(matchStart > 0);
    const matchBody = extractBraceBlock(code, code.indexOf("{", matchStart)).body;
    assert.match(
      matchBody,
      /PageState::OrgsOrgDetail\s*\{\s*state,\s*org:\s*__draki_param_org,?\s*\}\s*=>\s*\{[\s\S]*?self\.match_layout_orgs_org_shortcut\(\s*LayoutOrgsOrgParams\s*\{\s*org:\s*__draki_param_org\.as_str\(\),?\s*\},\s*event,\s*input_focused,?\s*\)/,
    );

    // 3. Scope LayoutStates dynamic param assertions strictly to struct + impl LayoutStates
    // (stopping before InspectorSlotState / ParallelSlotStates so slot methods cannot mask missing layout methods).
    const layoutStructStart = code.indexOf("pub struct LayoutStates");
    const slotEnumStart = code.indexOf("pub enum InspectorSlotState", layoutStructStart);
    assert.ok(layoutStructStart > 0 && slotEnumStart > layoutStructStart);
    const layoutStatesBlock = code.slice(layoutStructStart, slotEnumStart);
    assert.ok(layoutStatesBlock.includes("pub orgs_org: Option<LayoutOrgsOrgDynamicState>"));
    assert.ok(
      layoutStatesBlock.includes("fn __draki_resolve_orgs_org(pathname: &str) -> Option<(String,)>"),
    );
    assert.ok(layoutStatesBlock.includes("pub fn from_pathname(pathname: &str) -> Self"));
    assert.match(
      layoutStatesBlock,
      /if let Some\(__entry\) = &mut self\.orgs_org\s*\{\s*__entry\s*\.state\s*\.on_mount\(\)/,
    );
    assert.match(
      layoutStatesBlock,
      /pub fn sync_for_pathname\(&mut self,\s*pathname: &str\)[\s\S]*?self\.orgs_org\s*=\s*Some\(Self::__draki_build_orgs_org\([\s\S]*?__entry\s*\.state\s*\.on_mount\(\)/,
    );
    const appDefaultStart = code.indexOf("impl Default for App");
    const appImplStart = code.indexOf("impl App {", appDefaultStart);
    assert.ok(appDefaultStart > 0 && appImplStart > appDefaultStart);
    assert.ok(
      code.slice(appDefaultStart, appImplStart).includes("LayoutStates::from_pathname(router.pathname())"),
    );
    const openSecStart = code.indexOf("fn open_secondary_window(");
    const openSecEnd = code.indexOf("fn handle_window_command(", openSecStart);
    assert.ok(openSecStart > 0 && openSecEnd > openSecStart);
    assert.ok(
      code.slice(openSecStart, openSecEnd).includes("LayoutStates::from_pathname(&initial_path)"),
    );
    assert.ok(code.includes("self.layouts.sync_for_pathname(&next_path)"));

    // 4. <For> inputs emit zero static IDs, while <TextEditor> inside <For> wraps Escape strictly inside view_page_orgs_org_detail.
    assert.ok(!code.includes("__draki_in_"));
    assert.ok(!code.includes("__draki_ed_"));
    const viewDetailStart = code.indexOf("fn view_page_orgs_org_detail");
    assert.ok(viewDetailStart > 0);
    const viewDetailBody = extractBraceBlock(code, code.indexOf("{", viewDetailStart)).body;
    assert.ok(viewDetailBody.includes("iced::widget::text_editor::Binding::Sequence"));

    // 5. DevTools matched_route formats route pattern with leading slash strictly inside fn devtools_route_meta.
    const metaStart = code.indexOf("fn devtools_route_meta(");
    const metaEnd = code.indexOf("fn sync_devtools(", metaStart);
    assert.ok(metaStart > 0 && metaEnd > metaStart);
    assert.ok(code.slice(metaStart, metaEnd).includes('Some("/orgs/[org]/detail".to_string())'));

    // 6. Multi-param dynamic layout (/[org]/[repo]/layout.tsx): composite NUL-delimited key +
    // updateParams filtering (only binds `org`, NOT unused `repo`) + StaticEvalError on unknown param.
    const multiParamLayoutDoc: IrDocument = {
      version: 1,
      kind: "layout",
      source: "app/orgs/[org]/[repo]/layout.tsx",
      local_states: [{ id: "clicks", kind: "int", initial: 0 }],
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
                args: [{ kind: "param", name: "org" }],
              },
            ],
          },
        },
        children: [{ kind: "text", value: "Open Org" }],
      },
    };
    const multiParamCode = formatRustCode(
      generateAppRouterRs(
        {
          appDir: "/tmp/app",
          layouts: [
            {
              segments: [
                { kind: "static", name: "orgs" },
                { kind: "dynamic", name: "org" },
                { kind: "dynamic", name: "repo" },
              ],
              tsxPath: "app/orgs/[org]/[repo]/layout.tsx",
              moduleName: "layout_orgs_org_repo",
              fieldName: "orgs_org_repo",
              appMsgVariant: "LayoutOrgsOrgRepo",
              viewFnName: "view_layout_orgs_org_repo",
              params: ["org", "repo"],
              slotNames: [],
              parallelSlotIndices: [],
              ir: multiParamLayoutDoc,
            },
          ],
          parallelSlots: [],
          pages: [
            {
              segments: [
                { kind: "static", name: "orgs" },
                { kind: "dynamic", name: "org" },
                { kind: "dynamic", name: "repo" },
              ],
              tsxPath: "app/orgs/[org]/[repo]/page.tsx",
              variantName: "OrgsOrgRepo",
              moduleName: "page_orgs_org_repo",
              appMsgVariant: "PageOrgsOrgRepo",
              viewFnName: "view_page_orgs_org_repo",
              params: ["org", "repo"],
              layoutIndices: [0],
              ir: {
                version: 1,
                kind: "page",
                source: "app/orgs/[org]/[repo]/page.tsx",
                root: validateAndLowerNode(jsx(Text, { children: "Repo" })),
              },
            },
          ],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(multiParamCode);
    const multiLayoutImplStart = multiParamCode.indexOf("impl LayoutStates");
    assert.ok(multiLayoutImplStart > 0);
    const multiLayoutBlock = extractBraceBlock(
      multiParamCode,
      multiParamCode.indexOf("{", multiLayoutImplStart),
    ).body;
    assert.match(
      multiLayoutBlock,
      /fn __draki_resolve_orgs_org_repo\(pathname: &str\) -> Option<\(String, String\)>/,
    );
    assert.match(
      multiLayoutBlock,
      /__cur\.__param_org == __draki_param_org\s*&&\s*__cur\.__param_repo == __draki_param_repo/,
    );
    const multiArmStart = multiParamCode.indexOf("AppMessage::LayoutOrgsOrgRepo(__draki_msg) =>");
    assert.ok(multiArmStart > 0);
    const multiArmBody = extractBraceBlock(
      multiParamCode,
      multiParamCode.indexOf("{", multiArmStart),
    ).body;
    assert.match(
      multiArmBody,
      /if let Some\(__entry\) = &mut self\.layouts\.orgs_org_repo\s*\{[\s\S]*?__entry\s*\.state\s*\.update\(__draki_msg,\s*__entry\.__param_org\.as_str\(\)\)/,
    );
    assert.ok(!multiArmBody.includes("__param_repo"));

    assert.throws(
      () =>
        generateAppRouterRs(
          {
            appDir: "/tmp/app",
            layouts: [
              {
                segments: [
                  { kind: "static", name: "orgs" },
                  { kind: "dynamic", name: "org" },
                ],
                tsxPath: "app/orgs/[org]/layout.tsx",
                moduleName: "layout_orgs_org",
                fieldName: "orgs_org",
                appMsgVariant: "LayoutOrgsOrg",
                viewFnName: "view_layout_orgs_org",
                params: ["org"],
                slotNames: [],
                parallelSlotIndices: [],
                ir: {
                  ...multiParamLayoutDoc,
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
                            args: [{ kind: "param", name: "missing_param" }],
                          },
                        ],
                      },
                    },
                    children: [{ kind: "text", value: "Bad" }],
                  },
                },
              },
            ],
            parallelSlots: [],
            pages: [
              {
                segments: [
                  { kind: "static", name: "orgs" },
                  { kind: "dynamic", name: "org" },
                ],
                tsxPath: "app/orgs/[org]/page.tsx",
                variantName: "OrgsOrg",
                moduleName: "page_orgs_org",
                appMsgVariant: "PageOrgsOrg",
                viewFnName: "view_page_orgs_org",
                params: ["org"],
                layoutIndices: [0],
                ir: {
                  version: 1,
                  kind: "page",
                  source: "app/orgs/[org]/page.tsx",
                  root: validateAndLowerNode(jsx(Text, { children: "Org" })),
                },
              },
            ],
          },
          "/tmp/out",
        ),
      (err: unknown) =>
        err instanceof StaticEvalError && /unknown route param "missing_param"/.test(err.message),
    );

    // 7. Negative control: static stateful layout does NOT emit LayoutStates::from_pathname or sync_for_pathname.
    const staticLayoutCode = formatRustCode(
      generateAppRouterRs(
        {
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
              slotNames: [],
              parallelSlotIndices: [],
              ir: {
                version: 1,
                kind: "layout",
                source: "app/layout.tsx",
                local_states: [{ id: "open", kind: "bool", initial: false }],
                root: validateAndLowerNode(jsx(Text, { children: "Static Layout" })),
              },
            },
          ],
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
              layoutIndices: [0],
              ir: {
                version: 1,
                kind: "page",
                source: "app/page.tsx",
                root: validateAndLowerNode(jsx(Text, { children: "Home" })),
              },
            },
          ],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(staticLayoutCode);
    const staticLsImplStart = staticLayoutCode.indexOf("impl LayoutStates");
    assert.ok(staticLsImplStart > 0);
    const staticLsBlock = extractBraceBlock(
      staticLayoutCode,
      staticLayoutCode.indexOf("{", staticLsImplStart),
    ).body;
    assert.ok(!staticLsBlock.includes("fn from_pathname"));
    assert.ok(!staticLsBlock.includes("fn sync_for_pathname"));
  });

  test("emits boundary shortcuts (not-found, error, loading) with render_surface precedence and 404 layout/slot support", () => {
    const rootLayoutEval: IrDocument = runWithEvalContext({}, (ctx) => {
      const [open, setOpen] = useUiState(false, "open");
      useShortcut("CmdOrCtrl+B", setOpen.toggle);
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/layout.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: open.select("on", "off") })),
      };
    });

    const orgLayoutEval: IrDocument = runWithEvalContext({}, (ctx) => {
      const [pinned, setPinned] = useUiState(false, "pinned");
      useShortcut("Alt+P", setPinned.toggle);
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/orgs/[org]/layout.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: pinned.select("p", "u") })),
      };
    });

    const slotFallbackContract: RustContractSpec = {
      rsPath: "app/@inspector/default.rs",
      genTsPath: "app/@inspector/.draki/default.gen.ts",
      structName: "InspectorDefaultState",
      messageName: "Message",
      enums: [],
      fields: [],
      methods: [
        { name: "load_inspector", kind: "action", params: [], onMount: true },
        { name: "toggle_pin", kind: "action", params: [] },
      ],
    };

    const inspectorFallbackEval: IrDocument = runWithEvalContext({}, (ctx) => {
      const togglePin = createContractAction("TogglePin");
      useShortcut("CmdOrCtrl+I", togglePin);
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/@inspector/default.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: "Inspector" })),
      };
    });

    const pageWithShortcutEval: IrDocument = runWithEvalContext({}, (ctx) => {
      const [saved, setSaved] = useUiState(0, "saved");
      useShortcut("CmdOrCtrl+S", setSaved.inc(1));
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/orgs/[org]/settings/page.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: saved })),
      };
    });

    const errorBoundaryEval: IrDocument = runWithEvalContext({}, (ctx) => {
      const [retries, setRetries] = useUiState(0, "retries");
      const route = useRoute();
      useShortcut("CmdOrCtrl+S", setRetries.inc(1));
      useShortcut("Escape", route.clearError);
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/orgs/[org]/error.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: retries })),
      };
    });

    // Loading boundary has NO shortcuts of its own — must STILL block hidden page CmdOrCtrl+S!
    const loadingBoundaryEval: IrDocument = runWithEvalContext({}, () => ({
      version: 1 as const,
      kind: "page" as const,
      source: "app/orgs/[org]/loading.tsx",
      root: validateAndLowerNode(jsx(Text, { children: "Loading" })),
    }));

    const scopedNotFoundEval: IrDocument = runWithEvalContext({}, (ctx) => {
      const [nfClicks, setNfClicks] = useUiState(0, "nfClicks");
      useShortcut("CmdOrCtrl+R", setNfClicks.inc(1));
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/orgs/[org]/not-found.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: nfClicks })),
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
          ir: rootLayoutEval,
        },
        {
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          tsxPath: "app/orgs/[org]/layout.tsx",
          moduleName: "layout_orgs_org",
          fieldName: "orgs_org",
          appMsgVariant: "LayoutOrgsOrg",
          viewFnName: "view_layout_orgs_org",
          params: ["org"],
          slotNames: [],
          parallelSlotIndices: [],
          ir: orgLayoutEval,
        },
      ],
      parallelSlots: [
        {
          name: "inspector",
          layoutIndex: 0,
          baseSegments: [],
          fieldName: "inspector",
          pascalId: "Inspector",
          pages: [],
          fallback: {
            tsxPath: "app/@inspector/default.tsx",
            rsPath: "app/@inspector/default.rs",
            contract: slotFallbackContract,
            moduleName: "slot_inspector_default",
            appMsgVariant: "SlotInspectorDefault",
            viewFnName: "view_slot_inspector_default",
            ir: inspectorFallbackEval,
          },
        },
      ],
      errorEntries: [
        {
          kind: "error",
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          tsxPath: "app/orgs/[org]/error.tsx",
          moduleName: "error_orgs_org",
          fieldName: "error_orgs_org",
          appMsgVariant: "ErrorOrgsOrg",
          viewFnName: "view_error_orgs_org",
          params: ["org"],
          layoutIndices: [0, 1],
          ir: errorBoundaryEval,
        },
      ],
      loadingEntries: [
        {
          kind: "loading",
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          tsxPath: "app/orgs/[org]/loading.tsx",
          moduleName: "loading_orgs_org",
          fieldName: "loading_orgs_org",
          appMsgVariant: "LoadingOrgsOrg",
          viewFnName: "view_loading_orgs_org",
          params: ["org"],
          layoutIndices: [0, 1],
          ir: loadingBoundaryEval,
        },
      ],
      notFoundEntries: [
        {
          kind: "not_found",
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          tsxPath: "app/orgs/[org]/not-found.tsx",
          moduleName: "not_found_orgs_org",
          fieldName: "not_found_orgs_org",
          appMsgVariant: "NotFoundOrgsOrg",
          viewFnName: "view_not_found_orgs_org",
          params: ["org"],
          layoutIndices: [0, 1],
          ir: scopedNotFoundEval,
        },
      ],
      pages: [
        {
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
            { kind: "static", name: "settings" },
          ],
          tsxPath: "app/orgs/[org]/settings/page.tsx",
          variantName: "OrgsOrgSettings",
          moduleName: "page_orgs_org_settings",
          appMsgVariant: "PageOrgsOrgSettings",
          viewFnName: "view_page_orgs_org_settings",
          params: ["org"],
          layoutIndices: [0, 1],
          ir: pageWithShortcutEval,
        },
      ],
    };

    const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out"));
    assertValidRustSyntax(code);

    // 1. match_shortcut guards page shortcuts behind error (with Escape -> ClearError) and loading boundaries,
    // and places wrapping layout/slot shortcut fallthroughs strictly OUTSIDE the if/else-if boundary block.
    const matchStart = code.indexOf("fn match_shortcut(");
    const matchEnd = code.indexOf("fn dispatch_shortcut_for_window(", matchStart);
    assert.ok(matchStart > 0 && matchEnd > matchStart);
    const matchBody = code.slice(matchStart, matchEnd);
    const errIfIdx = matchBody.indexOf("if router.error().is_some()");
    assert.ok(errIfIdx > 0, "expected error boundary guard in match_shortcut");
    const errBlock = extractBraceBlock(matchBody, matchBody.indexOf("{", errIfIdx));
    const elseLoadingIdx = matchBody.indexOf("else if !router.is_loading()", errBlock.endIdx);
    assert.ok(elseLoadingIdx > 0, "expected !router.is_loading() guard after error branch");
    const pageBlock = extractBraceBlock(matchBody, matchBody.indexOf("{", elseLoadingIdx));
    const fallbackArmIdx = matchBody.indexOf("_ => {}", pageBlock.endIdx);
    assert.ok(fallbackArmIdx > pageBlock.endIdx);
    const afterBoundaryChain = matchBody.slice(pageBlock.endIdx, fallbackArmIdx);

    assert.ok(errBlock.body.includes("let state = &self.boundaries.error_orgs_org;"));
    assert.ok(errBlock.body.includes("AppMessage::ErrorOrgsOrg("));
    assert.match(
      errBlock.body,
      /KeyCode::Escape[\s\S]*?AppMessage::Router\(RouterMessage::ClearError\)/,
    );
    assert.ok(pageBlock.body.includes("AppMessage::PageOrgsOrgSettings("));
    const dynLayoutAfterIdx = afterBoundaryChain.indexOf("self.match_layout_orgs_org_shortcut(");
    const slotAfterIdx = afterBoundaryChain.indexOf("match_slot_inspector_shortcut(");
    const rootLayoutAfterIdx = afterBoundaryChain.indexOf("self.match_layout_root_shortcut(");
    assert.ok(
      dynLayoutAfterIdx > 0 && slotAfterIdx > dynLayoutAfterIdx && rootLayoutAfterIdx > slotAfterIdx,
      "layout and slot shortcuts must fall through OUTSIDE the error/loading if-else chain",
    );

    // 2. match_not_found_shortcut: split at `return None;` into scopedBranch and fallbackBranch.
    const nfStart = code.indexOf("fn match_not_found_shortcut(");
    const nfEnd = code.indexOf("fn match_shortcut(", nfStart);
    assert.ok(nfStart > 0 && nfEnd > nfStart);
    const nfBody = code.slice(nfStart, nfEnd);
    const splitIdx = nfBody.indexOf("return None;");
    assert.ok(splitIdx > 0);
    const scopedBranch = nfBody.slice(0, splitIdx);
    const fallbackBranch = nfBody.slice(splitIdx + "return None;".length);

    const scNfIdx = scopedBranch.indexOf("AppMessage::NotFoundOrgsOrg(");
    const scOrgIdx = scopedBranch.search(
      /self\.match_layout_orgs_org_shortcut\(\s*LayoutOrgsOrgParams\s*\{\s*org:\s*__draki_param_org,?\s*\}/,
    );
    const scSlotIdx = scopedBranch.search(/match_slot_inspector_shortcut\(\s*&self\.slots\.inspector/);
    const scRootIdx = scopedBranch.indexOf("self.match_layout_root_shortcut(event, input_focused)");
    assert.ok(scopedBranch.includes("let state = &self.boundaries.not_found_orgs_org;"));
    assert.ok(scNfIdx > 0 && scOrgIdx > scNfIdx && scSlotIdx > scOrgIdx && scRootIdx > scSlotIdx);

    const fbSlotIdx = fallbackBranch.search(/match_slot_inspector_shortcut\(\s*&self\.slots\.inspector/);
    const fbRootIdx = fallbackBranch.indexOf("self.match_layout_root_shortcut(event, input_focused)");
    assert.ok(fbSlotIdx > 0 && fbRootIdx > fbSlotIdx);
    assert.ok(!fallbackBranch.includes("match_layout_orgs_org_shortcut"));
    assert.ok(!fallbackBranch.includes("not_found_orgs_org"));

    // 3. Slot fallback on_mount and sync_for_pathname strictly scoped inside impl InspectorSlotState.
    const slotImplStart = code.indexOf("impl InspectorSlotState");
    const slotImplEnd = code.indexOf("pub struct ParallelSlotStates", slotImplStart);
    assert.ok(slotImplStart > 0 && slotImplEnd > slotImplStart);
    const slotImplBody = code.slice(slotImplStart, slotImplEnd);
    assert.match(
      slotImplBody,
      /pub fn on_mount\([\s\S]*?Self::Default\(state\)\s*=>\s*state[\s\S]*?\.on_mount\(\)[\s\S]*?\.into_app_task\(AppMessage::SlotInspectorDefault\)/,
    );
    assert.match(
      slotImplBody,
      /pub fn sync_for_pathname\([\s\S]*?self\.on_mount\(pathname\)/,
    );

    // 4. Boundary matrix: shortcut-less error boundary + shortcut-bearing loading boundary + page.
    const loadingWithShortcutEval: IrDocument = runWithEvalContext({}, (ctx) => {
      const [cancels, setCancels] = useUiState(0, "cancels");
      useShortcut("Escape", setCancels.inc(1));
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/orgs/[org]/loading.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Text, { children: cancels })),
      };
    });
    const silentErrorEval: IrDocument = {
      version: 1,
      kind: "page",
      source: "app/orgs/[org]/error.tsx",
      root: validateAndLowerNode(jsx(Text, { children: "Silent Error" })),
    };
    const matrixCode = formatRustCode(
      generateAppRouterRs(
        {
          ...tree,
          errorEntries: [{ ...tree.errorEntries![0]!, ir: silentErrorEval }],
          loadingEntries: [{ ...tree.loadingEntries![0]!, ir: loadingWithShortcutEval }],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(matrixCode);
    const matrixMatchStart = matrixCode.indexOf("fn match_shortcut(");
    assert.ok(matrixMatchStart > 0);
    const matrixMatchBody = extractBraceBlock(
      matrixCode,
      matrixCode.indexOf("{", matrixMatchStart),
    ).body;
    assert.match(
      matrixMatchBody,
      /if router\.error\(\)\.is_none\(\)\s*&&\s*router\.is_loading\(\)\s*\{[\s\S]*?AppMessage::LoadingOrgsOrg\([\s\S]*?\}\s*else if router\.error\(\)\.is_none\(\)\s*\{[\s\S]*?AppMessage::PageOrgsOrgSettings\(/,
    );

    // 5. Boundary-only shortcuts (not-found-only, error-only, loading-only) enable shortcut runtime
    // and dispatch the boundary shortcut strictly inside the expected matcher.
    const baseHomePage: AppIrTree["pages"] = [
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
          root: validateAndLowerNode(jsx(Text, { children: "Home" })),
        },
      },
    ];
    const boundaryOnlyCode = formatRustCode(
      generateAppRouterRs(
        {
          appDir: "/tmp/app",
          layouts: [],
          parallelSlots: [],
          notFoundEntries: [
            {
              kind: "not_found",
              segments: [],
              tsxPath: "app/not-found.tsx",
              moduleName: "not_found_root",
              fieldName: "not_found_root",
              appMsgVariant: "NotFoundRoot",
              viewFnName: "view_not_found_root",
              params: [],
              layoutIndices: [],
              ir: scopedNotFoundEval,
            },
          ],
          pages: baseHomePage,
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(boundaryOnlyCode);
    assert.ok(boundaryOnlyCode.includes("const DRAKI_DECLARED_SHORTCUTS:"));
    const boNfStart = boundaryOnlyCode.indexOf("fn match_not_found_shortcut(");
    const boNfEnd = boundaryOnlyCode.indexOf("fn match_shortcut(", boNfStart);
    assert.ok(boNfStart > 0 && boNfEnd > boNfStart);
    assert.match(
      boundaryOnlyCode.slice(boNfStart, boNfEnd),
      /KeyCode::KeyR[\s\S]*?AppMessage::NotFoundRoot\(/,
    );

    const errorOnlyCode = formatRustCode(
      generateAppRouterRs(
        {
          appDir: "/tmp/app",
          layouts: [],
          parallelSlots: [],
          errorEntries: [
            {
              kind: "error",
              segments: [],
              tsxPath: "app/error.tsx",
              moduleName: "error_root",
              fieldName: "error_root",
              appMsgVariant: "ErrorRoot",
              viewFnName: "view_error_root",
              params: [],
              layoutIndices: [],
              ir: errorBoundaryEval,
            },
          ],
          pages: baseHomePage,
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(errorOnlyCode);
    assert.ok(errorOnlyCode.includes("const DRAKI_DECLARED_SHORTCUTS:"));
    const eoMatchStart = errorOnlyCode.indexOf("fn match_shortcut(");
    assert.ok(eoMatchStart > 0);
    const eoMatchBody = extractBraceBlock(
      errorOnlyCode,
      errorOnlyCode.indexOf("{", eoMatchStart),
    ).body;
    assert.match(
      eoMatchBody,
      /if router\.error\(\)\.is_some\(\)\s*\{[\s\S]*?AppMessage::ErrorRoot\(/,
    );

    const loadingOnlyCode = formatRustCode(
      generateAppRouterRs(
        {
          appDir: "/tmp/app",
          layouts: [],
          parallelSlots: [],
          loadingEntries: [
            {
              kind: "loading",
              segments: [],
              tsxPath: "app/loading.tsx",
              moduleName: "loading_root",
              fieldName: "loading_root",
              appMsgVariant: "LoadingRoot",
              viewFnName: "view_loading_root",
              params: [],
              layoutIndices: [],
              ir: loadingWithShortcutEval,
            },
          ],
          pages: baseHomePage,
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(loadingOnlyCode);
    assert.ok(loadingOnlyCode.includes("const DRAKI_DECLARED_SHORTCUTS:"));
    const loMatchStart = loadingOnlyCode.indexOf("fn match_shortcut(");
    assert.ok(loMatchStart > 0);
    const loMatchBody = extractBraceBlock(
      loadingOnlyCode,
      loadingOnlyCode.indexOf("{", loMatchStart),
    ).body;
    assert.match(
      loMatchBody,
      /if router\.is_loading\(\)\s*\{[\s\S]*?AppMessage::LoadingRoot\(/,
    );

    // 6. Regression: static page with TWO shortcuts under error.tsx (without loading.tsx) must guard
    // BOTH page shortcuts strictly inside the else / router.error().is_none() block (both with & without error shortcuts).
    const twoShortcutPageEval: IrDocument = runWithEvalContext({}, (ctx) => {
      const [a, setA] = useUiState(0, "a");
      const [b, setB] = useUiState(0, "b");
      useShortcut("CmdOrCtrl+S", setA.inc(1));
      useShortcut("CmdOrCtrl+K", setB.inc(1));
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        shortcuts: ctx.localStates.shortcuts,
        root: validateAndLowerNode(jsx(Column, { children: [jsx(Text, { children: a }), jsx(Text, { children: b })] })),
      };
    });
    for (const errHasShortcuts of [true, false]) {
      const twoScCode = formatRustCode(
        generateAppRouterRs(
          {
            appDir: "/tmp/app",
            layouts: [],
            parallelSlots: [],
            errorEntries: [
              {
                kind: "error",
                segments: [],
                tsxPath: "app/error.tsx",
                moduleName: "error_root",
                fieldName: "error_root",
                appMsgVariant: "ErrorRoot",
                viewFnName: "view_error_root",
                params: [],
                layoutIndices: [],
                ir: errHasShortcuts ? errorBoundaryEval : silentErrorEval,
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
                layoutIndices: [],
                ir: twoShortcutPageEval,
              },
            ],
          },
          "/tmp/out",
        ),
      );
      assertValidRustSyntax(twoScCode);
      const ms = twoScCode.indexOf("fn match_shortcut(");
      assert.ok(ms > 0);
      const mb = extractBraceBlock(twoScCode, twoScCode.indexOf("{", ms)).body;
      const homeArmIdx = mb.indexOf("PageState::Home(state) =>");
      assert.ok(homeArmIdx > 0);
      const homeArmBody = extractBraceBlock(mb, mb.indexOf("{", homeArmIdx)).body;
      let guardedPageBlock: { body: string; endIdx: number };
      if (errHasShortcuts) {
        const errIf = homeArmBody.indexOf("if router.error().is_some()");
        assert.ok(errIf >= 0);
        const errBlk = extractBraceBlock(homeArmBody, homeArmBody.indexOf("{", errIf));
        const elseIdx = homeArmBody.indexOf("else", errBlk.endIdx);
        assert.ok(elseIdx >= 0);
        guardedPageBlock = extractBraceBlock(homeArmBody, homeArmBody.indexOf("{", elseIdx));
      } else {
        const errNoneIf = homeArmBody.indexOf("if router.error().is_none()");
        assert.ok(errNoneIf >= 0);
        guardedPageBlock = extractBraceBlock(homeArmBody, homeArmBody.indexOf("{", errNoneIf));
      }
      assert.ok(guardedPageBlock.body.includes("page_home::Message::IncA"));
      assert.ok(guardedPageBlock.body.includes("page_home::Message::IncB"));
      const afterGuard = homeArmBody.slice(guardedPageBlock.endIdx);
      assert.ok(!afterGuard.includes("page_home::Message::IncA"));
      assert.ok(!afterGuard.includes("page_home::Message::IncB"));
    }
  });

  test("emits tree-scoped __DrakiComboBoxFocus protection, platform-gated AltGr/non-US guards, PageState query/hash preservation, and plugin correlation IDs", () => {
    const comboPageEval: IrDocument = runWithEvalContext({}, (ctx) => {
      const [fruit, setFruit] = useUiState("", "fruit");
      const [count, setCount] = useUiState(0, "count");
      useShortcut("CmdOrCtrl+K", setCount.inc(1));
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(ComboBox, {
              options: ["Apple", "Orange"],
              value: fruit,
              onSelect: setFruit,
              placeholder: "Fruit",
            }),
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

    // Attach a real plugin_effect with target_field (to exercise EmitPluginEvent correlation producer)
    // and a second ComboBox with explicit on_open/on_close handlers (to verify forwarding via Opened(Some)/Closed(Some)).
    const comboAndPluginDoc: IrDocument = {
      ...comboPageEval,
      local_states: [
        ...(comboPageEval.local_states ?? []),
        { id: "picked", kind: "string", initial: "" },
        { id: "custom_combo_state", kind: "combo_box", options: ["One", "Two"] },
      ],
      root: {
        ...comboPageEval.root,
        children: [
          ...comboPageEval.root.children,
          {
            kind: "node" as const,
            node: {
              tag: "ComboBox",
              props: {
                state: { kind: "state" as const, path: ["custom_combo_state"] },
                value: { kind: "state" as const, path: ["fruit"] },
                on_select: { kind: "local_setter" as const, field: "fruit", valueKind: "string" as const },
                on_query_change: { kind: "local_setter" as const, field: "fruit", valueKind: "string" as const },
                on_open: {
                  kind: "local_action" as const,
                  ops: [{ op: "inc" as const, field: "count", by: 1 }],
                },
                on_close: {
                  kind: "local_action" as const,
                  ops: [{ op: "dec" as const, field: "count", by: 1 }],
                },
              },
              children: [],
            },
          },
          {
            kind: "node" as const,
            node: {
              tag: "Button",
              props: {
                on_press: {
                  kind: "local_action" as const,
                  ops: [
                    {
                      op: "plugin_effect" as const,
                      plugin: "dialog",
                      command: "pick_file",
                      args: [],
                      target_field: "picked",
                    },
                  ],
                },
              },
              children: [{ kind: "text" as const, value: "Pick File" }],
            },
          },
        ],
      },
    };

    const tree: AppIrTree = {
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
          ir: comboAndPluginDoc,
        },
      ],
    };

    const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out"));
    assertValidRustSyntax(code);

    // 1. Tree-scoped __DrakiComboBoxFocus widget wrapper (no App-level open_combo_boxes counter!).
    assert.ok(!code.includes("open_combo_boxes"));
    assert.ok(!code.includes("ComboBoxOpened"));
    assert.ok(!code.includes("ComboBoxClosed"));
    assert.ok(!code.includes("ComboBoxSelected"));
    assert.ok(code.includes("enum __DrakiComboBoxMsg<M>"));
    const focusableImplStart = code.indexOf(
      "impl iced::advanced::widget::operation::Focusable for __DrakiComboBoxFocusState",
    );
    assert.ok(focusableImplStart > 0);
    const focusableImplBody = extractBraceBlock(
      code,
      code.indexOf("{", focusableImplStart),
    ).body;
    assert.match(focusableImplBody, /fn is_focused\(&self\) -> bool\s*\{\s*self\.open\s*\}/);
    const focusFnIdx = focusableImplBody.indexOf("fn focus(&mut self)");
    const unfocusFnIdx = focusableImplBody.indexOf("fn unfocus(&mut self)");
    assert.ok(focusFnIdx > 0 && unfocusFnIdx > focusFnIdx);
    const focusFnBody = extractBraceBlock(
      focusableImplBody,
      focusableImplBody.indexOf("{", focusFnIdx),
    ).body;
    const unfocusFnBody = extractBraceBlock(
      focusableImplBody,
      focusableImplBody.indexOf("{", unfocusFnIdx),
    ).body;
    assert.ok(!focusFnBody.includes("self.open"), "Focusable::focus must be a no-op to avoid desync");
    assert.ok(!unfocusFnBody.includes("self.open"), "Focusable::unfocus must be a no-op to avoid desync");

    const shellFnStart = code.indexOf("fn __draki_run_combo_box_shell<M>(");
    assert.ok(shellFnStart > 0);
    const shellFnBody = extractBraceBlock(code, code.indexOf("{", shellFnStart)).body;
    assert.match(
      shellFnBody,
      /__DrakiComboBoxMsg::Opened\(user\)\s*=>\s*\{\s*state\.open = true;\s*if let Some\(m\) = user\s*\{\s*shell\.publish\(m\);/,
    );
    assert.match(
      shellFnBody,
      /__DrakiComboBoxMsg::Closed\(user\)\s*=>\s*\{\s*state\.open = false;\s*if let Some\(m\) = user\s*\{\s*shell\.publish\(m\);/,
    );
    assert.match(
      shellFnBody,
      /__DrakiComboBoxMsg::Selected\(m\)\s*=>\s*\{\s*state\.open = false;\s*shell\.publish\(m\);/,
    );
    assert.match(
      shellFnBody,
      /__DrakiComboBoxMsg::Inner\(m\)\s*=>\s*\{\s*shell\.publish\(m\);/,
    );

    assert.ok(code.includes("struct __DrakiComboBoxOverlay<'a, M>"));
    assert.match(
      code,
      /if state\.open\s*\{\s*operation\.focusable\(None,\s*layout\.bounds\(\),\s*state\);/,
    );
    const viewHomeStart = code.indexOf("fn view_page_home");
    assert.ok(viewHomeStart > 0);
    const viewHomeBody = extractBraceBlock(code, code.indexOf("{", viewHomeStart)).body;
    assert.ok(viewHomeBody.includes("__DrakiComboBoxFocus::new("));
    assert.ok(viewHomeBody.includes(".on_open(__DrakiComboBoxMsg::Opened(None))"));
    assert.ok(viewHomeBody.includes(".on_close(__DrakiComboBoxMsg::Closed(None))"));
    assert.match(viewHomeBody, /\.on_open\(__DrakiComboBoxMsg::Opened\(Some\(/);
    assert.match(viewHomeBody, /\.on_close\(__DrakiComboBoxMsg::Closed\(Some\(/);
    assert.match(viewHomeBody, /\.on_input\(\|[^|]+\|\s*(?:\{\s*)?__DrakiComboBoxMsg::Inner\(/);
    assert.ok(viewHomeBody.includes("__DrakiComboBoxMsg::Selected("));

    // 2. Platform-gated Windows AltGr & non-US layout guards in __draki_iced_key_to_code_for_platform.
    const keyPlatStart = code.indexOf("fn __draki_iced_key_to_code_for_platform(");
    const keyToCodeStart = code.indexOf("fn __draki_iced_key_to_code(", keyPlatStart);
    const keyEventStart = code.indexOf("fn __draki_iced_key_event(", keyToCodeStart);
    const comboMsgStart = code.indexOf("enum __DrakiComboBoxMsg<M>", keyEventStart);
    assert.ok(
      keyPlatStart > 0 &&
        keyToCodeStart > keyPlatStart &&
        keyEventStart > keyToCodeStart &&
        comboMsgStart > keyEventStart,
    );
    const keyPlatBody = code.slice(keyPlatStart, keyToCodeStart);
    const keyToCodeBody = code.slice(keyToCodeStart, keyEventStart);
    const keyEventBody = code.slice(keyEventStart, comboMsgStart);
    assert.match(keyPlatBody, /text:\s*Option<&str>/);
    assert.match(keyPlatBody, /platform:\s*draki_runtime::TargetPlatform/);
    assert.match(
      keyPlatBody,
      /let has_cmd_mod\s*=\s*modifiers\.contains\(ShortcutModifiers::CONTROL\)\s*\|\|\s*modifiers\.contains\(ShortcutModifiers::META\);/,
    );
    assert.match(
      keyPlatBody,
      /let has_printable_text\s*=\s*text\.is_some_and\(\|t\|\s*t\.chars\(\)\.any\(\|c\|\s*!c\.is_control\(\)\)\);/,
    );
    assert.match(
      keyPlatBody,
      /let is_windows_altgr\s*=\s*platform\s*==\s*draki_runtime::TargetPlatform::Windows\s*&&\s*modifiers\.contains\(ShortcutModifiers::CONTROL\)\s*&&\s*modifiers\.contains\(ShortcutModifiers::ALT\)\s*&&\s*has_printable_text;/,
    );
    assert.match(
      keyPlatBody,
      /Key::Character\(ch\)\s*=>\s*\{\s*if is_windows_altgr\s*\{\s*return None;\s*\}\s*let s = ch\.as_str\(\);\s*if let Some\(code\) = KeyCode::parse_token\(s\)\s*\{\s*Some\(code\)\s*\}\s*else if modifiers\.contains\(ShortcutModifiers::SHIFT\)\s*&&\s*let Some\(code\) = KeyCode::from_shifted_symbol\(s\)\s*\{\s*Some\(code\)\s*\}\s*else if has_cmd_or_alt_mod\s*\{\s*__draki_iced_physical_to_code\(physical\)\s*\}\s*else\s*\{\s*None\s*\}/,
    );
    assert.match(
      keyPlatBody,
      /Key::Unidentified\s*=>\s*\{\s*if has_cmd_or_alt_mod && !is_windows_altgr\s*\{\s*__draki_iced_physical_to_code\(physical\)\s*\}\s*else\s*\{\s*None\s*\}/,
    );
    assert.match(
      keyToCodeBody,
      /__draki_iced_key_to_code_for_platform\(\s*key,\s*physical,\s*modifiers,\s*text,\s*draki_runtime::TargetPlatform::current\(\),?\s*\)/,
    );
    assert.ok(keyEventBody.includes("text.as_deref()"));

    // 3. PageState preserved across query/hash-only navigation, scoped strictly to AppMessage::Router(router_msg).
    const routerArmStart = code.indexOf("AppMessage::Router(router_msg) =>");
    const themeArmStart = code.indexOf("AppMessage::Theme(", routerArmStart);
    assert.ok(routerArmStart > 0 && themeArmStart > routerArmStart);
    const routerArmBody = code.slice(routerArmStart, themeArmStart);
    const prevRouteIdx = routerArmBody.indexOf("let prev_route = self.router.current_route::<Route>();");
    const matchRouterIdx = routerArmBody.indexOf("match router_msg");
    const ifChangedIdx = routerArmBody.indexOf("if changed");
    const nextRouteIdx = routerArmBody.indexOf("let next_route = self.router.current_route::<Route>();");
    assert.ok(
      prevRouteIdx > 0 &&
        matchRouterIdx > prevRouteIdx &&
        ifChangedIdx > matchRouterIdx &&
        nextRouteIdx > ifChangedIdx,
      "prev_route must be captured before match router_msg and next_route after if changed",
    );
    assert.match(
      routerArmBody.slice(nextRouteIdx),
      /let route_changed = next_route != prev_route;[\s\S]*?if route_changed\s*&&\s*let Some\(route\) = &next_route\s*\{\s*self\.page = PageState::from_route\(route\);/,
    );

    // 4. Plugin correlation producer (EmitPluginEvent), consumer (AppCommand::Plugin), shared draki_runtime helpers,
    // and WindowClosed cleanup (secondary + primary).
    const extractStart = code.indexOf("fn __draki_extract_plugin_correlation_id(payload: &str) -> Option<String>");
    const parsePayloadStart = code.indexOf("fn __draki_parse_plugin_result_payload(", extractStart);
    assert.ok(extractStart > 0 && parsePayloadStart > extractStart);
    const extractBody = code.slice(extractStart, parsePayloadStart);
    assert.ok(extractBody.includes("draki_runtime::extract_plugin_correlation_id(payload)"));
    assert.ok(
      extractBody.includes("draki_runtime::plugin_event_matches_command(&reply.kind, &entry.command)"),
    );

    const producerStart = code.indexOf("AppMessage::PageHome(page_home::Message::EmitPluginEvent");
    assert.ok(producerStart > 0, "EmitPluginEvent producer arm must be emitted for plugin_effect");
    const producerBody = extractBraceBlock(code, code.indexOf("{", producerStart)).body;
    assert.match(
      producerBody,
      /draki_runtime::extract_plugin_correlation_id\(&event\.payload\)\s*\.unwrap_or_else\(__draki_next_plugin_request_id\)/,
    );
    assert.ok(
      producerBody.includes(
        "while self.pending_plugin_results.len() >= __DRAKI_MAX_PENDING_PLUGIN_RESULTS",
      ),
    );
    assert.ok(producerBody.includes("let target_win = self.active_update_window;"));
    assert.match(
      producerBody,
      /if let Some\(win_id\) = target_win\s*\{\s*AppMessage::WindowMessage\(win_id,\s*Box::new\(msg\)\)/,
    );

    const consumerStart = code.indexOf("AppCommand::Plugin(event) =>");
    const consumerEnd = code.indexOf("AppCommand::Exit =>", consumerStart);
    assert.ok(consumerStart > 0 && consumerEnd > consumerStart);
    const consumerBody = code.slice(consumerStart, consumerEnd);
    assert.ok(
      consumerBody.includes(
        "__draki_match_pending_plugin_result(&self.pending_plugin_results, &event)",
      ),
    );

    const winClosedStart = code.indexOf("AppMessage::WindowClosed(id) =>");
    const winCloseReqStart = code.indexOf("AppMessage::WindowCloseRequested(_)", winClosedStart);
    assert.ok(winClosedStart > 0 && winCloseReqStart > winClosedStart);
    const winClosedBody = code.slice(winClosedStart, winCloseReqStart);
    assert.ok(winClosedBody.includes("let is_primary_closed = self.primary_window == Some(id);"));
    assert.match(
      winClosedBody,
      /self\.pending_plugin_results\s*\.retain\(\|entry\|\s*\{\s*entry\.target_win != Some\(id\)\s*&&\s*!\(is_primary_closed && entry\.target_win\.is_none\(\)\)\s*\}\);/,
    );
    assert.ok(winClosedBody.includes("self.primary_window_closed = true;"));

    // 5. Negative controls:
    // (a) ComboBox without shortcuts omits __DrakiComboBoxFocus & __DrakiComboBoxMsg.
    const comboNoShortcutCode = formatRustCode(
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
              ir: {
                version: 1,
                kind: "page",
                source: "app/page.tsx",
                local_states: comboPageEval.local_states,
                root: comboPageEval.root,
              },
            },
          ],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(comboNoShortcutCode);
    assert.ok(!comboNoShortcutCode.includes("__DrakiComboBoxFocus"));
    assert.ok(!comboNoShortcutCode.includes("__DrakiComboBoxMsg"));

    // (b) ComboBox with only allowInInput: true shortcuts also omits __DrakiComboBoxFocus.
    const comboAllowAllCode = formatRustCode(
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
              ir: {
                version: 1,
                kind: "page",
                source: "app/page.tsx",
                local_states: comboPageEval.local_states,
                shortcuts: comboPageEval.shortcuts!.map((s) => ({ ...s, allow_in_input: true })),
                root: comboPageEval.root,
              },
            },
          ],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(comboAllowAllCode);
    assert.ok(comboAllowAllCode.includes("__DrakiComboBoxFocus"));
    assert.ok(comboAllowAllCode.includes("iced::advanced"));

    // (c) Shortcut app without ComboBox omits __DrakiComboBoxFocus.
    const noComboCode = formatRustCode(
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
              ir: {
                version: 1,
                kind: "page",
                source: "app/page.tsx",
                shortcuts: comboPageEval.shortcuts,
                local_states: [{ id: "count", kind: "int", initial: 0 }],
                root: validateAndLowerNode(jsx(Text, { children: "No ComboBox" })),
              },
            },
          ],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(noComboCode);
    assert.ok(!noComboCode.includes("__DrakiComboBoxFocus"));
    assert.ok(!noComboCode.includes("__DrakiComboBoxMsg"));
  });

  test("emits route-aware dynamic LayoutStates (sibling route groups, higher-specificity not-found, orphan layout) and hygienic route params", () => {
    // 1. Route-aware dynamic LayoutStates with static sibling /about, sibling route group (public)/orgs/[org],
    // higher-specificity /orgs/special/not-found.tsx (outside /orgs/[org]/layout.tsx), and an orphan dynamic layout.
    const statefulLayoutDoc = (source: string): IrDocument => ({
      version: 1,
      kind: "layout",
      source,
      local_states: [{ id: "hits", kind: "int", initial: 0 }],
      root: validateAndLowerNode(jsx(Text, { children: source })),
    });
    const routeAwareTree: AppIrTree = {
      appDir: "/tmp/app",
      layouts: [
        {
          segments: [],
          fsSegments: [],
          tsxPath: "app/layout.tsx",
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
            source: "app/layout.tsx",
            root: validateAndLowerNode(jsx(Text, { children: "Root" })),
          },
        },
        {
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          fsSegments: [
            { kind: "group", name: "app" },
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          tsxPath: "app/(app)/orgs/[org]/layout.tsx",
          moduleName: "layout_app_orgs_org",
          fieldName: "app_orgs_org",
          appMsgVariant: "LayoutAppOrgsOrg",
          viewFnName: "view_layout_app_orgs_org",
          params: ["org"],
          slotNames: [],
          parallelSlotIndices: [],
          ir: {
            version: 1,
            kind: "layout",
            source: "app/(app)/orgs/[org]/layout.tsx",
            local_states: [{ id: "hits", kind: "int", initial: 0 }],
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
                      args: [{ kind: "param", name: "org" }],
                    },
                  ],
                },
              },
              children: [{ kind: "text", value: "Open" }],
            },
          },
        },
        {
          segments: [{ kind: "dynamic", name: "orphan" }],
          tsxPath: "app/[orphan]/layout.tsx",
          moduleName: "layout_orphan",
          fieldName: "orphan",
          appMsgVariant: "LayoutOrphan",
          viewFnName: "view_layout_orphan",
          params: ["orphan"],
          slotNames: [],
          parallelSlotIndices: [],
          ir: statefulLayoutDoc("app/[orphan]/layout.tsx"),
        },
      ],
      parallelSlots: [],
      notFoundEntries: [
        {
          kind: "not_found",
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "static", name: "special" },
          ],
          tsxPath: "app/orgs/special/not-found.tsx",
          moduleName: "not_found_orgs_special",
          fieldName: "not_found_orgs_special",
          appMsgVariant: "NotFoundOrgsSpecial",
          viewFnName: "view_not_found_orgs_special",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "app/orgs/special/not-found.tsx",
            root: validateAndLowerNode(jsx(Text, { children: "Special 404" })),
          },
        },
        {
          kind: "not_found",
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
          ],
          tsxPath: "app/(app)/orgs/[org]/not-found.tsx",
          moduleName: "not_found_app_orgs_org",
          fieldName: "not_found_app_orgs_org",
          appMsgVariant: "NotFoundAppOrgsOrg",
          viewFnName: "view_not_found_app_orgs_org",
          params: ["org"],
          layoutIndices: [0, 1],
          ir: {
            version: 1,
            kind: "page",
            source: "app/(app)/orgs/[org]/not-found.tsx",
            root: validateAndLowerNode(jsx(Text, { children: "Org 404" })),
          },
        },
      ],
      pages: [
        {
          segments: [{ kind: "static", name: "about" }],
          tsxPath: "app/about/page.tsx",
          variantName: "About",
          moduleName: "page_about",
          appMsgVariant: "PageAbout",
          viewFnName: "view_page_about",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "app/about/page.tsx",
            root: validateAndLowerNode(jsx(Text, { children: "About" })),
          },
        },
        {
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
            { kind: "static", name: "settings" },
          ],
          tsxPath: "app/(app)/orgs/[org]/settings/page.tsx",
          variantName: "OrgsOrgSettings",
          moduleName: "page_orgs_org_settings",
          appMsgVariant: "PageOrgsOrgSettings",
          viewFnName: "view_page_orgs_org_settings",
          params: ["org"],
          layoutIndices: [0, 1],
          ir: {
            version: 1,
            kind: "page",
            source: "app/(app)/orgs/[org]/settings/page.tsx",
            root: validateAndLowerNode(jsx(Text, { children: "Settings" })),
          },
        },
        {
          segments: [
            { kind: "static", name: "orgs" },
            { kind: "dynamic", name: "org" },
            { kind: "static", name: "public" },
          ],
          tsxPath: "app/(public)/orgs/[org]/public/page.tsx",
          variantName: "OrgsOrgPublic",
          moduleName: "page_orgs_org_public",
          appMsgVariant: "PageOrgsOrgPublic",
          viewFnName: "view_page_orgs_org_public",
          params: ["org"],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "app/(public)/orgs/[org]/public/page.tsx",
            root: validateAndLowerNode(jsx(Text, { children: "Public" })),
          },
        },
      ],
    };

    const routeAwareCode = formatRustCode(generateAppRouterRs(routeAwareTree, "/tmp/out"));
    assertValidRustSyntax(routeAwareCode);
    const appOrgKeyStart = routeAwareCode.indexOf(
      "fn __draki_resolve_app_orgs_org(pathname: &str) -> Option<(String,)>",
    );
    assert.ok(appOrgKeyStart > 0);
    const appOrgKeyBody = extractBraceBlock(
      routeAwareCode,
      routeAwareCode.indexOf("{", appOrgKeyStart),
    ).body;
    assert.ok(appOrgKeyBody.includes("Route::match_pathname(pathname)"));
    assert.match(appOrgKeyBody, /Route::OrgsOrgSettings\s*\{\s*org:\s*__draki_param_org,?\s*\}/);
    assert.ok(!appOrgKeyBody.includes("Route::About"));
    assert.ok(!appOrgKeyBody.includes("Route::OrgsOrgPublic"));
    // Higher-specificity /orgs/special/not-found.tsx denies activation BEFORE /orgs/[org]/not-found.tsx!
    const specialDenyIdx = appOrgKeyBody.search(
      /__draki_segments\[0\] == "orgs"\s*&&\s*__draki_segments\[1\] == "special"[\s\S]*?return None;/,
    );
    const orgNfIdx = appOrgKeyBody.search(
      /__draki_segments\[0\] == "orgs"\s*&&\s*!__draki_segments\[1\]\.is_empty\(\)[\s\S]*?let __draki_param_org = __draki_segments\[1\];/,
    );
    assert.ok(specialDenyIdx > 0 && orgNfIdx > specialDenyIdx);

    // Dynamic layout App::update guards dispatch against mounted Option<LayoutAppOrgsOrgDynamicState>.
    const appOrgUpdateStart = routeAwareCode.indexOf("AppMessage::LayoutAppOrgsOrg(__draki_msg) =>");
    assert.ok(appOrgUpdateStart > 0);
    const appOrgUpdateBody = extractBraceBlock(
      routeAwareCode,
      routeAwareCode.indexOf("{", appOrgUpdateStart),
    ).body;
    assert.match(
      appOrgUpdateBody,
      /if let Some\(__entry\) = &mut self\.layouts\.app_orgs_org\s*\{\s*__entry\s*\.state\s*\.update\(__draki_msg,\s*__entry\.__param_org\.as_str\(\)\)/,
    );

    const orphanKeyStart = routeAwareCode.indexOf(
      "fn __draki_resolve_orphan(_pathname: &str) -> Option<(String,)>",
    );
    assert.ok(orphanKeyStart > 0);
    const orphanKeyBody = extractBraceBlock(
      routeAwareCode,
      routeAwareCode.indexOf("{", orphanKeyStart),
    ).body.trim();
    assert.equal(orphanKeyBody, "None");

    // 2. Route parameter hygiene: [state], [event], [msg], [segments] emit collision-free Rust,
    // and Rust 2024 keyword [type] throws StaticEvalError.
    const hygienePageEval: IrDocument = runWithEvalContext(
      { allowedParams: ["state", "event", "msg", "segments"] },
      (ctx) => {
        const params = useParams<{
          state: string;
          event: string;
          msg: string;
          segments: string;
        }>();
        const [count, setCount] = useUiState(0, "count");
        useShortcut("CmdOrCtrl+H", setCount.inc(1));
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/[state]/[event]/[msg]/[segments]/page.tsx",
          local_states: ctx.localStates.decls,
          shortcuts: ctx.localStates.shortcuts,
          root: validateAndLowerNode(
            jsx(Column, {
              children: [
                jsx(Text, { children: params.state }),
                jsx(Text, { children: params.event }),
                jsx(Text, { children: params.msg }),
                jsx(Text, { children: params.segments }),
                jsx(Text, { children: count }),
              ],
            }),
          ),
        };
      },
    );
    const hygieneCode = formatRustCode(
      generateAppRouterRs(
        {
          appDir: "/tmp/app",
          layouts: [
            {
              segments: [{ kind: "dynamic", name: "state" }],
              tsxPath: "app/[state]/layout.tsx",
              moduleName: "layout_state",
              fieldName: "state_layout",
              appMsgVariant: "LayoutState",
              viewFnName: "view_layout_state",
              params: ["state"],
              slotNames: [],
              parallelSlotIndices: [],
              ir: {
                version: 1,
                kind: "layout",
                source: "app/[state]/layout.tsx",
                local_states: [{ id: "open", kind: "bool", initial: false }],
                root: validateAndLowerNode(jsx(Text, { children: "Layout" })),
              },
            },
          ],
          parallelSlots: [],
          notFoundEntries: [
            {
              kind: "not_found",
              segments: [{ kind: "dynamic", name: "state" }],
              tsxPath: "app/[state]/not-found.tsx",
              moduleName: "not_found_state",
              fieldName: "not_found_state",
              appMsgVariant: "NotFoundState",
              viewFnName: "view_not_found_state",
              params: ["state"],
              layoutIndices: [0],
              ir: {
                version: 1,
                kind: "page",
                source: "app/[state]/not-found.tsx",
                root: validateAndLowerNode(jsx(Text, { children: "404" })),
              },
            },
          ],
          pages: [
            {
              segments: [
                { kind: "dynamic", name: "state" },
                { kind: "dynamic", name: "event" },
                { kind: "dynamic", name: "msg" },
                { kind: "dynamic", name: "segments" },
              ],
              tsxPath: "app/[state]/[event]/[msg]/[segments]/page.tsx",
              variantName: "Hygiene",
              moduleName: "page_hygiene",
              appMsgVariant: "PageHygiene",
              viewFnName: "view_page_hygiene",
              params: ["state", "event", "msg", "segments"],
              layoutIndices: [0],
              ir: hygienePageEval,
            },
          ],
        },
        "/tmp/out",
      ),
    );
    assertValidRustSyntax(hygieneCode);
    assert.match(
      hygieneCode,
      /pub enum PageState\s*\{[\s\S]*?Hygiene\s*\{\s*state:\s*page_hygiene::State,\s*__param_state:\s*String,\s*event:\s*String,\s*msg:\s*String,\s*segments:\s*String,?\s*\}/,
    );
    assert.ok(hygieneCode.includes("__draki_param_state"));
    assert.ok(hygieneCode.includes("__draki_param_event"));
    assert.ok(hygieneCode.includes("__draki_param_msg"));
    assert.ok(hygieneCode.includes("__draki_param_segments"));

    assert.throws(
      () =>
        generateAppRouterRs(
          {
            appDir: "/tmp/app",
            layouts: [],
            parallelSlots: [],
            pages: [
              {
                segments: [{ kind: "dynamic", name: "type" }],
                tsxPath: "app/[type]/page.tsx",
                variantName: "BadType",
                moduleName: "page_bad_type",
                appMsgVariant: "PageBadType",
                viewFnName: "view_page_bad_type",
                params: ["type"],
                layoutIndices: [],
                ir: {
                  version: 1,
                  kind: "page",
                  source: "app/[type]/page.tsx",
                  root: validateAndLowerNode(jsx(Text, { children: "Bad" })),
                },
              },
            ],
          },
          "/tmp/out",
        ),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Invalid Rust route param "type": "type" is a reserved Rust 2024 keyword\./.test(
          err.message,
        ),
    );
  });

  test("emits full-tree track_node_if_active with lazy live text under devtools (tagged & untagged)", () => {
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
    assert.ok(code.includes("let devtools_active = devtools_hub.is_active();"));
    assert.match(
      code,
      /__draki_dt_text\(\s*devtools_active,[\s\S]*?Some\("submit-btn"\),\s*"Button",\s*false,\s*"Save",\s*devtools_hub\s*\)/,
    );
    assert.match(
      code,
      /__draki_dt_text\(\s*devtools_active,[\s\S]*?Some\("status-label"\),\s*"Text",\s*false,\s*"Ready",\s*devtools_hub\s*\)/,
    );
    assert.match(
      code,
      /__dt_track_dyn\(\s*devtools_active,[\s\S]*?test_id:\s*Some\("name-input"\),\s*tag:\s*"Input",\s*clip_children:\s*false[\s\S]*?\|\|\s*Some\(\(AsRef::<str>::as_ref\(&state\.name\)\)\.to_string\(\)\),[\s\S]*?devtools_hub\)/,
    );
    assert.match(
      code,
      /__draki_dt_node\(\s*devtools_active,[\s\S]*?Some\("panel-box"\),\s*"Container",\s*false,\s*devtools_hub\s*\)/,
    );
    // Untagged nodes (Column + inner untagged Text) are also instrumented for full-tree inspection.
    assert.match(
      code,
      /__dt_s\(\s*devtools_active,[\s\S]*?"Text",\s*"Untagged",\s*devtools_hub\s*\)/,
    );
    const trackedCount = (
      code.match(/\b(?:__dt_n|__dt_s|__draki_dt_node|__draki_dt_text|__dt_track_dyn)\(\s*devtools_active\b/g) ??
      []
    ).length;
    assert.ok(trackedCount >= 6, `expected full-tree tracking (>=6 widgets), got ${trackedCount}`);

    const prodCode = generateAppRouterRs(tree, "/tmp/src/generated", { devtools: false });
    assertValidRustSyntax(prodCode);
    assert.doesNotMatch(prodCode, /track_node_if_active\(|__dt_n\(|__draki_dt_node\(/);
    assert.doesNotMatch(prodCode, /wrap_tracked_element\(/);
  });

  test("emits nested <For> (item/index + item_1/index_1), p.tags.each(), and Vec<Project> struct list .filter/.map/.find/.any/.count/.each", () => {
    interface MetaExpr {
      readonly owner: StrExpr;
    }
    interface ProjectExpr {
      readonly id: NumExpr;
      readonly title: StrExpr;
      readonly active: BoolExpr;
      readonly priority: StrExpr<"high" | "normal">;
      readonly tags: ListExpr<string>;
      readonly meta: MetaExpr;
    }
    interface Model {
      readonly projects: ListExpr<ProjectExpr>;
      readonly featured: ProjectExpr;
    }

    const model = createContractModelProxy<Model>({
      structs: {
        Meta: { owner: "str" },
        Project: {
          id: "num",
          title: "str",
          active: "bool",
          priority: "str",
          tags: "list_str",
          meta: { struct: "Meta" },
        },
      },
      fields: {
        projects: { listStruct: "Project" },
        featured: { struct: "Project" },
      },
    });

    const evalRes = runWithEvalContext({}, (ctx) => {
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Text, { children: model.projects.count((p) => p.active) }),
            jsx(Show, {
              when: model.projects.any((p) => p.priority.eq("high")),
              children: jsx(Text, { children: model.featured.meta.owner }),
            }),
            jsx(Show, {
              when: model.projects.find((p) => p.id.eq(1)).isSome(),
              children: jsx(Text, { children: "Found" }),
            }),
            // Struct list .map() + .each()
            jsx(Column, {
              children: model.projects.map((p) => p.title).each((title) =>
                jsx(Text, { children: title }),
              ),
            }),
            // Borrowed outer struct list + nested p.tags.each() with unique item_1 / index_1
            jsx(Column, {
              children: model.projects.each((p, idx) =>
                jsx(Column, {
                  children: [
                    jsx(Text, { children: p.title }),
                    jsx(Text, { children: p.meta.owner }),
                    jsx(Text, { children: idx }),
                    p.tags.each((tag, tagIdx) =>
                      jsx(Row, {
                        children: [
                          jsx(Text, { children: tag }),
                          jsx(Text, { children: tagIdx }),
                        ],
                      }),
                    ),
                  ],
                }),
              ),
            }),
            // Owned filtered outer struct list + nested p.tags.each() (must clone fields & inner tags)
            jsx(Column, {
              children: model.projects.filter((p) => p.active).each((p) =>
                jsx(Column, {
                  children: [
                    jsx(Text, { children: p.title }),
                    p.tags.each((tag) => jsx(Text, { children: tag })),
                  ],
                }),
              ),
            }),
          ],
        }),
      );
      return { root, decls: ctx.localStates.decls };
    });

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "ProjectsState",
      messageName: "ProjectsMsg",
      enums: [
        {
          name: "Priority",
          variants: [
            { name: "High", value: "high" },
            { name: "Normal", value: "normal" },
          ],
        },
      ],
      fields: [],
      methods: [{ name: "noop", kind: "action", params: [] }],
    };

    const code = emitSinglePageApp(
      {
        version: 1,
        kind: "page",
        source: "app/page.tsx",
        local_states: evalRes.decls,
        root: evalRes.root,
      },
      contract,
    );
    assertValidRustSyntax(code);
    assert.match(code, /draki_ops::count\(\s*&state\.projects,\s*\|__u\d+\|\s*\{?\s*__u\d+\.active\s*\}?,?\s*\)/);
    assert.match(
      code,
      /draki_ops::any\(\s*&state\.projects,\s*\|__u\d+\|\s*\{?\s*draki_ops::str_eq\(\s*&__u\d+\.priority,\s*"high",?\s*\)\s*\}?,?\s*\)/,
    );
    assert.match(
      code,
      /draki_ops::is_some\(\s*&draki_ops::find\(\s*&state\.projects,\s*\|__u\d+\|\s*\{?\s*draki_ops::num_eq\(\s*\(__u\d+\.id\) as f64,\s*1\.0_f64,?\s*\)\s*\}?,?\s*\),?\s*\)/,
    );
    assert.match(code, /state\.featured\.meta\.owner/);
    assert.match(code, /item\.meta\.owner/);
    assert.match(
      code,
      /draki_ops::map\(&state\.projects,\s*\|__u\d+\|\s*__u\d+\.title\.clone\(\)\)/,
    );
    assert.match(
      code,
      /draki_ops::filter_ref\(&state\.projects,\s*\|__u\d+\|\s*__u\d+\.active\)\s*\.into_iter\(\)/,
    );
    assert.match(code, /\.enumerate\(\)\s*\.map\(\s*\|\(index,\s*item\)\|/);
    assert.match(
      code,
      /item\s*\.tags\s*\.iter\(\)\s*\.enumerate\(\)\s*\.map\(\s*\|\(index_1,\s*item_1\)\|/,
    );
    // Borrowed (`filter_ref`) filtered outer loop: `&'a Project` items, so p.title and the
    // inner item_1 borrow view state directly with zero clones.
    assert.match(
      code,
      /draki_ops::filter_ref\(&state\.projects,\s*\|__u\d+\|\s*__u\d+\.active\)\s*\.into_iter\(\)\s*\.map\(\|item\| \{\s*iced::Element::from\(\s*iced::widget::Column::new\(\)\s*\.push\(iced::widget::text\(&item\.title\)\)\s*\.extend\(\s*item\.tags\.iter\(\)\.map\(\|item_1\| \{?\s*iced::Element::from\(iced::widget::text\(item_1\)\)/,
    );
    assert.doesNotMatch(code, /item\.title\.clone\(\)/);
    assert.doesNotMatch(code, /item_1\.clone\(\)/);
  });

  test("emits per-item loop-scoped useUiState HashMap<usize, T>, scoped setters/ops, and dynamic set_expr (single & batched)", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [items] = useUiState(["alpha", "beta"] as const, "items");
      const [picked, setPicked] = useUiState("", "picked");
      const [pickedIdx, setPickedIdx] = useUiState(0, "pickedIdx");
      const [flag, setFlag] = useUiState(false, "flag");

      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Text, { children: picked }),
            jsx(Text, { children: pickedIdx }),
            jsx(Button, { onClick: setFlag(flag.not()), children: "Flip" }),
            jsx(For, {
              each: items,
              children: (item: any, idx: any) => {
                const [expanded, setExpanded] = useUiState(false, "expanded");
                const [score, setScore] = useUiState(0, "score");
                const [weight, setWeight] = useUiState(1.5, "weight");
                const [note, setNote] = useUiState("", "note");
                const [tags, setTags] = useUiState(["init"] as const, "tags");
                return jsx(Column, {
                  "data-expanded": expanded,
                  children: [
                    // Repeat loop-scoped op_call twice to ensure ViewHoistPool does NOT hoist it out of <For>
                    jsx(Text, { children: note.toUpper() }),
                    jsx(Text, { children: note.toUpper() }),
                    jsx(Text, { children: score }),
                    jsx(Text, { children: weight }),
                    jsx(Checkbox, { checked: expanded, onToggle: setExpanded, label: "Open" }),
                    jsx(Input, { value: note, onChange: setNote, placeholder: "Note" }),
                    jsx(Select, {
                      options: tags,
                      value: note,
                      onChange: setNote.format("Tag: {}"),
                    }),
                    jsx(Button, { onClick: setExpanded.toggle, children: "Toggle" }),
                    jsx(Button, { onClick: setScore.inc(2), children: "Inc" }),
                    jsx(Button, { onClick: setNote(item), children: "CopyItem" }),
                    jsx(Button, { onClick: setNote.cycle(["a", "b"]), children: "Cycle" }),
                    jsx(Button, { onClick: clipboard.write(note), children: "Clip" }),
                    jsx(Button, {
                      onClick: batch(setTags.push(note), setTags.removeAt(0), setTags.clear),
                      children: "TagOps",
                    }),
                    jsx(Button, {
                      onClick: batch(setPicked(item), setPickedIdx(idx)),
                      children: "PickBoth",
                    }),
                    jsx(Show, {
                      when: expanded,
                      children: jsx(Column, {
                        children: tags.each((t, tIdx) =>
                          jsx(Row, {
                            children: [
                              jsx(Text, { children: t }),
                              jsx(Button, {
                                onClick: setTags.removeAt(tIdx),
                                children: "DelTag",
                              }),
                            ],
                          }),
                        ),
                      }),
                    }),
                  ],
                });
              },
            }),
          ],
        }),
      );
      return { root, decls: ctx.localStates.decls };
    });

    const code = emitSinglePageApp({
      version: 1,
      kind: "page",
      source: "app/page.tsx",
      local_states: evalRes.decls,
      root: evalRes.root,
    });
    assertValidRustSyntax(code);

    // HashMap<usize, T> struct fields for all 5 scoped kinds
    assert.match(code, /pub expanded:\s*std::collections::HashMap<usize,\s*bool>/);
    assert.match(code, /pub score:\s*std::collections::HashMap<usize,\s*i32>/);
    assert.match(code, /pub weight:\s*std::collections::HashMap<usize,\s*f32>/);
    assert.match(code, /pub note:\s*std::collections::HashMap<usize,\s*String>/);
    assert.match(code, /pub tags:\s*std::collections::HashMap<usize,\s*Vec<String>>/);

    // Scoped reads with default fallbacks
    assert.match(code, /state\.expanded\.get\(&index\)\.copied\(\)\.unwrap_or\(false\)/);
    assert.match(code, /state\.score\.get\(&index\)\.copied\(\)\.unwrap_or\(0_i32\)/);
    assert.match(code, /state\.weight\.get\(&index\)\.copied\(\)\.unwrap_or\(1\.5_f32\)/);
    assert.match(code, /state\.note\.get\(&index\)\.map\(\|s\| s\.as_str\(\)\)\.unwrap_or\(""\)/);

    // Scoped setters & ops pass runtime loop index
    assert.match(code, /SetExpanded\(usize,\s*bool\)/);
    assert.match(code, /SetNote\(usize,\s*String\)/);
    assert.match(code, /FormatNote\(usize,\s*String\)/);
    assert.match(code, /ToggleExpanded\(usize\)/);
    assert.match(code, /IncScore\(usize\)/);
    assert.match(code, /RemoveTags\(usize,\s*usize\)/);
    assert.match(
      code,
      /move \|v\|\s*\{?\s*RouteEvent::Local\(\s*page_home::Message::SetNote\(\s*index,\s*v,?\s*\),?\s*\)\s*\}?/,
    );
    assert.match(
      code,
      /move \|v\|\s*\{?\s*RouteEvent::Local\(\s*page_home::Message::SetExpanded\(\s*index,\s*v,?\s*\),?\s*\)\s*\}?/,
    );

    // Dynamic set_expr (standalone & batched)
    assert.match(code, /SetFlag\(bool\)/);
    assert.match(
      code,
      /RouteEvent::Local\(\s*page_home::Message::SetFlag\(\s*draki_ops::not\(state\.flag\),?\s*\),?\s*\)/,
    );
    assert.match(code, /BatchPicked\(String,\s*i32\)/);
    assert.match(
      code,
      /RouteEvent::Local\(\s*page_home::Message::BatchPicked\(\s*AsRef::<str>::as_ref\(&item\)\.to_string\(\),\s*\(index\)\s*as\s*i32,?\s*\),?\s*\)/,
    );

    // Loop-scoped expression was NOT hoisted out of <For>
    assert.doesNotMatch(code, /let __draki_c\d+\s*=\s*draki_ops::str_to_upper/);
  });

  test("emits composable batch(setOpen(false), actions.save(), route.push('/docs'), theme.toggle) across page, layout, and shortcuts", () => {
    const saveAction = createContractAction<[]>("Save");
    const homeEval = runWithEvalContext({}, (ctx) => {
      const route = useRoute();
      const theme = useTheme();
      const [open, setOpen] = useUiState(true, "open");
      useShortcut(
        "CmdOrCtrl+S",
        batch(setOpen(false), saveAction(), route.push("/docs"), theme.toggle),
      );
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Show, { when: open, children: jsx(Text, { children: "Open" }) }),
            jsx(Button, {
              onClick: batch(
                setOpen(false),
                saveAction(),
                route.push("/docs"),
                route.clearError,
                theme.toggle,
              ),
              children: "ApplyAll",
            }),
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

    const layoutEval = runWithEvalContext({}, (ctx) => {
      const route = useRoute();
      const theme = useTheme();
      const [drawer, setDrawer] = useUiState(true, "drawer");
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Show, { when: drawer, children: jsx(Text, { children: "Drawer" }) }),
            jsx(Button, {
              onClick: batch(setDrawer(false), route.push("/docs"), theme.toggle),
              children: "LayoutGo",
            }),
            {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "children" },
              rawChildren: [],
            },
          ],
        }),
        { allowSlot: true },
      );
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/layout.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "HomeData",
      messageName: "HomeMsg",
      enums: [],
      fields: [],
      methods: [{ name: "save", kind: "action", params: [] }],
    };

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
          slotNames: [],
          parallelSlotIndices: [],
          ir: layoutEval,
        },
      ],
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
          layoutIndices: [0],
          contract,
          ir: homeEval,
        },
        {
          segments: [{ kind: "static", name: "docs" }],
          tsxPath: "app/docs/page.tsx",
          variantName: "Docs",
          moduleName: "page_docs",
          appMsgVariant: "PageDocs",
          viewFnName: "view_page_docs",
          params: [],
          layoutIndices: [0],
          ir: {
            version: 1,
            kind: "page",
            source: "app/docs/page.tsx",
            root: validateAndLowerNode(jsx(Text, { children: "Docs" })),
          },
        },
      ],
    };

    for (const devtools of [false, true]) {
      const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out", { devtools }));
      assertValidRustSyntax(code);
      const compact = code.replace(/\s+/g, " ");
      assert.match(compact, /pub enum RouteEvent<M>[^}]*Batch\(Vec<RouteEvent<M>>\)/);
      assert.match(compact, /pub enum AppMessage[^}]*Batch\(Vec<AppMessage>\)/);
      assert.match(compact, /AppMessage::Batch\(msgs\) =>/);
      assert.match(
        compact,
        /RouteEvent::Batch\(\s*vec!\[[^\]]*RouteEvent::Local\(\s*page_home_combined::Message::Ui\([^\]]*RouteEvent::Local\(\s*page_home_combined::Message::Data\([^\]]*RouteEvent::Router\(\s*RouterMessage::Push\(\s*Location::parse\(\s*"\/docs",?\s*\),?\s*\),?\s*\)[^\]]*RouteEvent::Router\(\s*RouterMessage::ClearError,?\s*\)[^\]]*RouteEvent::Theme\(\s*ThemeMessage::Toggle,?\s*\)/,
      );
      assert.match(
        compact,
        /AppMessage::Batch\(\s*vec!\[[^\]]*AppMessage::LayoutRoot\([^\]]*AppMessage::Router\(\s*RouterMessage::Push\(\s*Location::parse\(\s*"\/docs",?\s*\),?\s*\),?\s*\)[^\]]*AppMessage::Theme\(\s*ThemeMessage::Toggle,?\s*\)/,
      );
      assert.match(
        compact,
        /KeyCode::KeyS, false, false,?\s*\)\s*\.matches_event\(event, input_focused\)\s*\{\s*return Some\(\s*AppMessage::Batch\(\s*vec!\[[^\]]*AppMessage::PageHome\(\s*page_home_combined::Message::Ui\([^\]]*AppMessage::PageHome\(\s*page_home_combined::Message::Data\([^\]]*AppMessage::Router\(\s*RouterMessage::Push\(\s*Location::parse\(\s*"\/docs",?\s*\),?\s*\),?\s*\)[^\]]*AppMessage::Theme\(\s*ThemeMessage::Toggle,?\s*\)/,
      );
      assert.match(compact, /\.into_app_message\(AppMessage::PageHome\)/);
    }
  });

  test("emits NumExpr arithmetic (num_add/sub/mul/div/rem), <ScrollArea onScroll>, and <Markdown source> parity", () => {
    const onScrollAction = createContractAction<[]>("OnScrollPing");
    const onScrollFloat = createContractAction<[number]>("OnScrollY", { payload: true });

    const evalRes = runWithEvalContext({}, (ctx) => {
      const [a] = useUiState(10, "a");
      const [b] = useUiState(3, "b");
      const [intOffset, setIntOffset] = useUiState(0, "intOffset");
      const [floatOffset, setFloatOffset] = useUiState(0.5, "floatOffset");
      const [mdSrc, setMdSrc] = useUiState("# Title", "mdSrc");

      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Text, { children: a.add(b) }),
            jsx(Text, { children: a.sub(2) }),
            jsx(Text, { children: a.mul(b) }),
            jsx(Text, { children: a.div(2) }),
            jsx(Text, { children: a.rem(b) }),
            jsx(ScrollArea, {
              id: "scroll-int",
              onScroll: setIntOffset,
              children: jsx(Text, { children: intOffset }),
            }),
            jsx(ScrollArea, {
              onScroll: setFloatOffset,
              children: jsx(Text, { children: floatOffset }),
            }),
            jsx(ScrollArea, {
              onScroll: onScrollFloat,
              children: jsx(Text, { children: "ContractFloat" }),
            }),
            jsx(ScrollArea, {
              onScroll: onScrollAction,
              children: jsx(Text, { children: "UnitScroll" }),
            }),
            jsx(Markdown, {
              source: "# Static Heading\n\nBody text",
              style: { fontSize: 15 },
            }),
            jsx(Markdown, {
              source: mdSrc,
              onLinkClick: setMdSrc,
            }),
          ],
        }),
      );
      return { root, decls: ctx.localStates.decls };
    });

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "ScrollData",
      messageName: "ScrollMsg",
      enums: [],
      fields: [],
      methods: [
        { name: "on_scroll_ping", kind: "action", params: [] },
        {
          name: "on_scroll_y",
          kind: "action",
          params: [{ name: "y", rustType: "f32", tsType: "number" }],
        },
      ],
    };

    const code = emitSinglePageApp(
      {
        version: 1,
        kind: "page",
        source: "app/page.tsx",
        local_states: evalRes.decls,
        root: evalRes.root,
      },
      contract,
    );
    assertValidRustSyntax(code);

    // NumExpr arithmetic
    assert.match(code, /draki_ops::num_add\(\(state\.ui\.a\)\s*as\s*f64,\s*\(state\.ui\.b\)\s*as\s*f64\)/);
    assert.match(code, /draki_ops::num_sub\(\(state\.ui\.a\)\s*as\s*f64,\s*2\.0_f64\)/);
    assert.match(code, /draki_ops::num_mul\(\(state\.ui\.a\)\s*as\s*f64,\s*\(state\.ui\.b\)\s*as\s*f64\)/);
    assert.match(code, /draki_ops::num_div\(\(state\.ui\.a\)\s*as\s*f64,\s*2\.0_f64\)/);
    assert.match(code, /draki_ops::num_rem\(\(state\.ui\.a\)\s*as\s*f64,\s*\(state\.ui\.b\)\s*as\s*f64\)/);

    // ScrollArea.onScroll (int setter rounds f32 -> i32; float setter & contract action pass f32; unit action ignores vp)
    assert.match(
      code,
      /\.on_scroll\(move \|vp\|[\s\S]*?SetIntOffset\(vp\.absolute_offset\(\)\.y\.round\(\) as i32\)/,
    );
    assert.match(
      code,
      /\.on_scroll\(move \|vp\|[\s\S]*?SetFloatOffset\(vp\.absolute_offset\(\)\.y\)/,
    );
    assert.match(
      code,
      /\.on_scroll\(move \|vp\|[\s\S]*?OnScrollY\(vp\.absolute_offset\(\)\.y\)/,
    );
    assert.match(code, /\.on_scroll\(\{[\s\S]*?OnScrollPing[\s\S]*?move \|_\| __draki_msg\.clone\(\)/);

    // Markdown.source parity + onLinkClick wiring
    assert.match(code, /let __draki_md_source: &str = "# Static Heading\\n\\nBody text";/);
    assert.match(code, /let __draki_md_source: &str = AsRef::<str>::as_ref\(&state\.ui\.md_src\);/);
    assert.match(
      code,
      /iced::widget::markdown::view\(\s*markdown_cache\.get\(\s*__draki_md_source\s*\),[\s\S]*?\.map\(\s*(?:move\s+)?\|v\|[\s\S]*?SetMdSrc\(\s*v\s*\)/,
    );
    assert.match(code, /iced::widget::markdown::parse\(source\)/);
    assert.match(
      code,
      /Settings::with_text_size\(\s*15\.0_f32,\s*to_iced_theme\(theme_mode\.mode\),?\s*\)/,
    );
  });

  test("emits static and dynamic disabled guards on Slider, Select, Radio, and ComboBox (including trackComboBoxFocus and layout AppMessage::Noop)", () => {
    const evalPage = runWithEvalContext({}, (ctx) => {
      const [locked, setLocked] = useUiState(false, "locked");
      const [vol, setVol] = useUiState(50, "vol");
      const [choice, setChoice] = useUiState("a", "choice");
      const [opts] = useUiState(["a", "b"], "opts");
      const [comboVal, setComboVal] = useUiState("Rust", "comboVal");
      const [comboQuery, setComboQuery] = useUiState("", "comboQuery");
      useShortcut("mod+k", setLocked.toggle);

      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Slider, { value: vol, disabled: true, onChange: setVol }),
            jsx(Slider, { value: vol, disabled: locked, onChange: setVol }),
            jsx(Select, {
              options: ["a", "b"],
              value: choice,
              disabled: true,
              onChange: setChoice,
            }),
            jsx(Select, {
              options: ["a", "b"],
              value: choice,
              disabled: locked,
              onChange: setChoice,
            }),
            jsx(Select, {
              options: opts,
              value: choice,
              disabled: locked,
              onChange: setChoice,
            }),
            jsx(Radio, {
              label: "Static A",
              value: "a",
              selected: choice,
              disabled: true,
              onSelect: setChoice,
            }),
            jsx(Radio, {
              label: "Dyn B",
              value: "b",
              selected: choice,
              disabled: locked,
              onSelect: setChoice,
            }),
            jsx(ComboBox, {
              options: ["Rust", "TypeScript"],
              value: comboVal,
              disabled: true,
              onSelect: setComboVal,
              onQueryChange: setComboQuery,
            }),
            jsx(ComboBox, {
              options: ["Rust", "TypeScript"],
              value: comboVal,
              disabled: locked,
              onSelect: setComboVal,
              onQueryChange: setComboQuery,
            }),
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

    const evalLayout = runWithEvalContext({}, (ctx) => {
      const [layoutLocked] = useUiState(false, "layoutLocked");
      const [layoutVol, setLayoutVol] = useUiState(25, "layoutVol");
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Slider, { value: layoutVol, disabled: true, onChange: setLayoutVol }),
            jsx(Slider, { value: layoutVol, disabled: layoutLocked, onChange: setLayoutVol }),
            {
              [Symbol.for("draki.hnode")]: true,
              tag: "Slot",
              spec: { tag: "Slot", allowedProps: new Set(["name"]) },
              rawProps: { name: "children" },
              rawChildren: [],
            },
          ],
        }),
        { allowSlot: true },
      );
      return {
        version: 1 as const,
        kind: "layout" as const,
        source: "app/layout.tsx",
        local_states: ctx.localStates.decls,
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
          slotNames: [],
          parallelSlotIndices: [],
          ir: evalLayout,
        },
      ],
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
          layoutIndices: [0],
          ir: evalPage,
        },
      ],
    };

    const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out"));
    assertValidRustSyntax(code);

    const norm = (s: string): string =>
      s
        .replace(/\s+/g, " ")
        .replace(/,\s*\)/g, ")")
        .replace(/\|_\|\s*\{\s*([A-Za-z0-9_:()]+)\s*\}/g, "|_| $1");
    const extractGuardCalls = (src: string): string[] => {
      const out: string[] = [];
      let pos = 0;
      while (true) {
        const idx = src.indexOf("__draki_disabled_guard(", pos);
        if (idx < 0) break;
        const openIdx = idx + "__draki_disabled_guard".length;
        let depth = 0;
        let endIdx = openIdx;
        for (let i = openIdx; i < src.length; i++) {
          if (src[i] === "(") depth++;
          else if (src[i] === ")") {
            depth--;
            if (depth === 0) {
              endIdx = i + 1;
              break;
            }
          }
        }
        out.push(norm(src.slice(idx, endIdx)));
        pos = endIdx;
      }
      return out;
    };

    assert.match(code, /fn __draki_disabled_guard<'a, M: 'a>/);
    const guardBlocks = extractGuardCalls(code);
    assert.equal(guardBlocks.length, 11);
    const hasGuard = (prefix: string, substrs: string[], disabledArg: string): boolean =>
      guardBlocks.some(
        (blk) =>
          (blk.startsWith(`__draki_disabled_guard(${prefix}`) ||
            blk.startsWith(`__draki_disabled_guard( ${prefix}`)) &&
          substrs.every((sub) => blk.includes(sub)) &&
          blk.endsWith(`, ${disabledArg})`),
      );

    // Static disabled: verify both Noop handler AND `__draki_disabled_guard(..., true)` per widget block
    assert.ok(
      hasGuard("iced::widget::slider(", ["|_| RouteEvent::Noop"], "true"),
      "expected static disabled Slider wrapped in __draki_disabled_guard(..., true)",
    );
    assert.ok(
      hasGuard("iced::widget::pick_list(", ["|_| RouteEvent::Noop"], "true"),
      "expected static disabled Select wrapped in __draki_disabled_guard(..., true)",
    );
    assert.ok(
      hasGuard("iced::widget::radio(", ["|_| RouteEvent::Noop"], "true"),
      "expected static disabled Radio wrapped in __draki_disabled_guard(..., true)",
    );
    assert.ok(
      hasGuard(
        "__DrakiComboBoxFocus::new(",
        [
          "iced::widget::combo_box(",
          "__DrakiComboBoxMsg::Selected(RouteEvent::Noop)",
          ".on_input(|_|",
          "__DrakiComboBoxMsg::Inner(RouteEvent::Noop)",
        ],
        "true",
      ),
      "expected static disabled ComboBox wrapped in __draki_disabled_guard(..., true)",
    );

    // Dynamic disabled: verify Noop/Message branch AND `, __draki_disabled)` arg per widget block
    assert.ok(
      hasGuard(
        "iced::widget::slider(",
        [
          "if __draki_disabled { RouteEvent::Noop } else { RouteEvent::Local(page_home::Message::SetVol(v)) }",
        ],
        "__draki_disabled",
      ),
      "expected dynamic disabled Slider wrapped in __draki_disabled_guard(..., __draki_disabled)",
    );
    assert.ok(
      hasGuard(
        "iced::widget::pick_list(",
        [
          '["a", "b"]',
          "if __draki_disabled { RouteEvent::Noop } else { RouteEvent::Local(page_home::Message::SetChoice(v.to_string())) }",
        ],
        "__draki_disabled",
      ),
      "expected dynamic disabled static-options Select wrapped in __draki_disabled_guard(..., __draki_disabled)",
    );
    assert.ok(
      hasGuard(
        "iced::widget::pick_list(",
        [
          "&state.opts[..]",
          "if __draki_disabled { RouteEvent::Noop } else { RouteEvent::Local(page_home::Message::SetChoice(v)) }",
        ],
        "__draki_disabled",
      ),
      "expected dynamic disabled dynamic-options Select wrapped in __draki_disabled_guard(..., __draki_disabled)",
    );
    assert.ok(
      hasGuard(
        "iced::widget::radio(",
        [
          "if __draki_disabled { RouteEvent::Noop } else { RouteEvent::Local(page_home::Message::SetChoice(v.to_string())) }",
        ],
        "__draki_disabled",
      ),
      "expected dynamic disabled Radio wrapped in __draki_disabled_guard(..., __draki_disabled)",
    );
    assert.ok(
      hasGuard(
        "__DrakiComboBoxFocus::new(",
        [
          "iced::widget::combo_box(",
          "if __draki_disabled { __DrakiComboBoxMsg::Selected(RouteEvent::Noop) } else { __DrakiComboBoxMsg::Selected(RouteEvent::Local( page_home::Message::SetComboVal(v))) }",
          "if __draki_disabled { __DrakiComboBoxMsg::Inner(RouteEvent::Noop) } else { __DrakiComboBoxMsg::Inner(RouteEvent::Local( page_home::Message::SetComboQuery(v))) }",
        ],
        "__draki_disabled",
      ),
      "expected dynamic disabled ComboBox wrapped in __draki_disabled_guard(..., __draki_disabled)",
    );

    // Non-shortcut ComboBox path (trackComboBoxFocus === false) emits direct RouteEvent::Noop without __DrakiComboBoxFocus
    const evalPlainCombo = runWithEvalContext({}, (ctx) => {
      const [locked] = useUiState(false, "locked");
      const [comboVal, setComboVal] = useUiState("", "comboVal");
      const [comboQuery, setComboQuery] = useUiState("", "comboQuery");
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(ComboBox, {
              options: ["alpha", "beta"],
              value: comboVal,
              disabled: true,
              onSelect: setComboVal,
              onQueryChange: setComboQuery,
            }),
            jsx(ComboBox, {
              options: ["alpha", "beta"],
              value: comboVal,
              disabled: locked,
              onSelect: setComboVal,
              onQueryChange: setComboQuery,
            }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });
    const plainComboCode = emitSinglePageApp(evalPlainCombo);
    assertValidRustSyntax(plainComboCode);
    assert.doesNotMatch(plainComboCode, /__DrakiComboBoxFocus/);
    const plainBlocks = extractGuardCalls(plainComboCode);
    assert.equal(plainBlocks.length, 2);
    assert.ok(
      plainBlocks[0]!.includes("iced::widget::combo_box(") &&
        plainBlocks[0]!.includes("|_| RouteEvent::Noop") &&
        plainBlocks[0]!.includes(".on_input(|_| RouteEvent::Noop)") &&
        plainBlocks[0]!.endsWith(", true)"),
    );
    assert.ok(
      plainBlocks[1]!.includes("iced::widget::combo_box(") &&
        plainBlocks[1]!.includes(
          "if __draki_disabled { RouteEvent::Noop } else { RouteEvent::Local(page_home::Message::SetComboVal(v)) }",
        ) &&
        plainBlocks[1]!.includes(
          "if __draki_disabled { RouteEvent::Noop } else { RouteEvent::Local(page_home::Message::SetComboQuery(v)) }",
        ) &&
        plainBlocks[1]!.endsWith(", __draki_disabled)"),
    );

    // Layout mode emits AppMessage::Noop + __draki_disabled_guard for both static and dynamic Sliders
    assert.ok(
      hasGuard("iced::widget::slider(", ["|_| AppMessage::Noop"], "true"),
      "expected layout static disabled Slider wrapped in __draki_disabled_guard(..., true)",
    );
    assert.ok(
      hasGuard(
        "iced::widget::slider(",
        ["if __draki_disabled { AppMessage::Noop }"],
        "__draki_disabled",
      ),
      "expected layout dynamic disabled Slider wrapped in __draki_disabled_guard(..., __draki_disabled)",
    );
  });

  test("emits stable keyed <For key={...}> and scoped_by_key HashMap<String, T> state, setters, ops, and batches", () => {
    const dataProxy = createContractModelProxy<{
      items: ListExpr<{ id: NumExpr; slug: StrExpr }>;
    }>({
      structs: {
        Item: { id: "num", slug: "str" },
      },
      fields: {
        items: { listStruct: "Item" },
      },
    });

    const evalRes = runWithEvalContext({}, (ctx) => {
      const [removeIdx] = useUiState(1, "removeIdx");

      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(For, {
              each: dataProxy.items,
              key: (item: { id: NumExpr; slug: StrExpr }) => item.id,
              children: (item: { id: NumExpr; slug: StrExpr }) => {
                const [expanded, setExpanded] = useUiState(false, "expanded");
                const [count, setCount] = useUiState(0, "count");
                const [note, setNote] = useUiState("", "note");
                const [tags, setTags] = useUiState<string[]>(["init"], "tags");
                return jsx(Column, {
                  children: [
                    // Note: `item` is only referenced inside key_expr on useUiState hooks for this branch
                    jsx(Button, {
                      onClick: batch(setExpanded.toggle, setCount.inc(1)),
                      children: "ToggleAndInc",
                    }),
                    jsx(Show, {
                      when: expanded,
                      children: jsx(Column, {
                        children: [
                          jsx(Text, { children: count }),
                          jsx(Input, { value: note, onChange: setNote }),
                          jsx(Button, {
                            onClick: setTags.push(note),
                            children: "PushFromKeyedNote",
                          }),
                          jsx(Button, {
                            onClick: setTags.removeAt(removeIdx),
                            children: "RemoveDynIdx",
                          }),
                          jsx(Button, {
                            onClick: setNote(item.slug),
                            children: "SetExprKeyed",
                          }),
                          jsx(For, {
                            each: tags,
                            children: (tag: StrExpr, tIdx: NumExpr) =>
                              jsx(Button, {
                                onClick: setTags.removeAt(tIdx),
                                children: tag,
                              }),
                          }),
                        ],
                      }),
                    }),
                  ],
                });
              },
            }),
            dataProxy.items.each(
              (_item) => {
                const [pinned, setPinned] = useUiState(false, "pinned");
                return jsx(Button, {
                  onClick: setPinned.toggle,
                  children: pinned.select("Pinned", "Pin"),
                });
              },
              { key: (item) => item.slug.concat("-key") },
            ),
          ],
        }),
      );
      return { root, decls: ctx.localStates.decls };
    });

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "BoardData",
      messageName: "BoardMsg",
      enums: [],
      fields: [],
      methods: [],
    };

    const code = emitSinglePageApp(
      {
        version: 1,
        kind: "page",
        source: "app/page.tsx",
        local_states: evalRes.decls,
        root: evalRes.root,
      },
      contract,
    );
    assertValidRustSyntax(code);

    // HashMap<String, T> declarations in UiState
    assert.match(code, /pub expanded: std::collections::HashMap<String, bool>/);
    assert.match(code, /pub count: std::collections::HashMap<String, i32>/);
    assert.match(code, /pub note: std::collections::HashMap<String, String>/);
    assert.match(code, /pub tags: std::collections::HashMap<String, Vec<String>>/);
    assert.match(code, /pub pinned: std::collections::HashMap<String, bool>/);

    // Keyed reads with &<key_str>
    assert.match(
      code,
      /state\s*\.ui\s*\.expanded\s*\.get\(&item\.id\.to_string\(\)\)\s*\.copied\(\)\s*\.unwrap_or\(false\)/,
    );
    assert.match(
      code,
      /state\s*\.ui\s*\.note\s*\.get\(&item\.id\.to_string\(\)\)\s*\.map\(\|s\| s\.as_str\(\)\)\s*\.unwrap_or\(""\)/,
    );
    assert.match(
      code,
      /state\s*\.ui\s*\.pinned\s*\.get\(&draki_ops::str_concat\(&item\.slug, "-key"\)\)\s*\.copied\(\)\s*\.unwrap_or\(false\)/,
    );

    // Keyed local_setter tuple variant (String, String) + pre-bound __draki_key clone in Fn closure
    assert.match(code, /SetNote\(String, String\)/);
    assert.match(
      code,
      /let __draki_key = item\.id\.to_string\(\);\s*move \|v\|[\s\S]*?SetNote\(\s*__draki_key\.clone\(\),\s*v,?\s*\)/,
    );

    // Batched keyed action clones v safely across multiple ops sharing the same key
    assert.match(code, /BatchExpanded\(String\)/);
    assert.match(
      code,
      /UiMessage::BatchExpanded\(v\)\s*=>\s*\{[\s\S]*?self\.expanded\.entry\(v\.clone\(\)\)\.or_insert\(false\)[\s\S]*?\*self\.count\.entry\(v\.clone\(\)\)\.or_insert\(0\) \+= 1;/,
    );

    // push_from with both key_expr and source_key_expr
    assert.match(code, /PushTags\(String\)/);
    assert.match(
      code,
      /self\.note\.get\(&v\)\.map\(\|s\| s\.as_str\(\)\)[\s\S]*?self\.tags\s*\.entry\(v\)\s*\.or_insert_with/,
    );

    // remove_at with dynamic index_expr AND keyed scope
    assert.match(code, /RemoveTags\(String, usize\)/);
    assert.match(
      code,
      /RemoveTags\(v0, v1\)\s*=>\s*\{[\s\S]*?self\s*\.tags\s*\.entry\(v0\)\s*\.or_insert_with[\s\S]*?if v1 < __entry\.len\(\)\s*\{\s*__entry\.remove\(v1\);/,
    );

    // scanLoopUsage MUST keep `item` (not `_item`) in the second keyed loop where only key_expr uses `item.slug`
    assert.doesNotMatch(code, /state\.data\.items\.iter\(\)\.map\(\|_item\|/);
    assert.match(
      code,
      /state\.data\.items\.iter\(\)\.map\(\|item\|(?:(?!\.iter\(\)\.map\()[\s\S])*?str_concat\(&item\.slug, "-key"\)/,
    );
  });

  test("emits pure-TSX struct and struct_list useUiState with all 7 ops, scoped maps, and draki_ops queries", () => {
    const dataProxy = createContractModelProxy<{
      boards: ListExpr<{ id: StrExpr }>;
    }>({
      structs: {
        Board: { id: "str" },
      },
      fields: {
        boards: { listStruct: "Board" },
      },
    });

    const evalRes = runWithEvalContext({}, (ctx) => {
      const [draft, setDraft] = useUiState("Ship", "draft");
      const [nextPriority] = useUiState(2, "nextPriority");
      const [extraTags] = useUiState<string[]>(["ui", "v2"], "extraTags");
      const [dynIdx] = useUiState(0, "dynIdx");

      const [profile, setProfile] = useUiState(
        { name: "Ada", age: 30, score: 9.5, active: true, tags: ["rust"] },
        "profile",
      );
      const [tasks, setTasks] = useUiState(
        [{ title: "Build", priority: 1, weight: 0.5, done: false, labels: ["p0"] }],
        "tasks",
      );

      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Input, { value: draft, onChange: setDraft }),
            jsx(Show, {
              when: profile.active,
              children: jsx(Text, { children: [profile.name, " (", profile.age, ")"] }),
            }),
            profile.tags.each((tag) => jsx(Text, { children: tag })),
            jsx(Button, { onClick: setProfile.setField("name", "Grace"), children: "StaticName" }),
            jsx(Button, { onClick: setProfile.setField("name", draft), children: "DynName" }),
            jsx(Button, {
              onClick: setProfile.setField("age", profile.age.add(1)),
              children: "IncAge",
            }),
            jsx(Button, {
              onClick: setProfile.setField("tags", ["iced", "rust"]),
              children: "StaticTags",
            }),
            jsx(Button, {
              onClick: setProfile.setField("tags", extraTags),
              children: "DynTags",
            }),
            jsx(Button, { onClick: setProfile.toggleField("active"), children: "ToggleActive" }),
            jsx(Button, { onClick: setProfile.reset, children: "ResetProfile" }),

            // struct_list reads & draki_ops queries
            jsx(Text, { children: tasks.count((t) => t.done) }),
            jsx(Text, { children: tasks.len() }),
            jsx(Show, {
              when: tasks.any((t) => t.done).and(tasks.find((t) => t.done).isSome()),
              children: jsx(Text, { children: "HasDone" }),
            }),
            jsx(Show, {
              when: tasks.all((t) => t.done).or(tasks.get(0).isSome()),
              children: jsx(Text, { children: "AllOrFirst" }),
            }),
            tasks.map((t) => t.title).each((title) => jsx(Text, { children: title })),
            tasks
              .filter((t) => t.done.not())
              .each((t, idx) =>
                jsx(Row, {
                  children: [
                    jsx(Text, { children: t.title }),
                    jsx(Button, {
                      onClick: setTasks.toggleAt(idx, "done"),
                      children: "ToggleAtIdx",
                    }),
                    jsx(Button, {
                      onClick: setTasks.updateAt(idx, { title: draft, done: true }),
                      children: "UpdateAtIdx",
                    }),
                    jsx(Button, {
                      onClick: setTasks.removeAt(idx),
                      children: "RemoveAtIdx",
                    }),
                  ],
                }),
              ),
            jsx(Button, {
              onClick: setTasks.push({
                title: draft,
                priority: nextPriority,
                weight: 1.5,
                done: false,
                labels: ["new"],
              }),
              children: "PushTask",
            }),
            jsx(Button, {
              onClick: setTasks.updateAt(0, { title: "StaticTitle", done: true }),
              children: "UpdateStatic",
            }),
            jsx(Button, {
              onClick: setTasks.toggleAt(dynIdx, "done"),
              children: "ToggleDynIdx",
            }),
            jsx(Button, {
              onClick: setTasks.removeAt(dynIdx),
              children: "RemoveDynIdx",
            }),
            jsx(Button, { onClick: setTasks.clear, children: "ClearTasks" }),
            jsx(Button, { onClick: setTasks.reset, children: "ResetTasks" }),

            // Key-scoped struct & struct_list inside <For key={...}>
            dataProxy.boards.each(
              (_board) => {
                const [card, setCard] = useUiState({ title: "Card", open: false }, "card");
                const [subtasks, setSubtasks] = useUiState(
                  [{ label: "Sub", done: false }],
                  "subtasks",
                );
                return jsx(Column, {
                  children: [
                    jsx(Text, { children: card.title }),
                    jsx(Button, { onClick: setCard.toggleField("open"), children: "ToggleCard" }),
                    jsx(Button, { onClick: setCard.reset, children: "ResetCard" }),
                    subtasks.each((s, sIdx) =>
                      jsx(Row, {
                        children: [
                          jsx(Text, { children: s.label }),
                          jsx(Button, {
                            onClick: setSubtasks.toggleAt(sIdx, "done"),
                            children: "ToggleSub",
                          }),
                        ],
                      }),
                    ),
                    jsx(Button, {
                      onClick: setSubtasks.push({ label: draft, done: false }),
                      children: "PushSub",
                    }),
                    jsx(Button, { onClick: setSubtasks.reset, children: "ResetSub" }),
                  ],
                });
              },
              { key: (b) => b.id },
            ),
          ],
        }),
      );
      return { root, decls: ctx.localStates.decls };
    });

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "WorkspaceData",
      messageName: "WorkspaceMsg",
      enums: [],
      fields: [],
      methods: [],
    };

    const code = emitSinglePageApp(
      {
        version: 1,
        kind: "page",
        source: "app/page.tsx",
        local_states: evalRes.decls,
        root: evalRes.root,
      },
      contract,
    );
    assertValidRustSyntax(code);

    // Generated structs inside UI module
    assert.match(
      code,
      /#\[derive\(Debug, Clone, PartialEq\)\]\s*pub struct UiProfile\s*\{\s*pub name: String,\s*pub age: i32,\s*pub score: f32,\s*pub active: bool,\s*pub tags: Vec<String>,\s*\}/,
    );
    assert.match(
      code,
      /#\[derive\(Debug, Clone, PartialEq\)\]\s*pub struct UiTasksItem\s*\{\s*pub title: String,\s*pub priority: i32,\s*pub weight: f32,\s*pub done: bool,\s*pub labels: Vec<String>,\s*\}/,
    );
    assert.match(code, /pub card: std::collections::HashMap<String, UiCard>/);
    assert.match(code, /pub subtasks: std::collections::HashMap<String, Vec<UiSubtasksItem>>/);
    assert.match(code, /pub fn __draki_default_subtasks\(&self\) -> &'static \[UiSubtasksItem\]/);

    // All 7 new LocalStateOp update arms
    assert.match(code, /self\.profile\.name = "Grace"\.to_string\(\);/);
    assert.match(code, /self\.profile\.name = v;/);
    assert.match(code, /self\.profile\.age = v;/);
    assert.match(code, /self\.profile\.tags = vec!\["iced"\.to_string\(\), "rust"\.to_string\(\)\];/);
    assert.match(code, /self\.profile\.tags = v;/);
    assert.match(code, /self\.profile\.active = !self\.profile\.active;/);
    assert.match(code, /self\.profile = UiProfile\s*\{/);
    assert.match(code, /self\.tasks\.push\(UiTasksItem\s*\{\s*title: v0,\s*priority: v1,\s*weight: 1\.5_f32,\s*done: false,\s*labels: vec!\["new"\.to_string\(\)\]/);
    assert.match(code, /if let Some\(target\) = self\.tasks\.get_mut\(v0\)\s*\{\s*target\.title = v1;\s*target\.done = true;\s*\}/);
    assert.match(code, /if let Some\(target\) = self\.tasks\.get_mut\(0\)\s*\{\s*target\.title = "StaticTitle"\.to_string\(\);\s*target\.done = true;\s*\}/);
    assert.match(code, /if let Some\(target\) = self\.tasks\.get_mut\(v\)\s*\{\s*target\.done = !target\.done;\s*\}/);
    assert.match(code, /if v < self\.tasks\.len\(\)\s*\{\s*self\.tasks\.remove\(v\);\s*\}/);
    assert.match(code, /if !self\.tasks\.is_empty\(\)\s*\{\s*self\.tasks\.clear\(\);\s*\}/);
    assert.match(
      code,
      /let __next = vec!\[UiTasksItem\s*\{[\s\S]*?if self\.tasks != __next\s*\{\s*self\.tasks = __next;\s*\}/,
    );

    // Keyed struct & struct_list ops
    assert.match(
      code,
      /self\.card\s*\.entry\(v\)\s*\.or_insert_with\(\|\|\s*\{?\s*UiCard\s*\{[\s\S]*?__entry\.open = !__entry\.open;/,
    );
    assert.match(
      code,
      /self\.subtasks\s*\.entry\(v0\)\s*\.or_insert_with\(\|\|\s*\{?\s*vec!\[UiSubtasksItem[\s\S]*?\.push\(UiSubtasksItem\s*\{\s*label: v1,\s*done: false,?\s*\}\)/,
    );
    assert.match(
      code,
      /state\s*\.ui\s*\.subtasks\s*\.get\(&item\.id\.to_string\(\)\)\s*\.map\(Vec::as_slice\)\s*\.unwrap_or_else\(\|\| state\.ui\.__draki_default_subtasks\(\)\)\s*\.iter\(\)/,
    );

    // draki_ops queries on struct_list
    assert.match(code, /draki_ops::filter_ref\(&state\.ui\.tasks, \|__u\d+\| draki_ops::not\(__u\d+\.done\)\)/);
    assert.match(code, /draki_ops::count\(&state\.ui\.tasks, \|__u\d+\| __u\d+\.done\)/);
    assert.match(code, /draki_ops::map\(&state\.ui\.tasks, \|__u\d+\| __u\d+\.title\.clone\(\)\)/);
  });

  test("emits dynamic inline styles (layout, typography, hex colors, opacity) and conditionally emits __draki_parse_hex_color", () => {
    // 1. Page with dynamic colors + layout + visual styles across widgets
    const evalDyn = runWithEvalContext({}, (ctx) => {
      const [w] = useUiState(240, "w");
      const [h] = useUiState(120, "h");
      const [pad] = useUiState(16, "pad");
      const [gap] = useUiState(8, "gap");
      const [fontSz] = useUiState(18, "fontSz");
      const [rad] = useUiState(12, "rad");
      const [bw] = useUiState(2, "bw");
      const [op] = useUiState(0.75, "op");
      const [bgHex] = useUiState("#1e293b", "bgHex");
      const [fgHex] = useUiState("#f8fafc", "fgHex");
      const [borderHex] = useUiState("#38bdf8", "borderHex");
      const [txt, setTxt] = useUiState("hi", "txt");
      const [chk, setChk] = useUiState(true, "chk");
      const [vol, setVol] = useUiState(40, "vol");
      const [choice, setChoice] = useUiState("a", "choice");
      const [combo, setCombo] = useUiState("x", "combo");

      const root = validateAndLowerNode(
        jsx(Column, {
          style: { width: w, height: h, padding: pad, gap, maxWidth: w, maxHeight: h },
          children: [
            jsx(Container, {
              style: {
                width: w,
                height: h,
                minWidth: w,
                minHeight: h,
                maxWidth: w,
                maxHeight: h,
                padding: pad,
                backgroundColor: bgHex,
                color: fgHex,
                borderColor: borderHex,
                borderWidth: bw,
                borderRadius: rad,
                opacity: op,
              },
              children: jsx(Text, {
                style: { fontSize: fontSz, color: fgHex },
                children: "HexText",
              }),
            }),
            jsx(Text, {
              style: { fontSize: fontSz, color: fgHex, opacity: op, width: w, height: h },
              children: "OpacityText",
            }),
            jsx(Button, {
              onClick: setChk.toggle,
              style: {
                width: w,
                height: h,
                padding: pad,
                fontSize: fontSz,
                backgroundColor: bgHex,
                color: fgHex,
                borderColor: borderHex,
                borderWidth: bw,
                borderRadius: rad,
                opacity: op,
              },
              children: "DynButton",
            }),
            jsx(Row, {
              style: {
                flexWrap: "wrap",
                width: w,
                height: h,
                padding: pad,
                gap,
                maxWidth: w,
                maxHeight: h,
              },
              children: [
                jsx(Input, {
                  value: txt,
                  onChange: setTxt,
                  style: { width: w, padding: pad, fontSize: fontSz },
                }),
                jsx(Checkbox, {
                  checked: chk,
                  onToggle: setChk,
                  style: { width: w, gap, fontSize: fontSz },
                }),
                jsx(Switch, {
                  checked: chk,
                  onToggle: setChk,
                  style: { width: w, gap, fontSize: fontSz },
                }),
                jsx(Radio, {
                  label: "A",
                  value: "a",
                  selected: choice,
                  onSelect: setChoice,
                  style: { width: w, gap, fontSize: fontSz },
                }),
                jsx(Select, {
                  options: ["a", "b"],
                  value: choice,
                  onChange: setChoice,
                  style: { width: w, padding: pad },
                }),
                jsx(ComboBox, {
                  options: ["x", "y"],
                  value: combo,
                  onSelect: setCombo,
                  style: { width: w, padding: pad, fontSize: fontSz },
                }),
                jsx(Slider, { value: vol, onChange: setVol, style: { width: w, height: h } }),
                jsx(Progress, { value: vol, style: { width: w, height: h } }),
                jsx(Tooltip, {
                  content: "Tip",
                  style: { padding: pad },
                  children: jsx(Text, { children: "Hover" }),
                }),
                jsx(Spacer, { style: { width: w, height: h } }),
                jsx(RichText, {
                  style: { fontSize: fontSz, color: fgHex },
                  children: jsx(Span, { children: "Rich" }),
                }),
                jsx(Svg, {
                  content: "<svg></svg>",
                  style: { width: w, height: h, color: fgHex, opacity: op },
                }),
              ],
            }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const codeWithColors = emitSinglePageApp(evalDyn);
    assertValidRustSyntax(codeWithColors);

    // Helper emitted when dynamic color props are present
    assert.match(codeWithColors, /fn __draki_parse_hex_color\(raw: &str\) -> Option<iced::Color>/);

    // No invalid Iced methods emitted
    assert.doesNotMatch(codeWithColors, /\.min_width\(/);
    assert.doesNotMatch(codeWithColors, /\.min_height\(/);
    // Exactly ONE `.opacity(` call across the entire file — exclusively on `Svg` (never Container/Button/Text)
    const opacityCalls = codeWithColors.match(/\.opacity\(/g) ?? [];
    assert.equal(opacityCalls.length, 1, `Expected .opacity() only on Svg, found ${opacityCalls.length}`);
    assert.match(
      codeWithColors,
      /iced::widget::svg\([\s\S]*?\.opacity\(\(\(state\.op\) as f32\)\.clamp\(0\.0_f32, 1\.0_f32\)\)/,
    );

    // Container dynamic pre-evaluated Copy bindings + style closure + layout methods
    assert.match(codeWithColors, /let __draki_dyn_bg: Option<iced::Color> =\s*__draki_parse_hex_color\(/);
    assert.match(codeWithColors, /let __draki_dyn_color: Option<iced::Color> =\s*__draki_parse_hex_color\(/);
    assert.match(codeWithColors, /let __draki_dyn_border_color: Option<iced::Color> =\s*__draki_parse_hex_color\(/);
    assert.match(codeWithColors, /let __draki_dyn_border_width: f32 =\s*\(\(state\.bw\) as f32\)\.max\(0\.0_f32\);/);
    assert.match(codeWithColors, /let __draki_dyn_radius: f32 =\s*\(\(state\.rad\) as f32\)\.max\(0\.0_f32\);/);
    assert.match(codeWithColors, /let __draki_dyn_opacity: f32 =\s*\(\(state\.op\) as f32\)\.clamp\(0\.0_f32, 1\.0_f32\);/);
    assert.match(codeWithColors, /\.width\(iced::Length::Fixed\(\(\(state\.w\) as f32\)\.max\(0\.0_f32\)\)\)/);
    assert.match(codeWithColors, /\.height\(iced::Length::Fixed\(\(\(state\.h\) as f32\)\.max\(0\.0_f32\)\)\)/);
    assert.match(codeWithColors, /\.padding\(\(\(state\.pad\) as f32\)\.max\(0\.0_f32\)\)/);
    assert.match(codeWithColors, /\.spacing\(\(\(state\.gap\) as f32\)\.max\(0\.0_f32\)\)/);
    assert.match(codeWithColors, /\.size\(\(\(state\.font_sz\) as f32\)\.max\(1\.0_f32\)\)/);
    assert.match(codeWithColors, /scale_alpha\(__draki_dyn_opacity\)/);

    // Anchor dynamic style emission per widget category (avoid matching across sibling widget constructors)
    assert.match(codeWithColors, /iced::widget::text\("OpacityText"\)(?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?scale_alpha\(__draki_dyn_opacity\)/);
    assert.match(codeWithColors, /iced::widget::button\([\s\S]{0,200}"DynButton"(?:(?!iced::widget::(?:text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?scale_alpha\(__draki_dyn_opacity\)/);
    assert.match(codeWithColors, /iced::widget::text_input\((?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?\.size\(\(\(state\.font_sz\) as f32\)\.max\(1\.0_f32\)\)/);
    assert.match(codeWithColors, /iced::widget::checkbox\((?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?\.spacing\(\(\(state\.gap\) as f32\)\.max\(0\.0_f32\)\)/);
    assert.match(codeWithColors, /iced::widget::toggler\((?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?\.spacing\(\(\(state\.gap\) as f32\)\.max\(0\.0_f32\)\)/);
    assert.match(codeWithColors, /iced::widget::radio\((?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?\.spacing\(\(\(state\.gap\) as f32\)\.max\(0\.0_f32\)\)/);
    assert.match(codeWithColors, /iced::widget::pick_list\((?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?\.padding\(\(\(state\.pad\) as f32\)\.max\(0\.0_f32\)\)/);
    assert.match(codeWithColors, /iced::widget::combo_box\((?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?\.padding\(\(\(state\.pad\) as f32\)\.max\(0\.0_f32\)\)/);
    assert.match(codeWithColors, /iced::widget::slider\((?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?\.height\(\(\(state\.h\) as f32\)\.max\(0\.0_f32\)\)/);
    assert.match(codeWithColors, /iced::widget::progress_bar\((?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?\.girth\(\(\(state\.h\) as f32\)\.max\(0\.0_f32\)\)/);
    assert.match(codeWithColors, /iced::widget::tooltip\((?:(?!iced::widget::(?:Space|rich_text|svg|slider|progress_bar)\()[\s\S])*?\.padding\(\(\(state\.pad\) as f32\)\.max\(0\.0_f32\)\)/);
    assert.match(codeWithColors, /iced::widget::Space::new\(\)(?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?\.width\(iced::Length::Fixed\(\(\(state\.w\) as f32\)\.max\(0\.0_f32\)\)\)/);
    assert.match(codeWithColors, /iced::widget::rich_text(?:::<[^>]+>)?\((?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|svg)\()[\s\S])*?\.color_maybe\(__draki_parse_hex_color\(/);

    // Standalone Text dynamic color uses .color_maybe(__draki_parse_hex_color(...))
    assert.match(
      codeWithColors,
      /iced::widget::text\("HexText"\)(?:(?!iced::widget::(?:text|button|container|text_input|checkbox|toggler|radio|pick_list|combo_box|slider|progress_bar|tooltip|Space|rich_text|svg)\()[\s\S])*?\.color_maybe\(__draki_parse_hex_color\(/,
    );

    // 2. Page with ONLY numeric dynamic styles (no bg/color/border_color) omits __draki_parse_hex_color
    const evalNumericOnly = runWithEvalContext({}, (ctx) => {
      const [w] = useUiState(100, "w");
      const root = validateAndLowerNode(
        jsx(Container, {
          style: { width: w },
          children: jsx(Text, { children: "NoColors" }),
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });
    const codeNoColors = emitSinglePageApp(evalNumericOnly);
    assertValidRustSyntax(codeNoColors);
    assert.doesNotMatch(codeNoColors, /__draki_parse_hex_color/);
  });

  test("emits nested structs, empty schema-backed struct lists, set_struct, literal_struct/list, and nested field paths", () => {
    const dataProxy = createContractModelProxy<{
      boards: ListExpr<{ id: StrExpr }>;
    }>({
      structs: { Board: { id: "str" } },
      fields: { boards: { listStruct: "Board" } },
    });

    const taskSchema = structSchema({
      id: "string",
      title: "string",
      done: "bool",
      priority: "int",
      score: "float",
      meta: {
        author: "string",
        views: "int",
      },
      subtasks: [{ label: "string", done: "bool" }],
    });

    const evalRes = runWithEvalContext({}, (ctx) => {
      const [draft] = useUiState("Ship", "draft");
      const [otherUser] = useUiState(
        {
          name: "Grace",
          profile: {
            fullBio: "Compiler pioneer",
            level: 9,
            verified: true,
            address: { city: "NYC", zipCode: 10001 },
          },
          badges: [{ id: 1, title: "Legend" }],
        },
        "otherUser",
      );

      const [user, setUser] = useUiState(
        {
          name: "Ada",
          profile: {
            fullBio: "Rust dev",
            level: 3,
            verified: false,
            address: { city: "London", zipCode: 20002 },
          },
          badges: [{ id: 1, title: "Core" }],
        },
        "user",
      );

      const [users, setUsers] = useUiState(
        [
          {
            id: 1,
            meta: { score: 1, isActive: false },
            subtasks: [{ label: "Init", done: false }],
          },
          {
            id: 2,
            meta: { score: 2.5, isActive: true },
            subtasks: [],
          },
        ],
        "users",
      );

      const [tasks, setTasks] = useUiState([], { name: "tasks", schema: taskSchema });

      useShortcut("CmdOrCtrl+Shift+V", setUser.toggleField("profile.verified"), {
        when: user.profile.verified,
      });

      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            jsx(Text, { children: user.profile.fullBio }),
            jsx(Text, { children: user.profile.address.city }),
            jsx(Text, { children: user.profile.level.add(1) }),
            jsx(Button, {
              onClick: setUser.setField("profile.fullBio", "Systems dev"),
              children: "SetBio",
            }),
            jsx(Button, {
              onClick: setUser.setField("profile.address.zipCode", 30303),
              children: "SetZip",
            }),
            jsx(Button, {
              onClick: setUser.setField("profile", {
                fullBio: "Updated",
                level: user.profile.level.add(1),
                verified: true,
                address: { city: "Paris", zipCode: 75001 },
              }),
              children: "SetWholeProfileDyn",
            }),
            jsx(Button, {
              onClick: setUser.setField("profile", otherUser.profile),
              children: "CopyOtherProfile",
            }),
            jsx(Button, {
              onClick: setUser.setField("profile", user.profile),
              children: "CopySelfProfile",
            }),
            jsx(Button, {
              onClick: setUser.toggleField("profile.verified"),
              children: "ToggleVerified",
            }),
            jsx(Button, {
              onClick: setUser.setField("badges", [{ id: 2, title: "Lead" }]),
              children: "SetBadgesStatic",
            }),
            jsx(Button, {
              onClick: setUser.setField("badges", []),
              children: "ClearBadgesLiteral",
            }),
            jsx(Button, {
              onClick: setUser.setField("badges", [{ id: 3, title: draft }]),
              children: "SetBadgesDyn",
            }),
            jsx(Button, {
              onClick: setUser.setField("badges", otherUser.badges),
              children: "CopyOtherBadges",
            }),
            jsx(Button, {
              onClick: setUser.set(otherUser),
              children: "CopyOtherUser",
            }),
            jsx(Button, {
              onClick: setUser.set(user),
              children: "CopySelfUser",
            }),
            jsx(Button, {
              onClick: setUser.set({
                name: "StaticUser",
                profile: {
                  fullBio: "Bio",
                  level: 1,
                  verified: true,
                  address: { city: "Berlin", zipCode: 10115 },
                },
                badges: [],
              }),
              children: "SetUserStaticLiteral",
            }),
            jsx(Button, {
              onClick: setUsers.push({
                id: 3,
                meta: { score: 4.5, isActive: true },
                subtasks: [{ label: "Ship", done: false }],
              }),
              children: "PushUserStatic",
            }),
            jsx(Button, {
              onClick: setUsers.push({
                id: 4,
                meta: { score: user.profile.level.add(0.5), isActive: false },
                subtasks: [{ label: draft, done: true }],
              }),
              children: "PushUserDyn",
            }),
            jsx(Button, {
              onClick: setUsers.updateAt(0, { "meta.score": 9.5 }),
              children: "UpdateNestedStatic",
            }),
            jsx(Button, {
              onClick: setUsers.toggleAt(0, "meta.isActive"),
              children: "ToggleNestedStatic",
            }),
            users.each((u, idx) =>
              jsx(Row, {
                children: [
                  jsx(Text, { children: u.meta.score }),
                  jsx(Button, {
                    onClick: setUsers.setFieldAt(idx, "meta.score", u.meta.score.add(1)),
                    children: "BumpNestedDyn",
                  }),
                  jsx(Button, {
                    onClick: setUsers.toggleAt(idx, "meta.isActive"),
                    children: "ToggleNestedDyn",
                  }),
                  jsx(Button, {
                    onClick: setTasks.push({
                      id: "t1",
                      title: draft,
                      done: false,
                      priority: idx,
                      score: u.meta.score,
                      meta: { author: "Ada", views: idx },
                      subtasks: [{ label: "Sub", done: false }],
                    }),
                    children: "PushTaskFromLoop",
                  }),
                ],
              }),
            ),
            tasks.each((t) =>
              jsx(Row, {
                children: [
                  jsx(Text, { children: t.title }),
                  jsx(Text, { children: t.meta.author }),
                ],
              }),
            ),
            dataProxy.boards.each(
              (_board) => {
                const [card, setCard] = useUiState(
                  {
                    meta: { title: "Card", pinned: false },
                    items: [{ label: "One", done: false }],
                  },
                  "card",
                );
                return jsx(Column, {
                  children: [
                    jsx(Text, { children: card.meta.title }),
                    card.items.each((it) => jsx(Text, { children: it.label })),
                    jsx(Button, {
                      onClick: setCard.setField("meta.title", "Renamed"),
                      children: "RenameScopedNested",
                    }),
                    jsx(Button, {
                      onClick: setCard.toggleField("meta.pinned"),
                      children: "ToggleScopedNested",
                    }),
                    jsx(Button, {
                      onClick: setCard.set({
                        meta: { title: draft, pinned: true },
                        items: [],
                      }),
                      children: "SetScopedStruct",
                    }),
                  ],
                });
              },
              { key: (b) => b.id },
            ),
          ],
        }),
      );
      return { root, decls: ctx.localStates.decls, shortcuts: ctx.localStates.shortcuts };
    });

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "NestedData",
      messageName: "NestedMsg",
      enums: [],
      fields: [],
      methods: [],
    };

    const code = emitSinglePageApp(
      {
        version: 1,
        kind: "page",
        source: "app/page.tsx",
        local_states: evalRes.decls,
        shortcuts: evalRes.shortcuts,
        root: evalRes.root,
      },
      contract,
    );
    assertValidRustSyntax(code);

    // Depth-first nested struct definitions (children emitted before parents, deduplicated)
    const idxAddr = code.indexOf("pub struct UiUserProfileAddress");
    const idxProf = code.indexOf("pub struct UiUserProfile ");
    const idxBadges = code.indexOf("pub struct UiUserBadgesItem");
    const idxUser = code.indexOf("pub struct UiUser ");
    assert.ok(idxAddr > 0 && idxProf > idxAddr, "UiUserProfileAddress emitted before UiUserProfile");
    assert.ok(idxBadges > 0 && idxUser > idxProf && idxUser > idxBadges, "UiUser emitted after children");
    assert.match(code, /pub profile: UiUserProfile,/);
    assert.match(code, /pub address: UiUserProfileAddress,/);
    assert.match(code, /pub badges: Vec<UiUserBadgesItem>,/);

    // Schema-backed empty struct_list initializes with Vec::new()
    assert.match(code, /pub tasks: Vec<UiTasksItem>,/);
    assert.match(code, /tasks: Vec::new\(\),/);
    assert.match(code, /pub struct UiTasksItemMeta\s*\{\s*pub author: String,\s*pub views: i32,\s*\}/);
    assert.match(code, /pub struct UiTasksItemSubtasksItem\s*\{\s*pub label: String,\s*pub done: bool,\s*\}/);

    // Nested field path ops: set_struct_field, toggle_struct_field, update_struct_at, toggle_struct_at
    assert.match(code, /self\.user\.profile\.full_bio = "Systems dev"\.to_string\(\);/);
    assert.match(code, /self\.user\.profile\.address\.zip_code = 30303;/);
    assert.match(code, /self\.user\.profile\.verified = !self\.user\.profile\.verified;/);
    assert.match(code, /self\.user\.badges = vec!\[UiUserBadgesItem\s*\{\s*id: 2,\s*title: "Lead"\.to_string\(\),?\s*\}\];/);
    assert.match(code, /self\.user\.badges = Vec::new\(\);/);
    assert.match(code, /target\.meta\.score = 9\.5_f32;/);
    assert.match(code, /target\.meta\.score = v1;/);
    assert.match(code, /target\.meta\.is_active = !target\.meta\.is_active;/);

    // Dynamic nested literal_struct and literal_struct_list use qualified UI module path (`page_home_ui::...`)
    assert.match(code, /page_home_ui::UiUserProfile\s*\{/);
    assert.match(code, /page_home_ui::UiUserProfileAddress\s*\{/);
    assert.match(code, /page_home_ui::UiUserBadgesItem\s*\{/);
    assert.match(code, /page_home_ui::UiUsersItemMeta\s*\{/);
    assert.match(code, /page_home_ui::UiTasksItemMeta\s*\{/);

    // set_struct: static literal, same-struct clone, and cross-struct structural copy (UiOtherUser -> UiUser)
    assert.match(code, /self\.user = UiUser\s*\{\s*name: "StaticUser"\.to_string\(\)/);
    assert.match(code, /state\.ui\.user\.clone\(\)/);
    assert.match(code, /let __src0 = &state\.ui\.other_user;\s*page_home_ui::UiUser\s*\{/);
    assert.match(code, /__src0\s*\.badges\s*\.iter\(\)\s*\.map\(\|__it0\|\s*\{?\s*page_home_ui::UiUserBadgesItem/);
    assert.match(code, /state\s*\.ui\s*\.other_user\s*\.badges\s*\.iter\(\)\s*\.map\(\|__it0\|\s*\{?\s*page_home_ui::UiUserBadgesItem/);

    // Key-scoped nested struct reads & mutations
    assert.match(
      code,
      /state\s*\.ui\s*\.card\s*\.get\(&item\.id\.to_string\(\)\)\s*\.map\(\|__s\| __s\.meta\.title\.as_str\(\)\)\s*\.unwrap_or\("Card"\)/,
    );
    assert.match(
      code,
      /state\s*\.ui\s*\.card\s*\.get\(&item\.id\.to_string\(\)\)\s*\.map\(\|__s\| __s\.items\.as_slice\(\)\)\s*\.unwrap_or_else\(\|\| state\.ui\.__draki_default_card\(\)\.items\.as_slice\(\)\)/,
    );
    assert.match(code, /\.meta\s*\.title = "Renamed"\.to_string\(\);/);
    assert.match(code, /__entry\.meta\.pinned = !__entry\.meta\.pinned;/);
    assert.match(
      code,
      /if self\.card\.get\(&__k\) != Some\(&__next\)\s*\{\s*self\.card\.insert\(__k, __next\);\s*\}/,
    );

    // Nested loop usage scanning kept `index` and `item` inside literal_struct push
    assert.match(code, /\.enumerate\(\)\.map\(\|\(index, item\)\|/);
  });

  test("emits dynamic transforms, dynamic_dark_styles, and dynamic_states.hovered with safe move-capture lifetimes", () => {
    const dataProxy = createContractModelProxy<{
      cards: ListExpr<{ id: StrExpr; hoverHex: StrExpr; darkHex: StrExpr }>;
    }>({
      structs: { Card: { id: "str", hoverHex: "str", darkHex: "str" } },
      fields: { cards: { listStruct: "Card" } },
    });

    const evalRes = runWithEvalContext({}, (ctx) => {
      const [s] = useUiState(1.1, "s");
      const [sx] = useUiState(1.2, "sx");
      const [sy] = useUiState(0.8, "sy");
      const [deg] = useUiState(30, "deg");
      const [tx] = useUiState(12, "tx");
      const [ty] = useUiState(-6, "ty");
      const [tf] = useUiState("translateX(8px) scale(1.05)", "tf");
      const [baseOp] = useUiState(0.9, "baseOp");
      const [darkBg] = useUiState("#0f172a", "darkBg");
      const [darkFg] = useUiState("#f8fafc", "darkFg");
      const [darkOp] = useUiState(0.85, "darkOp");
      const [hoverBg] = useUiState("#2563eb", "hoverBg");
      const [hoverBorder] = useUiState("#60a5fa", "hoverBorder");
      const [hoverOp] = useUiState(1.0, "hoverOp");
      const [txt, setTxt] = useUiState("hello", "txt");
      const [checked, setChecked] = useUiState(true, "checked");

      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            // Container with all 7 dynamic transform props
            jsx(Container, {
              style: {
                scale: s,
                scaleX: sx,
                scaleY: sy,
                rotate: deg,
                translateX: tx,
                translateY: ty,
                transform: tf,
              },
              children: jsx(Text, { children: "AllTransforms" }),
            }),
            // Container with dynamic darkStyle only (stays iced::widget::container)
            jsx(Container, {
              style: { backgroundColor: "#ffffff", opacity: baseOp },
              darkStyle: {
                backgroundColor: darkBg,
                color: darkFg,
                borderColor: hoverBorder,
                opacity: darkOp,
              },
              children: jsx(Text, {
                darkStyle: { color: darkFg, opacity: darkOp },
                children: "DarkOnlyCard",
              }),
            }),
            // Container with dynamic hoverStyle + darkStyle + transform (promoted to interactive hover button)
            jsx(Container, {
              style: { padding: 12, backgroundColor: "#1e293b", scale: 1.0 },
              hoverStyle: {
                backgroundColor: "#1d4ed8",
                borderColor: hoverBg,
                opacity: hoverOp,
              },
              darkStyle: {
                backgroundColor: darkBg,
                color: darkFg,
                opacity: darkOp,
              },
              children: jsx(Text, { children: "HoverCard" }),
            }),
            // Button with dynamic hoverStyle, darkStyle, base opacity, and hover transform
            jsx(Button, {
              onClick: setChecked.toggle,
              style: { backgroundColor: "#2563eb", opacity: baseOp },
              hoverStyle: {
                backgroundColor: hoverBg,
                borderColor: hoverBorder,
                opacity: hoverOp,
                translateY: ty,
              },
              darkStyle: {
                backgroundColor: darkBg,
                color: darkFg,
                opacity: darkOp,
              },
              children: "AdaptiveBtn",
            }),
            // RichText with dynamic darkStyle
            jsx(RichText, {
              darkStyle: { color: darkFg, opacity: darkOp },
              children: jsx(Span, { children: "DarkRich" }),
            }),
            // Svg with dynamic rotate, scale, hoverStyle color, darkStyle color & opacity
            jsx(Svg, {
              content: "<svg></svg>",
              style: { rotate: deg, scale: s },
              hoverStyle: { color: hoverBg },
              darkStyle: { color: darkFg, opacity: darkOp },
            }),
            // Input & Checkbox with dynamic hoverStyle & darkStyle
            jsx(Input, {
              value: txt,
              onChange: setTxt,
              hoverStyle: { borderColor: hoverBorder },
              darkStyle: { backgroundColor: darkBg, color: darkFg },
            }),
            jsx(Checkbox, {
              checked,
              onToggle: setChecked,
              hoverStyle: { borderColor: hoverBorder },
              darkStyle: { backgroundColor: darkBg },
            }),
            // Loop referencing `item` ONLY inside hoverStyle & darkStyle (must NOT emit `_item`)
            dataProxy.cards.each((card) =>
              jsx(Button, {
                onClick: setChecked.toggle,
                hoverStyle: { backgroundColor: card.hoverHex },
                darkStyle: { backgroundColor: card.darkHex },
                children: "CardBtn",
              }),
            ),
          ],
        }),
      );
      return { root, decls: ctx.localStates.decls };
    });

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "StyleData",
      messageName: "StyleMsg",
      enums: [],
      fields: [],
      methods: [],
    };

    const code = emitSinglePageApp(
      {
        version: 1,
        kind: "page",
        source: "app/page.tsx",
        local_states: evalRes.decls,
        root: evalRes.root,
      },
      contract,
    );
    assertValidRustSyntax(code);

    // Both runtime helpers emitted
    assert.match(code, /fn __draki_parse_hex_color\(raw: &str\) -> Option<iced::Color>/);
    assert.match(code, /fn __draki_parse_css_transform\(raw: &str\) -> \(f32, f32, f32, f32\)/);

    // Dynamic transforms wrapped with iced::widget::float + move closure capturing Copy f32
    assert.match(
      code,
      /let \(__draki_tf_tx, __draki_tf_ty, __draki_tf_scale, _\) =\s*__draki_parse_css_transform\(AsRef::<str>::as_ref\(&state\.ui\.tf\)\);/,
    );
    assert.match(
      code,
      /let __draki_dyn_scale: f32 =\s*\(\(\(state\.ui\.s\) as f32\)\.max\(0\.001_f32\)\s*\*\s*\(\(\(state\.ui\.sx\) as f32\)\.max\(0\.001_f32\)\s*\*\s*\(\(state\.ui\.sy\) as f32\)\.max\(0\.001_f32\)\)\s*\.sqrt\(\)\s*\*\s*__draki_tf_scale\)\s*\.max\(0\.001_f32\);/,
    );
    assert.match(
      code,
      /let __draki_dyn_tx: f32 =\s*\(\(state\.ui\.tx\) as f32\)\s*\+\s*__draki_tf_tx;/,
    );
    assert.match(
      code,
      /let __draki_dyn_ty: f32 =\s*\(\(state\.ui\.ty\) as f32\)\s*\+\s*__draki_tf_ty;/,
    );
    assert.match(code, /iced::widget::float\([\s\S]*?\.scale\(__draki_dyn_scale\)\s*\.translate\(move \|_, _\| iced::Vector::new\(__draki_dyn_tx, __draki_dyn_ty\)\)/);

    // Container dynamic_dark_styles inside theme closure with Copy pre-bindings
    assert.match(
      code,
      /let __draki_dyn_dark_bg: Option<iced::Color> =\s*__draki_parse_hex_color\(AsRef::<str>::as_ref\(&state\.ui\.dark_bg\)\);/,
    );
    assert.match(
      code,
      /let __draki_dyn_dark_color: Option<iced::Color> =\s*__draki_parse_hex_color\(AsRef::<str>::as_ref\(&state\.ui\.dark_fg\)\);/,
    );
    assert.match(
      code,
      /let __draki_dyn_dark_opacity: f32 =\s*\(\(state\.ui\.dark_op\) as f32\)\.clamp\(0\.0_f32, 1\.0_f32\);/,
    );
    assert.match(code, /if is_dark\s*\{[\s\S]*?if let Some\(__c\) = __draki_dyn_dark_bg/);

    // Hover-interactive Container & Button capture Copy pre-bindings before `move |theme, status|`
    assert.match(
      code,
      /let __draki_dyn_hover_bg: Option<iced::Color> =\s*__draki_parse_hex_color\(AsRef::<str>::as_ref\(&state\.ui\.hover_bg\)\);/,
    );
    assert.match(
      code,
      /let __draki_dyn_hover_border_color: Option<iced::Color> =\s*__draki_parse_hex_color\(AsRef::<str>::as_ref\(&state\.ui\.hover_border\)\);/,
    );
    assert.match(
      code,
      /let __draki_dyn_hover_opacity: f32 =\s*\(\(state\.ui\.hover_op\) as f32\)\.clamp\(0\.0_f32, 1\.0_f32\);/,
    );
    assert.match(code, /iced::widget::button::Status::Hovered =>[\s\S]*?if let Some\(__c\) = __draki_dyn_hover_bg/);
    assert.match(code, /iced::widget::button::Status::Hovered =>[\s\S]*?if let Some\(__c\) = __draki_dyn_hover_border_color/);
    // Non-compounding opacity cascade across hover > dark > base
    assert.match(
      code,
      /let __draki_op = if matches!\(status, iced::widget::button::Status::Hovered\)\s*\{\s*__draki_dyn_hover_opacity\s*\}\s*else if is_dark\s*\{\s*__draki_dyn_dark_opacity\s*\}\s*else\s*\{\s*__draki_dyn_opacity\s*\};/,
    );

    // Svg native rotation + hover Status::Hovered + dark color/opacity
    assert.match(
      code,
      /\.rotation\(iced::Rotation::Floating\(iced::Radians\(\s*\(\(state\.ui\.deg\) as f32\)\.to_radians\(\),?\s*\)\)\)/,
    );
    assert.match(code, /matches!\(status, iced::widget::svg::Status::Hovered\)/);
    assert.match(code, /if theme_mode\.is_dark\(\)\s*\{\s*\(\(state\.ui\.dark_op\) as f32\)\.clamp\(0\.0_f32, 1\.0_f32\)/);

    // Input & Checkbox dynamic hover/dark styles
    assert.match(code, /matches!\(\s*status,\s*iced::widget::text_input::Status::Hovered\s*\|\s*iced::widget::text_input::Status::Focused \{ is_hovered: true \}\s*,?\s*\)/);
    assert.match(code, /matches!\(status, iced::widget::checkbox::Status::Hovered \{ \.\. \}\)/);

    // Loop scanLoopUsage preserves `item` when only referenced inside hoverStyle/darkStyle
    assert.doesNotMatch(code, /state\.data\.cards\.iter\(\)\.map\(\|_item\|/);
    assert.match(code, /state\.data\.cards\.iter\(\)\.map\(\|item\|/);

    // Conditional omission of __draki_parse_css_transform when no `transform` string is used,
    // AND conditional emission of __draki_parse_hex_color when color ONLY appears in darkStyle/hoverStyle
    const evalDarkColorOnly = runWithEvalContext({}, (ctx) => {
      const [darkBg2] = useUiState("#111827", "darkBg2");
      const [s2] = useUiState(1.05, "s2");
      const root = validateAndLowerNode(
        jsx(Container, {
          style: { scale: s2 },
          darkStyle: { backgroundColor: darkBg2 },
          children: jsx(Text, { children: "DarkColorOnly" }),
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });
    const codeDarkColorOnly = emitSinglePageApp(evalDarkColorOnly);
    assertValidRustSyntax(codeDarkColorOnly);
    assert.match(codeDarkColorOnly, /fn __draki_parse_hex_color/);
    assert.doesNotMatch(codeDarkColorOnly, /__draki_parse_css_transform/);
  });

  test("emits loop-scoped clipboard.read & pluginEffect inside <For> and avoids hoisting <Show>-only expressions", () => {
    const evalRes = runWithEvalContext({}, (ctx) => {
      const [rows] = useUiState(["alpha", "beta"] as const, "rows");
      const [showDetail] = useUiState(false, "showDetail");
      const [query] = useUiState("hello", "query");
      const upperQuery = query.toUpper();
      const lowerQuery = query.toLower();
      const root = validateAndLowerNode(
        jsx(Column, {
          children: [
            // Positive control: unconditional repeated expression outside <Show> MUST still hoist
            jsx(Text, { children: lowerQuery }),
            jsx(Text, { children: lowerQuery }),
            jsx(Show, {
              when: showDetail,
              children: jsx(Row, {
                children: [
                  jsx(Text, { children: upperQuery }),
                  jsx(Text, { children: upperQuery }),
                ],
              }),
            }),
            jsx(For, {
              each: rows,
              key: (r: StrExpr) => r,
              children: () => {
                const [clip, setClip] = useUiState("", "clip");
                const [picked, setPicked] = useUiState("", "picked");
                return jsx(Row, {
                  children: [
                    jsx(Button, { onClick: clipboard.read(setClip), children: "Paste" }),
                    jsx(Button, { onClick: dialog.openFile(setPicked), children: "Pick" }),
                    jsx(Text, { children: [clip, picked] }),
                  ],
                });
              },
            }),
          ],
        }),
      );
      return {
        version: 1 as const,
        kind: "page" as const,
        source: "app/page.tsx",
        local_states: ctx.localStates.decls,
        root,
      };
    });

    const code = emitSinglePageApp(evalRes);
    assertValidRustSyntax(code);
    assert.match(code, /ClipboardClip\(String,\s*Option<String>\)/);
    assert.match(code, /self\.clip\.insert\(v0,\s*text\)/);
    assert.match(code, /PluginResultPicked\(String,\s*Option<String>\)/);
    assert.match(code, /self\.picked\.insert\(v0,\s*value\)/);
    assert.match(code, /EmitPluginEventKey\(/);
    // Call-site handlers pass runtime loop key and forward it into clipboard/plugin effects
    assert.match(code, /ClipboardReadClip\(\s*item\.(?:clone|to_string)\(\),?\s*\)/);
    assert.match(code, /PluginDialogPickFile\(\s*item\.(?:clone|to_string)\(\),?\s*\)/);
    assert.match(code, /iced::clipboard::read\(\)\s*\.map\(move \|v\| Message::ClipboardClip\(__draki_clip_key\.clone\(\),\s*v\)\)/);
    // Positive CSE control hoists, while <Show>-only expression stays guarded inside `if state.show_detail`
    assert.match(code, /let __draki_c\d+ = draki_ops::str_to_lower/);
    assert.doesNotMatch(code, /let __draki_c\d+ = draki_ops::str_to_upper/);
    assert.match(code, /if state\.show_detail[\s\S]*draki_ops::str_to_upper/);
  });

  test("emits Windows Segoe UI default font contract (App::DEFAULT_FONT, emitFontStruct fallback) and defers DevToolsPoll frame capture on command drain", () => {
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
              tag: "Text",
              props: {
                weight: { kind: "string", value: "medium" },
              },
              children: [{ kind: "text", value: "Default Medium" }],
            },
          },
          {
            kind: "node",
            node: {
              tag: "Text",
              props: {
                font_family: { kind: "string", value: "Inter" },
                weight: { kind: "string", value: "medium" },
              },
              children: [{ kind: "text", value: "Explicit Inter Medium" }],
            },
          },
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
                      weight: { kind: "string", value: "semibold" },
                    },
                    children: [{ kind: "text", value: "Default Span Semibold" }],
                  },
                },
              ],
            },
          },
          {
            kind: "node",
            node: {
              tag: "RichText",
              props: {
                font_family: { kind: "string", value: "JetBrains Mono" },
              },
              children: [
                {
                  kind: "node",
                  node: {
                    tag: "Span",
                    props: {
                      weight: { kind: "string", value: "semibold" },
                    },
                    children: [{ kind: "text", value: "Inherited Mono Span" }],
                  },
                },
              ],
            },
          },
        ],
      },
    };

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
          ir: doc,
        },
      ],
    };

    const code = formatRustCode(generateAppRouterRs(tree, "/tmp/out", { devtools: true }));
    assertValidRustSyntax(code);

    // 1. App::DEFAULT_FONT & App::settings() default_font contract
    assert.match(
      code,
      /pub const DEFAULT_FONT:\s*iced::Font\s*=\s*if cfg!\(target_os = "windows"\)\s*\{\s*iced::Font::with_name\("Segoe UI"\)\s*\}\s*else\s*\{\s*iced::Font::DEFAULT\s*\};/,
    );
    assert.match(
      code,
      /pub fn settings\(\)\s*->\s*iced::Settings\s*\{\s*iced::Settings\s*\{\s*fonts:\s*Self::fonts\(\),\s*default_font:\s*Self::DEFAULT_FONT,\s*\.\.Default::default\(\)\s*\}\s*\}/,
    );

    // 2. Weight/style without explicit font_family routes Windows to Family::Name("Segoe UI")
    //    instead of cosmic-text's missing "Open Sans" SansSerif (preventing Marlett fallback at 500).
    assert.match(
      code,
      /iced::Font\s*\{\s*family:\s*if cfg!\(target_os = "windows"\)\s*\{\s*iced::font::Family::Name\("Segoe UI"\)\s*\}\s*else\s*\{\s*iced::font::Family::SansSerif\s*\},\s*weight:\s*iced::font::Weight::Medium,\s*\.\.iced::Font::DEFAULT,?\s*\}/,
    );
    assert.match(
      code,
      /iced::Font\s*\{\s*family:\s*if cfg!\(target_os = "windows"\)\s*\{\s*iced::font::Family::Name\("Segoe UI"\)\s*\}\s*else\s*\{\s*iced::font::Family::SansSerif\s*\},\s*weight:\s*iced::font::Weight::Semibold,\s*\.\.iced::Font::DEFAULT,?\s*\}/,
    );

    // 3. Explicit font_family (direct or inherited from parent <RichText>) is preserved verbatim.
    assert.match(
      code,
      /iced::Font\s*\{\s*family:\s*iced::font::Family::Name\("Inter"\),\s*weight:\s*iced::font::Weight::Medium,\s*\.\.iced::Font::DEFAULT,?\s*\}/,
    );
    assert.match(
      code,
      /iced::Font\s*\{\s*family:\s*iced::font::Family::Name\("JetBrains Mono"\),\s*weight:\s*iced::font::Weight::Semibold,\s*\.\.iced::Font::DEFAULT,?\s*\}/,
    );

    // 4. Zero-jitter recorder draw-epoch sync: clean_token + capture_checked_frame_task +
    //    DevToolsFrameSkipped (preserving last_frame_at) + mark_dirty() on all mutating paths
    //    + outermost wrap_frame_bounds_scope_synced.
    const captureStart = code.indexOf("fn maybe_capture_devtools_frame(");
    assert.ok(captureStart > 0);
    const captureBody = extractBraceBlock(code, code.indexOf("{", captureStart)).body;
    assert.match(
      captureBody,
      /let Some\(\(target_window, target_sync\)\) = self\.resolve_devtools_capture_target\(\) else \{\s*return iced::Task::none\(\);\s*\};/,
    );
    assert.match(
      captureBody,
      /let Some\(token\) = target_sync\.clean_token\(hub\) else \{\s*return iced::Task::none\(\);\s*\};/,
    );
    assert.ok(
      !captureBody.includes("self.devtools_last_frame_at = Some("),
      "maybe_capture_devtools_frame must not advance devtools_last_frame_at before clean capture completes",
    );
    assert.ok(captureBody.includes("self.devtools_in_flight_since = Some(now);"));
    assert.ok(captureBody.includes("draki_iced_core::recorder::capture_checked_frame_task("));

    const updateStart = code.indexOf("pub fn update(&mut self, message: AppMessage)");
    assert.ok(updateStart > 0);
    const updateBody = extractBraceBlock(code, code.indexOf("{", updateStart)).body;
    assert.match(updateBody, /AppMessage::Noop\s*=>\s*iced::Task::none\(\),/);
    assert.match(
      updateBody,
      /other\s*=>\s*\{\s*if !self\.devtools\.hub\(\)\.is_active\(\)\s*\{\s*return self\.apply_message\(other\);\s*\}\s*match &other\s*\{[\s\S]*?sec\.surface_sync\.mark_dirty\(\);[\s\S]*?self\.devtools\.surface_sync\(\)\.mark_dirty\(\);/,
    );

    const frameStart = updateBody.indexOf("AppMessage::DevToolsFrame(shot) =>");
    assert.ok(frameStart > 0);
    const frameBody = extractBraceBlock(updateBody, updateBody.indexOf("{", frameStart)).body;
    assert.ok(frameBody.includes("self.devtools_last_frame_at = Some(std::time::Instant::now());"));
    assert.ok(frameBody.includes("self.devtools_in_flight_since = None;"));

    const skippedStart = updateBody.indexOf("AppMessage::DevToolsFrameSkipped =>");
    assert.ok(skippedStart > 0);
    const skippedBody = extractBraceBlock(updateBody, updateBody.indexOf("{", skippedStart)).body;
    assert.ok(skippedBody.includes("self.devtools_frame_in_flight = false;"));
    assert.ok(skippedBody.includes("self.devtools_in_flight_since = None;"));
    assert.ok(
      !skippedBody.includes("devtools_last_frame_at"),
      "DevToolsFrameSkipped must preserve devtools_last_frame_at so the next clean redraw captures immediately",
    );

    const pollStart = updateBody.indexOf("AppMessage::DevToolsPoll =>");
    assert.ok(pollStart > 0);
    const pollBody = extractBraceBlock(updateBody, updateBody.indexOf("{", pollStart)).body;
    const nonEmptyIfIdx = pollBody.indexOf("if !cmds.is_empty()");
    assert.ok(nonEmptyIfIdx >= 0);
    const nonEmptyBlock = extractBraceBlock(pollBody, pollBody.indexOf("{", nonEmptyIfIdx));
    assert.ok(nonEmptyBlock.body.includes("self.devtools.surface_sync().mark_dirty();"));
    assert.ok(
      !nonEmptyBlock.body.includes("maybe_capture_devtools_frame"),
      "DevToolsPoll must not capture a screenshot before view()/layout() rebuilds Paragraph Arcs after draining commands",
    );
    const elseTail = pollBody.slice(nonEmptyBlock.endIdx);
    assert.match(elseTail, /else\s*\{\s*self\.maybe_capture_devtools_frame\(\)\s*\}/);

    const viewStart = code.indexOf("pub fn view(&self)");
    assert.ok(viewStart > 0);
    const viewBody = extractBraceBlock(code, code.indexOf("{", viewStart)).body;
    assert.match(
      viewBody,
      /draki_iced_core::devtools::wrap_frame_bounds_scope_synced\(\s*draki_iced_core::recorder::wrap_with_pointer_overlay\([\s\S]*?self\.devtools\.surface_sync\(\)\.as_ref\(\),?\s*\)/,
    );
  });

  test("emits zero-copy draki_ops::filter_ref for read-only paths, CSE hoisting, chains, and safe owned fallbacks", async () => {
    interface TaskExpr {
      readonly title: StrExpr;
      readonly done: BoolExpr;
      readonly urgent: BoolExpr;
    }
    interface GroupExpr {
      readonly items: ListExpr<string>;
    }
    interface Model {
      readonly tasks: ListExpr<TaskExpr>;
      readonly groups: ListExpr<GroupExpr>;
      readonly tags: ListExpr<string>;
      readonly flags: ListExpr<boolean>;
      readonly query: StrExpr;
      visible_items(): ListExpr<string>;
      extra_items(): ListExpr<string>;
    }

    const model = createContractModelProxy<Model>({
      structs: {
        Task: { title: "str", done: "bool", urgent: "bool" },
        Group: { items: "list_str" },
      },
      fields: {
        tasks: { listStruct: "Task" },
        groups: { listStruct: "Group" },
        tags: "list_str",
        flags: "list_bool",
        query: "str",
      },
      getters: {
        visible_items: { kind: "list_str", isList: true },
        extra_items: { kind: "list_str", isList: true },
      },
    });
    const submitTasks = createContractAction<[ListExpr<TaskExpr>]>("SubmitTasks");

    await registerTailwindStylePlugin();
    let evalRes: { root: ReturnType<typeof validateAndLowerNode>; decls: any[] };
    try {
      evalRes = runWithEvalContext({}, (ctx) => {
        // 1. Read-only CSE: used in .isEmpty(), .len(), data_styles, BOOL_ARG_OPS, and <For each={...}>
        const activeTasks = model.tasks.filter((t) => t.done.not());
        // 2. Mixed read-only + owned: used in .len() AND contract action payload -> MUST stay owned `filter`
        const ownedMixed = model.tasks.filter((t) => t.urgent);
        // 3. Chained filter on hoisted borrowed filter + unhoisted chain
        const chained = activeTasks.filter((t) => t.title.containsCi(model.query));
        // 4. Temporary sources (`method_call().filter(...)`, distinct unhoisted getters):
        //    - In <For each={...}> -> MUST fall back to owned `draki_ops::filter` (no E0716)
        //    - In scalar .len() -> borrows temp via `draki_ops::filter_ref(&(state.data.extra_items()), ...)`
        const tempForEach = model.visible_items().filter((s) => s.containsCi("a"));
        const tempForLen = model.extra_items().filter((s) => s.containsCi("b"));

        const root = validateAndLowerNode(
          jsx(Column, {
            children: [
              // CSE hoisted borrowed filter: .len(), .isEmpty(), data_styles, BOOL_ARG_OPS, and <For each>
              jsx(Container, {
                "data-active": activeTasks,
                class: "data-[active]:bg-blue-600",
                children: jsx(Text, { children: activeTasks.len() }),
              }),
              jsx(Show, {
                when: model.flags.any((f) => f).and(activeTasks as unknown as BoolExpr),
                children: jsx(Text, { children: "FlagsAndActive" }),
              }),
              jsx(Show, {
                when: activeTasks.isEmpty(),
                fallback: jsx(For, {
                  each: activeTasks,
                  children: (t: TaskExpr) => jsx(Text, { children: t.title }),
                }),
                children: jsx(Text, { children: "No active tasks" }),
              }),
            // Unhoisted <Show when={list.filter(...)}> truthiness -> borrows via filter_ref
            jsx(Show, {
              when: model.tags.filter((tag) => tag.containsCi(model.query)),
              children: jsx(Text, { children: "Has matching tags" }),
            }),
            // Unhoisted <For each={list.filter(...)}> on strings -> zero-clone `item`
            jsx(For, {
              each: model.tags.filter((tag) => tag.isEmpty().not()),
              children: (tag: StrExpr) => jsx(Text, { children: tag }),
            }),
            // Mixed read-only + owned -> falls back to owned `draki_ops::filter`
            jsx(Text, { children: ownedMixed.len() }),
            jsx(Button, {
              onPress: submitTasks(ownedMixed),
              children: jsx(Text, { children: "Submit" }),
            }),
            // Temporary source: <For> falls back to owned `filter`, .len() uses `filter_ref`
            jsx(For, {
              each: tempForEach,
              children: (s: StrExpr) => jsx(Text, { children: s }),
            }),
            jsx(Text, { children: tempForLen.len() }),
            // Chained .filter().filter() (both on hoisted __draki_c0 and unhoisted) + .any() / .all() / .count()
            jsx(Text, { children: chained.len() }),
            jsx(Show, {
              when: chained.any((t) => t.urgent),
              children: jsx(Text, { children: "Any urgent" }),
            }),
            jsx(Text, {
              children: model.tags
                .filter((tag) => tag.isEmpty().not())
                .filter((tag) => tag.containsCi("x"))
                .len(),
            }),
            jsx(Show, {
              when: model.flags.filter((f) => f).all((f) => f),
              children: jsx(Text, { children: "All filtered flags true" }),
            }),
            jsx(Text, { children: model.flags.filter((f) => f).count((f) => f) }),
            // Nested loop_item and op_var filter sources
            jsx(For, {
              each: model.groups,
              children: (g: GroupExpr) =>
                jsx(Text, { children: g.items.filter((s) => s.containsCi(model.query)).len() }),
            }),
            jsx(Show, {
              when: model.groups.any((g) => g.items.filter((s) => s.containsCi("a")).len().gt(0)),
              children: jsx(Text, { children: "Has matching group" }),
            }),
            // Scoped local state (`&[String]`, empty AND seeded LazyLock) passed to `filter_ref` without redundant `&`
            jsx(For, {
              each: model.tags,
              children: (_tag: StrExpr) => {
                const [rowTags] = useUiState([] as string[], "row_tags");
                const [seededTags] = useUiState(["seed-a", "seed-b"], "seeded_tags");
                return jsx(Column, {
                  children: [
                    jsx(Text, {
                      children: rowTags.filter((s) => s.isEmpty().not()).len(),
                    }),
                    jsx(Text, {
                      children: seededTags.filter((s) => s.contains("a")).len(),
                    }),
                    jsx(For, {
                      each: seededTags.filter((s) => s.contains("b")),
                      children: (s: StrExpr) => jsx(Text, { children: s }),
                    }),
                  ],
                });
              },
            }),
          ],
        }),
      );
      return { root, decls: ctx.localStates.decls };
    });
    } finally {
      setActiveStylePlugin(null);
    }

    const contract: RustContractSpec = {
      rsPath: "app/page.rs",
      genTsPath: "app/.draki/page.gen.ts",
      structName: "FilterState",
      messageName: "FilterMsg",
      enums: [],
      fields: [],
      methods: [
        { name: "visible_items", kind: "getter", params: [], returnRustType: "Vec<String>" },
        { name: "extra_items", kind: "getter", params: [], returnRustType: "Vec<String>" },
        { name: "submit_tasks", kind: "action", params: [{ name: "tasks", rustType: "Vec<Task>", tsType: "Task[]" }] },
      ],
    };

    const code = emitSinglePageApp(
      {
        version: 1,
        kind: "page",
        source: "app/page.tsx",
        local_states: evalRes.decls,
        root: evalRes.root,
      },
      contract,
    );
    assertValidRustSyntax(code);

    // 1. CSE hoisted borrowed filter: `let __draki_cN = draki_ops::filter_ref(...)` + data_styles + BOOL_ARG_OPS + `.iter().copied()`
    const activeMatch = code.match(
      /let (__draki_c\d+) = draki_ops::filter_ref\(&state\.data\.tasks, \|(__u\d+)\| draki_ops::not\(\2\.done\)\);/,
    );
    assert.ok(activeMatch, `expected hoisted filter_ref for activeTasks:\n${code}`);
    const activeIdent = activeMatch![1]!;
    assert.ok(code.includes(`draki_ops::len(&${activeIdent})`));
    assert.ok(code.includes(`draki_ops::is_empty(&${activeIdent})`));
    assert.ok(code.includes(`!${activeIdent}.is_empty()`));
    assert.match(
      code,
      new RegExp(`draki_ops::and\\([^;]+,\\s*!${activeIdent}\\.is_empty\\(\\),?\\s*\\)`),
    );
    assert.match(
      code,
      new RegExp(
        `${activeIdent}\\s*\\.iter\\(\\)\\s*\\.copied\\(\\)\\s*\\.map\\(\\|item\\| iced::Element::from\\(iced::widget::text\\(&item\\.title\\)\\)\\)`,
      ),
    );

    // 2. Unhoisted `<Show when={list.filter(...)}>` and `<For each={tags.filter(...)}>` use `filter_ref` with zero clones
    assert.match(
      code,
      /if !draki_ops::filter_ref\(&state\.data\.tags, \|(__u\d+)\| \{?\s*draki_ops::str_contains_ci\(\1, &state\.data\.query\)\s*\}?\)\s*\.is_empty\(\)/,
    );
    assert.match(
      code,
      /draki_ops::filter_ref\(&state\.data\.tags, \|(__u\d+)\| \{?\s*draki_ops::not\(draki_ops::str_is_empty\(\1\)\)\s*\}?\)\s*\.into_iter\(\)\s*\.map\(\|item\| iced::Element::from\(iced::widget::text\(item\)\)\)/,
    );

    // 3. Mixed read-only + owned falls back to owned `draki_ops::filter` (NOT `filter_ref`)
    assert.match(
      code,
      /let __draki_c\d+ = draki_ops::filter\(&state\.data\.tasks, \|(__u\d+)\| \1\.urgent\);/,
    );

    // 4. Temporary `visible_items().filter(...)` / `extra_items().filter(...)`:
    //    - `<For>` falls back to owned `draki_ops::filter(state.data.visible_items(), ...)`
    //    - `.len()` borrows temporary via `draki_ops::filter_ref(&(state.data.extra_items()), ...)`
    assert.match(
      code,
      /draki_ops::filter\(state\.data\.visible_items\(\), \|(__u\d+)\| \{?\s*draki_ops::str_contains_ci\(\1, "a"\)\s*\}?\)\s*\.into_iter\(\)\s*\.map\(\|item\| iced::Element::from\(iced::widget::text\(item\.clone\(\)\)\)\)/,
    );
    assert.match(
      code,
      /draki_ops::len\(draki_ops::filter_ref\(\s*&\(?state\.data\.extra_items\(\)\)?,\s*\|(__u\d+)\|\s*\{?\s*draki_ops::str_contains_ci\(\1, "b"\)\s*\}?,?\s*\)\)/,
    );

    // 5. Chained `.filter().filter()` reuses hoisted borrowed filter + unhoisted `.into_iter().filter(|&__uN| ...)` and `.any`/`.all`/`.count`
    const chainedMatch = code.match(
      new RegExp(
        `let (__draki_c\\d+) = ${activeIdent}\\s*\\.iter\\(\\)\\s*\\.copied\\(\\)\\s*\\.filter\\(\\|&(__u\\d+)\\|\\s*\\{?\\s*draki_ops::str_contains_ci\\(&\\2\\.title, &state\\.data\\.query\\)\\s*\\}?\\)\\s*\\.collect::<Vec<_>>\\(\\);`,
      ),
    );
    assert.ok(chainedMatch, `expected hoisted chained filter_ref:\n${code}`);
    const chainedIdent = chainedMatch![1]!;
    assert.match(
      code,
      /draki_ops::filter_ref\(&state\.data\.tags, \|(__u\d+)\|\s*\{?\s*draki_ops::not\(draki_ops::str_is_empty\(\1\)\)\s*\}?\)\s*\.into_iter\(\)\s*\.filter\(\|&(__u\d+)\|\s*\{?\s*draki_ops::str_contains_ci\(\2, "x"\)\s*\}?\)\s*\.collect::<Vec<_>>\(\)/,
    );
    assert.match(
      code,
      new RegExp(`${chainedIdent}\\s*\\.iter\\(\\)\\s*\\.copied\\(\\)\\s*\\.any\\(\\|(__u\\d+)\\| \\1\\.urgent\\)`),
    );
    assert.match(
      code,
      /draki_ops::filter_ref\(&state\.data\.flags, \|(__u\d+)\| \*\1\)\s*\.into_iter\(\)\s*\.all\(\|(__u\d+)\| \*\2\)/,
    );
    assert.match(
      code,
      /draki_ops::filter_ref\(&state\.data\.flags, \|(__u\d+)\| \*\1\)\s*\.into_iter\(\)\s*\.filter\(\|&(__u\d+)\| \*\2\)\s*\.count\(\)/,
    );

    // 6. Nested `loop_item` and `op_var` filter sources borrow via `filter_ref`
    assert.match(code, /draki_ops::filter_ref\(&item\.items, \|(__u\d+)\|/);
    assert.match(code, /draki_ops::filter_ref\(&(__u\d+)\.items, \|(__u\d+)\|/);

    // 7. Scoped `&[String]` (empty and seeded LazyLock) passed directly to `filter_ref` without redundant `&`
    assert.match(
      code,
      /draki_ops::filter_ref\(\s*state\s*\.ui\s*\.row_tags\s*\.get\(&index\)\s*\.map\(Vec::as_slice\)\s*\.unwrap_or\(&\[\]\),/,
    );
    assert.match(
      code,
      /draki_ops::filter_ref\(\s*\{\s*static __DRAKI_DEFAULT[\s\S]*?state\s*\.ui\s*\.seeded_tags/,
    );
  });

  test("automatically outlines large multi-branch <Show>, MDX linear <Column>, heavy <For>, layout non-slot chrome, and 20+ shortcuts into #[inline(never)] helpers while keeping small views inline", async () => {
    await registerTailwindStylePlugin();
    try {
      const smallDoc = runWithEvalContext({}, (ctx) => {
        const [count, setCount] = useUiState(0, "count");
        // 5 shortcuts (< SHORTCUT_OUTLINE_THRESHOLD = 16) must stay inline in match_shortcut
        for (let i = 0; i < 5; i++) {
          useShortcut(`Alt+${i + 1}`, setCount.inc(1));
        }
        const raw = jsx(Column, {
          children: [
            jsx(Text, { children: count }),
            jsx(Button, { onClick: setCount.inc(1), children: "Inc" }),
          ],
        });
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/page.tsx",
          root: validateAndLowerNode(raw),
          local_states: ctx.localStates.decls,
          shortcuts: ctx.localStates.shortcuts,
        };
      });

      const settingsDoc = runWithEvalContext({}, (ctx) => {
        const [activeTab, setActiveTab] = useUiState("tab_0", "active_tab");
        const [locale] = useUiState("en", "locale");
        const [items] = useUiState(["alpha", "beta", "gamma"], "items");
        const [_compactMode] = useUiState(false, "compact_mode");
        const isZh = locale.eq("zh-CN");

        for (let i = 0; i < 20; i++) {
          useShortcut(`Alt+${String.fromCharCode(65 + i)}`, setActiveTab(`tab_${i}`));
        }

        const tabs = Array.from({ length: 16 }, (_, i) =>
          jsx(Show, {
            when: activeTab.eq(`tab_${i}`),
            children: jsx(Container, {
              class: "w-full p-4 bg-white dark:bg-zinc-900 rounded-xl border border-zinc-200 dark:border-zinc-800",
              children: [
                jsx(Text, {
                  class: "text-sm font-semibold text-zinc-900 dark:text-zinc-100",
                  children: isZh.select(`面板 ${i}`, `Panel ${i}`),
                }),
                jsx(Text, {
                  class: "text-xs text-zinc-500 dark:text-zinc-400",
                  children: isZh.select(`说明 ${i}`, `Description ${i}`),
                }),
                jsx(Button, {
                  class: "px-3 py-1 rounded bg-blue-600 text-white hover:bg-blue-700",
                  onClick: setActiveTab(`tab_${(i + 1) % 16}`),
                  children: `Next ${i}`,
                }),
              ],
            }),
          }),
        );

        const buildIconChain = (): any => {
          let chain: any = jsx(Text, { class: "text-xs dark:text-zinc-200", children: "default" });
          for (let k = 9; k >= 0; k--) {
            const nextFallback = chain;
            chain = jsx(Show, {
              when: activeTab.eq(`icon_${k}`),
              fallback: nextFallback,
              children: jsx(Container, {
                class: "p-1 rounded bg-zinc-100 dark:bg-zinc-800",
                children: jsx(Text, { class: "text-xs dark:text-white", children: `Icon ${k}` }),
              }),
            });
          }
          return chain;
        };

        const heavyFor = jsx(For, {
          each: items,
          children: (item: StrExpr) =>
            jsx(Container, {
              class: "w-full p-2 bg-white dark:bg-zinc-900 rounded",
              children: jsx(Row, {
                class: "w-full gap-2 items-center",
                children: [
                  buildIconChain(),
                  jsx(Text, { class: "text-sm dark:text-zinc-100", children: item }),
                  jsx(Button, {
                    class: "px-2 py-1 rounded bg-blue-500 hover:bg-blue-600",
                    onClick: setActiveTab("tab_0"),
                    children: "Select",
                  }),
                ],
              }),
            }),
        });

        const raw = jsx(ScrollArea, {
          class: "w-full h-full",
          children: jsx(Column, { class: "w-full gap-4 p-4", children: [...tabs, heavyFor] }),
        });
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/settings/page.tsx",
          root: validateAndLowerNode(raw),
          local_states: ctx.localStates.decls,
          shortcuts: ctx.localStates.shortcuts,
        };
      });

      const mdxDoc = runWithEvalContext({}, () => {
        const blocks = Array.from({ length: 40 }, (_, i) =>
          jsx(Container, {
            class: "w-full p-3 bg-white dark:bg-zinc-900 border border-zinc-200 dark:border-zinc-800 rounded-lg",
            children: [
              jsx(Text, {
                class: "text-sm font-semibold text-zinc-900 dark:text-zinc-100",
                children: `Section Heading ${i}`,
              }),
              jsx(Text, {
                class: "text-xs text-zinc-600 dark:text-zinc-400",
                children: `Body paragraph content for section ${i}.`,
              }),
            ],
          }),
        );
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/docs/page.tsx",
          root: validateAndLowerNode(jsx(Column, { class: "w-full gap-3 p-6", children: blocks })),
        };
      });

      // Heavy (>= 14 weight) <Slot /> wrapper so `irNodeContainsSlot` is exercised
      const layoutDoc = runWithEvalContext({}, () => {
        const navButtons = Array.from({ length: 12 }, (_, i) =>
          jsx(Container, {
            class: "w-full px-3 py-2 rounded bg-zinc-100 dark:bg-zinc-800",
            children: [
              jsx(Text, { class: "text-sm font-medium dark:text-white", children: `Nav Item ${i}` }),
              jsx(Text, { class: "text-xs text-zinc-500 dark:text-zinc-400", children: `Sub ${i}` }),
            ],
          }),
        );
        const slotPaneHeader = Array.from({ length: 6 }, (_, i) =>
          jsx(Text, { class: "text-xs dark:text-zinc-300", children: `Pane Header ${i}` }),
        );
        const raw = jsx(Row, {
          class: "w-full h-full",
          children: [
            jsx(Container, {
              class: "w-48 h-full p-3 bg-zinc-50 dark:bg-zinc-950",
              children: jsx(Column, { class: "w-full gap-2", children: navButtons }),
            }),
            jsx(Container, {
              class: "flex-1 h-full p-4 bg-white dark:bg-zinc-950",
              children: [
                ...slotPaneHeader,
                {
                  [Symbol.for("draki.hnode")]: true,
                  tag: "Slot",
                  spec: { tag: "Slot", allowedProps: new Set(["name"]) },
                  rawProps: { name: "children" },
                  rawChildren: [],
                } as any,
              ],
            }),
          ],
        });
        return {
          version: 1 as const,
          kind: "layout" as const,
          source: "app/layout.tsx",
          root: validateAndLowerNode(raw, { allowSlot: true }),
        };
      });

      const tree: AppIrTree = {
        appDir: "/tmp/draki-iced-outline-test/app",
        layouts: [
          {
            tsxPath: "app/layout.tsx",
            segments: [],
            params: [],
            moduleName: "layout_root",
            viewFnName: "view_layout_root",
            fieldName: "root",
            appMsgVariant: "LayoutRoot",
            slotNames: [],
            parallelSlotIndices: [],
            ir: layoutDoc,
          },
        ],
        parallelSlots: [],
        pages: [
          {
            tsxPath: "app/page.tsx",
            segments: [],
            params: [],
            variantName: "Home",
            moduleName: "page_home",
            viewFnName: "view_page_home",
            appMsgVariant: "PageHome",
            layoutIndices: [0],
            ir: smallDoc,
          },
          {
            tsxPath: "app/settings/page.tsx",
            segments: [{ kind: "static", name: "settings" }],
            params: [],
            variantName: "Settings",
            moduleName: "page_settings",
            viewFnName: "view_page_settings",
            appMsgVariant: "PageSettings",
            layoutIndices: [0],
            ir: settingsDoc,
          },
          {
            tsxPath: "app/docs/page.tsx",
            segments: [{ kind: "static", name: "docs" }],
            params: [],
            variantName: "Docs",
            moduleName: "page_docs",
            viewFnName: "view_page_docs",
            appMsgVariant: "PageDocs",
            layoutIndices: [0],
            ir: mdxDoc,
          },
        ],
      };

      const code = generateAppRouterRs(tree, "/tmp/out", { devtools: true });
      assertValidRustSyntax(code);

      const extractBalancedBlock = (src: string, openIdx: number, openCh: "{" | "(" = "{"): string => {
        const closeCh = openCh === "{" ? "}" : ")";
        assert.equal(src[openIdx], openCh);
        let depth = 0;
        let inString = false;
        let escaped = false;
        for (let i = openIdx; i < src.length; i++) {
          const ch = src[i]!;
          if (inString) {
            if (escaped) escaped = false;
            else if (ch === "\\") escaped = true;
            else if (ch === '"') inString = false;
            continue;
          }
          if (ch === '"') {
            inString = true;
          } else if (ch === openCh) {
            depth++;
          } else if (ch === closeCh) {
            depth--;
            if (depth === 0) return src.slice(openIdx, i + 1);
          }
        }
        throw new Error(`unbalanced ${openCh}${closeCh} in generated Rust`);
      };

      const extractHelpers = (prefix: string) => {
        const re = new RegExp(
          `#\\[inline\\(never\\)\\]\\n(?:#\\[allow\\([^\\]]*\\)\\]\\n)*fn (${prefix}\\d+)<'a>\\(([^)]*)\\) -> ([^{]+)\\{`,
          "g",
        );
        return Array.from(code.matchAll(re), (m) => {
          const openBrace = m.index! + m[0]!.length - 1;
          return {
            name: m[1]!,
            params: m[2]!,
            ret: m[3]!.trim(),
            full: code.slice(m.index!, openBrace) + extractBalancedBlock(code, openBrace, "{"),
          };
        });
      };

      const extractFnBody = (src: string, fnHeader: string): string => {
        const start = src.indexOf(fnHeader);
        assert.ok(start >= 0, `expected ${fnHeader} in generated code`);
        const openBrace = src.indexOf("{", start);
        assert.ok(openBrace > start, `expected opening brace for ${fnHeader}`);
        return src.slice(start, openBrace) + extractBalancedBlock(src, openBrace, "{");
      };

      // 1. Small page stays inline (zero outlined view helpers); when total app shortcuts >= 16,
      //    per-page shortcut outlining protects match_shortcut across every page with shortcuts
      assert.ok(!code.includes("fn __draki_view_sub_page_home_"));
      assert.ok(code.includes("fn match_page_page_home_shortcut_0("));
      // Below-threshold standalone app (< 16 total shortcuts) keeps match_shortcut inline
      const smallOnlyCode = generateAppRouterRs(
        {
          ...tree,
          pages: [tree.pages[0]!],
        },
        "/tmp/out",
        { devtools: false },
      );
      assertValidRustSyntax(smallOnlyCode);
      assert.ok(!smallOnlyCode.includes("fn match_page_page_home_shortcut_"));

      // Threshold Box<State>: small 1-field Home stays unboxed; 4-field Settings is Box<State>
      const pageStateEnum = code.slice(
        code.indexOf("pub enum PageState {"),
        code.indexOf("impl PageState {"),
      );
      assert.ok(pageStateEnum.includes("Home(page_home::State),"));
      assert.ok(pageStateEnum.includes("Settings(Box<page_settings::State>),"));
      assert.ok(code.includes("Self::Settings(Box::default())"));

      // 2. Large multi-branch <Show> settings page outlines coalesced branches into #[inline(never)] helpers with `'a` lifetimes
      const settingsHelpers = extractHelpers("__draki_view_sub_page_settings_");
      assert.ok(
        settingsHelpers.length >= 4,
        `expected >= 4 coalesced outlined helpers for Iced settings page, got ${settingsHelpers.length}`,
      );
      const settingsViewBody = extractFnBody(code, "fn view_page_settings<'a>(");
      assert.ok(settingsViewBody.includes("__draki_view_sub_page_settings_0("));
      assert.ok(!settingsViewBody.includes("Panel 0"));

      // 3. Heavy <For> inner 10-branch <Show> chain tail-chunks via #[inline(never)] fn __draki_outline
      assert.match(
        code,
        /#\[inline\(never\)\]\n#\[allow\(dead_code\)\]\nfn __draki_outline<R>\(f: impl FnOnce\(\) -> R\) -> R/,
      );
      const closureOutlines = code.match(/__draki_outline\(\|\| -> iced::Element<'a, _> \{/g) ?? [];
      assert.ok(
        closureOutlines.length >= 1,
        `expected >= 1 tail-chunked __draki_outline call inside <For>, got ${closureOutlines.length}`,
      );

      // 4. MDX-style linear <Column> (0 <Show>, 0 <For>) outlines sibling chunks into Vec helpers & calls them
      const docsHelpers = extractHelpers("__draki_view_sub_page_docs_");
      const docsVecHelpers = docsHelpers.filter((h) => h.ret.startsWith("Vec<iced::Element<'a, "));
      assert.ok(
        docsVecHelpers.length >= 4,
        `expected >= 4 chunked Vec helpers for 40-section Iced MDX page, got ${docsVecHelpers.length}`,
      );
      const docsViewBody = extractFnBody(code, "fn view_page_docs<'a>(");
      assert.ok(!docsViewBody.includes("Section Heading 0"));
      for (const h of docsVecHelpers) {
        assert.ok(docsViewBody.includes(`${h.name}(`), `view_page_docs must call ${h.name}`);
      }

      // 5. Layout outlines heavy sidebar chrome while keeping heavy <Slot> wrapper inline (never moving `children`)
      const layoutHelpers = extractHelpers("__draki_view_sub_layout_root_");
      assert.ok(layoutHelpers.length >= 1, "expected Iced layout chrome to be outlined");
      assert.ok(
        layoutHelpers.some((h) => h.full.includes("Nav Item 11")),
        "brace-balanced helper extraction must inspect full layout helper through Nav Item 11",
      );
      for (const h of layoutHelpers) {
        assert.ok(!h.params.includes("children: iced::Element<'a, AppMessage>"));
        assert.ok(
          !/\.push\(\s*children\s*\)|\(\s*children\s*\)\.into/.test(h.full),
          `Iced layout helper must not move owned slot variable into helper body:\n${h.full}`,
        );
      }
      const layoutViewBody = extractFnBody(code, "fn view_layout_root<'a>(");
      assert.ok(layoutViewBody.includes("__draki_view_sub_layout_root_0("));
      assert.match(layoutViewBody, /\.push\(\s*children\s*\)/);

      // 6. 20 shortcuts (>= 16) chunk into exactly 2 #[inline(never)] helpers (12 + 8) in strict LIFO order
      const shortcutRe =
        /#\[inline\(never\)\]\n\s*#\[allow\([^\]]*\)\]\n\s*fn (match_page_page_settings_shortcut_\d+)\([^{]+\{/g;
      const shortcutHelpers = Array.from(code.matchAll(shortcutRe), (m) => {
        const openBrace = m.index! + m[0]!.length - 1;
        return {
          name: m[1]!,
          full: code.slice(m.index!, openBrace) + extractBalancedBlock(code, openBrace, "{"),
        };
      });
      assert.equal(
        shortcutHelpers.length,
        2,
        `expected exactly 2 shortcut chunks for 20 shortcuts, got ${shortcutHelpers.length}`,
      );
      const [chunk0, chunk1] = shortcutHelpers;
      assert.equal(
        (chunk0!.full.match(/KeyCode::Key[A-T]\b/g) ?? []).length,
        12,
        "chunk 0 must hold first 12 LIFO shortcuts (KeyT..KeyI)",
      );
      assert.equal(
        (chunk1!.full.match(/KeyCode::Key[A-T]\b/g) ?? []).length,
        8,
        "chunk 1 must hold remaining 8 LIFO shortcuts (KeyH..KeyA)",
      );
      assert.ok(chunk0!.full.includes("KeyCode::KeyT") && chunk0!.full.includes("KeyCode::KeyI"));
      assert.ok(chunk1!.full.includes("KeyCode::KeyH") && chunk1!.full.includes("KeyCode::KeyA"));
      assert.ok(
        chunk0!.full.indexOf("KeyCode::KeyT") < chunk0!.full.indexOf("KeyCode::KeyI"),
        "chunk 0 must preserve LIFO declaration order",
      );
      const matchShortcutBody = extractFnBody(code, "fn match_shortcut(");
      const call0Idx = matchShortcutBody.indexOf("self.match_page_page_settings_shortcut_0(");
      const call1Idx = matchShortcutBody.indexOf("self.match_page_page_settings_shortcut_1(");
      assert.ok(call0Idx > 0 && call1Idx > call0Idx, "match_shortcut must invoke shortcut_0 before shortcut_1");

      // 7. Top-level view functions carry #[inline(never)] AND EVERY outlined helper receives DevTools parameters
      for (const viewFn of ["view_page_home", "view_page_settings", "view_page_docs", "view_layout_root"]) {
        assert.match(
          code,
          new RegExp(`#\\[inline\\(never\\)\\]\\n(?:#\\[allow\\([^\\]]*\\)\\]\\n)+fn ${viewFn}<'a>\\(`),
        );
      }
      const allHelpers = extractHelpers("__draki_view_sub_[a-z0-9_]+_");
      assert.ok(allHelpers.length >= 10, `expected >= 10 outlined helpers, got ${allHelpers.length}`);
      for (const h of allHelpers) {
        assert.ok(
          h.params.includes("devtools_hub: &'a draki_iced_core::draki_devtools::DevToolsHub") &&
            h.params.includes("devtools_active: bool"),
          `outlined helper ${h.name} missing DevTools params:\n${h.params}`,
        );
      }
    } finally {
      setActiveStylePlugin(null);
    }
  });

  test("enforces Iced outlining boundaries: root weight 48 vs 49, shortcut 15 vs 16, Box<State> boundaries, CSE hoist isolation, Table inLocalScope, deep wrapper chains, and devtools:false + dynamic [id] params", async () => {
    await registerTailwindStylePlugin();
    try {
      const extractBalancedBlock = (src: string, openIdx: number, openCh: "{" | "(" = "{"): string => {
        const closeCh = openCh === "{" ? "}" : ")";
        assert.equal(src[openIdx], openCh);
        let depth = 0;
        let inString = false;
        let escaped = false;
        for (let i = openIdx; i < src.length; i++) {
          const ch = src[i]!;
          if (inString) {
            if (escaped) escaped = false;
            else if (ch === "\\") escaped = true;
            else if (ch === '"') inString = false;
            continue;
          }
          if (ch === '"') {
            inString = true;
          } else if (ch === openCh) {
            depth++;
          } else if (ch === closeCh) {
            depth--;
            if (depth === 0) return src.slice(openIdx, i + 1);
          }
        }
        throw new Error(`unbalanced ${openCh}${closeCh} in generated Rust`);
      };

      const buildExactWeightDoc = (targetWeight: number) =>
        runWithEvalContext({}, () => {
          // root Column (1) + heavy container (dark Container 2 + 10 plain Texts 10 = 12) = base weight 13
          const extraPlainTexts = targetWeight - 13;
          assert.ok(extraPlainTexts >= 0);
          const children: any[] = [
            ...Array.from({ length: extraPlainTexts }, (_, i) => jsx(Text, { children: `T${i}` })),
            jsx(Container, {
              class: "bg-white dark:bg-zinc-900",
              children: Array.from({ length: 10 }, (_, j) => jsx(Text, { children: `H${j}` })),
            }),
          ];
          return {
            version: 1 as const,
            kind: "page" as const,
            source: "app/boundary/page.tsx",
            root: validateAndLowerNode(jsx(Column, { children })),
          };
        });

      const atThresholdDoc = buildExactWeightDoc(48);
      const overThresholdDoc = buildExactWeightDoc(49);
      assert.equal(estimateIrNodeWeight(atThresholdDoc.root), 48);
      assert.equal(estimateIrNodeWeight(overThresholdDoc.root), 49);

      // Exact shortcut boundary: 15 (inline) vs 16 (outlined)
      const buildShortcutCountDoc = (n: number) =>
        runWithEvalContext({}, (ctx) => {
          const [hits, setHits] = useUiState(0, "hits");
          for (let i = 0; i < n; i++) {
            useShortcut(`Alt+${String.fromCharCode(65 + i)}`, setHits.inc(1));
          }
          return {
            version: 1 as const,
            kind: "page" as const,
            source: `app/sc${n}/page.tsx`,
            root: validateAndLowerNode(jsx(Text, { children: hits })),
            local_states: ctx.localStates.decls,
            shortcuts: ctx.localStates.shortcuts,
          };
        });
      const sc15Code = generateAppRouterRs(
        {
          appDir: "/tmp/sc15",
          layouts: [],
          parallelSlots: [],
          pages: [
            {
              tsxPath: "app/page.tsx",
              segments: [],
              params: [],
              variantName: "Home",
              moduleName: "page_home",
              viewFnName: "view_page_home",
              appMsgVariant: "PageHome",
              layoutIndices: [],
              ir: buildShortcutCountDoc(15),
            },
          ],
        },
        "/tmp/out",
        { devtools: false },
      );
      assertValidRustSyntax(sc15Code);
      assert.ok(!sc15Code.includes("fn match_page_page_home_shortcut_0("), "15 shortcuts must stay inline");

      const sc16Code = generateAppRouterRs(
        {
          appDir: "/tmp/sc16",
          layouts: [],
          parallelSlots: [],
          pages: [
            {
              tsxPath: "app/page.tsx",
              segments: [],
              params: [],
              variantName: "Home",
              moduleName: "page_home",
              viewFnName: "view_page_home",
              appMsgVariant: "PageHome",
              layoutIndices: [],
              ir: buildShortcutCountDoc(16),
            },
          ],
        },
        "/tmp/out",
        { devtools: false },
      );
      assertValidRustSyntax(sc16Code);
      assert.ok(sc16Code.includes("fn match_page_page_home_shortcut_0("), "16 shortcuts must outline into chunks");
      assert.ok(sc16Code.includes("fn match_page_page_home_shortcut_1("), "16 shortcuts must split into 12 + 4");

      // Exact shouldBoxStateUnit boundaries: 3 vs 4 scalar fields, contract fields/structs, heavy kinds incl. markdown_items
      const docWithScalars = (count: number) =>
        runWithEvalContext({}, (ctx) => {
          for (let i = 0; i < count; i++) {
            useUiState(i, `f_${i}`);
          }
          return {
            version: 1 as const,
            kind: "page" as const,
            source: "app/scalars/page.tsx",
            root: validateAndLowerNode(jsx(Text, { children: "ok" })),
            local_states: ctx.localStates.decls,
          };
        });
      const docWithEditor = runWithEvalContext({}, (ctx) => {
        useTextEditor("init", "ed");
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/ed/page.tsx",
          root: validateAndLowerNode(jsx(Text, { children: "ed" })),
          local_states: ctx.localStates.decls,
        };
      });
      const docWithMarkdown = runWithEvalContext({}, (ctx) => {
        useMarkdown("# Hello", "md");
        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/md/page.tsx",
          root: validateAndLowerNode(jsx(Text, { children: "md" })),
          local_states: ctx.localStates.decls,
        };
      });
      assert.equal(shouldBoxStateUnit(docWithScalars(3)), false, "3 scalar fields must stay unboxed");
      assert.equal(shouldBoxStateUnit(docWithScalars(4)), true, "4 scalar fields must box");
      assert.equal(
        shouldBoxStateUnit(docWithScalars(2), {
          rsPath: "page.rs",
          genTsPath: "page.gen.ts",
          structName: "PageModel",
          messageName: "Message",
          enums: [],
          fields: [
            { name: "a", ty: "i32" },
            { name: "b", ty: "i32" },
          ],
          methods: [],
        }),
        true,
        "2 local + 2 contract fields (= 4) must box",
      );
      assert.equal(
        shouldBoxStateUnit(docWithScalars(0), {
          rsPath: "page.rs",
          genTsPath: "page.gen.ts",
          structName: "PageModel",
          messageName: "Message",
          enums: [],
          structs: [{ name: "Row", fields: [{ name: "id", ty: "i32" }] }],
          fields: [],
          methods: [],
        }),
        true,
        "contract with structs must box",
      );
      assert.equal(shouldBoxStateUnit(docWithEditor), true, "single text_editor state must box");
      assert.equal(shouldBoxStateUnit(docWithMarkdown), true, "single useMarkdown (markdown_items) state must box");

      const edgeDoc = runWithEvalContext({}, (ctx) => {
        const params = useParams<{ id: StrExpr }>();
        const [tab, setTab] = useUiState("a", "tab");
        const [items] = useUiState(["alpha", "apricot", "beta"], "items");
        const [_f2] = useUiState(0, "f2");
        const [_f3] = useUiState(false, "f3");

        for (let i = 0; i < 18; i++) {
          useShortcut(`Alt+${String.fromCharCode(65 + i)}`, setTab(params.id));
        }

        const filteredA = items.filter((s) => s.contains("a"));

        const branchA = jsx(Show, {
          when: tab.eq("a"),
          children: jsx(Container, {
            class: "p-4 bg-white dark:bg-zinc-900 rounded-lg border border-zinc-200 dark:border-zinc-800",
            children: [
              jsx(Text, { class: "text-sm dark:text-white", children: ["Count1: ", filteredA.len()] }),
              jsx(Text, { class: "text-sm dark:text-white", children: ["Count2: ", filteredA.len()] }),
              jsx(Text, { class: "text-xs dark:text-zinc-400", children: ["Route: ", params.id] }),
              jsx(Button, { class: "px-2 py-1 rounded bg-blue-600", onClick: setTab("b"), children: "B" }),
              jsx(Button, { class: "px-2 py-1 rounded bg-zinc-200", onClick: setTab("a"), children: "A" }),
            ],
          }),
        });

        const branchB = jsx(Show, {
          when: tab.eq("b"),
          children: jsx(Container, {
            class: "p-4 bg-white dark:bg-zinc-900 rounded-lg border border-zinc-200 dark:border-zinc-800",
            children: [
              jsx(Text, { class: "text-sm dark:text-white", children: ["OtherCount: ", filteredA.len()] }),
              jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Branch B details" }),
              jsx(Button, { class: "px-2 py-1 rounded bg-blue-600", onClick: setTab("a"), children: "Back" }),
              jsx(Button, { class: "px-2 py-1 rounded bg-zinc-200", onClick: setTab("b"), children: "Stay" }),
            ],
          }),
        });

        const dynamicTable = jsx(Table, {
          rows: items,
          columns: [
            {
              header: "Item",
              render: (row: StrExpr) =>
                jsx(Container, {
                  class: "p-2 bg-white dark:bg-zinc-900 rounded border border-zinc-200 dark:border-zinc-800",
                  children: [
                    jsx(Text, { class: "text-sm font-semibold dark:text-white", children: row }),
                    jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Cell Meta 1" }),
                    jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Cell Meta 2" }),
                    jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Cell Meta 3" }),
                    jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Cell Meta 4" }),
                    jsx(Text, { class: "text-xs dark:text-zinc-400", children: "Cell Meta 5" }),
                  ],
                }),
            },
          ],
        });

        let deepChain: any = jsx(Container, {
          class: "p-2 bg-white dark:bg-zinc-900",
          children: [
            jsx(Text, { children: "Deep Leaf 1" }),
            jsx(Text, { children: "Deep Leaf 2" }),
            jsx(Text, { children: "Deep Leaf 3" }),
          ],
        });
        for (let d = 0; d < 9; d++) {
          deepChain = jsx(Container, { class: "p-1", children: deepChain });
        }

        return {
          version: 1 as const,
          kind: "page" as const,
          source: "app/items/[id]/page.tsx",
          root: validateAndLowerNode(
            jsx(Column, {
              class: "w-full gap-4 p-4",
              children: [branchA, branchB, dynamicTable, deepChain],
            }),
          ),
          local_states: ctx.localStates.decls,
          shortcuts: ctx.localStates.shortcuts,
        };
      });

      const makeBoxedLayoutDoc = (source: string) =>
        runWithEvalContext({}, (ctx) => {
          for (let i = 0; i < 4; i++) useUiState(i, `lf_${i}`);
          return {
            version: 1 as const,
            kind: "layout" as const,
            source,
            local_states: ctx.localStates.decls,
            root: validateAndLowerNode(
              jsx(Container, {
                children: {
                  [Symbol.for("draki.hnode")]: true,
                  tag: "Slot",
                  spec: { tag: "Slot", allowedProps: new Set(["name"]) },
                  rawProps: { name: "children" },
                  rawChildren: [],
                } as any,
              }),
              { allowSlot: true },
            ),
          };
        });

      const tree: AppIrTree = {
        appDir: "/tmp/draki-iced-edge-test/app",
        layouts: [
          {
            tsxPath: "app/layout.tsx",
            segments: [],
            params: [],
            moduleName: "layout_root",
            viewFnName: "view_layout_root",
            fieldName: "root",
            appMsgVariant: "LayoutRoot",
            slotNames: [],
            parallelSlotIndices: [],
            ir: makeBoxedLayoutDoc("app/layout.tsx"),
          },
          {
            tsxPath: "app/items/[id]/layout.tsx",
            segments: [
              { kind: "static", name: "items" },
              { kind: "dynamic", name: "id" },
            ],
            params: ["id"],
            moduleName: "layout_items_id",
            viewFnName: "view_layout_items_id",
            fieldName: "items_id",
            appMsgVariant: "LayoutItemsId",
            slotNames: [],
            parallelSlotIndices: [],
            ir: makeBoxedLayoutDoc("app/items/[id]/layout.tsx"),
          },
        ],
        parallelSlots: [],
        errorEntries: [
          {
            kind: "error",
            segments: [],
            tsxPath: "app/error.tsx",
            moduleName: "error_root",
            fieldName: "error_root",
            appMsgVariant: "ErrorRoot",
            viewFnName: "view_error_root",
            params: [],
            layoutIndices: [0],
            ir: docWithMarkdown,
          },
        ],
        pages: [
          {
            tsxPath: "app/under/page.tsx",
            segments: [{ kind: "static", name: "under" }],
            params: [],
            variantName: "Under",
            moduleName: "page_under",
            viewFnName: "view_page_under",
            appMsgVariant: "PageUnder",
            layoutIndices: [0],
            ir: atThresholdDoc,
          },
          {
            tsxPath: "app/over/page.tsx",
            segments: [{ kind: "static", name: "over" }],
            params: [],
            variantName: "Over",
            moduleName: "page_over",
            viewFnName: "view_page_over",
            appMsgVariant: "PageOver",
            layoutIndices: [0],
            ir: overThresholdDoc,
          },
          {
            tsxPath: "app/items/[id]/page.tsx",
            segments: [
              { kind: "static", name: "items" },
              { kind: "dynamic", name: "id" },
            ],
            params: ["id"],
            variantName: "ItemDetail",
            moduleName: "page_item_detail",
            viewFnName: "view_page_item_detail",
            appMsgVariant: "PageItemDetail",
            layoutIndices: [0, 1],
            ir: edgeDoc,
          },
        ],
      };

      const code = generateAppRouterRs(tree, "/tmp/out", { devtools: false });
      assertValidRustSyntax(code);

      // 1. Exact root threshold boundary: weight 48 (<= 48) inline; weight 49 (> 48) outlined
      assert.ok(!code.includes("fn __draki_view_sub_page_under_"));
      assert.ok(code.includes("fn __draki_view_sub_page_over_0<'a>("));

      // Box<State> in dynamic PageState, static + dynamic LayoutStates, and markdown BoundaryStates
      const pageStateEnum = code.slice(
        code.indexOf("pub enum PageState {"),
        code.indexOf("impl PageState {"),
      );
      assert.ok(
        pageStateEnum.includes("ItemDetail { state: Box<page_item_detail::State>, id: String },"),
        "4-field dynamic Iced page must box PageState.state",
      );
      const layoutStatesStruct = code.slice(
        code.indexOf("pub struct LayoutStates {"),
        code.indexOf("impl LayoutStates {"),
      );
      assert.ok(layoutStatesStruct.includes("pub root: Box<layout_root::State>,"));
      assert.ok(
        layoutStatesStruct.includes("pub items_id: Option<LayoutItemsIdDynamicState>,"),
      );
      assert.ok(
        code.includes(
          "pub struct LayoutItemsIdDynamicState {\n    pub state: Box<layout_items_id::State>,",
        ),
      );
      const boundaryStart = code.indexOf("pub struct BoundaryStates {");
      assert.ok(boundaryStart >= 0, "expected pub struct BoundaryStates");
      const boundaryStatesStruct = extractBalancedBlock(
        code,
        code.indexOf("{", boundaryStart),
        "{",
      );
      assert.ok(boundaryStatesStruct.includes("pub error_root: Box<error_root::State>,"));

      const re =
        /#\[inline\(never\)\]\n(?:#\[allow\([^\]]*\)\]\n)*fn (__draki_view_sub_page_item_detail_\d+)<'a>\(([^)]*)\) -> ([^{]+)\{/g;
      const edgeHelpers = Array.from(code.matchAll(re), (m) => {
        const openBrace = m.index! + m[0]!.length - 1;
        return {
          name: m[1]!,
          params: m[2]!,
          ret: m[3]!.trim(),
          full: code.slice(m.index!, openBrace) + extractBalancedBlock(code, openBrace, "{"),
        };
      });
      assert.ok(edgeHelpers.length >= 2, `expected >= 2 coalesced Iced edge helpers, got ${edgeHelpers.length}`);

      // 2. CSE hoist isolation: brace-balanced scan verifies Count1 AND Count2 AND Route
      const branchAHelper = edgeHelpers.find((h) => h.full.includes("Count1:"));
      assert.ok(branchAHelper, "expected branchA to be outlined into its own helper");
      assert.ok(branchAHelper!.full.includes("Count2:"), "brace-balanced extractor must reach Count2:");
      assert.ok(branchAHelper!.full.includes("Route:"), "brace-balanced extractor must reach Route:");
      assert.match(branchAHelper!.full, /let __draki_c0 = draki_ops::filter_ref\(/);
      for (const h of edgeHelpers) {
        const refs = new Set(h.full.match(/\b__draki_c\d+\b/g) ?? []);
        for (const ident of refs) {
          assert.ok(
            h.full.includes(`let ${ident} =`),
            `outlined helper ${h.name} references parent CSE binding ${ident} without defining it locally:\n${h.full}`,
          );
        }
      }

      // 3. Dynamic <Table> cell (`inLocalScope`): verify __draki_outline wraps Cell Meta 1..5 inside `|row|` closure
      const tableHelper = edgeHelpers.find((h) => h.full.includes("Cell Meta 1"));
      assert.ok(tableHelper, "expected dynamic <Table> to reside in an outlined helper");
      const rowClosureIdx = tableHelper!.full.indexOf("|row|");
      const outlineIdx = tableHelper!.full.indexOf("__draki_outline(|| -> iced::Element<'a, _> {", rowClosureIdx);
      const meta1Idx = tableHelper!.full.indexOf("Cell Meta 1", outlineIdx);
      const meta5Idx = tableHelper!.full.indexOf("Cell Meta 5", meta1Idx);
      assert.ok(
        rowClosureIdx >= 0 && outlineIdx > rowClosureIdx && meta1Idx > outlineIdx && meta5Idx > meta1Idx,
        `expected |row| -> __draki_outline -> Cell Meta 1..5 inside ${tableHelper!.name}`,
      );

      // 4. Deep single-child wrapper chain (> 6) breaks MID-CHAIN into an outlined helper
      const deepLeafHelper = edgeHelpers.find((h) => h.full.includes("Deep Leaf 1"));
      assert.ok(deepLeafHelper, "expected 9-deep wrapper chain leaf to be outlined");
      const leafContainerCount = (deepLeafHelper!.full.match(/iced::widget::container\(/g) ?? []).length;
      assert.ok(
        leafContainerCount >= 2 && leafContainerCount <= 6,
        `expected 9-deep single-child chain to break mid-chain (got ${leafContainerCount} containers inside ${deepLeafHelper!.name})`,
      );
      assert.ok(
        code.indexOf(`${deepLeafHelper!.name}(`) !== code.indexOf(`fn ${deepLeafHelper!.name}<`) + 3,
        `expected ${deepLeafHelper!.name} to be invoked by outer mid-chain wrapper`,
      );

      // 5. devtools: false omits DevTools params; dynamic `[id]` params flow into helpers that reference `params` (and elide where unused)
      assert.ok(!code.includes("devtools_hub:"));
      assert.ok(!code.includes("devtools_active: bool"));
      assert.ok(
        branchAHelper!.params.includes("params: ItemDetailParams<'a>"),
        `branchAHelper missing dynamic route params:\n${branchAHelper!.params}`,
      );
      assert.ok(
        !deepLeafHelper!.params.includes("params:"),
        `deepLeafHelper must elide unused dynamic route params:\n${deepLeafHelper!.params}`,
      );
      assert.match(
        code,
        /fn match_page_page_item_detail_shortcut_0\([^)]*params: ItemDetailParams<'_>/,
      );
    } finally {
      setActiveStylePlugin(null);
    }
  });
});
