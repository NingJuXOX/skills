# Personal AI Agent Skills（个人技能与工具仓库）

个人维护的 AI Agent Skills 与实用脚本合集。

## 目录结构

```text
.
├── skills/
│   └── bilibili-video/          # B站视频获取与四路智能混合抽帧 Skill（双端通用）
│       ├── SKILL.md
│       └── scripts/
│           ├── _common.py
│           ├── bili_auto.py
│           └── bili.py
├── steam_price_watcher.py       # Steam 国区盯价与特惠过滤脚本（原样保留）
└── watchlist.json
```

---

## Skills

### 1. `bilibili-video` — B站视频获取与关键帧抽帧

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

---

## 其他保留脚本

### Steam 国区盯价工具（`steam_price_watcher.py`）

纯 Python 3 标准库实现的 Steam 国区游戏价格监控与特惠筛选脚本，零第三方依赖，无需登录 Steam，也无需 API Key（脚本与 `watchlist.json` 保持原样未改动）。

#### 快速开始

```bash
# 常规检查：白名单 → 公开愿望单（如开启）→ 国区特惠大盘
python3 steam_price_watcher.py

# 只扫国区特惠大盘
python3 steam_price_watcher.py --scan --limit 5 --min-discount 30 --min-positive 80 --max-price 150

# 临时查单款游戏（支持游戏名或 appid，不改配置和状态）
python3 steam_price_watcher.py --check "赛博朋克 2077"
python3 steam_price_watcher.py --check 1091500

# 搜索商店查 appid / 直接加进白名单 / 批量导入已拥有游戏
python3 steam_price_watcher.py --search "黑神话"
python3 steam_price_watcher.py --add "黑神话" --pick 1 --display-name "黑神话：悟空"
python3 steam_price_watcher.py --import-owned owned.txt
```
