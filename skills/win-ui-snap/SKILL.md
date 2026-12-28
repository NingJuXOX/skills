---
name: win-ui-snap
description: Windows 桌面程序无打扰离屏截屏与 UI 视觉自检。开发或修改 Windows 桌面应用（Rust/Direct2D、WPF、WinUI、Qt、Electron、WinForms 等）界面后，需要自动启动程序、在屏幕外不抢焦点截取高 DPI 窗口 PNG 并读图验收布局/对齐/字体/配色时使用。
---

# Windows 桌面 UI 无打扰截屏自检（win-ui-snap）

> **平台限制：仅支持 Windows**（依赖 Win32 API 与 PowerShell，不支持 macOS / Linux）。
> - **Linux 替代建议**：使用 `Xvfb` 虚拟帧缓冲配合 `import` / `scrot` / `ffmpeg` 实现后台独立虚拟显示截屏。
> - **macOS 替代建议**：使用系统自带 `screencapture -l <windowID>`（配合 `CGWindowListCopyWindowInfo` 获取窗口 ID，首次需授予系统「屏幕录制」权限）。

用于在开发 Windows 桌面应用时，让 AI 自动完成「**编译 → 离屏无打扰截屏 → 读图视觉自检 → 修复复测**」闭环，不打断用户当前桌面工作。

## 为什么用离屏模式（而非新建隐藏桌面）

Windows 的 `CreateDesktopW` 隐藏桌面没有交互式 DWM 合成器，现代 Direct2D / WPF / WinUI / Electron 程序在隐藏桌面上常出现初始化失败（`0xC0000142`）或截出黑屏。

本技能的 `scripts/ui-snap.ps1` 采用 **挂起启动（`CREATE_SUSPENDED`）+ 目标 PID 专属 `SetWinEventHook` + 离屏定位（OffScreen）+ 临时 Alpha 隐形 + `DWMWA_TRANSITIONS_FORCEDISABLED` + 前台焦点保护 + `PrintWindow(PW_RENDERFULLCONTENT)`**：
- 新进程以 `CREATE_SUSPENDED` 挂起创建，先装好目标 PID 的 `EVENT_OBJECT_CREATE` / `SHOW` / `LOCATIONCHANGE` / `EVENT_SYSTEM_FOREGROUND` 事件钩子并启动消息泵，再恢复主线程，消除轮询竞态；
- 收到窗口创建事件时，先以 `SWP_ASYNCWINDOWPOS` 零阻塞推回屏外，再禁用打开过渡动画（`DWMWA_TRANSITIONS_FORCEDISABLED`）并附加 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`；若窗口仍位于可视区且本身不是分层窗口，会临时用 `WS_EX_LAYERED` + `LWA_ALPHA=0` 遮盖过渡帧，待确认离屏后自动恢复原透明度再截屏；
- 即使程序在首帧布局、`WM_SIZE` 或异步初始化中再次居中，也会被 `EVENT_OBJECT_LOCATIONCHANGE` 全程实时钉回屏外并归还焦点；
- 运行在正常 DWM 合成会话内，支持 Direct2D / GPU / DWM 硬件加速窗口，以 `PER_MONITOR_AWARE_V2` 截取原生高 DPI 物理像素 PNG；
- 截屏结束后**仅关闭本次启动的进程**，绝不误杀用户桌面上已打开的同名程序。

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

# 仅在极少数离屏暂停渲染的框架返回 blank=True 时，才回退屏幕内截屏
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
| `-OnScreen` | 关闭 | 关闭离屏模式，允许窗口在正常屏幕位置显示（仅在 `blank=True` 时回退） |
| `-KeepOpen` | 关闭 | 截屏后保留本次启动的进程不关闭 |

成功时 stdout 输出一行摘要：
`OK <绝对路径> <宽>x<高> mode=<offscreen|onscreen|existing> blank=<False|True>`

## AI 视觉自检规范

1. **先截后看，禁止盲猜**：修改桌面 UI 布局、样式、字体、DPI 适配或主题后，先跑 `ui-snap.ps1` 截屏，再用图片读取工具查看 PNG，不要只靠代码推断界面正确。
2. **检查清单**：
   - 窗口尺寸与高 DPI 清晰度是否正常、文字是否锐利无截断/重叠；
   - 控件对齐、间距、圆角、阴影与层级层次是否一致；
   - 浅色/深色模式下文本与背景对比度是否清晰可读；
   - 标题栏、滚动条、弹窗/浮层边缘是否出现多余黑边或裁剪。
3. **空白帧降级**：若脚本提示 `blank=True`（极少数框架在屏幕外会暂停渲染），明确告知原因后可改用 `-OnScreen` 重试。
4. **卫生与安全**：
   - 严禁通过进程名批量 `Stop-Process` / `taskkill` 杀死用户正在运行的同名软件；
   - 一次性自检截图放到项目临时目录（如 `target/tmp/`）或系统临时目录，验收完及时清理。
