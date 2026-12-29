# 配置

| 放在哪 | 管什么 | 谁来改 |
|---|---|---|
| 工作仓库的 `a3-118.json` | 流水线 | 项目成员，走 PR |
| Server | 工作仓库和密钥、机器、成员和上限 | 管理员，在界面里改 |

- 项目没写的用自带的。同名的流水线整条替换。
- 权限和上限只听 Server 的，写在项目里不生效。
- 订单一直用开工时的那一版配置，中途改了只影响后面的。
- 写错了就指出哪一项、该怎么写，继续用上一版。

## 工作仓库和密钥

工作仓库就是工厂要替它干活的那个项目。配好以后，工厂只在这个仓库里干活。密钥用 GitHub 的 fine-grained PAT，只勾选这一个仓库：

| PAT | 给谁 | 权限 |
|---|---|---|
| 管理用 | Server | Issues、Pull requests、Contents 读写 |
| 干活用 | 机器 | Contents 读写，用来推代码分支 |

- Server 的 PAT 加密后存在数据目录里，解密用的钥匙单独放在主机上，不进镜像，也不和数据放在一起。机器的 PAT 存在系统自带的保险箱里。
- 填进去以后界面上看不到原文，也不写进仓库和日志。
- **主线要开保护，只能通过 PR 合入。** GitHub 的权限只能限到仓库，限不到分支。能推代码分支的 PAT，没有保护也能推主线。
- 快到期时提醒管理员换新的。
- 要做几个项目就配几个工作仓库，每个用自己的 PAT。

## 流水线

一条流水线就是一串步骤。步骤有两种：机器做的，写 `skills`。给人看的，写 `human`。

自带的只有「开发」：

~~~json
{
  "pipelines": {
    "dev": {
      "name": "开发",
      "when": "新功能、修问题、重构，成品是代码",
      "steps": [
        { "id": "code", "name": "写代码", "skills": ["split", "code"] },
        { "id": "show", "name": "给人看", "human": true, "back": "code" },
        { "id": "test", "name": "各平台测试", "skills": ["verify"], "needs": "platforms", "output": ["screenshot", "timing", "log"], "back": "code" },
        { "id": "review", "name": "审查", "skills": ["review"], "fresh": true, "back": "code" }
      ]
    }
  },
  "platforms": [],
  "maxBack": 3,
  "merge": "manual"
}
~~~

- **写代码。** 先拆任务，再由同一个会话来做。能同时做的，在本机开协同，最后由它合到一起。做完先在本机自测。
- **给人看。** 先磨到满意，再做全面检查。
- **各平台测试。** 没写 `platforms` 就只测干活的那台。
- **审查。** 换一个没参与的会话来看 PR。有问题先打回给写代码的会话，到了上限再找下单人。

顺序可以改。想检查过了才给人看，就把「给人看」挪到最后。

| 步骤里的名字 | 意思 | 不写时 |
|---|---|---|
| `skills` | 用哪些 Skill，按顺序用。先找项目里的，没有就用自带的 | 和 `human` 二选一 |
| `human` | 停下来等人看 | 和 `skills` 二选一 |
| `back` | 没通过或有意见时退回哪一步 | 重做这一步 |
| `needs` | 需要哪些能力，每一项交一份结果。`"platforms"` 是按目标平台来 | 第一步任选一台，后面接着用它 |
| `output` | 必须交什么 | 日志和版本 |
| `checks` | 交活前要跑的项目命令，比如代码规范、提交内容和 PR 格式。有一个没过就退回 | 不跑 |
| `fresh` | 换一个没参与过的会话 | 接着用原来的 |
| `model` | 用什么模型 | 用机器的设置 |

| 整个项目的 | 意思 | 不写时 |
|---|---|---|
| `platforms` | 要测哪些平台。订单里写了听订单的 | 只测干活的那台 |
| `maxBack` | 同一步退回几次就停下来找人 | 3 |
| `merge` | PR 转正后，`manual` 由人合并，`auto` 检查全过就合并 | `manual` |

再加一条，做模型用的：

~~~json
{
  "pipelines": {
    "model": {
      "name": "做模型",
      "when": "成品是角色或场景模型",
      "steps": [
        { "id": "shape", "name": "建模", "skills": ["modeling"], "output": ["file", "screenshot"] },
        { "id": "look", "name": "看造型", "human": true, "back": "shape" },
        { "id": "paint", "name": "贴图", "skills": ["texture"], "output": ["file", "screenshot"] },
        { "id": "final", "name": "看成品", "human": true, "back": "paint" }
      ]
    }
  }
}
~~~

## 机器

能做什么由自检测出来，让它做什么在界面里配：

| 设置 | 意思 | 默认 |
|---|---|---|
| `enabled` | 接不接活 | 通过后打开 |
| `slots` | 同时干几件 | 按内存和核心数给一个 |
| `allow` | 只做哪些能力的活 | 全部 |
| `projects` `pipelines` | 只接哪些项目和流水线 | 全部 |
| `hours` | 什么时间干活 | 全天 |
| `model` | 默认用什么模型 | Cindy 的默认模型 |
