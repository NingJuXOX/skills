#!/usr/bin/env python3
"""bilibili-video 跨平台公共模块：路径探测、字体定位、TLS 自动降级、链接解析（BV/av/b23/多P）与无登录字幕。"""
import concurrent.futures
import glob
import http.cookiejar
import json
import math
import os
import re
import shutil
import ssl
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from typing import Any, Dict, List, Optional, Tuple

HERE = os.path.dirname(os.path.abspath(__file__))
SKILL_DIR = os.path.abspath(os.path.join(HERE, ".."))
DEFAULT_ROOT = os.path.join(os.path.expanduser("~"), "workspace", "bilibili-video", "work")

DEFAULT_HEADERS = {
    "User-Agent": (
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) "
        "AppleWebKit/537.36 (KHTML, like Gecko) "
        "Chrome/131.0.0.0 Safari/537.36"
    ),
    "Referer": "https://www.bilibili.com/",
}

_SSL_ERR_MARKERS = (
    "CERTIFICATE_VERIFY_FAILED",
    "SSL:",
    "SSLError",
    "certificate verify failed",
    "unable to get local issuer certificate",
)


def configure_stdio() -> None:
    """在 Windows 下避免 stdout/stderr 默认 GBK 导致中文或 emoji 输出报错。"""
    for stream in (sys.stdout, sys.stderr):
        reconf = getattr(stream, "reconfigure", None)
        if callable(reconf):
            try:
                reconf(encoding="utf-8", errors="replace")
            except Exception:
                pass


def is_windows() -> bool:
    return os.name == "nt"


def find_ytdlp() -> str:
    """跨平台定位 yt-dlp：优先技能目录 .venv，其次系统 PATH。"""
    candidates = [
        os.path.join(SKILL_DIR, ".venv", "Scripts", "yt-dlp.exe"),
        os.path.join(SKILL_DIR, ".venv", "Scripts", "yt-dlp"),
        os.path.join(SKILL_DIR, ".venv", "bin", "yt-dlp"),
    ]
    for path in candidates:
        if os.path.isfile(path):
            return path
    found = shutil.which("yt-dlp")
    if found:
        return found
    return candidates[0] if is_windows() else candidates[2]


def escape_ffmpeg_filter_path(path: str) -> str:
    """转义 ffmpeg filter（如 drawtext=fontfile=...）中的路径特殊字符。"""
    # ffmpeg filter 语法使用正斜杠更安全，且 Windows 盘符冒号和反斜杠/单引号需转义
    p = path.replace("\\", "/")
    p = p.replace(":", "\\:")
    p = p.replace("'", "\\'")
    return p


def find_font_filter_arg() -> str:
    """跨平台定位可用粗体字体，返回可直接拼入 drawtext 的 `fontfile=...:` 片段；找不到则返回空串。"""
    if is_windows():
        win_dir = os.environ.get("WINDIR", r"C:\Windows")
        fonts_dir = os.path.join(win_dir, "Fonts")
        candidates = [
            os.path.join(fonts_dir, "arialbd.ttf"),
            os.path.join(fonts_dir, "msyhbd.ttc"),
            os.path.join(fonts_dir, "arial.ttf"),
            os.path.join(fonts_dir, "segoeui.ttf"),
        ]
    elif sys.platform == "darwin":
        candidates = [
            "/Library/Fonts/Arial Bold.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
        ]
    else:
        candidates = [
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
        ]
    for path in candidates:
        if os.path.isfile(path):
            return f"fontfile='{escape_ffmpeg_filter_path(path)}':"
    return ""


def _is_ssl_error_text(text: str) -> bool:
    low = (text or "").lower()
    return any(m.lower() in low for m in _SSL_ERR_MARKERS)


def run_ytdlp(*args: str, insecure: bool = False) -> subprocess.CompletedProcess:
    """运行 yt-dlp：强制 UTF-8 解码；默认校验证书，遇 SSL 证书链错误自动降级重试。"""
    exe = find_ytdlp()
    base = [exe, "--no-playlist"]
    if insecure:
        base.append("--no-check-certificates")
    r = subprocess.run(
        [*base, *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if r.returncode != 0 and not insecure and _is_ssl_error_text(r.stderr):
        r = subprocess.run(
            [exe, "--no-playlist", "--no-check-certificates", *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
    return r


class BiliHttpClient:
    """带匿名 Cookie 与 TLS 自动降级的轻量 HTTP 客户端。"""

    def __init__(self, insecure: bool = False):
        self.cj = http.cookiejar.CookieJar()
        self.insecure = insecure
        self._warmed = False
        self._opener = self._make_opener(insecure)

    def _make_opener(self, insecure: bool) -> urllib.request.OpenerDirector:
        ctx = ssl._create_unverified_context() if insecure else ssl.create_default_context()
        return urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(self.cj),
            urllib.request.HTTPSHandler(context=ctx),
        )

    def _switch_insecure(self) -> None:
        if not self.insecure:
            self.insecure = True
            self._opener = self._make_opener(True)

    def open_url(self, url: str, timeout: int = 20) -> Tuple[str, bytes]:
        """请求 URL，返回 (最终重定向后的 URL, 响应字节)。遇 SSL 错误自动降级重试。"""
        os.environ["NO_PROXY"] = os.environ["no_proxy"] = "localhost,127.0.0.1"
        req = urllib.request.Request(url, headers=DEFAULT_HEADERS)
        try:
            with self._opener.open(req, timeout=timeout) as resp:
                return resp.geturl(), resp.read()
        except urllib.error.URLError as e:
            reason = getattr(e, "reason", None)
            if not self.insecure and (
                isinstance(reason, ssl.SSLError) or _is_ssl_error_text(str(e))
            ):
                self._switch_insecure()
                with self._opener.open(req, timeout=timeout) as resp:
                    return resp.geturl(), resp.read()
            raise
        except ssl.SSLError:
            if not self.insecure:
                self._switch_insecure()
                with self._opener.open(req, timeout=timeout) as resp:
                    return resp.geturl(), resp.read()
            raise

    def get(self, url: str, timeout: int = 20) -> bytes:
        _, body = self.open_url(url, timeout=timeout)
        return body

    def warm_buvid(self) -> None:
        """先访问首页拿匿名 buvid3 Cookie，防止 API 412 风控。"""
        if not self._warmed:
            self.get("https://www.bilibili.com/", timeout=20)
            self._warmed = True


def _extract_url_from_text(raw: str) -> Optional[str]:
    m = re.search(r"https?://[^\s<>\"'\]）】]+", raw)
    if m:
        return m.group(0).rstrip(".,;:!?，。；：！？")
    m = re.search(r"(?:^|\s)(b23\.tv/[0-9A-Za-z]+)", raw)
    if m:
        return "https://" + m.group(1)
    return None


def _extract_page_from_url(url: str) -> Optional[int]:
    try:
        qs = urllib.parse.parse_qs(urllib.parse.urlparse(url).query)
        vals = qs.get("p") or qs.get("P")
        if vals and vals[0].isdigit():
            p = int(vals[0])
            if p >= 1:
                return p
    except Exception:
        pass
    return None


def _check_not_bangumi(text: str) -> None:
    if re.search(r"bilibili\.com/bangumi/play/(?:ep|ss)\d+", text, re.IGNORECASE) or re.fullmatch(
        r"(?:ep|ss|md)\d+", text.strip(), re.IGNORECASE
    ):
        raise ValueError("不支持番剧/影视链接（ep/ss/md），仅支持普通 UP 主投稿视频（BV/av/b23.tv）")


def fetch_view_data(
    *,
    bvid: Optional[str] = None,
    aid: Optional[int] = None,
    client: Optional[BiliHttpClient] = None,
) -> Dict[str, Any]:
    """调用 x/web-interface/view 获取视频元数据与分 P 列表。"""
    c = client or BiliHttpClient()
    c.warm_buvid()
    if bvid:
        api = f"https://api.bilibili.com/x/web-interface/view?bvid={urllib.parse.quote(bvid)}"
    elif aid is not None:
        api = f"https://api.bilibili.com/x/web-interface/view?aid={aid}"
    else:
        raise ValueError("必须提供 bvid 或 aid")
    payload = json.loads(c.get(api, timeout=20).decode("utf-8", errors="replace"))
    if payload.get("code") != 0 or not payload.get("data"):
        raise RuntimeError(
            f"view 接口失败: code={payload.get('code')} message={payload.get('message')}"
        )
    return payload["data"]


def select_page_info(view_data: Dict[str, Any], page: int) -> Dict[str, Any]:
    """从 view 接口返回数据中解析第 page 分 P 的 cid、标题、时长与总分 P 数。"""
    pages: List[Dict[str, Any]] = view_data.get("pages") or []
    total_pages = len(pages) if pages else 1
    if page < 1:
        raise ValueError(f"分 P 序号必须 >= 1，收到: {page}")
    if pages:
        if page > len(pages):
            raise ValueError(f"请求的分 P={page} 超出总分 P 数（共 {len(pages)} P）")
        pinfo = pages[page - 1]
        return {
            "aid": view_data.get("aid"),
            "cid": pinfo.get("cid") or view_data.get("cid"),
            "page": page,
            "total_pages": total_pages,
            "part_title": pinfo.get("part") or "",
            "duration": pinfo.get("duration") or view_data.get("duration"),
        }
    return {
        "aid": view_data.get("aid"),
        "cid": view_data.get("cid"),
        "page": 1,
        "total_pages": 1,
        "part_title": "",
        "duration": view_data.get("duration"),
    }


def resolve_target(
    raw: str,
    page_override: Optional[int] = None,
    client: Optional[BiliHttpClient] = None,
) -> Dict[str, Any]:
    """解析用户输入（BV 号 / av 号 / 完整链接 / b23.tv 短链 / App 分享文案 / ?p=N）。

    返回 dict:
      bv, url, page, resolved_from, view_data (可能为 None)
    """
    text = raw.strip()
    _check_not_bangumi(text)

    extracted_url = _extract_url_from_text(text)
    resolved_url = extracted_url or text
    resolved_from = None

    # 跟踪 b23.tv 短链重定向
    if extracted_url and re.search(r"https?://(?:www\.)?b23\.tv/", extracted_url, re.IGNORECASE):
        c = client or BiliHttpClient()
        final_url, _ = c.open_url(extracted_url, timeout=20)
        _check_not_bangumi(final_url)
        resolved_from = extracted_url
        resolved_url = final_url

    url_page = _extract_page_from_url(resolved_url) if "://" in resolved_url else None
    page = page_override if page_override is not None else (url_page or 1)
    if page < 1:
        raise ValueError(f"分 P 序号必须 >= 1，收到: {page}")

    view_data = None
    m_bv = re.search(r"(BV[0-9A-Za-z]{10})", resolved_url)
    if m_bv:
        bv = m_bv.group(1)
    else:
        m_av = re.search(r"(?:^|[/\s?&=])av(\d+)(?:\b|$)", resolved_url, re.IGNORECASE)
        if not m_av:
            raise ValueError(f"识别不到 BV 号、av 号或有效 b23.tv 链接: {raw}")
        aid = int(m_av.group(1))
        view_data = fetch_view_data(aid=aid, client=client)
        bv = view_data.get("bvid")
        if not bv:
            raise RuntimeError(f"av{aid} 未返回对应 bvid")
        resolved_from = resolved_from or f"av{aid}"

    canonical_url = f"https://www.bilibili.com/video/{bv}"
    if page > 1:
        canonical_url += f"?p={page}"

    return {
        "bv": bv,
        "url": canonical_url,
        "page": page,
        "resolved_from": resolved_from,
        "view_data": view_data,
    }


def _srt_time(sec: float) -> str:
    ms = int(round(sec * 1000))
    h, ms = divmod(ms, 3600000)
    m, ms = divmod(ms, 60000)
    s, ms = divmod(ms, 1000)
    return f"{h:02d}:{m:02d}:{s:02d},{ms:03d}"


def fetch_subtitle_via_dm_view(
    bv: str,
    outdir: str,
    *,
    page: int = 1,
    view_data: Optional[Dict[str, Any]] = None,
    client: Optional[BiliHttpClient] = None,
) -> Dict[str, Any]:
    """无登录通过 x/v2/dm/view 拉取指定分 P 的 CC/AI 字幕并写入 .srt 和 .txt。"""
    c = client or BiliHttpClient()
    c.warm_buvid()
    vdata = view_data or fetch_view_data(bvid=bv, client=c)
    pinfo = select_page_info(vdata, page)
    aid, cid = pinfo.get("aid"), pinfo.get("cid")
    if not (aid and cid):
        raise RuntimeError(f"view 接口未返回有效 aid/cid (bv={bv}, p={page})")

    dm = json.loads(
        c.get(
            f"https://api.bilibili.com/x/v2/dm/view?type=1&oid={cid}&pid={aid}",
            timeout=20,
        ).decode("utf-8", errors="replace")
    )
    tracks = (((dm.get("data") or {}).get("subtitle") or {}).get("subtitles") or [])
    track_summary = [{"lan": t.get("lan"), "lan_doc": t.get("lan_doc")} for t in tracks]
    if not tracks:
        return {
            "available": False,
            "tracks": track_summary,
            "files": [],
            "reason": (
                "dm/view 无字幕轨道（视频本身无 CC/AI 字幕，或字幕未生成；"
                "兜底用弹幕/音频转写/画面文字）"
            ),
            "page_info": pinfo,
            "view_data": vdata,
        }

    def rank(t: Dict[str, Any]) -> int:
        lan = (t.get("lan") or "").lower()
        for i, pref in enumerate(("ai-zh", "zh-hans", "zh-cn", "zh", "ai-en", "en")):
            if lan == pref or lan.startswith(pref):
                return i
        return 99

    track = sorted(tracks, key=rank)[0]
    sub_url = track.get("subtitle_url") or ""
    if sub_url.startswith("//"):
        sub_url = "https:" + sub_url
    elif sub_url.startswith("http://"):
        sub_url = "https://" + sub_url[7:]

    body = None
    last_err = None
    for _ in range(3):
        try:
            body = json.loads(c.get(sub_url, timeout=15).decode("utf-8", errors="replace")).get("body") or []
            break
        except Exception as e:
            last_err = e
            time.sleep(2)
    if body is None:
        raise RuntimeError(f"字幕 JSON 下载失败（重试 3 次）: {last_err}")

    lan = track.get("lan") or "unknown"
    srt_name = f"subtitle.{lan}.srt"
    txt_name = f"subtitle.{lan}.txt"
    os.makedirs(outdir, exist_ok=True)
    with open(os.path.join(outdir, srt_name), "w", encoding="utf-8") as f:
        for i, line in enumerate(body, 1):
            f.write(
                f"{i}\n{_srt_time(float(line.get('from', 0)))} --> "
                f"{_srt_time(float(line.get('to', 0)))}\n"
                f"{line.get('content', '')}\n\n"
            )
    with open(os.path.join(outdir, txt_name), "w", encoding="utf-8") as f:
        for line in body:
            f.write(
                f"[{float(line.get('from', 0)):7.1f}] "
                f"{line.get('content', '')}\n"
            )

    entries = [
        {
            "from": float(line.get("from", 0)),
            "to": float(line.get("to", 0)),
            "content": str(line.get("content", "")).strip(),
        }
        for line in body
    ]

    return {
        "available": True,
        "tracks": track_summary,
        "files": [srt_name, txt_name],
        "lan": lan,
        "lan_doc": track.get("lan_doc"),
        "lines": len(body),
        "method": "x/v2/dm/view 无登录",
        "entries": entries,
        "page_info": pinfo,
        "view_data": vdata,
    }


# ---------------------------------------------------------------------------
# 智能混合抽帧引擎（均匀保底 + 视觉场景切变 + 弹幕高能峰值 + 区间精抽）
# ---------------------------------------------------------------------------

def parse_timestamp(s: str) -> float:
    """解析秒数或 MM:SS / HH:MM:SS 为秒（float）。"""
    text = str(s).strip()
    if re.fullmatch(r"\d+(?:\.\d+)?", text):
        return float(text)
    parts = text.split(":")
    if len(parts) == 2:
        return int(parts[0]) * 60 + float(parts[1])
    if len(parts) == 3:
        return int(parts[0]) * 3600 + int(parts[1]) * 60 + float(parts[2])
    raise ValueError(f"无法解析时间戳: {s}（支持秒数、MM:SS 或 HH:MM:SS）")


def format_hms(sec: float) -> str:
    sec = max(0.0, float(sec))
    total = int(round(sec))
    h, rem = divmod(total, 3600)
    m, s = divmod(rem, 60)
    return f"{h:02d}:{m:02d}:{s:02d}"


def probe_duration(video_path: str) -> float:
    out = subprocess.check_output(
        [
            "ffprobe",
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
            video_path,
        ],
        text=True,
        encoding="utf-8",
        errors="replace",
    ).strip()
    return float(out)


def default_frame_budget(span: float) -> int:
    """按片段时长给出默认抽帧预算（总帧封顶 80，拼图 ≤4 张）。"""
    if span <= 60:
        return max(6, int(round(span / 3.0)))
    if span <= 180:
        return 32
    if span <= 600:
        return 48
    if span <= 1200:
        return 60
    return 80


def pick_uniform_interval(span: float, max_frames: int = 80) -> float:
    if span <= 180:
        interval = 5.0
    elif span <= 600:
        interval = 10.0
    elif span <= 1200:
        interval = 15.0
    else:
        interval = 30.0
    while max_frames > 0 and span / interval > max_frames:
        interval *= 1.5
    return round(interval, 2)


def detect_scene_changes(
    video_path: str,
    threshold: float = 0.22,
    start: float = 0.0,
    end: Optional[float] = None,
) -> List[Tuple[float, float]]:
    """快速扫描视频画面场景切变，返回 [(原视频绝对秒数, scene_score), ...]。"""
    cmd = ["ffmpeg", "-v", "info"]
    if start > 0:
        cmd += ["-ss", f"{start:.3f}"]
    cmd += ["-i", video_path]
    if end is not None and end > start:
        cmd += ["-t", f"{end - start:.3f}"]
    cmd += [
        "-an",
        "-vf",
        f"scale=320:-2,select='gt(scene,{threshold})',metadata=print:key=lavfi.scene_score",
        "-f",
        "null",
        "-",
    ]
    r = subprocess.run(
        cmd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    events: List[Tuple[float, float]] = []
    pending_t: Optional[float] = None
    re_pts = re.compile(r"pts_time:([0-9]+(?:\.[0-9]+)?)")
    re_score = re.compile(r"lavfi\.scene_score=([0-9]+(?:\.[0-9]+)?)")
    for line in r.stderr.splitlines():
        m_pts = re_pts.search(line)
        if m_pts:
            pending_t = float(m_pts.group(1)) + start
            continue
        m_sc = re_score.search(line)
        if m_sc and pending_t is not None:
            events.append((pending_t, float(m_sc.group(1))))
            pending_t = None
    return events


def detect_danmaku_peaks(
    danmaku_times: Optional[List[float]],
    start: float,
    end: float,
    max_peaks: int = 10,
) -> List[Tuple[float, float]]:
    """从弹幕时间轴识别高能爆发峰值，返回按热度降序排列的 [(秒数, 桶内条数), ...]。"""
    if not danmaku_times:
        return []
    in_range = [t for t in danmaku_times if start <= t <= end]
    if len(in_range) < 20:
        return []
    span = max(1.0, end - start)
    bucket_s = 5.0 if span <= 600 else 10.0
    n_buckets = max(1, int(math.ceil(span / bucket_s)))
    counts = [0] * n_buckets
    for t in in_range:
        idx = min(n_buckets - 1, max(0, int((t - start) / bucket_s)))
        counts[idx] += 1
    mean = sum(counts) / n_buckets
    var = sum((c - mean) ** 2 for c in counts) / n_buckets
    std = math.sqrt(var)
    cutoff = max(3.0, mean + 1.5 * std)
    peaks: List[Tuple[float, float]] = []
    for i, c in enumerate(counts):
        if c < cutoff:
            continue
        # 局部极大值判断，避免相邻两桶重复算高能
        left = counts[i - 1] if i > 0 else -1
        right = counts[i + 1] if i + 1 < n_buckets else -1
        if c >= left and c >= right:
            center_t = min(end - 0.2, start + (i + 0.5) * bucket_s)
            peaks.append((center_t, float(c)))
    peaks.sort(key=lambda x: x[1], reverse=True)
    return peaks[:max_peaks]


_RE_SUB_STRONG = re.compile(
    r"总结|结论|核心|重点|关键|注意|避坑|最重要|看这里|如图|看一下|演示|实测|对比|原理|步骤|缺点|优点|推荐|价格|"
    r"\b(?:summary|conclusion|important|key\s*point|demo|benchmark|warning|result|takeaway)\b",
    re.IGNORECASE,
)
_RE_SUB_STRUCT = re.compile(
    r"(?:^|[，。！？、\s])(?:第[一二三四五六七八九十\d]+[点个步条项种层章部]|首先|其次|最后|另外|接下来|下面我们|另一方面|"
    r"(?:step\s*\d+|firstly|secondly|thirdly|finally)\b)",
    re.IGNORECASE,
)
_RE_SUB_DATA = re.compile(
    r"\d+(?:\.\d+)?\s*(?:%|倍|元|块|万|亿|ms|fps|GB|MB|TB|W|Hz|℃|度|分钟|小时)",
    re.IGNORECASE,
)


def load_subtitle_entries(path: Optional[str]) -> List[Dict[str, Any]]:
    """从 .srt 或 .txt（[  12.3] 文本）加载带时间轴的字幕条目。"""
    if not path or not os.path.isfile(path):
        return []
    with open(path, encoding="utf-8", errors="replace") as f:
        raw = f.read()
    entries: List[Dict[str, Any]] = []
    if path.lower().endswith(".srt") or "-->" in raw:
        blocks = re.split(r"\r?\n\r?\n+", raw.strip())
        re_ts = re.compile(
            r"(\d{1,2}:\d{2}:\d{2}[,\.]\d{1,3})\s*-->\s*(\d{1,2}:\d{2}:\d{2}[,\.]\d{1,3})"
        )
        for blk in blocks:
            lines = [ln.strip() for ln in blk.splitlines() if ln.strip()]
            ts_idx = -1
            m = None
            for i, ln in enumerate(lines):
                m = re_ts.search(ln)
                if m:
                    ts_idx = i
                    break
            if ts_idx >= 0 and m:
                t0 = parse_timestamp(m.group(1).replace(",", "."))
                t1 = parse_timestamp(m.group(2).replace(",", "."))
                text = " ".join(lines[ts_idx + 1 :]).strip()
                if text:
                    entries.append({"from": t0, "to": t1, "content": text})
    else:
        for ln in raw.splitlines():
            m = re.match(r"^\[\s*(\d+(?:\.\d+)?)\s*\]\s*(.+)$", ln.strip())
            if m:
                t0 = float(m.group(1))
                entries.append({"from": t0, "to": t0 + 2.0, "content": m.group(2).strip()})
    return entries


def detect_subtitle_keypoints(
    subtitle_entries: Optional[List[Dict[str, Any]]],
    start: float,
    end: float,
    max_points: int = 12,
) -> List[Tuple[float, float, str]]:
    """从字幕时间轴识别重点句/章节起点/长停顿转场，返回 [(秒数, 权重分, 短句摘要), ...]。"""
    if not subtitle_entries:
        return []
    in_range = [
        e for e in subtitle_entries
        if start <= float(e.get("from", 0)) <= end and str(e.get("content", "")).strip()
    ]
    if not in_range:
        return []
    in_range.sort(key=lambda x: float(x.get("from", 0)))
    candidates: List[Tuple[float, float, str]] = []
    prev_to: Optional[float] = None
    for e in in_range:
        t0 = float(e.get("from", 0))
        t1 = float(e.get("to", t0))
        text = str(e.get("content", "")).strip()
        clean_len = len(re.sub(r"[\s，。！？、,.!?~…]+", "", text))
        score = 0.0
        if _RE_SUB_STRONG.search(text):
            score += 3.0
        if _RE_SUB_STRUCT.search(text):
            score += 2.2
        if _RE_SUB_DATA.search(text):
            score += 1.2
        if prev_to is not None and (t0 - prev_to) >= 2.8 and clean_len >= 4:
            score += 1.8
        prev_to = max(t1, t0)
        if score >= 1.8 and (clean_len >= 4 or score >= 3.0):
            snippet = text[:28] + ("…" if len(text) > 28 else "")
            candidates.append((t0, round(score, 2), snippet))
    candidates.sort(key=lambda x: (-x[1], x[0]))
    return candidates[: max_points * 2]


def _can_add(t: float, chosen: List[Dict[str, Any]], min_gap: float) -> bool:
    return all(abs(t - item["t"]) >= min_gap for item in chosen)


def plan_frames(
    video_path: str,
    duration: float,
    *,
    mode: str = "smart",
    interval: Optional[float] = None,
    max_frames: Optional[int] = None,
    scene_threshold: float = 0.22,
    danmaku_times: Optional[List[float]] = None,
    subtitle_entries: Optional[List[Dict[str, Any]]] = None,
    start: float = 0.0,
    end: Optional[float] = None,
) -> Dict[str, Any]:
    """生成抽帧计划：支持 smart（四路混合）、uniform（均匀）、scene（纯场景）。"""
    t0 = max(0.0, min(start, max(0.0, duration - 0.5)))
    t1 = duration if end is None else min(duration, end)
    if t1 <= t0:
        raise ValueError(f"结束时间({t1:.1f}s)必须大于开始时间({t0:.1f}s)")
    span = t1 - t0
    budget = max(2, int(max_frames)) if max_frames else default_frame_budget(span)

    effective_mode = mode
    if interval is not None and mode == "smart":
        effective_mode = "uniform"

    if effective_mode == "uniform":
        step = interval if interval else pick_uniform_interval(span, budget)
        chosen: List[Dict[str, Any]] = []
        t = t0
        while t <= t1 - 0.05 and len(chosen) < max(budget, int(span / step) + 2):
            chosen.append({"t": round(t, 2), "tag": "U", "score": 0.0})
            t += step
        if not chosen:
            chosen.append({"t": round(t0, 2), "tag": "U", "score": 0.0})
        return {
            "mode": "uniform",
            "interval_s": step,
            "start_s": round(t0, 2),
            "end_s": round(t1, 2),
            "duration_s": round(duration, 1),
            "frames": chosen,
            "breakdown": {"uniform": len(chosen), "subtitle": 0, "scene": 0, "highlight": 0},
            "highlights": [],
            "subtitle_points": [],
        }

    # smart / scene 模式
    min_gap = max(1.5, min(4.0, span / (budget * 2.2)))
    chosen = []

    # 1. 首尾锚点
    head_t = min(t1 - 0.1, t0 + min(1.0, span * 0.05))
    tail_t = max(t0, t1 - min(1.0, span * 0.05))
    chosen.append({"t": round(head_t, 2), "tag": "U", "score": 0.0})
    if tail_t - head_t >= min_gap and len(chosen) < budget:
        chosen.append({"t": round(tail_t, 2), "tag": "U", "score": 0.0})

    # 2. 字幕重点信号（smart 模式启用：章节/总结/演示/数据/长停顿新段落）
    subtitle_points: List[Dict[str, Any]] = []
    if effective_mode == "smart" and subtitle_entries:
        t_quota = max(2, min(12, int(budget * 0.22)))
        sub_cands = detect_subtitle_keypoints(subtitle_entries, t0, t1, max_points=t_quota)
        added_t = 0
        for st, sc, snippet in sub_cands:
            if len(chosen) >= budget or added_t >= t_quota:
                break
            if _can_add(st, chosen, min_gap):
                chosen.append({"t": round(st, 2), "tag": "T", "score": sc, "text": snippet})
                subtitle_points.append({"t": round(st, 1), "text": snippet})
                added_t += 1
        subtitle_points.sort(key=lambda x: x["t"])

    # 3. 弹幕高能峰值（smart 模式启用）
    highlight_times: List[float] = []
    if effective_mode == "smart" and danmaku_times:
        h_quota = max(2, min(8, int(budget * 0.15)))
        peaks = detect_danmaku_peaks(danmaku_times, t0, t1, max_peaks=h_quota * 2)
        added_h = 0
        for pt, cnt in peaks:
            if len(chosen) >= budget or added_h >= h_quota:
                break
            if _can_add(pt, chosen, min_gap):
                chosen.append({"t": round(pt, 2), "tag": "H", "score": round(cnt, 1)})
                highlight_times.append(round(pt, 1))
                added_h += 1

    # 4. 均匀保底骨架（smart 模式占 ~30%，防止画面变化少时大片盲区）
    if effective_mode == "smart":
        u_target = max(4, int(budget * 0.30))
        u_step = span / max(1, u_target)
        t = t0 + u_step * 0.5
        while t < t1 - 0.2 and len(chosen) < budget:
            if _can_add(t, chosen, min_gap):
                chosen.append({"t": round(t, 2), "tag": "U", "score": 0.0})
            t += u_step

    # 5. 视觉场景切变（按 scene_score 降序填充剩余预算）
    scene_events = detect_scene_changes(
        video_path, threshold=scene_threshold, start=t0, end=t1
    )
    scene_events.sort(key=lambda x: x[1], reverse=True)
    for st, sc in scene_events:
        if len(chosen) >= budget:
            break
        if _can_add(st, chosen, min_gap):
            chosen.append({"t": round(st, 2), "tag": "S", "score": round(sc, 3)})

    # 若 scene 模式或极静止视频导致帧数过少，补少量均匀帧兜底
    min_floor = min(budget, max(6, int(budget * 0.4)))
    if len(chosen) < min_floor:
        fill_step = span / max(1, min_floor)
        t = t0 + fill_step * 0.5
        while t < t1 - 0.2 and len(chosen) < min_floor:
            if _can_add(t, chosen, min_gap * 0.8):
                chosen.append({"t": round(t, 2), "tag": "U", "score": 0.0})
            t += fill_step

    chosen.sort(key=lambda x: x["t"])
    u_cnt = sum(1 for x in chosen if x["tag"] == "U")
    t_cnt = sum(1 for x in chosen if x["tag"] == "T")
    s_cnt = sum(1 for x in chosen if x["tag"] == "S")
    h_cnt = sum(1 for x in chosen if x["tag"] == "H")
    return {
        "mode": effective_mode,
        "interval_s": None,
        "start_s": round(t0, 2),
        "end_s": round(t1, 2),
        "duration_s": round(duration, 1),
        "scene_threshold": scene_threshold,
        "scene_candidates": len(scene_events),
        "frames": chosen,
        "breakdown": {"uniform": u_cnt, "subtitle": t_cnt, "scene": s_cnt, "highlight": h_cnt},
        "highlights": sorted(highlight_times),
        "subtitle_points": subtitle_points,
    }


def extract_and_tile_frames(
    video_path: str,
    outdir: str,
    plan: Dict[str, Any],
    *,
    tile_cols: int = 4,
    tile_rows: int = 5,
    prefix: str = "sheet",
    single_sheet: bool = False,
) -> Tuple[bool, List[str], str]:
    """按抽帧计划并行精准 seek 抽帧并拼图。返回 (ok, sheet_filenames, err_msg)。"""
    frames_plan: List[Dict[str, Any]] = plan["frames"]
    if not frames_plan:
        return False, [], "抽帧计划为空"

    frames_dir = os.path.join(outdir, ".frames")
    shutil.rmtree(frames_dir, ignore_errors=True)
    os.makedirs(frames_dir, exist_ok=True)
    font_arg = find_font_filter_arg()

    def _extract_one(idx_item: Tuple[int, Dict[str, Any]]) -> Tuple[int, Optional[str]]:
        idx, item = idx_item
        t = item["t"]
        tag = item["tag"]
        hms = format_hms(t).replace(":", "\\:")
        if tag == "S":
            label = f"{hms} [S]"
            color = "yellow"
        elif tag == "H":
            label = f"{hms} [H]"
            color = "0x00E5FF"
        elif tag == "T":
            label = f"{hms} [T]"
            color = "0x69F0AE"
        else:
            label = hms
            color = "white"
        vf = (
            f"scale=480:-2,"
            f"drawtext={font_arg}text='{label}':x=8:y=8:fontsize=26:"
            f"fontcolor={color}:box=1:boxcolor=black@0.65:boxborderw=6"
        )
        out_jpg = os.path.join(frames_dir, f"f_{idx:04d}.jpg")
        r = subprocess.run(
            [
                "ffmpeg",
                "-y",
                "-v",
                "error",
                "-ss",
                f"{t:.3f}",
                "-i",
                video_path,
                "-frames:v",
                "1",
                "-vf",
                vf,
                "-q:v",
                "4",
                out_jpg,
            ],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        if r.returncode != 0 or not os.path.isfile(out_jpg):
            return idx, (r.stderr or "ffmpeg extract failed").strip()[-300:]
        return idx, None

    errors: List[str] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as ex:
        for _, err in ex.map(_extract_one, enumerate(frames_plan, 1)):
            if err:
                errors.append(err)

    extracted = sorted(glob.glob(os.path.join(frames_dir, "f_*.jpg")))
    if not extracted:
        shutil.rmtree(frames_dir, ignore_errors=True)
        return False, [], "; ".join(errors[:3]) or "未抽出任何帧"

    # 若中间偶发某帧缺失，重新连续编号，避免 ffmpeg image2 序列中断
    for new_i, old_path in enumerate(extracted, 1):
        target_path = os.path.join(frames_dir, f"seq_{new_i:04d}.jpg")
        os.replace(old_path, target_path)

    n = len(extracted)
    if single_sheet:
        rows = max(1, (n + tile_cols - 1) // tile_cols)
        out_pattern = os.path.join(outdir, f"{prefix}.jpg")
        extra = ["-frames:v", "1"]
    else:
        rows = tile_rows
        out_pattern = os.path.join(outdir, f"{prefix}_%02d.jpg")
        extra = []

    r = subprocess.run(
        [
            "ffmpeg",
            "-y",
            "-v",
            "error",
            "-framerate",
            "1",
            "-i",
            os.path.join(frames_dir, "seq_%04d.jpg"),
            "-vf",
            f"tile={tile_cols}x{rows}:margin=4:padding=4",
            *extra,
            "-q:v",
            "4",
            out_pattern,
        ],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    shutil.rmtree(frames_dir, ignore_errors=True)
    if single_sheet:
        sheets = [f"{prefix}.jpg"] if os.path.isfile(out_pattern) else []
    else:
        sheets = sorted(
            os.path.basename(p) for p in glob.glob(os.path.join(outdir, f"{prefix}_*.jpg"))
        )
    if r.returncode != 0 or not sheets:
        return False, [], (r.stderr or "tile failed").strip()[-500:]
    return True, sheets, ""
