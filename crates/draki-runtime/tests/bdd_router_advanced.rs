//! Executable Gherkin BDD runner executing `@rust` scenarios in
//! `tests/bdd/features/13_app_router_advanced.feature` directly against `draki_runtime::Router`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_runtime::{
    DEFAULT_MAX_REDIRECT_HOPS, GuardDecision, Location, NavigationResult, RouteGuard, Router,
    RouterMessage,
};

struct AuthGuard;

impl RouteGuard for AuthGuard {
    fn before_navigate(&self, _from: &Location, to: &Location) -> GuardDecision {
        if to.starts_with("/admin") {
            GuardDecision::Redirect(Location::parse("/login"))
        } else if to.pathname() == "/forbidden" {
            GuardDecision::Block("access denied".to_string())
        } else {
            GuardDecision::Allow
        }
    }
}

struct DirtyEditorGuard {
    dirty: Arc<AtomicBool>,
}

impl RouteGuard for DirtyEditorGuard {
    fn can_deactivate(&self, from: &Location, _to: &Location) -> GuardDecision {
        if self.dirty.load(Ordering::Acquire) && from.pathname() == "/editor" {
            GuardDecision::Block("unsaved changes".to_string())
        } else {
            GuardDecision::Allow
        }
    }
}

struct CyclicRedirectGuard;

impl RouteGuard for CyclicRedirectGuard {
    fn before_navigate(&self, _from: &Location, to: &Location) -> GuardDecision {
        match to.pathname() {
            "/loop-a" => GuardDecision::Redirect(Location::parse("/loop-b")),
            "/loop-b" => GuardDecision::Redirect(Location::parse("/loop-a")),
            _ => GuardDecision::Allow,
        }
    }
}

fn dispatch_router_message(router: &mut Router, msg: RouterMessage) {
    match msg {
        RouterMessage::Push(loc) => {
            let _ = router.push(loc);
        }
        RouterMessage::Replace(loc) => {
            let _ = router.replace(loc);
        }
        RouterMessage::Back => {
            let _ = router.back();
        }
        RouterMessage::Forward => {
            let _ = router.forward();
        }
        RouterMessage::Jump(idx) => {
            let _ = router.jump_to(idx);
        }
        RouterMessage::SetLoading(v) => router.set_loading(v),
        RouterMessage::SetError(err) => router.set_error(err),
        RouterMessage::ClearError => router.clear_error(),
    }
}

#[derive(Default)]
struct RouterAdvancedWorld {
    router: Option<Router>,
    dirty: Arc<AtomicBool>,
    last_nav_result: Option<NavigationResult>,
    pathname_before_block: Option<String>,
    last_deactivate_decision: Option<GuardDecision>,
}

impl RouterAdvancedWorld {
    fn router_mut(&mut self) -> &mut Router {
        self.router.as_mut().expect("router initialized")
    }

    fn router(&self) -> &Router {
        self.router.as_ref().expect("router initialized")
    }

    fn execute(&mut self, step: &Step) {
        match step.text.as_str() {
            "an app directory with \"app/layout.tsx\", \"app/docs/loading.tsx\", \"app/docs/error.tsx\", and \"app/docs/page.tsx\"" =>
            {
                self.router = Some(Router::new(Location::parse("/docs")));
            }
            "\"app/docs/error.tsx\" displays \"route.errorMessage\" and binds a retry button to \"route.clearError\"" =>
            {
                assert_eq!(self.router().pathname(), "/docs");
                assert!(!self.router().is_loading());
                assert_eq!(self.router().error(), None);
            }
            "RouterMessage::SetLoading(true) is dispatched while on \"/docs\"" => {
                assert_eq!(self.router().pathname(), "/docs");
                dispatch_router_message(self.router_mut(), RouterMessage::SetLoading(true));
            }
            "\"router.is_loading()\" is true and \"app/docs/loading.tsx\" renders inside active layouts" =>
            {
                assert_eq!(self.router().pathname(), "/docs");
                assert!(self.router().is_loading());
                assert_eq!(self.router().error(), None);
            }
            "RouterMessage::SetError(Some(\"Failed to load\")) is dispatched while loading is still true" =>
            {
                assert!(self.router().is_loading());
                dispatch_router_message(
                    self.router_mut(),
                    RouterMessage::SetError(Some("Failed to load".to_string())),
                );
            }
            "\"router.error()\" is Some(\"Failed to load\") and \"app/docs/error.tsx\" takes precedence over loading" =>
            {
                assert_eq!(self.router().pathname(), "/docs");
                assert_eq!(self.router().error(), Some("Failed to load"));
                assert!(self.router().is_loading());
            }
            "the user triggers \"route.clearError\" (RouterMessage::ClearError) and RouterMessage::SetLoading(false)" =>
            {
                dispatch_router_message(self.router_mut(), RouterMessage::ClearError);
                assert_eq!(self.router().error(), None);
                assert!(self.router().is_loading());
                dispatch_router_message(self.router_mut(), RouterMessage::SetLoading(false));
            }
            "\"router.error()\" becomes None, \"router.is_loading()\" becomes false, and \"app/docs/page.tsx\" renders normally" =>
            {
                assert_eq!(self.router().pathname(), "/docs");
                assert_eq!(self.router().error(), None);
                assert!(!self.router().is_loading());
            }
            "a draki_runtime::Router initialized at \"/\"" => {
                self.router = Some(Router::new(Location::parse("/")));
            }
            "an authentication RouteGuard redirecting \"/admin\" to \"/login\" and blocking \"/forbidden\"" =>
            {
                self.router_mut().add_guard(Arc::new(AuthGuard));
            }
            "a deactivation RouteGuard blocking departure from \"/editor\" when unsaved changes exist" =>
            {
                let dirty = Arc::clone(&self.dirty);
                self.router_mut()
                    .add_guard(Arc::new(DirtyEditorGuard { dirty }));
            }
            "a cyclic redirect guard bouncing \"/loop-a\" and \"/loop-b\"" => {
                self.router_mut().add_guard(Arc::new(CyclicRedirectGuard));
                assert_eq!(self.router().guard_count(), 3);
            }
            "navigate_checked(\"/admin\") is called" => {
                self.last_nav_result = Some(
                    self.router_mut()
                        .navigate_checked(Location::parse("/admin")),
                );
            }
            "NavigationResult::Redirected is returned with destination \"/login\" and hops 1" => {
                assert_eq!(
                    self.last_nav_result,
                    Some(NavigationResult::Redirected {
                        from: Location::parse("/admin"),
                        to: Location::parse("/login"),
                        hops: 1,
                    })
                );
                assert_eq!(self.router().pathname(), "/login");
            }
            "navigate_checked(\"/forbidden\") is called" => {
                self.pathname_before_block = Some(self.router().pathname().to_string());
                self.last_nav_result = Some(
                    self.router_mut()
                        .navigate_checked(Location::parse("/forbidden")),
                );
            }
            "NavigationResult::Blocked is returned and the current pathname remains unchanged" => {
                assert!(matches!(
                    self.last_nav_result,
                    Some(NavigationResult::Blocked { ref target, .. }) if target.pathname() == "/forbidden"
                ));
                assert_eq!(
                    Some(self.router().pathname().to_string()),
                    self.pathname_before_block
                );
            }
            "navigating away from \"/editor\" while dirty" => {
                // First enter /editor while clean, then mark dirty and try to leave.
                self.dirty.store(false, Ordering::Release);
                let entered = self
                    .router_mut()
                    .navigate_checked(Location::parse("/editor"));
                assert_eq!(
                    entered,
                    NavigationResult::Navigated(Location::parse("/editor"))
                );
                self.dirty.store(true, Ordering::Release);

                let probe = DirtyEditorGuard {
                    dirty: Arc::clone(&self.dirty),
                };
                self.last_deactivate_decision = Some(
                    probe.can_deactivate(&Location::parse("/editor"), &Location::parse("/home")),
                );
                self.last_nav_result =
                    Some(self.router_mut().navigate_checked(Location::parse("/home")));
            }
            "can_deactivate returns GuardDecision::Block and NavigationResult::Blocked is returned" =>
            {
                assert!(matches!(
                    self.last_deactivate_decision,
                    Some(GuardDecision::Block(_))
                ));
                assert!(matches!(
                    self.last_nav_result,
                    Some(NavigationResult::Blocked { ref target, .. }) if target.pathname() == "/home"
                ));
                assert_eq!(self.router().pathname(), "/editor");
                // Clean up dirty flag so subsequent steps can navigate.
                self.dirty.store(false, Ordering::Release);
            }
            "navigate_checked(\"/loop-a\") is called" => {
                self.last_nav_result = Some(
                    self.router_mut()
                        .navigate_checked(Location::parse("/loop-a")),
                );
            }
            "NavigationResult::RedirectLoop is returned after max_hops redirects without infinite recursion" =>
            {
                assert_eq!(
                    self.last_nav_result,
                    Some(NavigationResult::RedirectLoop {
                        target: Location::parse("/loop-b"),
                        max_hops: DEFAULT_MAX_REDIRECT_HOPS,
                    })
                );
                assert_eq!(self.router().pathname(), "/editor");
            }
            "a subsequent valid navigation succeeds while an error is set on the router" => {
                self.router_mut()
                    .set_error(Some("transient fetch error".to_string()));
                assert_eq!(self.router().error(), Some("transient fetch error"));
                let res = self
                    .router_mut()
                    .navigate_checked(Location::parse("/dashboard"));
                assert!(res.did_navigate());
                self.last_nav_result = Some(res);
            }
            "the prior route error is cleared automatically" => {
                assert_eq!(self.router().pathname(), "/dashboard");
                assert_eq!(self.router().error(), None);
            }
            other => panic!("Unhandled BDD step on line {}: {}", step.line, other),
        }
    }
}

#[test]
fn bdd_app_router_advanced_rust() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/features/13_app_router_advanced.feature",
    );
    let feature = parse_feature_file(&path);
    let count = run_feature_with_tag::<RouterAdvancedWorld>(&feature, "rust", |world, step| {
        world.execute(step);
    });
    assert_eq!(
        count, 2,
        "expected 2 @rust scenarios in 13_app_router_advanced.feature"
    );
}
