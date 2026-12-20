# WinShade 幕隐 · Rust 全平台兼容极限性能版 (`v2.2.0`)

基于 **100% 纯原生 Rust**（无 WebView2、无 Electron、无虚拟机运行时）构建的全局屏幕遮罩、OLED 省电与防窥隐私保护工具。针对 **Windows 11、macOS（Apple Silicon / Intel）与 Linux（X11 + XWayland + 纯 Wayland，x64 / ARM64）** 实现全特性原生底层对接与操作系统自适应 UI。

---

## 三大操作系统全特性兼容矩阵

| 核心能力 | Windows 11 (`x64 / ARM64`) | macOS (`Apple Silicon / Intel`) | Linux (`X11 / XWayland / Wayland`) |
| :--- | :--- | :--- | :--- |
| **原生界面架构** | **Fluent 2 Mica** 云母顶栏 + 左侧高亮指示条 + 独立圆角卡片 | **Sequoia Vibrancy** 左上角红黄绿交通灯 + 分栏内嵌分组表单 + 苹果绿开关 + `⌥ ⇧ D` | **GNOME Libadwaita** 顶栏居中 `AdwViewSwitcher` 胶囊页 + 盒式列表 |
| **远程与截图透明隐身** | **DWM 硬件捕获豁免**（`SetWindowDisplayAffinity` / `WDA_EXCLUDEFROMCAPTURE`），仅本机物理屏变暗，ToDesk / 向日葵 / RustDesk / Parsec / RDP / Snipaste / 微信截图 / OBS 完全无遮罩（默认开启，可实时开关） | **AppKit `NSWindowSharingNone`** 硬件豁免屏幕共享与系统截屏（默认开启，可实时开关） | 受 X11 / Wayland 合成器安全模型限制，透明提示并在界面提供状态说明 |
| **硬件级穿透与置顶** | Win32 `WS_EX_LAYERED \| WS_EX_TRANSPARENT` + DWM 无圆角去边框 | **GCD 主队列线程安全** AppKit `NSWindow` + `setIgnoresMouseEvents:` + `NSScreenSaverWindowLevel` + 全空间覆盖 | `libXfixes` 空 `ShapeInput` 穿透 + 32 位 ARGB 真彩图层；纯 Wayland 自动启用透明覆盖视口 |
| **多显示器适配** | `EnumDisplayMonitors` + `PerMonitorV2` DPI | `CGGetActiveDisplayList` + CG/AppKit 坐标系精确换算 | `libXrandr` (`XRRGetMonitors`) 多屏独立控制 |
| **1024-LUT 4K 聚光灯** | `UpdateLayeredWindow` 零拷贝 DIB（`~0.25 ms`） | `CGImage` + `CALayer` 硬件双线性缩放 | 32 位 ARGB `XPutImage` 实时渲染 |
| **全局热键 & 智能紧急退出** | `RegisterHotKey` + `WH_KEYBOARD_LL` + `GetAsyncKeyState`；智能生效范围（默认仅遮罩启用时生效防误杀）+ 自定义 `3s / 5s / 8s` + **Studio 磨砂悬浮胶囊 HUD**（青→琥珀→翡翠确认态 + 预览按钮） | `CGEventSourceKeyState`（**免辅助功能弹窗即可生效**）+ 同款 Studio 悬浮胶囊 HUD | X11 `XQueryKeymap` 免冲突直读 + 同款 Studio 悬浮胶囊 HUD；纯 Wayland 支持毫秒级 CLI IPC 绑定 |
| **状态栏 / 系统托盘** | 原生 `Shell_NotifyIconW`（零依赖） | 原生 `NSStatusBar` + `NSMenu`（零依赖） | 纯 Rust D-Bus `StatusNotifierItem` (`ksni`，免 GTK3 依赖) |
| **单实例与 CLI 控制** | Named Pipe (`\\.\pipe\WinShadeRustIpc_v2`) | Unix Domain Socket (`/tmp/winshade-rust-*.sock`) | Unix Domain Socket (`$XDG_RUNTIME_DIR/winshade-rust.sock`) |
| **暗色检测 / 闲置 / 自启** | 注册表主题 / `GetLastInputInfo` / `HKCU\...\Run` | `AppleInterfaceStyle` / `CGEventSourceSecondsSinceLastEventType` / `LaunchAgents` | `gsettings` + KDE / `libXss` / `~/.config/autostart` |

---

## 全平台通用 CLI 远程控制命令（推荐在纯 Wayland / Raycast / Alfred 中绑定）

| 命令 | 说明 |
| :--- | :--- |
| `winshade --toggle` | 平滑渐变启用 / 关闭全局遮罩 |
| `winshade --on` / `winshade --off` | 渐变开启 / 渐变关闭遮罩 |
| `winshade --opacity 70` | 临界阻尼平滑渐变至指定浓度（`5`–`100`） |
| `winshade --spotlight` | 切换防窥聚光灯模式 |
| `winshade --blackout` | 立即激活 100% 隐私息屏锁 |
| `winshade --show` | 唤起主控制面板（默认双击单实例也会自动唤起） |
| `winshade --minimized` | 静默驻留后台待机（仅 ~1.8 MB 私有内存） |
| `winshade --quit` | 安全清除遮罩并退出后台进程 |

---

## 各平台编译与打包

- **Windows（已预编译）**：直接运行 `dist/win-x64/WinShade.exe`
- **macOS / Linux 一键原生编译打包**：
  ```bash
  chmod +x package-macos-linux.sh
  ./package-macos-linux.sh
  ```
- **自动化多平台云构建**：仓库已内置 `.github/workflows/release-multiplatform.yml`，推送 Tag 或手动触发即可同时产出 Windows (`x64 / ARM64`)、macOS (`Apple Silicon / Intel .app`) 与 Linux (`x64 .tar.gz`) 发行包。
