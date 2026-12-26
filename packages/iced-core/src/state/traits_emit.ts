/**
 * Zero-overhead Rust adapter trait emitted into generated Iced modules:
 * - `IntoAppTask<M>`: accepts both `()` and `iced::Task<M>` from `update()` / `on_mount()`.
 */
export function emitAppTaskTrait(): string[] {
  return [
    "#[allow(dead_code)]",
    "trait IntoAppTask<M> {",
    "    fn into_app_task(self, map: fn(M) -> AppMessage) -> iced::Task<AppMessage>;",
    "}",
    "",
    "impl<M> IntoAppTask<M> for () {",
    "    fn into_app_task(self, _map: fn(M) -> AppMessage) -> iced::Task<AppMessage> {",
    "        iced::Task::none()",
    "    }",
    "}",
    "",
    "impl<M: Send + 'static> IntoAppTask<M> for iced::Task<M> {",
    "    fn into_app_task(self, map: fn(M) -> AppMessage) -> iced::Task<AppMessage> {",
    "        self.map(map)",
    "    }",
    "}",
  ];
}
