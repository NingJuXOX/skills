---
name: design-craft
description: >-
  统一设计技能，合成 ui-ux-pro-max（选型数据库）、frontend-design（审美方向）、de-ai-ui（去 AI 味精修）三段流水线。
  新建页面/空间/面板、重塑现有 UI、页面太廉价塑料感、选风格配色字体、做图表与响应式时触发。
  小改动只走精修段，新建走全流水线。
---

# design-craft 统一设计流水线

用户 2026-12-24 要求把三个设计技能合成一个。本技能是编排层，三段的规范全文与数据库已搬进本目录，执行时按阶段读对应子目录：

| 阶段 | 原技能 | 位置 | 干什么 |
|---|---|---|---|
| 1 选型 | ui-ux-pro-max | `~/workspace/custom-skills/design-craft/ui-ux-pro-max/` | 查本地设计数据库定风格/配色/字体/图表/无障碍/响应式 |
| 2 定方向 | frontend-design | `~/workspace/custom-skills/design-craft/frontend-design/SKILL.md` | 审美观点：配色、字体、布局做有观点、不模板化的选择 |
| 3 精修 | de-ai-ui | `~/workspace/custom-skills/design-craft/de-ai-ui/SKILL.md` | 四步去 AI 味：定秩序、做减法、精修图标图表、提纯文案排版 |

## 触发与选段

- **新建页面/空间/面板**：全流水线 1→2→3。
- **重塑/美化已有页面**：2→3（方向已定就只走 3）。
- **页面太廉价/塑料感/去 AI 味**：只走 3，先出 AI 味体检清单再改。
- **只问风格配色字体**：只走 1，查完给结论不落地。
- 纯后端、API、数据逻辑不触发。

## 阶段 1：选型（ui-ux-pro-max）

输入：产品类型、受众、页面用途。
执行：读 `ui-ux-pro-max/SKILL.md`，用检索脚本查数据库（零网络，本地 CSV）：

```bash
python3 ~/workspace/custom-skills/design-craft/ui-ux-pro-max/scripts/search.py "<产品类型/场景>" --design-system
python3 ~/workspace/custom-skills/design-craft/ui-ux-pro-max/scripts/search.py "<关键词>" --domain style|color|typography|chart|ux
```

输出：风格、配色、字体搭配、图表类型、无障碍与响应式准则清单，交给阶段 2 筛选。不要把数据库结果原样堆给 用户，挑 1 个主方案讲清理由。

## 阶段 2：定方向（frontend-design）

输入：阶段 1 的候选 + 用户 的偏好（中性灰阶+单主色、去荧光/彩虹、等宽数字、电脑大屏限宽居中多列、手机单列）。
执行：读 `frontend-design/SKILL.md` 全文，按其原则定：视觉识别、字体层级、布局结构。拒绝模板默认（荧光绿大圆环、彩虹条、emoji 图标、胶囊满屏）。
输出：一句话方向 + 配色/字体/布局决定，写进构建要求，不单独请示 用户（除非方向分歧大）。

## 阶段 3：精修（de-ai-ui）

输入：已建页面或阶段 2 的方向。
执行：读 `de-ai-ui/SKILL.md` 全文，四步：8px 栅格定秩序 → 中性底色+单主色视觉降噪 → 线性图标/图表精修 → 文案提纯+等宽数字。新建页面前置四步约束，不先写模板稿再返工。
输出：改完的页面 + 自检（桌面大屏限宽居中、手机无溢出、深浅色都看）。

## 收尾

- 用户 明确说喜欢的取向，沉淀进 design-standard（`design-standard 技能目录`），下次阶段 2 直接用。
- 交付说明讲清走了哪几段、改了什么，不复述规范原文。

## 来源与许可

- ui-ux-pro-max：nextlevelbuilder/ui-ux-pro-max-skill，MIT，只装主技能。
- frontend-design：anthropics/skills，Apache 2.0。
- de-ai-ui：tinydesign-wq/chris-skills（吴哲轩Chris），MIT。
三段全文与数据库在本目录子文件夹内，旧独立目录已删除（用户 2026-12-24 要求）。

## 来源与许可证

本技能由三个开源技能合成，原文与数据保留在对应子目录：

- 阶段 1 选型：ui-ux-pro-max，来自 [nextlevelbuilder/ui-ux-pro-max-skill](https://github.com/nextlevelbuilder/ui-ux-pro-max-skill)，MIT 许可证。
- 阶段 2 定向：frontend-design，来自 [anthropics/skills](https://github.com/anthropics/skills)，Apache-2.0 许可证。
- 阶段 3 精修：de-ai-ui，来自 [tinydesign-wq/chris-skills](https://github.com/tinydesign-wq/chris-skills)，MIT 许可证。

合成编排层（本文件）为原创整合；各子目录内容版权归原作者，遵循各自许可证。
