#!/usr/bin/env python3
"""GitHub 项目更新检查（全端通用版）：盯任意仓库的 Release，无 Release 回退 tag/commit。

用法:
  check_releases.py                    检查盯列表;有新版记录并输出 JSON(含更新日志)
  check_releases.py --ack              通知发送成功后调用，清除待发送的更新记录
  check_releases.py --status           只看当前记录的版本,不联网
  check_releases.py --repo owner/name  查任意项目最新版(tag/发布时间/更新日志链接)
  check_releases.py --add owner/name [显示名]
                                       加入盯列表并记基线(不把当前版当新版报)
  check_releases.py --list             列出盯的项目和当前记录版本
  check_releases.py --remove owner/name
                                       移出盯列表(历史记录保留)

状态文件（与脚本同目录，均为个人数据，不要提交到公开仓库）:
  repos.json      盯列表配置 [{key, label, repo}]；不存在时生成空列表，
                  先用 --add owner/name 添加要盯的项目（示例见 ../repos.example.json）
  versions.json   当前记录的版本号(按 key)
  history.jsonl   每次发现新版的历史记录
  pending.json    已发现但通知还没确认发出的更新（防发送失败丢消息）

无参检查输出 JSON 字段（调用方依赖，勿改）:
  status: baseline(首次记录) / no_updates / updates / partial_error / error
  current: {label: tag}
  updates: [{repo, repo_slug, name, tag, previous_tag, published_at, url, changelog}]
  errors:  [{repo, error}]

限频:无 token 时 GitHub API 60 次/小时(盯几个项目绰绰有余);
环境变量 GITHUB_TOKEN 存在时自动带上(5000 次/小时)。
"""
import json
import os
import re
import sys
import urllib.request
import urllib.error
from datetime import datetime, timezone
from pathlib import Path

for _stream in (sys.stdout, sys.stderr):
    try:
        _stream.reconfigure(encoding="utf-8", errors="replace")
    except (AttributeError, ValueError):
        pass

BASE = Path(__file__).resolve().parent
STATE_FILE = BASE / "versions.json"
HISTORY_FILE = BASE / "history.jsonl"
PENDING_FILE = BASE / "pending.json"
CONFIG_FILE = BASE / "repos.json"

DEFAULT_REPOS = []  # 不预置任何人的关注列表，用 --add 添加自己的
CHANGELOG_LIMIT = 4000  # 单条更新日志最多保留字符数
REPO_RE = re.compile(r"^[\w.-]+/[\w.-]+$")


def now_iso():
    return datetime.now(timezone.utc).astimezone().isoformat(timespec="seconds")


def load_json(path, default):
    try:
        raw = path.read_bytes()
    except FileNotFoundError:
        return default
    for enc in ("utf-8-sig", "gb18030"):  # 兼容记事本另存的 BOM / GBK 配置
        try:
            return json.loads(raw.decode(enc))
        except (UnicodeDecodeError, json.JSONDecodeError):
            continue
    return default


def save_json(path, data):
    tmp = path.with_suffix(path.suffix + ".tmp")
    tmp.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    tmp.replace(path)


def load_repos():
    repos = load_json(CONFIG_FILE, None)
    if not isinstance(repos, list):
        repos = [dict(r) for r in DEFAULT_REPOS]
        save_json(CONFIG_FILE, repos)
    return repos


def api_get(path):
    """GET GitHub API;限频/不存在时抛带说明的 RuntimeError。"""
    req = urllib.request.Request(
        f"https://api.github.com{path}",
        headers={
            "Accept": "application/vnd.github+json",
            "User-Agent": "github-release-watcher",
            **({"Authorization": f"Bearer {os.environ['GITHUB_TOKEN']}"}
               if os.environ.get("GITHUB_TOKEN") else {}),
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=20) as resp:
            return json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        if e.code in (403, 429) and e.headers.get("X-RateLimit-Remaining") == "0":
            reset = e.headers.get("X-RateLimit-Reset", "")
            when = ""
            if reset.isdigit():
                when = datetime.fromtimestamp(int(reset)).astimezone().strftime("%H:%M")
            raise RuntimeError(
                f"GitHub API 限频(无 token 60次/小时){when} 后恢复;设 GITHUB_TOKEN 可提额"
            ) from e
        if e.code == 404:
            raise RuntimeError("仓库不存在或为私有仓库") from e
        raise RuntimeError(f"GitHub API HTTP {e.code}") from e


def fetch_versions(repo):
    """返回版本列表(新→旧),统一格式 {tag, name, published_at, url, changelog, kind}。

    优先正式 Release;没有则最新 tag;再没有则最新 commit(tag 用短 SHA)。
    """
    releases = api_get(f"/repos/{repo}/releases?per_page=20")
    formal = [r for r in releases if not r.get("draft") and not r.get("prerelease")]
    if formal:
        return [{
            "tag": r["tag_name"],
            "name": r.get("name") or r["tag_name"],
            "published_at": r.get("published_at"),
            "url": r.get("html_url"),
            "changelog": (r.get("body") or "").strip(),
            "kind": "release",
        } for r in formal]

    tags = api_get(f"/repos/{repo}/tags?per_page=20")
    if tags:
        out = []
        for t in tags:
            sha = (t.get("commit") or {}).get("sha", "")
            out.append({
                "tag": t["name"],
                "name": t["name"],
                "published_at": None,  # tag 列表接口不带时间
                "url": f"https://github.com/{repo}/releases/tag/{t['name']}",
                "changelog": "",
                "kind": "tag",
                "_sha": sha,
            })
        # 给最新 tag 补提交时间
        if out[0]["_sha"]:
            try:
                c = api_get(f"/repos/{repo}/commits/{out[0]['_sha']}")
                out[0]["published_at"] = (
                    c.get("commit", {}).get("committer", {}).get("date"))
                out[0]["changelog"] = (
                    c.get("commit", {}).get("message", "").strip())
            except RuntimeError:
                pass
        for v in out:
            v.pop("_sha", None)
        return out

    commits = api_get(f"/repos/{repo}/commits?per_page=20")
    if not commits:
        raise RuntimeError("仓库没有 Release/tag/commit")
    return [{
        "tag": c["sha"][:7],
        "name": c["sha"][:7],
        "published_at": c.get("commit", {}).get("committer", {}).get("date"),
        "url": c.get("html_url"),
        "changelog": c.get("commit", {}).get("message", "").strip(),
        "kind": "commit",
    } for c in commits]


def release_info(cfg, ver, previous_tag):
    body = ver["changelog"]
    if len(body) > CHANGELOG_LIMIT:
        body = body[:CHANGELOG_LIMIT].rstrip() + "\n…(更新日志过长,已截断,全文见链接)"
    return {
        "repo": cfg["label"],
        "repo_slug": cfg["repo"],
        "name": ver["name"],
        "tag": ver["tag"],
        "previous_tag": previous_tag,
        "published_at": ver["published_at"],
        "url": ver["url"],
        "changelog": body,
    }


def check():
    repos = load_repos()
    state = load_json(STATE_FILE, {})
    pending = load_json(PENDING_FILE, {"updates": []})
    first_run = not state
    updates = []
    errors = []
    current = {}

    for cfg in repos:
        key = cfg["key"]
        recorded = state.get(key, {})
        recorded_tag = recorded.get("tag")
        try:
            versions = fetch_versions(cfg["repo"])
        except (RuntimeError, urllib.error.URLError, TimeoutError,
                json.JSONDecodeError) as e:
            errors.append({"repo": cfg["label"], "error": str(e)})
            if recorded_tag:
                current[cfg["label"]] = recorded_tag
            continue

        latest = versions[0]
        current[cfg["label"]] = latest["tag"]

        if recorded_tag == latest["tag"]:
            continue  # 没变化

        if first_run or not recorded_tag:
            # 首次只记基线,不把旧版当新版报
            state[key] = {
                "tag": latest["tag"],
                "published_at": latest["published_at"],
                "url": latest["url"],
                "checked_at": now_iso(),
            }
            continue

        # 找出记录版本之后发布的所有新版(发版勤时可能一次跳好几版)
        new_versions = []
        for ver in versions:
            if ver["tag"] == recorded_tag:
                break
            new_versions.append(ver)
        else:
            # 记录的旧版不在最近 20 个里,只报最新版
            new_versions = [latest]
        new_versions.reverse()  # 按时间从旧到新

        prev = recorded_tag
        for ver in new_versions:
            info = release_info(cfg, ver, prev)
            updates.append(info)
            with HISTORY_FILE.open("a", encoding="utf-8") as f:
                f.write(json.dumps({**info, "detected_at": now_iso()},
                                   ensure_ascii=False) + "\n")
            prev = ver["tag"]

        state[key] = {
            "tag": latest["tag"],
            "published_at": latest["published_at"],
            "url": latest["url"],
            "checked_at": now_iso(),
        }

    state["_last_check"] = now_iso()
    save_json(STATE_FILE, state)

    # 合并上次没确认发出的更新，避免通知发送失败就丢
    all_updates = pending.get("updates", []) + [
        u for u in updates
        if not any(p["repo_slug"] == u["repo_slug"] and p["tag"] == u["tag"]
                   for p in pending.get("updates", []))
    ]
    if all_updates:
        save_json(PENDING_FILE, {"updates": all_updates, "since": now_iso()})

    if first_run and not errors:
        status = "baseline"
    elif errors and (updates or all_updates):
        status = "partial_error"
    elif errors:
        status = "error"
    elif all_updates:
        status = "updates"
    else:
        status = "no_updates"

    print(json.dumps({
        "status": status,
        "checked_at": now_iso(),
        "current": current,
        "updates": all_updates,
        "errors": errors,
    }, ensure_ascii=False, indent=2))
    return 0


def ack():
    if PENDING_FILE.exists():
        PENDING_FILE.unlink()
    print(json.dumps({"status": "acked"}, ensure_ascii=False))
    return 0


def status():
    state = load_json(STATE_FILE, {})
    pending = load_json(PENDING_FILE, {"updates": []})
    print(json.dumps({
        "recorded": {k: v for k, v in state.items()},
        "pending_updates": len(pending.get("updates", [])),
    }, ensure_ascii=False, indent=2))
    return 0


def valid_repo(repo):
    if not REPO_RE.match(repo or ""):
        print(json.dumps({"status": "error",
                          "error": f"仓库格式应为 owner/name,收到:{repo}"},
                         ensure_ascii=False))
        return False
    return True


def query_repo(repo):
    if not valid_repo(repo):
        return 2
    try:
        versions = fetch_versions(repo)
    except (RuntimeError, urllib.error.URLError, TimeoutError) as e:
        print(json.dumps({"status": "error", "repo": repo, "error": str(e)},
                         ensure_ascii=False))
        return 1
    latest = versions[0]
    body = latest["changelog"]
    if len(body) > CHANGELOG_LIMIT:
        body = body[:CHANGELOG_LIMIT].rstrip() + "\n…(更新日志过长,已截断,全文见链接)"
    print(json.dumps({
        "status": "ok",
        "repo": repo,
        "kind": latest["kind"],  # release / tag / commit(无 Release 时回退)
        "tag": latest["tag"],
        "name": latest["name"],
        "published_at": latest["published_at"],
        "url": latest["url"],
        "changelog": body,
        "recent_tags": [v["tag"] for v in versions[:5]],
    }, ensure_ascii=False, indent=2))
    return 0


def add_repo(repo, label=None):
    if not valid_repo(repo):
        return 2
    repos = load_repos()
    if any(r["repo"].lower() == repo.lower() for r in repos):
        print(json.dumps({"status": "exists", "repo": repo}, ensure_ascii=False))
        return 0
    try:
        latest = fetch_versions(repo)[0]
    except (RuntimeError, urllib.error.URLError, TimeoutError) as e:
        print(json.dumps({"status": "error", "repo": repo, "error": str(e)},
                         ensure_ascii=False))
        return 1
    key = repo.lower().replace("/", "-")
    cfg = {"key": key, "label": label or repo.split("/")[1], "repo": repo}
    repos.append(cfg)
    save_json(CONFIG_FILE, repos)
    state = load_json(STATE_FILE, {})
    state[key] = {
        "tag": latest["tag"],
        "published_at": latest["published_at"],
        "url": latest["url"],
        "checked_at": now_iso(),
    }
    save_json(STATE_FILE, state)
    print(json.dumps({
        "status": "added", "repo": repo, "label": cfg["label"],
        "baseline_tag": latest["tag"], "kind": latest["kind"],
        "published_at": latest["published_at"], "url": latest["url"],
    }, ensure_ascii=False, indent=2))
    return 0


def remove_repo(repo):
    repos = load_repos()
    kept = [r for r in repos
            if r["repo"].lower() != repo.lower() and r["key"] != repo]
    if len(kept) == len(repos):
        print(json.dumps({"status": "not_found", "repo": repo}, ensure_ascii=False))
        return 1
    removed = [r for r in repos if r not in kept]
    save_json(CONFIG_FILE, kept)
    state = load_json(STATE_FILE, {})
    for r in removed:
        state.pop(r["key"], None)
    save_json(STATE_FILE, state)
    pending = load_json(PENDING_FILE, {"updates": []})
    if pending.get("updates"):
        pending["updates"] = [
            u for u in pending["updates"]
            if all(u["repo_slug"].lower() != r["repo"].lower() for r in removed)
        ]
        if pending["updates"]:
            save_json(PENDING_FILE, pending)
        elif PENDING_FILE.exists():
            PENDING_FILE.unlink()
    print(json.dumps({"status": "removed",
                      "repos": [r["repo"] for r in kept]}, ensure_ascii=False))
    return 0


def list_repos():
    repos = load_repos()
    state = load_json(STATE_FILE, {})
    print(json.dumps({
        "status": "ok",
        "watching": [{
            "label": r["label"],
            "repo": r["repo"],
            "recorded_tag": state.get(r["key"], {}).get("tag"),
            "published_at": state.get(r["key"], {}).get("published_at"),
            "url": state.get(r["key"], {}).get("url"),
        } for r in repos],
        "last_check": state.get("_last_check"),
    }, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    args = sys.argv[1:]
    if not args:
        sys.exit(check())
    cmd = args[0]
    if cmd == "--ack":
        sys.exit(ack())
    elif cmd == "--status":
        sys.exit(status())
    elif cmd == "--list":
        sys.exit(list_repos())
    elif cmd == "--repo" and len(args) >= 2:
        sys.exit(query_repo(args[1]))
    elif cmd == "--add" and len(args) >= 2:
        sys.exit(add_repo(args[1], args[2] if len(args) > 2 else None))
    elif cmd == "--remove" and len(args) >= 2:
        sys.exit(remove_repo(args[1]))
    else:
        print(__doc__)
        sys.exit(2)
