# Server

[工厂的文档](../docs/factory/INDEX.md) · [技术文档](../docs/tech/INDEX.md)

订单收不收、下一步是什么、派给哪台机器、谁有权限，都在这里决定。读写 GitHub 也只在这里。

一个工厂能管多个项目，机器大家共用。照各自工作仓库里配的流水线，一个节点一个节点派给机器，把结果写回 GitHub，PR 转正。每个变化都是一个事件，界面和别的程序都听它。

配了数据库就记在 Postgres 里，重启后接着等机器交。没配就从工作仓库读回订单，正在做的节点会重新派一次。

| 模块 | 从哪看起 |
|---|---|
| `crates/core` | `works.rs`，几个项目怎么共用机器。`renew.rs`，轮到哪台机器更新插件。`factory.rs`，一个项目里派活和收结果的规矩。`orders.rs`，一张订单怎么往下走。`review.rs`，正式 PR 的评审和合并授权。`look.rs` 和 `orders/gaze.rs`，工头看什么、怎么读它的结论。`pipeline.rs`，流水线怎么写、错在哪、怎么改。`machine.rs`，机器设置、模型和会话权限。`news.rs`，有哪些事件。只是计算 |
| `crates/store` | `lib.rs`，存和取。`migrations/`，表的样子 |
| `crates/github` | `workspace.rs`，读写工作仓库。`review.rs` 和 `review/gate.rs`，核对正式 PR、发评审意见、查 CI 和合并条件。`workshop.rs`，把流水线的改动开成 PR、合并。`mirror.rs`，替机器拉代码。`warehouse.rs`，替机器和 Git LFS 的存储打交道。`depot.rs`，查机器交来的代码，推到订单的分支。`seal.rs`，签名。`public.rs`，拦下不能公开的内容。`door.rs`，用 GitHub 登录。`app.rs`，新建 GitHub App。`safe.rs`，加密。`keyring.rs`，向 GitHub 要临时钥匙。`wallet.rs`，存登录凭据，替下单的人写。`faces.rs`，取头像 |
| `crates/files` | `storage.rs`，给对象存储签临时链接、核对传到没有。`config.rs`，存储怎么配 |
| `crates/protocol` | `lib.rs`，和插件往来的全部类型。改完运行 `npm run types` |
| `crates/gateway` | `transport.rs`，通讯接口和默认的 HTTP + SSE 实现。 `routes.rs`，接口。`access.rs`，认出机器和管理口令。`code.rs`，拉代码和推代码的入口。`login.rs`，认出登录的人。`install.rs`，还没装好时的接口。`house.rs`，设置和重置的接口。`knocks.rs`，等着接入的电脑 |
| `crates/app` | `premises.rs`，照数据库里的设置开门，重置或换设置后重新开。`install.rs`，一步步装好。`house.rs`，改设置、验证码和重置。`book.rs`，有哪些设置。`digits.rs`，6 位验证码。`serve.rs`，选择通讯实现。`engine.rs`，主循环。`network.rs`，按机器记录通讯往返耗时和重连。`supply.rs`，替每个项目拉代码和推代码。`clerk.rs`，排队写 GitHub，失败了重试。`feed.rs`，把事件发给在听的人。`main.rs`，命令行。`examples/demo.rs`，本机演示 |
| `crates/fake` | 测试用的假 GitHub 和假机器 |

## 跑起来

~~~sh
export A3_ADMIN_TOKEN=管理口令 A3_MACHINES=mac=机器口令
cargo run --manifest-path server/Cargo.toml -- serve
cargo run --manifest-path server/Cargo.toml -- machines
cargo run --manifest-path server/Cargo.toml -- say --machine mac "你好"
cargo run --manifest-path server/Cargo.toml -- say --machine mac --after 执行编号 "我上一句说了什么"
cargo run --manifest-path server/Cargo.toml -- say --machine mac --expect image,document "画一盏灯，写一份说明"
cargo run --manifest-path server/Cargo.toml -- files 执行编号
cargo run --manifest-path server/Cargo.toml -- order --title "画一盏灯" --want "一张台灯的图" --skip "不做动画" --done "看得出是灯" --pipeline 流水线编号
cargo run --manifest-path server/Cargo.toml -- orders 订单编号
cargo run --manifest-path server/Cargo.toml -- do 订单编号 retry --note "缺的补上了"
cargo run --manifest-path server/Cargo.toml -- reset
cargo run --manifest-path server/Cargo.toml -- rounds
~~~

测试要用数据库，`npm run test:server` 会用 Docker 起一个临时的，用完就是空的。

口令至少 32 个字符。接了数据库就在网页上[安装](../docs/factory/config.md#从零配一个工厂)，没接就把[设置](../docs/factory/config.md#工作仓库和密钥)写成环境变量。写之前按[技术索引](../docs/tech/INDEX.md)读完有关的几篇，改完运行 `npm run check:server`。

- 界面怎么显示 → [web](../web/INDEX.md)
- 在 Cindy 里开会话 → [plugin](../plugin/INDEX.md)
- 某一种活具体怎么做 → [pipelines](../pipelines/INDEX.md)
