Feature: Dual-Engine Sortable and Kanban Code Generation

  Scenario: Sortable Kanban page with #[draki_actions] contract emits full Iced 0.14 Rust wiring
    Given the "@draki/dnd" compiler plugin is registered
    And a dual-engine sortable Kanban TSX page using #[draki_actions] and useUiState
    When Iced code generation runs on the Kanban page
    Then the generated Rust passes rustfmt syntax verification
    And the generated Rust contains "draki_plugin_dnd::iced::DndContext::new"
    And the generated Rust contains "draki_plugin_dnd::iced::SortableContext::new"
    And the generated Rust contains "draki_plugin_dnd::iced::SortableItem::with_options"
    And the generated Rust contains "draki_plugin_dnd::iced::DragHandle::new"
    And the generated Rust contains "draki_plugin_dnd::iced::Droppable::new"
    And the generated Rust contains "draki_plugin_dnd::iced::DragOverlay::new"
    And the generated Rust contains "draki_plugin_dnd::BuiltinCollision::ClosestCorners"
    And the generated Rust contains "draki_plugin_dnd::BuiltinModifier::RestrictToVerticalAxis"
    And the generated Rust contains "draki_plugin_dnd::BuiltinModifier::SnapToGrid"
    And the generated Rust contains "draki_plugin_dnd::BuiltinSortingStrategy::VerticalList"
    And the generated Rust contains "PointerSensorConfig::with_distance(6.0_f32)"
    And the generated Rust contains "KeyboardSensorConfig::with_step(24.0_f32)"
    And the generated Rust contains "AutoScrollConfig"
    And the generated Rust contains "threshold_px: 48.0_f32"
    And the generated Rust contains "max_speed_px_per_sec: 360.0_f32"
    And the generated Rust contains "0.4_f32"
    And the generated Rust contains ".with_group(\"card\")"
    And the generated Rust contains ".with_container(\"todo\")"
    And the generated Rust contains ".accepts("
    And the generated Rust contains ".on_drag_start("
    And the generated Rust contains ".on_drag_over("
    And the generated Rust contains ".on_drag_end("
    And the generated Rust contains ".on_drag_cancel("
    And the generated Rust contains ".on_drop("
    And the generated Rust contains "OnDragStart"
    And the generated Rust contains "OnDragOver"
    And the generated Rust contains "OnDragEnd"
    And the generated Rust contains "OnDragCancel"
    And the generated Rust contains "OnArchiveDrop"

  Scenario: Identical engine-agnostic Kanban TSX page emits full GPUI 0.3 Rust wiring
    Given the "@draki/dnd" compiler plugin is registered
    And a dual-engine sortable Kanban TSX page using #[draki_actions] and useUiState
    When GPUI code generation runs on the Kanban page
    Then the generated Rust passes rustfmt syntax verification
    And the generated Rust contains "draki_plugin_dnd::gpui::DndContext::new"
    And the generated Rust contains "draki_plugin_dnd::gpui::SortableContext::new"
    And the generated Rust contains "draki_plugin_dnd::gpui::SortableItem::with_options"
    And the generated Rust contains "draki_plugin_dnd::gpui::DragHandle::new"
    And the generated Rust contains "draki_plugin_dnd::gpui::Droppable::new"
    And the generated Rust contains "draki_plugin_dnd::gpui::DragOverlay::new"
    And the generated Rust contains "draki_plugin_dnd::BuiltinCollision::ClosestCorners"
    And the generated Rust contains "draki_plugin_dnd::BuiltinModifier::RestrictToVerticalAxis"
    And the generated Rust contains "draki_plugin_dnd::BuiltinModifier::SnapToGrid"
    And the generated Rust contains "draki_plugin_dnd::BuiltinSortingStrategy::VerticalList"
    And the generated Rust contains "PointerSensorConfig::with_distance(6.0_f32)"
    And the generated Rust contains "KeyboardSensorConfig::with_step(24.0_f32)"
    And the generated Rust contains "AutoScrollConfig"
    And the generated Rust contains "threshold_px: 48.0_f32"
    And the generated Rust contains "max_speed_px_per_sec: 360.0_f32"
    And the generated Rust contains "0.4_f32"
    And the generated Rust contains ".with_group(\"card\")"
    And the generated Rust contains ".with_container(\"todo\")"
    And the generated Rust contains ".accepts("
    And the generated Rust contains ".on_drag_start("
    And the generated Rust contains ".on_drag_over("
    And the generated Rust contains ".on_drag_end("
    And the generated Rust contains ".on_drag_cancel("
    And the generated Rust contains ".on_drop("
    And the generated Rust contains "OnDragStart"
    And the generated Rust contains "OnDragOver"
    And the generated Rust contains "OnDragEnd"
    And the generated Rust contains "OnDragCancel"
    And the generated Rust contains "OnArchiveDrop"

  Scenario: Pure-TSX useUiState page wires string, bool, int, delay sensor, and batch() cleanly on both engines
    Given the "@draki/dnd" compiler plugin is registered
    And a pure-TSX DnD page using string, bool, and numeric useUiState setters, delay sensor, and batch()
    When Iced code generation runs on the pure-TSX page
    Then the generated Rust passes rustfmt syntax verification
    And the generated Rust contains "draki_plugin_dnd::iced::DndContext::new"
    And the generated Rust contains "PointerSensorConfig::with_delay(180, 4.0_f32)"
    And the generated Rust contains ".on_drag_start("
    And the generated Rust contains ".on_drag_move("
    And the generated Rust contains ".on_drag_over("
    And the generated Rust contains ".on_drag_end("
    And the generated Rust contains ".on_drag_cancel("
    And the generated Rust contains ".on_drop("
    And the generated Rust contains "__dnd_ev.active_id.clone()"
    And the generated Rust contains "__dnd_ev.summary()"
    And the generated Rust contains "__dnd_ev.over_id.is_some()"
    And the generated Rust contains "__dnd_ev.delta.y as i32"
    And the generated Rust contains ".clear()"
    And the generated Rust contains "+= 1"
    When GPUI code generation runs on the pure-TSX page
    Then the generated Rust passes rustfmt syntax verification
    And the generated Rust contains "draki_plugin_dnd::gpui::DndContext::new"
    And the generated Rust contains "PointerSensorConfig::with_delay(180, 4.0_f32)"
    And the generated Rust contains ".on_drag_start("
    And the generated Rust contains ".on_drag_move("
    And the generated Rust contains ".on_drag_over("
    And the generated Rust contains ".on_drag_end("
    And the generated Rust contains ".on_drag_cancel("
    And the generated Rust contains ".on_drop("
    And the generated Rust contains "__dnd_ev.active_id.clone()"
    And the generated Rust contains "__dnd_ev.summary()"
    And the generated Rust contains "__dnd_ev.over_id.is_some()"
    And the generated Rust contains "__dnd_ev.delta.y as i32"
    And the generated Rust contains ".clear()"
    And the generated Rust contains "+= 1"

  Scenario: @draki/dnd package manifest declares compilerPlugin and per-engine Rust crate features
    When the "@draki/dnd" package.json manifest is inspected
    Then draki.compilerPlugin should be "./src/index.ts"
    And draki.crates should include "draki-plugin-dnd"
    And draki.engineCrates.iced should enable feature "iced" on "draki-plugin-dnd"
    And draki.engineCrates.gpui should enable feature "gpui" on "draki-plugin-dnd"
