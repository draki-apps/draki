@headless @iced @gpui @tui @web
Feature: Accessibility (a11y) Plugin, AccessKit Bridge, Focus Traps, and WCAG 2.1 Auditing
  As a Draki application developer
  I want an external accessibility plugin extending Draki core without modifying core internals
  So that desktop, terminal, and web UIs expose valid AccessKit trees, deterministic focus traps,
  screen-reader announcements, and compile-time + runtime WCAG 2.1 checks

  @rust @ts
  Scenario: Lower WAI-ARIA metadata via a11yProps and export a valid AccessKit TreeUpdate
    Given a Draki view annotated with a11yProps roles, labels, states, bounds, and heading levels
    And an A11yTree containing window, main landmark, heading, checkbox, slider, and button nodes
    When the semantic tree is converted via to_accesskit_update
    Then the resulting accesskit::TreeUpdate contains TreeInfo with root and toolkit metadata
    And every reachable node maps to its corresponding accesskit::Role, Toggled, Live, Rect, and zero-based level
    And a11yProps rejects invalid heading levels outside 1..=6, empty roles, and blank labels with StaticEvalError

  @rust
  Scenario: Deterministic Tab and Shift+Tab focus ordering skips disabled, hidden, and negative tabIndex nodes
    Given an A11yTree with positive tab_index controls, natural tab_index 0 controls, a disabled button, a negative tab_index control, and a hidden subtree containing an interactive button
    When the user presses Tab repeatedly through FocusManager::focus_next
    Then focus visits positive tab_index controls in ascending order before natural document order
    And focus wraps around cleanly while skipping disabled, negative tab_index, and hidden-subtree nodes
    And Shift+Tab via FocusManager::focus_prev traverses the exact reverse order

  @rust
  Scenario: Nested FocusTrap stack confines focus and restores previous focus on pop
    Given focus is currently on a trigger button in the main document
    When an outer dialog focus trap is pushed via push_trap
    Then Tab and Shift+Tab cycle strictly within the outer dialog's focusable controls
    When a nested confirmation alert dialog trap is pushed on top of the outer dialog
    Then Tab cycles strictly within the nested alert dialog and direct focus outside the trap is rejected
    When the nested trap is popped via pop_trap
    Then focus automatically restores to the previously focused control inside the outer dialog
    When the outer trap is popped via pop_trap
    Then focus automatically restores to the original trigger button in the main document

  @rust
  Scenario: Roving tabindex group navigation moves across composite widget items
    Given a TabList container holding three Tab items where the middle tab is disabled
    When move_in_group is invoked with delta +1 and -1
    Then focus skips the disabled tab and wraps between enabled tabs
    And the active tab receives tab_index 0 while inactive sibling tabs receive tab_index -1

  @rust @ts
  Scenario: Live region announcer records bounded announcements and bridges plugin commands
    Given an A11yPlugin registered on AppLifecycle across desktop and WASM targets
    When polite and assertive announcements are dispatched via a11y.announce or SystemEvent::Plugin commands
    Then the bounded announcement history preserves the newest records without exceeding capacity
    And A11yEvent::Announcement is delivered to both A11yEventListener and AppHandle PluginEvent commands
    And reduced_motion and high_contrast preference updates propagate to the backend and listeners

  @rust @ts
  Scenario: Automated WCAG 2.1 auditing catches contrast, naming, heading, hidden-focus, duplicate-ID, and modal defects
    Given a Rust A11yTree and a lowered TypeScript IrNode tree containing accessibility defects
    When audit_tree and auditIrTree evaluate the trees
    Then exact WCAG 2.1 relative luminance and alpha-composited contrast ratios flag light and dark pairs below 4.5:1 AA
    And interactive controls missing accessible names, heading skips (H1 to H4), invalid heading levels, focusable controls inside hidden subtrees, duplicate IDs, and unlabeled or empty modals are reported
    And a compliant accessible tree passes both Rust and TypeScript audits with zero findings
