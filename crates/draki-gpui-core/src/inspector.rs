//! Draki-enhanced native GPUI Inspector (`Cmd + Option + I` / `Ctrl + Shift + I`).
//!
//! Preserves GPUI's element picker and `gpui-component`'s live `DivInspector` (Origin / Size /
//! Content Size / live Rust & JSON style editors) while adding TSX Source Map, Component Stack,
//! Tailwind `className`, live Router history & route jumps, Animation & Theme controls, and
//! Recent Actions + `PageState` inspection powered by the shared `draki_devtools::DevToolsHub`.

use gpui::App;

/// Registers the Draki-enhanced GPUI Inspector renderer right after `gpui_component::init(cx)`.
///
/// Compiles to a zero-overhead no-op when the `devtools` feature is disabled, or in release
/// builds when the `inspector` feature is disabled.
#[cfg(all(feature = "devtools", any(feature = "inspector", debug_assertions)))]
pub fn init(cx: &mut App) {
    cx.set_inspector_renderer(Box::new(detail::render_draki_inspector));
}

/// No-op stub when DevTools or GPUI inspector support is disabled.
#[cfg(not(all(feature = "devtools", any(feature = "inspector", debug_assertions))))]
pub fn init(_cx: &mut App) {}

#[cfg(all(feature = "devtools", any(feature = "inspector", debug_assertions)))]
mod detail {
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex, OnceLock};

    use draki_devtools::{CodeMapStatus, DevToolsCommand, DevToolsHub, DevToolsSnapshot};
    use draki_runtime::anim_debug;
    use gpui::{
        AnyElement, Context, EntityId, Inspector, InteractiveElement as _, IntoElement,
        ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
        div, prelude::FluentBuilder as _, px,
    };
    use gpui_component::{
        ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _,
        TITLE_BAR_HEIGHT, ToggleInspector,
        button::{Button, ButtonVariants as _},
        clipboard::Clipboard,
        description_list::DescriptionList,
        h_flex,
        link::Link,
        v_flex,
    };

    use crate::color::{rgb_u8, rgba_f32};
    use crate::devtools::{
        ManifestRouteInfo, NodeDebugMeta, active_hub, active_node_index, extract_inspector_routes,
        register_active_hub, resolve_node_meta_from_global_id,
    };
    use crate::theme::{apply_theme, from_gpui_theme_mode};

    const RECENT_ACTIONS_LIMIT: usize = 8;
    const MAX_STATE_PREVIEW_CHARS: usize = 420;
    const ANIM_SPEED_PRESETS: &[(&str, f32)] = &[("0.25x", 0.25), ("0.5x", 0.5), ("1x", 1.0)];

    fn registered_inspectors() -> &'static Mutex<HashSet<EntityId>> {
        static SET: OnceLock<Mutex<HashSet<EntityId>>> = OnceLock::new();
        SET.get_or_init(|| Mutex::new(HashSet::new()))
    }

    pub(super) fn render_draki_inspector(
        inspector: &mut Inspector,
        window: &mut Window,
        cx: &mut Context<Inspector>,
    ) -> AnyElement {
        let active_el = inspector.active_element_id().cloned();
        let rust_source_loc = active_el
            .as_ref()
            .map(|id| SharedString::new(format!("{}", id.path.source_location)));
        let element_global_id = active_el
            .as_ref()
            .map(|id| SharedString::new(format!("{}", id.path.global_id)));

        let hub = active_hub();
        if let Some(ref hub_arc) = hub {
            let entity_id = cx.entity_id();
            let newly_opened = registered_inspectors()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(entity_id);
            if newly_opened {
                #[cfg(not(target_arch = "wasm32"))]
                if matches!(hub_arc.codemap_status(), CodeMapStatus::None)
                    && let Some(Ok(_)) = hub_arc.load_codemap_from_env()
                {
                    register_active_hub(Arc::clone(hub_arc));
                }
                let active_guard = hub_arc.register_inspector_active();
                cx.on_release(move |_, _cx| {
                    drop(active_guard);
                    registered_inspectors()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&entity_id);
                })
                .detach();
                window.refresh();
            }
        }
        let node_meta = active_el.as_ref().and_then(|id| {
            let index = active_node_index()?;
            resolve_node_meta_from_global_id(&id.path.global_id, &index).cloned()
        });
        let snapshot = hub.as_ref().map(|h| h.snapshot());

        let panel = v_flex()
            .id("draki-inspector-panel")
            .on_key_down(|event, window, cx| {
                let key = &event.keystroke;
                if key.key != "tab" || !key.modifiers.is_subset_of(&gpui::Modifiers::shift()) {
                    return;
                }
                if key.modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                cx.stop_propagation();
            });

        let header = render_header(inspector, snapshot.as_ref(), cx);
        let div_states = inspector.render_inspector_states(window, cx);

        panel
            .font_family(cx.theme().font_family.clone())
            .size_full()
            .bg(cx.theme().tokens.background)
            .border_l_1()
            .border_color(cx.theme().border)
            .text_color(cx.theme().foreground)
            .child(header)
            .child(
                v_flex()
                    .id("draki-inspector-scroll")
                    .overflow_y_scroll()
                    .flex_1()
                    .p_3()
                    .gap_y_3()
                    .text_sm()
                    .child(render_selected_element_section(
                        node_meta.as_ref(),
                        rust_source_loc,
                        element_global_id,
                        hub.as_ref(),
                        cx,
                    ))
                    .when_some(hub.as_ref().zip(snapshot.as_ref()), |this, (h, snap)| {
                        this.child(render_router_section(h, snap, cx))
                    })
                    .when_some(hub.as_ref().zip(snapshot.as_ref()), |this, (h, snap)| {
                        this.child(render_recorder_section(h, snap, cx))
                    })
                    .child(render_controls_section(hub.as_ref(), snapshot.as_ref(), cx))
                    .when_some(hub.as_ref().zip(snapshot.as_ref()), |this, (h, snap)| {
                        this.child(render_actions_and_state_section(h, snap, cx))
                    })
                    .when(!div_states.is_empty(), |this| {
                        this.child(
                            v_flex()
                                .min_h(px(380.0))
                                .pt_2()
                                .border_t_1()
                                .border_color(cx.theme().border)
                                .gap_y_2()
                                .child(section_heading("GPUI Element Inspector", cx))
                                .children(div_states),
                        )
                    }),
            )
            .into_any_element()
    }

    fn section_heading(title: impl Into<SharedString>, cx: &Context<Inspector>) -> AnyElement {
        div()
            .text_xs()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(cx.theme().muted_foreground)
            .child(title.into())
            .into_any_element()
    }

    fn section_card(cx: &Context<Inspector>) -> gpui::Div {
        v_flex()
            .w_full()
            .p_2()
            .gap_y_2()
            .rounded(px(8.0))
            .border_1()
            .border_color(cx.theme().border)
            .bg(rgba_f32(128, 128, 144, 0.06))
    }

    fn render_header(
        inspector: &Inspector,
        snapshot: Option<&DevToolsSnapshot>,
        cx: &Context<Inspector>,
    ) -> AnyElement {
        let title = match snapshot {
            Some(snap) if !snap.app_title.is_empty() => {
                format!("Draki Inspector · {}", snap.app_title)
            }
            _ => "Draki Inspector".to_string(),
        };

        h_flex()
            .w_full()
            .justify_between()
            .gap_2()
            .h(TITLE_BAR_HEIGHT)
            .line_height(TITLE_BAR_HEIGHT)
            .overflow_x_hidden()
            .px_2()
            .border_b_1()
            .border_color(cx.theme().title_bar_border)
            .bg(cx.theme().tokens.title_bar)
            .child(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .overflow_x_hidden()
                    .child(
                        Button::new("draki-inspect-pick")
                            .icon(IconName::Inspector)
                            .selected(inspector.is_picking())
                            .toggled(inspector.is_picking())
                            .small()
                            .ghost()
                            .on_click(cx.listener(|this, _, window, _| {
                                this.start_picking();
                                window.refresh();
                            })),
                    )
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .truncate()
                            .child(title),
                    ),
            )
            .child(
                Button::new("draki-inspect-close")
                    .icon(IconName::Close)
                    .small()
                    .ghost()
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(ToggleInspector), cx);
                    }),
            )
            .into_any_element()
    }

    fn render_selected_element_section(
        node_meta: Option<&NodeDebugMeta>,
        rust_source_loc: Option<SharedString>,
        element_global_id: Option<SharedString>,
        hub: Option<&Arc<DevToolsHub>>,
        cx: &Context<Inspector>,
    ) -> AnyElement {
        let card = section_card(cx).child(section_heading("Selected TSX Element", cx));

        let card = if let Some(meta) = node_meta {
            let node_id = SharedString::new(meta.id.clone());
            let stack_display = SharedString::new(meta.component_stack_display());
            let source_display = meta.source_display().map(SharedString::new);
            let source_href = meta.source_href();
            let class_name = meta.class_name.clone().map(SharedString::new);

            let mut list = DescriptionList::new()
                .columns(1)
                .label_width(px(88.0))
                .bordered(false)
                .item("Node ID", format!("{} <{}>", meta.id, meta.tag), 1)
                .item("Stack", stack_display, 1);

            if let Some(src) = &source_display {
                list = list.item("TSX Source", src.clone(), 1);
            }

            let mut body = card.child(list);

            if let (Some(src), Some(href)) = (source_display, source_href) {
                body = body.child(
                    h_flex()
                        .gap_x_2()
                        .text_xs()
                        .items_center()
                        .child(
                            Link::new("draki-tsx-source-link")
                                .href(href)
                                .child(src.clone())
                                .flex_1()
                                .overflow_x_hidden(),
                        )
                        .child(Clipboard::new("draki-copy-tsx-source").value(src)),
                );
            }

            if let Some(cls) = class_name {
                body = body.child(
                    v_flex()
                        .gap_y_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Tailwind className"),
                        )
                        .child(
                            div()
                                .p_1p5()
                                .rounded(px(6.0))
                                .bg(rgba_f32(56, 189, 248, 0.08))
                                .border_1()
                                .border_color(rgba_f32(56, 189, 248, 0.22))
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_xs()
                                .child(cls),
                        ),
                );
            }

            if let Some(hub_arc) = hub {
                let sync_hub = Arc::clone(hub_arc);
                let select_id = meta.id.clone();
                body = body.child(
                    h_flex()
                        .gap_x_2()
                        .items_center()
                        .child(
                            Button::new("draki-sync-select-node")
                                .label("Highlight in App & DevTools")
                                .xsmall()
                                .outline()
                                .on_click(move |_, window, _| {
                                    sync_hub.apply_command(DevToolsCommand::SelectElement {
                                        node_id: Some(select_id.clone()),
                                    });
                                    window.refresh();
                                }),
                        )
                        .child(Clipboard::new("draki-copy-node-id").value(node_id)),
                );
            }

            body
        } else {
            card.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Pick any Draki element to view its TSX Source Map, Component Stack, and Tailwind classes."),
            )
        };

        card.when_some(rust_source_loc, |this, loc| {
            this.child(
                h_flex()
                    .gap_x_2()
                    .text_xs()
                    .items_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        Link::new("draki-rust-source-location")
                            .href(format!("file://{loc}"))
                            .child(loc.clone())
                            .flex_1()
                            .overflow_x_hidden(),
                    )
                    .child(Clipboard::new("draki-copy-rust-source").value(loc)),
            )
        })
        .when_some(element_global_id, |this, gid| {
            this.child(
                div()
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(gid),
            )
        })
        .into_any_element()
    }

    fn render_router_section(
        hub: &Arc<DevToolsHub>,
        snap: &DevToolsSnapshot,
        cx: &Context<Inspector>,
    ) -> AnyElement {
        let routes: Vec<ManifestRouteInfo> = extract_inspector_routes(hub, snap);
        let matched = snap
            .router
            .matched_route
            .as_deref()
            .unwrap_or("(unmatched)");

        let back_hub = Arc::clone(hub);
        let fwd_hub = Arc::clone(hub);

        let history_items: Vec<AnyElement> = snap
            .router
            .history
            .iter()
            .enumerate()
            .map(|(idx, url)| {
                let is_active = idx == snap.router.cursor;
                let jump_hub = Arc::clone(hub);
                let label = format!("{idx}: {url}");
                let mut btn = Button::new(("draki-history-jump", idx))
                    .label(label)
                    .xsmall()
                    .on_click(move |_, window, _| {
                        jump_hub.apply_command(DevToolsCommand::RouterJump { index: idx });
                        window.refresh();
                    });
                btn = if is_active {
                    btn.primary()
                } else {
                    btn.ghost()
                };
                btn.into_any_element()
            })
            .collect();

        let route_buttons: Vec<AnyElement> = routes
            .iter()
            .enumerate()
            .map(|(idx, route)| {
                let push_hub = Arc::clone(hub);
                let target_url = route.navigable_url();
                let is_current = snap.router.pathname == target_url;
                let mut btn = Button::new(("draki-route-push", idx))
                    .label(route.pattern.clone())
                    .xsmall()
                    .on_click(move |_, window, _| {
                        push_hub.apply_command(DevToolsCommand::RouterPush {
                            url: target_url.clone(),
                        });
                        window.refresh();
                    });
                btn = if is_current {
                    btn.primary()
                } else {
                    btn.outline()
                };
                btn.into_any_element()
            })
            .collect();

        section_card(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(section_heading("Router Inspector", cx))
                    .child(
                        h_flex()
                            .gap_x_1()
                            .child(
                                Button::new("draki-router-back")
                                    .label("Back")
                                    .xsmall()
                                    .outline()
                                    .disabled(!snap.router.can_go_back)
                                    .on_click(move |_, window, _| {
                                        back_hub.apply_command(DevToolsCommand::RouterBack);
                                        window.refresh();
                                    }),
                            )
                            .child(
                                Button::new("draki-router-forward")
                                    .label("Forward")
                                    .xsmall()
                                    .outline()
                                    .disabled(!snap.router.can_go_forward)
                                    .on_click(move |_, window, _| {
                                        fwd_hub.apply_command(DevToolsCommand::RouterForward);
                                        window.refresh();
                                    }),
                            ),
                    ),
            )
            .child(
                DescriptionList::new()
                    .columns(1)
                    .label_width(px(88.0))
                    .bordered(false)
                    .item("URL", snap.router.current_url.clone(), 1)
                    .item("Matched", matched.to_string(), 1),
            )
            .when(!history_items.is_empty(), |this| {
                this.child(
                    v_flex()
                        .gap_y_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!(
                                    "History ({}/{})",
                                    snap.router.cursor + 1,
                                    snap.router.history.len()
                                )),
                        )
                        .child(h_flex().flex_wrap().gap_1().children(history_items)),
                )
            })
            .when(!route_buttons.is_empty(), |this| {
                this.child(
                    v_flex()
                        .gap_y_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Registered Routes"),
                        )
                        .child(h_flex().flex_wrap().gap_1().children(route_buttons)),
                )
            })
            .into_any_element()
    }

    fn render_recorder_section(
        hub: &Arc<DevToolsHub>,
        snap: &DevToolsSnapshot,
        cx: &Context<Inspector>,
    ) -> AnyElement {
        let rec = &snap.recorder;
        let toggle_hub = Arc::clone(hub);
        let is_recording = rec.recording;
        let mut toggle_btn = Button::new("draki-rec-toggle")
            .label(if is_recording {
                "Stop Rec"
            } else {
                "Start Rec"
            })
            .xsmall()
            .on_click(move |_, window, _| {
                if is_recording {
                    toggle_hub.apply_command(DevToolsCommand::RecordStop);
                } else {
                    toggle_hub.apply_command(DevToolsCommand::RecordStart {
                        fps: None,
                        show_overlay: None,
                    });
                }
                window.refresh();
            });
        toggle_btn = if is_recording {
            toggle_btn.danger()
        } else {
            toggle_btn.primary()
        };

        let overlay_hub = Arc::clone(hub);
        let next_overlay = !rec.overlay_enabled;
        let mut overlay_btn = Button::new("draki-rec-overlay")
            .label("Pointer Overlay")
            .xsmall()
            .on_click(move |_, window, _| {
                overlay_hub.apply_command(DevToolsCommand::RecordToggleOverlay {
                    enabled: next_overlay,
                });
                window.refresh();
            });
        overlay_btn = if rec.overlay_enabled {
            overlay_btn.primary()
        } else {
            overlay_btn.outline()
        };

        let trace_hub = Arc::clone(hub);
        let has_data = rec.frame_count > 0 || rec.event_count > 0;
        let export_trace_btn = Button::new("draki-rec-export-trace")
            .label("Export Trace")
            .xsmall()
            .outline()
            .disabled(!has_data)
            .on_click(move |_, window, _| {
                let hub = Arc::clone(&trace_hub);
                std::thread::spawn(move || {
                    hub.apply_command(DevToolsCommand::RecordExport {
                        format: "trace".to_string(),
                        path: None,
                        draw_cursor: Some(true),
                    });
                });
                window.refresh();
            });

        let mp4_hub = Arc::clone(hub);
        let export_mp4_btn = Button::new("draki-rec-export-mp4")
            .label("Export MP4")
            .xsmall()
            .outline()
            .disabled(rec.frame_count == 0 || !rec.ffmpeg_available)
            .on_click(move |_, window, _| {
                let hub = Arc::clone(&mp4_hub);
                // ffmpeg MP4/GIF encode must not run on the GPUI UI thread.
                std::thread::spawn(move || {
                    hub.apply_command(DevToolsCommand::RecordExport {
                        format: "mp4".to_string(),
                        path: None,
                        draw_cursor: Some(true),
                    });
                });
                window.refresh();
            });

        let status_badge = if rec.recording {
            Some(
                div()
                    .px_2()
                    .py(px(2.0))
                    .rounded(px(999.0))
                    .bg(rgba_f32(239, 68, 68, 0.16))
                    .border_1()
                    .border_color(rgba_f32(239, 68, 68, 0.45))
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb_u8(248, 113, 113))
                    .child(format!(
                        "REC • {}f • {} clicks",
                        rec.frame_count, rec.click_count
                    ))
                    .into_any_element(),
            )
        } else if has_data {
            Some(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{}f • {} clicks", rec.frame_count, rec.click_count))
                    .into_any_element(),
            )
        } else {
            None
        };

        let export_path = rec.last_export_path.clone().map(SharedString::new);
        let export_error = rec.last_export_error.clone().map(SharedString::new);

        section_card(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_x_2()
                    .child(section_heading("Recorder", cx))
                    .children(status_badge),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(toggle_btn)
                    .child(overlay_btn)
                    .child(export_trace_btn)
                    .child(export_mp4_btn),
            )
            .when_some(export_path, |this, path| {
                this.child(
                    h_flex()
                        .gap_x_2()
                        .items_center()
                        .p_1p5()
                        .rounded(px(6.0))
                        .bg(rgba_f32(34, 197, 94, 0.10))
                        .border_1()
                        .border_color(rgba_f32(34, 197, 94, 0.30))
                        .text_xs()
                        .child(
                            div()
                                .flex_1()
                                .font_family(cx.theme().mono_font_family.clone())
                                .truncate()
                                .child(path.clone()),
                        )
                        .child(Clipboard::new("draki-copy-rec-export").value(path)),
                )
            })
            .when_some(export_error, |this, err| {
                this.child(
                    div()
                        .p_1p5()
                        .rounded(px(6.0))
                        .bg(rgba_f32(239, 68, 68, 0.12))
                        .border_1()
                        .border_color(rgba_f32(239, 68, 68, 0.35))
                        .text_xs()
                        .text_color(rgb_u8(248, 113, 113))
                        .child(err),
                )
            })
            .into_any_element()
    }

    fn render_controls_section(
        hub: Option<&Arc<DevToolsHub>>,
        snap: Option<&DevToolsSnapshot>,
        cx: &Context<Inspector>,
    ) -> AnyElement {
        let anim = snap
            .map(|s| s.anim_debug)
            .unwrap_or_else(anim_debug::anim_debug_snapshot);
        let is_dark = snap
            .map(|s| s.theme.mode == "dark")
            .unwrap_or_else(|| from_gpui_theme_mode(cx.theme().mode).is_dark());
        let layout_explain = snap.map(|s| s.layout_explain).unwrap_or(false);

        let theme_hub = hub.cloned();
        let theme_btn = Button::new("draki-ctrl-theme")
            .label(if is_dark {
                "Theme: Dark"
            } else {
                "Theme: Light"
            })
            .xsmall()
            .outline()
            .on_click(move |_, window, cx| {
                if let Some(h) = &theme_hub {
                    h.apply_command(DevToolsCommand::ThemeSet {
                        mode: "toggle".to_string(),
                    });
                } else {
                    let mut mode = from_gpui_theme_mode(gpui_component::Theme::global(cx).mode);
                    mode.toggle();
                    apply_theme(mode, Some(window), cx);
                }
                window.refresh();
            });

        let pause_hub = hub.cloned();
        let next_paused = !anim.paused;
        let pause_btn = Button::new("draki-ctrl-anim-pause")
            .label(if anim.paused {
                "Play Anim"
            } else {
                "Pause Anim"
            })
            .xsmall()
            .selected(anim.paused)
            .outline()
            .on_click(move |_, window, _| {
                if let Some(h) = &pause_hub {
                    h.apply_command(DevToolsCommand::AnimSetPaused {
                        paused: next_paused,
                    });
                } else {
                    anim_debug::set_anim_paused(next_paused);
                }
                window.refresh();
            });

        let replay_hub = hub.cloned();
        let replay_btn = Button::new("draki-ctrl-anim-replay")
            .label("Replay")
            .xsmall()
            .outline()
            .on_click(move |_, window, _| {
                if let Some(h) = &replay_hub {
                    h.apply_command(DevToolsCommand::AnimReplay);
                } else {
                    anim_debug::trigger_anim_replay();
                }
                window.refresh();
            });

        let speed_pills: Vec<AnyElement> = ANIM_SPEED_PRESETS
            .iter()
            .enumerate()
            .map(|(idx, (label, scale))| {
                let speed_hub = hub.cloned();
                let target_scale = *scale;
                let active = (anim.time_scale - target_scale).abs() < 0.02;
                let mut btn = Button::new(("draki-ctrl-speed", idx))
                    .label(*label)
                    .xsmall()
                    .on_click(move |_, window, _| {
                        if let Some(h) = &speed_hub {
                            h.apply_command(DevToolsCommand::AnimSetTimeScale {
                                scale: target_scale,
                            });
                        } else {
                            anim_debug::set_anim_time_scale(target_scale);
                        }
                        window.refresh();
                    });
                btn = if active { btn.primary() } else { btn.ghost() };
                btn.into_any_element()
            })
            .collect();

        let outline_btn = hub.map(|h| {
            let explain_hub = Arc::clone(h);
            let next_explain = !layout_explain;
            let mut btn = Button::new("draki-ctrl-layout-outline")
                .label("Layout Outline")
                .xsmall()
                .on_click(move |_, window, _| {
                    explain_hub.apply_command(DevToolsCommand::ToggleLayoutExplain {
                        enabled: next_explain,
                    });
                    window.refresh();
                });
            btn = if layout_explain {
                btn.primary()
            } else {
                btn.outline()
            };
            btn
        });

        section_card(cx)
            .child(section_heading("Animation & Theme Controls", cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(theme_btn)
                    .children(outline_btn),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .items_center()
                    .child(pause_btn)
                    .children(speed_pills)
                    .child(replay_btn),
            )
            .into_any_element()
    }

    fn render_actions_and_state_section(
        hub: &Arc<DevToolsHub>,
        snap: &DevToolsSnapshot,
        cx: &Context<Inspector>,
    ) -> AnyElement {
        let clear_hub = Arc::clone(hub);
        let skip = snap.actions.len().saturating_sub(RECENT_ACTIONS_LIMIT);
        let recent_actions = &snap.actions[skip..];
        let action_rows: Vec<AnyElement> = recent_actions
            .iter()
            .rev()
            .map(|entry| {
                let route_delta = if entry.route_before != entry.route_after {
                    Some(format!("{} -> {}", entry.route_before, entry.route_after))
                } else {
                    None
                };
                h_flex()
                    .w_full()
                    .justify_between()
                    .gap_x_2()
                    .px_1p5()
                    .py_1()
                    .rounded(px(4.0))
                    .bg(rgba_f32(128, 128, 144, 0.06))
                    .text_xs()
                    .child(
                        h_flex()
                            .gap_x_1p5()
                            .flex_1()
                            .overflow_x_hidden()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().accent)
                                    .child(format!("[{}]", entry.kind)),
                            )
                            .child(
                                div()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .truncate()
                                    .child(entry.label.clone()),
                            )
                            .when_some(route_delta, |this, delta| {
                                this.child(
                                    div()
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(delta),
                                )
                            }),
                    )
                    .child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{}us", entry.duration_us)),
                    )
                    .into_any_element()
            })
            .collect();

        let state_preview = truncate_preview(&snap.page_state_debug, MAX_STATE_PREVIEW_CHARS);

        section_card(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(section_heading(
                        format!("Recent Actions ({})", snap.perf.total_actions),
                        cx,
                    ))
                    .child(
                        Button::new("draki-clear-actions")
                            .label("Clear")
                            .xsmall()
                            .ghost()
                            .on_click(move |_, window, _| {
                                clear_hub.apply_command(DevToolsCommand::ClearLogs);
                                window.refresh();
                            }),
                    ),
            )
            .child(if action_rows.is_empty() {
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("No actions recorded yet.")
                    .into_any_element()
            } else {
                v_flex().gap_y_1().children(action_rows).into_any_element()
            })
            .when(!state_preview.is_empty(), |this| {
                this.child(
                    v_flex()
                        .gap_y_1()
                        .pt_1()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(section_heading("Active PageState", cx))
                        .child(
                            div()
                                .p_1p5()
                                .rounded(px(6.0))
                                .bg(rgba_f32(128, 128, 144, 0.08))
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_xs()
                                .child(state_preview),
                        ),
                )
            })
            .into_any_element()
    }

    pub(super) fn truncate_preview(input: &str, max_chars: usize) -> String {
        let trimmed = input.trim();
        if trimmed.chars().count() <= max_chars {
            return trimmed.to_string();
        }
        let mut out: String = trimmed.chars().take(max_chars).collect();
        out.push_str("...");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_has_stable_signature_across_feature_and_profile_combinations() {
        let _init_fn: fn(&mut gpui::App) = init;
    }

    #[cfg(all(feature = "devtools", any(feature = "inspector", debug_assertions)))]
    #[test]
    fn truncate_preview_trims_and_truncates_on_utf8_char_boundaries() {
        assert_eq!(
            detail::truncate_preview("  hello world  ", 20),
            "hello world"
        );
        assert_eq!(detail::truncate_preview("abcdef", 6), "abcdef");
        assert_eq!(detail::truncate_preview("abcdefg", 6), "abcdef...");
        assert_eq!(detail::truncate_preview("", 0), "");
        assert_eq!(detail::truncate_preview("   \t\n ", 0), "");
        assert_eq!(detail::truncate_preview("abc", 0), "...");
        assert_eq!(
            detail::truncate_preview("  你好世界🚀✨  ", 6),
            "你好世界🚀✨"
        );
        assert_eq!(
            detail::truncate_preview("  你好世界🚀✨  ", 5),
            "你好世界🚀..."
        );
    }
}
