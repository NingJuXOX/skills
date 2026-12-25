#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
Steam 国区盯价工具（Windows / Linux / macOS 全端通用；纯 Python 3 标准库，
零第三方依赖，无需登录 Steam，无需 API Key）

跨平台处理：强制 UTF-8 控制台输出（避开 Windows GBK 报错）；配置文件兼容
UTF-8 / UTF-8-BOM / GB18030（记事本另存）；路径全部走 pathlib；时区数据
缺失时退回固定 UTC+8（Windows 无 tzdata 时）；TLS 默认校验，代理证书链
异常时自动降级重试（也可用 --insecure 或环境变量 STEAM_WATCHER_INSECURE=1
显式关闭校验）。

================================================================================
四层读取机制
================================================================================
第 1 层  白名单（我的愿望单）—— watchlist.json 的 "whitelist"（兼容旧键名 "games"）
        永远最先读取、最先输出；沿用 state.json 的基线 / 新打折判断规则。
第 2 层  公开 Steam 愿望单同步（可选）—— watchlist.json 的 "steam_wishlist"
        enabled=true 且填写 64 位 steamid 时，拉取公开愿望单里的 appid，
        与白名单去重（白名单优先），再用与白名单相同的状态 / 新打折规则检查。
第 3 层  Steam 国区特惠大盘扫描 —— watchlist.json 的 "market_scan"
        从 Steam 国区「特惠」搜索结果分页拉取候选游戏，再按自定义条件过滤：
        游戏类型(genres)、最低好评率(min_positive_rate)、现价区间
        (min_price_yuan / max_price_yuan)、最低折扣(min_discount_percent)，
        凑够 max_valid_results 款符合全部条件的游戏即停止；最多检查
        max_candidates 个候选，防止条件过严时无限请求。
第 4 层  随时临时查任意游戏 —— --check <游戏名或appid>
        只打印实时信息，不修改 watchlist.json，也不修改 state.json。

================================================================================
用法示例
================================================================================
  python3 steam_price_watcher.py                      # 常规检查：白名单 → 愿望单 → 大盘扫描
  python3 steam_price_watcher.py --scan               # 只做大盘扫描，始终列出当前符合条件的游戏
  python3 steam_price_watcher.py --scan --limit 3 --min-discount 30 --min-positive 80 --max-price 150
  python3 steam_price_watcher.py --scan --genre 动作 --genre 角色扮演
  python3 steam_price_watcher.py --check "赛博朋克 2077"  # 按游戏名临时查价
  python3 steam_price_watcher.py --check 1091500       # 按 appid 临时查价
  python3 steam_price_watcher.py --search "黑神话"      # 搜索国区商店并查看 appid
  python3 steam_price_watcher.py --add "黑神话" --pick 2 --display-name "黑神话：悟空"
  python3 steam_price_watcher.py --import-owned owned.txt  # 批量导入已拥有游戏（跳过大盘扫描和输出）

================================================================================
退出码
================================================================================
  0  正常完成（包括 NO_CHANGE、新打折提醒、[无价格] 提示）
  1  出现 [查价失败] / 配置错误 / 搜索失败等（绝不会把失败当成 NO_CHANGE）
"""

from __future__ import annotations

import argparse
import html
import json
import os
import re
import ssl
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timedelta, timezone
from pathlib import Path
from typing import Any

try:
    from zoneinfo import ZoneInfo, ZoneInfoNotFoundError
except ImportError:  # pragma: no cover - Python < 3.9
    ZoneInfo = None  # type: ignore
    ZoneInfoNotFoundError = Exception  # type: ignore


# ==============================================================================
# 一、全局常量
# ==============================================================================

BASE_DIR = Path(__file__).resolve().parent
DEFAULT_CONFIG_PATH = BASE_DIR / "watchlist.json"   # 默认配置文件（白名单 + 各层设置）
DEFAULT_STATE_PATH = BASE_DIR / "state.json"        # 默认状态文件（记录上次价格，用于比较）


def configure_stdio() -> None:
    """Windows 控制台默认 GBK 会让中文/¥ 输出报错，统一切 UTF-8（无法切时降级替换）。"""
    for stream in (sys.stdout, sys.stderr):
        reconf = getattr(stream, "reconfigure", None)
        if callable(reconf):
            try:
                reconf(encoding="utf-8", errors="replace")
            except Exception:
                pass


def read_text_flexible(path: Path) -> str:
    """读文本文件，兼容 UTF-8 / UTF-8-BOM（Windows 记事本）/ GB18030（旧版记事本 ANSI）。"""
    raw = path.read_bytes()
    for encoding in ("utf-8-sig", "gb18030"):
        try:
            return raw.decode(encoding)
        except UnicodeDecodeError:
            continue
    return raw.decode("utf-8", errors="replace")

# ---- 网络约束：超时 15 秒、失败重试 2 次、任意两次 HTTP 请求间隔 >= 1 秒 ----
REQUEST_TIMEOUT_SEC = 15
MAX_RETRIES = 2  # 失败后最多再重试 2 次（即每个请求最多尝试 3 次）
MIN_REQUEST_INTERVAL_SEC = 1.0
# 使用常规浏览器 User-Agent，避免被当作异常客户端
USER_AGENT = (
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) "
    "AppleWebKit/537.36 (KHTML, like Gecko) "
    "Chrome/131.0.0.0 Safari/537.36"
)

# ---- Steam 官方公开只读接口（均无需登录 / API Key）----
# 游戏详情（国区价格、折扣、类型）：?appids=<id>&cc=cn&l=schinese
APPDETAILS_URL = "https://store.steampowered.com/api/appdetails"
# 按名称搜索国区商店：?term=<关键词>&l=schinese&cc=cn
STORESEARCH_URL = "https://store.steampowered.com/api/storesearch/"
# 公开愿望单（Valve 于 2024 年底弃用 /wishlist/profiles/<id>/wishlistdata/，
# 实测该旧接口现在返回 302；新接口返回 {"response":{"items":[{"appid":..},..]}}）
WISHLIST_URL = "https://api.steampowered.com/IWishlistService/GetWishlist/v1/"
# 国区特惠列表（分页）：infinite=1 时返回 JSON {"results_html": "...", "total_count": N}
# results_html 中每一行带 data-ds-appid="<appid>"
SEARCH_RESULTS_URL = "https://store.steampowered.com/search/results/"
SEARCH_PAGE_SIZE = 50
# 评测统计（好评数 / 总评测数）。注意：实测当前该接口会 302 跳转到商店首页，
# 因此脚本会自动改用下面的商店页面解析好评率（见 fetch_reviews）。
APPREVIEWS_URL = "https://store.steampowered.com/appreviews/{appid}"
# 商店页面（好评率兜底来源）：页面评测摘要里带有 "N% 的 M 篇用户评测为好评"
STORE_APP_PAGE_URL = "https://store.steampowered.com/app/{appid}/"

# state.json 中的保留键（appid 都是纯数字，不会冲突）
MARKET_STATE_KEY = "_market_scan"
HISTORY_STATE_KEY = "_price_history"  # 记录每款游戏的历史最低价与日期

# 关注游戏折扣剩余不足多少小时时输出单独提醒
DISCOUNT_EXPIRY_REMINDER_HOURS = 48

# market_scan 的默认值（配置文件缺省某个字段时使用）
MARKET_DEFAULTS: dict[str, Any] = {
    "enabled": True,
    "only_new_discounts": True,
    "genres": [],
    "preferred_genres": [],
    "genre_weight": 20,
    "min_positive_rate": 0,
    "min_price_yuan": None,
    "max_price_yuan": None,
    "min_discount_percent": 0,
    "max_valid_results": 5,
    "max_candidates": 30,
}

# 游戏类型中英文对照：让 "动作" 与 "Action" 都能匹配上（不区分大小写）
GENRE_ALIASES: dict[str, set[str]] = {
    "action": {"动作"}, "动作": {"action"},
    "adventure": {"冒险"}, "冒险": {"adventure"},
    "rpg": {"角色扮演"}, "角色扮演": {"rpg"},
    "strategy": {"策略"}, "策略": {"strategy"},
    "simulation": {"模拟"}, "模拟": {"simulation"},
    "indie": {"独立"}, "独立": {"indie"},
    "casual": {"休闲"}, "休闲": {"casual"},
    "racing": {"竞速"}, "竞速": {"racing"},
    "sports": {"体育"}, "体育": {"sports"},
    "massively multiplayer": {"大型多人在线"}, "大型多人在线": {"massively multiplayer"},
    "free to play": {"免费开玩"}, "免费开玩": {"free to play"},
    "early access": {"抢先体验"}, "抢先体验": {"early access"},
}


# ==============================================================================
# 二、时间与格式化小工具
# ==============================================================================

def get_shanghai_tz():
    """返回 Asia/Shanghai 时区；系统缺少时区数据时退回固定 UTC+8。"""
    if ZoneInfo is not None:
        try:
            return ZoneInfo("Asia/Shanghai")
        except ZoneInfoNotFoundError:
            pass
    return timezone(timedelta(hours=8))


SHANGHAI_TZ = get_shanghai_tz()


def now_shanghai_str() -> str:
    """当前时间，格式：2026-12-22 19:51:04 Asia/Shanghai。"""
    return datetime.now(SHANGHAI_TZ).strftime("%Y-%m-%d %H:%M:%S Asia/Shanghai")


def today_shanghai_str() -> str:
    """当前日期（Asia/Shanghai），格式：2026-12-22。"""
    return datetime.now(SHANGHAI_TZ).strftime("%Y-%m-%d")


def fen_to_yuan(fen: int) -> str:
    """Steam 价格以「分」为单位，转成 ¥xx.xx。"""
    return f"¥{fen / 100:.2f}"


def format_genres(genres: list[str] | None) -> str:
    return "、".join(genres) if genres else "未知"


def format_reviews(rv: dict[str, Any] | None) -> str:
    """把好评率信息格式化成可读文本。"""
    if not rv:
        return "好评率 未知"
    if rv.get("total", 0) == 0 or rv.get("rate") is None:
        return "好评率 暂无评测"
    scope = f"，{rv['scope']}" if rv.get("scope") else ""
    return f"好评率 {rv['rate']:.1f}%（{rv['total']:,} 篇评测{scope}）"


def parse_discount_end_ts(data: dict[str, Any], price_overview: dict[str, Any]) -> int | None:
    """
    尝试从 appdetails 的 price_overview / data 中提取折扣结束 Unix 时间戳。
    注意：实测 Steam 国区 appdetails 接口当前通常不返回折扣截止时间字段；
    若存在标准或常见时间戳字段则解析，否则返回 None（绝不猜测或伪造）。
    """
    candidate_keys = (
        "discount_expiration",
        "discount_end_date",
        "discount_end_time",
        "discount_until",
        "sale_end_time",
    )
    for container in (price_overview, data):
        if not isinstance(container, dict):
            continue
        for key in candidate_keys:
            val = container.get(key)
            if val is None or isinstance(val, bool):
                continue
            if isinstance(val, (int, float)) and val > 0:
                return int(val)
            if isinstance(val, str):
                s = val.strip()
                if s.isdigit() and int(s) > 0:
                    return int(s)
                if s:
                    try:
                        dt = datetime.fromisoformat(s.replace("Z", "+00:00"))
                        if dt.tzinfo is None:
                            dt = dt.replace(tzinfo=SHANGHAI_TZ)
                        ts = int(dt.timestamp())
                        if ts > 0:
                            return ts
                    except ValueError:
                        pass
    return None


def format_discount_expiry_notice(
    name: str,
    appid: int,
    info: dict[str, Any],
    prefix: str = "",
    now_dt: datetime | None = None,
) -> tuple[str | None, bool]:
    """
    生成折扣截止提醒行，返回 (提醒文本或 None, 是否属于剩余不足 48 小时的紧急提醒)。
    - 非打折或无价格条目：返回 (None, False)。
    - appdetails 提供了折扣结束时间：
      * 0 < 剩余时间 < 48 小时：返回紧急提醒行和 True；
      * 其余情况（>= 48 小时或已过期）：返回 (None, False)。
    - appdetails 未提供折扣结束时间：明确说明取不到，返回 (说明文本, False)。
    """
    if info.get("price_status") != "priced" or int(info.get("discount_percent", 0)) <= 0:
        return None, False

    ts = info.get("discount_end_ts")
    if isinstance(ts, (int, float)) and not isinstance(ts, bool) and ts > 0:
        now = now_dt if now_dt is not None else datetime.now(SHANGHAI_TZ)
        end_dt = datetime.fromtimestamp(int(ts), tz=SHANGHAI_TZ)
        remaining_sec = (end_dt - now).total_seconds()
        if 0 < remaining_sec < DISCOUNT_EXPIRY_REMINDER_HOURS * 3600:
            total_mins = max(1, int(remaining_sec // 60))
            hours, mins = divmod(total_mins, 60)
            rem_str = f"{hours} 小时 {mins} 分钟" if hours > 0 else f"{mins} 分钟"
            line = (
                f"[折扣即将截止] {prefix}{name} (appid={appid}) 折扣 -{info['discount_percent']}%"
                f"（现价 {fen_to_yuan(info['final_fen'])}）剩余 {rem_str}，"
                f"截止时间: {end_dt.strftime('%Y-%m-%d %H:%M:%S Asia/Shanghai')}"
            )
            return line, True
        return None, False

    return (
        f"[折扣截止提醒] {prefix}{name} (appid={appid}) 当前折扣 -{info['discount_percent']}%，"
        f"但 Steam appdetails 接口未提供折扣结束时间，无法判断剩余是否不足 {DISCOUNT_EXPIRY_REMINDER_HOURS} 小时",
        False,
    )


def format_game_line(name: str, appid: int, info: dict[str, Any], checked_at: str,
                     prefix: str = "", reviews: dict[str, Any] | None = None,
                     hist_tag: str = "", preferred_hits: list[str] | None = None) -> str:
    """
    统一的游戏信息行：
    游戏名 [「史低」/「首次记录」] / 原价 ¥xx.xx / -xx% / 现价 ¥xx.xx | 类型: .. | 好评率 .. | 查询时间: ..
    """
    tag_part = f" {hist_tag}" if hist_tag else ""
    genre_text = format_genres(info.get("genres"))
    if preferred_hits:
        genre_text += f"（偏好命中: {'、'.join(preferred_hits)}）"
    line = (
        f"{prefix}{name}{tag_part} / 原价 {fen_to_yuan(info['initial_fen'])} / "
        f"-{info['discount_percent']}% / 现价 {fen_to_yuan(info['final_fen'])}"
        f" | 类型: {genre_text}"
    )
    if reviews is not None:
        line += f" | {format_reviews(reviews)}"
    line += f" | appid={appid} | 查询时间: {checked_at}"
    return line


# ==============================================================================
# 三、网络客户端：统一限频（>=1 秒）、超时（15 秒）、重试（2 次）
# ==============================================================================

class _NoRedirect(urllib.request.HTTPRedirectHandler):
    """禁止自动跟随跳转：评测接口若被 302 到商店首页，需要识别出来而不是拿到首页 HTML。"""

    def redirect_request(self, req, fp, code, msg, headers, newurl):  # noqa: D401
        return None


class SteamClient:
    """带限频、超时和重试的 Steam 商店只读客户端。"""

    def __init__(
        self,
        timeout: int = REQUEST_TIMEOUT_SEC,
        retries: int = MAX_RETRIES,
        min_interval: float = MIN_REQUEST_INTERVAL_SEC,
        insecure: bool = False,
    ) -> None:
        self.timeout = timeout
        self.retries = retries
        self.min_interval = min_interval
        self._last_request_monotonic: float | None = None
        # TLS 默认校验；--insecure / STEAM_WATCHER_INSECURE=1 显式关闭，
        # 或遇代理证书链异常时自动降级一次（与 bilibili-video 技能同一做法）
        self._insecure = insecure or os.environ.get("STEAM_WATCHER_INSECURE") == "1"
        self._build_openers()
        # 评测 JSON 接口一旦确认不可用（被跳转），本次运行后续直接走商店页面兜底，省去无效请求
        self.appreviews_available = True
        # 缓存：同一次运行中同一 appid 的详情 / 评测只请求一次
        self._details_cache: dict[int, dict[str, Any]] = {}
        self._reviews_cache: dict[int, dict[str, Any]] = {}

    def _build_openers(self) -> None:
        if self._insecure:
            ctx = ssl._create_unverified_context()
            https = urllib.request.HTTPSHandler(context=ctx)
            self._opener = urllib.request.build_opener(https)
            self._opener_no_redirect = urllib.request.build_opener(_NoRedirect, https)
        else:
            self._opener = urllib.request.build_opener()
            self._opener_no_redirect = urllib.request.build_opener(_NoRedirect)

    def _downgrade_tls(self) -> bool:
        """证书链异常时降级为不校验并重建 opener；已降级过则返回 False。"""
        if self._insecure:
            return False
        self._insecure = True
        self._build_openers()
        print("[提示] TLS 证书校验失败（常见于代理环境），已降级为不校验重试", file=sys.stderr)
        return True

    def _wait_rate_limit(self) -> None:
        """保证距离上一次 HTTP 请求（包括重试、评测请求、页面请求）至少间隔 1 秒。"""
        if self._last_request_monotonic is not None:
            elapsed = time.monotonic() - self._last_request_monotonic
            if elapsed < self.min_interval:
                time.sleep(self.min_interval - elapsed)

    def _get(self, full_url: str, accept: str, allow_redirect: bool = True) -> tuple[int, str]:
        """
        发起一次带重试的 GET 请求，返回 (状态码, 响应文本)。
        allow_redirect=False 时遇到 3xx 不跟随，直接返回该状态码（不重试，因为跳转不是临时故障）。
        """
        headers = {
            "User-Agent": USER_AGENT,
            "Accept": accept,
            "Accept-Language": "zh-CN,zh;q=0.9,en;q=0.8",
        }
        last_err: str = "未知错误"
        for attempt in range(self.retries + 1):
            opener = self._opener if allow_redirect else self._opener_no_redirect
            self._wait_rate_limit()
            req = urllib.request.Request(full_url, headers=headers, method="GET")
            try:
                self._last_request_monotonic = time.monotonic()
                with opener.open(req, timeout=self.timeout) as resp:
                    status = getattr(resp, "status", 200)
                    raw = resp.read().decode("utf-8", errors="replace")
                    if status != 200:
                        raise RuntimeError(f"HTTP 状态码 {status}")
                    return status, raw
            except urllib.error.HTTPError as exc:
                if 300 <= exc.code < 400 and not allow_redirect:
                    return exc.code, ""  # 跳转：交给调用方决定兜底方案
                last_err = f"HTTP {exc.code} {exc.reason}"
            except urllib.error.URLError as exc:
                reason = exc.reason
                if isinstance(reason, ssl.SSLError) or "CERTIFICATE_VERIFY_FAILED" in str(reason):
                    if self._downgrade_tls():
                        continue
                last_err = f"网络错误: {reason}"
            except ssl.SSLError as exc:
                if self._downgrade_tls():
                    continue
                last_err = f"TLS 错误: {exc}"
            except TimeoutError:
                last_err = f"请求超时（>{self.timeout}s）"
            except Exception as exc:  # noqa: BLE001
                last_err = f"{type(exc).__name__}: {exc}"

            if attempt < self.retries:
                # 下次重试前依然保证至少 1 秒间隔（由 _wait_rate_limit 保障）
                continue

        raise RuntimeError(f"重试 {self.retries} 次后仍失败（{last_err}）")

    def get_json(self, url: str, params: dict[str, Any]) -> Any:
        """GET 并解析 JSON。"""
        full_url = f"{url}?{urllib.parse.urlencode(params)}" if params else url
        _, raw = self._get(full_url, "application/json, text/plain, */*")
        try:
            return json.loads(raw)
        except json.JSONDecodeError as exc:
            raise RuntimeError(f"响应 JSON 解析失败: {exc}") from exc

    def get_text(self, url: str, params: dict[str, Any]) -> str:
        """GET 并返回 HTML 文本。"""
        full_url = f"{url}?{urllib.parse.urlencode(params)}" if params else url
        _, raw = self._get(full_url, "text/html,application/xhtml+xml,*/*")
        return raw

    # ------------------------------------------------------------------
    # 游戏详情：国区价格 + 类型
    # ------------------------------------------------------------------
    def fetch_app_details(self, appid: int) -> dict[str, Any]:
        """
        调用 appdetails 获取国区详情，返回统一结构：
          price_status: "priced" | "no_price" | "unavailable"
          priced 时包含 initial_fen / final_fen / discount_percent
          另外包含 store_name / genres（类型描述列表）/ type
        网络失败会抛出 RuntimeError（由调用方记为 [查价失败]）。
        """
        if appid in self._details_cache:
            return self._details_cache[appid]

        payload = self.get_json(APPDETAILS_URL, {"appids": str(appid), "cc": "cn", "l": "schinese"})
        key = str(appid)
        if not isinstance(payload, dict) or key not in payload:
            raise RuntimeError(f"返回结果缺少 appid={appid} 字段")
        entry = payload[key]
        if not isinstance(entry, dict):
            raise RuntimeError("appdetails 返回结构异常")

        if not entry.get("success", False):
            result: dict[str, Any] = {
                "price_status": "unavailable",
                "reason": "Steam 未返回该游戏国区数据（可能锁区、已下架或 appid 无效）",
                "genres": [],
            }
            self._details_cache[appid] = result
            return result

        data = entry.get("data") or {}
        genres = [
            str(g.get("description", "")).strip()
            for g in (data.get("genres") or [])
            if isinstance(g, dict) and g.get("description")
        ]
        result = {"store_name": str(data.get("name", "")), "genres": genres, "type": data.get("type")}

        price_overview = data.get("price_overview")
        if isinstance(price_overview, dict) and "final" in price_overview:
            result.update(
                price_status="priced",
                initial_fen=int(price_overview.get("initial", price_overview["final"])),
                final_fen=int(price_overview["final"]),
                discount_percent=int(price_overview.get("discount_percent", 0)),
                currency=str(price_overview.get("currency", "CNY")),
                discount_end_ts=parse_discount_end_ts(data, price_overview),
            )
        else:
            # 无 price_overview：区分免费、未发售或其他无价情况
            if data.get("is_free") is True:
                reason = "免费游戏（无价格字段）"
            elif isinstance(data.get("release_date"), dict) and data["release_date"].get("coming_soon") is True:
                date_text = data["release_date"].get("date") or "待定"
                reason = f"未发售（预计：{date_text}，无价格字段）"
            else:
                reason = "无价格字段（可能免费/未发售/国区锁区/仅捆绑销售）"
            result.update(price_status="no_price", reason=reason)

        self._details_cache[appid] = result
        return result

    # 兼容旧名字
    fetch_app_price = fetch_app_details

    # ------------------------------------------------------------------
    # 好评率
    # ------------------------------------------------------------------
    def fetch_reviews(self, appid: int) -> dict[str, Any]:
        """
        获取好评率，返回 {"rate": 百分比或 None, "total": 总评测数, "positive": 好评数或 None, "scope": 说明}。
        优先调用官方 appreviews JSON 接口（全部语言），好评率 = total_positive / total_reviews * 100；
        若该接口被跳转或返回异常，则解析 Steam 商店页面评测摘要中的好评百分比与评测数作为兜底
        （商店页面显示的是当前语言/全部评测的摘要，会在 scope 中注明）。
        获取失败不抛异常，返回 rate=None，避免因好评率影响价格检查。
        """
        if appid in self._reviews_cache:
            return self._reviews_cache[appid]

        result: dict[str, Any] | None = None
        if self.appreviews_available:
            try:
                url = APPREVIEWS_URL.format(appid=appid) + "?" + urllib.parse.urlencode(
                    {"json": 1, "language": "all", "purchase_type": "all", "num_per_page": 0}
                )
                status, raw = self._get(url, "application/json", allow_redirect=False)
                if 300 <= status < 400:
                    self.appreviews_available = False  # 接口被跳转，后续不再尝试
                else:
                    summary = (json.loads(raw) or {}).get("query_summary") or {}
                    total = int(summary.get("total_reviews", 0))
                    positive = int(summary.get("total_positive", 0))
                    result = {
                        "total": total,
                        "positive": positive,
                        "rate": round(positive / total * 100, 1) if total > 0 else None,  # 0 篇评测时不算比例
                        "scope": "全部语言",
                    }
            except Exception:  # noqa: BLE001
                result = None

        if result is None:
            result = self._fetch_reviews_from_store_page(appid)

        self._reviews_cache[appid] = result
        return result

    def _fetch_reviews_from_store_page(self, appid: int) -> dict[str, Any]:
        """兜底：从商店页面的评测摘要解析好评率。"""
        unknown = {"total": 0, "positive": None, "rate": None, "scope": "未知"}
        try:
            page = self.get_text(STORE_APP_PAGE_URL.format(appid=appid), {"cc": "cn", "l": "schinese"})
        except Exception:  # noqa: BLE001
            return unknown
        start = page.find('id="userReviews"')
        if start < 0:
            # 页面没有评测摘要：通常是尚无评测
            return {"total": 0, "positive": None, "rate": None, "scope": "暂无评测"}
        segment = page[start:start + 12000]
        end = segment.find("glance_tags")
        if end > 0:
            segment = segment[:end]

        rows = re.findall(
            r'<a class="user_reviews_summary_row".*?</a>', segment, flags=re.S
        )
        chosen = None
        for row in rows:
            if "最近评测" in row or "Recent Reviews" in row:
                continue  # 最近 30 天的评测不代表总体
            chosen = row
            break
        if chosen is None:
            chosen = rows[0] if rows else segment

        text = html.unescape(re.sub(r"<[^>]+>", " ", chosen))
        text = re.sub(r"\s+", " ", text)
        m = re.search(r"([\d,]+)\s*篇用户评测中有\s*(\d+)%\s*为好评", text)
        if m:
            total, rate = int(m.group(1).replace(",", "")), float(m.group(2))
        else:
            m = re.search(r"(\d+)%\s*of the\s*([\d,]+)\s*user reviews", text)
            if not m:
                return {"total": 0, "positive": None, "rate": None, "scope": "暂无评测"}
            rate, total = float(m.group(1)), int(m.group(2).replace(",", ""))
        label = re.search(r'<div class="subtitle column[^"]*">\s*([^<:：]+)', chosen)
        scope = "商店页面" + (f"·{label.group(1).strip()}" if label else "")
        return {
            "total": total,
            "positive": round(total * rate / 100),
            "rate": rate if total > 0 else None,
            "scope": scope,
        }

    # ------------------------------------------------------------------
    # 搜索
    # ------------------------------------------------------------------
    def search_games(self, term: str) -> list[dict[str, Any]]:
        """按名称搜索国区商店，返回 [{appid, name, price}]。"""
        payload = self.get_json(STORESEARCH_URL, {"term": term, "l": "schinese", "cc": "cn"})
        items = payload.get("items") if isinstance(payload, dict) else None
        if not isinstance(items, list):
            return []
        results: list[dict[str, Any]] = []
        for item in items:
            if not isinstance(item, dict) or "id" not in item:
                continue
            price_info = item.get("price")
            price_str = "无价格/免费"
            if isinstance(price_info, dict) and "final" in price_info:
                price_str = fen_to_yuan(int(price_info["final"]))
            results.append({"appid": int(item["id"]), "name": str(item.get("name", "")), "price": price_str})
        return results

    # ------------------------------------------------------------------
    # 公开愿望单
    # ------------------------------------------------------------------
    def fetch_public_wishlist(self, steamid: str) -> list[int]:
        """
        读取公开 Steam 愿望单的 appid 列表。
        返回空列表表示愿望单为空 / 未公开 / SteamID 无效（接口对这几种情况都返回 {"response":{}}）。
        """
        payload = self.get_json(WISHLIST_URL, {"steamid": steamid})
        resp = payload.get("response") if isinstance(payload, dict) else None
        items = resp.get("items") if isinstance(resp, dict) else None
        if not isinstance(items, list):
            return []
        appids: list[int] = []
        for it in items:
            if isinstance(it, dict) and "appid" in it:
                appids.append(int(it["appid"]))
        return appids

    # ------------------------------------------------------------------
    # 国区特惠候选列表（分页）
    # ------------------------------------------------------------------
    def fetch_specials_page(self, start: int, count: int = SEARCH_PAGE_SIZE) -> tuple[list[int], int]:
        """
        拉取 Steam 国区「特惠」搜索结果的一页，返回 ([appid, ...], 总数)。
        category1=998 只看游戏本体（排除 DLC / 原声等）。
        """
        payload = self.get_json(
            SEARCH_RESULTS_URL,
            {
                "query": "", "start": start, "count": count, "specials": 1,
                "cc": "cn", "l": "schinese", "infinite": 1, "category1": 998,
            },
        )
        if not isinstance(payload, dict) or "results_html" not in payload:
            raise RuntimeError("特惠列表返回结构异常")
        html_text = str(payload.get("results_html") or "")
        appids: list[int] = []
        # 每一行结果是一个 <a ... data-ds-appid="123" ...>；捆绑包只有 data-ds-bundleid，会被自然跳过
        for m in re.finditer(r'data-ds-appid="([\d,]+)"', html_text):
            first = m.group(1).split(",")[0]
            if first.isdigit():
                appids.append(int(first))
        return appids, int(payload.get("total_count") or 0)


# ==============================================================================
# 四、配置与状态文件读写
# ==============================================================================

def load_config(config_path: Path) -> dict[str, Any]:
    """
    读取 watchlist.json，返回规范化后的配置：
      {"raw": 原始对象, "whitelist_key": 白名单所用键名, "whitelist": [...],
       "steam_wishlist": {...}, "market_scan": {...}}
    白名单优先读取 "whitelist"，没有时兼容旧键名 "games"。
    """
    if not config_path.exists():
        raise FileNotFoundError(f"找不到配置文件: {config_path}")
    raw = json.loads(read_text_flexible(config_path))
    if isinstance(raw, list):  # 兼容：整个文件就是一个数组
        raw = {"games": raw}
    if not isinstance(raw, dict):
        raise ValueError("配置文件格式错误：顶层应为 JSON 对象")

    if isinstance(raw.get("whitelist"), list):
        key = "whitelist"
    elif isinstance(raw.get("games"), list):
        key = "games"
    else:
        raise ValueError("配置文件格式错误：需要包含 whitelist（或旧版 games）数组")

    whitelist: list[dict[str, Any]] = []
    for idx, g in enumerate(raw[key], start=1):
        if not isinstance(g, dict) or "appid" not in g or "name" not in g:
            raise ValueError(f"白名单第 {idx} 条缺少 appid 或 name 字段")
        whitelist.append({"appid": int(g["appid"]), "name": str(g["name"])})

    wl_cfg = raw.get("steam_wishlist") if isinstance(raw.get("steam_wishlist"), dict) else {}
    steam_wishlist = {
        "enabled": bool(wl_cfg.get("enabled", False)),
        "steamid": str(wl_cfg.get("steamid", "") or "").strip(),
        "max_items": int(wl_cfg.get("max_items", 100)),  # 最多检查多少款，0 表示不限制
    }

    ms_raw = raw.get("market_scan") if isinstance(raw.get("market_scan"), dict) else {}
    market = dict(MARKET_DEFAULTS)
    for k in MARKET_DEFAULTS:
        if k in ms_raw:
            market[k] = ms_raw[k]
    market["enabled"] = bool(market["enabled"])
    market["only_new_discounts"] = bool(market["only_new_discounts"])
    market["genres"] = [str(x) for x in (market["genres"] or [])]
    market["preferred_genres"] = [str(x) for x in (market.get("preferred_genres") or [])]
    weight_raw = market.get("genre_weight", MARKET_DEFAULTS["genre_weight"])
    market["genre_weight"] = max(0.0, float(MARKET_DEFAULTS["genre_weight"] if weight_raw is None else weight_raw))
    market["min_positive_rate"] = float(market["min_positive_rate"] or 0)
    market["min_discount_percent"] = int(market["min_discount_percent"] or 0)
    market["max_valid_results"] = max(1, int(market["max_valid_results"] or 1))
    market["max_candidates"] = max(1, int(market["max_candidates"] or 1))

    # 已拥有排除清单（可选，兼容缺省、整数或纯数字字符串，去重保序）
    owned_raw = raw.get("owned_appids")
    owned_appids: list[int] = []
    owned_seen: set[int] = set()
    if owned_raw is not None:
        if not isinstance(owned_raw, list):
            raise ValueError("配置文件格式错误：owned_appids 应为数组")
        for item in owned_raw:
            if isinstance(item, int) and not isinstance(item, bool):
                aid = item
            elif isinstance(item, str) and item.strip().isdigit():
                aid = int(item.strip())
            else:
                raise ValueError(f"owned_appids 包含无效 appid: {item!r}")
            if aid not in owned_seen:
                owned_seen.add(aid)
                owned_appids.append(aid)

    return {
        "raw": raw,
        "whitelist_key": key,
        "whitelist": whitelist,
        "owned_appids": owned_appids,
        "steam_wishlist": steam_wishlist,
        "market_scan": market,
    }


# 兼容旧函数名
def load_watchlist(config_path: Path) -> tuple[dict[str, Any], list[dict[str, Any]]]:
    cfg = load_config(config_path)
    return cfg["raw"], cfg["whitelist"]


def save_json_atomic(path: Path, data: Any) -> None:
    """先写临时文件再替换，避免写到一半损坏文件。"""
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = path.with_suffix(path.suffix + ".tmp")
    tmp_path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    tmp_path.replace(path)


def load_state(state_path: Path) -> dict[str, Any]:
    if not state_path.exists():
        return {}
    raw = json.loads(read_text_flexible(state_path))
    return raw if isinstance(raw, dict) else {}


def _extract_date_from_entry(entry: dict[str, Any], fallback_date: str) -> str:
    """从旧版或新版状态条目中提取 YYYY-MM-DD 日期。"""
    for field in ("lowest_date", "checked_at"):
        val = entry.get(field)
        if isinstance(val, str) and len(val) >= 10 and re.fullmatch(r"\d{4}-\d{2}-\d{2}", val[:10]):
            return val[:10]
    return fallback_date


def get_prior_lowest(state: dict[str, Any], appid: int) -> tuple[int, str] | None:
    """
    查询某款游戏在 state.json 中的历史最低价与日期（兼容旧版 state.json）。
    同时检查 _price_history、顶层白名单/愿望单记录以及 _market_scan.deals。
    """
    key = str(appid)
    candidates: list[tuple[int, str]] = []
    today = today_shanghai_str()

    hist_map = state.get(HISTORY_STATE_KEY)
    if isinstance(hist_map, dict):
        h = hist_map.get(key)
        if isinstance(h, dict) and isinstance(h.get("lowest_fen"), int):
            candidates.append((int(h["lowest_fen"]), _extract_date_from_entry(h, today)))

    top = state.get(key)
    if isinstance(top, dict) and top.get("price_status") == "priced":
        fen = top.get("lowest_fen", top.get("final_fen"))
        if isinstance(fen, int):
            candidates.append((int(fen), _extract_date_from_entry(top, today)))

    ms = state.get(MARKET_STATE_KEY)
    if isinstance(ms, dict) and isinstance(ms.get("deals"), dict):
        d = ms["deals"].get(key)
        if isinstance(d, dict):
            fen = d.get("lowest_fen", d.get("final_fen"))
            if isinstance(fen, int):
                candidates.append((int(fen), _extract_date_from_entry(d, today)))

    if not candidates:
        return None
    return min(candidates, key=lambda x: x[0])


def update_price_history(
    state: dict[str, Any],
    appid: int,
    name: str,
    final_fen: int,
    today_date: str | None = None,
) -> tuple[str, int, str]:
    """
    更新游戏历史最低价记录，返回 (标记文本, 历史最低价_分, 历史最低日期):
      - 无历史记录：标记 "「首次记录」"，写入当前价作为基线（不假装史低）。
      - 现价严格低于历史最低价：标记 "「史低」"，更新最低价与日期。
      - 现价 >= 历史最低价：标记 ""，保留原最低价与日期。
    """
    today = today_date or today_shanghai_str()
    prior = get_prior_lowest(state, appid)
    if prior is None:
        tag = "「首次记录」"
        low_fen, low_date = final_fen, today
    elif final_fen < prior[0]:
        tag = "「史低」"
        low_fen, low_date = final_fen, today
    else:
        tag = ""
        low_fen, low_date = prior

    hist_map = state.get(HISTORY_STATE_KEY)
    if not isinstance(hist_map, dict):
        hist_map = {}
        state[HISTORY_STATE_KEY] = hist_map
    hist_map[str(appid)] = {
        "name": name,
        "lowest_fen": low_fen,
        "lowest_yuan": round(low_fen / 100, 2),
        "lowest_date": low_date,
    }
    return tag, low_fen, low_date


# ==============================================================================
# 五、第 1、2 层：白名单 / 公开愿望单的逐款检查（共用同一套状态规则）
# ==============================================================================

class CheckReport:
    """收集一次检查的输出与状态。"""

    def __init__(self) -> None:
        self.lines: list[str] = []       # 新打折 / 扫描结果等正常输出
        self.notes: list[str] = []       # [无价格] 等提示
        self.failures: list[str] = []    # [查价失败] 等错误

    def has_output(self) -> bool:
        return bool(self.lines or self.notes or self.failures)


def check_tracked_games(
    client: SteamClient,
    games: list[dict[str, Any]],
    state: dict[str, Any],
    first_run: bool,
    report: CheckReport,
    source_label: str = "",
    with_reviews: bool = True,
    owned_appids: set[int] | None = None,
) -> None:
    """
    对一组游戏（白名单或愿望单）逐款查价，并按以下规则更新 state：
      * 已拥有排除：若 appid 在 owned_appids 中，直接跳过不输出。
      * 基线：state.json 不存在（首次运行），或该游戏在 state 中没有有效价格记录
        （新加入的游戏）→ 只记录当前价格，不报新打折。
      * 新打折：上次折扣为 0 而本次 > 0，或本次现价 < 上次现价；跌破历史最低价时加「史低」标记。
      * 折扣截止提醒：折扣剩余不足 48 小时时单独输出一行提醒；有新打折输出但 appdetails 未提供截止时间时明说取不到。
      * 无价格 / 不可用：输出 [无价格] 说明原因，并记录状态，不崩溃。
      * 请求失败：输出 [查价失败]，保留该游戏上次状态，不覆盖。
    """
    for game in games:
        appid = game["appid"]
        if owned_appids and appid in owned_appids:
            continue
        name = game["name"]
        key = str(appid)
        checked_at = now_shanghai_str()
        tag = f"{source_label}" if source_label else ""

        try:
            info = client.fetch_app_details(appid)
        except Exception as exc:  # noqa: BLE001
            report.failures.append(f"[查价失败] {tag}{name} (appid={appid}): {exc} | 查询时间: {checked_at}")
            continue

        status = info["price_status"]
        if info.get("store_name") and name.startswith("appid "):
            name = info["store_name"]  # 愿望单条目没有名称时，使用商店返回的名称
        if status != "priced":
            report.notes.append(f"[无价格] {tag}{name} (appid={appid}): {info['reason']} | 查询时间: {checked_at}")
            state[key] = {"name": name, "price_status": status, "reason": info["reason"], "checked_at": checked_at}
            continue

        prev = state.get(key)
        is_baseline = first_run or not isinstance(prev, dict) or prev.get("price_status") != "priced"
        hist_tag, low_fen, low_date = update_price_history(state, appid, name, info["final_fen"])
        expiry_line, is_urgent_expiry = format_discount_expiry_notice(name, appid, info, prefix=tag)

        reported_discount = False
        if not is_baseline:
            prev_final = int(prev["final_fen"])
            prev_discount = int(prev["discount_percent"])
            new_discount = (prev_discount == 0 and info["discount_percent"] > 0) or (info["final_fen"] < prev_final)
            if new_discount:
                reviews = client.fetch_reviews(appid) if with_reviews else None
                report.lines.append(
                    format_game_line(name, appid, info, checked_at, prefix=tag, reviews=reviews, hist_tag=hist_tag)
                )
                reported_discount = True
                if expiry_line:
                    report.lines.append(expiry_line)

        # 即使价格较上次未变，只要折扣剩余不足 48 小时，仍单独输出一行截止提醒；
        # 若只是 appdetails 取不到时间且价格无变化，则不破坏无变化时的 NO_CHANGE 输出。
        if not reported_discount and is_urgent_expiry and expiry_line:
            report.lines.append(expiry_line)

        state[key] = {
            "name": name,
            "price_status": "priced",
            "initial_fen": info["initial_fen"],
            "final_fen": info["final_fen"],
            "final_yuan": round(info["final_fen"] / 100, 2),
            "discount_percent": info["discount_percent"],
            "lowest_fen": low_fen,
            "lowest_yuan": round(low_fen / 100, 2),
            "lowest_date": low_date,
            "checked_at": checked_at,
        }


# ==============================================================================
# 六、第 3 层：国区特惠大盘扫描 + 自定义过滤
# ==============================================================================

def genre_matches(wanted: list[str], genres: list[str]) -> bool:
    """
    游戏类型过滤：wanted 为空表示不限；否则游戏的任一类型命中 wanted 中任一项即通过。
    不区分大小写，支持中英文互认（如 "动作" ↔ "Action"），支持部分包含（如 "角色" 命中 "角色扮演"）。
    """
    if not wanted:
        return True
    have = [g.strip().lower() for g in genres]
    for w in wanted:
        w_norm = w.strip().lower()
        if not w_norm:
            continue
        candidates = {w_norm} | {a.lower() for a in GENRE_ALIASES.get(w_norm, set())}
        for c in candidates:
            if any(c == h or c in h for h in have):
                return True
    return False


def matched_preferred_genres(preferred: list[str], genres: list[str]) -> list[str]:
    """返回游戏类型中命中 preferred_genres 的具体类型列表（去重保序，支持中英文对照）。"""
    if not preferred or not genres:
        return []
    pref_candidates: set[str] = set()
    for p in preferred:
        p_norm = p.strip().lower()
        if not p_norm:
            continue
        pref_candidates.add(p_norm)
        pref_candidates.update(a.lower() for a in GENRE_ALIASES.get(p_norm, set()))
    hits: list[str] = []
    for g in genres:
        g_norm = g.strip().lower()
        if not g_norm:
            continue
        if any(c == g_norm or c in g_norm for c in pref_candidates):
            if g not in hits:
                hits.append(g)
    return hits


def rank_market_results(
    matched: list[dict[str, Any]],
    preferred_genres: list[str],
    genre_weight: float,
) -> list[dict[str, Any]]:
    """
    按偏好类型排序并标注命中类型：
      - preferred_genres 为空时：不改动原顺序，且不加偏好标注。
      - preferred_genres 非空时：先标注每款的 preferred_hits；
        当 genre_weight > 0 时，命中偏好类型的结果排在未命中之前，
        内部按 (命中类型数 * genre_weight + 折扣百分比) 降序排列，平手保持原顺序。
    """
    for item in matched:
        item["preferred_hits"] = matched_preferred_genres(
            preferred_genres, item["info"].get("genres") or []
        )
    if not preferred_genres or genre_weight <= 0:
        return matched
    indexed = list(enumerate(matched))
    indexed.sort(
        key=lambda pair: (
            -(1 if pair[1]["preferred_hits"] else 0),
            -(len(pair[1]["preferred_hits"]) * genre_weight + int(pair[1]["info"].get("discount_percent", 0))),
            pair[0],
        )
    )
    return [item for _, item in indexed]


def scan_market(
    client: SteamClient,
    flt: dict[str, Any],
    report: CheckReport,
    owned_appids: set[int] | None = None,
) -> tuple[list[dict[str, Any]], int]:
    """
    扫描国区特惠候选并按条件过滤，返回 (符合全部条件的游戏列表, 实际检查的候选数)。
    过滤顺序（尽量少发请求）：
      0) 若 appid 在 owned_appids（已拥有清单）中，直接跳过，不发请求；
      1) appdetails：拿到价格、折扣、类型 → 先判断折扣、现价区间、类型；
      2) 只有前面都通过、且设置了最低好评率时，才请求好评率。
    停止条件：符合条件的游戏达到 max_valid_results，或检查的候选达到 max_candidates，或候选列表耗尽。
    """
    matched: list[dict[str, Any]] = []
    seen: set[int] = set()
    checked = 0
    start = 0
    max_valid = flt["max_valid_results"]
    max_candidates = flt["max_candidates"]

    while len(matched) < max_valid and checked < max_candidates:
        try:
            page, total = client.fetch_specials_page(start)
        except Exception as exc:  # noqa: BLE001
            report.failures.append(f"[查价失败] 获取国区特惠列表失败（start={start}）: {exc} | 查询时间: {now_shanghai_str()}")
            break
        if not page:
            break  # 没有更多候选
        start += SEARCH_PAGE_SIZE

        for appid in page:
            if len(matched) >= max_valid or checked >= max_candidates:
                break
            if appid in seen or (owned_appids and appid in owned_appids):
                continue
            seen.add(appid)
            checked += 1
            checked_at = now_shanghai_str()
            try:
                info = client.fetch_app_details(appid)
            except Exception as exc:  # noqa: BLE001
                report.failures.append(f"[查价失败] 特惠候选 appid={appid}: {exc} | 查询时间: {checked_at}")
                continue
            if info["price_status"] != "priced":
                continue  # 无价格（免费/未发售等）不算有效数据

            price_yuan = info["final_fen"] / 100
            if info["discount_percent"] < flt["min_discount_percent"]:
                continue
            if flt["min_price_yuan"] is not None and price_yuan < float(flt["min_price_yuan"]):
                continue
            if flt["max_price_yuan"] is not None and price_yuan > float(flt["max_price_yuan"]):
                continue
            if not genre_matches(flt["genres"], info.get("genres") or []):
                continue

            reviews = None
            if flt["min_positive_rate"] > 0:
                reviews = client.fetch_reviews(appid)
                if reviews.get("rate") is None or reviews["rate"] < flt["min_positive_rate"]:
                    continue  # 无评测或好评率不足
            matched.append({"appid": appid, "info": info, "reviews": reviews, "checked_at": checked_at})

        if total and start >= total:
            break

    matched = rank_market_results(
        matched,
        flt.get("preferred_genres") or [],
        float(flt.get("genre_weight", MARKET_DEFAULTS["genre_weight"])),
    )
    return matched, checked


def describe_filters(flt: dict[str, Any], owned_count: int = 0) -> str:
    parts = [
        f"类型={'/'.join(flt['genres']) if flt['genres'] else '不限'}",
        f"最低好评率={flt['min_positive_rate']:g}%" if flt["min_positive_rate"] > 0 else "最低好评率=不限",
        f"现价>={flt['min_price_yuan']}元" if flt["min_price_yuan"] is not None else "最低现价=不限",
        f"现价<={flt['max_price_yuan']}元" if flt["max_price_yuan"] is not None else "最高现价=不限",
        f"最低折扣={flt['min_discount_percent']}%" if flt["min_discount_percent"] > 0 else "最低折扣=不限",
        f"有效数量上限={flt['max_valid_results']}",
        f"候选检查上限={flt['max_candidates']}",
    ]
    if flt.get("preferred_genres"):
        parts.append(f"偏好类型={'/'.join(flt['preferred_genres'])}(权重={flt.get('genre_weight', 20):g})")
    if owned_count > 0:
        parts.append(f"已排除拥有={owned_count}款")
    return "，".join(parts)


def apply_cli_overrides(flt: dict[str, Any], args: argparse.Namespace) -> dict[str, Any]:
    """命令行参数优先于配置文件。--genre 可重复或用逗号分隔多个类型。"""
    flt = dict(flt)
    if args.genre:
        genres: list[str] = []
        for g in args.genre:
            genres.extend(x.strip() for x in re.split(r"[,，]", g) if x.strip())
        flt["genres"] = genres
    if args.min_positive is not None:
        flt["min_positive_rate"] = float(args.min_positive)
    if args.min_price is not None:
        flt["min_price_yuan"] = args.min_price
    if args.max_price is not None:
        flt["max_price_yuan"] = args.max_price
    if args.min_discount is not None:
        flt["min_discount_percent"] = int(args.min_discount)
    if args.limit is not None:
        flt["max_valid_results"] = max(1, int(args.limit))
    if args.max_candidates is not None:
        flt["max_candidates"] = max(1, int(args.max_candidates))
    if getattr(args, "prefer_genre", None):
        prefs: list[str] = []
        for g in args.prefer_genre:
            prefs.extend(x.strip() for x in re.split(r"[,，]", g) if x.strip())
        flt["preferred_genres"] = prefs
    if getattr(args, "genre_weight", None) is not None:
        flt["genre_weight"] = max(0.0, float(args.genre_weight))
    return flt


# ==============================================================================
# 七、各命令实现
# ==============================================================================

def cmd_search(client: SteamClient, term: str) -> int:
    """--search：按游戏名搜索国区商店并列出 appid。"""
    try:
        items = client.search_games(term)
    except Exception as exc:  # noqa: BLE001
        print(f"[搜索失败] {exc}")
        return 1
    if not items:
        print(f"未找到与「{term}」相关的 Steam 国区游戏。")
        return 0
    for idx, item in enumerate(items[:10], start=1):
        print(f"{idx}. appid={item['appid']} | {item['name']} | {item['price']}")
    return 0


def cmd_add(client: SteamClient, config_path: Path, term: str, pick: int, display_name: str | None) -> int:
    """--add：搜索并把第 pick 个结果加入白名单（写入原配置所用的键名 whitelist 或 games）。"""
    try:
        items = client.search_games(term)
    except Exception as exc:  # noqa: BLE001
        print(f"[搜索失败] {exc}")
        return 1
    if not items:
        print(f"未找到与「{term}」相关的 Steam 国区游戏，未修改配置。")
        return 1
    if pick < 1 or pick > len(items):
        print(f"--pick={pick} 超出范围（本次共返回 {len(items)} 条结果）。")
        return 1

    chosen = items[pick - 1]
    cfg = load_config(config_path)
    if any(g["appid"] == chosen["appid"] for g in cfg["whitelist"]):
        print(f"appid={chosen['appid']}（{chosen['name']}）已在白名单中。")
        return 0

    new_entry = {"appid": chosen["appid"], "name": display_name or chosen["name"]}
    cfg["raw"][cfg["whitelist_key"]].append(new_entry)
    save_json_atomic(config_path, cfg["raw"])
    print(f"已添加到白名单 {config_path}: appid={new_entry['appid']} | {new_entry['name']}")
    return 0


def cmd_import_owned(client: SteamClient, config_path: Path, import_path: Path) -> int:
    """
    --import-owned：从文本文件批量导入已拥有游戏到 owned_appids。
    文件格式：每行一个 appid（纯数字）或游戏名（走 storesearch 取第 1 个结果）；
    自动忽略空行和以 # 开头的注释行，去重后写回 watchlist.json。
    """
    if not import_path.exists():
        print(f"[导入失败] 找不到文件: {import_path}")
        return 1
    try:
        raw_lines = read_text_flexible(import_path).splitlines()
    except Exception as exc:  # noqa: BLE001
        print(f"[导入失败] 读取文件失败: {exc}")
        return 1
    try:
        cfg = load_config(config_path)
    except Exception as exc:  # noqa: BLE001
        print(f"[配置读取失败] {exc}")
        return 1

    owned_list = list(cfg["owned_appids"])
    owned_set = set(owned_list)
    imported: list[str] = []
    skipped: list[str] = []
    unresolved: list[str] = []

    for line_no, raw_line in enumerate(raw_lines, start=1):
        entry = raw_line.strip()
        if not entry or entry.startswith("#"):
            continue
        if entry.isdigit():
            appid = int(entry)
            label = f"appid={appid}"
        else:
            try:
                items = client.search_games(entry)
            except Exception as exc:  # noqa: BLE001
                unresolved.append(f"第 {line_no} 行「{entry}」: 搜索失败（{exc}）")
                continue
            if not items:
                unresolved.append(f"第 {line_no} 行「{entry}」: 未找到匹配的国区商店游戏")
                continue
            appid = items[0]["appid"]
            label = f"appid={appid} ({items[0]['name']} <- 「{entry}」)"

        if appid in owned_set:
            skipped.append(label)
        else:
            owned_set.add(appid)
            owned_list.append(appid)
            imported.append(label)

    cfg["raw"]["owned_appids"] = owned_list
    save_json_atomic(config_path, cfg["raw"])

    print(f"=== 批量导入已拥有游戏完成（{config_path}）===")
    print(f"新增导入: {len(imported)} 条 | 已存在跳过: {len(skipped)} 条 | 未能解析: {len(unresolved)} 条 | 当前总数: {len(owned_list)}")
    for item in imported:
        print(f"  + {item}")
    for item in skipped:
        print(f"  = {item}（已在清单中）")
    for item in unresolved:
        print(f"  ! {item}")
    return 0


def cmd_check_one(client: SteamClient, target: str) -> int:
    """
    --check：临时查询任意游戏（数字视为 appid，否则按名称搜索取第 1 个结果）。
    只读，不修改 watchlist.json / state.json。
    """
    target = target.strip()
    if target.isdigit():
        appid = int(target)
        display = None
    else:
        try:
            items = client.search_games(target)
        except Exception as exc:  # noqa: BLE001
            print(f"[搜索失败] {exc}")
            return 1
        if not items:
            print(f"未找到与「{target}」相关的 Steam 国区游戏。")
            return 1
        appid, display = items[0]["appid"], items[0]["name"]

    checked_at = now_shanghai_str()
    try:
        info = client.fetch_app_details(appid)
    except Exception as exc:  # noqa: BLE001
        print(f"[查价失败] appid={appid}: {exc} | 查询时间: {checked_at}")
        return 1

    name = info.get("store_name") or display or f"appid {appid}"
    reviews = client.fetch_reviews(appid)
    if info["price_status"] != "priced":
        print(
            f"[无价格] {name} (appid={appid}): {info['reason']} | 类型: {format_genres(info.get('genres'))}"
            f" | {format_reviews(reviews)} | 查询时间: {checked_at}"
        )
        return 0
    print(format_game_line(name, appid, info, checked_at, reviews=reviews))
    expiry_line, _ = format_discount_expiry_notice(name, appid, info)
    if expiry_line:
        print(expiry_line)
    return 0


def cmd_scan_only(client: SteamClient, config_path: Path, state_path: Path, args: argparse.Namespace) -> int:
    """--scan：只做大盘扫描，始终列出当前符合条件的游戏；仅更新 _price_history 用于史低判定，不改动基线。"""
    try:
        cfg = load_config(config_path)
    except Exception as exc:  # noqa: BLE001
        print(f"[配置读取失败] {exc}")
        return 1
    try:
        state = load_state(state_path)
    except Exception as exc:  # noqa: BLE001
        print(f"[状态文件读取失败] {exc}")
        return 1

    owned_set = set(cfg["owned_appids"])
    flt = apply_cli_overrides(cfg["market_scan"], args)
    report = CheckReport()
    matched, checked = scan_market(client, flt, report, owned_appids=owned_set)
    print(f"=== Steam 国区特惠扫描 === 过滤条件：{describe_filters(flt, owned_count=len(owned_set))}")
    for i, m in enumerate(matched, start=1):
        info = m["info"]
        store_name = info.get("store_name") or str(m["appid"])
        reviews = m["reviews"] if m["reviews"] is not None else client.fetch_reviews(m["appid"])
        hist_tag, _, _ = update_price_history(state, m["appid"], store_name, info["final_fen"])
        print(
            f"{i}. "
            + format_game_line(
                store_name,
                m["appid"],
                info,
                m["checked_at"],
                reviews=reviews,
                hist_tag=hist_tag,
                preferred_hits=m.get("preferred_hits"),
            )
        )
    if matched:
        save_json_atomic(state_path, state)
    print(f"共检查 {checked} 个候选，{len(matched)} 款符合全部条件。")
    for line in report.failures:
        print(line)
    return 1 if report.failures else 0


def cmd_run(client: SteamClient, config_path: Path, state_path: Path, args: argparse.Namespace) -> int:
    """
    常规检查：第 1 层白名单 → 第 2 层公开愿望单 → 第 3 层大盘扫描。
    没有任何新打折、提示和失败时输出单行 NO_CHANGE。
    """
    try:
        cfg = load_config(config_path)
    except Exception as exc:  # noqa: BLE001
        print(f"[配置读取失败] {exc}")
        return 1

    first_run = not state_path.exists()
    try:
        state = load_state(state_path)
    except Exception as exc:  # noqa: BLE001
        print(f"[状态文件读取失败] {exc}")
        return 1

    report = CheckReport()
    owned_set = set(cfg["owned_appids"])

    # ---- 第 1 层：白名单（我的愿望单），永远最先 ----
    whitelist = cfg["whitelist"]
    check_tracked_games(client, whitelist, state, first_run, report, owned_appids=owned_set)
    tracked_ids = {g["appid"] for g in whitelist}

    # ---- 第 2 层：公开 Steam 愿望单（可选）----
    wl = cfg["steam_wishlist"]
    if wl["enabled"]:
        if not re.fullmatch(r"\d{17}", wl["steamid"]):
            report.failures.append(
                f"[查价失败] 公开愿望单: steam_wishlist.steamid 需为 17 位 64 位 SteamID（当前为「{wl['steamid']}」）"
            )
        else:
            try:
                wish_ids = client.fetch_public_wishlist(wl["steamid"])
                if not wish_ids:
                    report.notes.append("[愿望单] 未返回任何条目（愿望单为空、未公开或 SteamID 无效）")
                # 安全上限：公开愿望单可能非常大（实测有 4 万条的），每款至少 1 次请求且间隔 >= 1 秒，
                # 因此默认最多检查前 max_items 款（按愿望单顺序），超出部分跳过并提示
                max_items = wl["max_items"]
                wish_games = []
                for appid in wish_ids:
                    if appid in tracked_ids:
                        continue  # 与白名单重复：白名单优先，跳过
                    tracked_ids.add(appid)
                    # 愿望单只返回 appid，名称先用 state 里记录的，检查时再用商店返回的名称替换
                    prev = state.get(str(appid))
                    name = prev.get("name") if isinstance(prev, dict) and prev.get("name") else f"appid {appid}"
                    wish_games.append({"appid": appid, "name": name})
                if max_items > 0 and len(wish_games) > max_items:
                    report.notes.append(
                        f"[愿望单] 公开愿望单共 {len(wish_ids)} 款（去重后 {len(wish_games)} 款），"
                        f"受 steam_wishlist.max_items={max_items} 限制，本次只检查前 {max_items} 款"
                    )
                    wish_games = wish_games[:max_items]
                check_tracked_games(
                    client, wish_games, state, first_run, report,
                    source_label="[愿望单] ", owned_appids=owned_set,
                )
            except Exception as exc:  # noqa: BLE001
                report.failures.append(f"[查价失败] 读取公开愿望单失败: {exc} | 查询时间: {now_shanghai_str()}")

    # ---- 第 3 层：国区特惠大盘扫描 ----
    flt = apply_cli_overrides(cfg["market_scan"], args)
    if flt["enabled"]:
        matched, _ = scan_market(client, flt, report, owned_appids=owned_set)
        prev_market = state.get(MARKET_STATE_KEY)
        market_baseline = first_run or not isinstance(prev_market, dict)
        prev_deals = prev_market.get("deals", {}) if isinstance(prev_market, dict) else {}
        new_deals: dict[str, Any] = dict(prev_deals) if isinstance(prev_deals, dict) else {}

        market_lines: list[str] = []
        for m in matched:
            appid, info = m["appid"], m["info"]
            if appid in owned_set:
                continue
            key = str(appid)
            store_name = info.get("store_name") or key
            hist_tag, low_fen, low_date = update_price_history(state, appid, store_name, info["final_fen"])
            reviews = m["reviews"] if m["reviews"] is not None else client.fetch_reviews(appid)
            line = format_game_line(
                store_name, appid, info, m["checked_at"],
                prefix="[特惠] ", reviews=reviews,
                hist_tag=hist_tag, preferred_hits=m.get("preferred_hits"),
            )
            if not flt["only_new_discounts"]:
                market_lines.append(line)  # 每次都列出当前符合条件的特惠
            elif not market_baseline:
                prev = prev_deals.get(key) if isinstance(prev_deals, dict) else None
                if not isinstance(prev, dict):
                    market_lines.append(line + " | 新进入符合条件的特惠")
                elif (int(prev.get("discount_percent", 0)) == 0 and info["discount_percent"] > 0) or (
                    info["final_fen"] < int(prev["final_fen"])
                ):
                    market_lines.append(line + " | 价格更低")
            new_deals[key] = {
                "name": store_name,
                "final_fen": info["final_fen"],
                "discount_percent": info["discount_percent"],
                "lowest_fen": low_fen,
                "lowest_yuan": round(low_fen / 100, 2),
                "lowest_date": low_date,
                "checked_at": m["checked_at"],
            }
        if market_lines:
            report.lines.append(f"=== Steam 国区特惠（{describe_filters(flt, owned_count=len(owned_set))}）===")
            report.lines.extend(market_lines)
        state[MARKET_STATE_KEY] = {"deals": new_deals, "checked_at": now_shanghai_str()}

    # 只要成功读取到状态就保存（首次运行也建立基线）
    save_json_atomic(state_path, state)

    for line in report.lines:
        print(line)
    for line in report.notes:
        print(line)
    for line in report.failures:
        print(line)
    if report.failures:
        return 1
    if not report.lines and not report.notes:
        print("NO_CHANGE")
    return 0


# ==============================================================================
# 八、命令行参数
# ==============================================================================

def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Steam 国区盯价工具（纯 Python 标准库）：白名单优先 → 公开愿望单 → 国区特惠大盘扫描",
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("--config", type=Path, default=DEFAULT_CONFIG_PATH,
                        help=f"配置 JSON 路径（默认：{DEFAULT_CONFIG_PATH.name}）")
    parser.add_argument("--state", type=Path, default=DEFAULT_STATE_PATH,
                        help=f"状态文件 JSON 路径（默认：{DEFAULT_STATE_PATH.name}）")
    # 查询 / 维护
    parser.add_argument("--search", type=str, metavar="关键词", help="按游戏名搜索 Steam 国区商店并列出 appid")
    parser.add_argument("--add", type=str, metavar="关键词", help="按游戏名搜索并添加到白名单")
    parser.add_argument("--pick", type=int, default=1, help="配合 --add 使用，选择第几个搜索结果（默认 1）")
    parser.add_argument("--display-name", type=str, default=None, help="配合 --add 使用，自定义写入白名单的显示名")
    parser.add_argument("--import-owned", type=Path, metavar="文件",
                        help="从文本文件批量导入已拥有游戏到 owned_appids（每行一个 appid 或游戏名，忽略空行和 # 注释）")
    parser.add_argument("--check", type=str, metavar="游戏名或appid",
                        help="临时查询任意游戏的实时国区价格、类型与好评率（不修改配置和状态）")
    # 大盘扫描
    parser.add_argument("--scan", action="store_true", help="只做国区特惠大盘扫描，始终列出当前符合条件的游戏")
    parser.add_argument("--genre", action="append", metavar="类型",
                        help="游戏类型过滤，可重复或用逗号分隔，如 --genre 动作 --genre 角色扮演")
    parser.add_argument("--prefer-genre", action="append", metavar="类型",
                        help="偏好游戏类型（排序加权并标注，不淘汰未命中游戏），可重复或用逗号分隔")
    parser.add_argument("--genre-weight", type=float, metavar="权重",
                        help="偏好类型排序权重（默认 20，对应 market_scan.genre_weight）")
    parser.add_argument("--min-positive", type=float, metavar="百分比", help="最低好评率（0-100）")
    parser.add_argument("--min-price", type=float, metavar="元", help="最低现价（元）")
    parser.add_argument("--max-price", type=float, metavar="元", help="最高现价（元）")
    parser.add_argument("--min-discount", type=int, metavar="百分比", help="最低折扣（0-100）")
    parser.add_argument("--limit", type=int, metavar="N", help="读取有效数据的数量上限（对应 max_valid_results）")
    parser.add_argument("--max-candidates", type=int, metavar="N", help="最多检查多少个候选游戏（对应 max_candidates）")
    parser.add_argument("--insecure", action="store_true",
                        help="关闭 TLS 证书校验（默认校验，代理证书链异常时自动降级；也可设环境变量 STEAM_WATCHER_INSECURE=1）")
    return parser


def main(argv: list[str] | None = None) -> int:
    configure_stdio()
    args = build_parser().parse_args(argv)
    client = SteamClient(insecure=args.insecure)

    if args.search:
        return cmd_search(client, args.search)
    if args.add:
        return cmd_add(client, args.config, args.add, args.pick, args.display_name)
    if args.import_owned:
        return cmd_import_owned(client, args.config, args.import_owned)
    if args.check:
        return cmd_check_one(client, args.check)
    if args.scan:
        return cmd_scan_only(client, args.config, args.state, args)
    return cmd_run(client, args.config, args.state, args)


if __name__ == "__main__":
    sys.exit(main())
