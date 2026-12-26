import { StaticEvalError, toPascalCase, type RustContractSpec } from "@draki/core";
import { assertIdent, escapeRustString } from "./emit/primitives.ts";

export interface EmittedContractRustModule {
  code: string;
  msgModName: string;
  messageType: string;
  hasMsg: boolean;
  hasOnMount: boolean;
  hasAsync: boolean;
}

function qualifyRustType(
  rustType: string,
  moduleName: string,
  enumNames: ReadonlySet<string>,
): string {
  if (enumNames.size === 0) return rustType;
  let out = rustType;
  for (const name of enumNames) {
    const re = new RegExp(`(?<![A-Za-z0-9_:.])${name}(?![A-Za-z0-9_])`, "g");
    out = out.replace(re, `super::${moduleName}::${name}`);
  }
  return out;
}

function isBorrowedStr(rustType: string): boolean {
  return /^&\s*(?:'[A-Za-z_][A-Za-z0-9_]*\s+)?str$/.test(rustType.trim());
}

export function emitContractRustModule(
  moduleName: string,
  contract: RustContractSpec,
): EmittedContractRustModule {
  const modIdent = assertIdent(moduleName, "contract module");
  const structIdent = assertIdent(contract.structName, "contract struct");
  const messageType = assertIdent(contract.messageName, "contract message");
  const msgModName = `${modIdent}_msg`;
  const enumNames = new Set(contract.enums.map((e) => assertIdent(e.name, "contract enum")));
  const hasAsync = contract.methods.some((m) => m.kind === "async_action");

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
        ...(hasAsync ? ["                draki_web_core::WebEffect::None"] : []),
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
        ...(hasAsync ? ["                draki_web_core::WebEffect::None"] : []),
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
      payloadTypes.push(
        borrowedStr ? "String" : qualifyRustType(p.rustType, modIdent, enumNames),
      );
      const varName = method.params.length === 1 ? "v" : `v${idx}`;
      bindVars.push(varName);
      callArgs.push(borrowedStr ? `&${varName}` : varName);
    }

    variantLines.push(
      payloadTypes.length > 0
        ? `        ${variant}(${payloadTypes.join(", ")}),`
        : `        ${variant},`,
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
      const bodyExpr = method.thenPayloadRustType
        ? `let res = fut.await; ${msgModName}::${messageType}::${thenVariant}(res)`
        : `fut.await; ${msgModName}::${messageType}::${thenVariant}`;
      updateArms.push(
        `            ${pat} => {`,
        `                let fut = ${call};`,
        `                draki_web_core::WebEffect::Spawn(Box::pin(async move { ${bodyExpr} }))`,
        "            }",
      );
    } else {
      updateArms.push(
        `            ${pat} => {`,
        `                ${call};`,
        ...(hasAsync ? ["                draki_web_core::WebEffect::None"] : []),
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
    blocks.push(
      [
        `pub mod ${msgModName} {`,
        "    #[allow(unused_imports)]",
        `    use super::${modIdent}::*;`,
        "",
        "    #[derive(Debug, Clone)]",
        "    #[allow(dead_code, clippy::enum_variant_names)]",
        `    pub enum ${messageType} {`,
        ...variantLines,
        "    }",
        "}",
      ].join("\n"),
    );

    const mountMethodLines: string[] = [];
    if (hasOnMount) {
      const mountCalls = mountVariants.map(
        (v) => `self.update(${msgModName}::${messageType}::${v})`,
      );
      if (hasAsync) {
        const mountRet =
          mountCalls.length === 1
            ? mountCalls[0]!
            : `draki_web_core::WebEffect::Batch(vec![${mountCalls.join(", ")}])`;
        mountMethodLines.push(
          "",
          `    pub fn on_mount(&mut self) -> draki_web_core::WebEffect<${msgModName}::${messageType}> {`,
          `        ${mountRet}`,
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

    const updateRet = hasAsync
      ? ` -> draki_web_core::WebEffect<${msgModName}::${messageType}>`
      : "";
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
