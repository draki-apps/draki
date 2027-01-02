//! Executable BDD specification suite running Gherkin `.feature` files against `draki-plugin-dnd`.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::{Step, parse_feature, run_feature};
use draki_plugin_dnd::{
    AutoScrollConfig, BuiltinCollision, BuiltinModifier, BuiltinSortingStrategy,
    CollisionCandidate, CollisionContext, CollisionDetector, DndConfig, DndEngine, DndError,
    DndEvent, DndPlugin, DndRegistry, DndSnapshot, DragCancelReason, DragData, DragEndEvent,
    DraggableNode, DroppableNode, KeyboardKey, KeyboardSensorConfig, Point, PointerSensorConfig,
    Rect, SensorConfig, SortableContainer, array_move, array_moved,
};
use draki_runtime::{AppCommand, AppLifecycle, EngineKind, PluginEvent, SystemEvent};

struct AlwaysPickLastDetector;

impl CollisionDetector for AlwaysPickLastDetector {
    fn detect(&self, ctx: &CollisionContext<'_>) -> Vec<CollisionCandidate> {
        ctx.droppables
            .last()
            .map(|d| {
                vec![CollisionCandidate {
                    id: d.id.clone(),
                    score: 1.0,
                }]
            })
            .unwrap_or_default()
    }
}

#[derive(Default)]
struct BddWorld {
    engine: Option<DndEngine>,
    second_engine: Option<DndEngine>,
    events: Vec<DndEvent>,
    containers: BTreeMap<String, Vec<String>>,
    lifecycle: Option<AppLifecycle>,
    registry: Option<Arc<DndRegistry>>,
    received_commands: Vec<AppCommand>,
}

impl BddWorld {
    fn engine_mut(&mut self) -> &mut DndEngine {
        self.engine
            .as_mut()
            .expect("Given step must initialize a DnD context first")
    }

    fn engine_ref(&self) -> &DndEngine {
        self.engine
            .as_ref()
            .expect("Given step must initialize a DnD context first")
    }

    fn last_end(&self) -> &DragEndEvent {
        self.events
            .iter()
            .rev()
            .find_map(|ev| match ev {
                DndEvent::End(e) => Some(e),
                _ => None,
            })
            .expect("expected a DragEnd event to have been emitted")
    }

    fn drain_lifecycle_commands(&mut self) {
        self.received_commands.clear();
        if let Some(lc) = &self.lifecycle {
            for cmd in lc.command_receiver().try_iter() {
                self.received_commands.push(cmd);
            }
        }
    }
}

fn parse_rect(raw: &str) -> Rect {
    let nums: Vec<f32> = raw
        .split(',')
        .map(|s| s.trim().parse::<f32>().expect("valid rect float"))
        .collect();
    assert_eq!(
        nums.len(),
        4,
        "rect must have 4 comma-separated floats: {raw}"
    );
    Rect::new(nums[0], nums[1], nums[2], nums[3])
}

fn parse_point(raw: &str) -> Point {
    let nums: Vec<f32> = raw
        .split(',')
        .map(|s| s.trim().parse::<f32>().expect("valid point float"))
        .collect();
    assert_eq!(
        nums.len(),
        2,
        "point must have 2 comma-separated floats: {raw}"
    );
    Point::new(nums[0], nums[1])
}

fn parse_collision(raw: &str) -> BuiltinCollision {
    match raw {
        "rect_intersection" => BuiltinCollision::RectIntersection,
        "closest_center" => BuiltinCollision::ClosestCenter,
        "closest_corners" => BuiltinCollision::ClosestCorners,
        "pointer_within" => BuiltinCollision::PointerWithin,
        "pointer_then_closest_corners" => BuiltinCollision::PointerThenClosestCorners,
        other => panic!("unknown collision name: {other}"),
    }
}

fn parse_modifier(raw: &str) -> BuiltinModifier {
    match raw.trim() {
        "restrict_to_vertical_axis" => BuiltinModifier::RestrictToVerticalAxis,
        "restrict_to_horizontal_axis" => BuiltinModifier::RestrictToHorizontalAxis,
        "restrict_to_parent_element" => BuiltinModifier::RestrictToParentElement,
        "restrict_to_window_edges" => BuiltinModifier::RestrictToWindowEdges,
        "snap_center_to_cursor" => BuiltinModifier::SnapCenterToCursor,
        other => {
            if let Some(size) = other.strip_prefix("snap_to_grid_") {
                BuiltinModifier::SnapToGrid {
                    grid_size: size.parse::<f32>().expect("valid grid size"),
                }
            } else {
                panic!("unknown modifier name: {other}");
            }
        }
    }
}

fn parse_key(raw: &str) -> KeyboardKey {
    match raw {
        "Space" => KeyboardKey::Space,
        "Enter" => KeyboardKey::Enter,
        "Escape" => KeyboardKey::Escape,
        "ArrowUp" => KeyboardKey::ArrowUp,
        "ArrowDown" => KeyboardKey::ArrowDown,
        "ArrowLeft" => KeyboardKey::ArrowLeft,
        "ArrowRight" => KeyboardKey::ArrowRight,
        other => panic!("unknown key: {other}"),
    }
}

fn parse_cancel_reason(raw: &str) -> DragCancelReason {
    match raw {
        "keyboard_escape" => DragCancelReason::KeyboardEscape,
        "pointer_lost" => DragCancelReason::PointerLost,
        "programmatic" => DragCancelReason::Programmatic,
        "context_reset" => DragCancelReason::ContextReset,
        other => panic!("unknown cancel reason: {other}"),
    }
}

fn extract_quoted(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else { break };
        out.push(&after[..end]);
        rest = &after[end + 1..];
    }
    out
}

fn register_sortable_table(
    world: &mut BddWorld,
    container_id: &str,
    strategy: BuiltinSortingStrategy,
    table: &[Vec<String>],
) {
    assert!(
        table.len() >= 2,
        "sortable table requires header + at least one item row"
    );
    let mut ids = Vec::new();
    for (idx, row) in table.iter().skip(1).enumerate() {
        let id = row[0].clone();
        let rect = Rect::new(
            row[1].parse().expect("x"),
            row[2].parse().expect("y"),
            row[3].parse().expect("w"),
            row[4].parse().expect("h"),
        );
        let data = DragData::new().with_container(container_id).with_index(idx);
        world
            .engine_mut()
            .register_draggable(DraggableNode::new(id.clone(), rect).with_data(data.clone()));
        world
            .engine_mut()
            .register_droppable(DroppableNode::new(id.clone(), rect).with_data(data));
        ids.push(id);
    }
    world
        .containers
        .insert(container_id.to_string(), ids.clone());
    world
        .engine_mut()
        .register_sortable(SortableContainer::new(container_id, ids, strategy));
}

fn assert_approx(actual: f32, expected: f32, label: &str) {
    assert!(
        (actual - expected).abs() < 1e-2,
        "{label}: expected {expected}, got {actual}"
    );
}

fn execute_step(world: &mut BddWorld, step: &Step) {
    let text = step.text.as_str();
    let quoted = extract_quoted(text);

    if text.starts_with("a DnD context ") && text.contains("with pointer sensor distance ") {
        let id = quoted[0];
        let dist: f32 = text
            .rsplit("distance ")
            .next()
            .unwrap()
            .parse()
            .expect("distance");
        let cfg = DndConfig::new(id).with_sensors(vec![SensorConfig::Pointer(
            PointerSensorConfig::with_distance(dist),
        )]);
        world.engine = Some(DndEngine::new(cfg));
    } else if text.starts_with("a DnD context ") && text.contains("with pointer sensor delay ") {
        let id = quoted[0];
        let after = text.split("delay ").nth(1).unwrap();
        let (delay_part, tol_part) = after.split_once("ms and tolerance ").unwrap();
        let delay_ms: u64 = delay_part.trim().parse().expect("delay_ms");
        let tolerance: f32 = tol_part.trim().parse().expect("tolerance");
        let cfg = DndConfig::new(id).with_sensors(vec![SensorConfig::Pointer(
            PointerSensorConfig::with_delay(delay_ms, tolerance),
        )]);
        world.engine = Some(DndEngine::new(cfg));
    } else if text.starts_with("a DnD context ") && text.contains("with keyboard sensor step ") {
        let id = quoted[0];
        let step_px: f32 = text.rsplit("step ").next().unwrap().parse().expect("step");
        let cfg = DndConfig::new(id).with_sensors(vec![SensorConfig::Keyboard(
            KeyboardSensorConfig::with_step(step_px),
        )]);
        world.engine = Some(DndEngine::new(cfg));
    } else if text.starts_with("a DnD context ") && text.contains("using collision ") {
        let cfg = DndConfig::new(quoted[0]).with_collision(parse_collision(quoted[1]));
        world.engine = Some(DndEngine::new(cfg));
    } else if text.starts_with("a DnD context ")
        && text.contains("using a custom always-pick-last collision detector")
    {
        let mut engine = DndEngine::new(DndConfig::new(quoted[0]));
        engine.set_collision_detector(AlwaysPickLastDetector);
        world.engine = Some(engine);
    } else if text.starts_with("a DnD context ")
        && text.contains("with context bounds ")
        && text.contains("and auto-scroll threshold ")
    {
        let after_bounds = text.split("with context bounds ").nth(1).unwrap();
        let (rect_str, scroll_str) = after_bounds
            .split_once(" and auto-scroll threshold ")
            .unwrap();
        let (thresh_str, speed_str) = scroll_str.split_once(" speed ").unwrap();
        let cfg = DndConfig::new(quoted[0]).with_auto_scroll(AutoScrollConfig {
            enabled: true,
            threshold_px: thresh_str.trim().parse().expect("threshold"),
            max_speed_px_per_sec: speed_str.trim().parse().expect("speed"),
        });
        let mut engine = DndEngine::new(cfg);
        engine.set_context_bounds(parse_rect(rect_str));
        world.engine = Some(engine);
    } else if text.starts_with("a DnD context ")
        && text.contains("with viewport bounds ")
        && text.contains("and modifier ")
    {
        let rect_str = text
            .split("with viewport bounds ")
            .nth(1)
            .unwrap()
            .split(" and modifier ")
            .next()
            .unwrap();
        let mut engine = DndEngine::new(
            DndConfig::new(quoted[0]).with_modifiers(vec![parse_modifier(quoted[1])]),
        );
        engine.set_viewport_bounds(parse_rect(rect_str));
        world.engine = Some(engine);
    } else if text.starts_with("a DnD context ")
        && text.contains("with context bounds ")
        && text.contains("and modifiers ")
    {
        let rect_str = text
            .split("with context bounds ")
            .nth(1)
            .unwrap()
            .split(" and modifiers ")
            .next()
            .unwrap();
        let mods: Vec<BuiltinModifier> = quoted[1].split(',').map(parse_modifier).collect();
        let mut engine = DndEngine::new(DndConfig::new(quoted[0]).with_modifiers(mods));
        engine.set_context_bounds(parse_rect(rect_str));
        world.engine = Some(engine);
    } else if text.starts_with("a DnD context ")
        && text.contains("with context bounds ")
        && text.contains("and modifier ")
    {
        let rect_str = text
            .split("with context bounds ")
            .nth(1)
            .unwrap()
            .split(" and modifier ")
            .next()
            .unwrap();
        let mut engine = DndEngine::new(
            DndConfig::new(quoted[0]).with_modifiers(vec![parse_modifier(quoted[1])]),
        );
        engine.set_context_bounds(parse_rect(rect_str));
        world.engine = Some(engine);
    } else if text.starts_with("a DnD context ") && text.contains("with modifier ") {
        let cfg = DndConfig::new(quoted[0]).with_modifiers(vec![parse_modifier(quoted[1])]);
        world.engine = Some(DndEngine::new(cfg));
    } else if text.starts_with("a second isolated DnD context ") {
        let rect_str = text.rsplit("at rect ").next().unwrap();
        let mut eng = DndEngine::new(DndConfig::new(quoted[0]));
        eng.register_draggable(DraggableNode::new(quoted[1], parse_rect(rect_str)));
        world.second_engine = Some(eng);
    } else if text.starts_with("a handle-only draggable ") {
        let after_rect = text.split("at rect ").nth(1).unwrap();
        let (drag_rect, handle_rect) = after_rect.split_once(" with handle at ").unwrap();
        world.engine_mut().register_draggable(
            DraggableNode::new(quoted[0], parse_rect(drag_rect))
                .handle_only(true)
                .with_handle_rect(parse_rect(handle_rect)),
        );
    } else if text.starts_with("a disabled draggable ") {
        let rect_str = text.rsplit("at rect ").next().unwrap();
        world
            .engine_mut()
            .register_draggable(DraggableNode::new(quoted[0], parse_rect(rect_str)).disabled(true));
    } else if text.starts_with("a draggable ") && text.contains(" in group ") {
        let rect_str = text
            .split("at rect ")
            .nth(1)
            .unwrap()
            .split(" in group ")
            .next()
            .unwrap();
        world.engine_mut().register_draggable(
            DraggableNode::new(quoted[0], parse_rect(rect_str))
                .with_data(DragData::new().with_group(quoted[1])),
        );
    } else if text.starts_with("a draggable ") {
        let rect_str = text.rsplit("at rect ").next().unwrap();
        world
            .engine_mut()
            .register_draggable(DraggableNode::new(quoted[0], parse_rect(rect_str)));
    } else if text.starts_with("a disabled droppable ") {
        let rect_str = text.rsplit("at rect ").next().unwrap();
        world
            .engine_mut()
            .register_droppable(DroppableNode::new(quoted[0], parse_rect(rect_str)).disabled(true));
    } else if text.starts_with("a droppable ") && text.contains(" accepting groups ") {
        let rect_str = text
            .split("at rect ")
            .nth(1)
            .unwrap()
            .split(" accepting groups ")
            .next()
            .unwrap();
        let groups: Vec<String> = quoted[1].split(',').map(|s| s.trim().to_string()).collect();
        world.engine_mut().register_droppable(
            DroppableNode::new(quoted[0], parse_rect(rect_str)).accepts(groups),
        );
    } else if text.starts_with("a droppable ") {
        let rect_str = text.rsplit("at rect ").next().unwrap();
        world
            .engine_mut()
            .register_droppable(DroppableNode::new(quoted[0], parse_rect(rect_str)));
    } else if text.starts_with("a vertical sortable container ") {
        register_sortable_table(
            world,
            quoted[0],
            BuiltinSortingStrategy::VerticalList,
            &step.table,
        );
    } else if text.starts_with("a horizontal sortable container ") {
        register_sortable_table(
            world,
            quoted[0],
            BuiltinSortingStrategy::HorizontalList,
            &step.table,
        );
    } else if text.starts_with("a grid sortable container ") {
        register_sortable_table(
            world,
            quoted[0],
            BuiltinSortingStrategy::GridSorting,
            &step.table,
        );
    } else if text == "a booted AppLifecycle with DndPlugin registered" {
        let plugin = DndPlugin::new();
        let registry = plugin.registry();
        let mut lc = AppLifecycle::new("DndBddApp", "dev.draki.dnd.bdd", EngineKind::Iced);
        lc.register_plugin(plugin).expect("register DndPlugin");
        lc.boot().expect("boot AppLifecycle");
        world.lifecycle = Some(lc);
        world.registry = Some(registry);
    } else if text.starts_with("a registry context ") {
        let rect_str = text.rsplit("at rect ").next().unwrap();
        let reg = world.registry.as_ref().expect("registry initialized");
        let eng = reg.get_or_create(DndConfig::new(quoted[0]));
        eng.lock()
            .expect("engine lock")
            .register_draggable(DraggableNode::new(quoted[1], parse_rect(rect_str)));
    } else if text.starts_with("the pointer presses at ") {
        let after = text.strip_prefix("the pointer presses at ").unwrap();
        let (pt_str, ms_str) = after.split_once(" at time ").unwrap();
        let ms: u64 = ms_str.trim_end_matches("ms").trim().parse().expect("ms");
        let evs = world.engine_mut().on_pointer_down(parse_point(pt_str), ms);
        world.events.extend(evs);
    } else if text.starts_with("the pointer moves to ") {
        let after = text.strip_prefix("the pointer moves to ").unwrap();
        let (pt_str, ms_str) = after.split_once(" at time ").unwrap();
        let ms: u64 = ms_str.trim_end_matches("ms").trim().parse().expect("ms");
        let evs = world.engine_mut().on_pointer_move(parse_point(pt_str), ms);
        world.events.extend(evs);
    } else if text.starts_with("the pointer releases at ") {
        let pt_str = text.strip_prefix("the pointer releases at ").unwrap();
        let evs = world.engine_mut().on_pointer_up(parse_point(pt_str));
        world.events.extend(evs);
    } else if text.starts_with("the sensor clock ticks to ") {
        let ms: u64 = text
            .strip_prefix("the sensor clock ticks to ")
            .unwrap()
            .trim_end_matches("ms")
            .trim()
            .parse()
            .expect("ms");
        let evs = world.engine_mut().on_tick(ms);
        world.events.extend(evs);
    } else if text.starts_with("the user presses key ") && text.contains(" while focused on ") {
        let key = parse_key(quoted[0]);
        let evs = world.engine_mut().on_key_down(key, Some(quoted[1]));
        world.events.extend(evs);
    } else if text.starts_with("the user presses key ") {
        let key = parse_key(quoted[0]);
        let evs = world.engine_mut().on_key_down(key, None);
        world.events.extend(evs);
    } else if text == "a layout pass runs with DragOverlay present and measure frame resets" {
        let eng = world.engine_mut();
        eng.begin_layout_pass();
        eng.mark_overlay_present();
        eng.end_layout_pass();
        eng.begin_measure_frame();
    } else if text == "a layout pass runs without DragOverlay" {
        let eng = world.engine_mut();
        eng.begin_layout_pass();
        eng.end_layout_pass();
    } else if text.starts_with("the registry context ") && text.contains(" starts a drag at ") {
        let pt_str = text.rsplit(" at ").next().unwrap();
        let reg = world.registry.as_ref().expect("registry");
        let eng = reg.get(quoted[0]).expect("context exists");
        let _ = eng
            .lock()
            .expect("engine lock")
            .on_pointer_down(parse_point(pt_str), 0);
        world.drain_lifecycle_commands();
    } else if text.starts_with("the host sends plugin event ") {
        let ev = SystemEvent::Plugin(PluginEvent::new(quoted[0], quoted[1], quoted[2]));
        world
            .lifecycle
            .as_mut()
            .expect("lifecycle")
            .dispatch_event(&ev);
        world.drain_lifecycle_commands();
    } else if text == "the AppLifecycle shuts down" {
        world.lifecycle.as_mut().expect("lifecycle").shutdown();
    } else if text.starts_with("the emitted event sequence should be exactly ") {
        let expected: Vec<&str> = text
            .strip_prefix("the emitted event sequence should be exactly ")
            .unwrap()
            .split(',')
            .map(str::trim)
            .collect();
        let actual: Vec<&str> = world
            .events
            .iter()
            .map(|e| match e {
                DndEvent::Start(_) => "Start",
                DndEvent::Move(_) => "Move",
                DndEvent::Over(_) => "Over",
                DndEvent::End(_) => "End",
                DndEvent::Cancel(_) => "Cancel",
            })
            .collect();
        assert_eq!(actual, expected, "emitted event sequence mismatch");
    } else if text.starts_with("the emitted event count should be ") {
        let count: usize = text
            .strip_prefix("the emitted event count should be ")
            .unwrap()
            .parse()
            .expect("count");
        assert_eq!(
            world.events.len(),
            count,
            "unexpected events: {:?}",
            world.events
        );
    } else if text.starts_with("the last DragEnd event should have active ")
        && text.contains(" and no over target")
    {
        let end = world.last_end();
        assert_eq!(end.active_id, quoted[0]);
        assert_eq!(end.over_id, None);
    } else if text.starts_with("the last DragEnd event should have active ")
        && text.contains(" and over ")
    {
        let end = world.last_end();
        assert_eq!(end.active_id, quoted[0]);
        assert_eq!(end.over_id.as_deref(), Some(quoted[1]));
    } else if text.starts_with("the last DragEnd delta should be ") {
        let pt = parse_point(
            text.strip_prefix("the last DragEnd delta should be ")
                .unwrap(),
        );
        let end = world.last_end();
        assert_approx(end.delta.x, pt.x, "DragEnd delta.x");
        assert_approx(end.delta.y, pt.y, "DragEnd delta.y");
    } else if text.starts_with("the last DragEnd indices should be active ") {
        let after = text
            .strip_prefix("the last DragEnd indices should be active ")
            .unwrap();
        let (a_str, o_str) = after.split_once(" and over ").unwrap();
        let end = world.last_end();
        assert_eq!(end.active_index, Some(a_str.trim().parse().unwrap()));
        assert_eq!(end.over_index, Some(o_str.trim().parse().unwrap()));
    } else if text.starts_with("the last DragEnd containers should be active ") {
        let end = world.last_end();
        assert_eq!(end.active_data.container.as_deref(), Some(quoted[0]));
        assert_eq!(
            end.over_data.as_ref().and_then(|d| d.container.as_deref()),
            Some(quoted[1])
        );
    } else if text.starts_with("the last DragCancel event should have active ") {
        let cancel = world
            .events
            .iter()
            .rev()
            .find_map(|ev| match ev {
                DndEvent::Cancel(e) => Some(e),
                _ => None,
            })
            .expect("expected DragCancel event");
        assert_eq!(cancel.active_id, quoted[0]);
        assert_eq!(cancel.reason, parse_cancel_reason(quoted[1]));
    } else if text == "no drag should be active" {
        assert!(
            world.engine_ref().active().is_none(),
            "expected no active drag, found {:?}",
            world.engine_ref().active()
        );
    } else if text == "the second context should have no active drag" {
        assert!(
            world
                .second_engine
                .as_ref()
                .expect("second context")
                .active()
                .is_none()
        );
    } else if text.starts_with("the active draggable should be ") {
        assert_eq!(world.engine_ref().active_id(), Some(quoted[0]));
    } else if text.starts_with("the over target should be ") {
        assert_eq!(world.engine_ref().over_id(), Some(quoted[0]));
    } else if text == "there should be no over target" {
        assert_eq!(world.engine_ref().over_id(), None);
    } else if text.starts_with("the active transform delta should be ") {
        let expected = parse_point(
            text.strip_prefix("the active transform delta should be ")
                .unwrap(),
        );
        let active = world.engine_ref().active().expect("active drag");
        assert_approx(active.transform.x, expected.x, "transform.x");
        assert_approx(active.transform.y, expected.y, "transform.y");
    } else if text.starts_with("item_transform for ") && text.contains(" should be ") {
        let expected = parse_point(text.rsplit(" should be ").next().unwrap());
        let actual = world.engine_ref().item_transform(quoted[0]);
        assert_approx(actual.x, expected.x, "item_transform.x");
        assert_approx(actual.y, expected.y, "item_transform.y");
    } else if text.starts_with("overlay_position should be ") {
        let expected = parse_point(text.strip_prefix("overlay_position should be ").unwrap());
        let actual = world
            .engine_ref()
            .overlay_position()
            .expect("overlay_position");
        assert_approx(actual.x, expected.x, "overlay_position.x");
        assert_approx(actual.y, expected.y, "overlay_position.y");
    } else if text.starts_with("sortable item ") && text.contains(" should have displacement ") {
        let expected = parse_point(text.rsplit(" displacement ").next().unwrap());
        let actual = world.engine_ref().sortable_displacement(quoted[0]);
        assert_approx(actual.x, expected.x, "displacement.x");
        assert_approx(actual.y, expected.y, "displacement.y");
    } else if text.starts_with("applying array_move to ") {
        let end = world.last_end();
        let items = world.containers.get(quoted[0]).expect("container items");
        let reordered = array_moved(
            items,
            end.active_index.expect("active_index"),
            end.over_index.expect("over_index"),
        );
        assert_eq!(reordered.join(","), quoted[1]);
    } else if text.starts_with("array_move boundary checks on ") {
        let base: Vec<String> = quoted[0].split(',').map(str::to_string).collect();
        let mut same = base.clone();
        assert!(!array_move(&mut same, 1, 1));
        assert_eq!(same, base);

        let mut oob_from = base.clone();
        assert!(!array_move(&mut oob_from, 99, 0));
        assert_eq!(oob_from, base);

        let mut oob_to = base.clone();
        assert!(!array_move(&mut oob_to, 0, 99));
        assert_eq!(oob_to, base);

        let mut empty: Vec<String> = Vec::new();
        assert!(!array_move(&mut empty, 0, 0));
    } else if text.starts_with("the auto-scroll velocity should be ") {
        let expected = parse_point(
            text.strip_prefix("the auto-scroll velocity should be ")
                .unwrap(),
        );
        let vel = world.engine_ref().auto_scroll_velocity();
        assert_approx(vel.x, expected.x, "auto_scroll.x");
        assert_approx(vel.y, expected.y, "auto_scroll.y");
    } else if text
        .starts_with("the AppLifecycle command channel should receive a typed drag_start for ")
    {
        let ev = world
            .received_commands
            .iter()
            .find_map(|cmd| match cmd {
                AppCommand::Plugin(p) if p.plugin == "dnd" && p.kind == "drag_start" => {
                    Some(serde_json::from_str::<DndEvent>(&p.payload).expect("valid DndEvent JSON"))
                }
                _ => None,
            })
            .expect("expected dnd/drag_start command");
        match ev {
            DndEvent::Start(s) => assert_eq!(s.active_id, quoted[0]),
            other => panic!("expected DndEvent::Start payload, got {other:?}"),
        }
    } else if text
        .starts_with("the AppLifecycle command channel should receive a typed drag_cancel for ")
    {
        let ev = world
            .received_commands
            .iter()
            .find_map(|cmd| match cmd {
                AppCommand::Plugin(p) if p.plugin == "dnd" && p.kind == "drag_cancel" => {
                    Some(serde_json::from_str::<DndEvent>(&p.payload).expect("valid DndEvent JSON"))
                }
                _ => None,
            })
            .expect("expected dnd/drag_cancel command");
        match ev {
            DndEvent::Cancel(c) => {
                assert_eq!(c.active_id, quoted[0]);
                assert_eq!(c.reason, parse_cancel_reason(quoted[1]));
            }
            other => panic!("expected DndEvent::Cancel payload, got {other:?}"),
        }
    } else if text.starts_with("the AppLifecycle query_state_result should report context ") {
        let snapshots = world
            .received_commands
            .iter()
            .find_map(|cmd| match cmd {
                AppCommand::Plugin(p) if p.plugin == "dnd" && p.kind == "query_state_result" => {
                    Some(
                        serde_json::from_str::<Vec<DndSnapshot>>(&p.payload)
                            .expect("valid Vec<DndSnapshot> JSON"),
                    )
                }
                _ => None,
            })
            .expect("expected dnd/query_state_result command");
        let snap = snapshots
            .iter()
            .find(|s| s.context_id == quoted[0])
            .expect("context snapshot present");
        assert_eq!(snap.active_id.as_deref(), Some(quoted[1]));
        assert_eq!(snap.draggable_count, 1);
    } else if text.starts_with("cancelling missing registry context ") {
        let reg = world.registry.as_ref().expect("registry");
        let err = reg
            .cancel(Some(quoted[0]), DragCancelReason::Programmatic)
            .expect_err("expected ContextNotFound");
        assert!(matches!(
            err,
            DndError::ContextNotFound { context_id } if context_id == quoted[0]
        ));
    } else if text.starts_with("the registry context ")
        && text.ends_with(" should have no active drag")
    {
        let reg = world.registry.as_ref().expect("registry");
        let eng = reg.get(quoted[0]).expect("context");
        assert!(eng.lock().expect("engine lock").active().is_none());
    } else if text.starts_with("the DndPlugin registry should have ") && text.ends_with(" contexts")
    {
        let count: usize = text
            .strip_prefix("the DndPlugin registry should have ")
            .unwrap()
            .strip_suffix(" contexts")
            .unwrap()
            .trim()
            .parse()
            .expect("count");
        let reg = world.registry.as_ref().expect("registry");
        assert_eq!(reg.snapshots().len(), count);
    } else {
        panic!("Unmatched BDD step on line {}: {:?}", step.line, step.text);
    }
}

#[test]
fn bdd_drag_lifecycle_and_sensors() {
    let feature = parse_feature(include_str!("features/drag_lifecycle_and_sensors.feature"));
    let executed = run_feature::<BddWorld>(&feature, execute_step);
    assert_eq!(executed, feature.scenarios.len());
    assert!(executed > 0);
}

#[test]
fn bdd_collision_and_modifiers() {
    let feature = parse_feature(include_str!("features/collision_and_modifiers.feature"));
    let executed = run_feature::<BddWorld>(&feature, execute_step);
    assert_eq!(executed, feature.scenarios.len());
    assert!(executed > 0);
}

#[test]
fn bdd_sortable_and_plugin_integration() {
    let feature = parse_feature(include_str!(
        "features/sortable_and_plugin_integration.feature"
    ));
    let executed = run_feature::<BddWorld>(&feature, execute_step);
    assert_eq!(executed, feature.scenarios.len());
    assert!(executed > 0);
}
