@headless
Feature: Motion Physics Engine and Data Visualization Chart Engine
  As a Draki application developer
  I want analytical spring physics, FLIP layout tracking, and an engine-agnostic chart kernel across Rust and TypeScript
  So that animations preserve momentum and charts render identically across all engines

  @motion-rs
  Scenario: Analytical damped springs handle underdamped overshoot, critical damping, overdamped monotonicity, and spring_from_bounce
    Given underdamped, critically damped, and overdamped SpringParams including spring_from_bounce conversions
    When each spring steps from start to target at fixed frame intervals and with huge dt
    Then the underdamped spring overshoots past the target before settling
    And the critically damped spring settles at target without overshoot
    And the overdamped spring advances monotonically without overshoot and clamps huge dt safely

  @motion-rs
  Scenario: DecayParams models exponential momentum friction and projected rest target
    Given default DecayParams with initial position 10.0 and velocity 400.0
    When exponential decay steps across frames and clamps a 10.0s frame hitch
    Then single-step velocity matches v0 * exp(-dt / tau) and final settled position aligns with projected_target

  @motion-rs
  Scenario: Curve LUTs, keyframe tracks, and cubic-bezier evaluation match analytical identities
    Given a quadratic 65-point curve LUT, a 65-point MotionPose track, and standard cubic-bezier tuples
    When sample_curve, sample_track, and evaluate_cubic_bezier are sampled at interior and out-of-range inputs
    Then out-of-range inputs clamp to endpoints and cubic-bezier outputs match exact parametric B_y(u) identities

  @motion-rs
  Scenario: FLIP LayoutTracker and SharedLayoutRegistry invert shared jumps, suppress jitter, and clamp scale
    Given a cleared SharedLayoutRegistry with recorded tab pill bounds (10, 20, 80, 32)
    When a new LayoutTracker observes moved bounds (130, 20, 120, 32) for the same layoutId and ticks to rest
    Then the tracker starts with inverse dx -140.0 and scale_x 0.6667 and springs smoothly to identity
    And a fresh tracker suppresses first-mount and sub-0.5px jitter while clamping extreme resizes within [0.2, 5.0]

  @motion-rs
  Scenario: MotionController prevents initial when=false flash and preserves momentum on mid-flight retargets
    Given a sidebar spring MotionConfig animating width from 48.0 to 224.0
    When a MotionController mounts with active_when=false, opens mid-flight, and reverses before settling
    Then initial mount starts settled at width 48.0 with no animation flash
    And mid-flight retarget preserves positive outward velocity before turning smoothly back to 48.0

  @motion-rs
  Scenario: MotionController enforces tap over hover priority, delay with reverse repeat, unmount_on_exit, and anim_debug
    Given interactive, delayed-repeat, and unmount_on_exit MotionConfig definitions with reset anim_debug
    When hover/tap transitions, delayed finite reverse repeats, exit unmounting, and anim_debug pause/scale/scrub/replay are exercised
    Then while_tap overrides while_hover and clear_pointer restores base target
    And delayed reverse repeat holds during delay then completes exact cycles back to initial
    And unmount_on_exit blocks interaction during Exiting, unmounts on Exited, and obeys anim_debug controls

  @motion-ts
  Scenario: Motion lowers multi-channel poses, defineVariants, layoutId, and springFromBounce physics
    Given a @draki/motion Motion component using defineVariants, layoutId, when state, and springFromBounce(0, 0.32)
    When the Motion tree is validated and lowered to IR
    Then initial, animate, exit poses, clip, layout, layout_id, and critically damped spring stiffness/damping match analytical formulas

  @motion-ts
  Scenario: Collapsible lowers horizontal and vertical clipped spring transitions with size and fade overrides
    Given horizontal drawer, dock rail, and vertical toolbar Collapsible components with springs presets
    When the Collapsible components are lowered to IR
    Then axis dimensions, slideOffset, fade opacity, clip, unmount_on_exit, and spring presets are emitted accurately

  @motion-ts
  Scenario: AnimatePresence and MotionGroup lower exit unmounting, easings, and forward/reverse stagger choreography
    Given an AnimatePresence modal with easings.apple and a reverse-staggered MotionGroup
    When both components are lowered to IR
    Then AnimatePresence enables unmount_on_exit with exit pose and baked curve while MotionGroup assigns reversed stagger delays

  @motion-ts
  Scenario: Motion and Collapsible reject invalid variants, bounce, layoutId, axis, and sizes with StaticEvalError
    Given invalid Motion and Collapsible prop configurations
    When each invalid configuration is lowered
    Then every invalid variant, out-of-range bounce, blank layoutId, invalid axis, and bad openSize/closedSize throws StaticEvalError

  @chart-rs
  Scenario: Chart engine renders all 9 ChartKinds with finite geometry, XML-escaped SVG 1.1 export, and fallbacks
    Given specs for all 9 ChartKinds (Line, Area, Bar, Donut, Scatter, Radar, Combo, Radial, Sparkline) plus empty and tiny viewports
    When render_chart_scene and scene_to_svg run for each chart
    Then all 9 kinds emit finite geometry and valid SVG 1.1 with escaped annotations, dashed strokes, percent ticks, donut slices, and scatter bubble radii
    And tiny viewports emit empty commands while empty series render custom empty_text

  @chart-rs
  Scenario: NumericScale handles negative zero-crossing, all-negative, forced bounds, constant, non-finite, and log scales
    Given linear and logarithmic domain ranges including negative, constant, inverted, forced, and non-finite inputs
    When NumericScale::from_range computes each scale
    Then bounds, ticks, crosses_zero, baseline, and normalize values satisfy exact mathematical invariants

  @chart-rs
  Scenario: ValueFormat formats compact magnitudes, currency, percent, fixed decimals, negative zero, and non-finite sentinels
    Given Compact currency, Percent, and Fixed unit ValueFormat configurations
    When positive, negative, billion-scale, negative-zero, and NaN/Inf values are formatted
    Then formatted strings match exact human-readable outputs and non-finite values return "—"

  @chart-rs
  Scenario: ChartState handles interactive legend toggling, scroll zoom, drag pan, zoom reset, and click hit-testing
    Given a zoomable two-series line chart with interactive legend and 10 data points
    When the user clicks a legend item, scrolls to zoom, drag-pans, resets zoom via double-click and Reset pill, and clicks datum index 5
    Then series visibility toggles, zoom bounds narrow and pan, zoom resets cleanly, and clicking produces the exact ChartClickEvent for D5

  @chart-rs
  Scenario: ChartState interpolates data updates with NaN idempotency and applies global plus per-chart DevTools overrides
    Given an animated line chart containing a NaN gap and clean anim_debug and chart_debug registries
    When identical NaN specs re-sync, data updates animate, anim_debug controls apply, and global plus per-chart overrides are set
    Then NaN re-sync does not spuriously animate, data transitions interpolate smoothly, per-chart overrides beat __global__, and live snapshots report accurate stats

  @chart-ts
  Scenario: TSX chart components lower all chart types with axes, stacking, annotations, and click handlers
    Given a TSX tree containing LineChart, AreaChart, StackedBarChart, HorizontalBarChart, ComboChart, ScatterChart, RadarChart, RadialChart, PieChart, DonutChart, and Sparkline
    When the chart tree is lowered via validateAndLowerNode
    Then all 11 lowered chart_spec IR nodes preserve chart_type, axes, stacking, annotations, series arrays, and click setters

  @chart-ts
  Scenario: chartPalettes and chartFormats build accessible color tokens and declarative value formatters
    Given the @draki/chart chartPalettes and chartFormats helpers
    When format helpers and light/dark palette tokens are inspected
    Then all formatter presets produce exact ChartValueFormat objects and palettes expose valid hex light/dark color pairs

  @chart-ts
  Scenario: TSX chart components reject invalid stacking, axis scale, empty series, and non-finite values
    Given invalid BarChart and LineChart prop configurations
    When each invalid chart is lowered
    Then invalid stacking, invalid axis scale, empty series, and non-finite data values each throw StaticEvalError
