//! Debug-mode (`opt-level = 0`) stack-frame stress test for `@draki/gpui-core`
//! `#[inline(never)]` view outlining.
//!
//! Real GPUI views chain many by-value `Styled` builder calls on `gpui::Div` and
//! `gpui::Stateful<gpui::Div>` inline inside each view or helper function. In
//! unoptimized Debug builds, LLVM keeps all sibling temporaries live
//! simultaneously across `if/else` arms unless subtrees are outlined behind
//! `#[inline(never)]` boundaries.
//!
//! This test macro-expands realistic styled GPUI widget trees inline (no hidden
//! helper-function indirection per card), exercises an outlined 40-branch
//! `<Show>` view, a sequentially-extended 60-section MDX `<Column>` view, and a
//! `<For>` loop using `__draki_outline` on a 512 KiB thread stack, and compares
//! the outlined 40-branch view directly against an identical inline baseline to
//! prove `#[inline(never)]` outlining shrinks Debug stack frames by >3x.

use draki_gpui_core::gpui::{
    self, AnyElement, BoxShadow, FontWeight, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Styled as _, StyledText,
};
use draki_gpui_core::{ThemeContext, ThemeMode, ThemePreference, rgb_u8, rgba_f32};

const MAX_DEBUG_STACK_DELTA_BYTES: usize = 128 * 1024;

struct StressState {
    active_tab: usize,
    items: Vec<String>,
}

struct StackProbe {
    base_sp: usize,
    peak_bytes: usize,
    cards_built: usize,
    built_ids: Vec<&'static str>,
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
            built_ids: Vec::new(),
        }
    }

    /// `#[inline(never)]` places `callee_marker` strictly below the caller's
    /// entire allocated Debug stack frame so `base_sp.abs_diff(sp)` captures
    /// the caller's full frame size.
    #[inline(never)]
    fn record_card(&mut self, id: &'static str) {
        let callee_marker: u8 = 0;
        let sp = std::hint::black_box(std::ptr::from_ref(&callee_marker)).addr();
        self.peak_bytes = self.peak_bytes.max(self.base_sp.abs_diff(sp));
        self.cards_built += 1;
        self.built_ids.push(id);
    }
}

#[inline(never)]
fn __draki_outline<R>(f: impl FnOnce() -> R) -> R {
    f()
}

/// Expands a realistic styled GPUI card **inline** inside the enclosing
/// function's stack frame, matching `@draki/gpui-core` output without introducing
/// an artificial per-card function boundary.
macro_rules! inline_styled_card_gpui {
    ($title:expr, $sub:expr, $id:expr, $theme_mode:expr, $probe:expr) => {{
        $probe.record_card($id);
        let dark = $theme_mode.is_dark();
        let mut card = gpui::div()
            .flex()
            .flex_col()
            .w_full()
            .p(gpui::px(16.0_f32))
            .gap(gpui::px(8.0_f32))
            .bg(rgba_f32(255, 255, 255, 0.84_f32))
            .border(gpui::px(1.0_f32))
            .border_color(rgba_f32(21, 22, 24, 0.08_f32))
            .rounded(gpui::px(12.0_f32))
            .shadow(vec![BoxShadow {
                color: rgba_f32(0, 0, 0, 0.1_f32),
                offset: gpui::point(gpui::px(0.0_f32), gpui::px(1.0_f32)),
                blur_radius: gpui::px(3.0_f32),
                spread_radius: gpui::px(0.0_f32),
                inset: false,
            }])
            .child({
                let mut el = gpui::div()
                    .child(StyledText::new(($title).to_string()))
                    .w_full()
                    .text_size(gpui::px(14.0_f32))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb_u8(13, 14, 16));
                if dark {
                    el = el.text_color(rgb_u8(242, 243, 245));
                }
                el.into_any_element()
            })
            .child({
                let mut el = gpui::div()
                    .child(($sub).to_string())
                    .w_full()
                    .text_size(gpui::px(12.0_f32))
                    .text_color(rgb_u8(90, 92, 96));
                if dark {
                    el = el.text_color(rgb_u8(155, 157, 159));
                }
                el.into_any_element()
            })
            .child({
                let mut btn = gpui::div()
                    .id($id)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .py(gpui::px(6.0_f32))
                    .px(gpui::px(12.0_f32))
                    .bg(rgb_u8(0, 89, 197))
                    .rounded(gpui::px(8.0_f32))
                    .child(
                        gpui::div()
                            .child("Action")
                            .text_size(gpui::px(12.0_f32))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb_u8(255, 255, 255))
                            .into_any_element(),
                    );
                if dark {
                    btn = btn.bg(rgb_u8(30, 137, 253));
                }
                btn.into_any_element()
            });
        if dark {
            card = card
                .bg(rgba_f32(255, 255, 255, 0.05_f32))
                .border_color(rgba_f32(255, 255, 255, 0.1_f32));
        }
        card.into_any_element()
    }};
}

macro_rules! define_show_views {
    ($($idx:literal => $fn_name:ident => ($title:literal, $sub:literal, $id:literal)),* $(,)?) => {
        $(
            #[inline(never)]
            fn $fn_name(theme_mode: ThemeContext, probe: &mut StackProbe) -> AnyElement {
                gpui::div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .gap(gpui::px(12.0_f32))
                    .child(inline_styled_card_gpui!($title, $sub, $id, theme_mode, probe))
                    .child(inline_styled_card_gpui!(
                        concat!($title, " Detail"),
                        $sub,
                        concat!($id, "_d"),
                        theme_mode,
                        probe
                    ))
                    .into_any_element()
            }
        )*

        #[inline(never)]
        fn view_40_branch_show_outlined(
            state: &StressState,
            theme_mode: ThemeContext,
            probe: &mut StackProbe,
        ) -> AnyElement {
            let mut children: Vec<AnyElement> = Vec::new();
            let tab = state.active_tab;
            $(
                children.extend((tab == $idx).then(|| $fn_name(theme_mode, probe)));
            )*
            gpui::div()
                .flex()
                .flex_col()
                .w_full()
                .children(children)
                .into_any_element()
        }

        #[cfg(all(debug_assertions, not(miri)))]
        #[inline(never)]
        fn view_40_branch_show_inline_baseline(
            state: &StressState,
            theme_mode: ThemeContext,
            probe: &mut StackProbe,
        ) -> AnyElement {
            let mut children: Vec<AnyElement> = Vec::new();
            let tab = state.active_tab;
            $(
                if tab == $idx {
                    children.push(
                        gpui::div()
                            .flex()
                            .flex_col()
                            .w_full()
                            .gap(gpui::px(12.0_f32))
                            .child(inline_styled_card_gpui!($title, $sub, $id, theme_mode, probe))
                            .child(inline_styled_card_gpui!(
                                concat!($title, " Detail"),
                                $sub,
                                concat!($id, "_d"),
                                theme_mode,
                                probe
                            ))
                            .into_any_element(),
                    );
                }
            )*
            gpui::div()
                .flex()
                .flex_col()
                .w_full()
                .children(children)
                .into_any_element()
        }
    };
}

define_show_views!(
    0 => __draki_view_sub_arm_0 => ("Panel 0", "Settings section 0", "btn_0"),
    1 => __draki_view_sub_arm_1 => ("Panel 1", "Settings section 1", "btn_1"),
    2 => __draki_view_sub_arm_2 => ("Panel 2", "Settings section 2", "btn_2"),
    3 => __draki_view_sub_arm_3 => ("Panel 3", "Settings section 3", "btn_3"),
    4 => __draki_view_sub_arm_4 => ("Panel 4", "Settings section 4", "btn_4"),
    5 => __draki_view_sub_arm_5 => ("Panel 5", "Settings section 5", "btn_5"),
    6 => __draki_view_sub_arm_6 => ("Panel 6", "Settings section 6", "btn_6"),
    7 => __draki_view_sub_arm_7 => ("Panel 7", "Settings section 7", "btn_7"),
    8 => __draki_view_sub_arm_8 => ("Panel 8", "Settings section 8", "btn_8"),
    9 => __draki_view_sub_arm_9 => ("Panel 9", "Settings section 9", "btn_9"),
    10 => __draki_view_sub_arm_10 => ("Panel 10", "Settings section 10", "btn_10"),
    11 => __draki_view_sub_arm_11 => ("Panel 11", "Settings section 11", "btn_11"),
    12 => __draki_view_sub_arm_12 => ("Panel 12", "Settings section 12", "btn_12"),
    13 => __draki_view_sub_arm_13 => ("Panel 13", "Settings section 13", "btn_13"),
    14 => __draki_view_sub_arm_14 => ("Panel 14", "Settings section 14", "btn_14"),
    15 => __draki_view_sub_arm_15 => ("Panel 15", "Settings section 15", "btn_15"),
    16 => __draki_view_sub_arm_16 => ("Panel 16", "Settings section 16", "btn_16"),
    17 => __draki_view_sub_arm_17 => ("Panel 17", "Settings section 17", "btn_17"),
    18 => __draki_view_sub_arm_18 => ("Panel 18", "Settings section 18", "btn_18"),
    19 => __draki_view_sub_arm_19 => ("Panel 19", "Settings section 19", "btn_19"),
    20 => __draki_view_sub_arm_20 => ("Panel 20", "Settings section 20", "btn_20"),
    21 => __draki_view_sub_arm_21 => ("Panel 21", "Settings section 21", "btn_21"),
    22 => __draki_view_sub_arm_22 => ("Panel 22", "Settings section 22", "btn_22"),
    23 => __draki_view_sub_arm_23 => ("Panel 23", "Settings section 23", "btn_23"),
    24 => __draki_view_sub_arm_24 => ("Panel 24", "Settings section 24", "btn_24"),
    25 => __draki_view_sub_arm_25 => ("Panel 25", "Settings section 25", "btn_25"),
    26 => __draki_view_sub_arm_26 => ("Panel 26", "Settings section 26", "btn_26"),
    27 => __draki_view_sub_arm_27 => ("Panel 27", "Settings section 27", "btn_27"),
    28 => __draki_view_sub_arm_28 => ("Panel 28", "Settings section 28", "btn_28"),
    29 => __draki_view_sub_arm_29 => ("Panel 29", "Settings section 29", "btn_29"),
    30 => __draki_view_sub_arm_30 => ("Panel 30", "Settings section 30", "btn_30"),
    31 => __draki_view_sub_arm_31 => ("Panel 31", "Settings section 31", "btn_31"),
    32 => __draki_view_sub_arm_32 => ("Panel 32", "Settings section 32", "btn_32"),
    33 => __draki_view_sub_arm_33 => ("Panel 33", "Settings section 33", "btn_33"),
    34 => __draki_view_sub_arm_34 => ("Panel 34", "Settings section 34", "btn_34"),
    35 => __draki_view_sub_arm_35 => ("Panel 35", "Settings section 35", "btn_35"),
    36 => __draki_view_sub_arm_36 => ("Panel 36", "Settings section 36", "btn_36"),
    37 => __draki_view_sub_arm_37 => ("Panel 37", "Settings section 37", "btn_37"),
    38 => __draki_view_sub_arm_38 => ("Panel 38", "Settings section 38", "btn_38"),
    39 => __draki_view_sub_arm_39 => ("Panel 39", "Settings section 39", "btn_39"),
);

macro_rules! define_mdx_chunks {
    ($($fn_name:ident => ($a:literal, $b:literal, $c:literal, $sec:literal)),* $(,)?) => {
        $(
            #[inline(never)]
            fn $fn_name(theme_mode: ThemeContext, probe: &mut StackProbe) -> Vec<AnyElement> {
                vec![
                    inline_styled_card_gpui!("MDX Block", "Paragraph A", $a, theme_mode, probe),
                    inline_styled_card_gpui!("MDX Block", "Paragraph B", $b, theme_mode, probe),
                    inline_styled_card_gpui!("MDX Block", "Paragraph C", $c, theme_mode, probe),
                    gpui::div()
                        .child($sec)
                        .text_size(gpui::px(12.0_f32))
                        .into_any_element(),
                ]
            }
        )*

        #[inline(never)]
        fn view_60_section_mdx_outlined(
            theme_mode: ThemeContext,
            probe: &mut StackProbe,
        ) -> AnyElement {
            let mut children: Vec<AnyElement> = Vec::new();
            $(
                children.extend($fn_name(theme_mode, probe));
            )*
            gpui::div()
                .flex()
                .flex_col()
                .w_full()
                .children(children)
                .into_any_element()
        }
    };
}

define_mdx_chunks!(
    __draki_view_sub_mdx_0 => ("mdx_0_a", "mdx_0_b", "mdx_0_c", "Section 0"),
    __draki_view_sub_mdx_1 => ("mdx_1_a", "mdx_1_b", "mdx_1_c", "Section 4"),
    __draki_view_sub_mdx_2 => ("mdx_2_a", "mdx_2_b", "mdx_2_c", "Section 8"),
    __draki_view_sub_mdx_3 => ("mdx_3_a", "mdx_3_b", "mdx_3_c", "Section 12"),
    __draki_view_sub_mdx_4 => ("mdx_4_a", "mdx_4_b", "mdx_4_c", "Section 16"),
    __draki_view_sub_mdx_5 => ("mdx_5_a", "mdx_5_b", "mdx_5_c", "Section 20"),
    __draki_view_sub_mdx_6 => ("mdx_6_a", "mdx_6_b", "mdx_6_c", "Section 24"),
    __draki_view_sub_mdx_7 => ("mdx_7_a", "mdx_7_b", "mdx_7_c", "Section 28"),
    __draki_view_sub_mdx_8 => ("mdx_8_a", "mdx_8_b", "mdx_8_c", "Section 32"),
    __draki_view_sub_mdx_9 => ("mdx_9_a", "mdx_9_b", "mdx_9_c", "Section 36"),
    __draki_view_sub_mdx_10 => ("mdx_10_a", "mdx_10_b", "mdx_10_c", "Section 40"),
    __draki_view_sub_mdx_11 => ("mdx_11_a", "mdx_11_b", "mdx_11_c", "Section 44"),
    __draki_view_sub_mdx_12 => ("mdx_12_a", "mdx_12_b", "mdx_12_c", "Section 48"),
    __draki_view_sub_mdx_13 => ("mdx_13_a", "mdx_13_b", "mdx_13_c", "Section 52"),
    __draki_view_sub_mdx_14 => ("mdx_14_a", "mdx_14_b", "mdx_14_c", "Section 56"),
);

#[inline(never)]
fn view_for_with_closure_outline(
    state: &StressState,
    theme_mode: ThemeContext,
    probe: &mut StackProbe,
) -> AnyElement {
    let mut items: Vec<AnyElement> = Vec::new();
    for (idx, item) in state.items.iter().enumerate() {
        let row_el = if idx == 0 {
            __draki_outline(|| -> AnyElement {
                inline_styled_card_gpui!(item, "Row 0", "r0", theme_mode, probe)
            })
        } else if idx == 1 {
            __draki_outline(|| -> AnyElement {
                inline_styled_card_gpui!(item, "Row 1", "r1", theme_mode, probe)
            })
        } else if idx == 2 {
            __draki_outline(|| -> AnyElement {
                inline_styled_card_gpui!(item, "Row 2", "r2", theme_mode, probe)
            })
        } else if idx == 3 {
            __draki_outline(|| -> AnyElement {
                inline_styled_card_gpui!(item, "Row 3", "r3", theme_mode, probe)
            })
        } else {
            __draki_outline(|| -> AnyElement {
                inline_styled_card_gpui!(item, "Row N", "rn", theme_mode, probe)
            })
        };
        items.push(row_el);
    }
    gpui::div()
        .flex()
        .flex_col()
        .w_full()
        .children(items)
        .into_any_element()
}

#[test]
fn gpui_outlined_40_branch_and_mdx_views_fit_on_512kb_debug_stack() {
    let handle = std::thread::Builder::new()
        .name("gpui-512kb-stack-stress".into())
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

            for (tab, expected_ids) in [
                (0usize, &["btn_0", "btn_0_d"][..]),
                (13, &["btn_13", "btn_13_d"][..]),
                (27, &["btn_27", "btn_27_d"][..]),
                (39, &["btn_39", "btn_39_d"][..]),
                (40, &[][..]),
            ] {
                let state = StressState {
                    active_tab: tab,
                    items: Vec::new(),
                };
                for theme in [light, dark] {
                    let mut show_probe = StackProbe::new_from_current_sp();
                    let _el = std::hint::black_box(view_40_branch_show_outlined(
                        &state,
                        theme,
                        &mut show_probe,
                    ));
                    assert_eq!(show_probe.cards_built, expected_ids.len());
                    assert_eq!(show_probe.built_ids, expected_ids);
                    #[cfg(all(debug_assertions, not(miri)))]
                    if !expected_ids.is_empty() {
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

            let expected_mdx_ids: Vec<String> = (0..15)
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
                let _el = std::hint::black_box(view_60_section_mdx_outlined(theme, &mut mdx_probe));
                assert_eq!(mdx_probe.cards_built, 45);
                let actual_mdx_ids: Vec<String> = mdx_probe
                    .built_ids
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect();
                assert_eq!(actual_mdx_ids, expected_mdx_ids);
                #[cfg(all(debug_assertions, not(miri)))]
                assert!(
                    mdx_probe.peak_bytes > 0 && mdx_probe.peak_bytes < MAX_DEBUG_STACK_DELTA_BYTES,
                    "60-section MDX Debug peak stack delta {} B exceeded {} B",
                    mdx_probe.peak_bytes,
                    MAX_DEBUG_STACK_DELTA_BYTES
                );
            }

            let empty_state = StressState {
                active_tab: 0,
                items: Vec::new(),
            };
            let mut empty_for_probe = StackProbe::new_from_current_sp();
            let _el = std::hint::black_box(view_for_with_closure_outline(
                &empty_state,
                dark,
                &mut empty_for_probe,
            ));
            assert_eq!(empty_for_probe.cards_built, 0);
            assert!(empty_for_probe.built_ids.is_empty());

            let populated_state = StressState {
                active_tab: 0,
                items: vec![
                    "alpha".into(),
                    "beta".into(),
                    "gamma".into(),
                    "delta".into(),
                    "epsilon".into(),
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
                assert_eq!(for_probe.built_ids, ["r0", "r1", "r2", "r3", "rn"]);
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
        .expect("outlined GPUI views must not overflow a 512 KiB Debug thread stack");
}

#[cfg(all(debug_assertions, not(miri)))]
#[test]
fn gpui_outlined_debug_stack_frame_is_strictly_smaller_than_inline_baseline() {
    let dark = ThemeContext {
        mode: ThemeMode::Dark,
        preference: ThemePreference::Dark,
    };

    let inline_peak = std::thread::Builder::new()
        .name("gpui-4mb-inline-baseline".into())
        .stack_size(4 * 1024 * 1024)
        .spawn(move || {
            let state = StressState {
                active_tab: 13,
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
        .name("gpui-512kb-outlined-measure".into())
        .stack_size(512 * 1024)
        .spawn(move || {
            let state = StressState {
                active_tab: 13,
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
        "outlined GPUI Debug stack {outlined_peak} B must be in (0, {MAX_DEBUG_STACK_DELTA_BYTES} B)"
    );
    assert!(
        outlined_peak * 3 < inline_peak,
        "expected #[inline(never)] outlining to cut GPUI Debug stack usage by >3x \
         (outlined={outlined_peak} B, inline_baseline={inline_peak} B)"
    );
}

const SAMPLE_SVG_BYTES: &[u8] =
    b"<svg viewBox=\"0 0 16 16\"><circle cx=\"8\" cy=\"8\" r=\"6\"/></svg>";

macro_rules! repeat_165 {
    ($macro_name:ident) => {
        $macro_name!(
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
            24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45,
            46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67,
            68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89,
            90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108,
            109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125,
            126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142,
            143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159,
            160, 161, 162, 163, 164
        );
    };
}

macro_rules! define_165_svg_views {
    ($($i:literal),* $(,)?) => {
        #[inline(never)]
        fn view_165_svgs_compact(theme_mode: ThemeContext, probe: &mut StackProbe) -> Vec<AnyElement> {
            let dark = theme_mode.is_dark();
            let mut out: Vec<AnyElement> = Vec::with_capacity(165);
            $(
                let _ = $i;
                out.push(draki_gpui_core::render_svg_icon(
                    "__draki_stress_svg",
                    SAMPLE_SVG_BYTES,
                    if dark { rgb_u8(200, 200, 210) } else { rgb_u8(60, 60, 70) },
                    Some(gpui::Length::from(gpui::px(16.0_f32))),
                    Some(gpui::Length::from(gpui::px(16.0_f32))),
                    None,
                ));
            )*
            probe.record_card("svgs_compact_done");
            out
        }

        #[cfg(all(debug_assertions, not(miri)))]
        #[inline(never)]
        fn view_165_svgs_inline_baseline(
            theme_mode: ThemeContext,
            probe: &mut StackProbe,
        ) -> Vec<AnyElement> {
            let dark = theme_mode.is_dark();
            let mut out: Vec<AnyElement> = Vec::with_capacity(165);
            $(
                let _ = $i;
                let mut el = gpui::svg()
                    .data(SAMPLE_SVG_BYTES)
                    .flex_shrink_0()
                    .text_color(rgb_u8(60, 60, 70))
                    .w(gpui::px(16.0_f32))
                    .h(gpui::px(16.0_f32));
                if dark {
                    el = el.text_color(rgb_u8(200, 200, 210));
                }
                out.push(el.into_any_element());
            )*
            probe.record_card("svgs_inline_done");
            out
        }
    };
}

repeat_165!(define_165_svg_views);

#[test]
fn gpui_compact_render_svg_icon_keeps_165_icons_tiny_on_512kb_debug_stack() {
    let dark = ThemeContext {
        mode: ThemeMode::Dark,
        preference: ThemePreference::Dark,
    };
    let light = ThemeContext {
        mode: ThemeMode::Light,
        preference: ThemePreference::Light,
    };

    for theme in [dark, light] {
        let (count, cards_built, compact_peak) = std::thread::Builder::new()
            .name("gpui-165-svg-compact-512kb".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                let mut probe = StackProbe::new_from_current_sp();
                let els = std::hint::black_box(view_165_svgs_compact(theme, &mut probe));
                (els.len(), probe.cards_built, probe.peak_bytes)
            })
            .expect("spawn 512 KiB compact SVG thread")
            .join()
            .expect("165 compact SVGs must fit cleanly on a 512 KiB Debug stack");

        assert_eq!(count, 165);
        assert_eq!(cards_built, 1);

        #[cfg(all(debug_assertions, not(miri)))]
        {
            assert!(
                compact_peak > 0 && compact_peak < 64 * 1024,
                "165 compact SVGs Debug stack {compact_peak} B must be in (0, 64 KiB)"
            );

            if theme.is_dark() {
                let (inline_cards, inline_peak) = std::thread::Builder::new()
                    .name("gpui-165-svg-inline-8mb".into())
                    .stack_size(8 * 1024 * 1024)
                    .spawn(move || {
                        let mut probe = StackProbe::new_from_current_sp();
                        let els =
                            std::hint::black_box(view_165_svgs_inline_baseline(theme, &mut probe));
                        assert_eq!(els.len(), 165);
                        (probe.cards_built, probe.peak_bytes)
                    })
                    .expect("spawn 8 MiB inline SVG baseline thread")
                    .join()
                    .expect("inline SVG baseline panicked");

                assert_eq!(inline_cards, 1);
                assert!(
                    compact_peak * 10 < inline_peak,
                    "expected render_svg_icon to shrink 165-SVG Debug stack by >10x \
                     (compact={compact_peak} B, inline={inline_peak} B)"
                );
            }
        }
    }

    // Exercise optional dimensions, explicit opacity, render_img_compact, and devtools variants.
    let _light_svg_opt = std::hint::black_box(draki_gpui_core::render_svg_icon(
        "__draki_stress_svg_opt",
        SAMPLE_SVG_BYTES,
        rgb_u8(60, 60, 70),
        None,
        None,
        Some(0.6),
    ));
    let _compact_img = std::hint::black_box(draki_gpui_core::render_img_compact(
        gpui::ImageSource::from(std::path::PathBuf::from("/tmp/sample.png")),
        Some(gpui::ObjectFit::Cover),
        Some(gpui::Length::from(gpui::px(24.0_f32))),
        Some(gpui::Length::from(gpui::px(24.0_f32))),
        Some(gpui::px(8.0_f32)),
        Some(0.9),
    ));
    let _compact_img_minimal = std::hint::black_box(draki_gpui_core::render_img_compact(
        gpui::ImageSource::from(std::path::PathBuf::from("/tmp/minimal.png")),
        None,
        None,
        None,
        None,
        None,
    ));

    #[cfg(feature = "devtools")]
    {
        let hub = draki_gpui_core::draki_devtools::DevToolsHub::new("gpui", "MediaStress", "{}");
        let _dt_svg = std::hint::black_box(draki_gpui_core::render_svg_icon_devtools(
            "__draki_stress_svg_dt",
            SAMPLE_SVG_BYTES,
            rgb_u8(200, 200, 210),
            Some(gpui::Length::from(gpui::px(16.0_f32))),
            Some(gpui::Length::from(gpui::px(16.0_f32))),
            Some(0.8),
            7,
            true,
            &hub,
        ));
        let _dt_img = std::hint::black_box(draki_gpui_core::render_img_compact_devtools(
            gpui::ImageSource::from(std::path::PathBuf::from("/tmp/sample-dt.png")),
            Some(gpui::ObjectFit::Contain),
            Some(gpui::Length::from(gpui::px(32.0_f32))),
            Some(gpui::Length::from(gpui::px(32.0_f32))),
            Some(gpui::px(6.0_f32)),
            Some(0.75),
            8,
            true,
            &hub,
        ));
    }
}

#[cfg(feature = "devtools")]
#[test]
fn gpui_apply_devtools_style_in_place_avoids_large_styled_element_stack_bloat() {
    use draki_gpui_core::devtools::{
        apply_devtools_style_refinement, apply_devtools_style_uid,
        apply_devtools_style_uid_in_place,
    };
    use draki_gpui_core::draki_devtools::{DevToolsCommand, DevToolsHub, StyleOverride};
    use gpui::{AbsoluteLength, DefiniteLength, Rgba, StyleRefinement, Visibility, px};

    // 10.6 KiB Styled wrapper matching `gpui_component::text::compat::TextView`'s stack size
    // and its inherent `.style(self, ...)` method that shadows `gpui::Styled::style(&mut self)`.
    struct LargeTextViewMock {
        style: StyleRefinement,
        _payload: [u8; 10_240],
    }

    impl LargeTextViewMock {
        #[allow(dead_code)]
        fn style(self, _shadowed: u8) -> Self {
            self
        }
    }

    impl gpui::Styled for LargeTextViewMock {
        fn style(&mut self) -> &mut StyleRefinement {
            &mut self.style
        }
    }

    #[inline(never)]
    fn call_in_place_16x(mock: &mut LargeTextViewMock, hub: &DevToolsHub, probe: &mut StackProbe) {
        for _ in 0..16 {
            apply_devtools_style_uid_in_place(mock, 42, true, hub);
        }
        probe.record_card("devtools_in_place");
    }

    #[cfg(all(debug_assertions, not(miri)))]
    #[inline(never)]
    fn call_by_value_once(
        mock: Box<LargeTextViewMock>,
        hub: &DevToolsHub,
        probe: &mut StackProbe,
    ) -> Box<LargeTextViewMock> {
        let out = Box::new(apply_devtools_style_uid(*mock, 42, true, hub));
        probe.record_card("devtools_by_value");
        out
    }

    let handle = std::thread::Builder::new()
        .name("gpui-devtools-style-512kb".into())
        .stack_size(512 * 1024)
        .spawn(|| {
            let hub = DevToolsHub::new("gpui", "Stress", "{}");
            hub.apply_command(DevToolsCommand::SetStyleOverride {
                node_id: "uid:42".into(),
                patch: StyleOverride {
                    bg: Some("#112233".into()),
                    color: Some("#ffffff".into()),
                    border_color: Some("#ff00aa".into()),
                    border_width: Some(2.0),
                    padding: Some(8.0),
                    radius: Some(6.0),
                    opacity: Some(0.75),
                    hidden: Some(true),
                },
            });

            // 1. Dormant (active == false) and uid == 0 must be complete no-ops
            let mut untouched = Box::new(LargeTextViewMock {
                style: StyleRefinement::default(),
                _payload: [0u8; 10_240],
            });
            apply_devtools_style_uid_in_place(&mut *untouched, 42, false, &hub);
            apply_devtools_style_uid_in_place(&mut *untouched, 0, true, &hub);
            assert!(untouched.style.background.is_none());
            assert!(untouched.style.text.color.is_none());
            assert!(untouched.style.border_color.is_none());
            assert!(untouched.style.opacity.is_none());
            assert!(untouched.style.visibility.is_none());

            // 2. Active in-place path applies exact fields with tiny Debug stack delta
            let mut mock = Box::new(LargeTextViewMock {
                style: StyleRefinement::default(),
                _payload: [0u8; 10_240],
            });
            let mut in_place_probe = StackProbe::new_from_current_sp();
            call_in_place_16x(&mut mock, &hub, &mut in_place_probe);
            assert_eq!(in_place_probe.cards_built, 1);

            let bg = Rgba::from(
                mock.style
                    .background
                    .as_ref()
                    .expect("bg set")
                    .color()
                    .expect("bg color")
                    .as_solid()
                    .expect("solid bg"),
            );
            assert!((bg.r - 0x11 as f32 / 255.0).abs() < 0.01);
            assert!((bg.g - 0x22 as f32 / 255.0).abs() < 0.01);
            assert!((bg.b - 0x33 as f32 / 255.0).abs() < 0.01);
            let fg = Rgba::from(mock.style.text.color.expect("text color set"));
            assert!(
                (fg.r - 1.0).abs() < 0.01 && (fg.g - 1.0).abs() < 0.01 && (fg.b - 1.0).abs() < 0.01
            );
            let border = Rgba::from(mock.style.border_color.expect("border color set"));
            assert!((border.r - 1.0).abs() < 0.01);
            assert!(border.g.abs() < 0.01);
            assert!((border.b - 0xaa as f32 / 255.0).abs() < 0.01);
            assert_eq!(
                mock.style.padding.top,
                Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(px(8.0))))
            );
            assert_eq!(
                mock.style.corner_radii.top_left,
                Some(AbsoluteLength::Pixels(px(6.0)))
            );
            assert_eq!(
                mock.style.border_widths.top,
                Some(AbsoluteLength::Pixels(px(2.0)))
            );
            assert_eq!(mock.style.opacity, Some(0.75));
            assert_eq!(mock.style.visibility, Some(Visibility::Hidden));

            // 3. ToggleLayoutExplain overrides border width to 1px; out-of-range / NaN opacity clamps cleanly
            hub.apply_command(DevToolsCommand::ToggleLayoutExplain { enabled: true });
            hub.apply_command(DevToolsCommand::SetStyleOverride {
                node_id: "uid:43".into(),
                patch: StyleOverride {
                    opacity: Some(1.5),
                    ..Default::default()
                },
            });
            apply_devtools_style_uid_in_place(&mut *mock, 43, true, &hub);
            assert_eq!(
                mock.style.border_widths.top,
                Some(AbsoluteLength::Pixels(px(1.0)))
            );
            assert_eq!(mock.style.opacity, Some(1.0));
            apply_devtools_style_refinement(
                &mut mock.style,
                Some(StyleOverride {
                    opacity: Some(f32::NAN),
                    ..Default::default()
                }),
                false,
                false,
            );
            assert_eq!(mock.style.opacity, Some(0.0));

            // 4. Public by-value `apply_devtools_style_uid` remains API-compatible
            let mut styled_div = apply_devtools_style_uid(gpui::div(), 42, true, &hub);
            assert!(styled_div.style().background.is_some());
            assert_eq!(styled_div.style().opacity, Some(0.75));

            // 5. Stack-delta proof: in-place stays < 16 KiB and uses <50% of by-value 10 KiB move
            #[cfg(all(debug_assertions, not(miri)))]
            {
                assert!(
                    in_place_probe.peak_bytes > 0 && in_place_probe.peak_bytes < 16 * 1024,
                    "in-place DevTools style Debug stack {} B must be in (0, 16 KiB)",
                    in_place_probe.peak_bytes
                );
                let mut by_val_probe = StackProbe::new_from_current_sp();
                let _ = std::hint::black_box(call_by_value_once(mock, &hub, &mut by_val_probe));
                assert_eq!(by_val_probe.cards_built, 1);
                assert!(
                    in_place_probe.peak_bytes * 2 < by_val_probe.peak_bytes,
                    "expected in-place DevTools style ({} B) to use <50% stack of by-value ({} B)",
                    in_place_probe.peak_bytes,
                    by_val_probe.peak_bytes
                );
            }
        })
        .expect("spawn devtools style thread");
    handle
        .join()
        .expect("in-place DevTools style application must fit cleanly on 512 KiB stack");
}

#[test]
fn gpui_spawn_boxed_if_large_executes_small_and_large_futures_on_foreground_and_background() {
    let cx = gpui::TestAppContext::single();
    let fg = cx.foreground_executor();
    let bg = &cx.background_executor;

    let fg_small = draki_gpui_core::spawn_foreground_boxed_if_large(fg, async { 41usize + 1 });
    let large_fg_buf = [5u8; draki_gpui_core::BOX_FUTURE_THRESHOLD + 1024];
    let fg_large = draki_gpui_core::spawn_foreground_boxed_if_large(fg, async move {
        large_fg_buf.iter().map(|&b| usize::from(b)).sum::<usize>()
    });

    let bg_small = draki_gpui_core::spawn_background_boxed_if_large(bg, async { 99usize });
    let large_bg_buf = [3u8; draki_gpui_core::BOX_FUTURE_THRESHOLD + 1024];
    let bg_large = draki_gpui_core::spawn_background_boxed_if_large(bg, async move {
        large_bg_buf.iter().map(|&b| usize::from(b)).sum::<usize>()
    });

    assert_eq!(fg.block_test(fg_small), 42);
    assert_eq!(
        fg.block_test(fg_large),
        (draki_gpui_core::BOX_FUTURE_THRESHOLD + 1024) * 5
    );
    assert_eq!(fg.block_test(bg_small), 99);
    assert_eq!(
        fg.block_test(bg_large),
        (draki_gpui_core::BOX_FUTURE_THRESHOLD + 1024) * 3
    );
    cx.quit();
}
