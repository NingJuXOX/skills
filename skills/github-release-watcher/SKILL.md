---
name: github-release-watcher
description: GitHub 项目更新盯梢（Windows / Linux / macOS 全端通用）。用户问某个 GitHub 项目有没有新版本、最新版是多少、更新了什么，或要盯一批仓库的 Release 更新、下载/拉取源码前先确认版本时用：脚本直连 GitHub API 查正式 Release（无 Release 回退 tag、再回退最新 commit），禁止凭记忆或搜索摘要报版本号。
---

# GitHub 项目更新盯梢

版本号和发布时间是时效数据：**禁止凭记忆或搜索摘要报版本**，一律跑脚本查
GitHub API，并给出版本、发布时间和 Release 链接。查不到就明说查不到，
不要把查询失败说成「没有新版」。

## 工具与安装（全端通用）

依赖：只有 `Python 3`（纯标准库，零第三方依赖），不需要建 venv，
无需登录 GitHub。下文 `<技能目录>` 指本技能所在目录。

- **Linux / macOS**：`python3 <技能目录>/scripts/check_releases.py ...`
- **Windows（PowerShell）**：`python <技能目录>\scripts\check_releases.py ...`

跨平台处理（脚本内建）：强制 UTF-8 控制台输出（避开 Windows GBK 报错）；
配置/状态文件兼容 UTF-8、UTF-8-BOM、GB18030（记事本另存不报错）；
路径走 `pathlib`，状态文件与脚本同目录。

## 两种用法

### 1. 临时查一个项目（不改任何配置/状态）

```bash
python3 <技能目录>/scripts/check_releases.py --repo owner/name
```

输出 JSON：`tag`（最新版）、`kind`（`release` / `tag` / `commit`，
无正式 Release 时自动回退）、`published_at`、`url`、`changelog`
（更新日志，过长截断并注明）、`recent_tags`（最近 5 个版本）。
下载项目或拉取源码前，先用这条确认最新版再动手，别凭印象下旧版。

### 2. 盯一批项目（定期检查，只报新版）

```bash
python3 <技能目录>/scripts/check_releases.py --add owner/name [显示名]  # 加入盯列表并记基线
python3 <技能目录>/scripts/check_releases.py --list                     # 看盯的项目和已记录版本
python3 <技能目录>/scripts/check_releases.py --remove owner/name        # 移出盯列表
python3 <技能目录>/scripts/check_releases.py                            # 检查全部，有新版输出 JSON
python3 <技能目录>/scripts/check_releases.py --ack                      # 通知发成功后清除待发记录
python3 <技能目录>/scripts/check_releases.py --status                   # 只看记录，不联网
```

- 首次加入只记基线，**不把当前版当新版报**；之后检查只报基线之后的新版，
  发版勤、一次跳好几版时会逐版列出（旧→新）。
- 无参检查输出 `status`：`baseline`（首次记录）/ `no_updates`（无新版，
  可静默）/ `updates` / `partial_error`（部分失败但有更新）/ `error`。
  `updates` 每项含项目、旧版→新版、发布时间、链接和更新日志。
- **防丢机制**：发现的新版先写入 `pending.json`，调用方通知用户成功后
  再跑 `--ack` 清除；没 ack 的更新下次检查会重复带出，避免通知失败丢消息。
  不要手改状态文件。
- 状态文件（与脚本同目录，自动生成）：`repos.json` 盯列表、
  `versions.json` 已记录版本、`history.jsonl` 新版历史、`pending.json` 待发。
  **这些是个人数据，不要提交到公开仓库**（技能目录 `.gitignore` 已忽略；
  仓库里只有 `repos.example.json` 示例，示例不含任何人的关注列表）。

## 限频与失败处理

- 无 token 时 GitHub API 60 次/小时，盯几个项目绰绰有余；环境变量
  `GITHUB_TOKEN` 存在时脚本自动带上（5000 次/小时）。token 只走环境变量，
  不要写进配置文件或仓库。
- 限频、仓库不存在/私有、网络失败都会在 JSON `errors` 里明说原因，
  限频时附恢复时间。**查询失败 ≠ 没有新版**，向用户报告时分清。
- 只认正式 Release（跳过 draft 和 prerelease）；项目只发预发布版时
  会回退到 tag/commit，`kind` 字段会标明，报告时说明口径。

## 执行规范

- 固定来源的数据用脚本抓，不要让模型联网搜索版本号，省 token 又准。
- 报告新版时给：项目名、旧版→新版、发布时间（换算到用户时区）、
  更新日志要点（提炼，不要整段复制）、Release 链接；多版逐版列。
- 定期盯梢（如每日晨报）只在有新版时打扰用户，无新版静默；
  通知成功后再 `--ack`，失败保留 pending 下次重报。
- 新增盯梢对象前先 `--repo` 查一遍确认仓库存在且口径（Release/tag/commit）
  符合预期，再 `--add`。
