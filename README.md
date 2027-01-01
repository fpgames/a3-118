![A3-118](docs/images/cover.png)

# A3-118

**一间 Agent 工厂。** 你下单，它按标准流水线做出来给你看。你提意见，它接着改，直到你满意。

An agent factory: place an order, get it built on a standard pipeline, and keep refining until it is right.

> 正在按[计划](docs/plan/foundation.md)一步一步做。现在能登录、下单、看着流水线走完，还没有接过真实项目。

## 怎么运转

1. **下单。** 写清要做什么、不做什么、怎么算做好。
2. **先看一遍。** 工头看有没有重复和冲突，也能帮着选流水线。
3. **执行。** 装了 [Cindy](https://github.com/makecindy/cindy) 的机器照流水线一步一步做，需要你看的时候停下来等你。

![一张订单怎么走](docs/images/order.png)

做什么业务，由你配的流水线决定。工厂只保证四件事：不重复、不冲突、稳定、可查。

**一切以你项目的 GitHub 仓库为准。** 下单就有 Issue，开工就有关联的草稿 PR，做完了 PR 才转正。每一步的结果和执行记录也都写在里面。给工厂配上项目仓库和只能操作它的 PAT，它就能开工。

![A3-118 架构](docs/images/architecture.png)

## 项目结构

| 目录 | 说明 | 从哪一步开始 |
|---|---|---|
| [`docs/`](docs) | 产品哲学、架构、设计和计划 | 已有 |
| [`server/`](server/INDEX.md) | 收订单、派机器，把过程写进 GitHub。Rust | 第 1 步 |
| [`plugin/`](plugin/INDEX.md) | Cindy 插件，用户、工头和机器装同一个。TypeScript | 第 1 步 |
| [`tools/`](tools/INDEX.md) | 检查和生成工具 | 第 1 步 |
| [`pipelines/`](pipelines/INDEX.md) | 流水线的例子 | 第 4 步 |
| [`deploy/`](deploy/INDEX.md) | Docker 部署和更新 | 第 10 步 |
| [`web/`](web/INDEX.md) | 界面，插件和浏览器共用。TypeScript | 第 4 步 |

每一步做什么、做到什么算完，见[计划](docs/plan/foundation.md)。

## 文档

| 想知道什么 | 看这里 |
|---|---|
| 这是什么产品，为什么这样做 | [产品原则](docs/factory/product.md) |
| 由哪几部分组成 | [总览](docs/factory/overview.md) |
| 一张订单从头到尾怎么走 | [订单](docs/factory/orders.md)、[流水线](docs/factory/pipelines.md) |
| 怎么部署，怎么接机器 | [配置](docs/factory/config.md)、[机器](docs/factory/machines.md) |
| 怎么自己做界面 | [接口](docs/factory/api.md) |
| 程序怎么搭，代码怎么写 | [技术](docs/tech/INDEX.md) |
| 先做什么，后做什么 | [计划](docs/plan/INDEX.md) |

## 参与开发

先读 [AGENTS.md](AGENTS.md)，人和 Agent 看的是同一份。里面有项目地图，以及开发、测试和提 PR 的做法。临时文件放在 `artifacts/`，不提交。

## 名字的由来

A3-118 是我们以前一起干活的门牌号。现在干活的换成了一群 Agent，门牌号留着，做个纪念。

## 致谢

「一个协调者、默认安静、结束一轮不等于做完」这些想法，受 [Claude Project: Harness 设计的巅峰](https://ludamn.com/writing/claude-project-harness/) 启发。

## 许可证

[MIT](LICENSE)。头图里的角色和插画不在 MIT 授权范围内，版权归原作者所有，请不要单独取用。
