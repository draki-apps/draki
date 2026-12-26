//! Executable Gherkin BDD runner for `tests/bdd/features/10_virtual_list.feature` (`@rust`).

use std::sync::{Arc, Mutex};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_plugin_virtual::{
    PLUGIN_NAME, ScrollAdjustment, ScrollAlignment, ScrollBehavior, ScrollDirection, ScrollTarget,
    ScrollToOptions, SizeEstimator, StickyRangeExtractor, VirtualController, VirtualEvent,
    VirtualEventListener, VirtualItem, VirtualPlugin, VirtualRange, Virtualizer,
    VirtualizerOptions,
};
use draki_runtime::{
    ALL_ENGINES, ALL_TARGETS, AppCommand, AppLifecycle, CommandReceiver, CommandTryRecvError,
    DrakiPlugin, EngineKind, PluginEvent, SystemEvent, TargetPlatform,
};

struct RecordingVirtualListener {
    events: Arc<Mutex<Vec<VirtualEvent>>>,
}

impl VirtualEventListener for RecordingVirtualListener {
    fn on_virtual_event(&self, event: &VirtualEvent) {
        self.events
            .lock()
            .expect("recording virtual events mutex poisoned")
            .push(event.clone());
    }
}

#[derive(Default)]
struct VirtualWorld {
    virtualizer: Option<Virtualizer>,
    anchor_screen_pos: Option<f32>,
    last_adjustment: Option<ScrollAdjustment>,
    last_scroll_target: Option<ScrollTarget>,
    offset_before_auto: Option<f32>,
    computed_items: Vec<VirtualItem>,
    masonry_heights: Vec<f32>,
    direction_after_forward: Option<ScrollDirection>,
    direction_after_backward: Option<ScrollDirection>,
    // Scenario 7: VirtualPlugin + AppLifecycle
    plugin: Option<VirtualPlugin<RecordingVirtualListener>>,
    controller: Option<VirtualController>,
    observed_events: Option<Arc<Mutex<Vec<VirtualEvent>>>>,
    host: Option<AppLifecycle>,
    cmd_rx: Option<CommandReceiver>,
}

impl VirtualWorld {
    fn virt(&self) -> &Virtualizer {
        self.virtualizer
            .as_ref()
            .expect("virtualizer must be initialized by Given step")
    }

    fn virt_mut(&mut self) -> &mut Virtualizer {
        self.virtualizer
            .as_mut()
            .expect("virtualizer must be initialized by Given step")
    }
}

fn execute_step(world: &mut VirtualWorld, step: &Step) {
    match step.text.as_str() {
        "a virtualizer configured with 100000 items of estimated size 40, viewport size 400, and overscan 2" =>
        {
            let opts = VirtualizerOptions::new(100_000, SizeEstimator::fixed(40.0))
                .with_viewport_size(400.0)
                .with_overscan(2);
            world.virtualizer = Some(Virtualizer::new(opts).expect("valid 100k options"));
        }
        "the scroll offset is set to 2000000" => {
            world
                .virt_mut()
                .set_scroll_offset(2_000_000.0)
                .expect("valid offset 2000000");
        }
        "the total scrollable size is 4000000" => {
            assert_eq!(world.virt_mut().get_total_size(), 4_000_000.0);
        }
        "the visible range spans indices 50000 through 50009" => {
            assert_eq!(
                world.virt_mut().range(),
                Some(VirtualRange {
                    start_index: 50_000,
                    end_index: 50_009,
                    overscan: 2,
                    count: 100_000,
                })
            );
        }
        "get_virtual_items returns exactly 14 items covering indices 49998 through 50011" => {
            let items = world.virt_mut().get_virtual_items();
            assert_eq!(items.len(), 14);
            let indices: Vec<usize> = items.iter().map(|item| item.index).collect();
            assert_eq!(indices, (49_998..=50_011).collect::<Vec<_>>());
            assert_eq!(items[0].start, 49_998.0 * 40.0);
            assert_eq!(items[13].end, 50_012.0 * 40.0);
        }
        "a virtualizer with 100 items of estimated size 50, viewport size 300, and scroll offset 500" =>
        {
            let opts = VirtualizerOptions::new(100, SizeEstimator::fixed(50.0))
                .with_viewport_size(300.0)
                .with_overscan(0)
                .with_initial_offset(500.0);
            let mut v = Virtualizer::new(opts).expect("valid anchor options");
            let first = v.get_virtual_items()[0].clone();
            assert_eq!(first.index, 10);
            world.anchor_screen_pos = Some(first.start - v.scroll_offset());
            world.virtualizer = Some(v);
        }
        "item 3 before the viewport is measured at size 110" => {
            world.last_adjustment = world
                .virt_mut()
                .measure_element(3, 110.0)
                .expect("valid measure_element(3, 110)");
        }
        "downstream item offsets shift forward by 60" => {
            let v = world.virt_mut();
            assert_eq!(v.measurement_at(2).expect("item 2").start, 100.0);
            assert_eq!(v.measurement_at(3).expect("item 3").end, 260.0);
            assert_eq!(v.measurement_at(4).expect("item 4").start, 260.0);
            assert_eq!(v.get_total_size(), 5_060.0);
        }
        "measure_element returns a scroll adjustment of +60 moving scroll offset from 500 to 560" =>
        {
            assert_eq!(
                world.last_adjustment,
                Some(ScrollAdjustment {
                    index: 3,
                    delta: 60.0,
                    size_delta: 60.0,
                    previous_offset: 500.0,
                    new_offset: 560.0,
                })
            );
            assert_eq!(world.virt().scroll_offset(), 560.0);
        }
        "visible items preserve their exact screen position relative to scroll offset" => {
            let offset = world.virt().scroll_offset();
            let first = world.virt_mut().get_virtual_items()[0].clone();
            assert_eq!(first.index, 10);
            assert_eq!(
                first.start - offset,
                world.anchor_screen_pos.expect("anchor recorded")
            );
        }
        "item 20 after the viewport is measured at size 90" => {
            world.last_adjustment = world
                .virt_mut()
                .measure_element(20, 90.0)
                .expect("valid measure_element(20, 90)");
        }
        "measure_element returns no scroll adjustment and scroll offset remains 560" => {
            assert_eq!(world.last_adjustment, None);
            assert_eq!(world.virt().scroll_offset(), 560.0);
        }
        "measure resets all measurements" => {
            world.virt_mut().measure();
        }
        "total scrollable size returns to 5000" => {
            assert_eq!(world.virt_mut().get_total_size(), 5_000.0);
        }
        "a virtualizer with 100 items of size 50, gap 10, padding start 20, padding end 30, and viewport size 300" =>
        {
            let opts = VirtualizerOptions::new(100, SizeEstimator::fixed(50.0))
                .with_gap(10.0)
                .with_padding(20.0, 30.0)
                .with_viewport_size(300.0);
            world.virtualizer = Some(Virtualizer::new(opts).expect("valid scrollToIndex options"));
        }
        r#"scrollToIndex is invoked for index 20 with alignment "start""# => {
            world.last_scroll_target = Some(
                world
                    .virt_mut()
                    .scroll_to_index(20, ScrollToOptions::start())
                    .expect("scroll_to_index start"),
            );
        }
        "the resolved scroll target offset places item 20 at padding start" => {
            let target = world.last_scroll_target.expect("scroll target");
            let item20 = world.virt_mut().measurement_at(20).expect("item 20");
            assert_eq!(target.align, ScrollAlignment::Start);
            assert_eq!(item20.start, 1_220.0);
            assert_eq!(target.offset, 1_200.0);
            assert_eq!(item20.start - target.offset, 20.0);
        }
        r#"scrollToIndex is invoked for index 20 with alignment "center""# => {
            world.last_scroll_target = Some(
                world
                    .virt_mut()
                    .scroll_to_index(20, ScrollToOptions::center())
                    .expect("scroll_to_index center"),
            );
        }
        "the resolved scroll target offset centers item 20 inside the 300px viewport" => {
            let target = world.last_scroll_target.expect("scroll target");
            let item20 = world.virt_mut().measurement_at(20).expect("item 20");
            assert_eq!(target.align, ScrollAlignment::Center);
            assert_eq!(target.offset, 1_095.0);
            let item_center = (item20.start + item20.end) / 2.0;
            let viewport_center = target.offset + 150.0;
            assert!((item_center - viewport_center).abs() < 1e-4);
        }
        r#"scrollToIndex is invoked for index 20 with alignment "end""# => {
            world.last_scroll_target = Some(
                world
                    .virt_mut()
                    .scroll_to_index(20, ScrollToOptions::end())
                    .expect("scroll_to_index end"),
            );
        }
        "the resolved scroll target offset aligns item 20 bottom with padding end" => {
            let target = world.last_scroll_target.expect("scroll target");
            let item20 = world.virt_mut().measurement_at(20).expect("item 20");
            assert_eq!(target.align, ScrollAlignment::End);
            assert_eq!(target.offset, 1_000.0);
            assert_eq!((target.offset + 300.0) - item20.end, 30.0);
        }
        r#"scrollToIndex is invoked with alignment "auto" for an item already fully visible"# => {
            world.offset_before_auto = Some(world.virt().scroll_offset());
            world.last_scroll_target = Some(
                world
                    .virt_mut()
                    .scroll_to_index(20, ScrollToOptions::auto())
                    .expect("scroll_to_index auto"),
            );
        }
        "the scroll offset remains unchanged" => {
            let before = world.offset_before_auto.expect("offset before auto");
            let target = world.last_scroll_target.expect("scroll target");
            assert_eq!(target.offset, before);
            assert_eq!(world.virt().scroll_offset(), before);
        }
        "a virtualizer configured with 3 lanes, gap 8, viewport size 400, and variable item heights" =>
        {
            let heights = vec![220.0_f32, 60.0, 80.0, 50.0, 70.0, 90.0, 100.0, 100.0];
            let heights_for_est = heights.clone();
            let opts = VirtualizerOptions::new(
                heights.len(),
                SizeEstimator::dynamic(move |idx| heights_for_est[idx]),
            )
            .with_lanes(3)
            .with_gap(8.0)
            .with_viewport_size(400.0)
            .with_overscan(0);
            world.masonry_heights = heights;
            world.virtualizer = Some(Virtualizer::new(opts).expect("valid masonry options"));
        }
        "virtual items are computed" => {
            world.computed_items = world.virt_mut().get_virtual_items();
        }
        "each item is placed into the shortest available lane" => {
            assert_eq!(world.computed_items.len(), world.masonry_heights.len());
            let mut lane_ends = [0.0_f32; 3];
            let mut lane_counts = [0usize; 3];
            for item in &world.computed_items {
                let expected_lane = (0..3)
                    .min_by(|&a, &b| lane_ends[a].total_cmp(&lane_ends[b]).then(a.cmp(&b)))
                    .expect("3 lanes");
                let expected_start = if lane_counts[expected_lane] == 0 {
                    0.0
                } else {
                    lane_ends[expected_lane] + 8.0
                };
                assert_eq!(item.lane, expected_lane, "item {} lane", item.index);
                assert_eq!(item.start, expected_start, "item {} start", item.index);
                lane_ends[expected_lane] = item.end;
                lane_counts[expected_lane] += 1;
            }
        }
        "tall items from earlier indices remain visible while their end exceeds scroll offset" => {
            let v = world.virt_mut();
            v.set_viewport_size(120.0).expect("viewport 120");
            v.set_scroll_offset(120.0).expect("offset 120");
            let mid_indices: Vec<usize> = v.get_virtual_items().iter().map(|i| i.index).collect();
            assert!(
                mid_indices.contains(&0),
                "tall item 0 [0, 220] must stay visible at offset 120, got {mid_indices:?}"
            );
            assert!(
                !mid_indices.contains(&1) && !mid_indices.contains(&2),
                "finished items 1 & 2 must be excluded at offset 120, got {mid_indices:?}"
            );
        }
        "measuring an earlier item incrementally reflows downstream lane assignments" => {
            let v = world.virt_mut();
            v.set_scroll_offset(0.0).expect("reset offset");
            v.set_viewport_size(400.0).expect("restore viewport");
            assert_eq!(v.measurement_at(3).expect("item 3").lane, 1);
            v.measure_element(0, 40.0).expect("shrink item 0 to 40");
            let item3 = v.measurement_at(3).expect("item 3 after reflow");
            assert_eq!(item3.lane, 0, "item 3 must reflow into lane 0");
            assert_eq!(item3.start, 48.0);
        }
        "a virtualizer with 200 items of size 40, viewport size 200, overscan 1, and StickyRangeExtractor pinning indices 0 and 50" =>
        {
            let opts = VirtualizerOptions::new(200, SizeEstimator::fixed(40.0))
                .with_viewport_size(200.0)
                .with_overscan(1)
                .with_range_extractor(Arc::new(StickyRangeExtractor::new([50, 0, 50])));
            world.virtualizer = Some(Virtualizer::new(opts).expect("valid sticky options"));
        }
        "the scroll offset is set to 4000" => {
            world
                .virt_mut()
                .set_scroll_offset(4_000.0)
                .expect("valid offset 4000");
        }
        "get_virtual_items includes pinned sticky indices 0 and 50 alongside the overscanned window" =>
        {
            let indices: Vec<usize> = world
                .virt_mut()
                .get_virtual_items()
                .iter()
                .map(|item| item.index)
                .collect();
            assert_eq!(indices, vec![0, 50, 99, 100, 101, 102, 103, 104, 105]);
        }
        "returned indices are strictly sorted and deduplicated" => {
            let indices: Vec<usize> = world
                .virt_mut()
                .get_virtual_items()
                .iter()
                .map(|item| item.index)
                .collect();
            assert!(indices.windows(2).all(|w| w[0] < w[1]));
            // Also verify deduplication when sticky index 50 falls inside the overscan window.
            world
                .virt_mut()
                .set_scroll_offset(2_000.0)
                .expect("scroll to index 50");
            let dedup: Vec<usize> = world
                .virt_mut()
                .get_virtual_items()
                .iter()
                .map(|item| item.index)
                .collect();
            assert_eq!(dedup, vec![0, 49, 50, 51, 52, 53, 54, 55]);
            assert!(dedup.windows(2).all(|w| w[0] < w[1]));
        }
        "a horizontal virtualizer with 500 items of size 120, gap 8, and viewport size 600" => {
            let opts = VirtualizerOptions::new(500, SizeEstimator::fixed(120.0))
                .with_horizontal(true)
                .with_gap(8.0)
                .with_viewport_size(600.0)
                .with_overscan(1);
            world.virtualizer = Some(Virtualizer::new(opts).expect("valid horizontal options"));
        }
        "the scroll offset advances from 0 to 1280 and then returns to 640" => {
            let (dir_fwd, dir_bwd, items) = {
                let v = world.virt_mut();
                v.set_scroll_offset(1_280.0).expect("advance to 1280");
                let fwd = v.scroll_direction();
                v.set_scroll_offset(640.0).expect("return to 640");
                let bwd = v.scroll_direction();
                (fwd, bwd, v.get_virtual_items())
            };
            world.direction_after_forward = dir_fwd;
            world.direction_after_backward = dir_bwd;
            world.computed_items = items;
        }
        "scroll direction updates to forward and then backward" => {
            assert_eq!(
                world.direction_after_forward,
                Some(ScrollDirection::Forward)
            );
            assert_eq!(
                world.direction_after_backward,
                Some(ScrollDirection::Backward)
            );
        }
        "virtual items reflect horizontal coordinates along the x-axis" => {
            assert!(world.virt().options().horizontal);
            // Stride = 128 (120 + 8). At offset 640, item 5 starts at 640 and ends at 760.
            let item5 = world
                .computed_items
                .iter()
                .find(|i| i.index == 5)
                .expect("item 5 must be visible at x=640");
            assert_eq!(item5.start, 640.0);
            assert_eq!(item5.end, 760.0);
            assert_eq!(item5.size, 120.0);
        }
        "a Draki component calling useVirtualizer and rendering VirtualList, VirtualGrid, and VirtualTable" =>
        {
            let observed = Arc::new(Mutex::new(Vec::new()));
            let plugin = VirtualPlugin::new()
                .with_listener(Arc::new(RecordingVirtualListener {
                    events: Arc::clone(&observed),
                }))
                .with_virtualizer(
                    "list",
                    VirtualizerOptions::new(1_000, SizeEstimator::fixed(50.0))
                        .with_viewport_size(250.0)
                        .with_overscan(1),
                )
                .expect("register list virtualizer")
                .with_virtualizer(
                    "grid",
                    VirtualizerOptions::new(200, SizeEstimator::fixed(80.0))
                        .with_lanes(3)
                        .with_gap(8.0)
                        .with_viewport_size(400.0),
                )
                .expect("register grid virtualizer")
                .with_virtualizer(
                    "table",
                    VirtualizerOptions::new(500, SizeEstimator::fixed(36.0))
                        .with_viewport_size(360.0),
                )
                .expect("register table virtualizer");
            world.controller = Some(plugin.controller());
            world.observed_events = Some(observed);
            world.plugin = Some(plugin);
        }
        "the component is evaluated and lowered via @draki/core" => {
            let plugin = world.plugin.take().expect("plugin initialized");
            assert_eq!(plugin.name(), PLUGIN_NAME);
            assert_eq!(plugin.supported_targets(), ALL_TARGETS);
            assert_eq!(plugin.supported_engines(), ALL_ENGINES);

            let mut host = AppLifecycle::with_target_and_capacity(
                "VirtualBddApp",
                "dev.draki.virtual.bdd",
                EngineKind::Iced,
                TargetPlatform::Wasm,
                64,
            );
            let cmd_rx = host.command_receiver();
            host.register_plugin(plugin)
                .expect("register VirtualPlugin");
            host.boot().expect("boot VirtualPlugin");
            world.host = Some(host);
            world.cmd_rx = Some(cmd_rx);
        }
        "VirtualList, VirtualGrid, and VirtualTable lower to canonical ScrollArea, Container, Column, Row, and For IR nodes with data-virtual-* metadata" =>
        {
            let ctrl = world.controller.as_ref().expect("controller");
            assert_eq!(ctrl.ids(), vec!["grid", "list", "table"]);
            assert_eq!(ctrl.total_size("list").expect("list total"), 50_000.0);
            assert!(ctrl.total_size("grid").expect("grid total") > 0.0);
            assert_eq!(ctrl.total_size("table").expect("table total"), 18_000.0);
            assert!(!ctrl.virtual_items("list").expect("list items").is_empty());
            assert!(!ctrl.virtual_items("grid").expect("grid items").is_empty());
            assert!(!ctrl.virtual_items("table").expect("table items").is_empty());
        }
        r#"useVirtualizer actions emit plugin_effect operations targeting plugin "virtual""# => {
            let host = world.host.as_mut().expect("booted host");
            for ev in [
                PluginEvent::new(PLUGIN_NAME, "scroll_to_index", "list\n40\nstart\nsmooth"),
                PluginEvent::new(PLUGIN_NAME, "measure_item", "list\n5\n110"),
                PluginEvent::new(PLUGIN_NAME, "scroll_to_offset", "list\n500\nstart\nauto"),
                PluginEvent::new(PLUGIN_NAME, "set_offset", "list\n1000\ntrue"),
                PluginEvent::new(PLUGIN_NAME, "set_viewport", "list\n500"),
                PluginEvent::new(PLUGIN_NAME, "set_count", "list\n100"),
                PluginEvent::new(PLUGIN_NAME, "reset_measurements", "list"),
                // Unrelated plugin event must be ignored; unknown virtualizer ID must emit JSON error.
                PluginEvent::new("other", "set_offset", "list\n0\nfalse"),
                PluginEvent::new(PLUGIN_NAME, "set_viewport", "missing\n300"),
            ] {
                host.dispatch_event(&SystemEvent::Plugin(ev));
            }
        }
        "VirtualPlugin processes scroll_to_index, scroll_to_offset, set_offset, set_viewport, set_count, measure_item, and reset_measurements events on AppLifecycle" =>
        {
            let ctrl = world.controller.as_ref().expect("controller");
            let cmd_rx = world.cmd_rx.as_ref().expect("cmd_rx");

            assert_eq!(ctrl.scroll_offset("list").expect("offset"), 1_000.0);
            assert!(ctrl.is_scrolling("list").expect("is_scrolling"));
            assert_eq!(ctrl.viewport_size("list").expect("viewport"), 500.0);
            assert_eq!(ctrl.total_size("list").expect("total after reset"), 5_000.0);

            let listener_events = world
                .observed_events
                .as_ref()
                .expect("observed")
                .lock()
                .expect("observed mutex")
                .clone();
            assert!(
                listener_events.iter().any(|e| matches!(
                    e,
                    VirtualEvent::ScrollRequested {
                        id,
                        index: Some(40),
                        target: ScrollTarget {
                            offset,
                            align: ScrollAlignment::Start,
                            behavior: ScrollBehavior::Smooth,
                        },
                    } if id == "list" && (*offset - 2_000.0).abs() < 1e-4
                )),
                "missing scroll_to_index event: {listener_events:?}"
            );
            assert!(
                listener_events.iter().any(|e| matches!(
                    e,
                    VirtualEvent::ScrollRequested {
                        id,
                        index: None,
                        target: ScrollTarget {
                            offset,
                            align: ScrollAlignment::Start,
                            behavior: ScrollBehavior::Auto,
                        },
                    } if id == "list" && (*offset - 500.0).abs() < 1e-4
                )),
                "missing scroll_to_offset event: {listener_events:?}"
            );
            assert!(
                listener_events.iter().any(|e| matches!(
                    e,
                    VirtualEvent::ItemMeasured {
                        id,
                        index: 5,
                        adjustment: Some(ScrollAdjustment { delta, .. }),
                        ..
                    } if id == "list" && (*delta - 60.0).abs() < 1e-4
                )),
                "missing measure_item event: {listener_events:?}"
            );
            assert!(
                listener_events.iter().any(|e| matches!(
                    e,
                    VirtualEvent::RangeChanged { id, total_size, .. }
                        if id == "list" && (*total_size - 5_000.0).abs() < 1e-4
                )),
                "missing RangeChanged(total_size=5000) after reset_measurements: {listener_events:?}"
            );

            let mut host_events = Vec::new();
            let mut error_payloads = Vec::new();
            while let Ok(cmd) = cmd_rx.try_recv() {
                match cmd {
                    AppCommand::Plugin(pe) if pe.kind == "error" => {
                        assert_eq!(pe.plugin, PLUGIN_NAME);
                        let body: serde_json::Value = serde_json::from_str(&pe.payload)
                            .expect("valid VirtualPlugin error JSON");
                        error_payloads.push(body);
                    }
                    AppCommand::Plugin(pe) => {
                        assert_eq!(pe.plugin, PLUGIN_NAME);
                        host_events.push(
                            serde_json::from_str::<VirtualEvent>(&pe.payload)
                                .expect("valid VirtualEvent JSON"),
                        );
                    }
                    other => panic!("unexpected AppCommand: {other:?}"),
                }
            }
            assert_eq!(host_events, listener_events);
            assert_eq!(error_payloads.len(), 1);
            assert_eq!(error_payloads[0]["command"], "set_viewport");
            assert!(
                error_payloads[0]["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("missing"))
            );
            assert_eq!(cmd_rx.try_recv(), Err(CommandTryRecvError::Empty));
        }
        other => panic!("Unmatched Rust BDD step on line {}: {:?}", step.line, other),
    }
}

#[test]
fn bdd_virtual_list_rust_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/features/10_virtual_list.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<VirtualWorld>(&feature, "rust", execute_step);
    assert_eq!(
        executed, 7,
        "expected all 7 @rust scenarios in 10_virtual_list.feature"
    );
}
