# secondbrain (`sb`)

A local CommonMark note reader and JSON Lines query tool.

## Android reader

[Second Brain for Android](android/README.md) opens an existing checkout through the system folder picker. Kotlin calls the shared Rust parser through JNI and Jetpack Compose renders notes offline, with properties above the text, native inline and display math, and pinch-to-zoom previews for local images. [Git-annex attachments](android/README.md#git-annex-attachments) can be imported over USB or downloaded by the optional WebDAV build. Trusted local checkouts can opt into [native shell queries](android/README.md#shell-queries) with bundled Bash, jq and `sb read`. Interactive HTML returned by a query can run in an embedded WebView within the note. Build the arm64 APK with `nix develop .#android -c android/build-apk` and a local Android SDK and NDK.

## Installation and Quick Start

With Nix flakes enabled, open a note repository directly:

```sh
nix run github:SpreadZhao/sb -- serve /path/to/notes 'notes/media.md'
```

Install `sb` into your user profile with `nix profile add github:SpreadZhao/sb` (pass `--extra-experimental-features 'nix-command flakes'` if flakes are not enabled globally). Other flakes can consume `inputs.sb.url = "github:SpreadZhao/sb";` and reference `inputs.sb.packages.${pkgs.stdenv.hostPlatform.system}.default`.

To build from source with Cargo (requires stable Rust, Node.js, and npm; all provided by `nix develop`):

```sh
cargo install --path . --locked
sb serve /path/to/notes 'notes/media.md'
```

The first build fetches and verifies the pinned `@highlightjs/cdn-assets` release from `tools/package-lock.json` and embeds the GitHub theme, grammar modules, and license into the `sb` binary. Once Cargo and npm caches are warm, offline builds work via `npm_config_offline=true cargo install --path . --locked --offline`. At runtime, `sb` is a single self-contained executable (`bash` is used when evaluating `sb-query` blocks).

## Serving Notes (`sb serve`)

```sh
sb serve [--css <file>]... <repository> [path]
```

- `<repository>` is the root directory of your notes.
- `[path]` is an optional repository-relative note or directory. When given, `sb` prints its URL and opens it in the system browser; otherwise it prints the root URL so you can browse from `/`.
- Set `SECONDBRAIN_PORT` to bind a fixed port on `127.0.0.1` instead of an ephemeral OS-assigned port. Press `Ctrl-C` to exit.

Every request reads directly from disk so edits appear on page refresh:

- **File Navigation**: Both note and directory pages include a collapsible `Files` sidebar. Navigation lists Markdown (`.md`), plain text (`.txt`), PDF, and common image, audio, and video files, respecting `.sb/ignore` (gitignore syntax, taking precedence over Git rules including `!` negations), `.gitignore`, repository exclude rules, and global Git ignore files while hiding `.gitignore` and `.sb/`. Other files in the workspace remain addressable by direct links, including present `git-annex` objects resolved through their public workspace paths. Folders sort before files, expand on demand, reveal the active note automatically, and paginate every 50 entries without leaving the current note.
- **Outline**: When a note contains headings, a collapsible `Outline` sidebar on the right lists `h1`–`h6` as a collapsible heading tree in document order, reusing authored IDs or assigning deterministic IDs for native anchor navigation.
- **Link Previews**: Hovering over an internal `.md` link or outline entry for 300 ms (or focusing it with `Tab`) opens a popover preview—showing the target section for heading links, the target block for manual anchors, or the opening blocks of a linked note. Press `ArrowDown` to move focus into the popover and `Escape` to dismiss. Cross-note previews render static content without executing `sb-query` scripts.
- **Search**: Click `Search` in the toolbar or press `Ctrl+K` (`⌘K` on macOS) to search in one list—following the same `.sb/ignore` and Git ignore rules as file navigation—ranked by file name or path, then YAML frontmatter values (including nested values and list items), then Markdown body text. Each file appears once. Select a property or body match to open the note at the matching field or block.
  - The browser waits 50 ms after typing. Each search request checks visible files and ignore rules. The server reuses unchanged Markdown and reads changed notes in parallel.
  - The desktop reader and Android local search share [the Rust index](crates/search/src/index.rs). Each reader caches up to 48 MiB of Markdown in memory, reads larger or uncached notes on demand and releases the index after 60 seconds without a search. The index stays in memory and leaves no files in your checkout.
- **Backlinks**: When other notes link to the current note via Markdown links, a `Backlinks` section is rendered below the article body.
- **Stylesheets**: Pages load built-in styles in `@layer sb-defaults`, followed by any `*.css` files directly under `<repository>/.sb/css/` in lexical order, followed by `--css <file>` arguments in command-line order:

  ```sh
  sb serve --css ./reading.css --css ./personal.css /path/to/notes
  ```

## Markdown and Note Conventions

Notes are parsed with `pulldown-cmark` and rendered per request:

- **Extensions**: Pipe tables, GFM alerts (`NOTE`, `TIP`, `IMPORTANT`, `WARNING`, `CAUTION`), read-only task checkboxes, strikethrough (`~text~` / `~~text~~`), and footnotes. Superscripts and subscripts use math (`$m^2$`) or HTML (`H<sub>2</sub>O`, `m<sup>2</sup>`). Custom alert titles can be placed in `<span class="markdown-alert-title">…</span>` on the first paragraph.
- **Math and Diagrams**: Inline math (`$...$`) and display math (`$$...$$`) compile to MathML on the server. Fenced `mermaid` blocks render to self-contained SVGs; invalid expressions or diagrams fall back to source text.
- **Syntax Highlighting**: Fenced code blocks with a language tag (e.g., `rust`, `java`, `xml`, `ini`) load matching embedded Highlight.js grammars on demand, including offline.
- **HTML, Highlights, Anchors, and Tags**: Raw HTML in trusted notes is preserved. Write inline highlights with `<mark>...</mark>`, block anchors with `<a id="target"></a>`, and inline tags with `<span class="tag">topic/subtopic</span>`. HTML images support `align-center` and `align-right`, and standalone images open in a zoomable, pannable lightbox dialog.
- **Bare Links and YAML Frontmatter**: Bare `http://` and `https://` URLs are linkified in both prose and YAML string values. Leading YAML frontmatter renders above the note in source order (`tags` render as tag pills, long arrays collapse to one line with a toggle, nested maps expand on demand, and non-map or malformed YAML can be inspected as raw source). Style specific fields via `.sb-properties [data-field="status"] > dd`.

## Structured TODOs

Inline or list-item TODOs are authored with `<span data-todo>`:

```md
- <span data-todo id="task-review" data-status="done" data-priority="1" data-completed="2026-07-04">Review [notes](review.md)</span>
```

Supported attributes: `id`, `data-status` (`todo` by default, `in_progress`, `pending`, `done`, `cancelled`), `data-priority` (`0`–`4`), `data-created`, `data-start`, `data-scheduled`, `data-due`, `data-completed`, `data-cancelled`, `data-tags` (whitespace-separated, defaults to `TODO`), `data-task-id`, and `data-depends-on` (whitespace-separated IDs).

## Reading and Querying Notes (`sb read` and `sb-query`)

Run `sb read` from the repository root to emit one UTF-8 JSON object per Markdown file (JSON Lines), sorted in deterministic path order:

```sh
sb read [--fields path,url,meta,...] <file-or-directory>
```

Use `--fields` to compute only the fields your script needs:

| Field | Description |
| --- | --- |
| `path`, `url` | Repository-relative path and percent-encoded root-relative browser URL path. |
| `source`, `nodes` | Raw Markdown text and syntax tree folded from `pulldown-cmark` events (`type`, half-open UTF-8 byte `range`, optional `data`, and `children`). |
| `references` | Map of Markdown reference link definitions (`dest_url`, byte `range`, optional `title`), omitted when empty. |
| `meta` | Decoded frontmatter YAML (`{}` when absent; `null` with error details in `diagnostics` when invalid). |
| `tags` | Deduplicated inline tags from `span.tag` and `span[data-todo]` (`meta.tags` holds frontmatter tags). |
| `tasks` | Markdown task list items in source order (`checked`, plain `text`, resolved `html`, `tags`). |
| `todos` | Structured `<span data-todo>` records (`id`, `url`, `text`, `html`, `status`, `priority`, date fields, `tags`, `task_id`, `depends_on`). |

When serving a trusted repository with `sb serve`, any fenced code block with info string `sb-query` executes as a Bash script (`bash --noprofile --norc -e -o pipefail`) in the repository root with `sb` on `PATH`. Its standard output replaces the fence in place—preserving enclosing list or blockquote indentation—before the full note is parsed and rendered once:

````md
```sb-query
sb read --fields path,tasks 'courses' |
  jq -r '. as $note | .tasks[] | select(.checked == false) | "- " + .text + " · " + $note.path'
```
````

Query blocks generated by another query render as literal code fences rather than executing recursively, and non-zero exits render an inline error block.

## Development

Enter the development shell with `nix develop` (or provide Rust, Node.js, and npm directly) and run:

```sh
cargo test --locked
```

Licensed under the [MIT License](LICENSE).
