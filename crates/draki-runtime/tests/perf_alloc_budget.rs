//! Deterministic thread-local allocation budget guardrails for `draki-runtime` hot paths.

use std::alloc::{GlobalAlloc, Layout, System};
use std::borrow::Cow;
use std::cell::Cell;
use std::fmt::Write as _;
use std::hint::black_box;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use draki_runtime::router::{is_canonical_pathname, normalize_pathname, normalize_pathname_cow};
use draki_runtime::{
    AppLifecycle, EngineKind, KeyCode, Location, Router, Shortcut, ShortcutModifiers,
    ShortcutParseError, SystemEvent, SystemEventListener, TargetPlatform, ThemeMode,
    extract_plugin_correlation_id,
};

struct CountingAlloc;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

fn bump() {
    let _ = ALLOCS.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: forwards every allocation call verbatim to `System`; bookkeeping only mutates
// a `const`-initialized thread-local `Cell` without allocating.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: layout contract forwarded unchanged to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: layout contract forwarded unchanged to `System`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump();
        // SAFETY: pointer and layout originated from `System` via this allocator.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: pointer and layout originated from `System` via this allocator.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn allocs_during<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = ALLOCS.with(Cell::get);
    let out = black_box(f());
    let after = ALLOCS.with(Cell::get);
    (out, after - before)
}

#[test]
fn allocation_counter_detects_heap_use() {
    let (buf, allocs) = allocs_during(|| Vec::<u8>::with_capacity(black_box(32)));
    assert_eq!(buf.capacity(), 32);
    assert!(
        allocs >= 1,
        "CountingAlloc failed to observe heap allocation"
    );
}

#[test]
fn location_starts_with_canonical_zero_alloc() {
    let loc = Location::parse("/settings/profile/security");
    let cases: &[(&str, bool)] = &[
        ("/", true),
        ("/settings", true),
        ("/settings/profile", true),
        ("/settings/profile/security", true),
        ("/set", false),
        ("/settings/prof", false),
        ("/settings/profile/security/extra", false),
        ("/dashboard", false),
    ];

    let (matches, allocs) = allocs_during(|| {
        let mut matched = 0usize;
        for idx in 0..100 {
            let (prefix, expected) = cases[idx % cases.len()];
            let got = black_box(&loc).starts_with(black_box(prefix));
            assert_eq!(got, expected, "starts_with({prefix:?})");
            if got {
                matched += 1;
            }
        }
        matched
    });

    assert_eq!(matches, 52);
    assert_eq!(
        allocs, 0,
        "canonical Location::starts_with allocated {allocs}x"
    );
}

#[test]
fn normalize_pathname_canonical_single_alloc() {
    let canonical_cases = [
        "/",
        "/settings/profile/security",
        "/admin/.hidden",
        "/docs/v1..v2",
        "/caf\u{00E9}/\u{7528}\u{6237}",
    ];

    for path in canonical_cases {
        assert!(is_canonical_pathname(path), "expected canonical: {path:?}");
        let (normalized, allocs) = allocs_during(|| normalize_pathname(black_box(path)));
        assert_eq!(normalized, path);
        assert_eq!(
            allocs, 1,
            "normalize_pathname({path:?}) allocated {allocs}x (expected 1)"
        );
    }

    let dirty_cases = [
        ("/a/b/../c//d/%2e%2e/e/", "/a/c/e"),
        ("  \\public\\..\\admin%2fusers/  ", "/admin/users"),
        ("/public/%2\te%2e/admin", "/admin"),
    ];
    for (dirty, expected) in dirty_cases {
        assert!(
            !is_canonical_pathname(dirty),
            "expected non-canonical: {dirty:?}"
        );
        let (normalized, allocs) = allocs_during(|| normalize_pathname(black_box(dirty)));
        assert_eq!(normalized, expected);
        assert_eq!(
            allocs, 1,
            "dirty normalize_pathname({dirty:?}) allocated {allocs}x (expected 1)"
        );
    }
}

#[test]
fn location_to_url_single_exact_alloc() {
    let loc = Location::parse("/settings/general?b=2&a=1&flag#top");
    let (url, allocs) = allocs_during(|| black_box(&loc).to_url());
    assert_eq!(url, "/settings/general?a=1&b=2&flag#top");
    assert_eq!(
        allocs, 1,
        "Location::to_url allocated {allocs}x (expected 1)"
    );

    let plain = Location::parse("/settings/general");
    let (plain_url, plain_allocs) = allocs_during(|| black_box(&plain).to_url());
    assert_eq!(plain_url, "/settings/general");
    assert_eq!(
        plain_allocs, 1,
        "plain Location::to_url allocated {plain_allocs}x"
    );
}

#[test]
fn location_normalized_canonical_zero_alloc() {
    let canonical_paths = ["/", "/settings/profile", "/foo/.hidden", "/a..b"];
    for path in canonical_paths {
        let (cow, allocs) = allocs_during(|| normalize_pathname_cow(black_box(path)));
        assert!(matches!(cow, Cow::Borrowed(s) if s == path));
        assert_eq!(
            allocs, 0,
            "normalize_pathname_cow({path:?}) allocated {allocs}x"
        );
    }

    let (trimmed_cow, trimmed_allocs) =
        allocs_during(|| normalize_pathname_cow(black_box("  /settings/profile  ")));
    assert!(matches!(trimmed_cow, Cow::Borrowed("/settings/profile")));
    assert_eq!(trimmed_allocs, 0);

    // Exercise `Location::normalized` through `Router::replace` and deduplicating `Router::push`
    // on pre-built canonical `Location` values so the history vector never reallocates.
    let mut router = Router::new(Location::parse("/home"));
    let target = Location::parse("/settings/profile");
    let duplicate = Location::parse("/settings/profile");

    let (replaced, replace_allocs) = allocs_during(|| router.replace(black_box(target)));
    assert!(replaced);
    assert_eq!(router.pathname(), "/settings/profile");
    assert_eq!(
        replace_allocs, 0,
        "Router::replace with canonical Location allocated {replace_allocs}x"
    );

    let (pushed_dup, push_dup_allocs) = allocs_during(|| router.push(black_box(duplicate)));
    assert!(!pushed_dup);
    assert_eq!(
        push_dup_allocs, 0,
        "Router::push duplicate canonical Location allocated {push_dup_allocs}x"
    );
}

#[test]
fn keycode_parse_token_zero_alloc() {
    let cases: &[(&str, Option<KeyCode>)] = &[
        ("a", Some(KeyCode::KeyA)),
        ("K", Some(KeyCode::KeyK)),
        ("keyz", Some(KeyCode::KeyZ)),
        ("0", Some(KeyCode::Digit0)),
        ("Digit9", Some(KeyCode::Digit9)),
        ("f1", Some(KeyCode::F1)),
        ("F12", Some(KeyCode::F12)),
        ("BracketRight", Some(KeyCode::BracketRight)),
        ("  Enter  ", Some(KeyCode::Enter)),
        (" ", Some(KeyCode::Space)),
        ("  ", None),
        ("", None),
        ("UnknownKey", None),
        ("TokenLongerThanSixteenBytes", None),
    ];

    for &(token, expected) in cases {
        let (parsed, allocs) = allocs_during(|| KeyCode::parse_token(black_box(token)));
        assert_eq!(parsed, expected, "KeyCode::parse_token({token:?})");
        assert_eq!(
            allocs, 0,
            "KeyCode::parse_token({token:?}) allocated {allocs}x"
        );
    }
}

#[test]
fn shortcut_parse_valid_zero_alloc() {
    let cases: &[(&str, TargetPlatform, Shortcut)] = &[
        (
            "CmdOrCtrl+Shift+K",
            TargetPlatform::Macos,
            Shortcut::new(
                ShortcutModifiers::META.union(ShortcutModifiers::SHIFT),
                KeyCode::KeyK,
            ),
        ),
        (
            "CmdOrCtrl+Shift+K",
            TargetPlatform::Linux,
            Shortcut::new(
                ShortcutModifiers::CONTROL.union(ShortcutModifiers::SHIFT),
                KeyCode::KeyK,
            ),
        ),
        (
            "CommandOrControl+Alt+BracketRight",
            TargetPlatform::Macos,
            Shortcut::new(
                ShortcutModifiers::META.union(ShortcutModifiers::ALT),
                KeyCode::BracketRight,
            ),
        ),
        (
            "Alt+ArrowLeft",
            TargetPlatform::Windows,
            Shortcut::new(ShortcutModifiers::ALT, KeyCode::ArrowLeft),
        ),
        (
            "Escape",
            TargetPlatform::Macos,
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Escape),
        ),
    ];

    for &(raw, platform, expected) in cases {
        let (parsed, allocs) =
            allocs_during(|| Shortcut::parse_for_platform(black_box(raw), black_box(platform)));
        assert_eq!(
            parsed,
            Ok(expected),
            "Shortcut::parse_for_platform({raw:?}, {platform:?})"
        );
        assert_eq!(
            allocs, 0,
            "Shortcut::parse_for_platform({raw:?}, {platform:?}) allocated {allocs}x"
        );
    }

    for empty in ["", "   "] {
        let (err, allocs) = allocs_during(|| {
            Shortcut::parse_for_platform(black_box(empty), black_box(TargetPlatform::Macos))
        });
        assert_eq!(err, Err(ShortcutParseError::EmptyShortcut));
        assert_eq!(allocs, 0, "EmptyShortcut parse allocated {allocs}x");
    }
}

#[test]
fn shortcut_display_into_buffer_zero_alloc() {
    let cases: &[(Shortcut, &str)] = &[
        (
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Escape),
            "Escape",
        ),
        (
            Shortcut::new(
                ShortcutModifiers::META.union(ShortcutModifiers::SHIFT),
                KeyCode::KeyK,
            ),
            "Meta+Shift+K",
        ),
        (
            Shortcut::new(
                ShortcutModifiers::META
                    .union(ShortcutModifiers::CONTROL)
                    .union(ShortcutModifiers::ALT)
                    .union(ShortcutModifiers::SHIFT),
                KeyCode::Slash,
            ),
            "Meta+Ctrl+Alt+Shift+/",
        ),
    ];

    let mut preallocated = String::with_capacity(64);
    for &(shortcut, expected) in cases {
        preallocated.clear();
        let (res, allocs) = allocs_during(|| write!(&mut preallocated, "{}", black_box(shortcut)));
        assert!(res.is_ok());
        assert_eq!(preallocated, expected);
        assert_eq!(
            allocs, 0,
            "Display for {expected:?} into preallocated String allocated {allocs}x"
        );
    }
}

#[test]
fn extract_plugin_correlation_id_budget() {
    let hit_cases: &[(&str, &str)] = &[
        (
            r#"{"method":"clipboard.read","nested":{"correlationId":"ignored"},"correlationId":"req-42-abc-999","payload":{"text":"hello"}}"#,
            "req-42-abc-999",
        ),
        (r#"{"other":"skip","request_id":"a\"b\\c"}"#, "a\"b\\c"),
        (r#"{"flag":true,"correlation_id":98765}"#, "98765"),
        (r#"{"\u0072equestId":"esc-key-1"}"#, "esc-key-1"),
        (
            r#"{"escaped_non_match_key_over_16\n":1,"correlationId":"req-ok"}"#,
            "req-ok",
        ),
    ];

    for &(payload, expected) in hit_cases {
        let (extracted, allocs) =
            allocs_during(|| extract_plugin_correlation_id(black_box(payload)));
        assert_eq!(
            extracted.as_deref(),
            Some(expected),
            "hit payload: {payload}"
        );
        assert_eq!(
            allocs, 1,
            "extract_plugin_correlation_id hit allocated {allocs}x (expected 1) for {payload}"
        );
    }

    let (empty_id, empty_id_allocs) =
        allocs_during(|| extract_plugin_correlation_id(black_box(r#"{"correlationId":""}"#)));
    assert_eq!(empty_id.as_deref(), Some(""));
    assert_eq!(empty_id_allocs, 0);

    let miss_cases: &[&str] = &[
        r#"{"method":"ping","note":"line\n1","nested":{"correlationId":"inner-only"},"items":[1,2,3],"ok":true,"empty":null}"#,
        r#"{"correlationId":null,"requestId":{"nested":1}}"#,
        r#"{"bad":"\q","correlationId":"unreachable"}"#,
        "{}",
        "[]",
        "not-json",
    ];

    for &payload in miss_cases {
        let (extracted, allocs) =
            allocs_during(|| extract_plugin_correlation_id(black_box(payload)));
        assert_eq!(extracted, None, "miss payload: {payload}");
        assert_eq!(
            allocs, 0,
            "extract_plugin_correlation_id miss allocated {allocs}x for {payload}"
        );
    }
}

struct CountingListener(AtomicUsize);

impl SystemEventListener for CountingListener {
    fn on_system_event(&self, _event: &SystemEvent) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn lifecycle_dispatch_empty_listeners_zero_alloc() {
    let mut host = AppLifecycle::with_target_and_capacity(
        "BenchApp",
        "dev.draki.bench",
        EngineKind::Iced,
        TargetPlatform::Macos,
        8,
    );
    host.boot().expect("boot lifecycle");

    let theme_event = SystemEvent::ThemeChanged(ThemeMode::Dark);
    let route_event = SystemEvent::RouteChanged {
        pathname: "/settings".to_string(),
    };

    let ((), empty_allocs) = allocs_during(|| {
        for _ in 0..32 {
            host.dispatch_event(black_box(&theme_event));
            host.dispatch_event(black_box(&route_event));
        }
    });
    assert_eq!(
        empty_allocs, 0,
        "dispatch_event with empty listeners allocated {empty_allocs}x"
    );

    // Attach a guarded listener, confirm delivery, drop the guard to return to empty,
    // and verify the zero-allocation fast path resumes.
    let counter = Arc::new(CountingListener(AtomicUsize::new(0)));
    {
        let _guard = host
            .handle()
            .add_listener_guarded(Arc::clone(&counter) as Arc<dyn SystemEventListener>);
        host.dispatch_event(&theme_event);
        assert_eq!(counter.0.load(Ordering::Relaxed), 1);
    }

    let ((), after_unsubscribe_allocs) =
        allocs_during(|| host.dispatch_event(black_box(&theme_event)));
    assert_eq!(counter.0.load(Ordering::Relaxed), 1);
    assert_eq!(
        after_unsubscribe_allocs, 0,
        "dispatch_event after last listener unsubscribed allocated {after_unsubscribe_allocs}x"
    );

    let hook_events = Arc::new(AtomicUsize::new(0));
    let hook_counter = Arc::clone(&hook_events);
    host.on_event(move |_ctx, _ev| {
        hook_counter.fetch_add(1, Ordering::Relaxed);
    });
    let ((), hook_allocs) = allocs_during(|| {
        for _ in 0..16 {
            host.dispatch_event(black_box(&theme_event));
        }
    });
    assert_eq!(hook_events.load(Ordering::Relaxed), 16);
    assert_eq!(
        hook_allocs, 0,
        "dispatch_event with on_event hook and empty listeners allocated {hook_allocs}x"
    );
}

#[test]
fn chart_debug_inactive_zero_alloc() {
    use draki_runtime::chart_debug::{
        get_chart_override, is_chart_debug_active, live_charts, remove_live_chart,
    };

    let ((), allocs) = allocs_during(|| {
        for _ in 0..64 {
            assert!(!is_chart_debug_active());
            assert!(get_chart_override(black_box("chart-1")).is_none());
            assert!(live_charts().is_empty());
            remove_live_chart(black_box("chart-1"));
        }
    });
    assert_eq!(
        allocs, 0,
        "inactive chart_debug fast path allocated {allocs}x"
    );
}

#[test]
fn location_parse_canonical_percent_encoded_single_alloc() {
    // Previously allocated an intermediate normalized String before percent-decoding.
    let (loc, allocs) = allocs_during(|| Location::parse(black_box("/settings/My%20Profile")));
    assert_eq!(loc.pathname, "/settings/My Profile");
    assert_eq!(
        allocs, 1,
        "Location::parse on canonical percent-encoded path allocated {allocs}x (expected 1)"
    );
}
