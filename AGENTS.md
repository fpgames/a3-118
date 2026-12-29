# A3-118

一间 Agent 工厂。现在是设计阶段，还没有代码。

## 基本原则

- Code is truth. No comments in code.
- First principles. 每条设计都要能从[第一性原理](docs/PHILOSOPHY.md#第一性原理)推出来，推不出来的先不做。
- 换个项目会不会不一样？会，就写进流水线。不会，才归工厂。
- 工作仓库，也就是工厂替它干活的那个项目，是唯一的事实依据。订单和进度都要能从那里读回来。
- 工厂写进工作仓库的都当作会公开，不能公开的只写执行编号，内容留在 Server。

## 项目地图

- [docs/PHILOSOPHY.md](docs/PHILOSOPHY.md) 产品是什么，拿不准时怎么取舍
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) 由哪几部分组成，工厂保证什么
- [docs/DESIGN.md](docs/DESIGN.md) 一张订单从头到尾怎么走
- [docs/CONFIG.md](docs/CONFIG.md) 流水线和机器怎么配
- [docs/API.md](docs/API.md) Server 的接口
- [docs/PLAN.md](docs/PLAN.md) 先做什么，做到哪一步

`server/`、`web/`、`plugin/`、`pipelines/` 还没建。建的时候在这里加上入口。

## 怎么干活

1. 开工先看计划，一次只做一步。
2. 每一步先调研、出方案，确认后再动手。
3. 做完按计划里的标准验收，在同一个 PR 里更新状态。没测的写没测。
4. 只通过 PR 合入 `main`。
5. 文档写短。同一件事只写在一处，别处用链接。文字和图不一致时以文字为准。
6. 临时产物放 `artifacts/`，不提交。

## 本仓库是公开的

这里只放工厂自己的代码，谁都能看到。工作仓库的项目名、机器名、成员、地址和密钥都不能写进来，例子用编的。
