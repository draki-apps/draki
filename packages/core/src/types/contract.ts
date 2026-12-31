export interface ContractEnumVariant {
  /** Rust enum variant identifier (e.g. "Split"). */
  name: string;
  /** Kebab/snake string value exposed to TS & `data-[key=val]` (e.g. "split"). */
  value: string;
}

export interface ContractEnum {
  name: string;
  variants: ContractEnumVariant[];
}

export interface ContractStructField {
  name: string;
  rustType: string;
  tsType: string;
  enumName?: string;
}

export interface ContractStruct {
  name: string;
  fields: ContractStructField[];
}

export interface ContractField {
  name: string;
  rustType: string;
  tsType: string;
  /** True when annotated with `#[draki(set)]` or `#[draki(toggle)]`. */
  autoSet: boolean;
  /** True when annotated with `#[draki(toggle)]` on a `bool` field. */
  autoToggle: boolean;
  /** True when the field type is a `#[draki_enum]` defined in this contract. */
  enumName?: string;
}

export interface ContractParam {
  name: string;
  rustType: string;
  tsType: string;
  enumName?: string;
}

export interface ContractMethod {
  name: string;
  /**
   * - "getter": `pub fn foo(&self, ...) -> T` (called in view)
   * - "action": `pub fn foo(&mut self, ...)` or `-> iced::Task<()>` (called by events)
   * - "async_action": `#[draki(then = "on_done")] pub fn foo(&mut self, ...) -> impl Future<...>`
   * - "callback": internal `pub fn on_done(&mut self, res: T)` targeted by `then = "..."`
   */
  kind: "getter" | "action" | "async_action" | "callback";
  params: ContractParam[];
  returnRustType?: string;
  returnTsType?: string;
  /** True when a getter returns a Vec/slice iterable with `.map(...)`. */
  isListReturn?: boolean;
  /** True when an action returns `iced::Task<()>` (dispatched with `.discard()`). */
  returnsTask?: boolean;
  /** For `async_action`: target callback method name in the same `impl` block. */
  thenMethod?: string;
  /** For `async_action`: Rust payload type accepted by `thenMethod`. */
  thenPayloadRustType?: string;
  /** True when annotated with `#[draki(on_mount)]` (invoked automatically in `on_mount()`). */
  onMount?: boolean;
  /**
   * Host plugin event subscribed via `#[draki(on_plugin_event = "plugin:kind")]`.
   * The action takes no parameters, or one `String` payload.
   */
  onPluginEvent?: { plugin: string; kind: string };
}

export interface RustContractSpec {
  /** Absolute path to the source `.rs` file (e.g. `app/page.rs`). */
  rsPath: string;
  /** Generated sibling TS path (e.g. `app/.draki/page.gen.ts`). */
  genTsPath: string;
  /** Rust struct name annotated with `#[draki_model]` (usually `State`). */
  structName: string;
  /** Generated Rust message enum name (usually `Message`). */
  messageName: string;
  /** True when the Rust module defines `pub fn new(...)` (e.g. for dynamic route params). */
  hasNewConstructor?: boolean;
  enums: ContractEnum[];
  structs?: ContractStruct[];
  fields: ContractField[];
  methods: ContractMethod[];
}
