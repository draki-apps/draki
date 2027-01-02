//! Isolated integration test verifying exact `ACTIVE_CHART_DEBUG_COUNT` refcounting across
//! concurrent `DevToolsHub` active transitions and drops without sibling unit-test noise.

use draki_devtools::{DevToolsCommand, DevToolsHub, StyleOverride};
use draki_runtime::chart_debug;

#[test]
fn devtools_hub_active_transitions_and_drop_maintain_exact_chart_debug_refcount() {
    chart_debug::reset_chart_debug_active();
    assert_eq!(chart_debug::active_chart_debug_count(), 0);
    assert!(!chart_debug::is_chart_debug_active());

    let hub_a = DevToolsHub::with_build_id("gpui", "Isolated Gate A", 0x101);
    let hub_b = DevToolsHub::with_build_id("iced", "Isolated Gate B", 0x202);
    assert_eq!(chart_debug::active_chart_debug_count(), 0);
    assert!(!chart_debug::is_chart_debug_active());

    // 1. Inspector guard activates hub_a -> refcount 0 -> 1.
    let inspector_a = hub_a.register_inspector_active();
    assert_eq!(chart_debug::active_chart_debug_count(), 1);
    assert!(chart_debug::is_chart_debug_active());

    // 2. Style override on hub_b activates hub_b -> refcount 1 -> 2.
    hub_b.apply_command(DevToolsCommand::SetStyleOverride {
        node_id: "u:1".into(),
        patch: StyleOverride {
            bg: Some("#112233".into()),
            ..Default::default()
        },
    });
    assert!(hub_b.is_active());
    assert_eq!(chart_debug::active_chart_debug_count(), 2);
    assert!(chart_debug::is_chart_debug_active());

    // 3. Additional activation source on hub_b does NOT double-increment hub_b's slot.
    hub_b.set_inspection_active(true);
    assert_eq!(chart_debug::active_chart_debug_count(), 2);

    // 4. Dropping inspector_a deactivates hub_a -> refcount 2 -> 1 (still active via hub_b).
    drop(inspector_a);
    assert!(!hub_a.is_active());
    assert_eq!(chart_debug::active_chart_debug_count(), 1);
    assert!(chart_debug::is_chart_debug_active());

    // 5. Clearing overrides on hub_b while inspection is still active keeps refcount at 1.
    hub_b.apply_command(DevToolsCommand::ClearStyleOverride { node_id: None });
    assert!(hub_b.is_active());
    assert_eq!(chart_debug::active_chart_debug_count(), 1);

    // 6. Dropping an active hub without explicitly deactivating releases its refcount 1 -> 0.
    drop(hub_b);
    drop(hub_a);
    assert_eq!(chart_debug::active_chart_debug_count(), 0);
    assert!(!chart_debug::is_chart_debug_active());
}
