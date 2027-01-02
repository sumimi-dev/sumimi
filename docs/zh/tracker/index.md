---
title: 采集器
description: Sumimi 的采集器是一个没有依赖的 JavaScript 文件：script 标签、TypeScript 包、四种部署办法、自定义事件、web vitals，以及它到底往上报了什么。
og_description: Sumimi 的采集器是一个没有依赖的 JavaScript 文件：script 标签、TypeScript 包、四种部署办法、自定义事件、web vitals，以及它到底往上报了什么。
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: 文档
date: 
lede: Sumimi 的采集器（tracker）是一个零依赖的 JavaScript 文件。没有构建步骤，没有 npm 包，
              也没有打包器 —— 仓库里那个文件就是被发出去的那个文件，一个字节都不差。它不设 Cookie，
              不用 `localStorage`，也不做指纹采集。Do Not Track 与 Global Privacy Control
              这两个信号默认会由浏览器发过来；把 `data-do-not-track="true"` 加在 script 标签上，
              采集器就照着它们走。
heading: 采集器
nav: 采集器
article: docs-body
---

## script 标签

你只需要这一段：

```
<script defer
  src="https://your-sumimi-host/sumimi.js"
  data-website-id="3f2a1b4c-5d6e-7f80-9a1b-2c3d4e5f6071"></script>
```

把它放进每个想统计的页面的 `<head>` 里。页面加载完就会自动上报一次浏览（page view）
。`defer` 属性意味着它永远不会挡住渲染，而且采集器也不会往你的页面里抛异常 —— 每一
次网络调用都包了壳，失败了也不吭声。

服务器从自己的源上提供这个采集器，路径是 `/sumimi.js`，所以默认情况下采集器和 API 在同
一台主机上，不需要配 CORS。

## 从 TypeScript 接入

JSR 上有一个带类型的包（npm 上也有）：[@ljh/sumimi](https://jsr.io/@ljh/sumimi)。它负责把脚本插进去，并且给各个调用
带上类型。

```
# deno
deno add jsr:@ljh/sumimi

# npm
npm install @sumimi/tracker
```

```
import { init } from "@sumimi/tracker";

// The calls made before the script has loaded are queued.
const sumimi = init({ website: "<website-uuid>" });

sumimi.track("signup", { plan: "pro" });
sumimi.identify({ plan: "pro" });
```

## 属性

| 属性 | 必填 | 含义 |
| --- | --- | --- |
| `data-website-id` | 是，除非用了 `data-website` | 这次浏览归属的站点 id（一个 UUID）。在面板里创建站点时会显示给你。 |
| `data-website` | 是 id 的替代写法 | 用站点的*域名*而不是 id。适合域名不同、但想用同一段代码挂好几个站。 |
| `data-api-url` | 否 | API 的基础地址，用在采集器文件本身托管在别处的时候。默认是脚本被加载的那个源。 |
| `data-do-not-track` | 否 | 设成 `"true"`，采集器就尊重访客的 Do Not Track 与 Global Privacy Control 信号 —— 这时候什么都不发。不加它，这两个信号会被忽略，浏览照常上报，跟 Umami 的采集器一个做法。 |

## 部署办法

### 1. 由你自己的 Sumimi 主机提供（推荐）

默认的，也是最简单的。服务器从跟 API 同一个源上提供 `/sumimi.js`，所以根本没有跨源请求
。

```
<script defer src="https://analytics.example.com/sumimi.js"
        data-website-id="3f2a1b4c-5d6e-7f80-9a1b-2c3d4e5f6071"></script>
```

### 2. 自托管在你自己的站点上

如果你压根不想发跨源请求 —— 因为有严格的 Content Security Policy，有防火墙，或
者你就是想让采集器跟站点在同一个域名下 —— 把 `sumimi.js` 复制到自己的站点里，再把 `data-api-url`
指到 Sumimi 服务器上。

```
# copy it next to your other static assets
cp sumimi.js /var/www/html/assets/sumimi.js
```

```
<script defer src="/assets/sumimi.js"
        data-api-url="https://analytics.example.com"
        data-website-id="3f2a1b4c-5d6e-7f80-9a1b-2c3d4e5f6071"></script>
```

这个文件是自包含的，没有依赖，放在任何能发静态文件的地方都行。`data-api-url` 必须带上协议
和主机名，但结尾不要斜杠。

### 3. 放在 CDN 上

CDN 让采集器有一个离访客更近的稳定地址。把文件原样传到你的 CDN 上，再把 `data-api-url` 指
回你自己的服务器。

```
<script defer src="https://cdn.example.com/sumimi.js"
        data-api-url="https://analytics.example.com"
        data-website-id="3f2a1b4c-5d6e-7f80-9a1b-2c3d4e5f6071"></script>
```

面板前端是反过来的：它由你自己的浏览器加载，默认从一个 CDN 上取（`https://cdn.jsdelivr.net/gh/sumimi-dev/sumimi@main/js`）—— 后端
只提供一个很小的 HTML 外壳，不发任何前端代码。把 `SUMIMI_APP_URL=/app` 设上，后端就改从自己的
`js/` 目录里提供它。不管哪种办法，上面那个*采集器*永远是由你自己的服务器提供的。

### 4. 多个站点，一段代码

在面板里给每个站点一个 `domain`，然后用 `data-website` 代替 `data-website-id`。同一段代码就能在这些站上通用
：

```
<script defer src="https://analytics.example.com/sumimi.js"
        data-website="blog.example.com"></script>
```

记住 `data-website` 在页面源码里是公开的，所以它不是秘密。`data-website-id` 也一样 —— 它们是标识符，不
是凭证，采集接口本来就是设计成公开的。

## 自定义事件

采集器暴露一个很小的全局 API：`window.sumimi`。（它同时也把自己别名成 `window.umami`，这样你现有的代
码片段还能继续用。）

```
// a page view is sent automatically; this is for the rest
sumimi.track('signup', { plan: 'free' });
sumimi.identify({ plan: 'free' });
sumimi.pageview();
```

> 别把个人数据放进事件属性里
>
> 自定义事件的属性是**你自己给的自由格式数据**，会原样存下来。你要是往里塞邮箱、
> 用户 id 或者电话号码，就等于在自己的数据库里造了个人数据，Sumimi 承诺的每一条
> 隐私保证对这份数据都不再适用。采集器自己绝不会挂任何敏感的东西上去 —— 保持这样
> 就好。宁可给一个粗粒度的标记（`{ "plan": "free" }`），也别给一个标识符。

`sumimi.identify()` 只把数据挂到当前这一次会话上。它不是跨会话的标识符，而且它所属的那个会话
id 是会轮换的 —— 见 [隐私那一页](../privacy/)。

## web vitals

采集器用 `PerformanceObserver` 量 Core Web Vitals：`lcp` 来自 `largest-contentful-paint`，`fcp` 来自 `paint`，`cls` 来自 `layout-shift`（按
规范取会话窗口里最差的那次），`inp` 来自带 `durationThreshold` 的 `event`，`ttfb` 来自导航计时。

这些指标要等页面画出来才知道，所以浏览（page view）是在文档变成隐藏或者页面被
关掉的时候才发的 —— 用 `navigator.sendBeacon` 发，这样卸载过程也拦不住它。一次浏览永远不会被发两
遍。

单页应用也支持：采集器会接管 `history.pushState` 与 `history.replaceState`，并监听 `popstate`，所以每一次路由变化都会被
记成一次独立的浏览。

## 一次上报是怎么发出去的

- 每个事件一个请求，打到 `POST /api/send`。
- 优先用 `navigator.sendBeacon`，退路是带 `keepalive` 的 `fetch`，所以访客离开页面时上报也能送到。
- 请求体是 JSON：`{"type":"event","payload":{…}}`。
- 不带凭证（`credentials: 'omit'`），所以请求上也永远不会挂 Cookie。
- 失败会被吞掉。统计成不成都好，你的页面照常跑。

## 采集器到底发了什么

| 字段 | 例子 | 说明 |
| --- | --- | --- |
| `website` | `3f2a…` | 你配置的 id 或域名。 |
| `url` | `/posts/hello?utm_source=hn` | 完整 URL：路径*和*查询串。服务器会把这两截分开。 |
| `hostname` | `blog.example.com` | 访客的主机名。 |
| `title` | `Hello` | 文档标题。 |
| `referrer` | `https://news.example.com/item?id=1` | 完整的来源 URL。服务器会把它拆成主机、路径和查询串。 |
| `language` | `en-GB` | `navigator.language`。 |
| `screen` | `1920x1080` | 屏幕尺寸，不是视口。 |
| `lcp` | `1500.5` | Largest Contentful Paint，单位毫秒。 |
| `inp` | `120` | Interaction to Next Paint，单位毫秒。 |
| `cls` | `0.05` | Cumulative Layout Shift，一个比值。 |
| `fcp` | `800` | First Contentful Paint，单位毫秒。 |
| `ttfb` | `123.5` | Time to First Byte，单位毫秒。 |
| `name` | `signup` | 只有自定义事件才有。 |
| `tag` | `cta` | 只有自定义事件才有。 |
| `data` | `{"plan":"free"}` | 只有自定义事件和 `identify` 才有。用户自己给的 —— 见上面的警告。 |

浏览器系列、浏览器版本、操作系统、系统版本和设备类别，都是**在服务器端**从
`User-Agent` 头推出来的。浏览器里不做任何指纹采集：没有 canvas，没有音频，没有字体列表
，也不探测硬件。

## 可以信赖的隐私行为

- **没有 Cookie。** 采集器从不设 Cookie，采集请求也是带着 `credentials: 'omit'` 发的。
- **不用 localStorage。** 不往访客的存储里写任何东西，所以同一个浏览器上两次访
  问之间什么都不会留下。
- **要的话，DNT 与 GPC 会被尊重。** 脚本标签上带 `data-do-not-track="true"` 时，`navigator.doNotTrack` 是 `"1"` 或 `"yes"`、或
  者 `navigator.globalPrivacyControl` 是 `true`，采集器什么都不发，连 API 都不会去加载。
- **没有 IP 地址。** 采集器不发，服务器也不存。取而代之的是从访客地址的哈希（
  IPv4 是整个地址，IPv6 是 /64）推出来的不可逆 id。
- **查询串是会发的**，因为服务器要从里面解析 UTM 参数和广告点击 id。里面没有做
  指纹采集，也不会从它推出任何标识符。

完整细节，包括服务器收到东西之后怎么处理，都在 [隐私与数据保护](../privacy/) 那一页上。

## 验证安装

1. 在隐私窗口里打开你的站点，并打开开发者工具。
2. 看**网络**（Network）标签，筛 `/api/send`。每一次浏览应该对应一个 `POST`。
3. 看**应用**（Application）标签：*Cookie* 和 *Local Storage* 应该都是空的。
4. 刷新你的面板 —— 几秒钟之内就该看到那次浏览。

如果什么都没到，先检查站点 id 对不对、域名匹配不匹配。服务器对不认识的站点会直
接拒收，回一个 `400 unknown website: …`。

## 已有的 Umami 代码片段

API 与 Umami v2 兼容，所以标准的 Umami 采集器和官方的 Umami 面板不用改就能对着
Sumimi 用。Sumimi 是一个独立的项目，它实现的是 Umami v2 的 HTTP API，没有用
Umami 的任何素材。

采集器文件是原创作品，跟 Sumimi 其余部分一起以 Apache-2.0 授权发布。所有授权都
记在 `assets/CREDITS.md` 里。

---

采集器文件是原创作品，跟 Sumimi 其余部分一起以 Apache-2.0 授权发布。所有授权都记在
      `assets/CREDITS.md` 里。
