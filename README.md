# Steam 国区盯价工具（steam-price-watcher）

纯 Python 3 标准库实现的 Steam 国区游戏价格监控与特惠筛选脚本，零第三方依赖，无需登录 Steam，也无需 API Key。

## 功能特性

- **四层读取机制**
  1. **白名单（我的愿望单）**：`watchlist.json` 中的 `whitelist`（兼容旧键名 `games`），每次运行永远最先检查、最先输出；首次运行仅建立基线，后续只在「新打折」或「现价更低」时提醒，无变化时输出单行 `NO_CHANGE`（退出码 `0`）。
  2. **公开 Steam 愿望单同步（可选）**：在 `steam_wishlist` 中开启并填写 17 位 64 位 `steamid`，自动拉取公开愿望单并与白名单去重（白名单优先）；内置 `max_items` 上限（默认 `100`，`0` 表示不限）防止超大愿望单耗时过久。
  3. **Steam 国区特惠大盘扫描**：在 `market_scan` 中按自定义条件过滤国区特惠游戏——支持游戏类型（`genres`）、偏好类型排序（`preferred_genres` + `genre_weight`）、最低好评率（`min_positive_rate`）、现价区间（`min_price_yuan` / `max_price_yuan`）、最低折扣（`min_discount_percent`）、有效结果上限（`max_valid_results`）及候选上限（`max_candidates`）。
  4. **随时临时查价**：`--check <游戏名或appid>` 仅打印实时价格、类型和好评率，不改动配置和状态文件；同时支持 `--search` 商店搜索、`--add` 加入白名单、`--import-owned` 批量导入已拥有游戏。
- **已拥有排除**：在 `watchlist.json` 的 `owned_appids` 中配置已拥有游戏的 appid，大盘扫描与输出会自动跳过；支持 `--import-owned <文件>` 从文本文件批量导入（每行一个 appid 或游戏名，游戏名自动走 `storesearch` 解析）。
- **史低与首次记录标记**：`state.json` 自动记录每款游戏的历史最低价与日期（`Asia/Shanghai`）；现价严格跌破历史最低价时标注 `「史低」`，无历史记录时标注 `「首次记录」`（不假装史低）。
- **折扣截止提醒**：尝试从 `appdetails` 提取折扣结束时间，关注游戏折扣剩余不足 48 小时时单独输出一行提醒；若 `appdetails` 未提供截止时间，会在报告折扣时明确说明取不到。
- **稳健的网络与异常处理**：单次请求超时 15 秒、失败重试 2 次、请求间隔不少于 1 秒；无价格条目（免费 / 未发售 / 锁区）单独标注 `[无价格]`；查价失败明确输出 `[查价失败]` 并返回退出码 `1`，绝不误报为无折扣。
- **完整中文注释**：脚本与配置文件均附详细中文说明，开箱即用。

## 快速开始

确保已安装 Python 3.9+（无需 `pip install` 任何依赖）：

```bash
# 常规检查：白名单 → 公开愿望单（如开启）→ 国区特惠大盘
python3 steam_price_watcher.py

# 只扫国区特惠大盘（命令行参数可临时覆盖配置里的过滤条件与偏好类型）
python3 steam_price_watcher.py --scan --limit 5 --min-discount 30 --min-positive 80 --max-price 150
python3 steam_price_watcher.py --scan --genre 动作 --prefer-genre 角色扮演 --genre-weight 20 --limit 5

# 临时查单款游戏（支持游戏名或 appid，不改配置和状态）
python3 steam_price_watcher.py --check "赛博朋克 2077"
python3 steam_price_watcher.py --check 1091500

# 搜索商店查 appid / 直接加进白名单 / 批量导入已拥有游戏
python3 steam_price_watcher.py --search "黑神话"
python3 steam_price_watcher.py --add "黑神话" --pick 1 --display-name "黑神话：悟空"
python3 steam_price_watcher.py --import-owned owned.txt
```

## 配置文件说明（`watchlist.json`）

`watchlist.json` 为标准 JSON（说明写在 `_comment*` 字段中，脚本会自动忽略）：

- `whitelist`：重点盯价的白名单（内置两款标注 `"example": true` 的示例游戏，可直接删改）。
- `owned_appids`：已拥有游戏 appid 数组（默认 `[]`），大盘扫描和输出均会跳过。
- `steam_wishlist`：公开 Steam 愿望单同步开关（默认关闭）。
- `market_scan`：国区特惠大盘扫描与过滤条件；`only_new_discounts` 默认为 `true`（常规运行只报新出现或降价的特惠，`--scan` 模式始终列出当前全部符合条件的特惠）；`preferred_genres`（默认 `[]`）与 `genre_weight`（默认 `20`）用于偏好类型排序加权并标注命中类型。

运行后会在同目录自动生成 `state.json` 记录价格基线与历史最低价（已加入 `.gitignore`）。

## 说明

- Steam 的 `appreviews` 接口目前可能 302 跳转至商店首页，脚本会自动回退解析商店页面的简体中文评测摘要并在输出中标明来源。
- Steam 国区 `appdetails` 接口当前通常不返回折扣截止时间字段，因此仅在接口返回该字段时可计算剩余时间，取不到时会明确提示。
