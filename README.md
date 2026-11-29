# secondbrain

本地 CommonMark 笔记阅读器。使用启用了 flakes 的 Nix 可以直接打开笔记：

```sh
nix run github:SpreadZhao/sb -- serve /path/to/notes '实验/媒体.md'
```

用 `nix profile add github:SpreadZhao/sb` 将 `sb` 安装到用户环境。若 Nix 尚未开启 flakes，在 `nix` 后加上 `--extra-experimental-features 'nix-command flakes'` 即可为本次命令启用。

其他 flake 可以通过 `inputs.sb.url = "github:SpreadZhao/sb";` 引入，并在 NixOS 的 `environment.systemPackages` 或开发环境中使用 `inputs.sb.packages.${pkgs.stdenv.hostPlatform.system}.default`。

也可以用 Cargo 安装。源码构建需要稳定版 Rust、Node.js 和 npm，`nix develop` 已包含这些工具。在源码仓库运行：

```sh
cargo install --path . --locked
sb serve /path/to/notes '实验/媒体.md'
```

首次构建会按 `tools/package-lock.json` 下载并校验 Highlight.js 官方发布包，将主题、语言规则和许可证嵌入 `sb`。后续构建复用 npm 缓存。Cargo 和 npm 依赖均已缓存时，可用 `npm_config_offline=true cargo install --path . --locked --offline` 离线安装。运行 `sb` 只需已编译的可执行文件。

第一个参数是笔记仓库，第二个路径相对于仓库根目录。指定笔记或目录时会打开系统浏览器。只传仓库时会打印本机地址，打开它即可从根目录逐级浏览。目录按请求列出文件和子目录，点击 Markdown 文件即可阅读。默认使用系统分配的端口，也可以用环境变量 `SECONDBRAIN_PORT` 指定端口。按 Ctrl-C 退出。

笔记页和目录页的文件导航列出 Markdown、纯文本（`.txt`）、PDF，以及常见的图片、音频和视频格式。导航按各级 `.gitignore`、Git 仓库排除规则和全局忽略规则筛选条目，并隐藏 `.gitignore` 文件和 `.sb` 目录。正文仍可链接仓库中的其他附件。

顶部的 Files 按钮可以收起或显示文件树。打开笔记时，侧栏自动展开当前路径并定位到当前文件；其他目录在首次展开时读取。每个目录按文件夹优先、名称排序，超过 50 项即可翻页。侧栏内翻页时可以继续阅读当前笔记，也可以用工具栏的搜索直接查找文件名。

笔记有标题时，右侧 Outline 按正文顺序列出各级标题，点击即可跳转。顶部最右侧的 Outline 按钮可以收起或显示大纲。

在正文内链或右侧大纲链接上停留约 300 毫秒，可以预览目标。标题展示这一节，块引用展示对应的段落、列表项等，整篇笔记的链接展示开头。鼠标移进浮窗可以滚动，点击文件名可打开原文。用 Tab 聚焦链接同样可以预览，↓ 将焦点移入浮窗，Esc 收起。跨笔记预览按需读取静态正文，动态查询在打开原文时运行。

点击工具栏的「搜索」或按 Ctrl+K（macOS 用 ⌘K），可以同时查找文件名、路径和 Markdown 原文。结果按文件合并，显示首处正文命中的行号和片段。用 ↑ ↓ 选择，Enter 打开，Esc 关闭。选择「仅文件名」或「仅正文」会保留输入。搜索按需读取当前仓库，普通正文命中会尽量定位到对应段落。

阅读器按请求读取文件。Markdown 使用 pulldown-cmark 的 YAML 风格元数据选项，保留各块文本并通过库接口提供。浏览器按普通 URL 规则处理正文链接，渲染受信任笔记中的原生 HTML。附件通过其工作区路径提供，包括本机已有内容的 git-annex 附件。

正文和 YAML 字符串中的 HTTP、HTTPS 网址可直接点击，也可以用 `[显示文字](地址)` 指定链接文字。YAML 列表项和嵌套字段同样支持链接。

笔记开头的 YAML 字段按原顺序显示在正文上方。服务端生成 HTML，`tags` 使用标签样式。列表默认显示一行，放不下时可点击行末的 🔻 展开，再点收起。嵌套对象可单独展开。文件头无法解析为字段表时，可以展开查看 YAML 原文。仓库样式表可按字段名定制外观，例如 `.sb-properties [data-field="status"] > dd { font-weight: 600; }`。

有其他笔记通过 Markdown 链接引用当前笔记时，页面在正文下方单独显示 Backlinks，用横线分隔。打开或刷新笔记页面时，阅读器从仓库原文重新计算结果。

开发者可在此工程运行 `nix develop` 进入 NAW 环境，再运行 `cargo test --locked`。

笔记可以直接写 Markdown 管道表格、行内公式 `$...$`、独立公式 `$$...$$` 和标记为 `mermaid` 的围栏代码块。服务端在每次请求时生成表格、MathML 和嵌入页面的 SVG。无法转换的公式或图表以源码显示。编辑后刷新页面即可。

给代码围栏标上语言名（如 `java`、`xml`、`ini`、`properties`），浏览器会按需加载随阅读器分发的 Highlight.js 官方语法和 GitHub 主题，离线也可着色。支持库内置的语言及其别名。未标注语言、纯文本和未知格式按原文显示。

正文支持 GFM 提示块（NOTE、TIP、IMPORTANT、WARNING、CAUTION）、只读复选框、删除线和脚注。上下标可使用公式（如 `$m^2$`）或 HTML（如 `H<sub>2</sub>O`）。独立的 `~2~` 会按删除线渲染。

行内高亮直接写 HTML，例如 `这是<mark>重点</mark>。`。高亮内部也可以使用 Markdown 粗体、链接和行内代码。

正文和任务都用 `<span class="tag">标签名</span>` 标记标签。一个元素表示一个标签，元素里的文字就是完整名称。

```md
这篇笔记属于 <span class="tag">课程/操作系统</span>。

- [ ] 读调度器源码 <span class="tag">TODO</span>
```

笔记页和目录页先加载内置样式，其中包括页面布局，以及标题、链接、列表、引用、表格、提示块、图片、代码和脚注等正文样式。图片在窄屏上等比例缩小，HTML 图片也可用 `align-center` 或 `align-right` 指定对齐。接着按文件名加载仓库 `.sb/css/` 下直属的 CSS 文件。用 `--css <文件>` 可以再追加自己的样式，路径相对于启动命令时的工作目录。多次传入时按命令行顺序加载。刷新时会重新发现仓库样式表并读取最新内容。

```sh
sb serve --css ./reading.css --css ./personal.css /path/to/notes
```

## 读取和查询笔记

独立 TODO 可以放在段落中，也可以占一个列表项。例如：

```md
- <span data-todo id="task-review" data-status="done" data-priority="1" data-completed="2026-07-04">复核[笔记](review.md)</span>
```

`sb read --fields todos .` 返回每篇笔记的 TODO，包括标题文字、标题 HTML、来源链接和各项属性。状态可写 `todo`（默认）、`in_progress`、`pending`、`done` 或 `cancelled`。优先级从 0 到 4，缺省为 `null`。完成时间 `data-completed` 保留填写的日期或带时分的时间，取消时间单独写在 `data-cancelled`。普通 Markdown 复选框仍通过 `tasks` 查询。

在笔记仓库根目录运行 `sb read <文件或目录>`，每篇 Markdown 输出一行 JSON。用 `--fields` 只计算脚本需要的字段。例如，`sb read --fields path,meta '课程'` 读取目录内各篇笔记的路径和 YAML。`nodes` 保留 Markdown 元素的嵌套关系，`source` 和节点的 UTF-8 字节范围可定位原文。正文标签在 `tags`，文章分类在 `meta.tags`。任务提供复选框状态、文字、HTML 和标签。需要跳到具体任务时，在目标任务里手写 `<a id="read-scheduler"></a>`，链接使用 `笔记URL#read-scheduler`。

用 `sb serve /path/to/notes` 打开信任的笔记仓库。访问笔记页时，每个 `sb-query` 围栏都会作为 Bash 脚本在仓库根目录执行，拥有启动服务的用户权限。要读取当前笔记或其他笔记，直接把路径传给 `sb read`。脚本的标准输出替换原围栏，随后整篇笔记统一解析和渲染。输出可以是 Markdown 或原生 HTML。

````md
```sb-query
sb read --fields path,tasks '课程' |
  jq -r '. as $note | .tasks[] | select(.checked == false) | "- " + .text + " · " + $note.path'
```
````

后续工作与验收方法见 [开发交接](HANDOFF.md)。本项目使用 [MIT 许可证](LICENSE)。
