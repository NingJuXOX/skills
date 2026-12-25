---
name: bilibili-video
description: B站视频获取与关键帧抽帧（Windows / Linux / macOS 双端通用）。用户发 B 站链接（BV 号、av 号、b23.tv 短链、分享文案、多 P 链接）让你看视频、总结视频、拆解视频时用：先拉元数据/字幕/弹幕，再按需拉视频流抽帧拼图，结合图文按时间线总结。禁止只靠标题、简介、热评脑补视频内容。
---

# B站视频获取与关键帧抽帧

顺序固定：获取元数据/字幕 → 拉取视频流 → 抽帧拼图 → 结合图文总结。
不得只靠网页标题或热评脑补；实际拉到什么就说什么，拉不到的明说。
本技能面向普通 UP 主投稿视频（支持 BV 号、av 号、`b23.tv` 短链、App 分享文案、多 P `?p=N` / `--p N`），**不支持番剧/影视（`ep`/`ss`/`md`）**。

## 工具与安装（双端通用）

依赖：`Python 3`、`ffmpeg`（含 `ffprobe`）、`yt-dlp`、`bilibili-api-python`、`httpx`。
下文 `<技能目录>` 指本技能所在目录；默认工作目录 `~/workspace/bilibili-video/work/`（可用 `--out` 改）。

在技能目录建 venv：

- **Linux / macOS**：
  ```bash
  python3 -m venv .venv && .venv/bin/pip install yt-dlp bilibili-api-python httpx
  ```
- **Windows（PowerShell）**：
  ```powershell
  python -m venv .venv; .\.venv\Scripts\pip.exe install yt-dlp bilibili-api-python httpx
  ```

**首选一条命令跑完**：
- **Linux / macOS**：
  ```bash
  <技能目录>/.venv/bin/python <技能目录>/scripts/bili_auto.py "<BV/av/b23.tv/完整链接>"
  ```
- **Windows（PowerShell）**：
  ```powershell
  <技能目录>\.venv\Scripts\python.exe <技能目录>\scripts\bili_auto.py "<BV/av/b23.tv/完整链接>"
  ```
常用可选参数：`--p <分P号>` / `--mode smart|uniform|scene`（默认 `smart`） / `--max-frames <数>` / `--scene-threshold <阈值>` / `--start <时间>` / `--end <时间>` / `--interval <秒>` / `--out <目录>` / `--keep-video` / `--insecure`

自动完成：链接解析（支持 `b23.tv` 重定向、av 转 BV、多 P 定位）→ 元数据 → 弹幕 → 字幕尝试 → 下载 480P → 按 `ffprobe` 测得的视频真实时长与**智能混合抽帧（默认 `smart`）**选帧（首尾锚点 + 约 30% 均匀保底骨架 + 字幕重点 `[T]` + 弹幕高能峰值 `[H]` + 视觉场景切变 `[S]` 按变化强度优先填充，带最小时间间距去重，总帧封顶 80）→ 拼图（4 列、每张 ≤20 帧、自动适配系统字体叠原视频时间戳与类型标签）→ 清单。

产物在 `~/workspace/bilibili-video/work/<BV>/`（多 P 为 `<BV>_p<N>/`）：
`manifest.json` + `manifest.txt`（拉到了什么/分 P 信息/帧数/时间覆盖/字幕有无/失败原因）、`sheet_*.jpg`、`danmaku.txt`、字幕文件（有才有）；临时视频抽完自动删。弹幕/字幕单步失败不中断，清单记原因；下载或抽帧失败退出码非 0。跑完读 manifest + 拼图，再按时间线总结。

分步封装脚本 `scripts/bili.py` 保留备用（单独补元信息/弹幕/字幕/重点区间精抽时用，同样支持 BV/av/b23.tv/`--p N`）：
`meta <目标>` / `download <目标> [目录]` / `danmaku <目标>` / `subtitle <目标> [目录]` / `frames <视频> [间隔秒] [--mode smart|uniform|scene] [--start T --end T]`

### 下载方法对比（实测结论）

| 方法 | 视频 | 字幕 CC/AI | 弹幕 | 备注 |
|---|---|---|---|---|
| **x/v2/dm/view（字幕首选）** | — | ✅ **无登录可拿**（2026-12-24 实测 BV1BCU9zpEbU ai-zh 149 条、BV12N4y1M7rh zh-Hans 136 条） | 同接口也给弹幕分段信息 | 见下，已接进 `bili_auto.py` 与 `bili.py subtitle` |
| **yt-dlp（视频首选）** | ✅ 无登录下 480P 实测成功，格式表列到 1080P | ❌ 无登录拿不到：它走 `x/player/wbi/v2`，只回 `need_login_subtitle=true`+空列表，`--write-subs/--write-auto-subs/--list-subs` 都只有 danmaku | ⚠️ 只有 danmaku xml | 维护活跃；脚本默认校验 TLS 证书，遇代理证书链失败时自动降级加 `--no-check-certificates` 重试 |
| bilibili-api-python | 能拿播放地址，未实测下载 | ❌ `get_subtitle` 明确报 `CredentialNoSessdataException`（它走 player 接口） | ✅ 无登录实测 101 条 | 弹幕用它（按分 P 的 `cid` 精确拉取）；脚本已清 `NO_PROXY` 防 IPv6 异常 |
| BBDown 1.6.3 | ✅ 解析成功（无登录最高 480P） | 无登录无字幕轨（此前实测 BV1aYUrzrExi） | 支持 | 2024-08 后停更两年多，只作 yt-dlp 挂掉时的备胎，不常驻安装 |

**字幕无登录法（2026-12-24 实测，推翻此前"必须登录"结论）**：
`x/player/v2`、`x/player/wbi/v2`（签名/不签名、换 UA/Referer/加参数都试过）
无登录只回 `need_login_subtitle=true`、空列表；但弹幕接口
`GET https://api.bilibili.com/x/v2/dm/view?type=1&oid=<cid>&pid=<aid>`
的 `data.subtitle.subtitles[]` 无登录就带完整 `subtitle_url`
（ai-zh/ai-en/… 及 CC 轨道），直连 `aisubtitle.hdslb.com` 下 JSON 即可，
`body[]` 就是带时间轴字稿。前提：先访问 `www.bilibili.com` 首页拿匿名
`buvid3` cookie，否则 api 可能 412。字幕 CDN 偶发 TLS 超时，重试即可。
`bili_auto.py` 已封装（优先 ai-zh/zh-Hans，输出 `subtitle.<lan>.srt/.txt`，
manifest 记轨道和条数）；dm/view 无轨道 = 视频本身无 CC/AI 字幕
（BV1aYUrzrExi 实测为空），这时才用下面兜底。不要用用户账号登录抓取，
不要绕大会员/付费内容。

### 字幕兜底（按优先级）

1. **弹幕时间轴**：`bili.py danmaku`，能定位笑点/重点段落，但不是台词。
2. **音频转写**：下音频流 → ffmpeg 转 16k 单声道 wav → 用你自己的
   语音转写服务/工具转写。无旁白的视频转写可能为空；为空时如实说，不要编台词。
3. **画面文字**：很多 B站短视频台词就打在画面上，抽帧拼图直接能读。

## 执行规范

1. **输入识别**：支持 BV 号、av 号、`b23.tv` 短链、完整链接（含 `?p=N` 分 P）或 App 分享文案；番剧/影视（`ep`/`ss`/`md`）直接明确告知不支持。登录态、大会员、地区限制、风控（412 等）挡住时明确报错并降级为「已有字幕/简介/弹幕 + 公开片段」，严禁伪造已观看内容。
2. **获取策略（优先低成本）**：默认直接跑 `bili_auto.py` 一条命令；
   只想先看主题不抽帧时才单独 `bili.py meta`。480P 够抽帧，别下高清浪费带宽。
3. **抽帧与拼图**（`bili_auto.py` 默认启用 `smart` 智能混合抽帧，不再单纯均匀抽）：
   - **默认 `smart` 模式（推荐）**：总帧按视频真实时长自适应预算（≤3min: 32 帧，3–10min: 48 帧，10–20min: 60 帧，>20min: 80 帧封顶），由**四路信号融合**并按最小时间间隔去重：
     1. **均匀保底骨架**（白字 `HH:MM:SS`，占 ~30%）：保证全片时间轴不断档、无盲区。
     2. **字幕重点信号**（绿字 `HH:MM:SS [T]`，占 ≤22%）：有字幕时自动识别章节/序号（第一/首先/最后）、核心/总结/演示/对比/避坑等重点句、数据参数句以及长停顿新段落起点，并在 `manifest` 列出对应时间点与短句摘要。
     3. **弹幕高能峰值**（青字 `HH:MM:SS [H]`，占 ≤15%）：基于已拉取的弹幕密度自动识别高能/名场面瞬间。
     4. **视觉场景切变**（黄字 `HH:MM:SS [S]`，占剩余 ~35–45%）：通过 `ffmpeg` 场景变化检测按 `scene_score` 降序抓取 PPT 翻页、镜头切换、图表/代码演示等关键画面。
   - **可选模式**：PPT/纯教程强切换可用 `--mode scene`；需要严格等间隔时传 `--mode uniform` 或直接指定 `--interval <秒>`。
   - **重点区间二次精抽**：看完初版拼图后，若某一段是核心重点或画面文字太小，可用 `--start 01:20 --end 02:00 --max-frames 20`（配合 `--keep-video` 保留的本地视频用 `bili.py frames` 或重跑 `bili_auto.py`）对该区间加密补抽；`bili.py frames` 也支持 `--subtitle` 和 `--danmaku` 叠加重点帧。
   - 单帧宽 480px，4 列拼图（每张 ≤20 帧，多了分多张），总宽约 1920px，JPEG `-q:v 4`。
   - 打开拼图查看时优先关注 `[T]` 字幕重点帧、`[S]` 场景切变帧与 `[H]` 弹幕高能帧；文字看不清就对该时间点单独抽高清帧。
4. **输出契约**：
   - 先列实际拉到的素材：元数据（含分 P 信息）/字幕有无/弹幕条数/抽帧张数/时间覆盖。
   - 按时间线输出结论，画面描述必须带时间戳；看不清标「画面模糊/未抽到」。
   - 临时视频/音频文件用完清理，拼图留在工作目录并注明路径。

## 失败回退

拉流失败：报失败原因 + 给用户本地命令模板，等其回传产物再继续：
```bash
yt-dlp --no-playlist -f "bv[height<=720]+ba" "https://www.bilibili.com/video/<BV>"
ffmpeg -i video.mp4 -vf "fps=1/5,scale=480:-2,tile=4x5" -frames:v 1 sheet.jpg
```
