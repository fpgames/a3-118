# Web 界面

[界面设计标准](../design/DESIGN.md) · [从哪里看](../docs/factory/overview.md#从哪里看) · [接口](../docs/factory/api.md)

一条流水线一个看板，一个节点一条泳道，一张订单一张卡片。点开卡片，看整条流水线走到哪、每次交了什么。

用 TypeScript 和 Preact 写。一套代码，以后插件里也用它。

| 模块 | 从哪看起 |
|---|---|
| `src/api` | `live.ts`，听事件、取订单、断线重连。`api.ts`，每个接口 |
| `src/model` | `order.ts`，订单放哪条泳道、显示什么字。`factory.ts`，机器的说法、流水线的草稿和哪里没写对。`shelf.ts`，模型怎么分类、怎么搜 |
| `src/parts` | `shape.ts`，撕边的形状。`stage.tsx`，背景。`menu.tsx`，下拉。`field.tsx`，表单里的一项 |
| `src/pages` | `board.tsx`，看板。`detail.tsx`，订单详情。`place.tsx`，下单。`machines.tsx`，机器。`pipelines.tsx`，流水线。`models.tsx`，选模型 |
| `src/generated` | 从 Server 生成的类型，不手改 |
| `style.css` | 颜色、字号和手机上的排法。颜色只在最上面定 |

## 在本机看

~~~sh
npm run build --workspace web
npm run demo
~~~

打开终端里写的地址，点「用 GitHub 登录」就能进。里面的 GitHub、机器和存储都是假的，各种状态都有，不花额度。后面加上几张 `.jpg` 的路径，订单里就有图。

写之前按[技术索引](../docs/tech/INDEX.md)读完有关的几篇，改完运行 `npm run check:web`。

界面照着 Server 返回的显示，不自己算权限和步骤。要改规矩 → [server](../server/INDEX.md)。
