Feature: Core Extension Architecture and Headless DnD Primitives

  Scenario: Core and engine emitters remain DnD-free when the @draki/dnd compiler plugin is unregistered
    Given the "@draki/dnd" compiler plugin is unregistered
    When a TSX page containing <DndContext>, <Draggable>, and <Droppable> is evaluated into IR
    And Iced code generation is attempted without the plugin
    Then code generation fails with StaticEvalError mentioning "Primitive <DndContext> is not supported by @draki/iced-core" on tag "DndContext"
    When GPUI code generation is attempted without the plugin
    Then code generation fails with StaticEvalError mentioning "Primitive <DndContext> is not supported by @draki/gpui-core" on tag "DndContext"

  Scenario: Registering @draki/dnd via CompilerPlugin unlocks both Iced and GPUI without core changes
    Given the "@draki/dnd" compiler plugin is registered
    When a TSX page with <DndContext>, <Draggable>, <DragHandle>, <Droppable>, and <DragOverlay> is lowered
    Then the IR root tag should be "DndContext"
    And the IR XML snapshot should contain "DndContext", "Draggable", "DragHandle", "Droppable", "DragOverlay", and "@draki/dnd:dnd_context_config"
    When Iced code generation runs on the IR
    Then the generated Rust passes rustfmt syntax verification
    And the generated Rust contains "draki_plugin_dnd::iced::DndContext::new"
    And the generated Rust contains "draki_plugin_dnd::iced::Draggable::new"
    And the generated Rust contains "draki_plugin_dnd::iced::DragHandle::new"
    And the generated Rust contains "draki_plugin_dnd::iced::Droppable::new"
    And the generated Rust contains "draki_plugin_dnd::iced::DragOverlay::new"
    When GPUI code generation runs on the IR
    Then the generated Rust passes rustfmt syntax verification
    And the generated Rust contains "draki_plugin_dnd::gpui::DndContext::new"
    And the generated Rust contains "draki_plugin_dnd::gpui::Draggable::new"
    And the generated Rust contains "draki_plugin_dnd::gpui::DragHandle::new"
    And the generated Rust contains "draki_plugin_dnd::gpui::Droppable::new"
    And the generated Rust contains "draki_plugin_dnd::gpui::DragOverlay::new"

  Scenario: Project auto-discovery loads @draki/dnd from node_modules package.json draki.compilerPlugin
    Given the "@draki/dnd" compiler plugin is unregistered
    And a temporary Draki project with "@draki/dnd" linked in node_modules
    When prepareCompilerPluginsForProject runs for that project
    Then "@draki/dnd" is registered in the active compiler plugins

  Scenario Outline: Invalid primitive configurations fail fast with exact StaticEvalError diagnostics
    Given the "@draki/dnd" compiler plugin is registered
    When the invalid primitive case "<case>" is evaluated
    Then evaluation fails with StaticEvalError mentioning "<expected_message>" on tag "<expected_tag>" prop "<expected_prop>"

    Examples:
      | case                      | expected_message           | expected_tag    | expected_prop      |
      | missing_draggable_id      | requires an \"id\" prop    | Draggable       | id                 |
      | missing_droppable_id      | requires an \"id\" prop    | Droppable       | id                 |
      | empty_sortable_items      | empty static array         | SortableContext | items              |
      | empty_sensors_array       | non-empty array of sensors | DndContext      | sensors            |
      | invalid_collision         | Invalid collisionDetection | DndContext      | collisionDetection |
      | invalid_strategy          | Invalid strategy           | SortableContext | strategy           |
      | invalid_opacity           | must be a number in [0, 1] | Draggable       | draggingOpacity    |
      | negative_opacity          | must be a number in [0, 1] | Draggable       | draggingOpacity    |
      | sensor_distance_and_delay | cannot specify both        | DndContext      | sensors            |
      | negative_snap_grid        | positive finite grid size  | DndContext      | modifiers          |
      | invalid_event_handler     | Event handlers must bind   | DndContext      | onDragEnd          |

  Scenario: Pure arrayMove utility reorders items immutably across forward, backward, and boundary indices
    Given a static item list "alpha,beta,gamma,delta"
    When arrayMove moves index 0 to index 2
    Then the reordered list should be "beta,gamma,alpha,delta"
    And the original list should remain "alpha,beta,gamma,delta"
    When arrayMove moves index 3 to index 1
    Then the reordered list should be "alpha,delta,beta,gamma"
    When arrayMove moves index 2 to index 2
    Then the reordered list should be "alpha,beta,gamma,delta"
    When arrayMove moves index -1 to index 2
    Then the reordered list should be "alpha,beta,gamma,delta"
    When arrayMove moves index 0 to index 99
    Then the reordered list should be "alpha,beta,gamma,delta"
