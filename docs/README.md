# 文档

本目录拥有当前状态的项目知识：项目是什么、今天如何开发与交付。持久的决策理由在 [Agent Notes](../.agents/notes/README.md)；事故证据在 `docs/postmortems/`（当前不存在）。

## Owner map

| 事实 | Owner | 何时阅读 |
|---|---|---|
| 目的、范围、约束、非目标、接口、术语 | [project.md](project.md) | 开始工作或判断需求是否在范围内 |
| 环境前提、已验证命令、工作流、环境变量、发布 | [development.md](development.md) | 构建、测试或交付前 |
| 工程与设计规则 | [conventions.md](conventions.md) | 写代码或评审前 |
| 模块地图、职责边界、主流程、扩展点 | [architecture.md](architecture.md) | 改结构、依赖或公共行为前 |
| Sidecar 传输、请求/响应、错误码、版本 | [protocol.md](protocol.md) | 改 sidecar 协议或客户端前 |
| 本地传输实现：Unix Domain Socket 与 Windows Named Pipe、超时、权限/ACL、`--pipe-name` 默认名 | [src/transport.rs](../src/transport.rs)、[src/server/unix.rs](../src/server/unix.rs)、[src/server/windows.rs](../src/server/windows.rs) | 改连接、传输或安全边界前 |
| 模型文件命名、来源与校验政策 | [models/README.md](../models/README.md) | 改模型档位或模型下载前 |
| 用户向特性、快速开始、CLI 参数、默认值、性能观察、已知限制 | [README.md](../README.md) | 使用者入门或查运行时默认行为 |
| 为什么做出持久决策 | [Agent Notes](../.agents/notes/README.md) | 改相关机制前 |
| 第三方许可与声明 | [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) | 发布或许可证相关变更前 |
| 仓库许可证 | [LICENSE](../LICENSE) | 发布或许可证相关变更前 |
| 模型/ORT 获取、构建、校验、打包脚本 | [scripts/](../scripts/) | 复现构建或发布产物 |
| CI 流水线 | [.github/workflows/ci.yml](../.github/workflows/ci.yml) | 确认 CI 执行的命令与矩阵 |

生成的模型下载清单、依赖列表与测试清单由源码或脚本拥有，这里只提供入口，不手工复制。

## Placement

- 当前行为 -> 所属文档；为什么与放弃了什么 -> Agent Note；事故证据 -> postmortem；包/脚本局部契约 -> 对应 README 或脚本；生成数据 -> 生成器。
- 一个事实只有一个 owner，其他地方链接到该 owner。
- 先改 owner，再改指向它的链接。

## Authoring rules

- 用现在时描述当前状态；计划、迁移叙述和决策理由不写进本目录。
- 使用真实路径、符号、命令、默认值与版本；命令必须能在 manifest、Makefile、CI 或脚本中找到出处。
- 只写会改变决定的规则；通用建议删除，有执行方式的规则链接到对应配置或门禁。
- 文档间用相对 Markdown 链接指向当前文件，不写行号链接；不手工维护生成数据或源码拥有的事实清单。
- 段落和列表项各写成单个物理行，保留表格与代码块格式。

## Verification

改完项目文档或 Agent Note 后运行 `python3 .agents/tools/check_project_docs.py --full`。
