---
name: design-craft
description: >-
  统一设计技能，合成 ui-ux-pro-max（选型数据库）、frontend-design（审美方向）、de-ai-ui（去 AI 味精修）三段流水线。
  新建页面/空间/面板、重塑现有 UI、页面太廉价塑料感、选风格配色字体、做图表与响应式时触发。
  小改动只走精修段，新建走全流水线。
---

# design-craft 统一设计流水线

编排层，三段规范与数据库在本目录子文件夹，执行时按阶段读对应子目录：

| 阶段 | 原技能 | 位置 | 干什么 |
|---|---|---|---|
| 1 选型 | ui-ux-pro-max | `ui-ux-pro-max/` | 查本地设计数据库定风格/配色/字体/图表/无障碍/响应式 |
| 2 定方向 | frontend-design | `frontend-design/SKILL.md` | 审美观点：配色、字体、布局做有观点、不模板化的选择 |
| 3 精修 | de-ai-ui | `de-ai-ui/SKILL.md` | 四步去 AI 味：定秩序、做减法、精修图标图表、提纯文案排版 |

消融证据（见仓库 AUDIT.md）：面板类任务默认只加载阶段 3 即可，
阶段 1/2 按需加载，不要默认全量进上下文。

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
python3 ui-ux-pro-max/scripts/search.py "<产品类型/场景>" --design-system
python3 ui-ux-pro-max/scripts/search.py "<关键词>" --domain style|color|typography|chart|ux
```

输出：风格、配色、字体搭配、图表类型、无障碍与响应式准则清单，交给阶段 2 筛选。挑 1 个主方案讲清理由，不要原样堆数据库结果。

## 阶段 2：定方向（frontend-design）

输入：阶段 1 的候选 + 用户偏好（中性灰阶+单主色、去荧光/彩虹、等宽数字、电脑大屏限宽居中多列、手机单列）。
执行：读 `frontend-design/SKILL.md` 全文，定视觉识别、字体层级、布局结构。拒绝模板默认（荧光绿大圆环、彩虹条、emoji 图标、胶囊满屏）。
输出：一句话方向 + 配色/字体/布局决定。

## 阶段 3：精修（de-ai-ui）

输入：已建页面或阶段 2 的方向。
执行：读 `de-ai-ui/SKILL.md` 全文，四步：8px 栅格定秩序 → 中性底色+单主色视觉降噪 → 线性图标/图表精修 → 文案提纯+等宽数字。做面板/数据页时另读 `de-ai-ui/references/layout-and-density.md`（密度分档、后台布局三选一、亲密性倍数）。涉及转场动画时读 `de-ai-ui/references/motion-transitions.md`（共享元素、模态景深、数字滚动的因果编排），动画参数查 ui-ux-pro-max 的 motion.csv。
输出：改完的页面 + 自检（桌面大屏限宽居中、手机无溢出、深浅色都看）。
数值规则由仓库 `tools/check_skills.py` 机械检查，不靠文字提醒。

## 来源与许可证

合成编排层为原创整合；子目录内容版权归原作者：

- ui-ux-pro-max：[nextlevelbuilder/ui-ux-pro-max-skill](https://github.com/nextlevelbuilder/ui-ux-pro-max-skill)，MIT
- frontend-design：[anthropics/skills](https://github.com/anthropics/skills)，Apache-2.0
- de-ai-ui：[tinydesign-wq/chris-skills](https://github.com/tinydesign-wq/chris-skills)，MIT
- layout-and-density.md（de-ai-ui/references/ 内）：合并 [tinydesign-wq/typography-spacing-skill](https://github.com/tinydesign-wq/typography-spacing-skill)（MIT）与 [tinydesign-wq/dashboard-layout-skill](https://github.com/tinydesign-wq/dashboard-layout-skill)（无许可证，只吸收通用方法、自己的话重写）中本技能原本没有的内容，重复部分已删
- motion-transitions.md（de-ai-ui/references/ 内）：吴哲轩chris 两个 B站视频（BV1aWSFzhEeo、BV1PZCxzrEW4）的转场招式，自己的话重写，与 motion.csv 去重
