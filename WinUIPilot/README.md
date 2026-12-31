# WinUIPilot

Windows 桌面应用的离屏测试引擎。用一个测试进程连续完成控件查询、后台输入和截图，按需输出 PNG 差异、动画帧和 JSON 报告。此目录包含 Rust 工作区、命令行程序和测试。

**[下载完整 Skill（含 Windows x64 EXE）](https://github.com/NingJuXOX/skills/releases/download/win-ui-pilot-v0.1.0/win-ui-pilot-skill-win-x64.zip)** · [脚本用法](../skills/win-ui-pilot/SKILL.md) · [发布文件与校验值](https://github.com/NingJuXOX/skills/releases/tag/win-ui-pilot-v0.1.0)

## 从源码构建

在 Windows x64 上安装 Rust 稳定版和对应的链接工具，在此目录运行下列命令。保留 `Cargo.lock`，首次构建需要获取 crates.io 依赖。

```powershell
cargo build --release --locked -p win-ui-pilot
$pilot = (Resolve-Path .\target\release\win-ui-pilot.exe).Path
```

要用自编译版本验证脚本，给 [ui-pilot.ps1](../skills/win-ui-pilot/scripts/ui-pilot.ps1) 传 `-Engine $pilot`。随附二进制文件使用 `rustc 1.101.0` 和 `x86_64-pc-windows-gnu` 构建，编译时重映射本机路径。编译器、路径和链接器不同都可能影响文件哈希。

## 试用命令行

先用两张已有的 PNG 验证引擎。将路径替换为实际图片，输出使用新目录。

```powershell
$dir = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid().ToString('N')))
& $pilot diff --baseline .\before.png --current .\after.png --triptych-out "$dir\review.png"
```

| 子命令 | 用途 |
| --- | --- |
| `snap --exe APP --out SHOT.png` | 启动测试副本并离屏截图。用 `--pid PID` 替代 `--exe APP` 时只附加到已有窗口。 |
| `session --exe APP --out-dir DIR` | 每行收发一个 JSON 对象。等待 `ready`，发送 `{"cmd":"uia"}` 查询控件，结束时发送 `{"cmd":"close"}`。 |
| `run --scenario CASE.json --out-dir DIR` | 按场景执行，查看 `report.json` 的各步状态。添加 `--baselines-dir DIR` 可对照基准图。 |
| `approve --run-dir RUN --step-id ID --baselines-dir DIR` | 替换该场景、变体及步骤的基准图，仅在人工确认后使用。 |
| `diff` | 对比两张 PNG，输出变化区域、像素比例及尺寸差异，可输出叠加图和三联图。 |

场景 JSON 示例，`exe` 需指向可信测试程序。`run` 会继续执行后续步骤，查看每步 `status`，尤其留意 `missing_baseline`、`blank` 和 `error`。

```json
{
  "name": "settings",
  "exe": "C:\\build\\Demo.exe",
  "variant": "light",
  "steps": [
    {"action": "uia_tree", "max_depth": 4},
    {"action": "snap", "id": "home", "diff_baseline": true}
  ]
}
```

离屏运行仍会执行目标程序的真实逻辑。先隔离配置和测试数据，注意单实例转发和关闭时未保存的更改。硬件加速窗口可能返回白屏，需查看图片正文。焦点记录和人工观察到的闪动要分别判断。

## 测试与源码

```powershell
cargo test --workspace --locked -- --skip host::tests::
cargo test --locked -p win-ui-pilot-win32 host::tests:: -- --test-threads=1
```

第二条命令会在交互式 Windows 桌面启动测试窗口，检查期间保持鼠标和前台窗口不变。

- [cli](crates/cli/src/main.rs) 负责命令行、会话、场景及报告。
- [protocol](crates/protocol/src/lib.rs) 定义场景、控件与测量结果。
- [win32](crates/win32/src/lib.rs) 负责窗口生命周期、UI Automation、输入和截图。
- [vision](crates/vision/src/lib.rs) 负责像素对比、动画统计和可视化。

引擎使用 [MIT 许可证](LICENSE)。随附 EXE 的依赖声明见 [第三方许可](../skills/win-ui-pilot/bin/THIRD-PARTY-NOTICES.txt)。
