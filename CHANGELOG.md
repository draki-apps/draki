# Changelog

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
