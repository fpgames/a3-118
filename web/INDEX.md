# Web 界面

[界面设计标准](../design/DESIGN.md) · [从哪里看](../docs/factory/overview.md#从哪里看) · [接口](../docs/factory/api.md)

登录后先看到自己的项目，点进去是这个项目的看板。只有一个项目就直接进去。地址里带着项目，`/r/主人/仓库/…`。

一条流水线一个看板，一个节点一条泳道，一张订单一张卡片。点开卡片，看整条流水线走到哪、每次交了什么。

用 TypeScript 和 Preact 写。一套代码，以后插件里也用它。

| 模块 | 从哪看起 |
|---|---|
| `src/api` | `live.ts`，听事件、取订单、断线重连。`api.ts`，每个接口 |
| `src/model` | `order.ts`，订单放哪条泳道、显示什么字。`factory.ts`，机器的说法、流水线的草稿和哪里没写对。`shelf.ts`，模型怎么分类、怎么搜。`permissions.ts`，所选模型和执行引擎的权限下拉选项。`project.ts`，项目怎么排、机器准备到哪一步。`steps.ts`，安装和开工前各有哪几步 |
| `src/parts` | `stage.tsx`，背景。`menu.tsx`，下拉。`field.tsx`，表单里的一项。`here.ts`，现在在哪个项目里。`qr.tsx`，二维码。`rail.tsx`，走到第几步。`icon.tsx`，线条图标和图标按钮。`face.tsx`，头像。`knocks.ts`，等着接入的电脑 |
| `src/pages` | `board.tsx`，看板。`detail.tsx`，订单详情。`reply.tsx`，回答会话的问题。`said.tsx`，下单以后又说的话。`foreman.tsx`，工头看到哪了、为什么拦下来。`place.tsx`，下单。`projects.tsx`，项目和加项目。`machines.tsx`，所有机器。`topology.tsx`，工厂主人在 `/topology` 看每台机器正在做的订单和网络情况。`readiness.tsx`，一个项目的机器准备得怎样。`pipelines.tsx`，流水线。`review.tsx`，正式 PR 评审设置。`sessions.tsx`，开发和独立评审的会话设置。`models.tsx`，选模型。`install.tsx`，第一次打开时的安装。`begin.tsx`，装完以后带着走到下第一张单。`settings.tsx`，工厂的设置和重置。`digits.tsx`，绑定验证码。`files.tsx`，填存储 |
| `src/generated` | 从 Server 生成的类型，不手改 |
| `style.css` | 颜色、字号和手机上的排法。颜色只在最上面定 |

## 在本机看

~~~sh
npm run build --workspace web
npm run demo
~~~

打开终端里写的地址，点「用 GitHub 登录」就能进。里面的 GitHub、机器和存储都是假的，各种状态都有，不花额度。后面加上几张 `.jpg` 的路径，订单里就有图。要看第一次打开的样子，用 `npm run demo -- --bare`，安装码、已经有的 GitHub App 和存储怎么填会打在终端里。

写之前按[技术索引](../docs/tech/INDEX.md)读完有关的几篇，改完运行 `npm run check:web`。

界面照着 Server 返回的显示，不自己算权限和步骤。要改规矩 → [server](../server/INDEX.md)。
