#!/usr/bin/env python3
"""B站视频一条命令自动化（Windows / Linux / macOS 双端通用）：
元数据→弹幕→字幕尝试→下载→智能混合抽帧拼图→素材清单。

用法（用技能 venv 的 python 跑）：
  bili_auto.py BV1xxxx                         # 默认 smart 混合抽帧（均匀保底 + 字幕重点 + 弹幕高能 + 场景切变）
  bili_auto.py av170001                        # av 号
  bili_auto.py https://b23.tv/xxxxxx           # b23.tv 短链（也支持直接粘贴整段分享文案）
  bili_auto.py "https://www.bilibili.com/video/BV1xxxx?p=2"  # 自动识别分 P
  bili_auto.py BV1xxxx --p 2                   # 手动指定分 P
  bili_auto.py BV1xxxx --mode scene            # 纯场景切变抽帧（PPT/教程）
  bili_auto.py BV1xxxx --mode uniform --interval 5  # 传统固定间隔均匀抽帧
  bili_auto.py BV1xxxx --start 01:20 --end 02:10 --max-frames 20  # 仅对重点区间精抽
  bili_auto.py BV1xxxx --out 目录              # 默认 ~/workspace/bilibili-video/work/<BV>[_pN]/
  bili_auto.py BV1xxxx --keep-video            # 保留下载的视频（默认抽完删除）
  bili_auto.py BV1xxxx --insecure              # 强制跳过 TLS 证书校验（默认先校验，失败再降级）

产物（输出目录内）：
  manifest.json / manifest.txt   素材清单：拉到了什么、帧数构成、高能点、时间覆盖、字幕有无
  sheet_01.jpg ...               抽帧拼图（每张 ≤20 帧，4 列；白字=均匀，绿字[T]=字幕重点，青字[H]=弹幕高能，黄字[S]=场景切变）
  danmaku.txt                    弹幕（时间+文本），拉不到则清单里记原因
  subtitle.*                     字幕 srt+txt（dm/view 无登录法，见 step_subtitle）

单步失败（弹幕/字幕）不中断全流程，原因写进清单；视频下载或抽帧失败则退出码非 0。
"""
import argparse
import asyncio
import glob
import json
import os
import sys
import time
from typing import Any, Dict, List, Optional

from _common import (
    DEFAULT_ROOT,
    BiliHttpClient,
    configure_stdio,
    extract_and_tile_frames,
    fetch_subtitle_via_dm_view,
    fetch_view_data,
    format_hms,
    load_subtitle_entries,
    parse_timestamp,
    plan_frames,
    probe_duration,
    resolve_target,
    run_ytdlp,
    select_page_info,
)


def log(msg: str) -> None:
    print(f"[bili_auto] {msg}", flush=True)


def step_meta(url: str, manifest: dict, insecure: bool = False) -> dict:
    r = run_ytdlp("-J", url, insecure=insecure)
    if r.returncode != 0:
        manifest["errors"]["meta"] = r.stderr.strip()[-500:]
        return {}
    d = json.loads(r.stdout)
    meta = {
        k: d.get(k)
        for k in (
            "id",
            "title",
            "uploader",
            "duration",
            "upload_date",
            "view_count",
            "like_count",
            "description",
        )
    }
    meta["subtitle_tracks"] = list((d.get("subtitles") or {}).keys())
    meta["automatic_caption_tracks"] = list((d.get("automatic_captions") or {}).keys())
    manifest["meta"] = meta
    log(f"元数据: {meta.get('title')} / {meta.get('uploader')} / {meta.get('duration')}s")
    return meta


def step_danmaku(
    bv: str,
    outdir: str,
    manifest: dict,
    *,
    page: int = 1,
    cid: Optional[int] = None,
) -> List[float]:
    os.environ["NO_PROXY"] = os.environ["no_proxy"] = "localhost,127.0.0.1"
    try:
        from bilibili_api import video

        async def main():
            v = video.Video(bvid=bv)
            target_cid = cid
            if not target_cid:
                info = await v.get_info()
                pages = info.get("pages") or []
                if pages and 1 <= page <= len(pages):
                    target_cid = pages[page - 1].get("cid")
                else:
                    target_cid = info["cid"]
            return await v.get_danmakus(cid=target_cid)

        dms = asyncio.run(main())
        dms_sorted = sorted(dms, key=lambda x: x.dm_time)
        path = os.path.join(outdir, "danmaku.txt")
        with open(path, "w", encoding="utf-8") as f:
            for d in dms_sorted:
                f.write(f"{d.dm_time:7.1f}  {d.text}\n")
        manifest["danmaku"] = {"count": len(dms_sorted), "file": "danmaku.txt"}
        log(f"弹幕: {len(dms_sorted)} 条 → danmaku.txt")
        return [float(d.dm_time) for d in dms_sorted]
    except Exception as e:  # 拉不到不中断，清单记原因
        manifest["danmaku"] = {"count": 0, "file": None}
        manifest["errors"]["danmaku"] = f"{type(e).__name__}: {e}"[:300]
        log(f"弹幕失败（继续）: {e}")
        return []


def step_subtitle(
    bv: str,
    url: str,
    outdir: str,
    manifest: dict,
    *,
    page: int = 1,
    view_data: Optional[Dict[str, Any]] = None,
    client: Optional[BiliHttpClient] = None,
    insecure: bool = False,
) -> List[Dict[str, Any]]:
    try:
        res = fetch_subtitle_via_dm_view(
            bv, outdir, page=page, view_data=view_data, client=client
        )
        manifest["subtitle_tracks"] = res.get("tracks", [])
        if res.get("available"):
            manifest["subtitle"] = {
                "files": res["files"],
                "available": True,
                "lan": res.get("lan"),
                "lan_doc": res.get("lan_doc"),
                "lines": res.get("lines"),
                "method": res.get("method"),
            }
            log(f"字幕: {res.get('lan')} {res.get('lines')} 条（dm/view 无登录）→ {res['files'][0]}")
            return res.get("entries") or []
        if res.get("reason"):
            manifest["errors"]["subtitle"] = res["reason"]
    except Exception as e:
        manifest["errors"]["subtitle_dm_view"] = f"{type(e).__name__}: {e}"[:300]
        log(f"字幕 dm/view 法失败，退 yt-dlp: {e}")

    run_ytdlp(
        "--skip-download",
        "--write-subs",
        "--write-auto-subs",
        "--sub-langs",
        "zh.*,ai-zh,en.*",
        "--convert-subs",
        "srt",
        "-o",
        os.path.join(outdir, "subtitle"),
        url,
        insecure=insecure,
    )
    files = [os.path.basename(p) for p in glob.glob(os.path.join(outdir, "subtitle*"))]
    manifest["subtitle"] = {"files": files, "available": bool(files)}
    if not files and "subtitle" not in manifest["errors"]:
        manifest["errors"]["subtitle"] = (
            "无字幕文件（dm/view 无轨道且 yt-dlp 无登录拿不到；"
            "兜底用弹幕/音频转写/画面文字）"
        )
    log(f"字幕: {'有 ' + ','.join(files) if files else '无（清单已记）'}")
    for fn in files:
        if fn.lower().endswith((".srt", ".txt")):
            return load_subtitle_entries(os.path.join(outdir, fn))
    return []


def step_download(url: str, outdir: str, manifest: dict, insecure: bool = False) -> str:
    for old in glob.glob(os.path.join(outdir, "video.*")):
        try:
            os.remove(old)
        except OSError:
            pass
    # 480P AVC 优先（抽帧够用）；没有退到 ≤720P
    r = run_ytdlp(
        "-f",
        "30032/bv[height<=480][vcodec^=avc]/bv[height<=480]/bv[height<=720]",
        "-o",
        os.path.join(outdir, "video.%(ext)s"),
        url,
        insecure=insecure,
    )
    files = [
        p
        for p in glob.glob(os.path.join(outdir, "video.*"))
        if not p.endswith(".part")
    ]
    if r.returncode != 0 or not files:
        manifest["errors"]["download"] = (r.stderr or r.stdout).strip()[-500:]
        return ""
    path = files[0]
    manifest["video"] = {
        "file": os.path.basename(path),
        "size_mb": round(os.path.getsize(path) / 1048576, 2),
    }
    log(f"视频: {os.path.basename(path)} {manifest['video']['size_mb']}MB")
    return path


def step_frames(
    video_path: str,
    outdir: str,
    manifest: dict,
    *,
    mode: str = "smart",
    interval_override: Optional[float] = None,
    max_frames: Optional[int] = None,
    scene_threshold: float = 0.22,
    danmaku_times: Optional[List[float]] = None,
    subtitle_entries: Optional[List[Dict[str, Any]]] = None,
    start_s: float = 0.0,
    end_s: Optional[float] = None,
) -> bool:
    try:
        dur = probe_duration(video_path)
    except Exception as e:
        manifest["errors"]["ffprobe"] = f"{type(e).__name__}: {e}"[:300]
        return False

    try:
        plan = plan_frames(
            video_path,
            dur,
            mode=mode,
            interval=interval_override,
            max_frames=max_frames,
            scene_threshold=scene_threshold,
            danmaku_times=danmaku_times,
            subtitle_entries=subtitle_entries,
            start=start_s,
            end=end_s,
        )
    except Exception as e:
        manifest["errors"]["frame_plan"] = f"{type(e).__name__}: {e}"[:300]
        return False

    ok, sheets, err = extract_and_tile_frames(
        video_path, outdir, plan, tile_cols=4, tile_rows=5, prefix="sheet", single_sheet=False
    )
    if not ok:
        manifest["errors"]["frames"] = err
        return False

    frames_list = plan["frames"]
    n = len(frames_list)
    cov_start = format_hms(frames_list[0]["t"])
    cov_end = format_hms(frames_list[-1]["t"])
    bd = plan["breakdown"]
    sub_pts = [
        {"time": format_hms(p["t"]), "text": p["text"]}
        for p in (plan.get("subtitle_points") or [])
    ]
    manifest["frames"] = {
        "mode": plan["mode"],
        "interval_s": plan["interval_s"],
        "count": n,
        "breakdown": bd,
        "highlights": [format_hms(t) for t in plan.get("highlights") or []],
        "subtitle_points": sub_pts,
        "duration_s": round(dur, 1),
        "time_coverage": f"{cov_start}–{cov_end}",
        "sheets": sheets,
    }
    detail = (
        f"均匀{bd['uniform']}+字幕{bd['subtitle']}+场景{bd['scene']}+高能{bd['highlight']}"
        if plan["mode"] != "uniform"
        else f"间隔{plan['interval_s']}s"
    )
    log(
        f"抽帧({plan['mode']}): {detail} 共{n}帧 覆盖{cov_start}–{cov_end} "
        f"→ {', '.join(sheets)}"
    )
    return True


def write_manifest(outdir: str, manifest: dict) -> None:
    with open(os.path.join(outdir, "manifest.json"), "w", encoding="utf-8") as f:
        json.dump(manifest, f, ensure_ascii=False, indent=1)
    m = manifest.get("meta") or {}
    fr = manifest.get("frames") or {}
    bd = fr.get("breakdown") or {}
    page = manifest.get("page", 1)
    total_pages = manifest.get("total_pages", 1)
    part_title = manifest.get("part_title") or ""
    page_desc = f"  分P: P{page}/{total_pages}" + (f"（{part_title}）" if part_title else "")
    mode = fr.get("mode") or "smart"
    if mode == "uniform":
        fr_desc = f"均匀抽帧(间隔 {fr.get('interval_s')}s)"
    else:
        fr_desc = (
            f"{mode} 混合抽帧(均匀 {bd.get('uniform', 0)} + 字幕[T] {bd.get('subtitle', 0)} "
            f"+ 场景[S] {bd.get('scene', 0)} + 高能[H] {bd.get('highlight', 0)})"
        )
    lines = [
        f"BV: {manifest['bv']}  {manifest['url']}" + (page_desc if total_pages > 1 or page > 1 else ""),
        f"标题: {m.get('title')}  UP: {m.get('uploader')}  时长: {fr.get('duration_s') or m.get('duration')}s",
        f"弹幕: {(manifest.get('danmaku') or {}).get('count', 0)} 条"
        f"（{(manifest.get('danmaku') or {}).get('file') or '无'}）",
        f"字幕: {'有 ' + ','.join(manifest['subtitle']['files']) if manifest.get('subtitle', {}).get('available') else '无'}",
        f"抽帧: {fr_desc}，共 {fr.get('count')} 帧，覆盖 {fr.get('time_coverage')}，拼图 {', '.join(fr.get('sheets') or [])}",
        f"视频文件: {'保留 ' + manifest['video']['file'] if manifest.get('video', {}).get('kept') else '已清理'}",
    ]
    if fr.get("subtitle_points"):
        lines.append(
            "字幕重点[T]: "
            + " | ".join(f"{p['time']} {p['text']}" for p in fr["subtitle_points"])
        )
    if fr.get("highlights"):
        lines.append("弹幕高能点[H]: " + ", ".join(fr["highlights"]))
    if manifest["errors"]:
        lines.append(
            "失败/缺失: "
            + "; ".join(f"{k}: {v}" for k, v in manifest["errors"].items())
        )
    with open(os.path.join(outdir, "manifest.txt"), "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")


def main() -> int:
    configure_stdio()
    ap = argparse.ArgumentParser(
        description="B站视频自动化（双端通用）：元数据→弹幕→字幕→下载→智能混合抽帧拼图→清单"
    )
    ap.add_argument("bv_or_url", help="BV 号、av 号、b23.tv 短链或 B站视频链接")
    ap.add_argument("--p", type=int, default=None, help="指定分 P 序号（默认从链接解析，否则 1）")
    ap.add_argument("--out", help="输出目录（默认 ~/workspace/bilibili-video/work/<BV>[_pN]/）")
    ap.add_argument(
        "--mode",
        choices=("smart", "uniform", "scene"),
        default="smart",
        help="抽帧模式：smart（默认，均匀保底+场景切变+弹幕高能）/ uniform（均匀）/ scene（纯场景）",
    )
    ap.add_argument("--interval", type=float, help="固定抽帧间隔秒（传此项默认按 uniform 均匀抽）")
    ap.add_argument("--max-frames", type=int, help="最大抽帧数预算（默认按时长自适应，上限 80）")
    ap.add_argument("--scene-threshold", type=float, default=0.22, help="场景切变灵敏度阈值（默认 0.22，越小越敏感）")
    ap.add_argument("--start", help="抽帧起始时间（秒、MM:SS 或 HH:MM:SS，用于重点区间精抽）")
    ap.add_argument("--end", help="抽帧结束时间（秒、MM:SS 或 HH:MM:SS，用于重点区间精抽）")
    ap.add_argument("--keep-video", action="store_true", help="保留下载的视频")
    ap.add_argument("--insecure", action="store_true", help="强制跳过 TLS 证书校验")
    args = ap.parse_args()

    try:
        start_s = parse_timestamp(args.start) if args.start else 0.0
        end_s = parse_timestamp(args.end) if args.end else None
    except ValueError as e:
        print(f"[bili_auto] 时间参数错误: {e}", file=sys.stderr)
        return 2

    client = BiliHttpClient(insecure=args.insecure)
    try:
        target = resolve_target(args.bv_or_url, page_override=args.p, client=client)
    except Exception as e:
        print(f"[bili_auto] 输入解析失败: {e}", file=sys.stderr)
        return 2

    bv = target["bv"]
    url = target["url"]
    page = target["page"]
    view_data = target.get("view_data")

    page_info: Dict[str, Any] = {"page": page, "total_pages": 1, "part_title": "", "cid": None}
    try:
        view_data = view_data or fetch_view_data(bvid=bv, client=client)
        page_info = select_page_info(view_data, page)
    except ValueError as e:
        print(f"[bili_auto] 分 P 参数错误: {e}", file=sys.stderr)
        return 2
    except Exception as e:
        log(f"view 接口预取失败（继续）: {e}")

    folder_name = f"{bv}_p{page}" if page > 1 else bv
    outdir = (
        os.path.abspath(os.path.expanduser(args.out))
        if args.out
        else os.path.join(DEFAULT_ROOT, folder_name)
    )
    os.makedirs(outdir, exist_ok=True)
    for p in glob.glob(os.path.join(outdir, "sheet_*.jpg")) + glob.glob(
        os.path.join(outdir, "subtitle*")
    ):
        os.remove(p)

    manifest: Dict[str, Any] = {
        "bv": bv,
        "url": url,
        "page": page_info["page"],
        "total_pages": page_info["total_pages"],
        "part_title": page_info["part_title"],
        "outdir": outdir,
        "run_at": time.strftime("%Y-%m-%d %H:%M:%S %z"),
        "errors": {},
    }
    if target.get("resolved_from"):
        manifest["resolved_from"] = target["resolved_from"]

    p_tag = f" (P{page}/{page_info['total_pages']})" if page_info["total_pages"] > 1 or page > 1 else ""
    log(f"{bv}{p_tag} → {outdir}")

    step_meta(url, manifest, insecure=args.insecure)
    danmaku_times = step_danmaku(bv, outdir, manifest, page=page, cid=page_info.get("cid"))
    subtitle_entries = step_subtitle(
        bv,
        url,
        outdir,
        manifest,
        page=page,
        view_data=view_data,
        client=client,
        insecure=args.insecure,
    )

    video_path = step_download(url, outdir, manifest, insecure=args.insecure)
    ok = False
    if video_path:
        ok = step_frames(
            video_path,
            outdir,
            manifest,
            mode=args.mode,
            interval_override=args.interval,
            max_frames=args.max_frames,
            scene_threshold=args.scene_threshold,
            danmaku_times=danmaku_times,
            subtitle_entries=subtitle_entries,
            start_s=start_s,
            end_s=end_s,
        )
        manifest["video"]["kept"] = bool(args.keep_video)
        if not args.keep_video:
            try:
                os.remove(video_path)
                log("临时视频已清理")
            except OSError as e:
                log(f"临时视频清理失败: {e}")
    write_manifest(outdir, manifest)
    manifest_txt = os.path.join(outdir, "manifest.txt")
    log(f"清单: {manifest_txt}")
    with open(manifest_txt, encoding="utf-8") as f:
        print(f.read(), end="")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
