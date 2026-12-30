@headless @facade
Feature: Draki Umbrella Crate and Entry Package Facade
  As a Draki application developer
  I want top-level `draki` Rust and npm entrypoints that re-export core contracts, operators, runtime primitives, and JSX compiler APIs
  So that projects can import standard Draki APIs directly from `draki`

  @rust
  Scenario: Rust draki facade crate re-exports contract macros, derivation operators, and runtime prelude
    Given a Rust ViewModel defined via `draki::contract`, crate-root, and `draki::prelude` macros alongside `draki::runtime` types
    When contract actions mutate state, `draki::ops` evaluates positive and negative derivations, and `draki::runtime` toggles theme state
    Then the re-exported contract macros, operators, and runtime primitives match the underlying core crates on both positive and boundary cases

  @ts
  Scenario: TypeScript draki entry package re-exports @draki/core primitives, JSX runtime, evaluator, and runner
    Given a TSX tree authored using `draki` primitives and JSX runtime exports
    When the tree is lowered and rendered to XML through `draki`
    Then the rendered IR XML matches `@draki/core` exactly and all `draki` subpath exports (`jsx-runtime`, `jsx-dev-runtime`, `eval`, `runner`) match `@draki/core`
    And invalid JSX tags and unknown runner commands invoked via `draki` reject with `StaticEvalError`
