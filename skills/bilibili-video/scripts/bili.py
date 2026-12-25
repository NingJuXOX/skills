#!/usr/bin/env python3
"""B站视频分步工具（Windows / Linux / macOS 双端通用）：元数据/下载/弹幕/字幕/智能抽帧拼图。

用法（用技能 venv 的 python 跑）：
  bili.py meta <BV/av/链接> [--p N]                       # 元数据+字幕清单（JSON 摘要）
  bili.py download <BV/av/链接> [目录] [--p N]             # 下 480P 视频流（够抽帧）+ 最高码率音频
  bili.py danmaku <BV/av/链接> [--p N]                    # 弹幕（时间+文本，按时间排序）
  bili.py subtitle <BV/av/链接> [目录] [--p N]             # 无登录拿字幕（输出 subtitle.<lan>.srt/.txt）
  bili.py frames <视频文件> [间隔秒] [--mode smart|uniform|scene] [--start T] [--end T] [--max-frames N]
"""
import argparse
import asyncio
import json
import os
import re
import sys
from typing import List, Optional

from _common import (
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


def cmd_meta(raw: str, page: Optional[int], insecure: bool) -> int:
    client = BiliHttpClient(insecure=insecure)
    target = resolve_target(raw, page_override=page, client=client)
    r = run_ytdlp("-J", target["url"], insecure=insecure)
    if r.returncode != 0:
        print("meta failed:", r.stderr.strip()[-500:], file=sys.stderr)
        return 1
    d = json.loads(r.stdout)
    out = {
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
    out["bv"] = target["bv"]
    out["page"] = target["page"]
    out["subtitles"] = list((d.get("subtitles") or {}).keys())
    out["automatic_captions"] = list((d.get("automatic_captions") or {}).keys())
    out["formats"] = [
        f"{f['format_id']} {f.get('width')}x{f.get('height')} {str(f.get('vcodec'))[:4]}"
        for f in d.get("formats") or []
        if f.get("vcodec") not in (None, "none")
    ]
    print(json.dumps(out, ensure_ascii=False, indent=1))
    return 0


def cmd_download(raw: str, outdir: str, page: Optional[int], insecure: bool) -> int:
    client = BiliHttpClient(insecure=insecure)
    target = resolve_target(raw, page_override=page, client=client)
    os.makedirs(outdir, exist_ok=True)
    rv = run_ytdlp(
        "-f",
        "30032/bv[height<=480][vcodec^=avc]/bv[height<=480]/bv[height<=720]",
        "-o",
        os.path.join(outdir, "video.%(ext)s"),
        target["url"],
        insecure=insecure,
    )
    if rv.returncode != 0:
        print("video download failed:", (rv.stderr or rv.stdout).strip()[-500:], file=sys.stderr)
        return 1
    print(rv.stdout.strip().splitlines()[-1] if rv.stdout.strip() else "video downloaded")

    ra = run_ytdlp(
        "-f",
        "ba",
        "-o",
        os.path.join(outdir, "audio.%(ext)s"),
        target["url"],
        insecure=insecure,
    )
    if ra.returncode != 0:
        print("audio download failed:", (ra.stderr or ra.stdout).strip()[-500:], file=sys.stderr)
        return 1
    print(ra.stdout.strip().splitlines()[-1] if ra.stdout.strip() else "audio downloaded")
    return 0


def cmd_danmaku(raw: str, page: Optional[int], insecure: bool) -> int:
    os.environ["NO_PROXY"] = os.environ["no_proxy"] = "localhost,127.0.0.1"
    client = BiliHttpClient(insecure=insecure)
    target = resolve_target(raw, page_override=page, client=client)
    vdata = target.get("view_data") or fetch_view_data(bvid=target["bv"], client=client)
    pinfo = select_page_info(vdata, target["page"])
    cid = pinfo["cid"]

    from bilibili_api import video

    async def run() -> None:
        v = video.Video(bvid=target["bv"])
        dms = await v.get_danmakus(cid=cid)
        for d in sorted(dms, key=lambda x: x.dm_time):
            print(f"{d.dm_time:7.1f}  {d.text}")
        print(f"# 共 {len(dms)} 条弹幕 (P{pinfo['page']}/{pinfo['total_pages']})", file=sys.stderr)

    asyncio.run(run())
    return 0


def cmd_subtitle(raw: str, outdir: str, page: Optional[int], insecure: bool) -> int:
    client = BiliHttpClient(insecure=insecure)
    target = resolve_target(raw, page_override=page, client=client)
    res = fetch_subtitle_via_dm_view(
        target["bv"],
        outdir,
        page=target["page"],
        view_data=target.get("view_data"),
        client=client,
    )
    if not res.get("available"):
        print(res.get("reason") or "无字幕轨道", file=sys.stderr)
        return 1
    print(
        f"字幕已保存至 {os.path.abspath(outdir)}: "
        f"{', '.join(res['files'])} ({res.get('lan')} {res.get('lines')} 条)"
    )
    return 0


def _load_danmaku_times(path: Optional[str]) -> List[float]:
    if not path or not os.path.isfile(path):
        return []
    times: List[float] = []
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            m = re.match(r"^\s*(\d+(?:\.\d+)?)\s+", line)
            if m:
                times.append(float(m.group(1)))
    return times


def cmd_frames(
    path: str,
    interval: Optional[float] = None,
    *,
    mode: str = "smart",
    max_frames: Optional[int] = None,
    scene_threshold: float = 0.22,
    start: Optional[str] = None,
    end: Optional[str] = None,
    danmaku_file: Optional[str] = None,
    subtitle_file: Optional[str] = None,
    outdir: Optional[str] = None,
) -> int:
    dur = probe_duration(path)
    start_s = parse_timestamp(start) if start else 0.0
    end_s = parse_timestamp(end) if end else None
    dm_times = _load_danmaku_times(danmaku_file)
    sub_entries = load_subtitle_entries(subtitle_file)

    plan = plan_frames(
        path,
        dur,
        mode=mode,
        interval=interval,
        max_frames=max_frames,
        scene_threshold=scene_threshold,
        danmaku_times=dm_times,
        subtitle_entries=sub_entries,
        start=start_s,
        end=end_s,
    )
    target_dir = os.path.abspath(outdir) if outdir else os.path.dirname(os.path.abspath(path))
    os.makedirs(target_dir, exist_ok=True)
    ok, sheets, err = extract_and_tile_frames(
        path, target_dir, plan, tile_cols=4, tile_rows=5, prefix="contact-sheet", single_sheet=True
    )
    if not ok:
        print("frames failed:", err, file=sys.stderr)
        return 1
    bd = plan["breakdown"]
    n = len(plan["frames"])
    cov = f"{format_hms(plan['frames'][0]['t'])}–{format_hms(plan['frames'][-1]['t'])}"
    out_file = os.path.join(target_dir, sheets[0])
    print(
        f"{out_file}  模式={plan['mode']} 时长={dur:.0f}s 共{n}帧 "
        f"(均匀{bd['uniform']}+字幕{bd['subtitle']}+场景{bd['scene']}+高能{bd['highlight']}) 覆盖={cov}"
    )
    return 0


def main() -> int:
    configure_stdio()
    ap = argparse.ArgumentParser(description="B站视频分步工具（双端通用）")
    ap.add_argument("--insecure", action="store_true", help="强制跳过 TLS 证书校验")
    sub = ap.add_subparsers(dest="cmd", required=True)

    p_meta = sub.add_parser("meta", help="元数据 + 字幕/格式摘要")
    p_meta.add_argument("target", help="BV 号 / av 号 / b23.tv / 链接")
    p_meta.add_argument("--p", type=int, default=None, help="分 P 序号")

    p_dl = sub.add_parser("download", help="下载 480P 视频流 + 最高码率音频")
    p_dl.add_argument("target", help="BV 号 / av 号 / b23.tv / 链接")
    p_dl.add_argument("outdir", nargs="?", default=".", help="输出目录（默认当前目录）")
    p_dl.add_argument("--p", type=int, default=None, help="分 P 序号")

    p_dm = sub.add_parser("danmaku", help="拉取弹幕")
    p_dm.add_argument("target", help="BV 号 / av 号 / b23.tv / 链接")
    p_dm.add_argument("--p", type=int, default=None, help="分 P 序号")

    p_sub = sub.add_parser("subtitle", help="无登录拉取字幕（dm/view）")
    p_sub.add_argument("target", help="BV 号 / av 号 / b23.tv / 链接")
    p_sub.add_argument("outdir", nargs="?", default=".", help="输出目录（默认当前目录）")
    p_sub.add_argument("--p", type=int, default=None, help="分 P 序号")

    p_fr = sub.add_parser("frames", help="对本地视频抽帧拼图（默认 smart 混合抽帧）")
    p_fr.add_argument("video", help="本地视频文件路径")
    p_fr.add_argument("interval", nargs="?", type=float, default=None, help="可选：固定间隔秒（传此项按 uniform 均匀抽）")
    p_fr.add_argument("--mode", choices=("smart", "uniform", "scene"), default="smart", help="抽帧模式")
    p_fr.add_argument("--max-frames", type=int, default=None, help="最大抽帧数预算")
    p_fr.add_argument("--scene-threshold", type=float, default=0.22, help="场景切变阈值（默认 0.22）")
    p_fr.add_argument("--start", help="起始时间（秒、MM:SS 或 HH:MM:SS）")
    p_fr.add_argument("--end", help="结束时间（秒、MM:SS 或 HH:MM:SS）")
    p_fr.add_argument("--danmaku", help="可选：danmaku.txt 路径，用于叠加弹幕高能点")
    p_fr.add_argument("--subtitle", help="可选：subtitle.*.srt/.txt 路径，用于叠加字幕重点帧")
    p_fr.add_argument("--out", help="输出目录（默认同视频目录）")

    args = ap.parse_args()
    try:
        if args.cmd == "meta":
            return cmd_meta(args.target, args.p, args.insecure)
        if args.cmd == "download":
            return cmd_download(args.target, args.outdir, args.p, args.insecure)
        if args.cmd == "danmaku":
            return cmd_danmaku(args.target, args.p, args.insecure)
        if args.cmd == "subtitle":
            return cmd_subtitle(args.target, args.outdir, args.p, args.insecure)
        if args.cmd == "frames":
            return cmd_frames(
                args.video,
                args.interval,
                mode=args.mode,
                max_frames=args.max_frames,
                scene_threshold=args.scene_threshold,
                start=args.start,
                end=args.end,
                danmaku_file=args.danmaku,
                subtitle_file=args.subtitle,
                outdir=args.out,
            )
    except Exception as e:
        print(f"[bili] 失败: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
