# TypeScript

- 打开 `strict`、`noUncheckedIndexedAccess` 和 `exactOptionalPropertyTypes`。检查用 typescript-eslint 的 `strict-type-checked`，警告视为错误。
- **不用 `any`、`as` 和 `!`。** 不知道类型的写 `unknown`，检查过再用。
- **Server 来的数据也要在运行时检查一遍。** 类型是生成的，但版本可能对不上。不认识的字段忽略，缺了必需的就报错。
- **状态用带标签的联合类型，** 如 `{ kind: "running", since }`，分支写全，漏了编译不过。
- 每个 `Promise` 都要等待或处理，不能放着不管。
- 数据默认只读，要改就生成新的。
- 优先写函数，只有要管理连接这类有生命周期的东西才用类。
- 不用默认导出，不用 `enum`。
