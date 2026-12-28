---
name: win-ui-snap
description: Windows 桌面程序无打扰离屏截屏与 UI 视觉自检。开发或修改 Windows 桌面应用（Rust/Direct2D、WPF、WinUI、Qt、Electron、WinForms 等）界面后，需要自动启动程序、在屏幕外不抢焦点截取高 DPI 窗口 PNG 并读图验收布局/对齐/字体/配色时使用。
---

# Windows 桌面 UI 无打扰截屏自检（win-ui-snap）

> **平台限制：仅支持 Windows**（依赖 Win32 API 与 PowerShell，不支持 macOS / Linux）。
> - **Linux 替代建议**：使用 `Xvfb` 虚拟帧缓冲配合 `import` / `scrot` / `ffmpeg` 实现后台独立虚拟显示截屏。
> - **macOS 替代建议**：使用系统自带 `screencapture -l <windowID>`（配合 `CGWindowListCopyWindowInfo` 获取窗口 ID，首次需授予系统「屏幕录制」权限）。

用于在开发 Windows 桌面应用时，让 AI 自动完成「**编译 → 离屏无打扰截屏 → 读图视觉自检 → 修复复测**」闭环，不打断用户当前桌面工作。

## 默认离屏模式

运行技能目录内的 `scripts/ui-snap.ps1`。目标程序仍使用当前 Windows 桌面的图形合成环境。独立桌面可能导致部分程序初始化失败，或只截到标题栏和空白内容区。

- 新进程挂起启动，通过 `STARTF_USESHOWWINDOW + SW_HIDE` 请求首次显示时隐藏窗口。确认目标 PID 的创建、显示、位置变化和前台事件钩子全部就绪后才恢复主线程。安装失败时终止本次挂起的进程。
- 若没有可见窗口，选取稳定的、无所有者的隐藏主窗口候选，先确认已移出虚拟屏幕，再以 `SWP_SHOWWINDOW | SWP_NOACTIVATE` 显示。普通窗口在布局、截屏和关闭期间保持 Alpha 为 0，事件钩子持续处理重新居中。已使用分层绘制的窗口自行管理透明度。
- 使用 `PrintWindow(PW_RENDERFULLCONTENT)` 截取窗口，保留高 DPI 物理像素。默认只关闭本次启动的进程，退出后释放钩子。
- **适用范围**：主动绕过首次显示设置、自管透明度、另起进程或唤起已有实例的程序仍可能闪窗。已有可见窗口优先用 `-ProcessId`，不会移动或关闭该窗口。仅有托盘图标时请指定应用提供的面板启动参数。多窗口程序需读图确认截到目标界面。

## 使用方法

兼容 Windows PowerShell 5.1（`powershell`）与 PowerShell 7+（`pwsh`），零第三方依赖：

```powershell
# 默认：离屏无打扰截屏，输出到系统临时目录 ui-snap.png
powershell -NoProfile -ExecutionPolicy Bypass -File "<技能目录>\scripts\ui-snap.ps1" `
  -Exe "<exe路径>" -Out "<输出png路径>"

# 带启动参数与自定义首帧等待时长（默认 WaitMs=900）
pwsh -NoProfile -ExecutionPolicy Bypass -File "<技能目录>\scripts\ui-snap.ps1" `
  -Exe "<exe路径>" -Arguments @("--theme", "dark") -WaitMs 1200 -Out "<输出png路径>"

# 截取已在运行的指定 PID 窗口（不会关闭该进程）
powershell -NoProfile -ExecutionPolicy Bypass -File "<技能目录>\scripts\ui-snap.ps1" `
  -ProcessId 12345 -Out "<输出png路径>"

# 仅在允许打扰当前桌面时手动指定屏幕内截屏
powershell -NoProfile -ExecutionPolicy Bypass -File "<技能目录>\scripts\ui-snap.ps1" `
  -Exe "<exe路径>" -OnScreen -Out "<输出png路径>"
```

### 参数说明

| 参数 | 默认值 | 说明 |
|---|---|---|
| `-Exe` | — | 要启动并截屏的桌面程序路径（与 `-ProcessId` 二选一） |
| `-ProcessId` | `0` | 直接截取指定 PID 的顶层可见窗口，不启动也不关闭进程 |
| `-Out` | `$env:TEMP\ui-snap.png` | 输出 PNG 路径，父目录不存在时自动创建 |
| `-Arguments` | `@()` | 传给目标程序的命令行参数数组 |
| `-WaitMs` | `900` | 检测到窗口后等待首帧/动画稳定的毫秒数 |
| `-TimeoutMs` | `10000` | 等待窗口出现的最大超时毫秒数 |
| `-OnScreen` | 关闭 | 关闭离屏模式，允许窗口在正常屏幕位置显示，可能闪窗或抢焦点，禁止自动回退 |
| `-KeepOpen` | 关闭 | 截屏后保留本次启动的进程并恢复临时透明度。窗口可能仍在屏外，也可能自行重新居中 |

成功时 stdout 输出一行摘要：
`OK <绝对路径> <宽>x<高> mode=<offscreen|onscreen|existing> blank=<False|True>`

## AI 视觉自检规范

1. **先截后看，禁止盲猜**：修改桌面 UI 布局、样式、字体、DPI 适配或主题后，先跑 `ui-snap.ps1` 截屏，再用图片读取工具查看 PNG，不要只靠代码推断界面正确。
2. **检查清单**：
   - 窗口尺寸与高 DPI 清晰度是否正常、文字是否锐利无截断/重叠；
   - 控件对齐、间距、圆角、阴影与层级层次是否一致；
   - 浅色/深色模式下文本与背景对比度是否清晰可读；
   - 标题栏、滚动条、弹窗/浮层边缘是否出现多余黑边或裁剪。
3. **空白帧检查**：`blank` 仅检测采样点是否同色，`False` 也可能只有标题栏。读图确认内容区，先检查启动参数、窗口和等待时长。勿自动改用 `-OnScreen`，它会让程序在桌面显示。
4. **卫生与安全**：
   - 严禁通过进程名批量 `Stop-Process` / `taskkill` 杀死用户正在运行的同名软件；
   - 一次性自检截图放到项目临时目录（如 `target/tmp/`）或系统临时目录，验收完及时清理。
