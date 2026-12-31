---
name: win-ui-pilot
description: 使用本机 WinUIPilot 引擎离屏操控 Windows 测试程序，按 UI Automation 控件或坐标点击、滚动、按键，检查操作前后截图、动画停顿和 PNG 差异。适合需要实际操作才能验证的桌面 UI，单次静态截屏可用 win-ui-snap。
---

# WinUIPilot 后台操控

需要 Windows x64、PowerShell 7.5+。保留 [完整 Skill](https://github.com/NingJuXOX/skills/releases/download/win-ui-pilot-v0.1.0/win-ui-pilot-skill-win-x64.zip) 的目录结构。默认使用 [随附引擎](bin/win-ui-pilot.exe)，启动前按脚本内固定的 SHA-256 核验，运行时无需联网或安装 Rust。若缺失或校验失败，从同一版本重新获取完整目录。

优先级从高到低为 `-Engine`、`WIN_UI_PILOT_BIN`、随附引擎。前两种方式仅用于已核实的自定义构建，使用绝对路径，需自行验证来源。`-Preview` 不启动引擎。参见 [引擎源码与构建说明](https://github.com/NingJuXOX/skills/tree/win-ui-pilot-v0.1.0/WinUIPilot)。

## 先识别窗口

在技能目录打开 pwsh。将 `$target` 换成待验证程序的绝对路径。只运行可信的测试副本，确认启动参数、测试数据和操作范围。脚本会新开一个进程，结束时关闭它。离屏窗口仍可写入真实配置或触发网络请求。单实例程序可能把请求转给现有窗口，遇到这类程序先准备独立的测试配置。

```powershell
$pilot = '.\scripts\ui-pilot.ps1'
$target = (Resolve-Path -LiteralPath '.\Demo.exe').Path
$probe = & $pilot -Exe $target | ConvertFrom-Json
$probe.start.window
$probe.steps[0].result.nodes
$probe.steps[1].result.path
```

默认先读四层 UI Automation 控件树，再截一张图。核对目标和图像正文。每次调用都新开会话，需要连续执行的步骤放进同一个数组。自动化前遵循工作区的桌面验证约定，若用户希望观察闪窗，先通知并等到对方准备好。

## 复现一次操作

根据实际控件替换示例中的 `Advanced`。没有 UIA 节点时可改用 `{"cmd":"click","unit":"relative","x":0.5,"y":0.5}`，表示客户区中心。`physical` 是客户区物理像素，`logical` 是默认的逻辑像素。不要把含标题栏的整图坐标直接当客户区坐标。

```powershell
$steps = @'
[
  {"cmd":"snap"},
  {"cmd":"click","uia":{"automation_id":"Advanced"},"filmstrip":{"duration_ms":700,"interval_ms":25,"hitch_threshold_ms":65}},
  {"cmd":"wait","ms":200},
  {"cmd":"snap"}
]
'@
& $pilot -Exe $target -Steps $steps -Preview
```

核对预览后执行。`-Preview` 只解析脚本参数，不验证控件是否存在。启动参数用 `-Arguments @('--demo','value with spaces')` 单独传递。

```powershell
$r = & $pilot -Exe $target -Steps $steps | ConvertFrom-Json
$r.steps[1].result.filmstrip
$d = & $pilot -Baseline $r.steps[0].result.path -Current $r.steps[3].result.path | ConvertFrom-Json
$d.diff
$d.triptych
```

也可独立比较两个现有 PNG，此时不会启动测试窗口。用 `-OutDir` 指定父目录，默认在系统临时目录的 `win-ui-pilot` 下为每次调用新建目录。保留 `report.json`、必要的 PNG 证据和复现步骤。报告可能含窗口标题、控件文本和本机路径，分享前先检查。

## 判读结果

- `completed` 表示指令序列执行完毕。检查 `end.focus_stolen`、各步 `result.status` 和 `blank.is_blank`，读图确认控件确有变化。未抢焦点不能证明没有闪窗。命令错误、空白图或失焦时检查报告，勿自动转为前台操作。
- 分开报告 `size_mismatch`、`diff_pixels` 和 `changed_regions`。预期的页面切换也会产生差异。回归测试应对比同一状态、尺寸、主题和 DPI 下的参考图。
- `filmstrip` 可挂在 `click`、`key`、`wheel` 上。查看 `first_change_ms`、`settle_ms`、`freeze_windows` 和连续帧拼图。单次采样最长 10 秒，最多 120 个采样间隔。静止画面不证明动画流畅。
- 还可用 `{"cmd":"wheel","unit":"relative","x":0.5,"y":0.5,"delta":-120}`、`{"cmd":"key","key":"Tab"}`、`{"cmd":"text","text":"demo"}`、`{"cmd":"resize","w":920,"h":640,"unit":"physical"}`。使用无敏感信息的测试数据，提交、删除等操作须在授权范围内。
