import {
  AutoMessageCollector,
  escapeRustString,
  formatFloat,
} from "./state/collector.ts";
import { emitAppTaskTrait } from "./state/traits_emit.ts";

export { AutoMessageCollector, emitAppTaskTrait };

export interface EmittedAutoStateModule {
  code: string;
  hasMsg: boolean;
  updateParams: string[];
  updateNeedsPathname: boolean;
  pluginDispatchVariant?: string;
}

export function emitAutoStateModule(
  moduleName: string,
  stateType: string,
  messageType: string,
  collector: AutoMessageCollector,
): EmittedAutoStateModule {
  const fields: string[] = [];
  const defaults: string[] = [];
  const debugFields: string[] = [];

  for (const decl of collector.decls) {
    switch (decl.kind) {
      case "bool":
        fields.push(`    pub ${decl.id}: bool,`);
        defaults.push(`            ${decl.id}: ${decl.initial},`);
        debugFields.push(`            .field(${escapeRustString(decl.id)}, &self.${decl.id})`);
        break;
      case "int":
        fields.push(`    pub ${decl.id}: i32,`);
        defaults.push(`            ${decl.id}: ${Math.round(decl.initial)},`);
        debugFields.push(`            .field(${escapeRustString(decl.id)}, &self.${decl.id})`);
        break;
      case "float":
        fields.push(`    pub ${decl.id}: f32,`);
        defaults.push(`            ${decl.id}: ${formatFloat(decl.initial)},`);
        debugFields.push(`            .field(${escapeRustString(decl.id)}, &self.${decl.id})`);
        break;
      case "string":
        fields.push(`    pub ${decl.id}: String,`);
        defaults.push(`            ${decl.id}: ${escapeRustString(decl.initial)}.to_string(),`);
        debugFields.push(`            .field(${escapeRustString(decl.id)}, &self.${decl.id})`);
        break;
      case "string_list": {
        fields.push(`    pub ${decl.id}: Vec<String>,`);
        const items = decl.initial
          .map((s) => `${escapeRustString(s)}.to_string()`)
          .join(", ");
        defaults.push(`            ${decl.id}: vec![${items}],`);
        debugFields.push(`            .field(${escapeRustString(decl.id)}, &self.${decl.id})`);
        break;
      }
      case "markdown_items":
        fields.push(`    pub ${decl.id}: Vec<iced::widget::markdown::Item>,`);
        defaults.push(
          `            ${decl.id}: iced::widget::markdown::parse(${escapeRustString(decl.source)}).collect(),`,
        );
        debugFields.push(
          `            .field(${escapeRustString(decl.id)}, &self.${decl.id}.len())`,
        );
        break;
      case "qr_data":
        fields.push(`    pub ${decl.id}: iced::widget::qr_code::Data,`);
        defaults.push(
          `            ${decl.id}: iced::widget::qr_code::Data::new(${escapeRustString(decl.payload)}).expect("valid QR payload"),`,
        );
        break;
      case "text_editor":
        fields.push(`    pub ${decl.id}: iced::widget::text_editor::Content,`);
        defaults.push(
          `            ${decl.id}: iced::widget::text_editor::Content::with_text(${escapeRustString(decl.initial)}),`,
        );
        if (collector.cachedTextEditors.has(decl.id)) {
          fields.push(`    pub __draki_text_${decl.id}: String,`);
          defaults.push(
            `            __draki_text_${decl.id}: ${escapeRustString(decl.initial)}.to_string(),`,
          );
        }
        break;
      case "combo_box": {
        fields.push(`    pub ${decl.id}: iced::widget::combo_box::State<String>,`);
        const items = decl.options
          .map((s) => `${escapeRustString(s)}.to_string()`)
          .join(", ");
        defaults.push(
          `            ${decl.id}: iced::widget::combo_box::State::new(vec![${items}]),`,
        );
        break;
      }
      case "pane_grid": {
        fields.push(`    pub ${decl.id}: iced::widget::pane_grid::State<usize>,`);
        const axisExpr =
          decl.axis === "horizontal"
            ? "iced::widget::pane_grid::Axis::Horizontal"
            : "iced::widget::pane_grid::Axis::Vertical";
        const buildCfg = (start: number, count: number, ratio: number): string => {
          if (count <= 1) return `iced::widget::pane_grid::Configuration::Pane(${start})`;
          const nextRatio = count === 2 ? ratio : 1 / (count - 1);
          return `iced::widget::pane_grid::Configuration::Split { axis: ${axisExpr}, ratio: ${formatFloat(ratio)}, a: Box::new(iced::widget::pane_grid::Configuration::Pane(${start})), b: Box::new(${buildCfg(start + 1, count - 1, nextRatio)}) }`;
        };
        defaults.push(
          `            ${decl.id}: iced::widget::pane_grid::State::with_configuration(${buildCfg(0, decl.paneCount, decl.ratio)}),`,
        );
        break;
      }
    }
  }

  const hasMsg = collector.variants.length > 0;
  const updateParams = collector.updateParams;
  const updateNeedsPathname = collector.updateNeedsPathname;

  const msgEnumLines: string[] = [];
  const implMethods: string[] = [];

  if (hasMsg) {
    msgEnumLines.push(
      "    #[derive(Debug, Clone)]",
      "    #[allow(dead_code, clippy::enum_variant_names)]",
      `    pub enum ${messageType} {`,
      ...collector.variants.map((v) =>
        v.payloadTypes
          ? `        ${v.variantName}(${v.payloadTypes.join(", ")}),`
          : v.payloadType
            ? `        ${v.variantName}(${v.payloadType}),`
            : `        ${v.variantName},`,
      ),
      "    }",
    );

    const arms: string[] = [];
    for (const v of collector.variants) {
      let bodyLines = v.bodyLines;
      if (v.textEditorEdit) {
        const { field, syncMarkdownField, dirtyField } = v.textEditorEdit;
        const isCached = collector.cachedTextEditors.has(field);
        if (isCached || syncMarkdownField || dirtyField) {
          bodyLines = [
            "let is_edit = matches!(v, iced::widget::text_editor::Action::Edit(_));",
            `self.${field}.perform(v);`,
            "if is_edit {",
            ...(isCached ? [`    self.__draki_text_${field} = self.${field}.text();`] : []),
            ...(syncMarkdownField
              ? [
                  isCached
                    ? `    self.${syncMarkdownField} = iced::widget::markdown::parse(&self.__draki_text_${field}).collect();`
                    : `    self.${syncMarkdownField} = iced::widget::markdown::parse(&self.${field}.text()).collect();`,
                ]
              : []),
            ...(dirtyField ? [`    self.${dirtyField} = true;`] : []),
            "}",
          ];
        }
      }
      const pat = v.payloadTypes
        ? `${messageType}::${v.variantName}(${v.payloadTypes.map((_, i) => `v${i}`).join(", ")})`
        : v.payloadType
          ? `${messageType}::${v.variantName}(v)`
          : `${messageType}::${v.variantName}`;
      if (collector.hasAsyncOps) {
        const retExpr =
          v.taskExprs.length === 0
            ? "iced::Task::none()"
            : v.taskExprs.length === 1
              ? v.taskExprs[0]!
              : `iced::Task::batch([${v.taskExprs.join(", ")}])`;
        arms.push(
          `                ${pat} => {`,
          ...bodyLines.map((l) => `                    ${l}`),
          `                    ${retExpr}`,
          "                }",
        );
      } else {
        arms.push(
          `                ${pat} => {`,
          ...bodyLines.map((l) => `                    ${l}`),
          "                }",
        );
      }
    }

    const updateArgs = [
      "&mut self",
      `msg: ${messageType}`,
      ...updateParams.map((p) => `param_${p}: &str`),
      ...(updateNeedsPathname ? ["route_pathname: &str"] : []),
    ];
    const updateSig = collector.hasAsyncOps
      ? `        pub fn update(${updateArgs.join(", ")}) -> iced::Task<${messageType}> {`
      : `        pub fn update(${updateArgs.join(", ")}) {`;
    implMethods.push(
      updateSig,
      "            match msg {",
      ...arms,
      "            }",
      "        }",
    );
  }

  const canDeriveDefault = collector.decls.every((decl) => {
    switch (decl.kind) {
      case "bool":
        return decl.initial === false;
      case "int":
      case "float":
        return decl.initial === 0;
      case "string":
        return decl.initial === "";
      case "string_list":
        return decl.initial.length === 0;
      default:
        return false;
    }
  });

  const modLines = [
    "#[allow(dead_code)]",
    `pub mod ${moduleName} {`,
    ...(canDeriveDefault ? ["    #[derive(Default)]"] : []),
    `    pub struct ${stateType} {`,
    ...fields.map((f) => `    ${f}`),
    "    }",
    "",
    `    impl std::fmt::Debug for ${stateType} {`,
    "        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {",
    `            f.debug_struct(${escapeRustString(stateType)})`,
    ...debugFields.map((d) => `    ${d}`),
    "                .finish()",
    "        }",
    "    }",
    ...(canDeriveDefault
      ? []
      : [
          "",
          `    impl Default for ${stateType} {`,
          "        fn default() -> Self {",
          "            Self {",
          ...defaults.map((d) => `    ${d}`),
          "            }",
          "        }",
          "    }",
        ]),
    ...(hasMsg
      ? ["", ...msgEnumLines, "", `    impl ${stateType} {`, ...implMethods, "    }"]
      : []),
    "}",
  ];

  return {
    code: modLines.join("\n"),
    hasMsg,
    updateParams,
    updateNeedsPathname,
    pluginDispatchVariant: collector.pluginDispatchVariant,
  };
}
