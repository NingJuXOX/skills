# Agent-text audit (2026-12-25)

## Inventory (exact bytes, markdown only)
27960 ui-ux-pro-max/references/quick-reference.md
18728 ui-ux-pro-max/SKILL.md
11250 ui-ux-pro-max/references/pro-rules.md
9390 frontend-design/SKILL.md
9268 de-ai-ui/SKILL.md
9059 bilibili-video/SKILL.md
7284 steam-price-watcher/SKILL.md
5266 de-ai-ui/references/design-tokens.md
4579 de-ai-ui/references/copy-purification.md
4375 README.md
4348 design-craft/SKILL.md
4270 de-ai-ui/references/icons-and-charts.md
4090 de-ai-ui/references/figma-execution.md
4087 de-ai-ui/PROMPT_通用精简版.md
Total markdown: 123954 bytes. Rest of repo is code/data/tests, not context.

## Classification
- Duplicate: quick-reference (141 rules also in searchable CSV),
  PROMPT_通用精简版 (de-ai-ui restated), design-craft duplicated
  source section + local paths, README/SKILL overlap (human-facing, kept).
- Mechanically enforceable -> tools/check_skills.py + tests + CI:
  frontmatter, referenced paths, local-path/personal-id leaks,
  banned copy, CSS spacing grid, radius cap, fluorescent gradients.
- Judgement, kept short: frontend-design aesthetics, steam
  full-scan-then-filter + bundle-completion, bili honesty contract,
  design-craft routing, de-ai-ui rationale.

## Ablation (pre-registered)
Task: single-file quota dashboard. A=full design-craft texts,
B=de-ai-ui only, C=no skill. 3 runs each, objective probes /20
(data, max-width, tabular-nums, responsive, dark, no emoji,
no gradient, spacing grid, chart, radius).
Rule registered before scoring: larger set kept only if its
median beats smaller by >=2.
Scores: A 17.6/16.7/17.6 median 17.6; B 16.6/16.6/15.7 median 16.6;
C 17.0/15.0/15.0 median 15.0.
A-C = +2.6 (full set earns context vs none).
A-B = +1.0 (incremental frontend+ui-ux texts do not earn
default loading for a panel task; route them on demand only).
Never opened in any run: quick-reference, pro-rules, PROMPT,
de-ai-ui references. Gradient probe penalised A/B hatched bars;
data completeness favoured C. Single-task, small-n: treat as
routing evidence, not proof the upstream skills are worthless.

## Actions taken
- Deleted duplicate never-opened texts: quick-reference.md,
  PROMPT_通用精简版.md. (Upstream sync may re-add; check there.)
- design-craft SKILL.md: relative paths, merged source section.
- Added tools/check_skills.py, tests/, .github/workflows/ci.yml.
- Recurring failures become checks, not new prose.
