import { basename } from "node:path";
import { parseRustContract } from "./contract/parser.ts";
import {
  makeBoolExpr,
  makeListExpr,
  makeNumExpr,
  makeStrExpr,
  makeStructExpr,
  toIrExpr,
  type StructFieldKind,
  type StructSchema,
} from "./ops.ts";
import { createStateProxy } from "./proxy.ts";
import { toPascalCase } from "./router/url.ts";
import {
  StaticEvalError,
  DRAKI_BINDING_SYMBOL,
  type ContractActionBinding,
  type IrExpr,
  type RustContractSpec,
  type StateBinding,
} from "./types.ts";

export { parseRustContract };

export type ContractExprKind =
  | "bool"
  | "str"
  | "num"
  | "list_str"
  | "list_num"
  | "list_bool"
  | "raw"
  | { struct: string }
  | { listStruct: string };

export interface ContractGetterSpec {
  kind?: ContractExprKind;
  isList?: boolean;
}

export interface ContractModelSpec {
  structs?: Record<string, Record<string, ContractExprKind>>;
  fields?: Record<string, ContractExprKind>;
  getters?: Record<string, ContractGetterSpec>;
}

export type ContractActionFn<TArgs extends readonly unknown[] = []> = ((
  ...args: TArgs
) => ContractActionBinding) & {
  readonly [DRAKI_BINDING_SYMBOL]: ContractActionBinding;
};

const TS_RESERVED = new Set(
  "default class new delete in for if else return switch case break continue function var let const import export try catch finally throw while do with void typeof instanceof this super extends enum await yield".split(
    " ",
  ),
);

const toCamelCase = (input: string) => {
  const p = toPascalCase(input);
  return p ? p[0]!.toLowerCase() + p.slice(1) : "";
};
const safeParam = (n: string) => (TS_RESERVED.has(n) ? `${n}_` : n);

function toFluentModelType(
  rawTsType: string,
  enumNames: ReadonlySet<string>,
  structNames: ReadonlySet<string>,
  usedTypes: Set<string>,
  enumName?: string,
  referencedStructs?: Set<string>,
): { tsType: string; kind: ContractExprKind } {
  const resolvedEnum = enumName ?? (enumNames.has(rawTsType) ? rawTsType : undefined);
  if (resolvedEnum) {
    usedTypes.add("StrExpr");
    return { tsType: `StrExpr<${resolvedEnum}>`, kind: "str" };
  }
  if (rawTsType === "boolean") {
    usedTypes.add("BoolExpr");
    return { tsType: "BoolExpr", kind: "bool" };
  }
  if (rawTsType === "string") {
    usedTypes.add("StrExpr");
    return { tsType: "StrExpr", kind: "str" };
  }
  if (rawTsType === "number") {
    usedTypes.add("NumExpr");
    return { tsType: "NumExpr", kind: "num" };
  }
  if (structNames.has(rawTsType)) {
    referencedStructs?.add(rawTsType);
    return { tsType: `${rawTsType}Expr`, kind: { struct: rawTsType } };
  }
  if (rawTsType === "readonly string[]") {
    usedTypes.add("ListExpr");
    return { tsType: "ListExpr<string>", kind: "list_str" };
  }
  if (rawTsType === "readonly number[]") {
    usedTypes.add("ListExpr");
    return { tsType: "ListExpr<number>", kind: "list_num" };
  }
  if (rawTsType === "readonly boolean[]") {
    usedTypes.add("ListExpr");
    return { tsType: "ListExpr<boolean>", kind: "list_bool" };
  }
  const namedListMatch = rawTsType.match(/^readonly ([A-Za-z_][A-Za-z0-9_]*)\[\]$/);
  if (namedListMatch) {
    const innerName = namedListMatch[1]!;
    if (enumNames.has(innerName)) {
      usedTypes.add("ListExpr");
      return { tsType: `ListExpr<${innerName}>`, kind: "list_str" };
    }
    if (structNames.has(innerName)) {
      usedTypes.add("ListExpr");
      referencedStructs?.add(innerName);
      return { tsType: `ListExpr<${innerName}Expr>`, kind: { listStruct: innerName } };
    }
  }
  return { tsType: rawTsType, kind: "raw" };
}

function toFluentInputType(
  rawTsType: string,
  enumNames: ReadonlySet<string>,
  usedTypes: Set<string>,
  enumName?: string,
): string {
  const resolvedEnum = enumName ?? (enumNames.has(rawTsType) ? rawTsType : undefined);
  if (resolvedEnum) {
    usedTypes.add("StrInput");
    return `StrInput<${resolvedEnum}>`;
  }
  if (rawTsType === "boolean") {
    usedTypes.add("BoolInput");
    return "BoolInput";
  }
  if (rawTsType === "string") {
    usedTypes.add("StrInput");
    return "StrInput";
  }
  if (rawTsType === "number") {
    usedTypes.add("NumInput");
    return "NumInput";
  }
  if (rawTsType === "readonly string[]") {
    usedTypes.add("ListInput");
    return "ListInput<string>";
  }
  if (rawTsType === "readonly number[]") {
    usedTypes.add("ListInput");
    return "ListInput<number>";
  }
  if (rawTsType === "readonly boolean[]") {
    usedTypes.add("ListInput");
    return "ListInput<boolean>";
  }
  const enumListMatch = rawTsType.match(/^readonly ([A-Za-z_][A-Za-z0-9_]*)\[\]$/);
  if (enumListMatch && enumNames.has(enumListMatch[1]!)) {
    usedTypes.add("ListInput");
    return `ListInput<${enumListMatch[1]!}>`;
  }
  return rawTsType;
}

export function generateContractTs(spec: RustContractSpec): string {
  for (const entry of spec.enums) {
    if (entry.name === "Model") {
      throw new StaticEvalError(
        `#[draki_enum] "Model" in ${spec.rsPath} collides with the generated Model interface. Rename the enum.`,
      );
    }
  }
  const claimedActionKeys = new Map<string, string>();
  const claimActionKey = (key: string, origin: string): void => {
    const prev = claimedActionKeys.get(key);
    if (prev) {
      throw new StaticEvalError(
        `Generated actions key "${key}" in ${spec.rsPath} collides between ${prev} and ${origin}. Rename one of them.`,
      );
    }
    claimedActionKeys.set(key, origin);
  };
  const enumNames = new Set(spec.enums.map((e) => e.name));
  const structList = spec.structs ?? [];
  const structByName = new Map(structList.map((s) => [s.name, s]));
  const structNames = new Set(structByName.keys());
  const referencedStructs = new Set<string>();
  const usedTypes = new Set<string>();
  const getters = spec.methods.filter((m) => m.kind === "getter");

  const fieldDecls: string[] = [];
  const fieldKinds: Array<[string, ContractExprKind]> = [];
  for (const f of spec.fields) {
    const { tsType, kind } = toFluentModelType(
      f.tsType,
      enumNames,
      structNames,
      usedTypes,
      f.enumName,
      referencedStructs,
    );
    fieldDecls.push(`  readonly ${f.name}: ${tsType};`);
    fieldKinds.push([f.name, kind]);
  }

  const getterDecls: string[] = [];
  const getterSpecs: Array<[string, ContractGetterSpec]> = [];
  for (const g of getters) {
    const paramsStr = g.params
      .map((p) => `${safeParam(p.name)}: ${toFluentInputType(p.tsType, enumNames, usedTypes, p.enumName)}`)
      .join(", ");
    const { tsType, kind } = toFluentModelType(
      g.returnTsType ?? "unknown",
      enumNames,
      structNames,
      usedTypes,
      undefined,
      referencedStructs,
    );
    getterDecls.push(`  ${g.name}(${paramsStr}): ${tsType};`);
    getterSpecs.push([
      g.name,
      { ...(kind !== "raw" ? { kind } : {}), ...(g.isListReturn ? { isList: true } : {}) },
    ]);
  }

  // Transitively compute field declarations & schema metadata for all referenced structs.
  const structDecls = new Map<string, string[]>();
  const structSchemas = new Map<string, Array<[string, ContractExprKind]>>();
  const queue = [...referencedStructs];
  while (queue.length > 0) {
    const sName = queue.shift()!;
    if (structDecls.has(sName)) continue;
    const sDef = structByName.get(sName);
    if (!sDef) continue;
    const decls: string[] = [];
    const schemaEntries: Array<[string, ContractExprKind]> = [];
    for (const sf of sDef.fields) {
      const nestedRefs = new Set<string>();
      const { tsType, kind } = toFluentModelType(
        sf.tsType,
        enumNames,
        structNames,
        usedTypes,
        sf.enumName,
        nestedRefs,
      );
      decls.push(`  readonly ${sf.name}: ${tsType};`);
      schemaEntries.push([sf.name, kind]);
      for (const nr of nestedRefs) {
        if (!referencedStructs.has(nr)) {
          referencedStructs.add(nr);
          queue.push(nr);
        }
      }
    }
    structDecls.set(sName, decls);
    structSchemas.set(sName, schemaEntries);
  }

  const actionEntries: string[] = [];
  for (const f of spec.fields) {
    const pascal = toPascalCase(f.name);
    if (f.autoToggle) {
      const key = toCamelCase(`toggle_${f.name}`);
      claimActionKey(key, `field ${f.name} toggle`);
      actionEntries.push(
        `  ${key}: createContractAction<[]>("Toggle${pascal}"),`,
      );
    }
    if (f.autoSet) {
      const inputType = toFluentInputType(f.tsType, enumNames, usedTypes, f.enumName);
      const opts = f.enumName
        ? `{ payload: true, enumType: ${JSON.stringify(f.enumName)} }`
        : "{ payload: true }";
      const key = toCamelCase(`set_${f.name}`);
      claimActionKey(key, `field ${f.name} set`);
      actionEntries.push(
        `  ${key}: createContractAction<[value: ${inputType}]>("Set${pascal}", ${opts}),`,
      );
    }
  }
  for (const m of spec.methods) {
    if (m.kind !== "action" && m.kind !== "async_action") continue;
    const key = toCamelCase(m.name);
    claimActionKey(key, `method ${m.name}`);
    const variant = JSON.stringify(toPascalCase(m.name));
    if (m.params.length === 0) {
      actionEntries.push(`  ${key}: createContractAction<[]>(${variant}),`);
    } else if (m.params.length === 1) {
      const p = m.params[0]!;
      const inputType = toFluentInputType(p.tsType, enumNames, usedTypes, p.enumName);
      const opts = p.enumName
        ? `{ payload: true, enumType: ${JSON.stringify(p.enumName)} }`
        : "{ payload: true }";
      actionEntries.push(
        `  ${key}: createContractAction<[${safeParam(p.name)}: ${inputType}]>(${variant}, ${opts}),`,
      );
    } else {
      const enumNamesInParams = [
        ...new Set(m.params.map((p) => p.enumName).filter((e): e is string => Boolean(e))),
      ];
      const hasNonEnumStringParam = m.params.some(
        (p) => !p.enumName && (p.tsType === "string" || p.tsType === "unknown"),
      );
      if (
        enumNamesInParams.length > 1 ||
        (enumNamesInParams.length === 1 && hasNonEnumStringParam)
      ) {
        throw new StaticEvalError(
          `Multi-parameter action "${m.name}" in ${spec.rsPath} mixes #[draki_enum] parameters (${enumNamesInParams.join(", ")}) with another enum or string parameter, which cannot be represented unambiguously with a single enumType. Split into separate actions or use a single enum type with non-string parameters.`,
        );
      }
      const paramsTuple = m.params
        .map((p) => `${safeParam(p.name)}: ${toFluentInputType(p.tsType, enumNames, usedTypes, p.enumName)}`)
        .join(", ");
      const opts =
        enumNamesInParams.length === 1
          ? `, { enumType: ${JSON.stringify(enumNamesInParams[0]!)} }`
          : "";
      actionEntries.push(`  ${key}: createContractAction<[${paramsTuple}]>(${variant}${opts}),`);
    }
  }

  const valueImports = [
    ...(actionEntries.length > 0 ? ["createContractAction"] : []),
    "createContractModelProxy",
  ];
  const typeImports = [...usedTypes].sort().map((t) => `type ${t}`);
  const allImports = [...valueImports, ...typeImports];
  const importStmt =
    allImports.length <= 3
      ? `import { ${allImports.join(", ")} } from "@draki/core";`
      : ["import {", ...allImports.map((imp) => `  ${imp},`), '} from "@draki/core";'].join("\n");

  const lines: string[] = [
    `// @generated by @draki/core from \`${basename(spec.rsPath)}\` — DO NOT EDIT.`,
    importStmt,
    "",
  ];

  for (const e of spec.enums) {
    const union = e.variants.length > 0 ? e.variants.map((v) => JSON.stringify(v.value)).join(" | ") : "never";
    lines.push(`export type ${e.name} = ${union};`);
  }
  if (spec.enums.length > 0) lines.push("");

  const emittedStructs = structList.filter((s) => structDecls.has(s.name));
  for (const s of emittedStructs) {
    lines.push(`export interface ${s.name}Expr {`, ...structDecls.get(s.name)!, "}", "");
  }

  lines.push("export interface Model {", ...fieldDecls, ...getterDecls, "}", "");

  const proxyBlocks: string[] = [];
  if (emittedStructs.length > 0) {
    const structLines = emittedStructs.map((s) => {
      const entries = structSchemas
        .get(s.name)!
        .map(([fn, fk]) => `${fn}: ${JSON.stringify(fk)}`)
        .join(", ");
      return `    ${s.name}: { ${entries} },`;
    });
    proxyBlocks.push(["  structs: {", ...structLines, "  },"].join("\n"));
  }
  if (fieldKinds.length > 0) {
    proxyBlocks.push(
      ["  fields: {", ...fieldKinds.map(([name, kind]) => `    ${name}: ${JSON.stringify(kind)},`), "  },"].join("\n"),
    );
  }
  if (getterSpecs.length > 0) {
    const formatGetter = (g: ContractGetterSpec) => {
      const parts: string[] = [];
      if (g.kind) parts.push(`kind: ${JSON.stringify(g.kind)}`);
      if (g.isList) parts.push("isList: true");
      return parts.length > 0 ? `{ ${parts.join(", ")} }` : "{}";
    };
    proxyBlocks.push(
      ["  getters: {", ...getterSpecs.map(([name, gs]) => `    ${name}: ${formatGetter(gs)},`), "  },"].join("\n"),
    );
  }
  lines.push(
    proxyBlocks.length === 0
      ? "export const model: Model = createContractModelProxy<Model>({});"
      : ["export const model: Model = createContractModelProxy<Model>({", ...proxyBlocks, "});"].join("\n"),
    "",
  );
  lines.push(
    actionEntries.length === 0
      ? "export const actions = {} as const;"
      : ["export const actions = {", ...actionEntries, "} as const;"].join("\n"),
    "",
  );
  return lines.join("\n");
}

function resolveStructSchemas(
  rawStructs?: Record<string, Record<string, ContractExprKind>>,
): ReadonlyMap<string, StructSchema> {
  const resolved = new Map<string, Record<string, StructFieldKind>>();
  if (!rawStructs) return resolved;
  for (const name of Object.keys(rawStructs)) {
    resolved.set(name, {});
  }
  for (const [name, fields] of Object.entries(rawStructs)) {
    const target = resolved.get(name)!;
    for (const [fieldName, kind] of Object.entries(fields)) {
      if (typeof kind === "string") {
        target[fieldName] = kind;
      } else if ("struct" in kind) {
        target[fieldName] = { struct: resolved.get(kind.struct) ?? {} };
      } else if ("listStruct" in kind) {
        target[fieldName] = { listStruct: resolved.get(kind.listStruct) ?? {} };
      }
    }
  }
  return resolved;
}

function wrapContractExpr<T>(
  expr: IrExpr,
  kind?: ContractExprKind,
  structs?: ReadonlyMap<string, StructSchema>,
): T {
  if (kind && typeof kind === "object") {
    if ("struct" in kind) {
      return makeStructExpr(expr, structs?.get(kind.struct) ?? {}) as unknown as T;
    }
    if ("listStruct" in kind) {
      return makeListExpr(expr, { struct: structs?.get(kind.listStruct) ?? {} }) as unknown as T;
    }
  }
  switch (kind) {
    case "bool":
      return makeBoolExpr(expr) as unknown as T;
    case "str":
      return makeStrExpr(expr) as unknown as T;
    case "num":
      return makeNumExpr(expr) as unknown as T;
    case "list_str":
      return makeListExpr(expr, "str") as unknown as T;
    case "list_num":
      return makeListExpr(expr, "num") as unknown as T;
    case "list_bool":
      return makeListExpr(expr, "bool") as unknown as T;
    default:
      return Object.freeze({
        [DRAKI_BINDING_SYMBOL]: { kind: "expr", expr },
      }) as unknown as T;
  }
}

function wrapContractField(
  prop: string,
  kind?: ContractExprKind,
  structs?: ReadonlyMap<string, StructSchema>,
): unknown {
  const binding: StateBinding = { kind: "state", path: [prop], source: "data" };
  if (kind && typeof kind === "object") {
    if ("struct" in kind) {
      return makeStructExpr(binding, structs?.get(kind.struct) ?? {});
    }
    if ("listStruct" in kind) {
      return makeListExpr(binding, { struct: structs?.get(kind.listStruct) ?? {} });
    }
  }
  switch (kind) {
    case "bool":
      return makeBoolExpr(binding);
    case "str":
      return makeStrExpr(binding);
    case "num":
      return makeNumExpr(binding);
    case "list_str":
      return makeListExpr(binding, "str");
    case "list_num":
      return makeListExpr(binding, "num");
    case "list_bool":
      return makeListExpr(binding, "bool");
    default:
      return createStateProxy([prop], { source: "data" });
  }
}

export function createContractGetter<T = unknown>(
  method: string,
  args: readonly unknown[] = [],
  isList?: boolean,
  kind?: ContractExprKind,
  structs?: ReadonlyMap<string, StructSchema>,
): T {
  return wrapContractExpr<T>(
    {
      kind: "method_call",
      method,
      args: args.map((a) => toIrExpr(a)),
      ...(isList ? { is_list: true } : {}),
    },
    kind,
    structs,
  );
}

export function createContractModelProxy<T extends object>(
  spec: ContractModelSpec = {},
): T {
  const fields = spec.fields ?? {};
  const getters = spec.getters ?? {};
  const structs = resolveStructSchemas(spec.structs);
  return new Proxy(Object.create(null), {
    get(_target, prop) {
      if (prop === DRAKI_BINDING_SYMBOL) return { kind: "state", path: [], source: "data" };
      if (prop === Symbol.toPrimitive || prop === "valueOf" || prop === "toString") {
        return () => {
          throw new StaticEvalError(
            `Illegal compile-time coercion on root "model" proxy. Access a concrete field or getter.`,
          );
        };
      }
      if (prop === "then" || typeof prop === "symbol") return undefined;
      if (Object.prototype.hasOwnProperty.call(getters, prop)) {
        const g = getters[prop]!;
        return (...args: unknown[]) => createContractGetter(prop, args, g.isList, g.kind, structs);
      }
      return wrapContractField(prop, fields[prop], structs);
    },
    set(_target, prop) {
      throw new StaticEvalError(`Cannot mutate symbolic "model.${String(prop)}" during view evaluation.`);
    },
  }) as T;
}

export function createContractAction<TArgs extends readonly unknown[] = []>(
  variant: string,
  options?: { payload?: boolean; enumType?: string },
): ContractActionFn<TArgs> {
  const fn = ((...args: TArgs): ContractActionBinding => {
    const binding: ContractActionBinding = {
      kind: "contract_action",
      variant,
      ...(args.length > 0 ? { args: args.map((a) => toIrExpr(a)) } : {}),
      ...(options?.enumType ? { enumType: options.enumType } : {}),
    };
    return Object.freeze({
      [DRAKI_BINDING_SYMBOL]: binding,
      ...binding,
    }) as unknown as ContractActionBinding;
  }) as ContractActionFn<TArgs>;
  const direct: ContractActionBinding = {
    kind: "contract_action",
    variant,
    ...(options?.payload ? { acceptsPayload: true } : {}),
    ...(options?.enumType ? { enumType: options.enumType } : {}),
  };
  return Object.defineProperty(fn, DRAKI_BINDING_SYMBOL, {
    value: direct,
    enumerable: false,
    configurable: false,
  });
}
