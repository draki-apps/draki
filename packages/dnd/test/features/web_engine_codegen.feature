@headless @web
Feature: Web Engine Metadata, Code Generation, and WebDndSession Lifecycle

  @ts
  Scenario: @draki/dnd plugin and package manifest declare Web engine support
    When the "@draki/dnd" compiler plugin and package.json manifest are inspected
    Then dndCompilerPlugin.supportedEngines should include "web" alongside "iced" and "gpui"
    And dndCompilerPlugin.emitters.web should be an executable emitter function
    And draki.engines should include "web" alongside "iced" and "gpui"
    And draki.engineCrates.web should enable feature "web" on "draki-plugin-dnd"

  @ts
  Scenario: emitWebDndNode generates syntactically valid Web Rust for all seven Kanban DnD widgets
    Given the "@draki/dnd" compiler plugin is registered
    And a dual-engine sortable Kanban TSX page using #[draki_actions] and useUiState
    When Web code generation runs on the Kanban page
    Then the generated Rust passes rustfmt syntax verification
    And the generated Rust contains "draki_plugin_dnd::web::DndContext::new(\"kanban\".to_string()"
    And the generated Rust contains ".sensors("
    And the generated Rust contains ".collision(draki_plugin_dnd::BuiltinCollision::ClosestCorners)"
    And the generated Rust contains ".modifiers("
    And the generated Rust contains ".auto_scroll("
    And the generated Rust contains "draki_plugin_dnd::web::SortableContext::new(\"todo\".to_string()"
    And the generated Rust contains ".strategy(draki_plugin_dnd::BuiltinSortingStrategy::VerticalList)"
    And the generated Rust contains "draki_plugin_dnd::web::SortableItem::with_options("
    And the generated Rust contains "draki_plugin_dnd::web::DragHandle::new("
    And the generated Rust contains "draki_plugin_dnd::web::Droppable::new(\"archive\".to_string()"
    And the generated Rust contains "draki_plugin_dnd::web::DragOverlay::new("
    And the generated Rust contains ".into_web_node()"

  @ts
  Scenario: emitWebDndNode lowers pure-TSX Draggable and reactive useUiState event handlers for Web
    Given the "@draki/dnd" compiler plugin is registered
    And a pure-TSX DnD page using string, bool, and numeric useUiState setters, delay sensor, and batch()
    When Web code generation runs on the pure-TSX page
    Then the generated Rust passes rustfmt syntax verification
    And the generated Rust contains "draki_plugin_dnd::web::Draggable::new(\"chip-a\".to_string()"
    And the generated Rust contains "draki_plugin_dnd::web::Droppable::new(\"bin\".to_string()"
    And the generated Rust contains "__dnd_ev.active_id.clone()"
    And the generated Rust contains "__dnd_ev.delta.y"
    And the generated Rust contains "__dnd_ev.over_id.is_some()"
    And the generated Rust contains "__dnd_ev.summary()"

  @rust @rust_plugin
  Scenario: DndPlugin declares EngineKind::Web compatibility and boots on Web/WASM AppLifecycle
    Given a DndPlugin registered on an AppLifecycle targeting EngineKind::Web and TargetPlatform::Wasm
    When the Web AppLifecycle boots and creates a DnD context in DndRegistry
    Then DndPlugin supports EngineKind::Web, EngineKind::Iced, and EngineKind::Gpui but excludes EngineKind::Tui
    And the registry context executes a pointer drag and broadcasts drag_start and drag_end on the Web host bus

  @rust @rust_web
  Scenario: WebDndSession drives pointer drag-and-drop and keyboard Escape cancel over rendered WebNode handlers
    Given a WebDndSession for context "kanban" with draggable "c1" and droppable "col-done"
    And a rendered web DndContext with all seven web DnD widgets emitting semantic data-dnd-* and aria-* attributes
    When primary pointer down, pointer move over "col-done", and pointer up are dispatched through the rendered handlers
    Then the rendered handlers emit Start("c1"), Move(200, 0), final Move(200, 0), and End("col-done") and clear the active drag
    When a second drag starts and Escape is dispatched via WebKeyEvent
    Then the handler emits Cancel(KeyboardEscape) and clears the active drag
    And map_web_key maps Space and ArrowDown to KeyboardKey while ignoring non-DnD keys like Tab
