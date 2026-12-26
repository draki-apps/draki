@headless
Feature: Core Contract Macros, Derivation Operators, and Partial Evaluation
  As a Draki framework developer
  I want proc-macro contracts, pure Rust derivation operators, and TypeScript partial evaluation to work deterministically
  So that ViewModels stay GUI-free and TSX compiles into strict static IR

  @contract
  Scenario: Contract proc-macros strip draki helper attributes while preserving Rust definitions
    Given a Rust module using #[draki_model], #[draki_actions], and #[draki_enum] with #[draki(set)], #[draki(toggle)], #[draki(then)], and #[draki(on_mount)] attributes
    When the module compiles with zero GUI dependencies
    Then all struct fields, enum variants, derives, and impl methods remain intact and callable

  @contract
  Scenario: Decorated ViewModels support GUI-free state mutations, getters, callbacks, and enum matching
    Given a default contract DocumentState ViewModel
    When contract actions update the query, toggle sidebar visibility, switch view mode, and invoke on_saved
    Then pure Rust getters and enum pattern matching reflect the updated state without any GUI toolkit

  @ops
  Scenario: String derivation operators handle equality, search, casing, trimming, Unicode length, concat, and formatting
    Given string operands for draki_ops string evaluation
    When string comparison, search, transformation, and formatting operators are executed
    Then str_eq, str_ne, str_contains, str_contains_ci, str_to_lower, str_to_upper, str_trim, str_is_empty, str_len, str_concat, str_fmt, and num_fmt return exact results

  @ops
  Scenario: Boolean, selection, and numeric comparison operators evaluate truth tables and boundaries
    Given boolean and floating-point operands for draki_ops evaluation
    When boolean logic, conditional selection, and numeric comparison operators are executed
    Then not, and, or, select_str, select, num_eq, num_ne, num_gt, num_gte, num_lt, and num_lte match expected values

  @ops
  Scenario: Collection operators support filter, map, reduce, find, any, all, count, reverse, len, is_empty, and get
    Given a collection of items for draki_ops collection evaluation:
      | item            |
      | README.md       |
      | architecture.md |
      | roadmap.md      |
    When collection derivation operators are executed
    Then filter, map, reduce, find, any, all, count, reverse, len, is_empty, and get produce exact derived values

  @ops
  Scenario: Option derivation helpers inspect presence, fallback values, and optional string equality
    Given present and absent Option<String> values
    When is_some, is_none, unwrap_or_str, and opt_str_eq are evaluated
    Then each option helper handles Some and None inputs accurately

  @core-ts
  Scenario: Partial evaluation flattens JSX and lowers custom primitives registered with definePrimitive()
    Given custom primitives registered with definePrimitive() and a symbolic state proxy
    When nested JSX with fragments, class styles, and symbolic children is lowered
    Then the resulting IR tree flattens fragments and preserves lowered props and symbolic children

  @core-ts
  Scenario: useUiState() and batch() collect local UI state declarations and atomic mutation ops
    Given a component using useUiState for bool, string, number, and string_list state
    When batch() combines multiple local UI setters into one handler
    Then local state declarations and ordered local_action ops are recorded cleanly

  @core-ts
  Scenario: Rust contract parsing generates TypeScript bindings and lowers symbolic model proxy & contract actions
    Given a Rust page.rs contract with #[draki_enum], #[draki_model], and #[draki_actions]
    When parseRustContract and generateContractTs run and a symbolic contract proxy is lowered with batch()
    Then generated TypeScript bindings, contract_action props, and mixed combined_action batches match the Rust contract

  @core-ts
  Scenario: Show and For lower declarative control flow, fallbacks, fluent expressions, and symbolic loop bindings
    Given symbolic UI and list expressions
    When Show with fallback, fluent BoolExpr.branch(), For, and ListExpr.each() are lowered
    Then Show, For, op_call expressions, loop_item bindings, and indexed remove_at actions are emitted in IR

  @core-ts
  Scenario: Symbolic JS branching guards reject ternary, logical, negation, if-statement, coercion, and raw HTML
    Given symbolic state proxies and TSX sources containing forbidden runtime JS branching
    When static evaluation guards and JSX lowering run on each forbidden pattern
    Then every ternary, logical &&, negation !, if-statement, string/number coercion, and raw HTML tag throws StaticEvalError

  @core-ts
  Scenario: Built-in hooks lower useTheme, useWindowTitle, useTextEditor, and useMarkdown cleanly
    Given a component invoking useTheme, useWindowTitle, useTextEditor, and useMarkdown
    When the component is evaluated inside runWithEvalContext
    Then theme expressions/actions, window title segments, and text_editor / markdown_items state declarations are lowered

  @core-ts
  Scenario: Asset helpers register fontsource TrueType fonts and localImage raster assets with content hashes
    Given a @fontsource/jetbrains-mono font and a temporary local PNG image
    When fontsource() and localImage() register assets and are referenced in JSX
    Then TrueType SFNT bytes and hashed image assets are registered and lowered into IR props

  @core-ts
  Scenario: Declarative effects lower clipboard, dialog, opener, notify, screenshot, windows, and pluginEffect
    Given a component binding clipboard, dialog, opener, notify, screenshot, windows, and custom pluginEffect handlers
    When the component is evaluated and invalid pluginEffect inputs are tested
    Then all valid effects lower to structured local_action ops and invalid identifiers or non-string setters throw StaticEvalError
