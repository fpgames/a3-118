# Cindy 插件

[架构](../docs/ARCHITECTURE.md) · [机器怎么接入](../docs/DESIGN.md#机器) · [接口](../docs/API.md) · [程序架构](../docs/PROGRAM.md#插件和-web)

用户、工头和机器装的是同一个插件，登录后按身份做不同的事：

| 身份 | 插件做什么 | 现在 |
|---|---|---|
| 用户 | 显示 [web](../web/INDEX.md) 的界面 | 计划第 13 步 |
| 工头 | 收到新订单就开一个会话，把判断交回 Server | 计划第 8 步 |
| 机器 | 自检、收活、开会话或接着当时的会话，交结果和证据 | 能收一句话、开会话、交回答和文件 |

| 模块 | 从哪看起 |
|---|---|
| `src/cindy` | `cindy.ts`，要用到 Cindy 的哪些能力。`real.ts`，唯一真的调用 Cindy 的地方 |
| `src/link` | `link.ts`，连 Server、心跳、断线重连 |
| `src/roles` | `machine.ts`，机器收活到交结果。`hand-in.ts`，会话交文件用的两个工具 |
| `src/settings` | 设置页，填 Server 地址和口令 |
| `src/generated` | 从 Server 生成的类型，不手改 |

Server 说没交齐，或者说明里有不能公开的内容，插件就在同一个会话里催它改，最多两次。

插件在本机只记「哪个执行编号对应哪个会话」。回答留在会话里，交的时候再读，所以断网和重启都不会丢。

工厂开的会话用「自动审批」，不然它写文件时会停下来等人点。文件由会话直接传到存储，插件只换链接，不碰内容。

## 装到自己的 Cindy

需要 Cindy 0.1.214 或更新。`npm ci && npm run build`，插件在 `plugin/dist`。让 Cindy 安装这个目录，再到插件详情页填 Server 地址和口令。地址只能是带 HTTPS 的域名。口令要人自己粘贴，Cindy 不让 Agent 填密码框。

写之前读完[编码规范](../docs/CODE.md)，改完运行 `npm run check:web`。

插件不决定下一步做什么，那归 [server](../server/INDEX.md)。
