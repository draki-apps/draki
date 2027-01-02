//! Debug-mode (`opt-level = 0`) stack-frame stress test for `@draki/iced-core`
//! `#[inline(never)]` view outlining.
//!
//! Macro-expands realistic styled Iced widget trees inline (no hidden per-card
//! helper function indirection), exercises an outlined 40-branch `<Show>` view,
//! a sequentially-extended 60-section MDX `<Column>` view, and a `<For>` loop
//! using `__draki_outline` (borrowing `&'a StressState` across `'a` lifetimes)
//! on a 512 KiB thread stack, and compares the outlined 40-branch view directly
//! against an identical inline baseline to prove `#[inline(never)]` outlining
//! shrinks Debug stack frames by >3x.

use draki_iced_core::DEFAULT_FONT;
use draki_runtime::{ThemeContext, ThemeMode, ThemePreference};

const MAX_DEBUG_STACK_DELTA_BYTES: usize = 128 * 1024;

#[derive(Debug, Clone)]
#[allow(dead_code)]
enum StressMessage {
    SelectTab(usize),
    Noop,
}

struct StressState {
    active_tab: usize,
    title: String,
    items: Vec<String>,
}

struct StackProbe {
    base_sp: usize,
    peak_bytes: usize,
    cards_built: usize,
    built_labels: Vec<&'static str>,
}

impl StackProbe {
    #[inline(never)]
    fn new_from_current_sp() -> Self {
        let anchor: u8 = 0;
        let base_sp = std::hint::black_box(std::ptr::from_ref(&anchor)).addr();
        Self {
            base_sp,
            peak_bytes: 0,
            cards_built: 0,
            built_labels: Vec::new(),
        }
    }

    /// `#[inline(never)]` places `callee_marker` strictly below the caller's
    /// entire allocated Debug stack frame so `base_sp.abs_diff(sp)` captures
    /// the caller's full frame size.
    #[inline(never)]
    fn record_card(&mut self, label: &'static str) {
        let callee_marker: u8 = 0;
        let sp = std::hint::black_box(std::ptr::from_ref(&callee_marker)).addr();
        self.peak_bytes = self.peak_bytes.max(self.base_sp.abs_diff(sp));
        self.cards_built += 1;
        self.built_labels.push(label);
    }
}

#[inline(never)]
fn __draki_outline<R>(f: impl FnOnce() -> R) -> R {
    f()
}

/// Expands a realistic styled Iced card **inline** inside the enclosing
/// function's stack frame, matching `@draki/iced-core` output without introducing
/// an artificial per-card function boundary.
macro_rules! inline_styled_card_iced {
    ($state:expr, $label:expr, $tab_idx:expr, $theme_mode:expr, $probe:expr) => {{
        $probe.record_card($label);
        let is_dark = $theme_mode.is_dark();
        let el: iced::Element<'_, StressMessage> = iced::widget::container(
            iced::widget::Column::new()
                .spacing(8)
                .push(
                    iced::widget::text($state.title.as_str())
                        .font(DEFAULT_FONT)
                        .size(14)
                        .style(move |_theme: &iced::Theme| iced::widget::text::Style {
                            color: Some(if is_dark {
                                iced::Color::from_rgb8(242, 243, 245)
                            } else {
                                iced::Color::from_rgb8(13, 14, 16)
                            }),
                        }),
                )
                .push(iced::widget::text($label).font(DEFAULT_FONT).size(12))
                .push(
                    iced::widget::button(iced::widget::text("Action").size(12))
                        .padding([6, 12])
                        .on_press(StressMessage::SelectTab($tab_idx)),
                ),
        )
        .padding(16)
        .width(iced::Length::Fill)
        .style(move |_theme: &iced::Theme| iced::widget::container::Style {
            background: Some(iced::Background::Color(if is_dark {
                iced::Color::from_rgba8(255, 255, 255, 0.05)
            } else {
                iced::Color::from_rgba8(255, 255, 255, 0.84)
            })),
            border: iced::Border {
                color: iced::Color::from_rgba8(21, 22, 24, 0.1),
                width: 1.0,
                radius: 12.0.into(),
            },
            ..iced::widget::container::Style::default()
        })
        .into();
        el
    }};
}

macro_rules! define_iced_show_views {
    ($($idx:literal => $fn_name:ident => $label:literal),* $(,)?) => {
        $(
            #[inline(never)]
            fn $fn_name<'a>(
                state: &'a StressState,
                theme_mode: ThemeContext,
                probe: &mut StackProbe,
            ) -> iced::Element<'a, StressMessage> {
                iced::widget::Column::new()
                    .spacing(12)
                    .push(inline_styled_card_iced!(state, $label, $idx, theme_mode, probe))
                    .push(inline_styled_card_iced!(
                        state,
                        concat!($label, " Detail"),
                        $idx,
                        theme_mode,
                        probe
                    ))
                    .into()
            }
        )*

        #[inline(never)]
        fn view_40_branch_show_outlined<'a>(
            state: &'a StressState,
            theme_mode: ThemeContext,
            probe: &mut StackProbe,
        ) -> iced::Element<'a, StressMessage> {
            let mut children: Vec<iced::Element<'a, StressMessage>> = Vec::new();
            let tab = state.active_tab;
            $(
                children.extend((tab == $idx).then(|| $fn_name(state, theme_mode, probe)));
            )*
            iced::widget::scrollable(iced::widget::Column::new().extend(children)).into()
        }

        #[cfg(all(debug_assertions, not(miri)))]
        #[inline(never)]
        fn view_40_branch_show_inline_baseline<'a>(
            state: &'a StressState,
            theme_mode: ThemeContext,
            probe: &mut StackProbe,
        ) -> iced::Element<'a, StressMessage> {
            let mut children: Vec<iced::Element<'a, StressMessage>> = Vec::new();
            let tab = state.active_tab;
            $(
                if tab == $idx {
                    children.push(
                        iced::widget::Column::new()
                            .spacing(12)
                            .push(inline_styled_card_iced!(state, $label, $idx, theme_mode, probe))
                            .push(inline_styled_card_iced!(
                                state,
                                concat!($label, " Detail"),
                                $idx,
                                theme_mode,
                                probe
                            ))
                            .into(),
                    );
                }
            )*
            iced::widget::scrollable(iced::widget::Column::new().extend(children)).into()
        }
    };
}

define_iced_show_views!(
    0 => __draki_view_sub_arm_0 => "Panel 0",
    1 => __draki_view_sub_arm_1 => "Panel 1",
    2 => __draki_view_sub_arm_2 => "Panel 2",
    3 => __draki_view_sub_arm_3 => "Panel 3",
    4 => __draki_view_sub_arm_4 => "Panel 4",
    5 => __draki_view_sub_arm_5 => "Panel 5",
    6 => __draki_view_sub_arm_6 => "Panel 6",
    7 => __draki_view_sub_arm_7 => "Panel 7",
    8 => __draki_view_sub_arm_8 => "Panel 8",
    9 => __draki_view_sub_arm_9 => "Panel 9",
    10 => __draki_view_sub_arm_10 => "Panel 10",
    11 => __draki_view_sub_arm_11 => "Panel 11",
    12 => __draki_view_sub_arm_12 => "Panel 12",
    13 => __draki_view_sub_arm_13 => "Panel 13",
    14 => __draki_view_sub_arm_14 => "Panel 14",
    15 => __draki_view_sub_arm_15 => "Panel 15",
    16 => __draki_view_sub_arm_16 => "Panel 16",
    17 => __draki_view_sub_arm_17 => "Panel 17",
    18 => __draki_view_sub_arm_18 => "Panel 18",
    19 => __draki_view_sub_arm_19 => "Panel 19",
    20 => __draki_view_sub_arm_20 => "Panel 20",
    21 => __draki_view_sub_arm_21 => "Panel 21",
    22 => __draki_view_sub_arm_22 => "Panel 22",
    23 => __draki_view_sub_arm_23 => "Panel 23",
    24 => __draki_view_sub_arm_24 => "Panel 24",
    25 => __draki_view_sub_arm_25 => "Panel 25",
    26 => __draki_view_sub_arm_26 => "Panel 26",
    27 => __draki_view_sub_arm_27 => "Panel 27",
    28 => __draki_view_sub_arm_28 => "Panel 28",
    29 => __draki_view_sub_arm_29 => "Panel 29",
    30 => __draki_view_sub_arm_30 => "Panel 30",
    31 => __draki_view_sub_arm_31 => "Panel 31",
    32 => __draki_view_sub_arm_32 => "Panel 32",
    33 => __draki_view_sub_arm_33 => "Panel 33",
    34 => __draki_view_sub_arm_34 => "Panel 34",
    35 => __draki_view_sub_arm_35 => "Panel 35",
    36 => __draki_view_sub_arm_36 => "Panel 36",
    37 => __draki_view_sub_arm_37 => "Panel 37",
    38 => __draki_view_sub_arm_38 => "Panel 38",
    39 => __draki_view_sub_arm_39 => "Panel 39",
);

macro_rules! define_iced_mdx_chunks {
    ($($fn_name:ident => ($idx:literal, $a:literal, $b:literal, $c:literal, $sec:literal)),* $(,)?) => {
        $(
            #[inline(never)]
            fn $fn_name<'a>(
                state: &'a StressState,
                theme_mode: ThemeContext,
                probe: &mut StackProbe,
            ) -> Vec<iced::Element<'a, StressMessage>> {
                vec![
                    inline_styled_card_iced!(state, $a, $idx, theme_mode, probe),
                    inline_styled_card_iced!(state, $b, $idx, theme_mode, probe),
                    inline_styled_card_iced!(state, $c, $idx, theme_mode, probe),
                    iced::Element::from(iced::widget::text($sec).size(12)),
                ]
            }
        )*

        #[inline(never)]
        fn view_60_section_mdx_outlined<'a>(
            state: &'a StressState,
            theme_mode: ThemeContext,
            probe: &mut StackProbe,
        ) -> iced::Element<'a, StressMessage> {
            let mut children: Vec<iced::Element<'a, StressMessage>> = Vec::new();
            $(
                children.extend($fn_name(state, theme_mode, probe));
            )*
            iced::widget::Column::new().extend(children).into()
        }
    };
}

define_iced_mdx_chunks!(
    __draki_view_sub_mdx_0 => (0, "mdx_0_a", "mdx_0_b", "mdx_0_c", "Section 0"),
    __draki_view_sub_mdx_1 => (1, "mdx_1_a", "mdx_1_b", "mdx_1_c", "Section 4"),
    __draki_view_sub_mdx_2 => (2, "mdx_2_a", "mdx_2_b", "mdx_2_c", "Section 8"),
    __draki_view_sub_mdx_3 => (3, "mdx_3_a", "mdx_3_b", "mdx_3_c", "Section 12"),
    __draki_view_sub_mdx_4 => (4, "mdx_4_a", "mdx_4_b", "mdx_4_c", "Section 16"),
    __draki_view_sub_mdx_5 => (5, "mdx_5_a", "mdx_5_b", "mdx_5_c", "Section 20"),
    __draki_view_sub_mdx_6 => (6, "mdx_6_a", "mdx_6_b", "mdx_6_c", "Section 24"),
    __draki_view_sub_mdx_7 => (7, "mdx_7_a", "mdx_7_b", "mdx_7_c", "Section 28"),
    __draki_view_sub_mdx_8 => (8, "mdx_8_a", "mdx_8_b", "mdx_8_c", "Section 32"),
    __draki_view_sub_mdx_9 => (9, "mdx_9_a", "mdx_9_b", "mdx_9_c", "Section 36"),
    __draki_view_sub_mdx_10 => (10, "mdx_10_a", "mdx_10_b", "mdx_10_c", "Section 40"),
    __draki_view_sub_mdx_11 => (11, "mdx_11_a", "mdx_11_b", "mdx_11_c", "Section 44"),
    __draki_view_sub_mdx_12 => (12, "mdx_12_a", "mdx_12_b", "mdx_12_c", "Section 48"),
    __draki_view_sub_mdx_13 => (13, "mdx_13_a", "mdx_13_b", "mdx_13_c", "Section 52"),
    __draki_view_sub_mdx_14 => (14, "mdx_14_a", "mdx_14_b", "mdx_14_c", "Section 56"),
);

#[inline(never)]
fn view_for_with_closure_outline<'a>(
    state: &'a StressState,
    theme_mode: ThemeContext,
    probe: &mut StackProbe,
) -> iced::Element<'a, StressMessage> {
    let rows = state.items.iter().enumerate().map(|(idx, item)| {
        if idx == 0 {
            __draki_outline(|| -> iced::Element<'a, StressMessage> {
                iced::widget::Row::new()
                    .push(iced::widget::text(item.as_str()).size(13))
                    .push(inline_styled_card_iced!(
                        state, "Row 0", 0, theme_mode, probe
                    ))
                    .into()
            })
        } else if idx == 1 {
            __draki_outline(|| -> iced::Element<'a, StressMessage> {
                iced::widget::Row::new()
                    .push(iced::widget::text(item.as_str()).size(13))
                    .push(inline_styled_card_iced!(
                        state, "Row 1", 1, theme_mode, probe
                    ))
                    .into()
            })
        } else {
            __draki_outline(|| -> iced::Element<'a, StressMessage> {
                iced::widget::Row::new()
                    .push(iced::widget::text(item.as_str()).size(13))
                    .push(inline_styled_card_iced!(
                        state, "Row N", idx, theme_mode, probe
                    ))
                    .into()
            })
        }
    });
    iced::widget::Column::new().extend(rows).into()
}

#[test]
fn iced_outlined_40_branch_and_mdx_views_fit_on_512kb_debug_stack() {
    let handle = std::thread::Builder::new()
        .name("iced-512kb-stack-stress".into())
        .stack_size(512 * 1024)
        .spawn(|| {
            let light = ThemeContext {
                mode: ThemeMode::Light,
                preference: ThemePreference::Light,
            };
            let dark = ThemeContext {
                mode: ThemeMode::Dark,
                preference: ThemePreference::Dark,
            };

            for (tab, expected_labels) in [
                (0usize, &["Panel 0", "Panel 0 Detail"][..]),
                (13, &["Panel 13", "Panel 13 Detail"][..]),
                (27, &["Panel 27", "Panel 27 Detail"][..]),
                (39, &["Panel 39", "Panel 39 Detail"][..]),
                (40, &[][..]),
            ] {
                let state = StressState {
                    active_tab: tab,
                    title: "Stress Settings".into(),
                    items: Vec::new(),
                };
                for theme in [light, dark] {
                    let mut show_probe = StackProbe::new_from_current_sp();
                    let _el = std::hint::black_box(view_40_branch_show_outlined(
                        &state,
                        theme,
                        &mut show_probe,
                    ));
                    assert_eq!(show_probe.cards_built, expected_labels.len());
                    assert_eq!(show_probe.built_labels, expected_labels);
                    #[cfg(all(debug_assertions, not(miri)))]
                    if !expected_labels.is_empty() {
                        assert!(
                            show_probe.peak_bytes > 0
                                && show_probe.peak_bytes < MAX_DEBUG_STACK_DELTA_BYTES,
                            "40-branch <Show> Debug peak stack delta {} B exceeded {} B",
                            show_probe.peak_bytes,
                            MAX_DEBUG_STACK_DELTA_BYTES
                        );
                    }
                }
            }

            let mdx_state = StressState {
                active_tab: 0,
                title: "MDX Stress".into(),
                items: Vec::new(),
            };
            let expected_mdx_labels: Vec<String> = (0..15)
                .flat_map(|i| {
                    [
                        format!("mdx_{i}_a"),
                        format!("mdx_{i}_b"),
                        format!("mdx_{i}_c"),
                    ]
                })
                .collect();
            for theme in [light, dark] {
                let mut mdx_probe = StackProbe::new_from_current_sp();
                let _el = std::hint::black_box(view_60_section_mdx_outlined(
                    &mdx_state,
                    theme,
                    &mut mdx_probe,
                ));
                assert_eq!(mdx_probe.cards_built, 45);
                let actual_mdx_labels: Vec<String> = mdx_probe
                    .built_labels
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect();
                assert_eq!(actual_mdx_labels, expected_mdx_labels);
                #[cfg(all(debug_assertions, not(miri)))]
                assert!(
                    mdx_probe.peak_bytes > 0 && mdx_probe.peak_bytes < MAX_DEBUG_STACK_DELTA_BYTES,
                    "60-section MDX Debug peak stack delta {} B exceeded {} B",
                    mdx_probe.peak_bytes,
                    MAX_DEBUG_STACK_DELTA_BYTES
                );
            }

            let mut empty_for_probe = StackProbe::new_from_current_sp();
            let _el = std::hint::black_box(view_for_with_closure_outline(
                &mdx_state,
                dark,
                &mut empty_for_probe,
            ));
            assert_eq!(empty_for_probe.cards_built, 0);
            assert!(empty_for_probe.built_labels.is_empty());

            let populated_state = StressState {
                active_tab: 0,
                title: "Loop Stress".into(),
                items: vec![
                    "alpha".into(),
                    "beta".into(),
                    "gamma".into(),
                    "delta".into(),
                ],
            };
            for theme in [light, dark] {
                let mut for_probe = StackProbe::new_from_current_sp();
                let _el = std::hint::black_box(view_for_with_closure_outline(
                    &populated_state,
                    theme,
                    &mut for_probe,
                ));
                assert_eq!(for_probe.cards_built, populated_state.items.len());
                assert_eq!(for_probe.built_labels, ["Row 0", "Row 1", "Row N", "Row N"]);
                #[cfg(all(debug_assertions, not(miri)))]
                assert!(
                    for_probe.peak_bytes > 0 && for_probe.peak_bytes < MAX_DEBUG_STACK_DELTA_BYTES,
                    "<For> closure-outlined Debug peak stack delta {} B exceeded {} B",
                    for_probe.peak_bytes,
                    MAX_DEBUG_STACK_DELTA_BYTES
                );
            }
        })
        .expect("spawn 512 KiB stack stress thread");
    handle
        .join()
        .expect("outlined Iced views must not overflow a 512 KiB Debug thread stack");
}

#[cfg(all(debug_assertions, not(miri)))]
#[test]
fn iced_outlined_debug_stack_frame_is_strictly_smaller_than_inline_baseline() {
    let dark = ThemeContext {
        mode: ThemeMode::Dark,
        preference: ThemePreference::Dark,
    };

    let inline_peak = std::thread::Builder::new()
        .name("iced-4mb-inline-baseline".into())
        .stack_size(4 * 1024 * 1024)
        .spawn(move || {
            let state = StressState {
                active_tab: 13,
                title: "Baseline".into(),
                items: Vec::new(),
            };
            let mut probe = StackProbe::new_from_current_sp();
            let _el = std::hint::black_box(view_40_branch_show_inline_baseline(
                &state, dark, &mut probe,
            ));
            assert_eq!(probe.cards_built, 2);
            probe.peak_bytes
        })
        .expect("spawn 4 MiB baseline thread")
        .join()
        .expect("inline baseline thread panicked");

    let outlined_peak = std::thread::Builder::new()
        .name("iced-512kb-outlined-measure".into())
        .stack_size(512 * 1024)
        .spawn(move || {
            let state = StressState {
                active_tab: 13,
                title: "Outlined".into(),
                items: Vec::new(),
            };
            let mut probe = StackProbe::new_from_current_sp();
            let _el = std::hint::black_box(view_40_branch_show_outlined(&state, dark, &mut probe));
            assert_eq!(probe.cards_built, 2);
            probe.peak_bytes
        })
        .expect("spawn 512 KiB outlined thread")
        .join()
        .expect("outlined thread panicked");

    assert!(
        outlined_peak > 0 && outlined_peak < MAX_DEBUG_STACK_DELTA_BYTES,
        "outlined Iced Debug stack {outlined_peak} B must be in (0, {MAX_DEBUG_STACK_DELTA_BYTES} B)"
    );
    assert!(
        outlined_peak * 3 < inline_peak,
        "expected #[inline(never)] outlining to cut Iced Debug stack usage by >3x \
         (outlined={outlined_peak} B, inline_baseline={inline_peak} B)"
    );
}

#[test]
fn iced_tokio_style_future_boxing_executes_small_and_large_tasks_within_debug_stack_budget() {
    use iced::futures::StreamExt as _;

    fn drain_task_outputs(task: iced::Task<StressMessage>) -> Vec<StressMessage> {
        assert_eq!(task.units(), 1, "expected non-empty single-unit Iced task");
        let stream = iced_runtime::task::into_stream(task).expect("task must produce stream");
        iced::futures::executor::block_on(stream.collect::<Vec<_>>())
            .into_iter()
            .filter_map(|action| match action {
                iced_runtime::Action::Output(msg) => Some(msg),
                _ => None,
            })
            .collect()
    }

    #[inline(never)]
    fn build_and_run_all(probe: &mut StackProbe) -> Vec<usize> {
        let small_perform =
            draki_iced_core::perform_boxed_if_large(async { 7usize }, StressMessage::SelectTab);
        let large_buf = [3u8; draki_iced_core::BOX_FUTURE_THRESHOLD + 1024];
        let large_perform = draki_iced_core::perform_boxed_if_large(
            async move { large_buf.iter().map(|&b| usize::from(b)).sum::<usize>() },
            StressMessage::SelectTab,
        );
        let small_future =
            draki_iced_core::future_boxed_if_large(async { StressMessage::SelectTab(11) });
        let large_buf2 = [5u8; draki_iced_core::BOX_FUTURE_THRESHOLD + 1024];
        let large_future = draki_iced_core::future_boxed_if_large(async move {
            StressMessage::SelectTab(large_buf2.len())
        });
        probe.record_card("iced_tasks_built");

        [small_perform, large_perform, small_future, large_future]
            .into_iter()
            .flat_map(drain_task_outputs)
            .map(|msg| match msg {
                StressMessage::SelectTab(n) => n,
                StressMessage::Noop => panic!("unexpected Noop message"),
            })
            .collect()
    }

    let handle = std::thread::Builder::new()
        .name("iced-boxed-future-512kb".into())
        .stack_size(512 * 1024)
        .spawn(|| {
            let mut probe = StackProbe::new_from_current_sp();
            let outputs = build_and_run_all(&mut probe);
            assert_eq!(probe.cards_built, 1);
            assert_eq!(
                outputs,
                vec![
                    7,
                    (draki_iced_core::BOX_FUTURE_THRESHOLD + 1024) * 3,
                    11,
                    draki_iced_core::BOX_FUTURE_THRESHOLD + 1024,
                ]
            );
            #[cfg(all(debug_assertions, not(miri)))]
            assert!(
                probe.peak_bytes > 0 && probe.peak_bytes < MAX_DEBUG_STACK_DELTA_BYTES,
                "boxed Iced task Debug stack {} B must be in (0, {} B)",
                probe.peak_bytes,
                MAX_DEBUG_STACK_DELTA_BYTES
            );
        })
        .expect("spawn 512 KiB boxed-future thread");
    handle
        .join()
        .expect("Tokio-style boxed Iced tasks must not overflow a 512 KiB Debug stack");
}
