<div align="center">

# FlashLauncher

**按下 `Alt+Space`，把想运行的程序带到指尖。**

Rust + GPUI 打造的高性能 Windows 桌面启动器：多目录极速检索、数学表达式、原生质感 Settings 窗口与托盘常驻。

[![CI](https://github.com/Evlos/flashlauncher/actions/workflows/ci.yml/badge.svg)](https://github.com/Evlos/flashlauncher/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-2024%20edition-orange.svg)](https://www.rust-lang.org)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20%C2%B7%20x64%20%26%20ARM64-0078D6?logo=windows&logoColor=white)](#)
[![GPUI](https://img.shields.io/badge/UI-GPUI-6f42c1)](https://gpui.rs)

</div>

---

## ✨ 为什么是 FlashLauncher

| | |
|---|---|
| ⚡ **毫秒级启动** | 全局热键直达悬浮窗；后台并行扫描多个目录，输入即过滤，过滤耗时亚毫秒级 |
| 🎯 **为 Windows 打磨** | PerMonitorV2 高 DPI、DWM 圆角与深色标题栏、原生层级命中测试、跟随系统深浅色 |
| 🧠 **一框两用** | 同一个输入框既搜 EXE，也算数学表达式；结果是算式时回车即复制，不打断搜索 |
| 📊 **越用越顺手** | 持久化记录每个目标的打开次数，搜索结果优先按打开次数倒序排列，常用程序始终靠前 |
| 🧮 **最近计算即目标** | 成功复制算式结果后，`Calculator` 目标出现在默认列表中，展示上一次的算式与结果，回车即再次复制；列表右侧显示每个目标的使用次数 |
| 🗂️ **多目录管理** | Settings 中可视化添加/移除多个搜索目录，支持递归扫描与系统文件夹选择框 |
| 🖼️ **丝滑图标** | 后台线程按显示顺序预取 48px 图标，缓存命中即绘；UI 绘制路径零磁盘 I/O |
| 🪟 **原生质感 Settings** | 自绘 Windows 11 风格标题栏、最小化/最大化/关闭、Snap 与拖动；`Settings` 本身也是可搜索目标，支持大小写不敏感的任意片段匹配 |
| 🧩 **零外部运行库** | Release 静态链接 CRT，仅依赖 Windows 系统 DLL；清单内嵌 PerMonitorV2 与 Common Controls v6 |
| 🧪 **测试驱动** | 82 项单元/集成测试 + 35 项真实桌面端到端 UI 断言，CI 自动构建 x64 / ARM64 可执行文件 |

---

## 🖼️ 界面预览

<p align="center">
  <img src="docs/launcher.png" alt="FlashLauncher 悬浮窗" width="78%">
</p>
<p align="center"><sub>输入即过滤 · 图标与文件名/路径整块同心对齐 · 底部状态栏实时提示</sub></p>

<p align="center">
  <img src="docs/settings.png" alt="Settings 窗口" width="78%">
</p>
<p align="center"><sub>Windows 11 风格 Settings 窗口 · 多目录 / 热键 / 最大结果数 / 递归开关 · 原生标题栏</sub></p>

---

## 🚀 快速开始

### 下载可执行文件

前往 [Releases](https://github.com/Evlos/flashlauncher/releases) 或 [Actions](https://github.com/Evlos/flashlauncher/actions) 下载最新构建：

| 平台 | 产物 |
|---|---|
| Windows 10/11 x64 | `flashlauncher-windows-x64.zip` |
| Windows 11 ARM64 | `flashlauncher-windows-arm64.zip` |

解压后双击 `flashlauncher.exe` 即可。程序常驻系统托盘，**不会**显示主窗口；按 `Alt+Space` 呼出悬浮窗，输入关键字，回车启动。

### 从源码构建

前置：

- Windows 10/11（x64 或 ARM64）
- [Rust stable](https://rustup.rs/)（MSVC 工具链）
- Visual Studio Build Tools（MSVC 链接器；不需要 `rc.exe`，应用清单由链接器直接嵌入）

```powershell
git clone https://github.com/Evlos/flashlauncher.git
cd flashlauncher
cargo build --release
# 产物：target\release\flashlauncher.exe
```

Release 静态链接 CRT（`.cargo/config.toml` 中启用 `+crt-static`），拷到其它 Windows 机器可直接运行。

---

## ⌨️ 使用指南

| 操作 | 说明 |
|---|---|
| `Alt+Space`（可配置） | 呼出 / 收起悬浮窗；被占用时自动按回退链切换并气泡提示 |
| 直接输入 | 实时过滤 EXE 与内置 `Settings` 目标，忽略大小写；支持文件名 / 关键词前缀、包含与相对路径包含匹配 |
| 默认列表（空输入） | 列出全部 EXE、`Settings`，以及最近成功复制过结果的 `Calculator` 目标；`Calculator` 副标题显示 `上次计算：算式 = 结果` |
| 列表右侧 | 每个目标显示累计使用次数（`N 次`），0 次也显示；`Calculator` 的成功复制与再次复用都会计数 |
| 排序 | 匹配结果优先按打开次数倒序；次数相同时按匹配评分（前缀 > 包含 > 路径包含）与名称排序 |
| `↑` / `↓` | 逐项选择（自动滚动到可见位置） |
| `PgUp` / `PgDn` | 每次移动 5 项 |
| `Enter` | 启动选中程序并收起悬浮窗；选中 `Settings` 目标时打开设置；算式模式下复制结果 |
| `Esc` | 关闭悬浮窗 / 取消 Settings |
| 鼠标单击 / 双击 | 单击选中并把焦点还给输入框；双击直接运行选中的目标 |
| 拖动窗口顶部窄条 | 移动悬浮窗 |
| 点击别处 | 失焦 250ms 后自动隐藏（刚显示 800ms 内保护） |
| 输入 `Settings` 的任意连续片段 + `Enter` | 打开 Settings 窗口，例如 `sett`、`SETT`、`ettings`、`tings` 均可（不区分大小写，空输入时也作为目标列出） |
| 输入算式 + `Enter` | 结果复制到剪贴板并提示「已复制到剪贴板」，窗口保持打开；同时记录一次 `Calculator` 使用与本次算式/结果 |
| 选中 `Calculator` 目标 + `Enter` | 再次复制上一次的结果，窗口保持打开，并累加 `Calculator` 使用次数 |

### 托盘与全局热键

- 托盘图标左键呼出悬浮窗；右键菜单提供「打开启动器（显示生效热键）」与「退出」。
- 热键组合：`Alt` / `Ctrl`(`Control`) / `Shift` / `Win`(`Windows`) + `Space` / `Enter` / `Esc` / 字母 / 数字 / `F1`~`F24`，必须至少带一个修饰键。
- 配置的热键被其它程序占用时，自动依次尝试：`Ctrl+Alt+Space` → `Ctrl+Space` → `Alt+Shift+Space` → `Ctrl+Shift+Space` → `Ctrl+Alt+K`，并通过托盘气泡、tooltip 与状态栏告知实际生效的组合。
- 单实例运行：重复启动会把已有窗口唤出并退出新进程。

---

## ⚙️ Settings 窗口

`Settings` 是搜索列表中的一个内置目标，像其他目标一样支持大小写不敏感的前缀/包含匹配：输入 `Settings` 的任意连续片段（如 `sett`、`SETT`、`tings`）即可选中并回车打开设置窗口：

- **Windows 11 原生质感**：DWM 圆角、阴影与深色模式；自绘标题栏含应用图标、标题、最小化 / 最大化 / 关闭；通过原生 `WindowControlArea` 命中测试实现拖动、双击最大化、Snap 与标题栏按钮。
- **搜索目录**：列表展示全部目录，可逐个移除；支持文本框输入后点击「添加」或直接回车，也可点击「浏览…」调用系统文件夹选择框；校验目录存在、为目录且不重复。
- **全局快捷键**：保存前校验格式与修饰键；保存后动态重新注册并刷新托盘提示。
- **最大结果数**：校验 `10..=5000` 的整数。
- **包含子目录**：WinUI 风格开关。
- **保存 / 取消**：`保存` 或 `Ctrl+S` 写回 INI 并即时应用（更新目录、热键、重扫）；`取消`、`Esc` 或标题栏关闭按钮放弃修改。
- 校验或写入失败时窗口保持打开，错误条固定在滚动区域外始终可见。
- 支持窗口最小化 / 最大化 / 自由缩放（最小 `640×540`，默认 `780×740`，自动按显示器工作区夹紧）。

---

## 🧮 数学表达式

输入框同时是一个轻量计算器：识别为算式时，状态栏直接显示结果，回车复制到剪贴板。复制成功后，该次计算会与普通程序一样计入使用次数，并以 `Calculator` 目标出现在默认列表（空输入）中：副标题展示上一次的「算式 = 结果」，选中后回车可再次复制结果，同时继续累加使用次数。持久化记录写入配置旁的 `*.usage` 文件中；`Calculator` 不使用搜索词注入，只有默认列表会展示它。

| 记号 | 含义 |
|---|---|
| `+` `-` `*` `/` `%` | 加、减、乘、除、取余 |
| `^` | 幂，右结合（`2^3^2 = 512`） |
| `()` | 分组 |
| 数字 | `123`、`1.5`、`.5`、`1e3`、`2.5E-2` |
| 常数 | `pi`、`e` |

- 优先级（低 → 高）：`+ -` → `* / %` 与隐式乘法（`2(3+4) = 14`）→ 一元 `+ -` → `^` → 括号 / 函数。
- 三角函数使用弧度；`^` 右结合且一元负号优先级低于幂：`-2^2 = -4`。
- `round()` 采用 C 语义（半值远离零）；`log` 为 log10，`log2` 为 log2，`ln` 为自然对数。
- 一元函数：`sqrt abs sin cos tan asin acos atan sinh cosh tanh ln log log2 exp floor ceil round sign`
- 二元函数：`pow atan2 min max hypot`
- 结果格式：整数显示整数，其余等价 C `%.12g`（`pi*2` → `6.28318530718`）。

**判定规则（关键）**

1. 输入与某个 EXE 去 `.exe` 后完全同名（忽略大小写）→ 视为启动意图，例如目录里真有 `2+2.exe`；
2. `Settings` 不是特殊命令模式，而是搜索结果中的内置目标，与 EXE 一起按打开次数、匹配评分和名称排序；
3. 必须出现真正的二元运算符或函数调用才按算式处理；单个数字、常数、未知名称或非法字符一律当搜索词（`7-Zip`、`C++`、`x86`、`foo(1)`、`2`、`pi` 均可正常搜索）；
4. 确实是算式但求值失败时显示中文错误（如「表达式错误：除数为零」），回车不会复制或启动程序。

---

## 📝 配置

配置位于可执行文件同目录的 `flashlauncher.ini`（可用 `--config <路径>` 指定）。示例：

```ini
[Launcher]
Directory=D:\Install
ExtraDirectory=E:\Tools
Hotkey=Alt+Space
MaxResults=200
Recursive=1
```

- 多目录：`Directory=` 为第一个目录，其余目录以重复的 `ExtraDirectory=` 行写出（也接受重复 `Directory=`），自动去重。
- `MaxResults` 会自动夹在 `10..=5000`。
- `Recursive` 支持 `1/0/true/false`。
- **优先级**：命令行 > `flashlauncher.ini` > 内置默认值（默认目录 `D:\Install`、`Alt+Space`、`200`、递归）。

仓库中的 [`flashlauncher.ini.example`](flashlauncher.ini.example) 提供带注释的完整示例。

---

## 🛠️ 命令行

```text
flashlauncher [options]
```

| 参数 | 说明 |
|---|---|
| `--dir <路径>` | 覆盖搜索目录；可重复传入多个目录 |
| `--hotkey <组合>` | 覆盖全局快捷键 |
| `--recurse` / `--no-recurse` | 强制递归 / 仅扫描本层 |
| `--config <路径>` | 指定 INI 文件 |
| `--max-results <n>` | 覆盖最大结果数（夹在 10..=5000） |
| `--show` | 启动后立即弹出启动器 |
| `--settings` | 启动后立即打开 Settings 窗口 |
| `--list [文件]` | 不开界面列出扫描到的 EXE；给文件则写入 UTF-8 文件，否则输出到控制台 |
| `--calc "<表达式>"` | 求值，三态退出码：`0` 值 / `1` `ERROR: <原因>` / `2` `NOT_EXPR` |
| `--bench` | 性能基准（扫描、过滤、图标提取、UI 线程图标提取计数） |
| `--layout-check [--dpi N]` | 输出行布局几何并校验 `delta=0`（图标中心 == 文字块中心） |
| `--render-sample [bmp]` | 离屏渲染 6 行样本，配合 `--synthetic-icons` / `--layout-out <json>` / `--dpi N` |
| `-h`, `--help` | 显示帮助 |

**`--calc` 示例**

```text
> flashlauncher.exe --calc "sqrt(16)+pi"
7.14159265359

> flashlauncher.exe --calc "1/0"
ERROR: divide by zero        (exit code 1)

> flashlauncher.exe --calc "7-Zip"
NOT_EXPR                     (exit code 2)
```

**`--list` 示例**

```text
> flashlauncher.exe --dir D:\Install --list
目录: D:\Install  (递归=1)  共 260 个 EXE
  bin\mytool.exe
  ...
```

---

## 🏗️ 架构与性能

```mermaid
flowchart LR
    HK["全局热键 / 托盘"] --> PT["Win32 平台线程<br/>消息循环 · 单实例 · 气泡"]
    PT -->|async channel| C["Controller (GPUI 主线程)"]
    C --> W["后台扫描线程池<br/>Win32 并行枚举 · 去重排序"]
    W --> S["SearchIndex<br/>小写索引 · 同名表 · 过滤排序"]
    S --> UI["LauncherView<br/>GPUI 列表 / 输入 / 状态栏"]
    UI -->|显示顺序订单| IW["图标预取线程<br/>48px 提取 · 顺序重排"]
    IW --> IC["IconCache (≤4096)<br/>UI 仅 peek 缓存"]
    IC --> UI
    UI -->|选中 Settings 目标 + Enter| SV["SettingsView<br/>原生风格窗口"]
    SV -->|保存| C
    C -->|更新热键| PT
```

**关键设计**

- **扫描**：直接使用 `FindFirstFileEx` 同源的 Win32 目录枚举，工作队列并行遍历子目录；跳过符号链接 / 目录联接 / reparse point，避免环路与无用 I/O；结果确定性排序与去重。
- **过滤与排序**：预计算小写文件名/路径、同名 EXE 哈希集合与打开次数查找键；内置 `Settings` 目标与其他目标同样参与大小写不敏感的片段匹配；最近成功复制过结果的 `Calculator` 目标仅进入默认列表，与 EXE 一样按使用次数参与排序。结果先按打开次数倒序，再按匹配评分（前缀 0 / 包含 1 / 路径包含 2）与小写名称稳定排序，排序完成后再截断到 `MaxResults` 项。
- **列表右侧计数**：每一行右侧固定列显示该目标的累计使用次数，`0 次` 时弱化显示；`Calculator` 行副标题展示持久化保存的上一次算式与结果。
- **图标**：独立后台线程按当前显示顺序预取，优先 `PrivateExtractIconsW` 48px，回退 Shell 图标与通用 EXE 图标；新输入会合并/重排订单；缓存上限 4096；UI 绘制路径仅查缓存，未命中显示占位框。
- **窗口常驻**：Controller 持有索引、打开次数与图标缓存，悬浮窗关闭后重开立即可用；每次呼出在后台增量重扫。
- **打开次数记忆**：每次成功启动 EXE、打开 `Settings` 或成功复制算式结果/复用 `Calculator` 目标后，以规范化路径或保留键（`::settings` / `::calculator`）即时累加，并写入配置旁的 `*.usage` 文件（如 `flashlauncher.usage`）；算式与格式化结果以 `calc<TAB>expr<TAB>result` 同行持久化。文件不可写时仅内存计数，不影响启动器可用性。删除该文件即可清零历史。
- **原生集成**：Win32 平台线程负责全局热键、托盘图标/菜单/气泡与单实例广播；GPUI 负责 GPU 渲染、输入法、文本排版与窗口生命周期；`MOD_NOREPEAT` 避免长按抖动。
- **高 DPI 与外观**：内嵌 PerMonitorV2 清单；逻辑像素布局；Settings 使用 DWM 圆角/深色标题栏与原生命中测试。

**实测性能**（Windows 11 x64，125% DPI，`D:\Install` 递归 279 个 EXE）

| 指标 | 结果 |
|---|---|
| 全量扫描（冷 / 热） | ~175 ms / ~252 ms |
| 关键字过滤 | 0.002 ~ 0.086 ms |
| 图标提取 279 个（冷 / 热） | ~465 ms / ~422 ms |
| UI 线程图标提取次数（首帧 / 50 帧） | **0 / 0**（确定性计数断言） |
| UI 数据路径 7 行（首帧 / 50 帧） | 0.002 ms / 0.01 ms |

> 复现：`flashlauncher.exe --config <ini> --bench`。`repaint` 行度量 UI 数据路径与缓存查找；核心回归点是「绘制路径绝不触发图标提取」。

---

## 🧪 测试与质量

| 层级 | 内容 |
|---|---|
| 单元测试（67） | 表达式求值与格式化、配置解析/写回/多目录校验、热键解析与回退链、目录扫描、搜索排序与打开次数主排序、`Settings` 片段匹配、`Calculator` 最近目标与算式/结果持久化、打开次数持久化/损坏容错/大小写路径归一化、状态栏文案、行布局各 DPI、图标缓存与计算器图标、Win32 图标提取与并发、剪贴板 |
| 集成测试（15） | `--calc` 三态与精确数值；`--list` 格式/UTF-8/排序/配置优先级/多目录；`--layout-check` 多 DPI；`--render-sample` 逐像素断言（图标墨迹 == 声明矩形、图标中心 == 文字块中心、选中背景与文字墨迹）；`--bench` 零 UI 提取断言；真实 `ShellExecuteEx` 启动靶子 |
| 端到端 UI（35 项） | 真实桌面驱动：过滤、回车启动并隐藏、启动次数持久化、二次启动唤起、算式剪贴板、默认列表复用 `Calculator` 目标并复制上次结果、`Calculator` 次数与算式持久化、热键切换、失焦自隐、`SETT` 片段匹配打开 `Settings`、`Settings` 打开次数持久化、非法热键拦截、添加目录、改热键/上限/递归并写回、新热键生效、标题栏关闭/重开/Esc |

```powershell
cargo test
powershell -ExecutionPolicy Bypass -File tests\ui_smoke.ps1
```

### 持续集成

`.github/workflows/ci.yml` 在每次 push / pull request 时运行：

1. **Test & Lint**（`windows-latest`）：`cargo fmt --check` → `cargo check --all-targets --locked` → `cargo test --locked`。
2. **Build**（矩阵）：

| Runner | Target | 产物 |
|---|---|---|
| `windows-latest` | `x86_64-pc-windows-msvc` | `flashlauncher-windows-x64.zip` + `.sha256` |
| `windows-11-arm` | `aarch64-pc-windows-msvc` | `flashlauncher-windows-arm64.zip` + `.sha256` |

推送 `v*` 标签时，CI 会自动创建 GitHub Release 并附带两个架构的压缩包与校验和。

---

## 📁 项目结构

```text
flashlauncher/
├─ .cargo/config.toml           静态 CRT（x64 / ARM64）
├─ .github/workflows/ci.yml     Test + 多架构构建 + 标签自动发布
├─ app.manifest                 PerMonitorV2 / Common Controls v6 / asInvoker
├─ build.rs                     通过链接器嵌入清单
├─ Cargo.toml / Cargo.lock
├─ flashlauncher.ini.example    带注释的配置示例
├─ LICENSE                      MIT
├─ docs/                        界面截图
├─ src/
│  ├─ main.rs                   入口：CLI 分发、单实例、平台线程、GPUI 启动
│  ├─ calc.rs                   词法/递归下降求值、%.12g、算式判定
│  ├─ config.rs                 INI 读写、多目录校验、命令行覆盖
│  ├─ hotkey.rs                 热键解析与回退链
│  ├─ scanner.rs                Win32 并行 EXE 扫描
│  ├─ search.rs                 过滤排序、内置目标、查询分类、状态栏文案
│  ├─ usage.rs                  打开次数统计与持久化（`*.usage`）
│  ├─ layout.rs                 行几何模型（--layout-check / --render-sample）
│  ├─ launcher.rs               ShellExecuteEx / 剪贴板 / 图标提取 / 运行时图标
│  ├─ icon_cache.rs             线程安全图标缓存与 RenderImage 转换
│  ├─ platform.rs               热键、托盘、菜单、气泡、单实例消息线程
│  ├─ cli.rs                    CLI 解析与诊断模式
│  └─ ui/
│     ├─ controller.rs          状态协调：扫描、图标预取、窗口与配置应用
│     ├─ launcher_view.rs       悬浮窗视图
│     ├─ settings_view.rs       Settings 窗口视图
│     ├─ text_input.rs          单行输入控件（选区、IME、剪贴板）
│     └─ theme.rs               配色方案
└─ tests/
   ├─ cli_calc.rs / cli_list_config.rs / cli_diagnostics.rs / launch_marker.rs
   ├─ ui_smoke.ps1              真实桌面端到端 UI 冒烟脚本
   └─ fixtures/                 标记靶子程序与构建脚本
```

---

## ❓ 运行环境与说明

- 仅支持 **Windows 10/11**（x64 与 ARM64）；目标是启动 Windows 可执行文件并集成 Win32 热键/托盘能力。
- 索引 `*.exe` 文件；不解析 `.lnk` 快捷方式与 PE 版本信息。
- 硬件加速渲染依赖 D3D11（由 GPUI 提供）。
- Release 版不包含独立调试符号；诊断模式输出均为纯文本 / JSON / BMP，便于脚本与性能回归。

---

## 📄 License

[MIT](LICENSE) © Evlos
