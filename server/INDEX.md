# Server

[架构](../docs/ARCHITECTURE.md) · [一张订单怎么走](../docs/DESIGN.md) · [接口](../docs/API.md)

用 Rust 写。还没有代码，从计划第 1 步开始。

订单收不收、下一步是什么、派给哪台机器、谁有权限，都在这里决定。读写 GitHub 也只在这里。

模块怎么分、一件事怎么流过程序，见[程序架构](../docs/PROGRAM.md#server-的模块)。写之前读完[编码规范](../docs/CODE.md)。

- 界面怎么显示 → [web](../web/INDEX.md)
- 在 Cindy 里开会话 → [plugin](../plugin/INDEX.md)
- 某一种活具体怎么做 → [pipelines](../pipelines/INDEX.md)
