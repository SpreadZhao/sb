# secondbrain

本地 CommonMark 笔记阅读器。用稳定版 Rust 构建，在笔记仓库之外运行。

```sh
cargo build --release --locked
./target/release/secondbrain serve /path/to/notes '实验/媒体.md'
```

第一个参数是笔记仓库，第二个路径相对于仓库根目录。指定笔记或目录时会打开系统浏览器。只传仓库时会打印本机地址，打开它即可从根目录逐级浏览。目录按请求列出文件和子目录，点击 Markdown 文件即可阅读。默认使用系统分配的端口，也可以用环境变量 `SECONDBRAIN_PORT` 指定端口。按 Ctrl-C 退出。

阅读器按请求读取文件。Markdown 使用 pulldown-cmark 的 YAML 风格元数据选项，保留各块文本并通过库接口提供。浏览器按普通 URL 规则处理正文链接，渲染受信任笔记中的原生 HTML。附件通过其工作区路径提供，包括本机已有内容的 git-annex 附件。反向引用在启动时生成内存快照；重启可刷新快照。

开发者可在此工程运行 `nix develop` 进入 NAW 环境，再运行 `cargo test --locked`。
