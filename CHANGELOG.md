# Changelog

## [0.3.0](https://github.com/draki-apps/draki/compare/v0.2.3...v0.3.0) (2027-01-01)


### Features

* **bundler:** add sidecar codemap packaging and bundle resource denylist ([baf3d6f](https://github.com/draki-apps/draki/commit/baf3d6f96c8800a7490781fb6306fd68950d78f7))
* **cli:** add draki inspect, draki codemap verify, bundle devtools flags, and object devtools config ([9a60521](https://github.com/draki-apps/draki/commit/9a605214afbfd32994dff722255068fcf50ffa65))
* **devtools,bdd:** unify cross-backend devtools protocol and add OOP BDD drivers ([5c21972](https://github.com/draki-apps/draki/commit/5c219725fb3fbde0f685cc90e8ae044d72bd6fa8))
* **devtools:** add external sidecar codemap, StateApi.inspect, and dormant fast path ([f70d4c8](https://github.com/draki-apps/draki/commit/f70d4c8522137ff96adc11ea49ebe70859581d0b))
* **devtools:** harden release security, discovery registry, crash isolation, and diagnostics ([532714e](https://github.com/draki-apps/draki/commit/532714e0070639428242a73bdb4653f04c96f966))
* **devtools:** migrate embedded server from HTTP/WS to JSON-RPC 2.0 IPC ([b90459a](https://github.com/draki-apps/draki/commit/b90459ad4ee56eb8224ad6988698c83108353dd9))
* **devtools:** pin hardened xidl-jsonrpc, evolve OpenRPC protocol with diagnostics and watch_inspect, and add feature flags ([67a12d9](https://github.com/draki-apps/draki/commit/67a12d98f0c19e954f504a037c64b6c3c21a45af))
* **ops,codegen:** add zero-alloc unicode case-folding ops and borrowed filter_ref hoisting ([21990e5](https://github.com/draki-apps/draki/commit/21990e5e299e04c1c33acd83e530b32a0d2a15d5))
* **runtime,plugins:** add deterministic MockIoHub and wire all 19 plugins ([bfa7157](https://github.com/draki-apps/draki/commit/bfa7157b23b2673b28db808725902270e19c4a31))
* **showcase,bdd:** unify dual-engine showcase parity and add mock IO BDD suite ([d422956](https://github.com/draki-apps/draki/commit/d4229568f03bde6e95f08b711a42eef4e94d7d0c))


### Bug Fixes

* **bundler:** fix macOS DMG error -192, inside-out Mach-O signing, and AppleDouble hygiene ([4e41072](https://github.com/draki-apps/draki/commit/4e41072666304b9d6eae54525557907abafa5745))
* **codegen,runtime:** eliminate debug stack overflows via view outlining, compact svg builder, and boxed large states ([1001cdc](https://github.com/draki-apps/draki/commit/1001cdc87ce6a618fd83ed9384b019178f07ead9))
* **core,iced,gpui:** unify cross-engine runtime, router, shortcut, and widget parity ([5b04567](https://github.com/draki-apps/draki/commit/5b0456754e9fa81cbb0cad2a7865466b366631df))
* **devtools,codegen:** eliminate dormant leaks, decouple xcap, fix multi-window sync, and harden release codegen ([1026fe2](https://github.com/draki-apps/draki/commit/1026fe204563c4edbe0744c1e1a68d4181327e72))
* **devtools:** resolve cross-platform ci and bdd showcase failures ([17dba8e](https://github.com/draki-apps/draki/commit/17dba8e49b2b5790f9b639d8a7bbb0549167affe))
* **iced,ui,motion:** eliminate offscreen layout-race flash, blank modal frame, and sidebar cutoff ([7c69cb9](https://github.com/draki-apps/draki/commit/7c69cb963da57d1a0099a48cbaa0cd5315cc789f))
* **iced:** dispatch win32 synthetic window wakeup via existing helper ([19d2c9d](https://github.com/draki-apps/draki/commit/19d2c9d7e12c03cc84aa976855a5ba619762a26e))
* **iced:** translate scrollable devtools bounds and wake unfocused windows ([56657b2](https://github.com/draki-apps/draki/commit/56657b29b07907502a3473963858ff2a6b6c4573))


### Performance Improvements

* **codegen:** eliminate per-frame view allocations, iced markdown leaks, and debug stack blowup ([62d0145](https://github.com/draki-apps/draki/commit/62d0145bedb629c1d295f8f3225adee31c1f4b33))
* **compiler,cli:** accelerate tailwind, mdx, source guard, incremental writes, and file watcher ([0e5c74b](https://github.com/draki-apps/draki/commit/0e5c74bcf0213e44687e5fe7de364d5d544e5f88))
* **runtime,virtual,chart,motion:** optimize rust hot paths and add allocation budgets ([5981fce](https://github.com/draki-apps/draki/commit/5981fceaf931e5b7361320b66d4ddfebef5c2122))


### Miscellaneous Chores

* **repo:** ignore python egg-info build artifacts ([fba41eb](https://github.com/draki-apps/draki/commit/fba41eb639f0a9522a5a5745ebe4e6d5dbb637a6))

## [0.2.3](https://github.com/draki-apps/draki/compare/v0.2.2...v0.2.3) (2027-01-01)


### Features

* **devtools:** add multi-window apis, high-level commands, and await_frame ([171c998](https://github.com/draki-apps/draki/commit/171c998a44846e64b25b8101c336cbd59f920ec7))
* **global-hotkey:** add ConflictPolicy::WarnAndContinue and conflict events ([f2e716b](https://github.com/draki-apps/draki/commit/f2e716be4c7cfc6f08fa1e91b0b8039b3606efab))
* **gpui-core:** add 3-os in-process input injection and multi-window devtools ([bc30acf](https://github.com/draki-apps/draki/commit/bc30acf88a4d01b61de8d334f61f8031dbf4ed83))
* **gpui-core:** emit inline(never) views and skip copy-scalar action clones ([8afbafa](https://github.com/draki-apps/draki/commit/8afbafa714cc29f09afff48b3d2875e8d2f47631))
* **gpui:** add native csd window drag regions and client decorations ([2c65a1d](https://github.com/draki-apps/draki/commit/2c65a1d408084ed9d87452c94bb13d18aaff4a39))
* **gpui:** add window blur, quick look dismissal, switcher exclusion, and linux hide ([19dd94f](https://github.com/draki-apps/draki/commit/19dd94fd3d3fdf8c3ca1a8ff126d4e0115f385df))
* **gpui:** eliminate phantom flex gaps, support data typography, container font family, input focus/snap, and scroll controls ([2750bcb](https://github.com/draki-apps/draki/commit/2750bcb451805c9f8d37c1e9987dac56d7305358))
* **gpui:** wire scroll_to_item, exclude_from_switcher, and iced command variants ([f707972](https://github.com/draki-apps/draki/commit/f70797236b0c37a9be3f49e4d5c7d44a7b00c2ef))
* **style:** support truncate, flex-1, shrink-0, min-w-0, and min-h-0 ([c52d812](https://github.com/draki-apps/draki/commit/c52d81284eb24800454d1deba06c5e8427245b53))
* **tray:** add runtime set_menu api and set-menu plugin command ([9f427e5](https://github.com/draki-apps/draki/commit/9f427e580c683a8780d7cfc459f4667dd375e6ba))
* **tray:** add runtime set_tooltip api, set-tooltip command, and payload builders ([ac49a5c](https://github.com/draki-apps/draki/commit/ac49a5c00e1242bb48919f635e424f82e117eb52))


### Bug Fixes

* **bundler:** normalize windows nsis resource path separators ([63b48be](https://github.com/draki-apps/draki/commit/63b48bef15a933530216bd91b44d489f287c7db0))
* **gpui-core:** allow useless_conversion for xlib c_ulong window id on windows ([97bfbee](https://github.com/draki-apps/draki/commit/97bfbee428c59a763e5a1b9b5fca81c582537948))
* **iced:** synchronize offscreen recorder captures with surface draw epochs ([245d524](https://github.com/draki-apps/draki/commit/245d52455b8d5bc6319e52d2b861bb257051515c))
* **iced:** use Segoe UI default font on Windows and defer DevToolsPoll capture ([7c2fac8](https://github.com/draki-apps/draki/commit/7c2fac83bf377a18de6d401f1aa619546d21bb3a))
* **test:** expect Floating window kind on linux and wait for accordion collapse in motion bdd ([78a5b7f](https://github.com/draki-apps/draki/commit/78a5b7fa5ae72dd1b96fcc38cdd7ff1653db271c))

## [0.2.2](https://github.com/draki-apps/draki/compare/v0.2.1...v0.2.2) (2026-12-31)


### Features

* **gpui:** add on_plugin_event page handlers and WindowCommand::FocusInput ([0bf78f0](https://github.com/draki-apps/draki/commit/0bf78f09aa583a0fa773ac5f66be0a882ebbd685))

## [0.2.1](https://github.com/draki-apps/draki/compare/v0.2.0...v0.2.1) (2026-12-31)


### Features

* **gpui:** add image paths, blur, quick look, and accessory startup ([b4c10bb](https://github.com/draki-apps/draki/commit/b4c10bb0134bb74d18a454630911c845b17c030b))


### Bug Fixes

* **bundler,devtools:** gate macos-only codesign helpers and harden drop port check ([3ac7869](https://github.com/draki-apps/draki/commit/3ac7869c00562bdc9759ae7e0927bc574346a8c4))
* **bundler:** resolve windows-only clippy lints in runner ([0446b81](https://github.com/draki-apps/draki/commit/0446b819e9007fc5ca7705db71cf50b1699f937f))
* **core,primitives:** align inline style types with primitive allowedProps ([f57635b](https://github.com/draki-apps/draki/commit/f57635be05ff9e6743b962e6e141b13128377c0d))
* **gpui:** default Svg icons to theme foreground and flex_shrink_0 ([7a99c5d](https://github.com/draki-apps/draki/commit/7a99c5d24db34f8822806d8205875302ff984c68))
* **gpui:** support per-window hide, shared theme preference, and multi-window devtools ([2893209](https://github.com/draki-apps/draki/commit/28932095304a8f4e197355d5f8ebfb9d580e6dd3))
* **runtime,ci:** guard unix-only path import and make crates.io publish resumable ([89fe6fc](https://github.com/draki-apps/draki/commit/89fe6fc12dd3247efad5dd1c3f292374cdc6733f))
* **single-instance:** use slice fill in windows zeroization helpers ([1a907b0](https://github.com/draki-apps/draki/commit/1a907b01cd37e1444400753cd935d1f343da53ee))
