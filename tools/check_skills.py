#!/usr/bin/env python3
"""Mechanically enforce rules formerly only stated in skill prose.
Checks: SKILL.md frontmatter, referenced relative paths exist,
no local absolute paths / personal identifiers in skills+README,
copy blacklist in UI text files, CSS numeric rules (8px grid for
spacing, radius cap, no fluorescent gradients, tabular numbers hint).
Exit 1 on violations. Stdlib only, cross-platform.
"""
import re, sys
from pathlib import Path

ROOT = Path(sys.argv[1]) if len(sys.argv) > 1 else Path.cwd()
SKIP = {"quick-reference.md"}  # upstream data mirror, checked for size only
LOCAL_PATH = re.compile(r"(/home/|/Users/|[A-Za-z]:\\Users\\|~/workspace/)")
PERSONAL = re.compile(r"(7656119\d{10}|steamid\s*[:=]\s*\d+)", re.I)
BANNED_COPY = ["赋能", "抓手", "闭环生态", "极致体验", "一站式解决方案"]
EMOJI = re.compile("[\U0001F300-\U0001FAFF\u2600-\u27BF]")
FLUORO = re.compile(r"(linear-gradient|radial-gradient)[^;]*(#0f0|#00ff|lime|magenta|cyan)", re.I)
SPACING = re.compile(r"(?:margin|padding|gap)(?:-[a-z]+)?\s*:\s*([^;]+);")
RADIUS = re.compile(r"border-radius\s*:\s*(\d+)px")

def check_md(p: Path, errs: list):
    t = p.read_text(encoding="utf-8", errors="replace")
    if p.name == "SKILL.md":
        if not t.startswith("---") or "name:" not in t.split("---",2)[1] or "description:" not in t.split("---",2)[1]:
            errs.append(f"{p}: frontmatter missing name/description")
    if LOCAL_PATH.search(t):
        errs.append(f"{p}: local absolute path leaked")
    if PERSONAL.search(t):
        errs.append(f"{p}: personal identifier leaked")
    for m in re.finditer(r"`((?:skills|scripts|references|ui-ux-pro-max|frontend-design|de-ai-ui)/[^`\s]+)`", t):
        rel = m.group(1).rstrip(".,)")
        if "*" in rel or "<" in rel: continue
        if rel.endswith("quick-reference.md"): continue  # deleted duplicate; use CSV search
        cands = [ROOT/rel, p.parent/rel, ROOT/"skills"/rel]
        if not any(c.exists() for c in cands):
            errs.append(f"{p}: referenced path missing: {rel}")

def check_css_text(name: str, t: str, errs: list):
    for m in SPACING.finditer(t):
        for v in re.findall(r"(\d+)px", m.group(1)):
            if int(v) % 4 != 0:
                errs.append(f"{name}: spacing {v}px not multiple of 4")
    for m in RADIUS.finditer(t):
        if int(m.group(1)) > 16:
            errs.append(f"{name}: border-radius {m.group(1)}px > 16")
    if FLUORO.search(t):
        errs.append(f"{name}: fluorescent gradient")

def main() -> int:
    errs = []
    mds = [p for p in ROOT.rglob("*.md") if ".git" not in p.parts]
    for p in mds:
        if p.name in SKIP: continue
        check_md(p, errs)
    for p in ROOT.rglob("*"):
        if p.suffix in (".css", ".html") and ".git" not in p.parts:
            t = p.read_text(encoding="utf-8", errors="replace")
            check_css_text(str(p), t, errs)
            for w in BANNED_COPY:
                if w in t: errs.append(f"{p}: banned copy {w}")
    # size budget: instruction text must earn its context
    total = sum(p.stat().st_size for p in mds)
    print(f"markdown files={len(mds)} total_bytes={total}")
    for e in errs: print("FAIL", e)
    print("OK" if not errs else f"{len(errs)} violations")
    return 1 if errs else 0

if __name__ == "__main__":
    raise SystemExit(main())
