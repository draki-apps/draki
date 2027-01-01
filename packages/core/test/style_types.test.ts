import assert from "node:assert/strict";
import path from "node:path";
import { describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import {
  Button,
  CSS_STYLE_IR_PROPS,
  Column,
  Container,
  Divider,
  Row,
  Stack,
  StaticEvalError,
  Text,
  transformStylesToIr,
  validateAndLowerNode,
  type CssDeclaration,
  type CssStyleIrProp,
  type PrimitiveSpec,
} from "../src/index.ts";
import { DARK_VISUAL_PROPS } from "../src/guard/prop_helpers.ts";
import { jsx } from "../src/jsx-runtime.ts";
import {
  CSS_STYLE_IR_PROP_NAMES,
  DARK_VISUAL_PROP_NAMES,
  DATA_TYPOGRAPHY_PROP_NAMES,
  DATA_VARIANT_PROP_NAMES,
} from "../src/style/style_types.ts";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../..");

interface TypecheckDiagnostic {
  line: number;
  code: number;
  message: string;
}

interface InvalidStyleCase {
  label: string;
  expr: string;
  expectedCodes: readonly number[];
  expectedPattern: RegExp;
}

function typecheckVirtualTsx(sourceText: string): TypecheckDiagnostic[] {
  const virtualFile = path.join(REPO_ROOT, "packages/core/test/__virtual_style_typecheck__.tsx");
  const options: ts.CompilerOptions = {
    target: ts.ScriptTarget.ES2022,
    module: ts.ModuleKind.ESNext,
    moduleResolution: ts.ModuleResolutionKind.Bundler,
    allowImportingTsExtensions: true,
    strict: true,
    skipLibCheck: true,
    noEmit: true,
    jsx: ts.JsxEmit.ReactJSX,
    jsxImportSource: "@draki/core",
    baseUrl: REPO_ROOT,
    paths: {
      "@draki/core": ["packages/core/src/index.ts"],
      "@draki/core/jsx-runtime": ["packages/core/src/jsx-runtime.ts"],
      "@draki/gpui-core": ["packages/gpui-core/src/index.ts"],
      "@draki/iced-core": ["packages/iced-core/src/index.ts"],
      "@draki/web-core": ["packages/web-core/src/index.ts"],
      "@draki/dnd": ["packages/dnd/src/index.ts"],
      "@draki/virtual": ["packages/virtual/src/index.ts"],
      "@draki/a11y": ["packages/a11y/src/index.ts"],
      "@draki/menu": ["packages/menu/src/index.ts"],
    },
    typeRoots: [
      path.join(REPO_ROOT, "node_modules/@types"),
      path.join(REPO_ROOT, "node_modules/.pnpm/node_modules/@types"),
    ],
    types: ["node"],
  };

  const baseHost = ts.createCompilerHost(options, true);
  const host: ts.CompilerHost = {
    ...baseHost,
    fileExists: (fileName) =>
      path.resolve(fileName) === virtualFile ? true : baseHost.fileExists(fileName),
    readFile: (fileName) =>
      path.resolve(fileName) === virtualFile ? sourceText : baseHost.readFile(fileName),
    getSourceFile: (fileName, languageVersion, onError, shouldCreateNewSourceFile) => {
      if (path.resolve(fileName) === virtualFile) {
        return ts.createSourceFile(fileName, sourceText, languageVersion, true, ts.ScriptKind.TSX);
      }
      return baseHost.getSourceFile(fileName, languageVersion, onError, shouldCreateNewSourceFile);
    },
  };

  const program = ts.createProgram([virtualFile], options, host);
  const sourceFile = program.getSourceFile(virtualFile);
  assert.ok(sourceFile, "virtual TSX source file must be loaded by TypeScript");

  const diagnostics = [
    ...program.getOptionsDiagnostics(),
    ...program.getSyntacticDiagnostics(sourceFile),
    ...program.getSemanticDiagnostics(sourceFile),
  ].filter((d) => d.category === ts.DiagnosticCategory.Error);

  return diagnostics.map((d) => ({
    line:
      d.file && d.start !== undefined
        ? d.file.getLineAndCharacterOfPosition(d.start).line + 1
        : 0,
    code: d.code,
    message: ts.flattenDiagnosticMessageText(d.messageText, " "),
  }));
}

describe("Per-primitive inline style TypeScript constraints", () => {
  test("canonical IR style prop lists have no duplicates and match CSS lowering & visual-only guards", () => {
    assert.equal(CSS_STYLE_IR_PROPS.size, CSS_STYLE_IR_PROP_NAMES.length);
    assert.equal(DARK_VISUAL_PROPS.size, DARK_VISUAL_PROP_NAMES.length);
    assert.equal(
      DATA_VARIANT_PROP_NAMES.length,
      DARK_VISUAL_PROP_NAMES.length + DATA_TYPOGRAPHY_PROP_NAMES.length,
    );
    for (const visualProp of DARK_VISUAL_PROP_NAMES) {
      assert.ok(
        CSS_STYLE_IR_PROPS.has(visualProp),
        `Dark/hover visual prop "${visualProp}" must be a canonical CSS IR prop`,
      );
    }
    for (const dataProp of DATA_VARIANT_PROP_NAMES) {
      assert.ok(
        CSS_STYLE_IR_PROPS.has(dataProp),
        `Data variant prop "${dataProp}" must be a canonical CSS IR prop`,
      );
    }

    const allStylesSpec: PrimitiveSpec = {
      tag: "Container",
      allowedProps: new Set(CSS_STYLE_IR_PROP_NAMES),
      crossAxisProp: "align_x",
    };

    const canonicalSamples: Record<CssStyleIrProp, CssDeclaration> = {
      bg: { property: "background-color", value: "#112233" },
      gradient: { property: "background-image", value: "linear-gradient(to right, #000 0%, #fff 100%)" },
      color: { property: "color", value: "#ffffff" },
      border_color: { property: "border-color", value: "#cccccc" },
      border_width: { property: "border-width", value: "1px" },
      border_left: { property: "border-left-width", value: "1px" },
      border_right: { property: "border-right-width", value: "1px" },
      border_top: { property: "border-top-width", value: "1px" },
      border_bottom: { property: "border-bottom-width", value: "1px" },
      radius: { property: "border-radius", value: "4px" },
      shadow: { property: "box-shadow", value: "0 2px 4px rgba(0,0,0,0.2)" },
      opacity: { property: "opacity", value: "0.5" },
      padding: { property: "padding", value: "8px" },
      width: { property: "width", value: "100px" },
      height: { property: "height", value: "50px" },
      min_width: { property: "min-width", value: "0px" },
      min_height: { property: "min-height", value: "0px" },
      max_width: { property: "max-width", value: "200px" },
      max_height: { property: "max-height", value: "150px" },
      flex: { property: "flex", value: "1 1 0%" },
      flex_shrink: { property: "flex-shrink", value: "0" },
      spacing: { property: "gap", value: "8px" },
      align_x: { property: "justify-content", value: "center" },
      align_y: { property: "align-content", value: "center" },
      clip: { property: "overflow", value: "hidden" },
      wrap: { property: "flex-wrap", value: "wrap" },
      cursor: { property: "cursor", value: "pointer" },
      size: { property: "font-size", value: "14px" },
      line_height: { property: "line-height", value: "1.5" },
      wrapping: { property: "white-space", value: "nowrap" },
      truncate: { property: "text-overflow", value: "ellipsis" },
      weight: { property: "font-weight", value: "600" },
      font_family: { property: "font-family", value: "Geist" },
      font_style: { property: "font-style", value: "italic" },
      underline: { property: "text-decoration-line", value: "underline" },
      strikethrough: { property: "text-decoration", value: "line-through" },
      animate: { property: "animation", value: "pulse 2s infinite" },
      transition: { property: "transition-property", value: "all" },
      duration: { property: "transition-duration", value: "150ms" },
      ease: { property: "transition-timing-function", value: "ease-out" },
    };

    const lowered = transformStylesToIr({
      tag: "Container",
      spec: allStylesSpec,
      inlineDeclarations: Object.values(canonicalSamples),
    });
    assert.deepEqual(Object.keys(lowered.props).sort(), [...CSS_STYLE_IR_PROP_NAMES].sort());

    const darkVisualDecls = DARK_VISUAL_PROP_NAMES.map((key) => canonicalSamples[key]);
    const visualLowered = transformStylesToIr({
      tag: "Container",
      spec: allStylesSpec,
      inlineDarkDeclarations: darkVisualDecls,
      inlineHoverDeclarations: darkVisualDecls,
    });
    assert.deepEqual(Object.keys(visualLowered.darkProps).sort(), [...DARK_VISUAL_PROP_NAMES].sort());
    assert.deepEqual(
      Object.keys(visualLowered.states.hovered ?? {}).sort(),
      [...DARK_VISUAL_PROP_NAMES].sort(),
    );

    for (const key of CSS_STYLE_IR_PROP_NAMES) {
      if (DARK_VISUAL_PROPS.has(key)) continue;
      assert.throws(
        () =>
          transformStylesToIr({
            tag: "Container",
            spec: allStylesSpec,
            inlineHoverDeclarations: [canonicalSamples[key]],
          }),
        (err: unknown) =>
          err instanceof StaticEvalError &&
          new RegExp(`"hoverStyle" variant on <Container> cannot override prop "${key}"`).test(
            err.message,
          ),
      );
    }
  });

  test("accepts valid primitive-specific style, hoverStyle, and darkStyle across packages", () => {
    const fixture = `
import {
  Button,
  Column,
  Container,
  Divider,
  Input,
  Modal,
  MouseArea,
  Opaque,
  RichText,
  Row,
  ScrollArea,
  Span,
  Stack,
  Svg,
  Text,
  type DrakiLayoutStyle,
  type DrakiTextStyle,
  type DrakiVisualStyle,
  type FontRef,
  type NumExpr,
  type StrExpr,
} from "@draki/core";
import { GpuiButton, GpuiGlass, GpuiSidebar, GpuiSurface, GpuiTabBar } from "@draki/gpui-core";
import { Float, Pin, VerticalSlider } from "@draki/iced-core";
import { WebHtml } from "@draki/web-core";
import { Draggable } from "@draki/dnd";
import { VirtualList } from "@draki/virtual";
import { Landmark, SkipLink } from "@draki/a11y";
import { MenuBar } from "@draki/menu";

declare const geist: FontRef;
declare const dynNum: NumExpr;
declare const dynColor: StrExpr;

const _layoutFragment: DrakiLayoutStyle = { width: "100%", padding: 12, gap: 8 };
const _visualFragment: DrakiVisualStyle = { backgroundColor: "#fff", borderRadius: 8 };
const _textFragment: DrakiTextStyle = { fontFamily: geist, fontSize: 14 };
void [_layoutFragment, _visualFragment, _textFragment];

export const validTree = (
  <Stack style={{ width: "100%", height: "100%", overflow: "hidden", scale: 1.0, "--root-bg": "#fff" }}>
    <Container
      style={{
        padding: 16,
        width: "100%",
        minWidth: dynNum,
        maxWidth: 640,
        minHeight: dynNum,
        maxHeight: 480,
        alignItems: "center",
        justifyContent: "center",
        alignContent: "center",
        backgroundColor: "#ffffff",
        color: "#111111",
        fontFamily: geist,
        border: "1px solid #e4e4e7",
        borderRadius: 12,
        boxShadow: "0 4px 12px rgba(0,0,0,0.1)",
        opacity: dynNum,
        transition: "all 150ms ease-out",
      }}
      hoverStyle={{ "--card-bg": "#f4f4f5", backgroundColor: "#f4f4f5", borderColor: dynColor, opacity: dynNum, scale: 1.02 }}
      darkStyle={{ "--card-bg": "#18181b", backgroundColor: "#18181b", border: "1px solid #27272a", color: dynColor, opacity: dynNum, translateY: 2 }}
    >
      <Column style={{ gap: 12, padding: 8, maxWidth: 500, minWidth: 0, minHeight: 0, flex: 1, flexShrink: 0, alignItems: "center", justifyContent: "center", fontFamily: geist }}>
        <Row style={{ gap: 8, minWidth: 0, flexShrink: 0, alignItems: "center", alignContent: "center", flexWrap: "wrap", overflow: "hidden", fontFamily: "Inter" }}>
          <Text
            style={{
              fontFamily: geist,
              fontSize: 14,
              lineHeight: 1.5,
              fontWeight: 600,
              fontStyle: "italic",
              color: "#18181b",
              textAlign: "center",
              textDecoration: "underline",
              whiteSpace: "nowrap",
              textOverflow: "ellipsis",
              flex: 1,
              minWidth: 0,
              opacity: dynNum,
            }}
            darkStyle={{ color: "#fafafa", opacity: dynNum }}
          >
            Hello
          </Text>
          <Button
            style={{ fontFamily: geist, fontSize: 13, padding: "6px 12px", backgroundColor: "#2563eb", color: "#fff", borderRadius: 8, flexShrink: 0 }}
            hoverStyle={{ backgroundColor: "#1d4ed8", translateY: -2 }}
            darkStyle={{ backgroundColor: "#3b82f6" }}
          >
            Click
          </Button>
          <Input value="abc" style={{ fontFamily: geist, fontSize: 13, padding: 8, width: 200, flex: 1, minWidth: 0 }} />
          <RichText style={{ fontFamily: geist, fontSize: 14, color: "#111" }}>
            <Span style={{ fontFamily: geist, color: "#2563eb", padding: "1px 4px", borderRadius: 4 }}>Run</Span>
          </RichText>
          <Svg content="<svg />" style={{ width: 16, height: 16, flexShrink: 0, color: "#111", opacity: 0.7 }} />
          <MouseArea style={{ cursor: "pointer" }} />
          <ScrollArea style={{ width: "100%", height: 200, flex: 1, minHeight: 0, borderBottomWidth: 1, borderColor: "#e4e4e7" }} />
          <Divider style={{ scale: 1 }} />
          <Opaque style={{ translateX: 0 }} />
        </Row>
      </Column>
    </Container>
    <GpuiSurface style={{ padding: 16, gap: 8, opacity: 0.9, backgroundColor: "#fff" }} darkStyle={{ opacity: 0.8 }} />
    <GpuiGlass style={{ padding: 12, opacity: 0.75, borderRadius: 12 }} />
    <GpuiSidebar style={{ width: 240, padding: 12 }} />
    <GpuiTabBar style={{ gap: 4, alignItems: "center" }} />
    <GpuiButton style={{ fontFamily: geist, fontSize: 13, opacity: 0.95 }} />
    <Pin style={{ width: 100, height: 40 }} />
    <Float style={{ scale: 1.1, translateY: -4 }} />
    <VerticalSlider value={50} style={{ width: 24, height: 120, backgroundColor: "#e4e4e7" }} />
    <WebHtml tag="section" style={{ fontFamily: geist, padding: 16, backgroundColor: "#fff" }} />
    <Draggable id="card-1" style={{ padding: 8, borderRadius: 8, backgroundColor: "#fff" }} />
    <VirtualList items={["a", "b"]} style={{ width: "100%", height: 240, borderRadius: 8 }}>
      {(item) => <Text>{item}</Text>}
    </VirtualList>
    <Landmark as="main" style={{ padding: 16, backgroundColor: "#fff", fontFamily: geist }} />
    <SkipLink targetId="main" style={{ fontFamily: geist, padding: 8 }} />
    <MenuBar config={{ items: [] }} style={{ padding: 4 }} itemStyle={{ fontFamily: geist, padding: 4 }} />
    <Modal open={true} backdropStyle={{ backgroundColor: "rgba(0,0,0,0.5)" }} cardStyle={{ padding: 24, borderRadius: 12, fontFamily: geist }} />
  </Stack>
);
`;

    const diagnostics = typecheckVirtualTsx(fixture);
    assert.deepEqual(
      diagnostics,
      [],
      `Expected zero TS errors for valid styles:\n${diagnostics.map((d) => `line ${d.line} [TS${d.code}]: ${d.message}`).join("\n")}`,
    );
  });

  test("rejects unsupported style, hoverStyle, and darkStyle properties with exact TS diagnostics", () => {
    const headerLines = [
      `import { Button, Column, Container, Divider, Input, Modal, Opaque, Row, Stack, Text, type DrakiStyleFor, type FontRef, type NumExpr } from "@draki/core";`,
      `import { GpuiGlass, GpuiSidebar, GpuiSurface } from "@draki/gpui-core";`,
      `import { Pin } from "@draki/iced-core";`,
      `import { Draggable } from "@draki/dnd";`,
      `import { VirtualList } from "@draki/virtual";`,
      `import { Landmark } from "@draki/a11y";`,
      `declare const geist: FontRef;`,
      `declare const dynNum: NumExpr;`,
      `export const invalidCases = [`,
    ];

    const cases: InvalidStyleCase[] = [
      {
        label: "Stack rejects fontFamily",
        expr: `<Stack style={{ fontFamily: geist }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontFamily' does not exist/,
      },
      {
        label: "Stack CSS custom prop does not disable excess-property check for fontFamily",
        expr: `<Stack style={{ "--brand": "#fff", fontFamily: geist }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontFamily' does not exist/,
      },
      {
        label: "Stack rejects single-dash non-custom CSS key",
        expr: `<Stack style={{ "-brand": "#fff" }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'"-brand"' does not exist/,
      },
      {
        label: "Stack rejects backgroundColor",
        expr: `<Stack style={{ backgroundColor: "#ffffff" }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'backgroundColor' does not exist/,
      },
      {
        label: "Stack rejects padding",
        expr: `<Stack style={{ padding: 12 }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'padding' does not exist/,
      },
      {
        label: "Stack rejects dynamic opacity (no visual IR props)",
        expr: `<Stack style={{ opacity: dynNum }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'opacity' does not exist/,
      },
      {
        label: "Stack hoverStyle rejects backgroundColor",
        expr: `<Stack hoverStyle={{ backgroundColor: "#ffffff" }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'backgroundColor' does not exist/,
      },
      {
        label: "Container rejects fontSize",
        expr: `<Container style={{ fontSize: 14 }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontSize' does not exist/,
      },
      {
        label: "Container rejects cursor",
        expr: `<Container style={{ cursor: "pointer" }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'cursor' does not exist/,
      },
      {
        label: "Container rejects static numeric opacity (requires NumExpr)",
        expr: `<Container style={{ opacity: 0.5 }} />`,
        expectedCodes: [2322],
        expectedPattern: /Type 'number' is not assignable to type 'NumExpr'/,
      },
      {
        label: "Container rejects static string opacity (requires NumExpr)",
        expr: `<Container style={{ opacity: "0.5" }} />`,
        expectedCodes: [2322],
        expectedPattern: /Type 'string' is not assignable to type 'NumExpr'/,
      },
      {
        label: "Divider rejects static minWidth",
        expr: `<Divider style={{ minWidth: 0 }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'minWidth' does not exist/,
      },
      {
        label: "Divider rejects flexShrink",
        expr: `<Divider style={{ flexShrink: 0 }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'flexShrink' does not exist/,
      },
      {
        label: "Container darkStyle rejects layout padding",
        expr: `<Container darkStyle={{ padding: 20 }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'padding' does not exist/,
      },
      {
        label: "Container darkStyle CSS var does not disable excess-property check for padding",
        expr: `<Container darkStyle={{ "--bg": "#000", padding: 8 }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'padding' does not exist/,
      },
      {
        label: "Container darkStyle rejects static numeric opacity",
        expr: `<Container darkStyle={{ opacity: 0.5 }} />`,
        expectedCodes: [2322],
        expectedPattern: /Type 'number' is not assignable to type 'NumExpr'/,
      },
      {
        label: "Column rejects dynamic opacity (no visual IR props)",
        expr: `<Column style={{ opacity: dynNum }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'opacity' does not exist/,
      },
      {
        label: "Column rejects textOverflow (no truncate IR prop)",
        expr: `<Column style={{ textOverflow: "ellipsis" }} />`,
        expectedCodes: [2353, 2322, 2561],
        expectedPattern: /'textOverflow' does not exist/,
      },
      {
        label: "Column rejects alignContent (no align_y IR prop)",
        expr: `<Column style={{ alignContent: "center" }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'alignContent' does not exist/,
      },
      {
        label: "Row rejects justifyContent (align_x)",
        expr: `<Row style={{ justifyContent: "center" }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'justifyContent' does not exist/,
      },
      {
        label: "Row rejects textAlign (align_x)",
        expr: `<Row style={{ textAlign: "center" }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'textAlign' does not exist/,
      },
      {
        label: "Opaque rejects flex",
        expr: `<Opaque style={{ flex: 1 }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'flex' does not exist/,
      },
      {
        label: "Input rejects textOverflow",
        expr: `<Input value="x" style={{ textOverflow: "ellipsis" }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'textOverflow' does not exist/,
      },
      {
        label: "Text rejects padding",
        expr: `<Text style={{ padding: 8 }}>Hello</Text>`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'padding' does not exist/,
      },
      {
        label: "Text rejects backgroundColor",
        expr: `<Text style={{ backgroundColor: "#fff" }}>Hello</Text>`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'backgroundColor' does not exist/,
      },
      {
        label: "Text rejects border shorthand",
        expr: `<Text style={{ border: "1px solid #000" }}>Hello</Text>`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'border' does not exist/,
      },
      {
        label: "Text darkStyle rejects fontFamily",
        expr: `<Text darkStyle={{ fontFamily: geist }}>Hello</Text>`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontFamily' does not exist/,
      },
      {
        label: "Button rejects alignItems (neither align_x nor align_y)",
        expr: `<Button style={{ alignItems: "center" }}>Click</Button>`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'alignItems' does not exist/,
      },
      {
        label: "Button hoverStyle rejects padding",
        expr: `<Button hoverStyle={{ padding: 16 }}>Click</Button>`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'padding' does not exist/,
      },
      {
        label: "Divider rejects static CSS width",
        expr: `<Divider style={{ width: 100 }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'width' does not exist/,
      },
      {
        label: "Divider rejects dynamic opacity",
        expr: `<Divider style={{ opacity: dynNum }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'opacity' does not exist/,
      },
      {
        label: "Divider rejects non-numeric transform scale",
        expr: `<Divider style={{ scale: "1.2" }} />`,
        expectedCodes: [2322],
        expectedPattern: /Type 'string' is not assignable to type 'NumInput \| undefined'/,
      },
      {
        label: "Opaque rejects static CSS width",
        expr: `<Opaque style={{ width: 100 }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'width' does not exist/,
      },
      {
        label: "border shorthand requires both border_width and border_color (border_width only)",
        expr: `(() => { const s: DrakiStyleFor<"border_width"> = { border: "1px solid #000" }; return s; })()`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'border' does not exist/,
      },
      {
        label: "border shorthand requires both border_width and border_color (border_color only)",
        expr: `(() => { const s: DrakiStyleFor<"border_color"> = { border: "1px solid #000" }; return s; })()`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'border' does not exist/,
      },
      {
        label: "GpuiSurface rejects fontFamily",
        expr: `<GpuiSurface style={{ fontFamily: geist }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontFamily' does not exist/,
      },
      {
        label: "GpuiGlass rejects fontFamily",
        expr: `<GpuiGlass style={{ fontFamily: geist }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontFamily' does not exist/,
      },
      {
        label: "GpuiSidebar rejects fontFamily",
        expr: `<GpuiSidebar style={{ fontFamily: geist }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontFamily' does not exist/,
      },
      {
        label: "Pin rejects fontFamily",
        expr: `<Pin style={{ fontFamily: geist }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontFamily' does not exist/,
      },
      {
        label: "Draggable rejects fontFamily",
        expr: `<Draggable id="x" style={{ fontFamily: geist }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontFamily' does not exist/,
      },
      {
        label: "VirtualList rejects fontFamily",
        expr: `<VirtualList items={["a"]} style={{ fontFamily: geist }}>{(item) => <Text>{item}</Text>}</VirtualList>`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontFamily' does not exist/,
      },
      {
        label: "Landmark rejects fontSize",
        expr: `<Landmark as="main" style={{ fontSize: 14 }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontSize' does not exist/,
      },
      {
        label: "Modal cardStyle rejects fontSize",
        expr: `<Modal open={true} cardStyle={{ fontSize: 14 }} />`,
        expectedCodes: [2353, 2322],
        expectedPattern: /'fontSize' does not exist/,
      },
    ];

    const firstCaseLine = headerLines.length + 1;
    const fixture = [...headerLines, ...cases.map((c) => `  ${c.expr},`), `];`].join("\n");

    const diagnostics = typecheckVirtualTsx(fixture);
    const expectedLines = new Set<number>();
    cases.forEach((c, idx) => {
      const line = firstCaseLine + idx;
      expectedLines.add(line);
      const lineDiags = diagnostics.filter((d) => d.line === line);
      assert.equal(
        lineDiags.length,
        1,
        `[${c.label}] Expected exactly 1 TS error on line ${line}, got ${lineDiags.length}: ${JSON.stringify(lineDiags)}`,
      );
      const diag = lineDiags[0]!;
      assert.ok(
        c.expectedCodes.includes(diag.code),
        `[${c.label}] Expected TS code in [${c.expectedCodes.join(", ")}], got TS${diag.code}: ${diag.message}`,
      );
      assert.match(
        diag.message,
        c.expectedPattern,
        `[${c.label}] Unexpected TS message: ${diag.message}`,
      );
    });

    const unexpected = diagnostics.filter((d) => !expectedLines.has(d.line));
    assert.deepEqual(
      unexpected,
      [],
      `Unexpected TS errors outside test case lines: ${JSON.stringify(unexpected)}`,
    );
  });

  test("runtime guard agrees with narrowed TypeScript constraints", () => {
    const validStack = validateAndLowerNode(
      jsx(Stack, { style: { width: "100%", height: "100%", overflow: "hidden" } }),
    );
    assert.deepEqual(validStack.props, {
      width: { kind: "length", mode: "fill" },
      height: { kind: "length", mode: "fill" },
      clip: { kind: "boolean", value: true },
    });

    const validText = validateAndLowerNode(
      jsx(Text, { style: { fontFamily: "Geist" }, children: "ok" }),
    );
    assert.deepEqual(validText.props, {
      font_family: { kind: "string", value: "Geist" },
    });

    assert.throws(
      () => validateAndLowerNode(jsx(Stack, { style: { fontFamily: "Geist" } })),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unsupported style attribute "font_family".*on <Stack>/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(jsx(Stack, { hoverStyle: { backgroundColor: "#ffffff" } })),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unsupported style attribute "bg".*on <Stack>/.test(err.message),
    );
    const validContainerFont = validateAndLowerNode(
      jsx(Container, { style: { fontFamily: "Geist" } }),
    );
    assert.deepEqual(validContainerFont.props, {
      font_family: { kind: "string", value: "Geist" },
    });
    const validColFont = validateAndLowerNode(jsx(Column, { style: { fontFamily: "Inter" } }));
    assert.deepEqual(validColFont.props, {
      font_family: { kind: "string", value: "Inter" },
    });
    const validRowFont = validateAndLowerNode(jsx(Row, { style: { fontFamily: "monospace" } }));
    assert.deepEqual(validRowFont.props, {
      font_family: { kind: "string", value: "__monospace__" },
    });
    assert.throws(
      () => validateAndLowerNode(jsx(Container, { style: { opacity: 0.5 } })),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unsupported style attribute "opacity".*on <Container>/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(jsx(Container, { darkStyle: { opacity: 0.5 } })),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unsupported style attribute "opacity".*on <Container>/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(jsx(Row, { style: { justifyContent: "center" } })),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unsupported style attribute "align_x".*on <Row>/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(jsx(Column, { style: { alignContent: "center" } })),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unsupported style attribute "align_y".*on <Column>/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(jsx(Divider, { style: { width: 100 } })),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unsupported style attribute "width".*on <Divider>/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(jsx(Text, { style: { padding: 8 }, children: "ok" })),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /Unsupported style attribute "padding".*on <Text>/.test(err.message),
    );
    assert.throws(
      () => validateAndLowerNode(jsx(Button, { hoverStyle: { padding: 16 }, children: "No" })),
      (err: unknown) =>
        err instanceof StaticEvalError &&
        /"hoverStyle" variant on <Button> cannot override prop "padding"/.test(err.message),
    );
  });
});
