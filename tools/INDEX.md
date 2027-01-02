# 开发工具

每个工具一个目录，程序、说明和用例放在一起。

| 目录 | 做什么 | 拦下什么 |
|---|---|---|
| `docs/` | 文档检查 | 打不开的链接、写错的配置示例、索引里漏掉的模块、文档和 Skill |
| `public/` | 公开检查 | 密钥、本机路径、真实的 IP 地址、内网域名 |
| `comments/` | 注释检查 | 代码里的注释 |
| `release/` | `run.ts` 查插件的版本号，`publish.ts` 发布新版，`market.ts` 把它放进插件市场 | 改了插件却没改版本号，装过的人收不到 |
| `update/` | `compat.ts` 交叉验证前后两版插件与 Server，`run.ts` 负责[主机更新](../deploy/update.md)和退回，`notice.ts` 核对通知内容 | 未发布正式插件、机器版本不满足、版本不兼容、备份失败、主线变化、原本在线的机器没连回来 |
| `types/` | 从 Server 生成 TypeScript 类型 | 两边对不上 |
| `db/` | 用 Docker 起一个测试用的 Postgres，更新 `server/.sqlx` | 写错的 SQL |

`npm ci` 之后，提交前运行 `npm run check`，它跑完全部检查和测试。PR 上跑的是同一套。

不能公开的词，比如真实的项目名和机器名，一行一个写进 `artifacts/private-words.txt`。这个文件不提交，公开检查会照着拦。
