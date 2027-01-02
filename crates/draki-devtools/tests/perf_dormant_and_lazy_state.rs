//! Bounded allocation, lazy state-debug consumer gating, and secret password redaction tests
//! (`PERF-P0-1`, `PERF-P1-1`, and `<Input secure>` recorder masking).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use draki_devtools::{
    DevToolsCommand, DevToolsHub, LiveWindowInfo, MAX_LAZY_STATE_DEBUG_BYTES,
    REDACTED_SECRET_INPUT, RecordedInputKind, RecorderConfig, redact_masked_key_event,
    redact_masked_key_up,
};

struct CountingAlloc;

thread_local! {
    static COUNTING_ACTIVE: Cell<bool> = const { Cell::new(false) };
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: Delegates directly to `std::alloc::System` while tracking thread-local allocations.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = COUNTING_ACTIVE.try_with(|active| {
            if active.get() {
                let _ = ALLOC_COUNT.try_with(|c| c.set(c.get().saturating_add(1)));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = COUNTING_ACTIVE.try_with(|active| {
            if active.get() {
                let _ = ALLOC_COUNT.try_with(|c| c.set(c.get().saturating_add(1)));
            }
        });
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn measure_thread_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    struct ResetGuard;
    impl Drop for ResetGuard {
        fn drop(&mut self) {
            let _ = COUNTING_ACTIVE.try_with(|a| a.set(false));
        }
    }

    ALLOC_COUNT.with(|c| c.set(0));
    COUNTING_ACTIVE.with(|a| a.set(true));
    let _guard = ResetGuard;
    let out = f();
    COUNTING_ACTIVE.with(|a| a.set(false));
    let count = ALLOC_COUNT.with(Cell::get);
    (out, count)
}

#[test]
fn dormant_hub_boot_avoids_eager_channels_and_stays_within_tight_alloc_budget() {
    // Warm up OnceLock/atomic IDs once before measuring steady dormant construction.
    let _warmup = DevToolsHub::with_build_id("gpui", "Warmup", 0x1);

    let (hub, allocs) = measure_thread_allocs(|| {
        DevToolsHub::with_build_id("gpui", "Dormant Studio", 0xfeed_face_cafe_beef)
    });

    println!("perf_dormant_and_lazy_state: DevToolsHub::with_build_id allocs={allocs}");
    assert!(!hub.is_active());
    assert!(!hub.has_state_debug_consumers());
    assert!(!hub.has_pending_commands());
    assert_eq!(hub.live_nodes_lock_count(), 0);
    // No flume ring buffer, no RouterSnapshot strings, no manifest JSON map, no FrameEncoder thread;
    // on macOS std::sync::{Mutex, RwLock, Condvar} boxes OS pthread primitives (~14 small blocks total).
    assert!(
        allocs <= 20,
        "dormant DevToolsHub::with_build_id allocated {allocs} heap blocks (budget <= 20)"
    );
}

#[test]
fn lazy_state_debug_incurs_zero_formatting_without_consumers_and_caps_at_64kib() {
    let hub = DevToolsHub::with_build_id("gpui", "Lazy State App", 0x1111_2222_3333_4444);
    let format_calls = Arc::new(AtomicUsize::new(0));
    let win_format_calls = Arc::new(AtomicUsize::new(0));

    // Warm up first state update.
    {
        let fc = Arc::clone(&format_calls);
        hub.update_state_lazy(move || {
            fc.fetch_add(1, Ordering::SeqCst);
            (
                "PageState { count: 0 }".to_string(),
                String::new(),
                String::new(),
            )
        });
    }
    assert_eq!(
        format_calls.load(Ordering::SeqCst),
        0,
        "lazy state closure must NOT execute when no state-debug consumer is attached"
    );

    // 100 normal user interactions with zero state-debug consumers: 0 `{:#?}` formatting calls!
    let mut steady_allocs = 0usize;
    for step in 1..=100usize {
        let fc = Arc::clone(&format_calls);
        let ((), allocs) = measure_thread_allocs(|| {
            hub.update_state_lazy(move || {
                fc.fetch_add(1, Ordering::SeqCst);
                (
                    format!("PageState {{ step: {step} }}"),
                    "RootLayout { open: true }".to_string(),
                    "sidebar: SlotState {}".to_string(),
                )
            });
        });
        // Closure Arc allocation is 1 per update (vs multi-KiB `{:#?}` tree formatting).
        if step > 1 {
            steady_allocs += allocs;
        }
    }
    assert_eq!(format_calls.load(Ordering::SeqCst), 0);
    assert!(
        steady_allocs <= 105,
        "expected at most 1 small closure Arc per update, got {steady_allocs} across 99 updates"
    );

    // Also verify lazy per-window state formatting stays dormant until inspected.
    let win_info = LiveWindowInfo {
        label: "main".to_string(),
        title: "Lazy State App".to_string(),
        route: "/dashboard".to_string(),
        focused: true,
        visible: true,
        viewport_width: 1280.0,
        viewport_height: 800.0,
        frame_seq: 0,
        page_state_debug: String::new(),
    };
    {
        let wfc = Arc::clone(&win_format_calls);
        hub.upsert_window_info_lazy(win_info, move || {
            wfc.fetch_add(1, Ordering::SeqCst);
            "WindowPageState { step: 100 }".to_string()
        });
    }
    assert_eq!(win_format_calls.load(Ordering::SeqCst), 0);

    // Attaching a StateApi consumer materializes state debug ONCE per generation and caches it.
    let consumer = hub.register_state_debug_consumer();
    assert!(hub.has_state_debug_consumers());

    let snap1 = hub.snapshot();
    assert_eq!(snap1.page_state_debug, "PageState { step: 100 }");
    assert_eq!(snap1.layouts_state_debug, "RootLayout { open: true }");
    assert_eq!(snap1.slots_state_debug, "sidebar: SlotState {}");
    assert_eq!(format_calls.load(Ordering::SeqCst), 1);

    // Second snapshot at the same generation reuses the cached debug output without re-formatting.
    let snap2 = hub.snapshot();
    assert_eq!(snap2.page_state_debug, "PageState { step: 100 }");
    assert_eq!(format_calls.load(Ordering::SeqCst), 1);

    let live_wins = hub.live_windows();
    assert_eq!(live_wins.windows.len(), 1);
    assert_eq!(
        live_wins.windows[0].page_state_debug,
        "WindowPageState { step: 100 }"
    );
    assert_eq!(win_format_calls.load(Ordering::SeqCst), 1);

    // Verify 64 KiB cap truncates huge `{:#?}` dumps cleanly on UTF-8 char boundaries.
    hub.update_state_lazy(|| {
        let oversized = "🦀".repeat(MAX_LAZY_STATE_DEBUG_BYTES); // 256 KiB of 4-byte UTF-8 chars
        (oversized, String::new(), String::new())
    });
    let capped_snap = hub.snapshot();
    assert!(
        capped_snap.page_state_debug.len() <= MAX_LAZY_STATE_DEBUG_BYTES,
        "expected capped state debug <= {} bytes, got {}",
        MAX_LAZY_STATE_DEBUG_BYTES,
        capped_snap.page_state_debug.len()
    );
    assert!(
        capped_snap
            .page_state_debug
            .ends_with("… [truncated to 64 KiB]")
    );

    // Dropping the consumer guard returns the hub to zero-formatting fast path.
    drop(consumer);
    assert!(!hub.has_state_debug_consumers());
    let post_drop_calls = Arc::new(AtomicUsize::new(0));
    {
        let pdc = Arc::clone(&post_drop_calls);
        hub.update_state_lazy(move || {
            pdc.fetch_add(1, Ordering::SeqCst);
            ("ignored".to_string(), String::new(), String::new())
        });
    }
    assert_eq!(post_drop_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn dispatch_command_tracked_applies_without_eager_snapshot_and_redacts_secret_passwords() {
    let hub = DevToolsHub::with_build_id("gpui", "Security & Control", 0xabcd_ef01);

    // `dispatch_command_tracked` returns `Ok((cmd_id, frame_seq_before))` directly without
    // building an eager `DevToolsSnapshot` before `await_frame` settles.
    let (cmd_id, frame_seq_before) = hub
        .dispatch_command_tracked(DevToolsCommand::ToggleLayoutExplain { enabled: true })
        .expect("dispatch ToggleLayoutExplain");
    assert!(cmd_id >= 1);
    assert_eq!(frame_seq_before, 0);
    assert!(hub.layout_explain());

    // Password redaction rules:
    // 1. Modifier-only presses (e.g. Shift) return None so uppercase positions are never leaked.
    assert_eq!(
        redact_masked_key_event("Shift", &["Shift".to_string()], None),
        None
    );
    assert_eq!(redact_masked_key_up("Shift"), None);

    // 2. Navigation keys without shortcut modifiers (`Enter`, `Tab`, `Escape`) are preserved.
    assert_eq!(
        redact_masked_key_event("Enter", &[], None),
        Some(("Enter".to_string(), Vec::new()))
    );
    assert_eq!(
        redact_masked_key_event("Tab", &[], None),
        Some(("Tab".to_string(), Vec::new()))
    );
    assert_eq!(
        redact_masked_key_event("Escape", &[], None),
        Some(("Escape".to_string(), Vec::new()))
    );

    // 3. Every character key, Space, Backspace, Delete, clipboard chord (`Cmd+V`), and multi-char
    //    `InsertText` payload (`"s3cr3t-pw"`) redacts to `("••••", [])`.
    for (key, mods, text) in [
        ("s", vec![], Some("s")),
        ("S", vec!["Shift".to_string()], Some("S")),
        ("3", vec![], Some("3")),
        ("space", vec![], Some(" ")),
        ("backspace", vec![], None),
        ("v", vec!["Cmd".to_string()], None),
        ("s3cr3t-pw", vec![], Some("s3cr3t-pw")),
    ] {
        assert_eq!(
            redact_masked_key_event(key, &mods, text),
            Some((REDACTED_SECRET_INPUT.to_string(), Vec::new())),
            "failed to redact ({key}, {mods:?}, {text:?})"
        );
    }

    // 4. End-to-end RecorderStore coalesces consecutive `"••••"` badges in HUD and scrubs trace JSON.
    hub.start_recording(RecorderConfig {
        fps: 30,
        show_overlay: true,
        ..Default::default()
    });
    hub.set_focused_input_masked(true);
    assert!(hub.is_focused_input_masked());

    for ch in ["s", "3", "c", "r", "3", "t", "-", "p", "w"] {
        let (rk, rm) =
            redact_masked_key_event(ch, &[], Some(ch)).expect("redacted password key_down");
        hub.record_key_down(rk, rm);
        if let Some(up) = redact_masked_key_up(ch) {
            hub.record_key_up(up);
        }
    }
    let (enter_k, enter_m) = redact_masked_key_event("Enter", &[], None).expect("enter preserved");
    hub.record_key_down(enter_k, enter_m);

    let overlay = hub.live_pointer_overlay();
    let hud: Vec<&str> = overlay
        .recent_keys
        .iter()
        .map(|b| b.label.as_str())
        .collect();
    assert_eq!(
        hud,
        vec![REDACTED_SECRET_INPUT, "Enter"],
        "consecutive redacted password characters must coalesce into a single `••••` HUD pill"
    );

    let trace = hub.export_trace_bundle();
    let trace_json = serde_json::to_string(&trace).expect("serialize trace bundle");
    assert!(!trace_json.contains("s3cr3t"));
    assert!(trace.events.iter().any(|ev| matches!(
        &ev.event,
        RecordedInputKind::KeyDown { key, modifiers }
            if key == REDACTED_SECRET_INPUT && modifiers.is_empty()
    )));
}
