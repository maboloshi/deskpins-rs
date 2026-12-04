# 交接：native-ui 下一轮（小巧 / 高效 / 修 bug）

写于 2026-12-04，作者：上一轮会话（review + 修复 + pin 模式资源归因）。

## 0. 直接可用的开场提示词

把下面整段作为新对话的第一条消息：

---

项目：`D:\App\github项目\deskpins-rs`（DeskPins 1.32 的 Rust 复刻，原生 Win32 UI + 独立引擎线程）。
分支：`native-ui`，起点 `3a1acd5`（15 个提交已在 `docs/handoff-native-ui.md` 里列明）。**先读 `docs/handoff-native-ui.md` 和 `docs/native-ui.md`。**

本轮目标，三条，按此优先级：**小巧 → 高效 → 修 bug**。

- **小巧**：当前 release 产物 443,392 B。先量化再动手：`cargo bloat`/`dumpbin` 看谁占地方，逐项 A/B（如 `profile.release` 加 `panic="abort"`、裁剪 `Cargo.toml` 里没用到的 windows 特性、评估 serde_json 的必要性）。每项改动给出前后字节数对比，没有收益就不合入。
- **高效**：常驻已是 11.1 MB / 5 线程 / 140 句柄（托盘空转）。可看：主线程 80 ms `WM_TIMER` 轮询 → 改事件驱动；图钉跟踪定时器是否可省。用 PowerShell 采样证明前后差异。
- **修 bug**：清单见交接文档第 4 节，优先 Auto-Pin 的级联自触发。

流程：**先审计 → 给报告（证据 + 选项 + 推荐）→ 等我确认再改**；一次一个主题，改完跑门禁、分组签名提交、不 push；行为变更同步 `docs/native-ui.md`。

GUI 交互测试一律在**虚拟桌面 2** 跑（脚本 `$env:TEMP\vdtest.ps1` 会自动切过去并切回来），不要在你的桌面 1 上注入鼠标/键盘。

---

## 1. 起点状态（核对用）

- 分支 `native-ui`，HEAD `3a1acd5b55577901b113c642429fed1066b932ac`，比 `f6f910c`（上一轮 review 的基线）多 **15 个提交**。
- 工作树干净，除两个未跟踪文件：`NATIVE_UI_PROMPT.md`（上一轮任务提示，仓库根）、`docs/asset-prompts.md`（**不是本项目会话创建的**，别删别提交，先问用户）。
- 未推送。
- 门禁基线：`cargo fmt --check` 通过、`cargo clippy --all-targets` 0 警告、`cargo test` **7 passed**、release **443,392 B**。

## 2. 上一轮做了什么（15 个提交）

review 结论 + 修复，全部在 `native-ui`：

| 提交 | 主题 |
|---|---|
| `3d97d0f` | 托盘手势去重（v4 一次点击两条回调）+ 恢复 `double_click_tray` |
| `fb5436c` | 主窗口改隐藏顶层窗口（`HWND_MESSAGE` 收不到广播） |
| `e8fd41a` | 热键注册失败回滚配置并回写磁盘；拒绝重复组合 |
| `ed40804` | pin 模式 Esc 轮询 + 捕获丢失取消 |
| `8feb6d3` | 开机启动项以 Run 键为准 + 失败提示 + 回滚 |
| `f6444f6` | 模态循环期间不重入 `App`（潜在 UAF） |
| `76b34ed` | `CreateMutexW` 失败即退出 |
| `19cfb5a` | 配置原子写 + 损坏文件转 `.bak` + 数值 clamp |
| `0eaaae5` | DWM 属性 19 回退、About 图标/链接兜底 |
| `cb58378` | owner-draw 用控件字体（`ControlFont` 守卫） |
| `969382d` | config clamp 单测 |
| `da8df06` | 文档：pin 模式如何结束 |
| `8151137` | **pin 模式不激活**（根因修复，见第 3 节） |
| `12c9cae` | 每次进 pin 模式泄漏一个光标句柄 |
| `3a1acd5` | 图钉窗口不激活显示（不抢焦点） |

## 3. 已查明的关键结论（别再重复调查）

**pin 模式那 40 MB 是输入法栈，不是泄漏。** 插桩证明跳升全部发生在 `CreateWindowExW` 内：窗口创建即激活 → 建立输入上下文 → Windows 把 `textinputframework`、`CoreMessaging` 和本机搜狗/讯飞 IME 的约 30 个 DLL 装进进程（11.8 MB → 56.5 MB、句柄 140 → 362、线程 5 → 11）。

- 原版 DeskPins 的 `MainWnd::cmNewPin` 用的是 `WS_EX_TOPMOST|WS_EX_TRANSPARENT|WS_EX_TOOLWINDOW` + `WS_POPUP|WS_VISIBLE` + `SW_SHOW`，**原版同样会付这笔**。
- 现在改成 `WS_EX_NOACTIVATE`、创建时不带 `WS_VISIBLE`、`SW_SHOWNOACTIVATE`，进入 pin 模式 **11.3 MB → 13.1 MB、5 线程、155 句柄**。
- **第一次真实点击**仍会触发这次加载（任何 Win32 窗口收到真实输入都会），日志显示在我们代码执行之前 `textinput=true`。要彻底避免只能不用"窗口 + SetCapture"（改 `WH_MOUSE_LL` 钩子）——不建议。
- 连续进出 4 次：句柄 361→448→443→448、线程稳定 13，**只加载一次，不是泄漏**。

## 4. 待办（按优先级，均已给出证据位置）

**P1 级**

1. **Auto-Pin 自触发级联**：`engine.rs` 的 `WM_QUEUE_WINDOW` 直接 `pin_window`，绕过交互路径的 `has_pin` 检查；`autopin.rs` 把空 pattern 当"匹配全部"，且 `idProcess/idThread=0` 全进程监听。一条 `{"title":"","class":""}` 规则会为自己的图钉再触发。先写复现（临时规则 + 造窗口），再改。
2. **单实例"检测失败"语义**：原版 `App::chkPrevInst` 在检测不到互斥体时问用户"仍要继续？"，我们直接 `err_single_instance` 退出。偏低风险，用户已问过要不要对齐原版，尚未拍板。

**P2 级**

3. `pin.rs::remove_all_pins` 无上限 `while (FindWindow(...)) DestroyWindow(...)`，忽略失败；`engine` 的 cleanup 会走到，可能卡住 `join`。加计数上限 + 失败即退出。
4. `SetTimer`/`KillTimer` 返回值全部未检查（`engine.rs` autopin 定时器、`pin.rs` 跟踪定时器）；失败时 autopin 队列永不清空。
5. `options.rs::key_name` 缺 Home/End/Insert/Delete/PgUp/PgDn/小键盘 → 选项里显示 `VK 24` 这种文本；`hotkey_text` 无测试。
6. 选项热键页未发 `HKM_SETRULES`，用户能录到无修饰键组合，点确定才报错；`err_hotkey_format` 文案还是"Ctrl+F11 格式"时代的说法。
7. 死资源：`resources/pin_tmp_32.png`、`resources/settings.rc`、`*.hex`、`*.svg`（`include_bytes!` 只用了 `pin.bmp`、三个 `.cur`、两个 lang json）。
8. `win32_raw.rs` 注释过时（说这些函数 windows-rs 0.58 未暴露，实际部分已能直接导入）；`CreateMutexW(bool)` 与 Win32 `BOOL` 宽度不符。

**测试缺口**

9. 引擎侧 0 单测（`engine/pin/overlay/autopin/hotkey` 五个文件没有 `#[cfg(test)]`）。建议先补"钉同一窗口两次是幂等""注册失败要回滚"这类不变量。
10. 端到端断言缺失：目前只能证明"点一下生成图钉、点图钉移除"，无法断言"钉的确实是我点的那个窗口"。做法：在目标进程内自测（造窗口的进程自己验证 `WS_EX_TOPMOST`），别再用跨进程坐标。

## 5. 环境与约定（踩过的坑）

**门禁**：`cargo fmt --check`、`cargo clippy --all-targets`（要求 0 警告）、`cargo test`、`cargo build --release` 并记录字节数。

**提交**：一主题一提交、`git add <具体文件>`（禁 `-A`）、commit 自动 GPG 签名、不 push。

**GUI 测试**：必须切到虚拟桌面 2。现成脚本 `C:\Users\沙漠之子\AppData\Local\Temp\vdtest.ps1`（`pwsh -NoProfile -File` 直接跑；它自己切走、跑完切回，含 target 窗口、资源采样、Esc/点击流程）。测试用的小工具源码在 `%TEMP%\pinprobe`（可重建）。

**已知坑（都踩过）**

- `SetWindowLongPtrW` 的 `nIndex` 对窗口额外字节是**字节偏移**，不是槽位号；写 `1` 会把指针前半截改坏。要按 `size_of::<*mut c_void>()` 取偏移。
- `HWND_MESSAGE` 窗口**收不到广播**（`TaskbarCreated`/`WM_SETTINGCHANGE`/`WM_ENDSESSION`），主窗口必须是普通隐藏顶层窗口。
- v4 托盘：一次物理点击会同时投递 `WM_LBUTTONUP`+`NIN_SELECT`、`WM_RBUTTONUP`+`WM_CONTEXTMENU`，必须去重。
- `GetAsyncKeyState` 对无焦点线程有约 0.5 s 的可见延迟，Esc 取消实测就是 0.4–0.6 s 生效，属预期。
- 跨进程 `GetWindowRect`/`WindowFromPoint` 在 150% 缩放 + 多显示器下坐标会对不上，别用它验证"点到了哪个窗口"。
- 小样本噪声：同一二进制连续测量抖动可达 1 MB，比较时同一会话内多次采样。

## 6. 原版参考（复刻语义有疑问时查）

- 源码镜像：<https://github.com/PhilLab/deskpins>（对应 v1.32，Mercurial 快照）
- 关键文件：`pinlayerwnd.cpp`（pin 模式层窗口 + 取消路径）、`mainwnd.cpp`（托盘/菜单/pin 模式/Auto-Pin 定时器）、`pinwnd.cpp`（图钉窗口）、`app.cpp`（主窗口创建、单实例、语言资源 DLL）、`trayicon.cpp`（托盘，**未启用 v4**）
- 原版主窗口是 `WS_POPUP` 隐藏顶层窗口，`prevInst` 检测失败时会问用户是否继续。
