import { toPascalCase } from "../router/url.ts";
import { StaticEvalError, type RustContractSpec } from "../types.ts";
import { escapeRustIdent, escapeRustString, stripRawIdent } from "./primitives.ts";

export interface EmittedContractRustModule {
  code: string;
  msgModName: string;
  messageType: string;
  hasMsg: boolean;
  hasOnMount: boolean;
  hasAsync: boolean;
}

export interface ContractEmitConfig {
  /** Rust effect type, e.g. `iced::Task` or `GpuiEffect`. */
  effectType: string;
  /** No-op effect expression emitted when `update` returns an effect. */
  noneExpr: string;
  /**
   * Iced `update` always returns `Task`, even when the contract has no async methods.
   * GPUI returns an effect only when an `async_action` exists.
   */
  alwaysReturnEffect: boolean;
  /** Iced actions may return `Task<()>` and are emitted as `call.discard()`. */
  supportsReturnsTask: boolean;
  /** Iced uses `Task::perform`; GPUI spawns the future. */
  asyncStyle: "perform" | "spawn";
  /** Spawn without a payload: GPUI binds `let _ = fut.await` or uses a statement. */
  discardAwait: "let_underscore" | "statement";
  /** GPUI message enums allow `clippy::large_enum_variant`. */
  allowLargeEnumVariant: boolean;
  /** Combines multiple `on_mount` calls when `update` returns an effect. */
  batchOnMount(calls: readonly string[]): string;
}

export const ICED_CONTRACT_EMIT: ContractEmitConfig = {
  effectType: "iced::Task",
  noneExpr: "iced::Task::none()",
  alwaysReturnEffect: true,
  supportsReturnsTask: true,
  asyncStyle: "perform",
  discardAwait: "statement",
  allowLargeEnumVariant: false,
  batchOnMount(calls) {
    if (calls.length === 1) return calls[0]!;
    return `iced::Task::batch([${calls.join(", ")}])`;
  },
};

export const GPUI_CONTRACT_EMIT: ContractEmitConfig = {
  effectType: "GpuiEffect",
  noneExpr: "GpuiEffect::None",
  alwaysReturnEffect: false,
  supportsReturnsTask: false,
  asyncStyle: "spawn",
  discardAwait: "let_underscore",
  allowLargeEnumVariant: true,
  batchOnMount(calls) {
    if (calls.length === 1) return calls[0]!;
    return `GpuiEffect::Batch(vec![${calls.join(", ")}])`;
  },
};

const QUALIFY_RUST_TYPE_RE_CACHE = new Map<string, RegExp>();

function escapeRegex(lit: string): string {
  return lit.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function getQualifyRustTypeRe(ident: string): RegExp {
  const bare = stripRawIdent(ident);
  const cacheKey = `${ident}|${bare}`;
  let re = QUALIFY_RUST_TYPE_RE_CACHE.get(cacheKey);
  if (!re) {
    re = new RegExp(`(?<![A-Za-z0-9_:.#])(?:r#)?${escapeRegex(bare)}(?![A-Za-z0-9_])`, "g");
    QUALIFY_RUST_TYPE_RE_CACHE.set(cacheKey, re);
  }
  return re;
}

function qualifyRustType(
  rustType: string,
  moduleName: string,
  enumNames: ReadonlySet<string>,
): string {
  if (enumNames.size === 0) return rustType;
  let out = rustType;
  for (const name of enumNames) {
    out = out.replace(getQualifyRustTypeRe(name), `super::${moduleName}::${name}`);
  }
  return out;
}

function isBorrowedStr(rustType: string): boolean {
  return /^&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?str$/.test(rustType.trim());
}

const KNOWN_DIRECT_PARTIAL_EQ_SCALARS: ReadonlySet<string> = new Set([
  "bool",
  "char",
  "String",
  "std::string::String",
  "alloc::string::String",
  "i8",
  "i16",
  "i32",
  "i64",
  "i128",
  "isize",
  "u8",
  "u16",
  "u32",
  "u64",
  "u128",
  "usize",
  "()",
]);

const KNOWN_FLOAT_SCALARS: ReadonlySet<string> = new Set(["f32", "f64"]);

function splitTopLevelTypeArgs(inner: string): string[] {
  const parts: string[] = [];
  let angle = 0;
  let paren = 0;
  let bracket = 0;
  let start = 0;
  for (let i = 0; i < inner.length; i++) {
    const ch = inner[i]!;
    if (ch === "<") angle++;
    else if (ch === ">" && angle > 0) angle--;
    else if (ch === "(") paren++;
    else if (ch === ")" && paren > 0) paren--;
    else if (ch === "[") bracket++;
    else if (ch === "]" && bracket > 0) bracket--;
    else if (ch === "," && angle === 0 && paren === 0 && bracket === 0) {
      parts.push(inner.slice(start, i).trim());
      start = i + 1;
    }
  }
  parts.push(inner.slice(start).trim());
  return parts.filter((p) => p.length > 0);
}

type AutoSetGuardStrategy = "direct_ne" | "float_bits" | "autoref_helper";

function classifyKnownPartialEqType(rawType: string, depth = 0): boolean {
  if (depth > 8) return false;
  const t = rawType.trim().replace(/^::/, "");
  if (KNOWN_DIRECT_PARTIAL_EQ_SCALARS.has(t) || KNOWN_FLOAT_SCALARS.has(t)) {
    return true;
  }
  if (t.startsWith("(") && t.endsWith(")")) {
    const inner = t.slice(1, -1).trim();
    if (inner.length === 0) return true;
    const elems = splitTopLevelTypeArgs(inner);
    return elems.length > 0 && elems.every((el) => classifyKnownPartialEqType(el, depth + 1));
  }
  const singleGeneric =
    /^(?:(?:std|alloc|core)::(?:vec::Vec|option::Option|boxed::Box|sync::Arc|rc::Rc|collections::(?:BTreeSet|VecDeque))|Vec|Option|Box|Arc|Rc|BTreeSet|VecDeque)<\s*([\s\S]+)\s*>$/.exec(
      t,
    );
  if (singleGeneric) {
    const args = splitTopLevelTypeArgs(singleGeneric[1]!);
    return args.length === 1 && classifyKnownPartialEqType(args[0]!, depth + 1);
  }
  const dualGeneric =
    /^(?:(?:std|core)::result::Result|(?:std|alloc)::collections::BTreeMap|std::collections::HashMap|Result|BTreeMap|HashMap)<\s*([\s\S]+)\s*>$/.exec(
      t,
    );
  if (dualGeneric) {
    const args = splitTopLevelTypeArgs(dualGeneric[1]!);
    return (
      args.length === 2 &&
      classifyKnownPartialEqType(args[0]!, depth + 1) &&
      classifyKnownPartialEqType(args[1]!, depth + 1)
    );
  }
  return false;
}

function resolveAutoSetGuardStrategy(rawType: string): AutoSetGuardStrategy {
  const t = rawType.trim().replace(/^::/, "");
  if (KNOWN_FLOAT_SCALARS.has(t)) return "float_bits";
  if (classifyKnownPartialEqType(t)) return "direct_ne";
  return "autoref_helper";
}

export function emitContractRustModule(
  moduleName: string,
  contract: RustContractSpec,
  config: ContractEmitConfig,
): EmittedContractRustModule {
  const modIdent = escapeRustIdent(moduleName, "contract module");
  const modBase = stripRawIdent(modIdent);
  const structIdent = escapeRustIdent(contract.structName, "contract struct");
  const messageType = escapeRustIdent(contract.messageName, "contract message");
  const msgModName = escapeRustIdent(`${modBase}_msg`, "contract message module");
  const enumNames = new Set(contract.enums.map((e) => escapeRustIdent(e.name, "contract enum")));
  const hasAsync = contract.methods.some((m) => m.kind === "async_action");
  const returnsEffect = config.alwaysReturnEffect || hasAsync;
  const noneLines = returnsEffect ? [`                ${config.noneExpr}`] : [];

  const blocks: string[] = [];

  for (const e of contract.enums) {
    const enumIdent = escapeRustIdent(e.name, "contract enum");
    const fullEnum = `${modIdent}::${enumIdent}`;
    const arms =
      e.variants.length === 0
        ? ["            match *self {}"]
        : [
            "        match self {",
            ...e.variants.map((v) => {
              const vIdent = escapeRustIdent(v.name, "contract enum variant");
              return `            ${fullEnum}::${vIdent} => ${escapeRustString(v.value)},`;
            }),
            "        }",
          ];
    blocks.push(
      [
        `impl AsRef<str> for ${fullEnum} {`,
        "    fn as_ref(&self) -> &str {",
        ...arms,
        "    }",
        "}",
        "",
        `impl std::fmt::Display for ${fullEnum} {`,
        "    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {",
        "        f.write_str(self.as_ref())",
        "    }",
        "}",
        "",
        `impl PartialEq<&str> for ${fullEnum} {`,
        "    fn eq(&self, other: &&str) -> bool {",
        "        self.as_ref() == *other",
        "    }",
        "}",
      ].join("\n"),
    );
  }

  const variantLines: string[] = [];
  const updateArms: string[] = [];
  const seenVariants = new Set<string>();
  let needsAutorefAutoSetHelper = false;

  const registerVariant = (variantName: string): string => {
    const v = escapeRustIdent(variantName, "contract message variant");
    if (seenVariants.has(v)) {
      throw new StaticEvalError(
        `Duplicate generated contract Message variant "${v}" in ${contract.rsPath}.`,
      );
    }
    seenVariants.add(v);
    return v;
  };

  for (const field of contract.fields) {
    const fieldIdent = escapeRustIdent(field.name, "contract field");
    const pascal = toPascalCase(stripRawIdent(fieldIdent));
    if (field.autoToggle) {
      const variant = registerVariant(`Toggle${pascal}`);
      variantLines.push(`        ${variant},`);
      updateArms.push(
        `            ${msgModName}::${messageType}::${variant} => {`,
        `                self.${fieldIdent} = !self.${fieldIdent};`,
        ...noneLines,
        "            }",
      );
    }
    if (field.autoSet) {
      const variant = registerVariant(`Set${pascal}`);
      const payloadType = qualifyRustType(field.rustType, modIdent, enumNames);
      variantLines.push(`        ${variant}(${payloadType}),`);
      const guardStrategy = resolveAutoSetGuardStrategy(field.rustType);
      const assignLines: string[] = [];
      if (guardStrategy === "float_bits") {
        assignLines.push(
          `                if self.${fieldIdent}.to_bits() != v.to_bits() {`,
          `                    self.${fieldIdent} = v;`,
          "                }",
        );
      } else if (guardStrategy === "direct_ne") {
        assignLines.push(
          `                if self.${fieldIdent} != v {`,
          `                    self.${fieldIdent} = v;`,
          "                }",
        );
      } else {
        needsAutorefAutoSetHelper = true;
        assignLines.push(
          "                {",
          "                    #[allow(unused_imports)]",
          `                    use ${msgModName}::__DrakiAutoSetFallback as _;`,
          `                    let _ = ${msgModName}::__DrakiAutoSet(&mut self.${fieldIdent}).apply(v);`,
          "                }",
        );
      }
      updateArms.push(
        `            ${msgModName}::${messageType}::${variant}(v) => {`,
        ...assignLines,
        ...noneLines,
        "            }",
      );
    }
  }

  for (const method of contract.methods) {
    if (method.kind === "getter") continue;
    const methodIdent = escapeRustIdent(method.name, "contract method");
    const variant = registerVariant(toPascalCase(stripRawIdent(methodIdent)));

    const payloadTypes: string[] = [];
    const bindVars: string[] = [];
    const callArgs: string[] = [];
    for (let idx = 0; idx < method.params.length; idx++) {
      const p = method.params[idx]!;
      const borrowedStr = isBorrowedStr(p.rustType);
      payloadTypes.push(borrowedStr ? "String" : qualifyRustType(p.rustType, modIdent, enumNames));
      const varName = method.params.length === 1 ? "v" : `v${idx}`;
      bindVars.push(varName);
      callArgs.push(borrowedStr ? `&${varName}` : varName);
    }

    variantLines.push(
      payloadTypes.length > 0 ? `        ${variant}(${payloadTypes.join(", ")}),` : `        ${variant},`,
    );

    const pat =
      bindVars.length > 0
        ? `${msgModName}::${messageType}::${variant}(${bindVars.join(", ")})`
        : `${msgModName}::${messageType}::${variant}`;
    const call = `self.${methodIdent}(${callArgs.join(", ")})`;

    if (method.kind === "async_action") {
      const rawThen = stripRawIdent(escapeRustIdent(method.thenMethod ?? "", "async callback method"));
      const thenVariant = escapeRustIdent(toPascalCase(rawThen), "async callback variant");
      if (config.asyncStyle === "perform") {
        const mapper = method.thenPayloadRustType
          ? `${msgModName}::${messageType}::${thenVariant}`
          : `|()| ${msgModName}::${messageType}::${thenVariant}`;
        updateArms.push(`            ${pat} => ${config.effectType}::perform(${call}, ${mapper}),`);
      } else {
        const spawnBody = method.thenPayloadRustType
          ? `let res = fut.await; ${msgModName}::${messageType}::${thenVariant}(res)`
          : config.discardAwait === "let_underscore"
            ? `let _ = fut.await; ${msgModName}::${messageType}::${thenVariant}`
            : `fut.await; ${msgModName}::${messageType}::${thenVariant}`;
        updateArms.push(
          `            ${pat} => {`,
          `                let fut = ${call};`,
          `                ${config.effectType}::Spawn(Box::pin(async move { ${spawnBody} }))`,
          "            }",
        );
      }
    } else if (method.returnsTask) {
      if (!config.supportsReturnsTask) {
        throw new StaticEvalError(
          `Contract method "${contract.structName}::${stripRawIdent(methodIdent)}" in ${contract.rsPath} returns an Iced Task (returnsTask), which is not supported by the GPUI backend. Convert it to an async method with #[draki(then = "...")] instead.`,
        );
      }
      updateArms.push(`            ${pat} => ${call}.discard(),`);
    } else {
      updateArms.push(
        `            ${pat} => {`,
        `                ${call};`,
        ...noneLines,
        "            }",
      );
    }
  }

  const hasMsg = variantLines.length > 0;
  const mountVariants = contract.methods
    .filter((m) => m.onMount)
    .map((m) =>
      escapeRustIdent(
        toPascalCase(stripRawIdent(escapeRustIdent(m.name, "on_mount method"))),
        "on_mount variant",
      ),
    );
  const hasOnMount = mountVariants.length > 0;

  if (hasMsg) {
    const allowAttr = config.allowLargeEnumVariant
      ? "    #[allow(dead_code, clippy::enum_variant_names, clippy::large_enum_variant)]"
      : "    #[allow(dead_code, clippy::enum_variant_names)]";
    const autoSetHelperLines = needsAutorefAutoSetHelper
      ? [
          "",
          "    #[doc(hidden)]",
          "    #[allow(dead_code)]",
          "    pub struct __DrakiAutoSet<'a, T>(pub &'a mut T);",
          "    impl<T: PartialEq> __DrakiAutoSet<'_, T> {",
          "        #[inline]",
          "        #[allow(dead_code)]",
          "        pub fn apply(&mut self, next: T) -> bool {",
          "            if *self.0 != next {",
          "                *self.0 = next;",
          "                true",
          "            } else {",
          "                false",
          "            }",
          "        }",
          "    }",
          "    #[doc(hidden)]",
          "    #[allow(dead_code)]",
          "    pub trait __DrakiAutoSetFallback<T> {",
          "        fn apply(&mut self, next: T) -> bool;",
          "    }",
          "    impl<T> __DrakiAutoSetFallback<T> for __DrakiAutoSet<'_, T> {",
          "        #[inline]",
          "        fn apply(&mut self, next: T) -> bool {",
          "            *self.0 = next;",
          "            true",
          "        }",
          "    }",
        ]
      : [];
    blocks.push(
      [
        `pub mod ${msgModName} {`,
        "    #[allow(unused_imports)]",
        `    use super::${modIdent}::*;`,
        "",
        "    #[derive(Debug, Clone)]",
        allowAttr,
        `    pub enum ${messageType} {`,
        ...variantLines,
        "    }",
        ...autoSetHelperLines,
        "}",
      ].join("\n"),
    );

    const mountMethodLines: string[] = [];
    if (hasOnMount) {
      const mountCalls = mountVariants.map((v) => `self.update(${msgModName}::${messageType}::${v})`);
      if (returnsEffect) {
        mountMethodLines.push(
          "",
          `    pub fn on_mount(&mut self) -> ${config.effectType}<${msgModName}::${messageType}> {`,
          `        ${config.batchOnMount(mountCalls)}`,
          "    }",
        );
      } else {
        mountMethodLines.push(
          "",
          "    pub fn on_mount(&mut self) {",
          ...mountCalls.map((c) => `        ${c};`),
          "    }",
        );
      }
    }

    const updateRet = returnsEffect ? ` -> ${config.effectType}<${msgModName}::${messageType}>` : "";
    blocks.push(
      [
        "#[allow(dead_code)]",
        `impl ${modIdent}::${structIdent} {`,
        "    #[allow(clippy::unit_arg, clippy::float_cmp)]",
        `    pub fn update(&mut self, msg: ${msgModName}::${messageType})${updateRet} {`,
        "        match msg {",
        ...updateArms,
        "        }",
        "    }",
        ...mountMethodLines,
        "}",
      ].join("\n"),
    );
  }

  return {
    code: blocks.join("\n\n"),
    msgModName,
    messageType,
    hasMsg,
    hasOnMount,
    hasAsync,
  };
}
