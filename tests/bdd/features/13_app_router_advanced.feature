@headless @iced @gpui @tui @web
Feature: Advanced App Router — Catch-All Segments, Route Groups, Route Boundaries, and Route Guards
  As a Draki application developer
  I want Next.js-style catch-all segments, route groups, boundary files, and runtime route guards
  So that complex multi-section desktop apps route declaratively with compile-time safety across targets

  @ts
  Scenario: Catch-all segment [...slug] matches one or more path segments
    Given an app directory with "app/docs/[...slug]/page.tsx" reading "params.slug"
    When the app is compiled and routes are matched
    Then "/docs/getting-started/install" matches variant "DocsCatchAllSlug" with slug "getting-started/install"
    And "/docs/intro" matches variant "DocsCatchAllSlug" with slug "intro"
    And "/docs" does not match "DocsCatchAllSlug"
    And Route::to_pathname reconstructs "/docs/getting-started/install"

  @ts
  Scenario: Optional catch-all segment [[...slug]] matches zero or more path segments
    Given an app directory with "app/docs/[[...slug]]/page.tsx" reading "params.slug"
    When the app is compiled and routes are matched
    Then "/docs" matches variant "DocsOptionalCatchAllSlug" with slug ""
    And "/docs/api/v2/auth" matches variant "DocsOptionalCatchAllSlug" with slug "api/v2/auth"
    And Route::to_pathname for slug "" returns "/docs" without a trailing slash
    And Route::to_pathname for slug "api/v2/auth" returns "/docs/api/v2/auth"

  @ts
  Scenario: Catch-all segments are rejected when not in terminal position
    Given an app directory with nested segment "app/docs/[...slug]/extra/page.tsx"
    When app discovery runs
    Then discovery fails with a StaticEvalError stating catch-all segments must be terminal

  @ts
  Scenario: Route matching enforces static > dynamic > catch_all > optional_catch_all precedence
    Given an app directory containing:
      | file                              |
      | app/docs/intro/page.tsx           |
      | app/docs/[slug]/page.tsx          |
      | app/docs/[...slug]/page.tsx       |
      | app/docs/[[...slug]]/page.tsx     |
    When pathnames are matched in TypeScript and generated Rust
    Then "/docs/intro" matches the static route "DocsIntro"
    And "/docs/guide" matches the dynamic route "DocsSlug"
    And "/docs/guide/advanced" matches the catch-all route "DocsCatchAllSlug"
    And "/docs" matches the optional catch-all route "DocsOptionalCatchAllSlug"

  @ts
  Scenario: Route groups (group) scope layouts without affecting URL pathnames
    Given an app directory containing:
      | file                               |
      | app/layout.tsx                     |
      | app/(marketing)/layout.tsx         |
      | app/(marketing)/about/page.tsx     |
      | app/(app)/layout.tsx               |
      | app/(app)/dashboard/page.tsx       |
    When app discovery and codegen run
    Then "/about" resolves to "app/(marketing)/about/page.tsx" wrapped only in root and "(marketing)" layouts
    And "/dashboard" resolves to "app/(app)/dashboard/page.tsx" wrapped only in root and "(app)" layouts
    And neither "(marketing)" nor "(app)" appears in matched URL pathnames

  @ts
  Scenario: Colliding effective URL patterns across route groups are rejected at compile time
    Given an app directory containing "app/(a)/about/page.tsx" and "app/(b)/about/page.tsx"
    When app discovery runs
    Then discovery fails with a StaticEvalError reporting the duplicate route URL pattern "/about"

  @ts
  Scenario: Special not-found boundary renders nearest match or root not-found
    Given an app directory with "app/not-found.tsx" and "app/docs/not-found.tsx"
    When the router navigates to unmatched pathname "/docs/missing/guide"
    Then Route::match_pathname returns None
    And the nearest "app/docs/not-found.tsx" boundary is rendered
    When the router navigates to unmatched pathname "/unknown"
    Then the root "app/not-found.tsx" boundary is rendered

  @ts
  Scenario: Built-in 404 fallback renders when no not-found boundary is defined
    Given an app directory without any "not-found.tsx" file
    When the router navigates to unmatched pathname "/unknown"
    Then Route::match_pathname returns None
    And the built-in 404 fallback view is rendered

  @rust @ts
  Scenario: Special loading and error boundaries render wrapped in active layouts with useRoute controls
    Given an app directory with "app/layout.tsx", "app/docs/loading.tsx", "app/docs/error.tsx", and "app/docs/page.tsx"
    And "app/docs/error.tsx" displays "route.errorMessage" and binds a retry button to "route.clearError"
    When RouterMessage::SetLoading(true) is dispatched while on "/docs"
    Then "router.is_loading()" is true and "app/docs/loading.tsx" renders inside active layouts
    When RouterMessage::SetError(Some("Failed to load")) is dispatched while loading is still true
    Then "router.error()" is Some("Failed to load") and "app/docs/error.tsx" takes precedence over loading
    When the user triggers "route.clearError" (RouterMessage::ClearError) and RouterMessage::SetLoading(false)
    Then "router.error()" becomes None, "router.is_loading()" becomes false, and "app/docs/page.tsx" renders normally

  @rust
  Scenario: Runtime RouteGuard handles redirects, blocking, deactivation checks, and redirect loops
    Given a draki_runtime::Router initialized at "/"
    And an authentication RouteGuard redirecting "/admin" to "/login" and blocking "/forbidden"
    And a deactivation RouteGuard blocking departure from "/editor" when unsaved changes exist
    And a cyclic redirect guard bouncing "/loop-a" and "/loop-b"
    When navigate_checked("/admin") is called
    Then NavigationResult::Redirected is returned with destination "/login" and hops 1
    When navigate_checked("/forbidden") is called
    Then NavigationResult::Blocked is returned and the current pathname remains unchanged
    When navigating away from "/editor" while dirty
    Then can_deactivate returns GuardDecision::Block and NavigationResult::Blocked is returned
    When navigate_checked("/loop-a") is called
    Then NavigationResult::RedirectLoop is returned after max_hops redirects without infinite recursion
    When a subsequent valid navigation succeeds while an error is set on the router
    Then the prior route error is cleared automatically
