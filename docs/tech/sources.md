# 来源与取舍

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
