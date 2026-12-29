# Cindy 插件

[架构](../docs/ARCHITECTURE.md) · [机器怎么接入](../docs/DESIGN.md#机器) · [接口](../docs/API.md)

用 TypeScript 写。还没有代码，从计划第 1 步开始。

用户、工头和机器装的是同一个插件，登录后按身份做不同的事：

| 身份 | 插件做什么 |
|---|---|
| 用户 | 显示 [web](../web/INDEX.md) 的界面 |
| 工头 | 收到新订单就开一个会话，把判断交回 Server |
| 机器 | 自检、收活、开会话或接着当时的会话，交结果和证据 |

模块怎么分见[程序架构](../docs/PROGRAM.md#插件和-web)，写之前读完[编码规范](../docs/CODE.md)。

插件不决定下一步做什么，那归 [server](../server/INDEX.md)。
