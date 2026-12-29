# 部署

[怎么部署和更新](../docs/ARCHITECTURE.md#用什么写怎么部署)

这里放 Docker 镜像的做法。只管 Server 和 Web，工头和机器不进 Docker。安装、更新、备份和退回的命令是[计划](../docs/PLAN.md)第 9 步。

| 文件 | 做什么 |
|---|---|
| [Dockerfile](Dockerfile) | 打 Server 的镜像 |
| [compose.yaml](compose.yaml) | 在主机上跑起来的例子 |
| [.env.example](.env.example) | 要填的环境变量。复制成 `.env` 再填，`.env` 不提交 |
| [nginx.conf](nginx.conf) | 前面用 nginx 接 HTTPS 时的例子。事件流要关掉缓冲 |

~~~sh
docker build -f deploy/Dockerfile -t a3-118-server .
docker compose --env-file .env -f deploy/compose.yaml up -d
docker compose -f deploy/compose.yaml exec server a3-118 machines
~~~

口令写在主机的 `.env` 里，变量见 [server](../server/INDEX.md#跑起来)。真实的主机地址和密钥不放在仓库里，只放例子。
