# Server

[架构](../docs/ARCHITECTURE.md) · [一张订单怎么走](../docs/DESIGN.md) · [接口](../docs/API.md) · [程序架构](../docs/PROGRAM.md#server-的模块)

订单收不收、下一步是什么、派给哪台机器、谁有权限，都在这里决定。读写 GitHub 也只在这里。

现在能收一张订单，在工作仓库里建 Issue、开草稿 PR，派给一台机器做，收齐文件，把结果写回去，PR 转正，见[计划](../docs/PLAN.md)第 3 步。一张订单只有一步，流水线是第 4 步。

没有数据库，状态都在内存里。重启后从工作仓库读回订单，已经写进 GitHub 的不重做，正在做的那一步会重新派一次。

| 模块 | 从哪看起 |
|---|---|
| `crates/core` | `factory.rs`，派活和收结果的规矩。`orders.rs`，一张订单怎么往下走。只是计算 |
| `crates/github` | `workspace.rs`，读写工作仓库。`seal.rs`，签名。`public.rs`，拦下不能公开的内容 |
| `crates/files` | `storage.rs`，给对象存储签临时链接、核对传到没有。`config.rs`，存储怎么配 |
| `crates/protocol` | `lib.rs`，和插件往来的全部类型。改完运行 `npm run types` |
| `crates/gateway` | `routes.rs`，接口。`access.rs`，认出是谁 |
| `crates/app` | `engine.rs`，主循环。`clerk.rs`，排队写 GitHub，失败了重试。`main.rs`，命令行 |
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
cargo run --manifest-path server/Cargo.toml -- order --title "画一盏灯" --want "一张台灯的图" --skip "不做动画" --done "看得出是灯" --expect image
cargo run --manifest-path server/Cargo.toml -- orders 订单编号
~~~

口令至少 32 个字符。要下单，先配[工作仓库](../docs/CONFIG.md#工作仓库和密钥)。要收文件，先配[产物存储](../docs/CONFIG.md#产物存储)。写之前读完[编码规范](../docs/CODE.md)，改完运行 `npm run check:server`。

- 界面怎么显示 → [web](../web/INDEX.md)
- 在 Cindy 里开会话 → [plugin](../plugin/INDEX.md)
- 某一种活具体怎么做 → [pipelines](../pipelines/INDEX.md)
