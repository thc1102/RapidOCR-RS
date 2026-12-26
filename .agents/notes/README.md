# Agent Notes

本目录记录持久的决策理由：问题、决定、真实的备选方案，以及取舍的代价与收益。它不拥有当前行为；当前行为在 [docs](../../docs/README.md)、模块 README、代码与测试中，事故证据在 postmortems 中（当前不存在）。

## Layout and discovery

路径携带元数据：`.agents/notes/{lifecycle}/{class}/YYYY-MM-DD-ascii-slug.md`。

- **Lifecycle：** `proposed/`、`implemented/`、`rejected/`、`archived/`。
- **Class：** `architecture`、`feature`、`bug-fix`、`simplification`、`process`、`testing`。
- 日期取主题**首次提出**的日期；slug 使用 ASCII kebab-case。

不维护手写的全局索引。路径、文件名与全文搜索就是检索面：按任务机制列出对应 lifecycle/class 目录，或用关键词搜索。Note 与当前文档之间用相对 Markdown 链接。

## Lifecycle

| Lifecycle | 何时放入 | 必填章节 |
|---|---|---|
| `proposed/` | 已提出但尚未实现 | `Problem`、`Proposal`、`Alternatives considered`、`Acceptance criteria`、`Risks` |
| `implemented/` | 决策已交付，且记录与实现事实保持同步 | `Problem`、`Decision`、`Alternatives considered`、`Consequences` |
| `rejected/` | 提议被拒绝，且记录仍能阻止可信的重复错误 | `Problem`、`Proposal`、`Alternatives considered` |
| `archived/` | 已交付但对未来指导价值低、具历史价值的决策；冻结 | 同 `implemented`，另加 `Archived: YYYY-MM-DD` |

`Status:` 行必须与目录一致：

- `Status: proposed`
- `Status: implemented`
- `Status: rejected — <一行原因>`
- `archived/` 保持 `Status: implemented`，并在其下紧跟 `Archived: YYYY-MM-DD`。

状态变化时移动 Note。`proposed/` 变为 `implemented/` 时，把 Proposal、验收标准与风险改写为现在时的 `Decision` 与 `Consequences`。`implemented/` 中不得残留计划或验收清单。`archived/` 不再作为现行权威。

## When to write or update

- 仅在持久决策的理由无法从代码、测试或当前文档直接读出时新增 Note。
- 当机制仍有效但 Note 中的路径、符号、默认值或机制变化时，在同一变更中更新 `implemented` Note，保持原决策不变。
- 推翻决策时新建 Note 并交叉链接，不把旧 Note 改写成相反结论。
- 机械修改、局部表现调整、常规重构或对当前文档的复述不建 Note。没有合适的持久决策时，零 Note 合法。
- 仅当 `rejected/` Note 仍能阻止有意义的重复错误时保留；否则删除。只有低未来指导价值的已交付决策才归档。

## Format

结构标记保持英文；正文使用项目语言。所有状态都必须有非空的 `## Alternatives considered`，只记录真实考虑过的备选；当时未记录时明确写“当时未记录，未事后重构”，不要编造。每条备选要说明它为何落选。

```markdown
# Agent Note: <title>

Status: <proposed|implemented|rejected — reason>

## Problem

...

## Decision            (implemented/archived)
## Proposal            (proposed/rejected)

...

## Alternatives considered

...

## Consequences        (implemented/archived)
## Acceptance criteria (proposed)
## Risks               (proposed)
```

可在不改变必填章节的前提下补充事实性小节。

## Synchronization and retrieval

- 行为或所拥有的事实变化时，同时修改代码、当前状态文档与对应的 `implemented` Note。
- 当前状态文档不写决策理由，只链接到 Note。
- 按需读取：根 [AGENTS.md](../../AGENTS.md) -> 本文档或相关 docs owner -> 被改机制对应的 1–2 篇 Note。不要加载整个语料库。
