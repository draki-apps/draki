# Draki 零 JS 前后端分离架构设计

> 状态说明：核心架构、双原生引擎（Iced 0.14 & GPUI 0.3，覆盖桌面端与 `wasm32-unknown-unknown` WebAssembly）、零拷贝 `draki_ops` 推导、Debug 栈帧自动拆分（Outlining）、外置多格式语言包国际化（`@draki/i18n` & `draki-plugin-i18n`）、毒化自愈锁与插件线程隔离（`ClosePolicy` / `PluginTaskWorker`）、`updater-plus` 流式差分更新、19 个插件 `MockIoHub` 确定性测试及生产级 JSON-RPC 2.0 IPC DevTools 已全部落地；文中标注 `[Phase 2]` 的条目为下一阶段演进设计。

## 1. 问题定义

Draki 采用编译期部分求值（Partial Evaluation）将 TSX 视图编译为原生 Rust（**Iced 0.14** 与 **GPUI 0.3**，直接编译至 macOS / Linux / Windows 桌面端与 `wasm32-unknown-unknown` WebAssembly，无独立 DOM/Web 引擎），终产物**零 JS 运行时**。在缺少 JS 执行引擎的约束下，传统前后端分离会撞上三难困境：

1. **编译器膨胀与语法幻觉**：若尝试把任意 JS 表达式和状态变更翻译为 Rust，编译器必须维护庞大的 JS AST 重写逻辑，同时制造“看似在写 JS、实则随时触发不支持错误”的语法幻觉。
2. **Rust 后端 UI 污染**：若因前端无法执行逻辑而把所有状态与过滤函数下沉到 Rust，业务结构体会被 `sidebar_open`、`modal_open`、`draft_name`、`query`、`pane_grid::State` 等纯视图字段和 `filtered_*` getter 污染。
3. **三端割裂与双向绑定失控**：若由 TSX 反向生成 `PageView` 代码供 Rust 导入，或引入双向绑定（`bind`），业务层、视图状态层与渲染层会形成多写路径，破坏单一数据源（SSOT）。

**架构红线**：零 JS 运行时；严格单向数据流（**严禁双向绑定**）；零语法幻觉（前端只暴露 IDE 自动补全可见的显式算子）；后端模块不引入任何 UI 概念。

---

## 2. 子问题拆解与解决策略

按五个正交工程视角（职责边界、推导与类型安全、动态样式、响应式闭环、性能与所有权）拆解如下：

### 2.1 职责边界与正交双状态壳（边界与所有权视角）

- **判定准则（拔掉 GUI 测试）**：剥离图形界面、仅以 CLI/单测驱动时仍必须存在的数据与业务动作，归手写 Rust（`#[draki_model]`、`#[draki_actions]`）；仅服务交互展示的瞬态状态（弹窗开关、搜索词、表单草稿、筛选 Tab、分屏控件态），归 TSX `useUiState`。
- **正交状态组合**：编译器为每个页面独立生成 `*_ui::UiState` 与 `*_msg::Message`，再由 `*_combined` 组合为 `State { pub data, pub ui }` 与 `Message { Data, Ui, Batch }`。
- **原子跨层提交**：TSX 通过 `batch(actions.createProject(draftName, ...), setDraftName.clear, setCreateOpen(false))` 在单次交互中按序派发业务动作与本地 UI 清理。Rust 后端只接收纯业务参数，完全不感知草稿或弹窗存在。
- **单向数据流约束**：父组件仅向下传递只读 `Expr` 与显式回调；禁止子组件反向拷贝父 props 为本地状态，禁止任何双向绑定语法。

### 2.2 零 AST 前端推导与防幻觉（编译器与类型安全视角）

- **1:1 算子直译**：不解析 JS 表达式，不发明独立 DSL。TS 侧提供强类型链式句柄 `BoolExpr` / `StrExpr<T>` / `NumExpr` / `ListExpr<T>` / `OptionExpr<T>`，每个方法直接构造 IR 节点 `op_call`，由 `@draki/gpui-core` 与 `@draki/iced-core` 1:1 打印为无依赖纯 Rust 库 `crates/draki-ops` 的函数调用。
- **消除语法幻觉**：所有受支持能力均收敛在类型方法签名中（如 `.filter()`、`.containsCi()`、`.eq()`、`.select()`、`.branch()`、`.each()`）。若用户在 TSX 中对 `Expr` 误用原生 JS 运算（`===`、`!`、模板字符串插值），`Proxy` 的隐式转换守卫在编译期立即抛出 `StaticEvalError` 阻断构建。

### 2.3 声明式动态样式（样式与组件 UX 视角）

- **废除分叉模板与 LISP 算子**：既不复制整棵 JSX 子树来切换高亮样式，也不引入 `when(cond, clsA, clsB)` 这类嵌套算子。
- **复用标准 Tailwind `data-*` 变体**：组件通过 `data-active={cond}` 或 `data-mode={mode}` 绑定条件，样式直接书写 `data-[active]:bg-zinc-900`、`dark:data-[active]:text-white`、`hover:data-[active]:...`（任意修饰符顺序，100% 兼容 `cva` 与 `twMerge`）。
- **静态折叠与线性覆写**：字面量 `data-*` 在编译期常量折叠为零运行时开销；动态 `data-*` 在样式构造前提前求值 `let __draki_dN: bool`，按规则列表线性覆写样式，复杂度 $O(N)$，避免状态组合爆炸。

### 2.4 响应式闭环、推送与防抖（状态与并发视角）

- **推导自动蔓延**：引擎每次执行状态变更后自动触发 `view()` 重算。前端 `draki_ops` 推导值类似 SQL View，不在内存中保留二次副本，天然与 `state.data`、`state.ui` 保持强一致。
- **异步与外部推送（替代轮询）**：业务异步方法通过 `#[draki(then = "callback")]` 映射为原生异步任务（`iced::Task::perform` / `GpuiEffect::Spawn`）；文件监听、定时任务、IPC 等外部变更由 Rust 通过 `AppHandle` / `Subscription` 主动推入应用消息流，彻底消除 WebView 时代的前端轮询。
- **显式副作用（替代 `useEffect`/`watch`）**：禁止隐式状态侦听器。前端交互走显式事件与 `batch()`；后端需要触发界面反馈（如提示、跳转、剪贴板）时，采用一次性 UI Effect 显式派发。
- **值级防抖 `[Phase 2]`**：将防抖绑定在轻量标量 `Expr` 上：`const debounced = query.trim().debounce(300, { onCommit?: actions.search })`。编译器在 `UiState` 中仅分配一份防抖槽位与可取消任务句柄，下游多组件共用同一防抖值而不重复计时；禁止对大型 `ListExpr` 启用值级防抖，避免整表克隆。

### 2.5 公共子表达式提升、零拷贝算子与 Debug 栈帧收敛（性能与 Rust 语义视角）

- **自动 CSE 提升与循环不变量外提**：当同一 `op_call` / `method_call`（如 `visibleProjects`）在同一 `view()` 中出现 `>= 2` 次，或位于 `<For>` 循环体内但与循环项无关时，`ViewHoistPool` 自动在 `view()` 顶部生成 `let __draki_cN = ...;`，确保单帧仅求值一次。
- **零拷贝只读过滤（`draki_ops::filter_ref`）与零分配大小写折叠**：当 `.filter(...)` 仅用于只读链路（`<For each={list.filter(...)}>`、`.each()`、`.len()`、`.isEmpty()`、`.any()`、`.all()`、`.count()` 或链式 `.filter().filter()`）时，编译器自动发射 `draki_ops::filter_ref(&list, ...)` 返回 `Vec<&'a T>`，**无需元素实现 `Clone` 且零元素克隆**；`str_contains_ci`、`str_eq_ci`、`str_starts_with_ci` 采用 ASCII 字节窗口快路径 + 纯栈上 Unicode `CaseFolding.txt` 流式折叠器（`FoldedStrIter`），实现**零堆内存分配**。
- **泛型借用吸收**：`crates/draki-ops` 统一以 `impl AsRef<str>` 与 `impl AsRef<[T]>` 定义参数签名，嵌套 `.trim()` / `.select()` 在字符串算子参数位自动折叠为 `&str` 借用切片；生成代码零冗余 `.clone()` 且通过 `clippy -D warnings`。
- **Debug 栈帧自动拆分（`#[inline(never)]` Outlining）与大状态装箱**：双引擎代码生成器按子树权重自动将大型 `<Show>` 分支、`<For>` 循环体、弹窗/分屏容器、长 MDX 兄弟块及快捷键匹配块拆分为 `#[inline(never)]` 辅助函数，配合 `render_svg_icon` 紧凑静态 SVG 构造器、阈值化 `Box<State>` 与 `BOX_FUTURE_THRESHOLD` 大 Future 自动装箱，消除 Windows（1 MiB 栈）与 macOS（8 MiB 栈）Debug 模式栈溢出。

---

## 3. 模块化架构（数据流视图）

系统以单向编译流水线驱动：手写 Rust 业务契约生成类型安全的 TS 句柄，TSX 部分求值产出目标无关 IR，最终发射为纯原生 GPUI 0.3 或 Iced 0.14 Rust 模块（同时支持桌面端与 WebAssembly）。

| 阶段 | 模块路径 | 输入 | 核心职责 | 输出 | 状态 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 契约宏 | `crates/draki-contract` | 手写 `app/**/{page,layout}.rs` | 提供 `#[draki_model]` / `#[draki_actions]` / `#[draki_enum]`，剥离 `#[draki(...)]` 属性 | 可独立编译单测的纯业务 Rust 模块 | 已实现 |
| 算子库 | `crates/draki-ops` | 运行期 `data` / `ui` 引用 | 提供 `filter_ref` 零拷贝过滤、零分配 Unicode 大小写折叠及数值/逻辑/Option 纯函数算子 | 衍生视图值（供 `view()` 消费） | 已实现 |
| 契约生成 | `packages/core/src/contract*.ts` | Rust 源码 AST 扫描 | 解析字段、枚举与方法签名，生成 `RustContractSpec` | `app/**/.draki/{page,layout}.gen.ts` | 已实现 |
| 视图求值 | `packages/core/src/{ops,state,desugar,guard}.ts` | TSX 页面 + `.gen.ts` | 执行惰性自顶向下部分求值：收集 `useUiState`、`batch()`、`Expr<T>`、`data-[...]:` 并校验守卫 | Canonical H-Tree IR（`IrDocument`） | 已实现 |
| 双引擎代码生成 | `packages/{gpui-core,iced-core}/src/**` | `IrDocument` + `RustContractSpec` | 发射 `*_msg`、`*_ui`、`*_combined`、只读 `filter_ref` CSE 提升、`#[inline(never)]` Outlining 及动态样式 | `src/generated/mod.rs`（经 `rustfmt`） | 已实现 |
| 核心运行时 | `crates/draki-runtime` | 纯 Rust 核心库 | 提供目标无关 `Location` / `Router` / `ThemeContext` / `AnimClock` / `ClosePolicy` / `PluginTaskWorker` 异步卸载 / 毒化自愈锁（`lock_or_recover`）/ `resource_path` / `MockIoHub`（19 插件确定性测试）与栈安全原语 | 跨 Iced / GPUI（桌面端与 WASM）复用的共享运行时 | 已实现 |
| 原生配套与诊断 | `crates/{draki-gpui-core,draki-iced-core,draki-devtools}` | 按需 Cargo feature | 提供 GPUI 0.3 / Iced 0.14 宿主、`motion` / `chart` / `lottie` 渲染适配及休眠零开销 JSON-RPC 2.0 IPC DevTools | 原生桌面与 `wasm32-unknown-unknown` 产物 | 已实现 |
| 落地验证 | `examples/*`（11 个示例）+ `tests/bdd` | 全双引擎与 WASM 示例矩阵 | TS/Rust 套件、`pnpm test:perf` 零分配预算门禁、3 OS × 2 引擎 23 场景 BDD 视频录制验证 | 全矩阵测试 + Clippy 零警告 | 已实现 |

**数据流转关键边界**：
1. `*.rs` → `.draki/*.gen.ts`：单向契约投影。Rust 是业务模型与 Action 签名的唯一真相源；TS 侧仅消费自动生成的只读 `model` 与强类型 `actions`。
2. `*.tsx` → `IrDocument`：编译期一次性执行。所有组件嵌套、`cva`、`twMerge`、静态样式与常量条件在此阶段完全折叠，不进入终产物。
3. `IrDocument` → `*_combined` + `view()`：物理隔离 `self.data` 与 `self.ui` 的写路径，仅在 `view()` 阶段按只读引用汇合推导最终渲染树。

---

## 4. 架构与数据流图示

### 4.1 编译期流水线与运行期单向闭环

```kroki-mermaid
flowchart LR
    subgraph CompileTime["编译期（Zero-JS Build Pipeline）"]
        RS["手写业务 Rust: #[draki_model] / #[draki_actions]"]
        PARSER["@draki/core: Contract Parser"]
        GEN["生成强类型契约: .draki/page.gen.ts"]
        TSX["TSX 视图: useUiState / Expr / data-* / batch"]
        EVAL["@draki/core: Partial Eval + Guard"]
        IR["Canonical H-Tree IR (IrDocument)"]
        EMIT["@draki/gpui-core & @draki/iced-core: Combined + Ops + Outliner"]
        OUT["src/generated/mod.rs (Pure Rust)"]

        RS --> PARSER --> GEN --> TSX
        TSX --> EVAL --> IR --> EMIT --> OUT
        PARSER --> EMIT
    end

    subgraph Runtime["运行期（Native GPUI 0.3 / Iced 0.14 · Desktop & WASM）"]
        SUB["AppHandle / Subscription (外部推送)"]
        MSG["Message::{Data, Ui, Batch}"]
        UPD["State::update(&mut self)"]
        DATA["state.data (业务态)"]
        UI["state.ui (视图瞬态)"]
        VIEW["view(&self): CSE filter_ref + draki_ops + data-*"]
        GPU["GPUI / Iced GPU 渲染引擎"]

        SUB --> MSG
        GPU -- "显式事件 / batch()" --> MSG
        MSG --> UPD
        UPD -- "Data" --> DATA
        UPD -- "Ui" --> UI
        DATA -- "&self 只读" --> VIEW
        UI -- "&self 只读" --> VIEW
        VIEW --> GPU
    end

    OUT -. "cargo build" .-> Runtime
```

### 4.2 混合 `batch()` 原子派发与后端推送时序

```kroki-plantuml
@startuml
actor User
participant "Native View\n(view + draki_ops)" as View
participant "Combined State\n(state.data + state.ui)" as State
participant "Business Model\n(app/projects/page.rs)" as Data
participant "UiState\n(generated *_ui)" as Ui
participant "Async Task / AppHandle\n(Async Backend)" as Async

User -> View: 点击 Create 按钮
View -> State: Message::Batch([Data(CreateProject(draft)), Ui(ClearDraft), Ui(SetOpen(false))])
activate State
State -> Data: update(CreateProject(name, desc, tpl))
Data --> State: 更新 projects / status，返回异步任务
State -> Ui: update(ClearDraft) & update(SetOpen(false))
Ui --> State: 清空草稿并关闭弹窗
State -> View: 触发 view(&self) 重算
deactivate State

View -> View: CSE 提升 let __draki_c0 = draki_ops::filter_ref(...)
View -> View: 计算 let __draki_d0 = ... (data-* 样式条件)
View --> User: 渲染最新列表与已关闭的弹窗

Async -> State: 异步回调推入 Message::Data(...)
State -> Data: 更新业务状态
State -> View: 自动触发 view(&self) 蔓延更新
@enduml
```

---

## 5. BDD 测试场景与核心伪代码

### 5.1 BDD 验收场景

```gherkin
Feature: Draki 零 JS 前后端分离与单向数据流

  Scenario: 后端契约通过拔掉 GUI 测试
    Given 业务模块 app/projects/page.rs 使用 #[draki_model] 与 #[draki_actions] 标注
    When 剥离所有 TSX 视图与 UI 依赖并执行 cargo test
    Then 业务结构体不包含任何弹窗、草稿或控件内部字段，且全部业务单测通过

  Scenario: 只读链式 draki_ops 推导自动提升为零拷贝 filter_ref 并阻断 JS 语法幻觉
    Given 页面通过 model.projects.filter(...containsCi(query.trim())) 构造 visibleProjects
    And visibleProjects 同时用于 .len()、.isEmpty() 与 .each()
    When 执行 draki build 编译页面
    Then view() 顶部生成唯一一条 let __draki_c0 = draki_ops::filter_ref(...) 供三处零克隆复用
    And 若 TSX 中对 Expr 使用 "===" 或 "!" 隐式求值，编译器抛出 StaticEvalError

  Scenario: Tailwind data-* 静态折叠与动态覆写
    Given 组件声明 class="bg-white data-[active]:bg-zinc-900 dark:data-[active]:bg-zinc-100"
    When data-active 绑定静态布尔常量 true
    Then 编译期直接折叠为静态样式，不生成运行时条件分支
    When data-active 绑定动态 BoolExpr
    Then 提前计算 let __draki_d0: bool，按规则线性覆写样式

  Scenario: 混合 batch() 原子更新业务态与 UI 态
    Given 表单提交按钮绑定 batch(actions.createProject(draftName), setDraftName.clear, setOpen(false))
    When 用户触发点击事件
    Then 运行期派发单一 Message::Batch，依次执行 state.data.update 与 state.ui.update
    And 所有异步副作用合并派发，Rust 后端不感知草稿与弹窗状态

  Scenario: [Phase 2] 标量表达式值级防抖在多组件间共享
    Given 搜索输入定义 const q = query.trim().debounce(300) 且被列表与计数徽章共同引用
    When 用户 100ms 内连续输入 3 个字符
    Then 仅在 UiState 中维护一个共享防抖槽与可取消任务，前两次计时被中止
    And 300ms 静默后仅提交一次更新并同步蔓延至全部消费组件
```

### 5.2 核心伪代码

**1) 正交组合态 `update()` 与 `Batch` 分发**

```text
fn State::update(&mut self, msg: Message) -> Task<Message>:
  match msg:
    Message::Data(m) => self.data.update(m).map(Message::Data)
    Message::Ui(m)   => self.ui.update(m).map(Message::Ui)
    Message::Batch(items) =>
      Task::batch(items.into_iter().map(|sub| self.update(sub)))
```

**2) `draki_ops` 只读零拷贝 `filter_ref` 与 CSE 公共子表达式提升**

```text
fn emit_op_call(expr, pool, ctx):
  if expr.op == "filter" and pool.is_read_only_eligible(expr):
    return pool.intern(expr, || render_filter_ref_call(expr, ctx)) // -> "__draki_cN: Vec<&T>"
  if pool.is_eligible(expr):          // 非循环内出现 >= 2 次，或循环体内不变量
    return pool.intern(expr, || render_draki_ops_call(expr, ctx))  // -> "__draki_cN"
  return render_draki_ops_call(expr, ctx) // -> "draki_ops::<op>(&arg0, |u| ...)"
```

---

## 6. 核心实现接口

仅定义模块间契约接口与生成态骨架（具体实现见对应源码）。

**1) Rust 契约解析输出（`packages/core/src/types/contract.ts`）**

```ts
export interface RustContractSpec {
  rsPath: string;
  genTsPath: string;
  structName: string;
  messageName: string;
  enums: ContractEnum[];
  fields: ContractField[];
  methods: ContractMethod[]; // kind: "getter" | "action" | "async_action" | "callback"
}
```

**2) 算子 IR、混合动作与动态样式契约（`packages/core/src/types/{expr,ir}.ts`）**

```ts
// IrExpr 中的 draki_ops 算子分支（节选）
export type IrExpr =
  | { kind: "op_call"; op: string; args: IrExpr[]; is_list?: boolean }
  | { kind: "op_lambda"; params: string[]; body: IrExpr }
  | { kind: "op_var"; name: string; path?: string[] };

export interface CombinedActionBinding {
  kind: "combined_action";
  actions: Array<ContractActionBinding | LocalActionBinding>;
}

export interface IrDataStyleRule {
  attr: string;
  value?: string;
  cond: IrValue;
  props?: Record<string, IrValue>;
  states?: Partial<Record<InteractionState, Record<string, IrValue>>>;
  dark_props?: Record<string, IrValue>;
  dark_states?: Partial<Record<InteractionState, Record<string, IrValue>>>;
}
```

**3) 正交双状态生成骨架（`packages/{iced-core,gpui-core}/src/...`）**

```rust
pub struct State {
    pub data: super::page::State,       // 手写业务态（可独立脱离 GUI）
    pub ui: super::page_ui::UiState,    // 编译器生成的瞬态 UI 与控件态
}

pub enum Message {
    Data(super::page_msg::Message),
    Ui(super::page_ui::UiMessage),
    Batch(Vec<Message>),
}
```
