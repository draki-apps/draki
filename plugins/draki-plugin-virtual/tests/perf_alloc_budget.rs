//! Deterministic `#[global_allocator]` allocation budgets and differential oracle tests
//! for `draki-plugin-virtual`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::hint::black_box;

use draki_plugin_virtual::{
    ScrollAlignment, ScrollToOptions, SizeEstimator, VirtualItem, VirtualRange,
    VirtualWindowConfig, Virtualizer, VirtualizerOptions, compute_virtual_window,
    should_update_virtual_window,
};

struct CountingAlloc;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
}

fn record_alloc(bytes: usize) {
    let _ = ALLOCS.try_with(|n| n.set(n.get().saturating_add(1)));
    let _ = BYTES.try_with(|b| b.set(b.get().saturating_add(bytes)));
}

// SAFETY: forwards verbatim to `System` while updating thread-local `const`-initialized `Cell`s.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_alloc(layout.size());
        // SAFETY: forwarded with unchanged layout.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_alloc(layout.size());
        // SAFETY: forwarded with unchanged layout.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_alloc(new_size.saturating_sub(layout.size()));
        // SAFETY: `ptr` and `layout` originate from `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` originate from `System`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (usize, usize, R) {
    let a0 = ALLOCS.with(Cell::get);
    let b0 = BYTES.with(Cell::get);
    let out = black_box(f());
    let a1 = ALLOCS.with(Cell::get);
    let b1 = BYTES.with(Cell::get);
    (a1 - a0, b1 - b0, out)
}

#[test]
fn virtualizer_steady_scroll_and_measure_zero_alloc() {
    let opts = VirtualizerOptions::new(10_000, SizeEstimator::fixed(44.0))
        .with_viewport_size(720.0)
        .with_overscan(4);
    let mut v = Virtualizer::new(opts).expect("valid options");
    for idx in 0..50 {
        v.measure_element(idx, 36.0 + ((idx % 7) as f32) * 6.0)
            .expect("valid measurement");
    }
    v.set_scroll_offset(120_000.0).expect("valid offset");

    // Warm up queries and existing-item update.
    let _ = black_box(v.range());
    let _ = black_box(v.get_total_size());
    let _ = black_box(v.measure_element(0, 52.0));

    let (range_allocs, range_bytes, range) = measure_allocs(|| v.range());
    assert!(range.is_some());
    assert_eq!(range_allocs, 0, "range() allocated {range_allocs} times");
    assert_eq!(range_bytes, 0, "range() allocated {range_bytes} bytes");

    let (total_allocs, total_bytes, total) = measure_allocs(|| v.get_total_size());
    assert!(total > 0.0);
    assert_eq!(
        total_allocs, 0,
        "get_total_size() allocated {total_allocs} times"
    );
    assert_eq!(
        total_bytes, 0,
        "get_total_size() allocated {total_bytes} bytes"
    );

    let (meas_allocs, meas_bytes, adj) = measure_allocs(|| v.measure_element(0, 64.0));
    assert!(adj.expect("valid measure_element").is_some());
    assert_eq!(
        meas_allocs, 0,
        "measure_element(0, 64.0) allocated {meas_allocs} times"
    );
    assert_eq!(
        meas_bytes, 0,
        "measure_element(0, 64.0) allocated {meas_bytes} bytes"
    );
}

#[test]
fn virtualizer_dense_measure_fenwick_zero_alloc() {
    let opts = VirtualizerOptions::new(10_000, SizeEstimator::fixed(44.0))
        .with_viewport_size(720.0)
        .with_overscan(4);
    let mut v = Virtualizer::new(opts).expect("valid options");
    // 600 measured items triggers promotion from Sparse (<= 512) to Fenwick BIT.
    for idx in 0..600 {
        v.measure_element(idx * 10, 36.0 + ((idx % 9) as f32) * 5.0)
            .expect("valid dense measurement");
    }
    v.set_scroll_offset(120_000.0).expect("valid offset");

    // Warm up queries and existing-item update.
    let _ = black_box(v.range());
    let _ = black_box(v.get_total_size());
    let _ = black_box(v.measure_element(0, 58.0));

    let (range_allocs, range_bytes, range) = measure_allocs(|| v.range());
    assert!(range.is_some());
    assert_eq!(
        range_allocs, 0,
        "Fenwick range() allocated {range_allocs} times"
    );
    assert_eq!(
        range_bytes, 0,
        "Fenwick range() allocated {range_bytes} bytes"
    );

    let (total_allocs, total_bytes, total) = measure_allocs(|| v.get_total_size());
    assert!(total > 0.0);
    assert_eq!(
        total_allocs, 0,
        "Fenwick get_total_size() allocated {total_allocs} times"
    );
    assert_eq!(
        total_bytes, 0,
        "Fenwick get_total_size() allocated {total_bytes} bytes"
    );

    let (meas_allocs, meas_bytes, adj) = measure_allocs(|| v.measure_element(0, 72.0));
    assert!(adj.expect("valid Fenwick measure_element").is_some());
    assert_eq!(
        meas_allocs, 0,
        "Fenwick measure_element(0, 72.0) allocated {meas_allocs} times"
    );
    assert_eq!(
        meas_bytes, 0,
        "Fenwick measure_element(0, 72.0) allocated {meas_bytes} bytes"
    );
}

#[test]
fn compute_virtual_window_allocations_independent_of_total_count() {
    let mut measured = BTreeMap::new();
    for idx in 0..50 {
        measured.insert(idx, 36.0 + ((idx % 7) as f32) * 6.0);
    }

    let cfg_1k = VirtualWindowConfig::new(1_000, 44.0)
        .with_viewport_size(720.0)
        .with_scroll_offset(12_000.0)
        .with_overscan(4)
        .with_measured_sizes(measured.clone());

    let cfg_100k = VirtualWindowConfig::new(100_000, 44.0)
        .with_viewport_size(720.0)
        .with_scroll_offset(120_000.0)
        .with_overscan(4)
        .with_measured_sizes(measured);

    // Warm up allocator / statics.
    let _ = black_box(compute_virtual_window(&cfg_1k));
    let _ = black_box(compute_virtual_window(&cfg_100k));

    let (allocs_1k, bytes_1k, slice_1k) =
        measure_allocs(|| compute_virtual_window(black_box(&cfg_1k)));
    let (allocs_100k, bytes_100k, slice_100k) =
        measure_allocs(|| compute_virtual_window(black_box(&cfg_100k)));

    assert!(!slice_1k.items.is_empty());
    assert!(!slice_100k.items.is_empty());
    assert!(
        allocs_1k > 0 && bytes_1k > 0,
        "CountingAlloc must observe non-zero baseline work (allocs={allocs_1k}, bytes={bytes_1k})"
    );

    let alloc_ratio = allocs_100k as f64 / allocs_1k as f64;
    let byte_ratio = bytes_100k as f64 / bytes_1k as f64;
    assert!(
        alloc_ratio <= 1.2,
        "expected O(M) allocs independent of N: 1k={allocs_1k}, 100k={allocs_100k}, ratio={alloc_ratio:.3}"
    );
    assert!(
        byte_ratio <= 1.2,
        "expected O(M) bytes independent of N: 1k={bytes_1k}, 100k={bytes_100k}, ratio={byte_ratio:.3}"
    );
}

#[test]
fn should_update_virtual_window_skips_virtual_item_key_allocations() {
    let mut measured = BTreeMap::new();
    for idx in 0..50 {
        measured.insert(idx, 36.0 + ((idx % 7) as f32) * 6.0);
    }

    let cfg = VirtualWindowConfig::new(100_000, 44.0)
        .with_viewport_size(720.0)
        .with_scroll_offset(120_000.0)
        .with_overscan(4)
        .with_measured_sizes(measured);

    // Warm up.
    let _ = black_box(should_update_virtual_window(
        &cfg, 120_000.0, 720.0, 120_004.0, 720.0,
    ));

    let (allocs, bytes, changed) = measure_allocs(|| {
        should_update_virtual_window(
            black_box(&cfg),
            black_box(120_000.0),
            black_box(720.0),
            black_box(120_004.0),
            black_box(720.0),
        )
    });
    assert!(!changed);
    assert!(
        allocs <= 15,
        "expected <= 15 allocations in should_update_virtual_window, got {allocs}"
    );
    assert!(
        bytes <= 8 * 1024,
        "expected <= 8 KB in should_update_virtual_window, got {bytes} bytes"
    );

    // Also verify crossing an item boundary reports `changed == true` under the same tight budget.
    let (cross_allocs, cross_bytes, crossed) = measure_allocs(|| {
        should_update_virtual_window(
            black_box(&cfg),
            black_box(120_000.0),
            black_box(720.0),
            black_box(120_500.0),
            black_box(720.0),
        )
    });
    assert!(crossed);
    assert!(cross_allocs <= 15, "crossing scroll allocs={cross_allocs}");
    assert!(
        cross_bytes <= 8 * 1024,
        "crossing scroll bytes={cross_bytes}"
    );
}

#[test]
fn allocation_counter_detects_heap_use() {
    let (allocs, bytes, buf) = measure_allocs(|| Vec::<u8>::with_capacity(black_box(64)));
    assert_eq!(buf.capacity(), 64);
    assert!(
        allocs >= 1 && bytes >= 64,
        "CountingAlloc must observe alloc() and bytes"
    );

    let (zero_allocs, zero_bytes, zbuf) = measure_allocs(|| vec![0u8; black_box(64)]);
    assert_eq!(zbuf.len(), 64);
    assert!(
        zero_allocs >= 1 && zero_bytes >= 64,
        "CountingAlloc must observe alloc_zeroed()"
    );

    let mut grow = Vec::<u8>::with_capacity(8);
    let (reallocs, rbytes, cap) = measure_allocs(|| {
        grow.reserve(black_box(256));
        grow.capacity()
    });
    assert!(cap >= 256);
    assert!(
        reallocs >= 1 && rbytes > 0,
        "CountingAlloc must observe realloc()"
    );
}

/// Brute-force O(N) single-lane prefix-sum oracle used for differential testing.
struct BruteForceOracle {
    count: usize,
    est: f32,
    gap: f32,
    padding_start: f32,
    padding_end: f32,
    scroll_margin: f32,
    overscan: usize,
    viewport_size: f32,
    scroll_offset: f32,
    adjust_scroll: bool,
    measured: HashMap<usize, f32>,
}

impl BruteForceOracle {
    fn layout(&self) -> Vec<(f32, f32, f32)> {
        let mut out = Vec::with_capacity(self.count);
        let base = f64::from(self.padding_start) + f64::from(self.scroll_margin);
        let gap = f64::from(self.gap);
        let mut pos = base;
        for idx in 0..self.count {
            if idx > 0 {
                pos += gap;
            }
            let size = self.measured.get(&idx).copied().unwrap_or(self.est);
            let end = pos + f64::from(size);
            out.push((pos as f32, end as f32, size));
            pos = end;
        }
        out
    }

    fn total_size(&self) -> f32 {
        if self.count == 0 {
            return (self.padding_start + self.padding_end).max(0.0);
        }
        let items = self.layout();
        let end = items[self.count - 1].1;
        (end - self.scroll_margin + self.padding_end).max(0.0)
    }

    fn max_scroll_offset(&self) -> f32 {
        (self.total_size() + self.scroll_margin - self.viewport_size).max(0.0)
    }

    fn clamp_scroll(&mut self) {
        let max_off = self.max_scroll_offset();
        if self.scroll_offset > max_off {
            self.scroll_offset = max_off;
        }
    }

    fn set_scroll_offset(&mut self, offset: f32) {
        self.scroll_offset = offset.clamp(0.0, self.max_scroll_offset());
    }

    fn scroll_to_index(&mut self, index: usize, align: ScrollAlignment) -> f32 {
        let (item_start, item_end, item_size) = self.layout()[index];
        let current = self.scroll_offset;
        let resolved = match align {
            ScrollAlignment::Auto => {
                let starts_before = item_start < current;
                let ends_after = item_end > current + self.viewport_size;
                if (starts_before && ends_after) || (!starts_before && !ends_after) {
                    return current;
                }
                if starts_before {
                    ScrollAlignment::Start
                } else {
                    ScrollAlignment::End
                }
            }
            other => other,
        };
        let raw = match resolved {
            ScrollAlignment::Start => item_start - self.padding_start,
            ScrollAlignment::Center => item_start + item_size * 0.5 - self.viewport_size * 0.5,
            ScrollAlignment::End => item_end - self.viewport_size + self.padding_end,
            ScrollAlignment::Auto => current,
        };
        self.scroll_offset = raw.clamp(0.0, self.max_scroll_offset());
        self.scroll_offset
    }

    fn measure_element(&mut self, index: usize, size: f32) -> Option<f32> {
        let items = self.layout();
        let (prev_start, _, prev_size) = items[index];
        let size_delta = size - prev_size;
        self.measured.insert(index, size);
        if size_delta == 0.0 {
            return None;
        }
        if self.adjust_scroll && prev_start < self.scroll_offset {
            let prev_offset = self.scroll_offset;
            let new_offset = (prev_offset + size_delta).clamp(0.0, self.max_scroll_offset());
            self.scroll_offset = new_offset;
            Some(new_offset)
        } else {
            self.clamp_scroll();
            None
        }
    }

    fn range(&self) -> Option<VirtualRange> {
        if self.count == 0 || self.viewport_size <= 0.0 {
            return None;
        }
        let items = self.layout();
        let s_start = self.scroll_offset;
        let s_end = self.scroll_offset + self.viewport_size;
        let start_index = items
            .iter()
            .position(|&(start, end, _)| !(end < s_start || (end == s_start && start < s_start)))?;
        let end_exclusive = items
            .iter()
            .position(|&(start, _, _)| start >= s_end)
            .unwrap_or(self.count);
        if end_exclusive == 0 || start_index >= end_exclusive {
            return None;
        }
        Some(VirtualRange {
            start_index,
            end_index: end_exclusive - 1,
            overscan: self.overscan,
            count: self.count,
        })
    }

    fn virtual_items(&self) -> Vec<VirtualItem> {
        let Some(r) = self.range() else {
            return Vec::new();
        };
        let items = self.layout();
        let max_idx = self.count - 1;
        let start = r.start_index.min(max_idx).saturating_sub(r.overscan);
        let end = r.end_index.saturating_add(r.overscan).min(max_idx);
        (start..=end)
            .map(|index| {
                let (s, e, size) = items[index];
                VirtualItem {
                    index,
                    key: index.to_string(),
                    start: s,
                    end: e,
                    size,
                    lane: 0,
                }
            })
            .collect()
    }
}

fn assert_matches_oracle(v: &mut Virtualizer, oracle: &BruteForceOracle, ctx: &str) {
    assert!(
        (v.get_total_size() - oracle.total_size()).abs() <= 1e-2,
        "{ctx}: total_size mismatch: got={}, expected={}",
        v.get_total_size(),
        oracle.total_size()
    );
    assert!(
        (v.scroll_offset() - oracle.scroll_offset).abs() <= 1e-2,
        "{ctx}: scroll_offset mismatch: got={}, expected={}",
        v.scroll_offset(),
        oracle.scroll_offset
    );
    assert_eq!(v.range(), oracle.range(), "{ctx}: range mismatch");
    let got_items = v.get_virtual_items();
    let exp_items = oracle.virtual_items();
    assert_eq!(
        got_items.len(),
        exp_items.len(),
        "{ctx}: item count mismatch"
    );
    for (g, e) in got_items.iter().zip(exp_items.iter()) {
        assert_eq!(g.index, e.index, "{ctx}: index mismatch");
        assert_eq!(g.size, e.size, "{ctx}: size mismatch at {}", g.index);
        assert!(
            (g.start - e.start).abs() <= 1e-2 && (g.end - e.end).abs() <= 1e-2,
            "{ctx}: geometry mismatch at {}: got=[{}, {}], expected=[{}, {}]",
            g.index,
            g.start,
            g.end,
            e.start,
            e.end
        );
    }
}

#[test]
fn sparse_and_fenwick_match_exact_reference_layout() {
    // 1. Test non-zero padding, scroll_margin, gap, zero-size items, sparse -> Fenwick -> shrink -> grow.
    let configs = [
        (
            1_200, 32.0_f32, 6.0_f32, 14.0_f32, 22.0_f32, 40.0_f32, 300.0_f32, 2usize,
        ),
        (800, 0.0, 0.0, 8.0, 12.0, 16.0, 200.0, 1),
        (900, 24.0, 0.0, 0.0, 0.0, 0.0, 180.0, 0),
    ];

    for (cfg_idx, &(count, est, gap, pad_s, pad_e, margin, vp, overscan)) in
        configs.iter().enumerate()
    {
        let opts = VirtualizerOptions::new(count, SizeEstimator::fixed(est))
            .with_gap(gap)
            .with_padding(pad_s, pad_e)
            .with_scroll_margin(margin)
            .with_viewport_size(vp)
            .with_overscan(overscan);
        let mut v = Virtualizer::new(opts).expect("valid opts");
        v.set_scroll_offset(250.0).expect("valid offset");
        let mut oracle = BruteForceOracle {
            count,
            est,
            gap,
            padding_start: pad_s,
            padding_end: pad_e,
            scroll_margin: margin,
            overscan,
            viewport_size: vp,
            scroll_offset: 0.0,
            adjust_scroll: true,
            measured: HashMap::new(),
        };
        oracle.set_scroll_offset(250.0);
        assert_matches_oracle(&mut v, &oracle, &format!("cfg{cfg_idx}:init"));

        // Deterministic PRNG for fuzzing measurements across before/inside/after viewport.
        let mut rng = 0x9E37_79B9_7F4A_7C15_u64 ^ (cfg_idx as u64 + 1);
        let mut next_u64 = || -> u64 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        // Measure 650 items (crossing SPARSE_DELTA_THRESHOLD=512 into Fenwick), including zero-size items.
        for step in 0..650 {
            let idx = (next_u64() as usize) % count;
            let new_size = match step % 11 {
                0 => 0.0,
                1 => est,
                _ => ((next_u64() % 120) + 1) as f32,
            };
            let v_adj = v.measure_element(idx, new_size).expect("valid measure");
            let o_adj = oracle.measure_element(idx, new_size);
            assert_eq!(
                v_adj.map(|a| a.new_offset),
                o_adj,
                "cfg{cfg_idx} step {step}: scroll adjustment mismatch"
            );

            if step % 25 == 0 {
                let target_off = ((next_u64() % 20_000) as f32) * 0.5;
                v.set_scroll_offset(target_off).expect("valid offset");
                oracle.set_scroll_offset(target_off);
                assert_matches_oracle(&mut v, &oracle, &format!("cfg{cfg_idx}:step{step}"));
            }
        }

        // Test scroll_to_index across alignments in Fenwick mode against independent oracle math.
        for align in [
            ScrollAlignment::Start,
            ScrollAlignment::Center,
            ScrollAlignment::End,
            ScrollAlignment::Auto,
        ] {
            let target_idx = (count / 2).min(count - 1);
            let res = v
                .scroll_to_index(target_idx, ScrollToOptions::new(align, Default::default()))
                .expect("scroll_to_index");
            let expected_offset = oracle.scroll_to_index(target_idx, align);
            assert!(
                (res.offset - expected_offset).abs() <= 1e-2,
                "cfg{cfg_idx}:scroll_to_{align:?}: offset mismatch: got={}, expected={expected_offset}",
                res.offset
            );
            assert_matches_oracle(
                &mut v,
                &oracle,
                &format!("cfg{cfg_idx}:scroll_to_{align:?}"),
            );
        }

        // Shrink count (demoting Fenwick -> Sparse if <= 512) and verify exact layout.
        let shrunk = count / 3;
        v.set_count(shrunk);
        oracle.count = shrunk;
        oracle.measured.retain(|&idx, _| idx < shrunk);
        oracle.clamp_scroll();
        assert_matches_oracle(&mut v, &oracle, &format!("cfg{cfg_idx}:shrunk"));

        // Grow count back and measure additional items.
        let grown = count + 200;
        v.set_count(grown);
        oracle.count = grown;
        assert_matches_oracle(&mut v, &oracle, &format!("cfg{cfg_idx}:grown"));
        for i in 0..10 {
            let idx = shrunk + i * 5;
            v.measure_element(idx, 77.0)
                .expect("valid measure after grow");
            oracle.measure_element(idx, 77.0);
        }
        assert_matches_oracle(&mut v, &oracle, &format!("cfg{cfg_idx}:grown_measured"));

        // Reset via measure() returns to uniform layout.
        v.measure();
        oracle.measured.clear();
        oracle.clamp_scroll();
        assert_matches_oracle(&mut v, &oracle, &format!("cfg{cfg_idx}:reset"));
    }
}

#[test]
fn fenwick_sparse_transitions_preserve_measurements_and_skip_redundant_rebuilds() {
    let base_opts = |count: usize, est: f32, viewport: f32| {
        VirtualizerOptions::new(count, SizeEstimator::fixed(est))
            .with_gap(4.0)
            .with_padding(8.0, 12.0)
            .with_viewport_size(viewport)
            .with_overscan(2)
    };

    let mut v = Virtualizer::new(base_opts(1_000, 40.0, 320.0)).expect("valid opts");
    let mut oracle = BruteForceOracle {
        count: 1_000,
        est: 40.0,
        gap: 4.0,
        padding_start: 8.0,
        padding_end: 12.0,
        scroll_margin: 0.0,
        overscan: 2,
        viewport_size: 320.0,
        scroll_offset: 0.0,
        adjust_scroll: true,
        measured: HashMap::new(),
    };

    // Promote Empty -> Sparse -> Fenwick (> 512 measured items).
    for idx in 0..600 {
        let size = 30.0 + ((idx % 9) as f32) * 7.0;
        v.measure_element(idx, size).expect("valid measure");
        oracle.measure_element(idx, size);
    }
    assert_matches_oracle(&mut v, &oracle, "fenwick_init");

    // Same-count / same-estimate set_options in Fenwick mode must not rebuild the BIT.
    let updated_opts = base_opts(1_000, 40.0, 480.0);
    let (allocs, bytes, res) = measure_allocs(|| v.set_options(updated_opts));
    res.expect("valid same-count set_options");
    assert_eq!(
        allocs, 0,
        "set_options with unchanged count/estimate must not rebuild Fenwick BIT (bytes={bytes})"
    );
    oracle.viewport_size = 480.0;
    oracle.clamp_scroll();
    assert_matches_oracle(&mut v, &oracle, "fenwick_same_count_set_options");

    // Demote Fenwick -> Sparse via shrink, then shrink again inside Sparse, then change estimate.
    // Previously stale entries in measured_sizes survived demotion and caused resurrect/OOB panic.
    v.set_count(300);
    oracle.count = 300;
    oracle.measured.retain(|&idx, _| idx < 300);
    oracle.clamp_scroll();
    assert_matches_oracle(&mut v, &oracle, "demote_to_sparse_300");

    v.set_count(100);
    oracle.count = 100;
    oracle.measured.retain(|&idx, _| idx < 100);
    oracle.clamp_scroll();
    assert_matches_oracle(&mut v, &oracle, "shrink_inside_sparse_100");

    v.set_options(base_opts(100, 55.0, 480.0))
        .expect("change estimate after double shrink");
    oracle.est = 55.0;
    oracle.clamp_scroll();
    assert_matches_oracle(&mut v, &oracle, "change_est_after_double_shrink");

    // Grow back and re-promote Sparse -> Fenwick; indices 100..300 must remain unmeasured (55.0).
    v.set_count(1_000);
    oracle.count = 1_000;
    assert_matches_oracle(&mut v, &oracle, "grow_after_double_shrink");
    for idx in 400..900 {
        let size = 62.0 + ((idx % 5) as f32) * 3.0;
        v.measure_element(idx, size).expect("repromote measure");
        oracle.measure_element(idx, size);
    }
    assert_matches_oracle(&mut v, &oracle, "repromoted_fenwick");

    // Transition Fenwick -> multi-lane -> back to single-lane fixed with smaller count & new est.
    v.set_options(base_opts(1_000, 55.0, 480.0).with_lanes(2))
        .expect("to multi-lane");
    let _ = black_box(v.get_total_size());
    v.set_options(base_opts(250, 48.0, 320.0))
        .expect("back to single-lane fixed");
    oracle.count = 250;
    oracle.est = 48.0;
    oracle.viewport_size = 320.0;
    oracle.measured.retain(|&idx, _| idx < 250);
    oracle.clamp_scroll();
    assert_matches_oracle(&mut v, &oracle, "roundtrip_multilane_to_fixed");
}

#[test]
fn uniform_window_and_steady_state_helpers_are_strictly_zero_alloc() {
    use draki_plugin_virtual::{
        VirtualItemSizeCache, compute_scroll_offset_for_index, compute_uniform_window,
        is_virtual_end_reached, visible_index_bounds,
    };

    let cfg = VirtualWindowConfig::new(100_000, 40.0)
        .with_viewport_size(600.0)
        .with_scroll_offset(200_000.0)
        .with_overscan(2);

    // Warm up statics.
    let _ = black_box(compute_uniform_window(&cfg));
    let _ = black_box(visible_index_bounds(&cfg));
    let _ = black_box(should_update_virtual_window(
        &cfg, 200_000.0, 600.0, 200_010.0, 600.0,
    ));

    let (u_allocs, u_bytes, u_slice) =
        measure_allocs(|| compute_uniform_window(black_box(&cfg)).expect("uniform slice"));
    assert_eq!(u_slice.range(), 4_998..5_017);
    assert_eq!(u_slice.visible_range(), 5_000..5_015);
    assert_eq!(u_allocs, 0, "compute_uniform_window allocated {u_allocs}");
    assert_eq!(u_bytes, 0, "compute_uniform_window allocated {u_bytes} B");

    let (b_allocs, b_bytes, bounds) = measure_allocs(|| visible_index_bounds(black_box(&cfg)));
    assert_eq!(bounds, Some((4_998, 5_016)));
    assert_eq!(b_allocs, 0, "visible_index_bounds allocated {b_allocs}");
    assert_eq!(b_bytes, 0, "visible_index_bounds allocated {b_bytes} B");

    let (su_allocs, su_bytes, same_win) = measure_allocs(|| {
        should_update_virtual_window(
            black_box(&cfg),
            black_box(200_001.0),
            black_box(600.0),
            black_box(200_015.0),
            black_box(600.0),
        )
    });
    assert!(!same_win);
    assert_eq!(
        su_allocs, 0,
        "uniform should_update_virtual_window allocated {su_allocs}"
    );
    assert_eq!(
        su_bytes, 0,
        "uniform should_update_virtual_window allocated {su_bytes} B"
    );

    let (sc_allocs, sc_bytes, crossed) = measure_allocs(|| {
        should_update_virtual_window(
            black_box(&cfg),
            black_box(200_000.0),
            black_box(600.0),
            black_box(200_045.0),
            black_box(600.0),
        )
    });
    assert!(crossed);
    assert_eq!(sc_allocs, 0, "uniform crossing check allocated {sc_allocs}");
    assert_eq!(sc_bytes, 0, "uniform crossing check allocated {sc_bytes} B");

    let (idx_allocs, idx_bytes, target_off) = measure_allocs(|| {
        compute_scroll_offset_for_index(
            black_box(&cfg),
            black_box(999_999),
            black_box(ScrollAlignment::End),
        )
    });
    assert_eq!(target_off, Some(100_000.0 * 40.0 - 600.0));
    assert_eq!(
        idx_allocs, 0,
        "compute_scroll_offset_for_index allocated {idx_allocs}"
    );
    assert_eq!(
        idx_bytes, 0,
        "compute_scroll_offset_for_index allocated {idx_bytes} B"
    );

    let (end_allocs, end_bytes, reached) =
        measure_allocs(|| is_virtual_end_reached(black_box(&cfg), black_box(1)));
    assert!(!reached);
    assert_eq!(
        end_allocs, 0,
        "is_virtual_end_reached allocated {end_allocs}"
    );
    assert_eq!(
        end_bytes, 0,
        "is_virtual_end_reached allocated {end_bytes} B"
    );

    // Steady-state VirtualItemSizeCache::retain_in_bounds is O(1) and zero-alloc.
    let mut cache = VirtualItemSizeCache::new();
    for idx in 0..64 {
        cache.record(idx * 3, 48.0);
    }
    let (ret_allocs, ret_bytes, ()) = measure_allocs(|| cache.retain_in_bounds(black_box(1_000)));
    assert_eq!(cache.len(), 64);
    assert_eq!(ret_allocs, 0);
    assert_eq!(ret_bytes, 0);
}

#[test]
fn virtual_controller_recovers_cleanly_from_poisoned_mutex() {
    use draki_plugin_virtual::VirtualController;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let controller = VirtualController::new();
    controller
        .register(
            "feed",
            VirtualizerOptions::new(100, SizeEstimator::fixed(40.0)).with_viewport_size(200.0),
        )
        .expect("register feed");

    // Poison internal mutex by panicking inside a custom RangeExtractor while holding with_instance_mut!
    struct PanickingExtractor;
    impl draki_plugin_virtual::RangeExtractor for PanickingExtractor {
        fn extract(&self, _range: VirtualRange) -> Vec<usize> {
            panic!("intentional poison inside VirtualController lock");
        }
    }

    // Register an instance with PanickingExtractor and trigger virtual_items() under catch_unwind.
    controller
        .register(
            "poisoner",
            VirtualizerOptions::new(10, SizeEstimator::fixed(40.0))
                .with_viewport_size(120.0)
                .with_range_extractor(std::sync::Arc::new(PanickingExtractor)),
        )
        .expect("register poisoner");
    let poisoned = catch_unwind(AssertUnwindSafe(|| {
        let _ = controller.virtual_items("poisoner");
    }));
    assert!(poisoned.is_err());

    // Subsequent calls on VirtualController must recover via lock_or_recover instead of panicking!
    assert!(controller.contains("feed"));
    assert_eq!(
        controller.ids(),
        vec!["feed".to_string(), "poisoner".to_string()]
    );
    assert_eq!(controller.total_size("feed").expect("total_size"), 4_000.0);
    controller
        .unregister("poisoner")
        .expect("unregister poisoner");
    assert!(!controller.contains("poisoner"));
}
