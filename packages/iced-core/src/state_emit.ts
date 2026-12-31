import { toSnakeCase, type LocalStructField } from "@draki/core";
import {
  assertIdent,
  emitStructInitExpr,
  emitStructListInitExpr,
  isDeclScopedByIndex,
  isDeclScopedByKey,
  structFieldRustType,
} from "./emit/primitives.ts";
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
  pluginDispatchIdxVariant?: string;
  pluginDispatchKeyVariant?: string;
}

export function emitAutoStateModule(
  moduleName: string,
  stateType: string,
  messageType: string,
  collector: AutoMessageCollector,
): EmittedAutoStateModule {
  const modIdent = assertIdent(moduleName, "state module");
  const stateIdent = assertIdent(stateType, "state struct");
  const messageIdent = assertIdent(messageType, "state message");
  const structDefs: string[] = [];
  const emittedStructNames = new Set<string>();
  const fields: string[] = [];
  const defaults: string[] = [];
  const debugFields: string[] = [];
  const defaultHelperMethods: string[] = [];

  const emitStructDefRecursive = (
    structName: string,
    structFields: readonly LocalStructField[],
  ): void => {
    for (const f of structFields) {
      if ((f.kind === "struct" || f.kind === "struct_list") && f.struct_name && f.struct_fields) {
        emitStructDefRecursive(f.struct_name, f.struct_fields);
      }
    }
    const structIdent = assertIdent(structName, "struct");
    if (emittedStructNames.has(structIdent)) return;
    emittedStructNames.add(structIdent);
    structDefs.push(
      "    #[derive(Debug, Clone, PartialEq)]",
      `    pub struct ${structIdent} {`,
      ...structFields.map(
        (f) =>
          `        pub ${assertIdent(toSnakeCase(f.rust_name), "struct field")}: ${structFieldRustType(f.kind, f.struct_name)},`,
      ),
      "    }",
      "",
    );
  };

  for (const decl of collector.decls) {
    const field = assertIdent(decl.id, "state field");
    const isIndexScoped = isDeclScopedByIndex(decl);
    const isKeyScoped = isDeclScopedByKey(decl);
    const scopedKeyType = isKeyScoped ? "String" : isIndexScoped ? "usize" : undefined;

    if (decl.kind === "struct" || decl.kind === "struct_list") {
      emitStructDefRecursive(decl.struct_name, decl.fields);
    }

    switch (decl.kind) {
      case "bool":
        if (scopedKeyType) {
          fields.push(`    pub ${field}: std::collections::HashMap<${scopedKeyType}, bool>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: bool,`);
          defaults.push(`            ${field}: ${decl.initial},`);
        }
        debugFields.push(`            .field(${escapeRustString(field)}, &self.${field})`);
        break;
      case "int":
        if (scopedKeyType) {
          fields.push(`    pub ${field}: std::collections::HashMap<${scopedKeyType}, i32>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: i32,`);
          defaults.push(`            ${field}: ${Math.round(decl.initial)},`);
        }
        debugFields.push(`            .field(${escapeRustString(field)}, &self.${field})`);
        break;
      case "float":
        if (scopedKeyType) {
          fields.push(`    pub ${field}: std::collections::HashMap<${scopedKeyType}, f32>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: f32,`);
          defaults.push(`            ${field}: ${formatFloat(decl.initial)},`);
        }
        debugFields.push(`            .field(${escapeRustString(field)}, &self.${field})`);
        break;
      case "string":
        if (scopedKeyType) {
          fields.push(`    pub ${field}: std::collections::HashMap<${scopedKeyType}, String>,`);
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: String,`);
          defaults.push(`            ${field}: ${escapeRustString(decl.initial)}.to_string(),`);
        }
        debugFields.push(`            .field(${escapeRustString(field)}, &self.${field})`);
        break;
      case "string_list": {
        if (scopedKeyType) {
          fields.push(
            `    pub ${field}: std::collections::HashMap<${scopedKeyType}, Vec<String>>,`,
          );
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
        } else {
          fields.push(`    pub ${field}: Vec<String>,`);
          const items = decl.initial
            .map((s) => `${escapeRustString(s)}.to_string()`)
            .join(", ");
          defaults.push(`            ${field}: vec![${items}],`);
        }
        debugFields.push(`            .field(${escapeRustString(field)}, &self.${field})`);
        break;
      }
      case "struct": {
        const structIdent = assertIdent(decl.struct_name, "struct");
        const initExpr = emitStructInitExpr(structIdent, decl.fields, decl.initial);
        if (scopedKeyType) {
          fields.push(
            `    pub ${field}: std::collections::HashMap<${scopedKeyType}, ${structIdent}>,`,
          );
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
          defaultHelperMethods.push(
            `        pub fn __draki_default_${field}(&self) -> &'static ${structIdent} {`,
            `            static DEFAULT: std::sync::LazyLock<${structIdent}> = std::sync::LazyLock::new(|| ${initExpr});`,
            "            &DEFAULT",
            "        }",
          );
        } else {
          fields.push(`    pub ${field}: ${structIdent},`);
          defaults.push(`            ${field}: ${initExpr},`);
        }
        debugFields.push(`            .field(${escapeRustString(field)}, &self.${field})`);
        break;
      }
      case "struct_list": {
        const structIdent = assertIdent(decl.struct_name, "struct");
        const initListExpr = emitStructListInitExpr(structIdent, decl.fields, decl.initial);
        if (scopedKeyType) {
          fields.push(
            `    pub ${field}: std::collections::HashMap<${scopedKeyType}, Vec<${structIdent}>>,`,
          );
          defaults.push(`            ${field}: std::collections::HashMap::new(),`);
          defaultHelperMethods.push(
            `        pub fn __draki_default_${field}(&self) -> &'static [${structIdent}] {`,
            `            static DEFAULT: std::sync::LazyLock<Vec<${structIdent}>> = std::sync::LazyLock::new(|| ${initListExpr});`,
            "            DEFAULT.as_slice()",
            "        }",
          );
        } else {
          fields.push(`    pub ${field}: Vec<${structIdent}>,`);
          defaults.push(`            ${field}: ${initListExpr},`);
        }
        debugFields.push(`            .field(${escapeRustString(field)}, &self.${field})`);
        break;
      }
      case "markdown_items":
        fields.push(`    pub ${field}: Vec<iced::widget::markdown::Item>,`);
        defaults.push(
          `            ${field}: iced::widget::markdown::parse(${escapeRustString(decl.source)}).collect(),`,
        );
        debugFields.push(
          `            .field(${escapeRustString(field)}, &self.${field}.len())`,
        );
        break;
      case "qr_data":
        fields.push(`    pub ${field}: Option<iced::widget::qr_code::Data>,`);
        defaults.push(
          `            ${field}: iced::widget::qr_code::Data::new(${escapeRustString(decl.payload)}).ok(),`,
        );
        break;
      case "text_editor":
        fields.push(`    pub ${field}: iced::widget::text_editor::Content,`);
        defaults.push(
          `            ${field}: iced::widget::text_editor::Content::with_text(${escapeRustString(decl.initial)}),`,
        );
        if (collector.cachedTextEditors.has(field)) {
          fields.push(`    pub __draki_text_${field}: String,`);
          defaults.push(
            `            __draki_text_${field}: ${escapeRustString(decl.initial)}.to_string(),`,
          );
        }
        break;
      case "combo_box": {
        fields.push(`    pub ${field}: iced::widget::combo_box::State<String>,`);
        const items = decl.options
          .map((s) => `${escapeRustString(s)}.to_string()`)
          .join(", ");
        defaults.push(
          `            ${field}: iced::widget::combo_box::State::new(vec![${items}]),`,
        );
        break;
      }
      case "pane_grid": {
        fields.push(`    pub ${field}: iced::widget::pane_grid::State<usize>,`);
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
          `            ${field}: iced::widget::pane_grid::State::with_configuration(${buildCfg(0, decl.paneCount, decl.ratio)}),`,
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
      `    pub enum ${messageIdent} {`,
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
        ? `${messageIdent}::${v.variantName}(${v.payloadTypes.map((_, i) => `v${i}`).join(", ")})`
        : v.payloadType
          ? `${messageIdent}::${v.variantName}(v)`
          : `${messageIdent}::${v.variantName}`;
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
      `msg: ${messageIdent}`,
      ...updateParams.map((p) => `param_${assertIdent(p, "route param")}: &str`),
      ...(updateNeedsPathname ? ["route_pathname: &str"] : []),
    ];
    const updateSig = collector.hasAsyncOps
      ? `        pub fn update(${updateArgs.join(", ")}) -> iced::Task<${messageIdent}> {`
      : `        pub fn update(${updateArgs.join(", ")}) {`;
    implMethods.push(
      updateSig,
      "            match msg {",
      ...arms,
      "            }",
      "        }",
    );
  }

  const allImplMethods = [...defaultHelperMethods, ...implMethods];

  const canDeriveDefault = collector.decls.every((decl) => {
    if (isDeclScopedByIndex(decl) || isDeclScopedByKey(decl)) return true;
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
    `pub mod ${modIdent} {`,
    ...structDefs,
    ...(canDeriveDefault ? ["    #[derive(Default)]"] : []),
    `    pub struct ${stateIdent} {`,
    ...fields.map((f) => `    ${f}`),
    "    }",
    "",
    `    impl std::fmt::Debug for ${stateIdent} {`,
    "        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {",
    `            f.debug_struct(${escapeRustString(stateIdent)})`,
    ...debugFields.map((d) => `    ${d}`),
    "                .finish()",
    "        }",
    "    }",
    ...(canDeriveDefault
      ? []
      : [
          "",
          `    impl Default for ${stateIdent} {`,
          "        fn default() -> Self {",
          "            Self {",
          ...defaults.map((d) => `    ${d}`),
          "            }",
          "        }",
          "    }",
        ]),
    ...(hasMsg ? ["", ...msgEnumLines] : []),
    ...(allImplMethods.length > 0
      ? ["", `    impl ${stateIdent} {`, ...allImplMethods, "    }"]
      : []),
    "}",
  ];

  return {
    code: modLines.join("\n"),
    hasMsg,
    updateParams,
    updateNeedsPathname,
    pluginDispatchVariant: collector.pluginDispatchVariant,
    pluginDispatchIdxVariant: collector.pluginDispatchIdxVariant,
    pluginDispatchKeyVariant: collector.pluginDispatchKeyVariant,
  };
}
