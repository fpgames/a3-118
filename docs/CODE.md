# 编码规范

适用于 Rust 和 TypeScript 的全部代码。模块怎么分见[程序架构](PROGRAM.md)。

规则冲突时按这个顺序取舍：结果正确，断了能接上，容易读懂，跑得快。能由工具检查的不靠自觉。

## 设计哲学

- **规矩写成纯计算。** 同样的状态和事件，永远得出同样的结果。读时间、碰网络和磁盘都放在外面一层，所以规矩可以反复测，不用等、不花额度。
- **让错的状态写不出来。** 用枚举和专门的类型，不用一串真假值和字符串去拼。能让编译器拦下的，就不留到运行时。
- **进门时检查一次，里面放心用。** 外面来的数据先变成内部类型，变不成就拒绝。自己生成的配置和文件也算外面来的。
- **假设每一步都会做两遍，也会在任何一行被关掉。**
- **一份数据只有一个地方能改。**
- **什么都有上限。** 队列、重试、等待时间、一次读多少，都写明最大值。
- **重复两次再提取。** 出现第二个真实的用处，才抽成公共代码。不为以后可能用到的情况加选项。

## 共同的写法

- 不写注释。需要解释时先改名字、拆函数或补测试，设计理由写进文档。
- 名字写出含义和单位，如 `timeout_ms`。返回真假的读起来是一个问题，如 `is_ready`。
- 时间、随机数、GitHub、机器和 Cindy 都从外面传进来，测试时换成假的。
- 每次等外面的东西都要有超时。重试要隔开时间，越隔越久，到上限就停。
- 错误写明是哪张订单、哪一步、能不能重试。不吞掉，也不用默认值盖过去。
- 日志按字段写，带上执行编号。密钥、会话内容和本机路径不进日志。
- 加新依赖前说明为什么不自己写，确认许可证能和 MIT 一起用、还有人维护。
- 生成的文件放 `generated/`，不手改。

同一件事只用一个词：

| 说法 | 代码里 | 说法 | 代码里 |
|---|---|---|---|
| 订单 | `order` | 执行编号 | `run` |
| 流水线 | `pipeline` | 锁 | `lease` |
| 步骤 | `step` | 意见 | `feedback` |
| 工头 | `foreman` | 证据 | `evidence` |
| 机器 | `machine` | 工作仓库 | `workspace` |

## Rust

- 用 2024 版语法和固定版本的稳定版编译器。警告视为错误，格式交给 `cargo fmt`，写法交给 `clippy`。
- 禁止 `unsafe`。
- **编号各有各的类型，** 如 `OrderId`、`StepId`、`RunId`，不混用字符串和整数。
- **匹配状态时逐个写全，** 不写 `_`。加了新状态，编译器会指出所有要改的地方。
- **不用 `unwrap`。** 外面来的错误用 `Result` 往上报。确实不可能发生的用 `expect`，写明为什么不可能。
- **程序自己的错立刻停。** 不该出现的状态用 `assert!` 或 `unreachable!`，不变成普通错误往下传。
- 每个模块定义自己的错误枚举，只有 `app` 把它们汇总。
- 密钥用专门的类型包起来，打印出来只有星号。
- `core` 里没有 `async`。外层拿着锁时不等待别的东西。
- 不用全局可变状态。后台任务要有人管，关闭时能一起停下。
- 数字转换用 `try_from`，不用 `as`。按位置取元素用 `get`。
- 临时放过某条检查用 `#[expect]` 并写理由，不用 `#[allow]`。

## TypeScript

- 打开 `strict`、`noUncheckedIndexedAccess` 和 `exactOptionalPropertyTypes`。检查用 typescript-eslint 的 `strict-type-checked`，警告视为错误。
- **不用 `any`、`as` 和 `!`。** 不知道类型的写 `unknown`，检查过再用。
- **Server 来的数据也要在运行时检查一遍。** 类型是生成的，但版本可能对不上。不认识的字段忽略，缺了必需的就报错。
- **状态用带标签的联合类型，** 如 `{ kind: "running", since }`，分支写全，漏了编译不过。
- 每个 `Promise` 都要等待或处理，不能放着不管。
- 数据默认只读，要改就生成新的。
- 优先写函数，只有要管理连接这类有生命周期的东西才用类。
- 不用默认导出，不用 `enum`。

## 数据库

- **只有 `store` 写 SQL，** 一律用 `sqlx` 的宏，参数用占位符，不拼字符串。
- **SQL 在编译时就对着真的表检查。** 改了 SQL 或表，运行 `npm run db` 更新 `server/.sqlx`，一起提交。
- **一次提交写完一件事。** 状态、要做的事和事件放在同一个事务里，事务里不等网络。
- 提交等到真的写进磁盘才算，不为了快改 `synchronous_commit`。
- **让数据库也拦一道。** 操作编号唯一，一张订单同时只能有一个没做完的执行，都写成约束。
- 启动时先拿到整个库的锁，拿不到就不启动，所以不会有两个 Server 一起写。
- 时间存成 UTC 毫秒整数。列名写出单位。
- 改表结构只往前加编号递增的脚本，已经发布的不再改。启动时自动执行。
- 大文件不进数据库，放在对象存储，库里记名字、大小和校验值。

## 测试的写法

- 主要测 `core`：给一个状态和一串事件，看结果对不对。
- 再让程序随机生成事件，并在随机的位置关掉重开，检查四个保证一直成立。随机种子记下来，出错能原样重放。
- 用假的实现，不逐个模拟函数调用。假的机器会掉线、重复交、晚交，假的 GitHub 会断、会限流。
- 改了什么该测什么，见 [test](../.agents/skills/test/SKILL.md)。

## 来源与取舍

| 来源 | 采用 |
|---|---|
| [Microsoft Pragmatic Rust Guidelines](https://microsoft.github.io/rust-guidelines/) | 程序自己的错立刻停，外部调用都能换成假的，用 `#[expect]`，靠编译器帮 Agent 把关 |
| [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/) | 命名、类型和错误的习惯写法 |
| [Large Rust Workspaces](https://matklad.github.io/2021/08/22/large-rust-workspaces.html) | 包平铺在 `crates/`，根目录不放代码 |
| [TigerStyle](https://github.com/tigerbeetle/tigerbeetle/blob/main/docs/TIGER_STYLE.md) | 什么都有上限，错误全部处理，用断言守住不变的事 |
| [Functional Core, Imperative Shell](https://www.destroyallsoftware.com/screencasts/catalog/functional-core-imperative-shell) | 计算和读写分开 |
| [Parse, don't validate](https://lexi-lambda.github.io/blog/2019/11/05/parse-don-t-validate/) | 进门时变成内部类型 |
| [Transactional Outbox](https://microservices.io/patterns/data/transactional-outbox.html) | 状态和要做的事一次写完 |
| [Deterministic Simulation Testing](https://martinfowler.com/articles/deterministic-simulation-testing.html) | 随机事件、随机中断，能原样重放 |
| [Cloudflare 2025 年 11 月故障复盘](https://blog.cloudflare.com/18-november-2025-outage/) | 不用 `unwrap`，自己生成的文件也要检查 |
| [Google TypeScript Style Guide](https://google.github.io/styleguide/tsguide.html) | 不用 `any`、类型断言和默认导出 |
| [typescript-eslint](https://typescript-eslint.io/users/configs/) | `strict-type-checked` 规则 |
| [sqlx](https://github.com/launchbadge/sqlx) 和 [Postgres 的约束](https://www.postgresql.org/docs/17/ddl-constraints.html)、[咨询锁](https://www.postgresql.org/docs/17/explicit-locking.html#ADVISORY-LOCKS) | 编译时检查 SQL，数据库也拦一道，只让一个 Server 写 |

没有采用的：TigerStyle 不用外部依赖，也不在运行中申请内存，那是给数据库准备的，我们用不着。微软和谷歌都要求写文档注释，和本项目不写注释的原则冲突。
