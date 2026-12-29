# A3-118

一间 Agent 工厂。Server 用 Rust，插件和 Web 用 TypeScript。做到哪一步看[计划](docs/PLAN.md)。提交前运行 `npm run check`。

## 基本原则

- Code is truth. No comments in code.
- First principles. 每条设计都要能从[第一性原理](docs/PHILOSOPHY.md#第一性原理)推出来，推不出来的先不做。
- Shift left. 能让编译器和检查拦下的，不留到测试。能在测试拦下的，不留给用户。
- 换个项目会不会不一样？会，就写进流水线。不会，才归工厂。
- 本仓库是公开的。工作仓库的项目名、机器名、成员、地址和密钥都不写进来，例子用编的。

## 项目地图

先读最相关的一页索引，再追到具体文件。入口变了就更新索引。

- [docs/](docs/ARCHITECTURE.md) 产品是什么：架构，还有[产品哲学](docs/PHILOSOPHY.md)、[设计](docs/DESIGN.md)、[配置](docs/CONFIG.md)、[接口](docs/API.md)和[计划](docs/PLAN.md)
- [docs/PROGRAM.md](docs/PROGRAM.md) 程序怎么搭：模块、依赖、数据怎么流。[docs/CODE.md](docs/CODE.md) 代码怎么写：Rust、TypeScript 和数据库
- [server/](server/INDEX.md) 收订单、派机器、守住四个保证、读写 GitHub
- [plugin/](plugin/INDEX.md) 装在每台 Cindy 上，收活、开会话、交结果
- [web/](web/INDEX.md) 界面，插件里和浏览器里共用
- [pipelines/](pipelines/INDEX.md) 自带的流水线和它用的 Skill
- [deploy/](deploy/INDEX.md) Docker 镜像、部署和更新
- [tools/](tools/INDEX.md) 检查和生成工具
- `artifacts/` 临时产物，不提交

## 工作入口

- 做功能、修问题、改接口或配置，读 [dev](.agents/skills/dev/SKILL.md)。
- 定测什么、改用例、下结论，读 [test](.agents/skills/test/SKILL.md)。
- 开工、提交、处理 PR 前，读 [pr](.agents/skills/pr/SKILL.md)。只通过 PR 合入 `main`。
