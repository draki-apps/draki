//! Executable Gherkin BDD runner for `packages/dnd/test/features/web_engine_codegen.feature` (`@rust`).

use std::sync::Arc;

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_plugin_dnd::{
    DndConfig, DndEvent, DndPlugin, DndRegistry, DraggableNode, DroppableNode, Point,
    PointerSensorConfig, Rect, SensorConfig,
};
use draki_runtime::{
    AppCommand, AppLifecycle, CommandReceiver, DrakiPlugin, EngineKind, GUI_ENGINES,
    TargetPlatform,
};

#[cfg(feature = "web")]
use std::cell::RefCell;
#[cfg(feature = "web")]
use std::rc::Rc;

#[cfg(feature = "web")]
use draki_plugin_dnd::web::{
    DndContext as WebDndContext, DragHandle as WebDragHandle, DragOverlay as WebDragOverlay,
    Draggable as WebDraggable, Droppable as WebDroppable, SortableContext as WebSortableContext,
    SortableItem as WebSortableItem, WebDndSession, map_web_key,
};
#[cfg(feature = "web")]
use draki_plugin_dnd::{
    AutoScrollConfig, BuiltinCollision, BuiltinModifier, BuiltinSortingStrategy, DragCancelReason,
    DragData, KeyboardKey, KeyboardSensorConfig,
};
#[cfg(feature = "web")]
use draki_web_core::{WebKeyEvent, WebNode, WebPointerEvent, column, render_tree, text};

#[cfg(feature = "web")]
#[derive(Debug, Clone, PartialEq)]
enum WebTestMsg {
    Start(String),
    Move(f32, f32),
    End(Option<String>),
    Cancel(DragCancelReason),
    Drop(Option<String>),
}

#[derive(Default)]
struct WebDndWorld {
    plugin_supports_web: bool,
    plugin_supports_iced: bool,
    plugin_supports_gpui: bool,
    plugin_supports_tui: bool,
    plugin_engines: Option<&'static [EngineKind]>,
    host: Option<AppLifecycle>,
    cmd_rx: Option<CommandReceiver>,
    registry: Option<Arc<DndRegistry>>,
    #[cfg(feature = "web")]
    session: Option<Rc<RefCell<WebDndSession>>>,
    #[cfg(feature = "web")]
    session_node: Option<WebNode<WebTestMsg>>,
    #[cfg(feature = "web")]
    rendered_msgs: Vec<WebTestMsg>,
    #[cfg(feature = "web")]
    cancel_msg: Option<WebTestMsg>,
}

fn execute_plugin_step(world: &mut WebDndWorld, step: &Step) -> bool {
    match step.text.as_str() {
        "a DndPlugin registered on an AppLifecycle targeting EngineKind::Web and TargetPlatform::Wasm" =>
        {
            let plugin = DndPlugin::new();
            let meta = plugin.metadata();
            world.plugin_engines = Some(plugin.supported_engines());
            world.plugin_supports_web = meta.supports_engine(EngineKind::Web);
            world.plugin_supports_iced = meta.supports_engine(EngineKind::Iced);
            world.plugin_supports_gpui = meta.supports_engine(EngineKind::Gpui);
            world.plugin_supports_tui = meta.supports_engine(EngineKind::Tui);
            let registry = plugin.registry();

            let mut host = AppLifecycle::with_target_and_capacity(
                "WebDndBdd",
                "dev.draki.dnd.web.bdd",
                EngineKind::Web,
                TargetPlatform::Wasm,
                32,
            );
            let cmd_rx = host.command_receiver();
            host.register_plugin(plugin)
                .expect("DndPlugin must register on EngineKind::Web + TargetPlatform::Wasm");
            world.host = Some(host);
            world.cmd_rx = Some(cmd_rx);
            world.registry = Some(registry);
            true
        }
        "the Web AppLifecycle boots and creates a DnD context in DndRegistry" => {
            world
                .host
                .as_mut()
                .expect("host")
                .boot()
                .expect("Web AppLifecycle must boot cleanly");
            let reg = world.registry.as_ref().expect("registry");
            let ctx = reg.get_or_create(
                DndConfig::new("web-board")
                    .with_sensors(vec![SensorConfig::Pointer(PointerSensorConfig::immediate())]),
            );
            let mut eng = ctx.lock().expect("dnd engine mutex");
            eng.register_draggable(DraggableNode::new(
                "card-1",
                Rect::new(0.0, 0.0, 100.0, 40.0),
            ));
            eng.register_droppable(DroppableNode::new(
                "zone-done",
                Rect::new(200.0, 0.0, 120.0, 120.0),
            ));
            true
        }
        "DndPlugin supports EngineKind::Web, EngineKind::Iced, and EngineKind::Gpui but excludes EngineKind::Tui" =>
        {
            assert_eq!(world.plugin_engines, Some(GUI_ENGINES));
            assert!(world.plugin_supports_web);
            assert!(world.plugin_supports_iced);
            assert!(world.plugin_supports_gpui);
            assert!(!world.plugin_supports_tui);
            true
        }
        "the registry context executes a pointer drag and broadcasts drag_start and drag_end on the Web host bus" =>
        {
            let reg = world.registry.as_ref().expect("registry");
            let ctx = reg.get("web-board").expect("web-board registered");
            let (start_events, end_events) = {
                let mut eng = ctx.lock().expect("dnd engine mutex");
                let start = eng.on_pointer_down(Point::new(20.0, 20.0), 0);
                let _ = eng.on_pointer_move(Point::new(230.0, 30.0), 16);
                let end = eng.on_pointer_up(Point::new(230.0, 30.0));
                (start, end)
            };
            assert!(
                start_events
                    .iter()
                    .any(|ev| matches!(ev, DndEvent::Start(s) if s.active_id == "card-1")),
                "expected Start(card-1), got {start_events:?}"
            );
            assert!(
                end_events.iter().any(|ev| matches!(
                    ev,
                    DndEvent::End(e) if e.active_id == "card-1" && e.over_id.as_deref() == Some("zone-done")
                )),
                "expected End(card-1 -> zone-done), got {end_events:?}"
            );
            let rx = world.cmd_rx.as_ref().expect("cmd_rx");
            let mut kinds = Vec::new();
            while let Ok(cmd) = rx.try_recv() {
                if let AppCommand::Plugin(pe) = cmd {
                    assert_eq!(pe.plugin, "dnd");
                    kinds.push(pe.kind);
                }
            }
            assert!(
                kinds.contains(&"drag_start".to_string()),
                "missing drag_start on Web host bus: {kinds:?}"
            );
            assert!(
                kinds.contains(&"drag_end".to_string()),
                "missing drag_end on Web host bus: {kinds:?}"
            );
            true
        }
        _ => false,
    }
}

#[cfg(feature = "web")]
fn execute_web_step(world: &mut WebDndWorld, step: &Step) {
    if execute_plugin_step(world, step) {
        return;
    }

    match step.text.as_str() {
        r#"a WebDndSession for context "kanban" with draggable "c1" and droppable "col-done""# => {
            let session = Rc::new(RefCell::new(WebDndSession::new(DndConfig::new("kanban"))));
            {
                let mut st = session.borrow_mut();
                st.engine_mut().register_draggable(DraggableNode::new(
                    "c1",
                    Rect::new(0.0, 0.0, 100.0, 40.0),
                ));
                st.engine_mut().register_droppable(DroppableNode::new(
                    "col-done",
                    Rect::new(200.0, 0.0, 120.0, 120.0),
                ));
            }
            world.session = Some(session);
        }
        "a rendered web DndContext with all seven web DnD widgets emitting semantic data-dnd-* and aria-* attributes" =>
        {
            let item_data = DragData::new()
                .with_group("card")
                .with_container("todo")
                .with_index(0);
            let showcase: WebNode<WebTestMsg> = WebDndContext::new(
                "board",
                column(vec![
                    WebSortableContext::new(
                        "todo",
                        vec!["card-1".into(), "card-2".into()],
                        column(vec![
                            WebSortableItem::with_options(
                                "card-1",
                                false,
                                true,
                                0.5,
                                item_data.clone(),
                                column(vec![
                                    WebDragHandle::new(text("::")).into_web_node(),
                                    text("First"),
                                ]),
                            )
                            .into_web_node(),
                        ]),
                    )
                    .strategy(BuiltinSortingStrategy::VerticalList)
                    .into_web_node(),
                    WebDraggable::new("free-card", text("Free"))
                        .data(item_data.clone())
                        .into_web_node(),
                    WebDroppable::new("done", text("Done"))
                        .accepts(vec!["card".into()])
                        .data(item_data)
                        .on_drop(|ev| WebTestMsg::Drop(ev.over_id))
                        .into_web_node(),
                    WebDragOverlay::new(text("Preview")).into_web_node(),
                ]),
            )
            .sensors(vec![
                SensorConfig::Pointer(PointerSensorConfig::with_distance(4.0)),
                SensorConfig::Keyboard(KeyboardSensorConfig::with_step(16.0)),
            ])
            .collision(BuiltinCollision::ClosestCorners)
            .modifiers(vec![BuiltinModifier::RestrictToVerticalAxis])
            .auto_scroll(AutoScrollConfig {
                enabled: true,
                threshold_px: 32.0,
                max_speed_px_per_sec: 400.0,
            })
            .into_web_node();

            let rendered = render_tree(&showcase, None);
            assert_eq!(rendered.find_by_attr("data-dnd-context", "board").len(), 1);
            assert_eq!(
                rendered
                    .find_by_attr("data-dnd-sortable-context", "todo")
                    .len(),
                1
            );
            assert_eq!(
                rendered
                    .find_by_attr("data-dnd-sortable-item", "card-1")
                    .len(),
                1
            );
            assert_eq!(rendered.find_by_attr("data-dnd-handle", "true").len(), 1);
            assert_eq!(
                rendered
                    .find_by_attr("data-dnd-draggable", "free-card")
                    .len(),
                1
            );
            assert_eq!(rendered.find_by_attr("data-dnd-droppable", "done").len(), 1);
            let overlay = rendered.find_by_attr("data-dnd-overlay", "true");
            assert_eq!(overlay.len(), 1);
            assert_eq!(
                overlay[0].attrs.get("aria-roledescription").map(String::as_str),
                Some("drag overlay")
            );

            let session = Rc::clone(world.session.as_ref().expect("session"));
            let session_node: WebNode<WebTestMsg> = WebDndContext::new("kanban", text("Cards"))
                .sensors(SensorConfig::Pointer(PointerSensorConfig::immediate()))
                .with_session(session)
                .on_drag_start(|ev| WebTestMsg::Start(ev.active_id))
                .on_drag_move(|ev| WebTestMsg::Move(ev.delta.x, ev.delta.y))
                .on_drag_end(|ev| WebTestMsg::End(ev.over_id))
                .on_drag_cancel(|ev| WebTestMsg::Cancel(ev.reason))
                .into_web_node();
            world.session_node = Some(session_node);
        }
        r#"primary pointer down, pointer move over "col-done", and pointer up are dispatched through the rendered handlers"# =>
        {
            let node = world.session_node.as_ref().expect("session_node");
            let rendered = render_tree(node, None);
            let ctx_id = rendered
                .find_by_attr("data-dnd-context", "kanban")
                .first()
                .expect("kanban context")
                .draki_id
                .clone();
            let handlers = rendered.handlers.get(&ctx_id).expect("WebHandlers");

            let down_msgs = (handlers
                .on_pointer_down_many
                .as_ref()
                .expect("on_pointer_down_many"))(
                WebPointerEvent {
                    x: 20.0,
                    y: 20.0,
                    button: 0,
                },
            );
            assert_eq!(down_msgs, vec![WebTestMsg::Start("c1".to_string())]);

            let move_msgs = (handlers
                .on_pointer_move_many
                .as_ref()
                .expect("on_pointer_move_many"))(
                WebPointerEvent {
                    x: 220.0,
                    y: 20.0,
                    button: 0,
                },
            );
            assert_eq!(move_msgs, vec![WebTestMsg::Move(200.0, 0.0)]);

            let up_msgs = (handlers
                .on_pointer_up_many
                .as_ref()
                .expect("on_pointer_up_many"))(
                WebPointerEvent {
                    x: 220.0,
                    y: 20.0,
                    button: 0,
                },
            );
            assert_eq!(
                up_msgs,
                vec![
                    WebTestMsg::Move(200.0, 0.0),
                    WebTestMsg::End(Some("col-done".to_string())),
                ]
            );

            world.rendered_msgs = [down_msgs, move_msgs, up_msgs].concat();
        }
        r#"the rendered handlers emit Start("c1"), Move(200, 0), final Move(200, 0), and End("col-done") and clear the active drag"# =>
        {
            assert_eq!(
                world.rendered_msgs,
                vec![
                    WebTestMsg::Start("c1".to_string()),
                    WebTestMsg::Move(200.0, 0.0),
                    WebTestMsg::Move(200.0, 0.0),
                    WebTestMsg::End(Some("col-done".to_string())),
                ]
            );
            let session = world.session.as_ref().expect("session");
            assert!(session.borrow().engine().active().is_none());
        }
        "a second drag starts and Escape is dispatched via WebKeyEvent" => {
            let node = world.session_node.as_ref().expect("session_node");
            let rendered = render_tree(node, None);
            let ctx_id = rendered
                .find_by_attr("data-dnd-context", "kanban")
                .first()
                .expect("kanban context")
                .draki_id
                .clone();
            let handlers = rendered.handlers.get(&ctx_id).expect("WebHandlers");

            let _ = (handlers
                .on_pointer_down_many
                .as_ref()
                .expect("on_pointer_down_many"))(WebPointerEvent {
                x: 20.0,
                y: 20.0,
                button: 0,
            });
            assert_eq!(
                world
                    .session
                    .as_ref()
                    .expect("session")
                    .borrow()
                    .engine()
                    .active_id(),
                Some("c1")
            );
            let cancels = (handlers
                .on_key_down_many
                .as_ref()
                .expect("on_key_down_many"))(WebKeyEvent {
                key: "Escape".to_string(),
                ctrl: false,
                alt: false,
                shift: false,
                meta: false,
            });
            assert_eq!(cancels.len(), 1);
            world.cancel_msg = cancels.into_iter().next();
        }
        "the handler emits Cancel(KeyboardEscape) and clears the active drag" => {
            assert_eq!(
                world.cancel_msg,
                Some(WebTestMsg::Cancel(DragCancelReason::KeyboardEscape))
            );
            assert!(
                world
                    .session
                    .as_ref()
                    .expect("session")
                    .borrow()
                    .engine()
                    .active()
                    .is_none()
            );
        }
        "map_web_key maps Space and ArrowDown to KeyboardKey while ignoring non-DnD keys like Tab" =>
        {
            assert_eq!(
                map_web_key(&WebKeyEvent {
                    key: " ".to_string(),
                    ctrl: false,
                    alt: false,
                    shift: false,
                    meta: false,
                }),
                Some(KeyboardKey::Space)
            );
            assert_eq!(
                map_web_key(&WebKeyEvent {
                    key: "ArrowDown".to_string(),
                    ctrl: false,
                    alt: false,
                    shift: false,
                    meta: false,
                }),
                Some(KeyboardKey::ArrowDown)
            );
            assert_eq!(
                map_web_key(&WebKeyEvent {
                    key: "Tab".to_string(),
                    ctrl: false,
                    alt: false,
                    shift: false,
                    meta: false,
                }),
                None
            );
        }
        other => panic!("Unmatched Rust BDD step on line {}: {:?}", step.line, other),
    }
}

#[test]
fn bdd_dnd_web_plugin_compatibility() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "packages/dnd/test/features/web_engine_codegen.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<WebDndWorld>(&feature, "rust_plugin", |world, step| {
        if !execute_plugin_step(world, step) {
            panic!("Unmatched Rust BDD step on line {}: {:?}", step.line, step.text);
        }
    });
    assert_eq!(executed, 1);
}

#[cfg(feature = "web")]
#[test]
fn bdd_dnd_web_all_rust_scenarios() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "packages/dnd/test/features/web_engine_codegen.feature",
    );
    let feature = parse_feature_file(path);
    let executed = run_feature_with_tag::<WebDndWorld>(&feature, "rust", execute_web_step);
    assert_eq!(
        executed, 2,
        "expected all 2 @rust scenarios in web_engine_codegen.feature"
    );
}
