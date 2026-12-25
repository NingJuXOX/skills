# Personal AI Agent Skills（个人技能仓库）

个人维护的 AI Agent Skills 合集，按 **工具 / 设计 / 自动化脚本（助理型 AI 专用）** 分类索引；物理目录统一保持标准的 `skills/<skill-name>/SKILL.md` 扁平结构，方便各类 Agent 与安装器直接发现。

## 分类总览

| 分类 | Skill | 简介 | 文件地址 |
|---|---|---|---|
| **工具** | [win-ui-snap](#win-ui-snap) | Windows 桌面程序无打扰离屏截屏与 UI 视觉自检 | [skills/win-ui-snap/SKILL.md](skills/win-ui-snap/SKILL.md) |
| **设计** | [design-craft](#design-craft) | UI 设计三阶段流水线（选型 → 定向 → 精修） | [skills/design-craft/SKILL.md](skills/design-craft/SKILL.md) |
| **自动化脚本（助理型 AI 专用）** | [bilibili-video](#bilibili-video)<br>[steam-price-watcher](#steam-price-watcher)<br>[github-release-watcher](#github-release-watcher) | B站视频获取与四路智能混合抽帧（支持 BV/av/b23.tv/多 P）<br>Steam 国区盯价与特惠筛选（纯标准库、零依赖）<br>GitHub 项目 Release 更新盯梢（纯标准库、零依赖） | [skills/bilibili-video/SKILL.md](skills/bilibili-video/SKILL.md)<br>[skills/steam-price-watcher/SKILL.md](skills/steam-price-watcher/SKILL.md)<br>[skills/github-release-watcher/SKILL.md](skills/github-release-watcher/SKILL.md) |

## 目录结构

```text
.
└── skills/
    ├── win-ui-snap/             # [工具] Windows 桌面程序无打扰离屏截屏与 UI 视觉自检
    │   ├── SKILL.md
    │   └── scripts/
    │       └── ui-snap.ps1
    ├── design-craft/            # [设计] UI 设计三阶段流水线（选型→定向→精修）
    │   ├── SKILL.md
    │   ├── ui-ux-pro-max/
    │   ├── frontend-design/
    │   └── de-ai-ui/
    ├── bilibili-video/          # [自动化脚本（助理型 AI 专用）] B站视频获取与四路智能混合抽帧
    │   ├── SKILL.md
    │   └── scripts/
    │       ├── _common.py
    │       ├── bili_auto.py
    │       └── bili.py
    ├── steam-price-watcher/     # [自动化脚本（助理型 AI 专用）] Steam 国区盯价与特惠筛选
    │   ├── SKILL.md
    │   ├── watchlist.example.json
    │   └── scripts/
    │       └── steam_price_watcher.py
    └── github-release-watcher/  # [自动化脚本（助理型 AI 专用）] GitHub 项目 Release 更新盯梢
        ├── SKILL.md
        ├── repos.example.json
        └── scripts/
            └── check_releases.py
```

---

## 工具

<a id="win-ui-snap"></a>

### `win-ui-snap` — Windows 桌面 UI 无打扰离屏截屏自检（仅支持 Windows）

路径：[`skills/win-ui-snap/`](skills/win-ui-snap/SKILL.md)

开发 Windows 桌面应用（Rust/Direct2D、WPF、WinUI、Qt、Electron、WinForms 等）时，让 AI 在不打扰用户当前桌面的前提下自动完成「启动 → 离屏截屏 → 读图视觉验收」闭环。**仅支持 Windows**（Linux 建议改用 `Xvfb` 虚拟帧缓冲方案，macOS 建议改用 `screencapture -l <windowID>` 且需授予「屏幕录制」权限）。

- **离屏无打扰**：默认通过 `CreateProcessW` 将窗口直接定位到虚拟屏幕可视区外并以 `SW_SHOWNOACTIVATE` 启动，捕获后立即钉在屏外，并配合前台焦点锁与 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` 避免干扰当前工作。
- **高 DPI + 硬件加速兼容**：`PER_MONITOR_AWARE_V2` 物理像素捕获 + `PrintWindow(PW_RENDERFULLCONTENT)`，支持 Direct2D / DWM 合成帧且内置空白帧自检（极端情况支持 `-OnScreen` 回退）。
- **零依赖 & 进程安全**：纯 PowerShell 5.1 / 7+ 单文件脚本，支持 `-Exe` 启动截屏（仅关闭本次启动的进程）或 `-ProcessId` 截取已有窗口。

详细用法见 [`skills/win-ui-snap/SKILL.md`](skills/win-ui-snap/SKILL.md)。

---

## 设计

<a id="design-craft"></a>

### `design-craft` — UI 设计三阶段流水线

路径：[`skills/design-craft/`](skills/design-craft/SKILL.md)

把三个开源设计技能合成一条流水线：选型（设计数据库检索风格/配色/字体）→
定向（审美方向与布局决定）→ 精修（去 AI 味四步：8px 网格、中性灰阶+单主色、
线性图标、文案净化与等宽数字）。新建界面走三段，美化走后两段。

**来源与许可证**（合成编排层为原创整合，子目录内容版权归原作者）：

- ui-ux-pro-max：[nextlevelbuilder/ui-ux-pro-max-skill](https://github.com/nextlevelbuilder/ui-ux-pro-max-skill)，MIT
- frontend-design：[anthropics/skills](https://github.com/anthropics/skills)，Apache-2.0
- de-ai-ui：[tinydesign-wq/chris-skills](https://github.com/tinydesign-wq/chris-skills)，MIT

---

## 自动化脚本（助理型 AI 专用）

<a id="bilibili-video"></a>

### `bilibili-video` — B站视频获取与关键帧抽帧

路径：[`skills/bilibili-video/`](skills/bilibili-video/SKILL.md)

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

路径：[`skills/steam-price-watcher/`](skills/steam-price-watcher/SKILL.md)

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

路径：[`skills/github-release-watcher/`](skills/github-release-watcher/SKILL.md)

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
