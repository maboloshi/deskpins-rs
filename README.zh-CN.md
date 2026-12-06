# DeskPins

**钉住任意窗口，让它始终置顶——用 Rust 重写的原生 Win32 版本，面向 Windows 11。**

DeskPins 把你在意的窗口留在最上层。点一下托盘图标，再点一下目标窗口，它的标题栏上就会出现一枚小图钉；只要图钉还在，窗口就一直置顶。单个可执行文件，无需安装、无运行时、不依赖 GUI 框架。

这是对 Elias Fotinis 的经典工具 [DeskPins 1.32](https://efotinis.neocities.org/deskpins/index.html) 的从零重写。它保留了原版的气质——小巧、即时、不打扰——界面改用纯 Win32 实现，而不是跨平台 GUI 工具包。

[English](README.md) | 简体中文

![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D4)
![License](https://img.shields.io/github/license/maboloshi/deskpins-rs)
![Release](https://img.shields.io/github/v/release/maboloshi/deskpins-rs)

## 特性

- **点一下就钉。** 左键单击托盘图标进入钉窗模式，光标变成图钉，再点击任意窗口即可钉住。右键或 `Esc` 取消。
- **看得见的图钉。** 图标由 64 px 素材绘制，按色相重着色为设定颜色，尺寸取自设置并按目标窗口的 DPI 缩放；位置按**真实标题栏**测量，而不是从客户区矩形推算。窗口移动或改变大小时图钉会跟着走，点击图钉即可取消置顶。
- **托盘优先。** DeskPins 没有主窗口，也没有任务栏按钮。托盘菜单列出所有已钉窗口、进入钉窗模式、移除所有图钉，并打开选项与「关于」。
- **全局热键。** `Ctrl+F11` 进入钉窗模式，`Ctrl+F12` 钉住/取消当前活动窗口。两者都可改，且必须包含 Ctrl、Alt、Shift 中至少一个。
- **自动置顶。** 按标题或类名规则自动钉住新出现的窗口。模式支持 `*` 和 `?` 通配符；规则有序、可单独启用，并带有延迟，等窗口完全出现后再挂上图钉。
- **原生选项对话框。** 图钉、自动置顶、热键、语言四个标签页，是真正的 `#32770` 对话框，支持键盘导航、助记键和暗色绘制。
- **明暗跟随系统。** 对话框、自绘控件和托盘菜单都跟随系统主题，Windows 切换明暗时即时生效。
- **Per-Monitor DPI。** 清单声明 PerMonitorV2；窗口跨显示器移动时按新 DPI 重建字体与布局。
- **行为克制。** 每个会话单实例；开机启动走 `HKCU\...\Run`；配置文件原子写入并能从损坏中恢复；不需要管理员权限。

## 环境要求

- Windows 10 或 Windows 11，x64。
- 无运行时依赖：可执行文件静态链接 C 运行库。

## 安装

### Scoop

```powershell
scoop bucket add scoop-private https://github.com/maboloshi/scoop-private
scoop install scoop-private/deskpins
```

### 便携版

从 [Releases](https://github.com/maboloshi/deskpins-rs/releases) 下载 `DeskPins-v2.0.0-win-x64.zip`，解压到任意目录，运行 `DeskPins.exe`。除 `%APPDATA%\DeskPins\` 和（仅在开启时写入的）开机启动注册表值外，不向系统写入任何东西。

## 使用

1. 运行 `DeskPins.exe`，它会出现在通知区域；Windows 11 可能把新图标收进溢出区，需要手动拖到任务栏固定。
2. **钉住窗口：** 左键单击托盘图标（或按 `Ctrl+F11`），再点击目标窗口。钉窗模式期间光标是图钉；右键或 `Esc` 会直接退出，不钉任何窗口。
3. **取消钉住：** 点击窗口标题栏上的图钉，对活动窗口按 `Ctrl+F12`，或在托盘菜单的「已钉窗口」里选择。菜单里的「移除所有图钉」可一次清空。
4. **选项：** 右键托盘图标，选择「选项…」。

托盘菜单同时提供已钉窗口列表与「关于」对话框。

## 选项

| 页面 | 控制内容 |
| --- | --- |
| **图钉** | 图钉颜色（调用系统取色器）、图钉大小（小 16 DIP、中 24 DIP、大 32 DIP）、跟踪频率（毫秒）、是否双击托盘才进入钉窗模式、开机启动。点确定后，屏幕上已有的图钉会立即换色、换大小。 |
| **自动置顶** | 启用自动置顶、匹配窗口的延迟，以及有序的规则列表：新建…、编辑、删除、上移、下移。双击规则可编辑；点击左侧勾选标记可启用或停用。 |
| **热键** | 启用热键并录制两个组合键。点击输入框后按下快捷键，控件按名称显示按键（`Ctrl`、`F11`……）。 |
| **语言** | 跟随 Windows、English、简体中文。语言在点确定后生效。 |

语言默认跟随 Windows 显示语言；可执行文件中只内置英文与简体中文两套字符串。

### 自动置顶规则

一条规则包含描述、窗口标题模式、窗口类名模式和启用标记。模式里 `*` 匹配任意长度、`?` 匹配单个字符；某项为空表示「该字段不设限制」，而标题与类名都为空的规则永远不会匹配，在列表里显示为 `(no pattern)`。规则按列表顺序依次判断。

在规则编辑器中，**Pick…** 可以捕获窗口：按住鼠标拖到目标窗口上，它的标题或类名会填入对应字段，同时用 XOR 框描出该窗口，但不会把它激活。

## 配置文件

设置保存在 `%APPDATA%\DeskPins\config.json`，首次启动时按默认值创建。推荐用选项对话框修改；文件本身是 JSON，方便脚本化或复制配置。

- 文件采用原子写入（先写临时文件再替换），崩溃不会留下写了一半的配置。
- 无法读取的文件会被移到 `config.json.bak` 并使用默认值，损坏的文件不会让程序无法启动。
- 载入时数值会被夹到合法范围：图钉大小 12–48 DIP、跟踪频率 5–1000 ms、自动置顶延迟不小于 10 ms。
- 热键使用虚拟键码，例如 `{"vk":122,"modifiers":2}` 表示 `Ctrl+F11`。带 Windows 键的热键可以写进文件，但热键控件无法录制它。

## 构建

前置条件：

- Rust stable（edition 2024，即 1.85 或更高）加 MSVC 工具链与 Windows SDK。
- `PATH` 中有 LLVM 的 `clang-cl`。仓库的 `.cargo/config.toml` 把它选作 C 编译器、把 `rust-lld.exe` 选作链接器；后者由 Rust 1.84+ 自带。

```powershell
cargo build --release   # target\release\DeskPins.exe
cargo test              # 配置、规则、图钉几何与对话框的单测
```

release 配置使用 `opt-level = "z"`、LTO、单 codegen unit、剥离符号和 `panic = "abort"`，并静态链接 C 运行库。产物是便携的单文件可执行程序，除 Windows 自身外没有 DLL 依赖。

`DESKPINS_DEV_OPTIONS=1` 与 `DESKPINS_DEV_ABOUT=1` 会在启动后直接打开对应对话框；它们用于 UI 截图，正常使用不需要。

## 设计说明

界面运行在主线程，是纯 Win32；图钉引擎独占一个消息循环线程。[docs/native-ui.md](docs/native-ui.md) 记录了整体架构、图钉定位规则、暗色绘制方式，以及性能取舍背后的测量数据。[CHANGELOG.md](CHANGELOG.md) 按版本记录改动。

## 与原版 DeskPins 的差异

- 这是 64 位 Rust 重写版，采用 MIT 许可；原版是 Elias Fotinis 的 32 位免费软件。
- 热键控件无法表示 Windows 键修饰符。写进 `config.json` 的 Win 组合键仍然有效，但在选项里编辑该热键会丢掉这个修饰符。
- Windows 自己不跟随暗色主题的系统界面（消息框、取色器）在暗色模式下仍是浅色；程序有意让它们保持原生外观。
- 语言字符串是编译进可执行文件的 JSON，而不是外置语言 DLL；目前只包含英文与简体中文。

## 已知限制

- 按设计没有主窗口或任务栏按钮：DeskPins 只活在通知区域。
- 自动置顶监听的是窗口创建事件。规则生效前（或 DeskPins 启动前）就已存在的窗口不会被补钉。
- 钉桌面或任务栏会被拒绝，因为它们由外壳程序拥有，置顶没有实际意义。

## 致谢与许可

原版 DeskPins © 2002–2015 Elias Fotinis —
<https://efotinis.neocities.org/deskpins/index.html>。

本重写版以 MIT 许可发布，见 [LICENSE](LICENSE)。
