# 接口

所有人都只通过 Server 的接口联系。插件和浏览器用的是同一套，没有后门，你也可以照着做自己的界面。

普通请求用 HTTP 和 JSON，实时进度用一条持续的事件流。这里定能做什么和要守的规矩，字段以 [`server/crates/protocol`](../server/crates/protocol/src/lib.rs) 为准。

现在能用的有五个：`GET /v1/work`、`POST /v1/runs/{id}/result`、`GET /v1/runs/{id}`、`GET /v1/machines`，还有命令行用的 `POST /v1/admin/say`，对一台机器说一句话。

## 界面用的

| 想做的事 | 接口 |
|---|---|
| 我是谁，能做什么 | `GET /v1/me` |
| 有哪些项目和流水线 | `GET /v1/projects` |
| 订单列表，按人、项目、状态筛选 | `GET /v1/orders` |
| 一张订单和它的每一版 | `GET /v1/orders/{id}` |
| 一张订单的执行记录 | `GET /v1/orders/{id}/records` |
| 用执行编号查机器、会话和原始输出 | `GET /v1/runs/{id}` |
| 看一份产物，得到一个临时链接 | `GET /v1/runs/{id}/files/{number}` |
| 每台机器在做什么 | `GET /v1/machines` |
| 实时进度 | `GET /v1/events` |
| 检查规格，并找出相关的老订单，不下单 | `POST /v1/orders/check` |
| 下单，可以关联老订单，选接着当时的会话还是新开 | `POST /v1/orders` |
| 补充内容 | `POST /v1/orders/{id}/answers` |
| 提意见 | `POST /v1/orders/{id}/feedback` |
| 满意，往下走 | `POST /v1/orders/{id}/approve` |
| 撤销 | `POST /v1/orders/{id}/cancel` |
| 管理工作仓库和 PAT、机器、成员，清理会话和原始输出。PAT 只能写入，读不回来 | `/v1/admin/...` |

## 工头和机器用的

| 想做的事 | 接口 |
|---|---|
| 工头交接单结果：流水线和理由，或者要问的问题 | `POST /v1/orders/{id}/route` |
| 机器用接入码加入，交自检结果 | `POST /v1/machines/join` |
| 等派给自己的活 | `GET /v1/work` |
| 报告还在做 | `POST /v1/runs/{id}/alive` |
| 报上要交的文件，换临时的上传链接 | `POST /v1/runs/{id}/files` |
| 传完了，请 Server 去核对 | `POST /v1/runs/{id}/files/stored` |
| 交结果 | `POST /v1/runs/{id}/result` |

## 规矩

- **以 GitHub 为准。** 订单和进度都能在工作仓库里找到出处，订单编号就是 Issue 编号。不能公开的内容只有登录的成员查得到。
- **界面不用算权限。** 每张订单都带着当前这个人能做的操作，照着显示。
- **重复发不会出事。** 每次操作带一个编号，同样的编号只生效一次。
- **不会悄悄覆盖。** 操作时带上看到的版本，订单已经变了就拒绝。
- **锁过期就不收。** 执行编号就是锁。机器交结果时带着它，已经被收回的不算。
- **断线能补上。** 界面重连时带上最后一个事件的编号，漏掉的会补发。机器重连时，没做完的活全部重发。
- **只加不改。** `v1` 里不改名、不删除。必须改时出 `v2`，两版同时保留一段时间。
