Feature: Styling (Tailwind v4), Compile-Time MDX, and Component Kits (UI and GPUI Kit)
  As a Draki UI developer
  I want Tailwind CSS v4 compilation, compile-time MDX with Shiki and Prose, cross-engine shadcn UI components, and GPUI Liquid Glass components
  So that styled views lower cleanly into deterministic native IR and Rust code

  @tailwind
  Scenario: Compile Tailwind v4 classes composed via cva and twMerge into canonical IR
    Given the default Tailwind v4 style plugin is registered
    When a Panel component composed with cva and twMerge is lowered into IR
    Then twMerge resolves overridden padding and width utilities into canonical IR props
    And variant background and border colors compile to expected RGB tokens

  @tailwind
  Scenario: Override Tailwind utility classes with inline style cascade
    Given the default Tailwind v4 style plugin is registered
    When a Container combines Tailwind class utilities with inline style overrides
    Then inline padding, borderRadius, width, overflow, fontSize, fontWeight, and color override the class values

  @tailwind
  Scenario: Lower dark, hover, active, disabled, and data-[...] variants
    Given the default Tailwind v4 style plugin is registered
    When a Container and Button use dark:, hover:, active:, disabled:, and data-[...]: classes
    Then light and dark color props, interactive state maps, and dynamic data_styles rules are lowered accurately

  @tailwind
  Scenario: Lower Tailwind v4 linear gradients and shadows with CSS variable inheritance
    Given the default Tailwind v4 style plugin is registered
    When a Container and Button use bg-gradient-to-r, bg-linear-to-br, dark gradient overrides, and tinted shadows
    Then gradient angles, color stops, dark inherited angles, and interactive shadow states are lowered accurately

  @tailwind
  Scenario: Compile custom @theme design tokens and @utility rules
    Given a custom Tailwind v4 style plugin defining @theme tokens and an @utility rule
    When a Container uses the custom theme colors, border radius token, opacity modifier, and custom utility
    Then the lowered IR reflects the exact custom RGB color, opacity, radius, and padding values

  @tailwind
  Scenario: Fail fast with diagnostic errors on utility typos, unsupported CSS, and stacked states
    Given the default Tailwind v4 style plugin is registered
    When invalid Tailwind classes are lowered:
      | class_name                           | element   | error_pattern                        |
      | p-4 bg-not-a-color                   | Container | bg-not-a-color                       |
      | backdrop-blur-md                     | Container | backdrop-filter                      |
      | md:p-4                               | Container | Unsupported Tailwind variant         |
      | focus:bg-blue-500                    | Button    | :focus                               |
      | hover:active:bg-blue-500             | Button    | stacked interactive pseudo-classes   |
      | data-[a]:data-[b]:bg-white           | Button    | duplicate data attribute             |
      | p-4 dark:p-8                         | Container | cannot override prop "padding"       |
      | hover:bg-neutral-800                 | Container | is not supported on <Container>      |
    Then every invalid class throws a StaticEvalError matching its expected diagnostic pattern

  @mdx
  Scenario: Compile GFM MDX documents with YAML and TOML frontmatter and code fence metadata
    Given a clean MDX and Tailwind test environment
    When parseCodeMeta parses title, filename, and showLineNumbers metadata strings
    Then the parsed metadata matches expected title and line-number flags
    When compileMdxSource compiles a GFM MDX document with YAML frontmatter, tables, task lists, strikethrough, and fenced Rust code
    Then the compiled ESM imports @draki/core/jsx-runtime and useMDXComponents, extracts frontmatter and languages, and preserves code fence metadata
    When compileMdxSource compiles an MDX document with TOML frontmatter
    Then the extracted TOML frontmatter preserves strings, booleans, numbers, and arrays

  @mdx
  Scenario: Highlight code with dual-theme Shiki and lower CodeBlock with line numbers and copy action
    Given a clean MDX and Tailwind test environment
    When prepareShiki loads Rust and TSX grammars with dual themes "vitesse-light" and "vitesse-dark"
    Then normalizeShikiLang normalizes aliases and highlightCodeSync reconstructs source losslessly with distinct light and dark colors
    When CodeBlock lowers highlighted Rust code with a title and line numbers
    Then the IR contains monospace RichText, dual-theme colored Span tokens, title text, line numbers, and a clipboard_write copy action
    And a non-copyable plaintext CodeBlock omits the copy Button and Shiki Spans

  @mdx
  Scenario: Render Prose typography with custom useMDXComponents overrides
    Given a clean MDX and Tailwind test environment
    When Prose renders an MDX content component inside withMDXComponents using custom heading and paragraph overrides
    Then useMDXComponents resolves the active Prose and custom override components
    And the lowered IR includes the custom override markers and unwinds component context cleanly

  @mdx
  Scenario: Prepare an MDX project and register compiled MDX sources in the ESM loader
    Given a temporary MDX project directory with an app/docs/page.mdx file
    When prepareMdxProject compiles the temporary project
    Then the prepared result lists the discovered MDX file and referenced Shiki languages
    And getCompiledMdxSource returns the registered compiled ESM source
    When registerCompiledMdxSource registers a synthetic compiled MDX path and clearCompiledMdxSources runs
    Then the registered source is retrievable before clear and undefined after clear

  @ui
  Scenario: Lower cross-engine shadcn layout, navigation, form, feedback, and overlay components
    Given the Tailwind style plugin is active for @draki/ui tests
    When Button, Card, Badge, Alert, Breadcrumb, Tabs, Sidebar, form controls, EmptyState, and Dialog are lowered together
    Then the root Stack lowers cleanly with both workspace layout and Dialog modal layers
    And Card, Breadcrumb, Tabs, Sidebar, Alert, Badge, and form widgets are present in the lowered IR tree

  @ui
  Scenario: Lower shadcn ChartCard with LineChart, AreaChart, BarChart, DonutChart, and Sparkline
    Given the Tailwind style plugin is active for @draki/ui tests
    When ChartCard wraps LineChart, AreaChart, BarChart, DonutChart, and Sparkline
    Then the lowered IR contains the ChartCard heading and 5 Chart widget nodes

  @ui
  Scenario: Apply dynamic data-* styling on TabTrigger, SidebarItem, Badge, and Button
    Given the Tailwind style plugin is active for @draki/ui tests
    When TabTrigger, SidebarItem, Badge, and Button use reactive contract bindings with data-[...]: classes
    Then each lowered node preserves dynamic data_styles rules without duplicating JSX branches

  @gpui-kit
  Scenario: Lower and emit all GPUI Kit Liquid Glass, Typora Markdown, navigation, and chart card components
    Given the Tailwind style plugin is active for @draki/gpui-kit tests
    When a GPUI workspace lowers GlassCapsule, GlassSidebar, GlassStatusBar, GlassToolbar, KitButton, KitBadge, KitTabs, KitCard, KitChartCard, KitDialog, KitMarkdownEditor, KitMarkdownView, and KitResizableSplit
    Then the lowered IR emits valid GPUI Rust via generateGpuiAppRs including resizable panes, inputs, markdown, chart card, and glass surfaces
    And the emitted GPUI Kit Rust code passes rustfmt --edition 2024 validation

  @gpui-kit
  Scenario: Preserve dynamic data-* styling rules and href navigation branches on GPUI Kit components
    Given the Tailwind style plugin is active for @draki/gpui-kit tests
    When KitTabTrigger, KitSidebarItem, KitButton, and KitBadge use dynamic data-* classes and KitSidebarItem and KitBreadcrumbItem use href links
    Then dynamic data_styles rules are preserved on GpuiTab, SidebarItem, Button, and Badge
    And href items lower into Link navigation nodes alongside right-aligned GlassSidebar and vertical KitDivider
