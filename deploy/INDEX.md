# 部署

[怎么部署和更新](../docs/tech/deploy.md)

这里放 Docker 镜像的做法。Server 和 Web 在同一个镜像里，工头和机器不进 Docker。安装、更新、备份和退回的命令是[计划](../docs/plan/foundation.md)第 10 步。

| 文件 | 做什么 |
|---|---|
| [Dockerfile](Dockerfile) | 打镜像，里面有 Server、界面和推代码用的 git |
| [compose.yaml](compose.yaml) | 在主机上跑起来的例子 |
| [compatibility.json](compatibility.json) | 插件通讯协议和存储格式的兼容代号，不兼容时分别增加对应的数字。数据库迁移目录另行核对 |
| [.env.example](.env.example) | 要填的环境变量。复制成 `.env` 再填，`.env` 不提交 |
| [nginx.conf](nginx.conf) | 前面用 nginx 接 HTTPS 时的例子。事件流和 `/git/` 要关掉缓冲，交代码的地址要放宽大小，`/v1/admin/` 不对外。`/git/` 的地址里带着机器的凭据，不记访问日志 |

~~~sh
docker build -f deploy/Dockerfile -t a3-118-server .
docker compose --env-file .env -f deploy/compose.yaml up -d
docker compose -f deploy/compose.yaml exec server a3-118 machines
~~~

变量的意思见[配置](../docs/factory/config.md)。数据库用现成的 Postgres，和 Server 放在同一个 Docker 网络里就行，不用对外开放。真实的主机地址和密钥不放在仓库里，只放例子。
