import { toPascalCase } from "../router/url.ts";
import { StaticEvalError, type RustContractSpec } from "../types.ts";
import { assertIdent, escapeRustString } from "./primitives.ts";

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

function getQualifyRustTypeRe(name: string): RegExp {
  let re = QUALIFY_RUST_TYPE_RE_CACHE.get(name);
  if (!re) {
    re = new RegExp(`(?<![A-Za-z0-9_:.])${name}(?![A-Za-z0-9_])`, "g");
    QUALIFY_RUST_TYPE_RE_CACHE.set(name, re);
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

export function emitContractRustModule(
  moduleName: string,
  contract: RustContractSpec,
  config: ContractEmitConfig,
): EmittedContractRustModule {
  const modIdent = assertIdent(moduleName, "contract module");
  const structIdent = assertIdent(contract.structName, "contract struct");
  const messageType = assertIdent(contract.messageName, "contract message");
  const msgModName = `${modIdent}_msg`;
  const enumNames = new Set(contract.enums.map((e) => assertIdent(e.name, "contract enum")));
  const hasAsync = contract.methods.some((m) => m.kind === "async_action");
  const returnsEffect = config.alwaysReturnEffect || hasAsync;
  const noneLines = returnsEffect ? [`                ${config.noneExpr}`] : [];

  const blocks: string[] = [];

  for (const e of contract.enums) {
    const enumIdent = assertIdent(e.name, "contract enum");
    const fullEnum = `${modIdent}::${enumIdent}`;
    const arms =
      e.variants.length === 0
        ? ["            match *self {}"]
        : [
            "        match self {",
            ...e.variants.map((v) => {
              const vIdent = assertIdent(v.name, "contract enum variant");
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

  const registerVariant = (variantName: string): string => {
    const v = assertIdent(variantName, "contract message variant");
    if (seenVariants.has(v)) {
      throw new StaticEvalError(
        `Duplicate generated contract Message variant "${v}" in ${contract.rsPath}.`,
      );
    }
    seenVariants.add(v);
    return v;
  };

  for (const field of contract.fields) {
    const fieldIdent = assertIdent(field.name, "contract field");
    const pascal = toPascalCase(fieldIdent);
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
      updateArms.push(
        `            ${msgModName}::${messageType}::${variant}(v) => {`,
        `                self.${fieldIdent} = v;`,
        ...noneLines,
        "            }",
      );
    }
  }

  for (const method of contract.methods) {
    if (method.kind === "getter") continue;
    const methodIdent = assertIdent(method.name, "contract method");
    const variant = registerVariant(toPascalCase(methodIdent));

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
      const thenVariant = assertIdent(
        toPascalCase(method.thenMethod ?? ""),
        "async callback variant",
      );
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
          `Contract method "${contract.structName}::${methodIdent}" in ${contract.rsPath} returns an Iced Task (returnsTask), which is not supported by the GPUI backend. Convert it to an async method with #[draki(then = "...")] instead.`,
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
    .map((m) => assertIdent(toPascalCase(m.name), "on_mount variant"));
  const hasOnMount = mountVariants.length > 0;

  if (hasMsg) {
    const allowAttr = config.allowLargeEnumVariant
      ? "    #[allow(dead_code, clippy::enum_variant_names, clippy::large_enum_variant)]"
      : "    #[allow(dead_code, clippy::enum_variant_names)]";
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
        "    #[allow(clippy::unit_arg)]",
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
