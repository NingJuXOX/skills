# Personal AI Agent Skills（个人技能仓库）

个人维护的 AI Agent Skills 合集，按 **工具 / 设计 / 自动化任务** 分类索引；技能目录统一保持标准的 `skills/<skill-name>/SKILL.md` 扁平结构，方便各类 Agent 与安装器直接发现。

## 分类总览

| 分类 | Skill | 简介 | 文件地址 |
|---|---|---|---|
| **工具** | [win-ui-pilot](#win-ui-pilot) | Windows 后台交互与视觉回归（内含 x64 引擎） | [skills/win-ui-pilot/](skills/win-ui-pilot/) |
|  | [win-ui-snap](#win-ui-snap) | Windows 桌面程序无打扰离屏截屏与 UI 视觉自检 | [skills/win-ui-snap/](skills/win-ui-snap/) |
| **设计** | [design-craft](#design-craft) | UI 设计三阶段流水线（选型 → 定向 → 精修） | [skills/design-craft/](skills/design-craft/) |
| **自动化任务** | [bilibili-video](#bilibili-video) | B站视频总结（抓字幕、弹幕并抽帧，按时间线总结） | [skills/bilibili-video/](skills/bilibili-video/) |
|  | [steam-price-watcher](#steam-price-watcher) | Steam 国区盯价与特惠筛选（纯标准库、零依赖） | [skills/steam-price-watcher/](skills/steam-price-watcher/) |
|  | [github-release-watcher](#github-release-watcher) | GitHub 项目 Release 更新盯梢（纯标准库、零依赖） | [skills/github-release-watcher/](skills/github-release-watcher/) |

## 目录结构

```text
.
├── WinUIPilot/                 # Rust 引擎源码、依赖锁文件与测试
└── skills/
    ├── win-ui-pilot/            # [工具] WinUIPilot 操控脚本与成品
    │   ├── bin/                 # win-ui-pilot.exe、校验值和许可
    │   ├── SKILL.md
    │   └── scripts/
    │       └── ui-pilot.ps1
    ├── win-ui-snap/             # [工具] Windows 桌面程序无打扰离屏截屏与 UI 视觉自检
    │   ├── SKILL.md
    │   └── scripts/
    │       └── ui-snap.ps1
    ├── design-craft/            # [设计] UI 设计三阶段流水线（选型→定向→精修）
    │   ├── SKILL.md
    │   ├── ui-ux-pro-max/
    │   ├── frontend-design/
    │   └── de-ai-ui/
    ├── bilibili-video/          # [自动化任务] B站视频总结（字幕/弹幕/抽帧）
    │   ├── SKILL.md
    │   └── scripts/
    │       ├── _common.py
    │       ├── bili_auto.py
    │       └── bili.py
    ├── steam-price-watcher/     # [自动化任务] Steam 国区盯价与特惠筛选
    │   ├── SKILL.md
    │   ├── watchlist.example.json
    │   └── scripts/
    │       └── steam_price_watcher.py
    └── github-release-watcher/  # [自动化任务] GitHub 项目 Release 更新盯梢
        ├── SKILL.md
        ├── repos.example.json
        └── scripts/
            └── check_releases.py
```

---

## 工具

<a id="win-ui-pilot"></a>

### `win-ui-pilot` — Windows 后台操控脚本

用同一个测试窗口复现“展开面板后布局错位”这类问题。先查控件树，按控件 ID 或客户区坐标点击，再对比操作前后的截图。给点击、滚动或按键附加连续采样，可以定位动画停顿的时间段。

**[下载完整 Skill（Windows x64）](https://github.com/NingJuXOX/skills/releases/download/win-ui-pilot-v0.1.0/win-ui-pilot-skill-win-x64.zip)**。解压后保留整个 `win-ui-pilot` 文件夹，在 PowerShell 7.5+ 中使用。默认校验并调用自带的 EXE，无需安装 Rust，可离线运行。只需要单张截图时也可使用下方的 `win-ui-snap`。

[用法和示例](skills/win-ui-pilot/SKILL.md) · [Rust 源码和构建说明](WinUIPilot/) · [发布文件](https://github.com/NingJuXOX/skills/releases/tag/win-ui-pilot-v0.1.0)

<a id="win-ui-snap"></a>

### `win-ui-snap` — Windows 桌面 UI 无打扰离屏截屏自检（仅支持 Windows）

路径：[`skills/win-ui-snap/`](skills/win-ui-snap/)

开发 Windows 桌面应用（Rust/Direct2D、WPF、WinUI、Qt、Electron、WinForms 等）时，让 AI 在不打扰用户当前桌面的前提下自动完成「启动 → 离屏截屏 → 读图视觉验收」闭环。**仅支持 Windows**（Linux 建议改用 `Xvfb` 虚拟帧缓冲方案，macOS 建议改用 `screencapture -l <windowID>` 且需授予「屏幕录制」权限）。

- **离屏截屏**：默认请求首次显示时隐藏窗口，确认目标进程的事件钩子就绪后再继续启动。脚本先将隐藏的主窗口移到屏外，再无激活显示。普通窗口从布局到关闭保持全透明，减少程序重新居中时的闪窗。单实例程序已有可见窗口时，优先用 `-ProcessId`。
- **高 DPI 与硬件加速**：使用 `PER_MONITOR_AWARE_V2` 和 `PrintWindow(PW_RENDERFULLCONTENT)` 截取物理像素。截屏后需读图检查内容区，脚本不会自动回退到会在桌面显示窗口的 `-OnScreen`。
- **零依赖 & 进程安全**：纯 PowerShell 5.1 / 7+ 单文件脚本，支持 `-Exe` 启动截屏（仅关闭本次启动的进程）或 `-ProcessId` 截取已有窗口。

详细用法见 [`skills/win-ui-snap/SKILL.md`](skills/win-ui-snap/SKILL.md)。

---

## 设计

<a id="design-craft"></a>

### `design-craft` — UI 设计三阶段流水线

路径：[`skills/design-craft/`](skills/design-craft/)

把三个开源设计技能合成一条流水线：选型（设计数据库检索风格/配色/字体）→
定向（审美方向与布局决定）→ 精修（去 AI 味四步：8px 网格、中性灰阶+单主色、
线性图标、文案净化与等宽数字），另含密度分档与后台布局选型、转场动画因果编排两份参考。新建界面走三段，美化走后两段。

**来源与许可证**（合成编排层为原创整合，子目录内容版权归原作者）：

- ui-ux-pro-max：[nextlevelbuilder/ui-ux-pro-max-skill](https://github.com/nextlevelbuilder/ui-ux-pro-max-skill)，MIT
- frontend-design：[anthropics/skills](https://github.com/anthropics/skills)，Apache-2.0
- de-ai-ui：[tinydesign-wq/chris-skills](https://github.com/tinydesign-wq/chris-skills)，MIT
- 密度与布局参考：[tinydesign-wq/typography-spacing-skill](https://github.com/tinydesign-wq/typography-spacing-skill)（MIT）与 [tinydesign-wq/dashboard-layout-skill](https://github.com/tinydesign-wq/dashboard-layout-skill)（无许可证，只吸收通用方法、重写表达）去重合并
- 转场参考：吴哲轩chris 两个 B站视频 BV1aWSFzhEeo、BV1PZCxzrEW4 的招式拆解重写

---

## 自动化任务

<a id="bilibili-video"></a>

### `bilibili-video` — B站视频获取与关键帧抽帧

路径：[`skills/bilibili-video/`](skills/bilibili-video/)

让 AI 在总结/拆解 B 站视频时先获取真实素材（元数据、弹幕、无登录 CC/AI 字幕、关键帧拼图），禁止只靠标题和热评脑补。

- **Windows / Linux / macOS 双端通用**：自动探测系统字体与 `.venv` 路径，强制 UTF-8 解码，TLS 证书默认校验并在代理证书链异常时自动降级。
- **多格式链接支持**：支持 `BV` 号、`av` 号、`b23.tv` 短链、App 分享文案与多 P（`?p=N` / `--p N`）；不支持番剧/影视（`ep`/`ss`/`md`）。
- **四路智能混合抽帧（默认 `--mode smart`）**：按视频真实时长自适应预算（上限 80 帧），融合四路信号并按最小时间间隔去重：
  - 均匀保底骨架（白字 `HH:MM:SS`）
  - 字幕重点信号（绿字 `HH:MM:SS [T]`：章节/核心/总结/数据/长停顿新段落）
  - 弹幕高能峰值（青字 `HH:MM:SS [H]`）
  - 视觉场景切变（黄字 `HH:MM:SS [S]`：PPT 翻页、切屏与关键镜头）
- **支持重点区间二次精抽**：`--start` / `--end` 可对指定段落加密补抽。

详细安装与命令见 [`skills/bilibili-video/SKILL.md`](skills/bilibili-video/SKILL.md)。

<a id="steam-price-watcher"></a>

### `steam-price-watcher` — Steam 国区盯价与特惠筛选

路径：[`skills/steam-price-watcher/`](skills/steam-price-watcher/)

让 AI 查 Steam 价格时先跑脚本拿国区实时价（关注名单新打折、公开愿望单、
特惠大盘全量候选），筛选和买/等结论在看完全量、算过捆绑包补完价之后，
禁止凭记忆报价格。

- **Windows / Linux / macOS 全端通用**：纯 Python 3 标准库、零第三方依赖、
  不用建 venv，无需登录 Steam、无需 API Key；强制 UTF-8 控制台输出，
  配置兼容 UTF-8 / UTF-8-BOM / GB18030，TLS 默认校验、代理证书链异常自动降级。
- **四层读取**：关注名单 → 公开愿望单同步（可选）→ 国区特惠大盘扫描
  （类型/好评率/价格/折扣过滤，已拥有排除）→ `--check` 临时查单款。
- **状态与史低**：`state.json` 记录上次价格，只报新打折，无变化输出
  `NO_CHANGE`；查价失败明确报错，绝不把失败当没打折。
- **个人数据不进仓库**：仓库只有 `watchlist.example.json` 示例配置，
  自己的 `watchlist.json` / `state.json` 已被 `.gitignore` 忽略。

详细安装与命令见 [`skills/steam-price-watcher/SKILL.md`](skills/steam-price-watcher/SKILL.md)。

<a id="github-release-watcher"></a>

### `github-release-watcher` — GitHub 项目更新盯梢

路径：[`skills/github-release-watcher/`](skills/github-release-watcher/)

让 AI 查 GitHub 项目版本时先跑脚本直连 GitHub API（正式 Release 优先，
无 Release 回退 tag、再回退最新 commit），禁止凭记忆或搜索摘要报版本号。

- **Windows / Linux / macOS 全端通用**：纯 Python 3 标准库、零第三方依赖、
  不用建 venv，无需登录 GitHub；强制 UTF-8 控制台输出，
  配置兼容 UTF-8 / UTF-8-BOM / GB18030。
- **两种用法**：`--repo owner/name` 临时查单项目最新版与更新日志；
  `--add` 加入盯列表后定期检查，只报新版（首次只记基线，跳版逐版列）。
- **防丢机制**：新版先入 `pending.json`，通知成功后 `--ack` 清除，
  没确认的更新下次重复带出；查询失败明说原因，绝不把失败当没新版。
- **个人数据不进仓库**：仓库只有 `repos.example.json` 示例，
  自己的盯列表与状态文件已被 `.gitignore` 忽略。

详细安装与命令见 [`skills/github-release-watcher/SKILL.md`](skills/github-release-watcher/SKILL.md)。
