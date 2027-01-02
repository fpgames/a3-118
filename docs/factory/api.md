# 接口

所有人都只通过 Server 的接口联系。插件和浏览器用的是同一套，没有后门，你也可以照着做自己的界面。

普通请求用 HTTP 和 JSON，实时进度用一条持续的事件流。这里定能做什么和要守的规矩，字段以 [`server/crates/protocol`](../../server/crates/protocol/src/lib.rs) 为准。

## 界面用的

| 想做的事 | 接口 |
|---|---|
| 用 GitHub 账号登录、退出 | `GET /login`、`POST /logout` |
| 我是谁，是不是项目的管理员、工厂的主人 | `GET /v1/me` |
| 工厂装到哪一步了，装好了是 `done` | `GET /v1/install` |
| 安装：填安装码，用以前用过的 GitHub App、用别的已经有的、新建一个，确认当主人 | `POST /v1/install/code`、`/reuse`、`/existing`、`/app`、`/owner` |
| 主人看工厂的设置、换存储、改信得过的大文件服务 | `GET /v1/house`、`PUT /v1/house/files`、`PUT /v1/house/lfs` |
| 主人绑定验证码，要一个新的、填 6 位确认 | `POST`、`PUT /v1/house/digits` |
| 主人[重置工厂](config.md#重置)，要带「重置」两个字和 6 位验证码，回新的安装码 | `POST /v1/house/reset` |
| 我能看的项目，各自有几张在做、几张等人 | `GET /v1/projects` |
| 加一个项目、移除一个 | `POST /v1/projects`、`DELETE /v1/projects/{主人}/{仓库}` |
| 我能加的项目，和去 GitHub 上勾选的地址 | `GET /v1/choices` |
| 加之前先看一个项目里有没有流水线 | `GET /v1/choices/{主人}/{仓库}` |
| 给项目用哪几台机器，各接哪些流水线 | `PUT /v1/projects/{主人}/{仓库}/machines` |
| 工作仓库和它的流水线，配置写错时错在哪 | `GET /v1/shop` |
| 看所有订单、看一张 | `GET /v1/orders`、`GET /v1/orders/{id}` |
| 一张订单从头到尾发生过什么 | `GET /v1/orders/{id}/events` |
| 所有订单的变化，发生一个推一个 | `GET /v1/events` |
| 下单 | `POST /v1/orders` |
| 操作一张订单：满意、退回、重试、回答、说一句、直接开工、转给老单、暂停、继续、撤销、合并 | `POST /v1/orders/{id}/commands` |
| 打开一份产物，会跳到一个临时链接 | `GET /v1/runs/{id}/files/{number}/open` |
| 用执行编号查机器和会话，只有管理员能看 | `GET /v1/runs/{id}` |
| 每台机器在不在线、在做什么、怎么设置的 | `GET /v1/machines` |
| 工厂主人看所有机器的在办订单和网络情况 | `GET /v1/topology` |
| 哪些新电脑在等着接入，各自的短号 | `GET /v1/knocks` |
| 同意接入并起名字，或者不要 | `POST`、`DELETE /v1/knocks/{number}` |
| 把刚才不要的、还在敲门的找回来 | `POST /v1/knocks` |
| 一个人或组织的 GitHub 头像，工厂去取，存一天 | `GET /v1/faces/{用户名}` |
| 自己写程序接入：加机器、换接入码，回一个只给一次的接入码 | `POST /v1/machines`、`POST /v1/machines/{name}/code` |
| 改机器的设置、移除 | `PUT`、`DELETE /v1/machines/{name}` |
| 再查一次机器缺不缺这个项目要的东西 | `POST /v1/machines/{name}/check` |
| 那台电脑上有哪些模型，现问现答 | `GET /v1/machines/{name}/models` |
| 流水线的全文、每一步选的模型、没生效的改动 | `GET /v1/workshop` |
| 项目管理员设置正式 PR 评审和自动合并授权 | `PUT /v1/workshop/review` |
| 项目管理员查看分配给本项目的机器提供的模型，去掉收藏和最近使用记录 | `GET /v1/workshop/machines/{machine}/models` |
| 项目管理员保存两类会话的设置 | `PUT /v1/workshop/sessions` |
| 给一步选模型 | `PUT /v1/workshop/models` |
| 存一条流水线、删一条，都是开一个 PR | `POST /v1/workshop/pipelines`、`DELETE /v1/workshop/pipelines/{id}` |
| 让改动生效、不要了 | `POST`、`DELETE /v1/workshop/proposals/{number}` |
| 仓库里有哪些 Skill、看一个的全文 | `GET /v1/workshop/skills`、`GET /v1/workshop/skills/{name}` |

用 `GET /v1/workshop` 的 `sessions` 读取会话配置。保存时带原 `revision`、`development` 和 `review`，两组各有 `model`（含思考强度，可为空）和 `permission`（`ask`、`auto`、`bypassPermissions`）。Server 记录操作者并拒绝旧版本。模型清单的 `permissions` 表示接单插件可以为该模型请求的权限。空数组表示主机不支持自选，省略表示没有具体清单。新订单保留此时的配置。只有工厂主人能在机器设置中打开 `full_access`，默认关闭。详见[项目的会话设置](machines.md#项目的会话设置)。

项目管理员先从 `GET /v1/workshop` 读取 `review`，保存时带上看到的 `revision`、`enabled`、`skill` 和 `auto_merge`。操作者由 Server 认定。设置已被别人改过时返回冲突，刷新后再保存。订单转正后看 `review` 中的状态、检查、下一步、版本和报告。评审任务带 `review: true`，只接受绑定的新会话交回 `answered`。详见[正式 PR 评审](review.md)。

**工厂里有几个项目时，路径里要写明是哪个：** 把 `/v1/orders` 写成 `/v1/projects/{主人}/{仓库}/orders`，流水线、事件和机器也一样。没写会收到 `which_project`。只有一个项目时可以不写。

流水线的改动只有这个项目的管理员能用，加项目和管机器只有[工厂的主人](overview.md#身份)能用，别人会收到 `admin_only`。没有权限的项目一律回 `not_allowed`，不说它在不在。

浏览器登录后带着签名的 Cookie。命令行和自己写的程序带上管理口令，写成 `Authorization: Bearer 口令`。

## 机器用的

| 想做的事 | 接口 |
|---|---|
| 新电脑敲门，回一个短号。带的密钥是自己生成的，`a3k_` 加 64 位十六进制 | `POST /v1/knock` |
| 等派给自己的活，报上插件的版本 | `GET /v1/work` |
| 拉项目的代码，地址在报到时给，只能拉 | `/git/…` |
| 说一声项目准备得怎样 | `POST /v1/project?repo={主人}/{仓库}` |
| 工厂问有哪些模型，交回去 | `POST /v1/looks/{id}` |
| 收到 `probe` 后用本机凭据回传编号 | `POST /v1/probes/{token}` |
| 开好会话了，报上编号 | `POST /v1/runs/{id}/session` |
| 会话弹出了卡片在等人，或者有人点掉了 | `POST /v1/runs/{id}/prompt` |
| 会话有事要下单的人定，交上问题和能选的做法 | `POST /v1/runs/{id}/question` |
| 答案送到会话里了 | `POST /v1/runs/{id}/replies/{number}` |
| 收到 `remark`，把插的话递进会话了 | `POST /v1/runs/{id}/remarks/{number}` |
| 合并了的单子，工作目录清掉了 | `POST /v1/runs/{id}/tidied` |
| 前面的节点交过什么，换成临时的下载链接 | `POST /v1/runs/{id}/inputs` |
| 报上要交的文件，换临时的上传链接 | `POST /v1/runs/{id}/files` |
| 传完了，请 Server 去核对 | `POST /v1/runs/{id}/files/stored` |
| 交代码包，由 Server 推到这张单的分支 | `POST /v1/runs/{id}/code` |
| 交结论 | `POST /v1/runs/{id}/result` |

有人说过话、会话还没看到时，交「做好了」会收到 409，`message` 里是那些话。照着做完再交一次就收。

下单时不写 `pipeline`，就由工头来定。没有工头会收到 `bad_request`。

`POST /v1/admin/say` 对一台机器说一句话，只给命令行用。

## 事件

每一次变化都是一个事件，按顺序编号，存下来。界面、以后的通知和工头，都是来听事件、发操作的一方，工厂不用为它们改。

- 按订单编号能拿到现状和全部事件，之后每变一次推一条，断线后从上次的编号接着补。
- 操作也是事件，写明是谁做的。同一个操作重复发只算一次。
- 事件里没有机器和会话以外的秘密，但只有登录的人能听。写进 GitHub 的另有一道检查。

## 听事件

每个变化都有一个编号，从小到大，不会重复：

~~~text
event: news
id: 42
data: {"seq":42,"order":7,"at_ms":1767225600000,"news":{"kind":"stopped","step":"check","reason":"…"}}
~~~

| `kind` | 发生了什么 |
|---|---|
| `placed` `pull_opened` | 下单了，草稿 PR 开好了 |
| `queued` `started` | 轮到一个节点，有机器开始做 |
| `delivered` | 交了结论：`passed` `rejected` `blocked` |
| `returned` | 退回到前面的节点 |
| `asking` `stopped` | 等人看，停下来等人处理 |
| `questioned` | 会话有事想问 |
| `looked` `released` | 工头看完了，等的那张单合并了 |
| `commanded` | 有人操作了 |
| `review` | 正式 PR 评审、CI 和合并条件变化 |
| `finished` `merged` `cancelled` | 做完、合并、撤销 |

- 重连时带上最后一个编号，写在 `Last-Event-ID` 或 `?after=` 里，漏掉的会补发。
- 收到 `reset`，说明中间缺得太多，或者机器、模型、流水线变了。把手上的全部重新取一遍。
- 不认识的 `kind` 跳过就行，以后会加新的。

## 提前提醒插件升级

主机上的 `a3-118 machines --prepare-plugin 0.16.0` 用管理口令向 `PUT /v1/admin/plugin-update` 提交 JSON 字符串形式的最低版本，再读回所有机器的版本、在线状态和是否需要核对。管理接口不向公网开放，机器不能发预告。预告只在内存里保留 35 分钟，不影响派活。

机器事件流里的 `plugin_update` 含 `minimum` 和 `required`。预告的 `required` 为假，最低版本是空字符串表示预告到期。已低于运行中 Server 的硬性要求时只返回 `required` 为真的升级事件，不建立接单会话。旧版插件可以忽略不认识的事件。

## 叫机器更新插件

`GET /v1/work` 带上 `renews`，说明这个插件会不会自己更新：`itself` 会，`asks` 是新版要人去那台电脑确认。不带就是不会。

轮到 `itself` 的机器时，Server 发 `renew`，内容是空的。插件断开连接，更新，再连回来。从发出到重新连上，不会派活给它。规则见[插件自己更新](machines.md#插件自己更新)。

机器列表里的 `renewal` 说它到哪一步：`next` 做完手上的就更新，`going` 正在更新，`stuck` 没连回来，`asks` 等人确认，`failing` 试了几次没成。

## 看机器在做什么、网络怎样

`GET /v1/topology` 返回机器列表，每台机器的 `doing` 列出正在执行的项目、订单、步骤、起始时间和是否等人。`network` 里有这次 Server 启动后重连的次数 `reconnects`，有记录时还会给出最近断线时间 `disconnected_at_ms` 和通讯往返毫秒数 `round_trip_ms`。

有人查看时，Server 沿派活连接发出 `probe`，数据是一个 JSON 字符串。插件把编号放到回执路径里，收到 204 即可。耗时从发出探测到收到回执，包含队列、网络和插件处理时间。每台机器 15 秒内最多探测一次，队列繁忙时跳过。断线、换连接或样本超过 30 秒就不再显示。旧插件可以忽略这个事件。

## 网络拥堵时

- 普通请求在主循环入口排满时返回 HTTP 503、错误码 `full` 和 `Retry-After: 1`。至少等一秒再试，沿用原来的操作编号。已经推到仓库的代码仍等主循环收下记录。
- 机器断线后随机等待半秒到一秒再连，每次失败把等待区间翻倍，最多等 30 秒。收到 503 时从一到两秒开始。收到报到确认后重新计数。
- 派活或撤回送不进机器的队列时，Server 关闭这条连接，停发积压的指令。机器重连后按最新的执行编号清单核对，取消已撤回的活，接着做还在清单里的活。

## 规矩

- **以 GitHub 为准。** 订单和进度都能在工作仓库里找到出处，订单编号就是 Issue 编号。不能公开的内容只有登录的成员查得到。
- **界面不用算权限。** 每张订单都带着当前这个人能做的操作，照着显示。
- **重复发不会出事。** 每次操作带一个编号，同样的编号只生效一次。下单等 Issue 建好才回复，没等到就带着同一个编号再发一次。
- **不能做的就拒绝。** 订单已经往前走了，再点「重试」会回一句为什么不行。
- **锁过期就不收。** 执行编号就是锁。机器交结果时带着它，已经被收回的不算。
- **断线能补上。** 界面重连时带上最后一个事件的编号，漏掉的会补发。机器重连时，没做完的活和没送到的答案全部重发。
- **只加不改。** `v1` 里不改名、不删除。必须改时出 `v2`，两版同时保留一段时间。
