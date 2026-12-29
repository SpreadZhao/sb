# Second Brain for Android

Open **Choose folder**, select the root of a local note repository and confirm **Use this folder**. The app keeps read access to that tree. It stores the selected URI, four recent paths and text size in private preferences. The reader does not clone or sync notes. Basic reading requires only a read grant to the selected tree. Use **Refresh** after syncing to pick up new paths and ignore rules.

- Use the search icon in a folder or **More → Search notebook** inside a note for [notebook search](#notebook-search).
- Tap a Markdown link to open another note or jump to an anchor. The outline lists headings. The search icon in a note opens **Find in note** and jumps to a matching block. YAML properties appear above the body in source order. Tap the arrow to expand a list or a nested mapping. For malformed YAML or a non-mapping header, expand **YAML source**.
- Use **Text size** to adjust the article. Material 3 follows the system light or dark theme and uses dynamic colors on Android 12 and later. Swipe code and wide tables horizontally.
- Write inline math as `$x^2$` and display math as `$$\frac{a}{b}$$`. Swipe wide formulas horizontally. Code spans and fenced code blocks remain literal. If a formula cannot be typeset, its TeX stays readable.
- Tap a local image in a note or folder for a full-screen preview. Pinch to zoom, drag to pan and use Back or the close button to return. This includes SVG and imported git-annex images. Other attachments such as PDFs open in a compatible app. A missing git-annex object appears as a placeholder until it is imported or downloaded.

## Notebook search

The desktop HTTP endpoint and Android JNI reader use the same [Rust search library](../crates/search/src/lib.rs). It ranks exact, prefix, substring and fuzzy filename or path matches ahead of YAML frontmatter values, Markdown headings and other body text. A query is a single line of up to 256 characters. The result count covers all matching files, with one hit per file and the best 50 shown. Only Markdown files participate in content search.

Tap an excerpt to jump to a rendered block, or a property result to reveal the matching field at the top of the note. Nested mappings and list positions are shown in the field path. Search reads source text without executing queries. Opening a hit follows the normal trust setting. A match inside an expanded query points to its rendered output. Back returns to the search term and scroll position.

With all files access, Android shares the [local index](../crates/search/src/index.rs) and [repository rules](../crates/vault/src/lib.rs) with the desktop reader. Both check file identity, length, timestamps and ignore rules. The desktop reader checks on each request. Android checks when the search screen opens or resumes and reuses the snapshot as you type. Both read changed notes in parallel, keep up to 48 MiB of Markdown in memory and release the index after 60 seconds of inactivity. The next search rebuilds it on demand. Files beyond the cache budget remain searchable. Choose **Refresh** after editing while search is open. With a folder grant alone, the Android provider supplies visible file paths and Markdown on demand, using a 16 MiB cache for that search screen. Provider access uses the same 4 MiB text limit as the reader and the ignore rules available to the folder picker.

## Git-annex attachments

On shared storage, check out Git symlinks as text files (`git clone -c core.symlinks=false …`). The reader recognizes the notebook's `SHA256E` pointers into `.git/annex/objects`. It extracts the key without following the path. A file already containing image data opens normally.

**More → Attachments** manages a private, persistent copy of each unique object. The reader streams each new object to a temporary file, checks the length and SHA-256, then moves it into place. It leaves the checkout, Git history and remote untouched. Opening a non-image attachment in another app grants temporary read access to that file. Updates signed with the same key keep the data. Uninstalling or clearing app storage removes it.

### Offline import

Run [annex-pack](annex-pack) on the computer with Python 3.9+, Git and a configured rclone remote. Give it the root of the checkout and the remote directory containing files named directly by annex key (`nodir`). The tool checks tracked pointers, reuses local objects and its private `objects/` directory next to the ZIP, then fetches and verifies any remaining objects. Keep both the staging directory and ZIP private.

```sh
android/annex-pack ../notes remote:path/to/annex target/annex-import/attachments.zip
adb shell mkdir -p /sdcard/Android/data/me.spreadzhao.sb/files
adb push -Z target/annex-import/attachments.zip /sdcard/Android/data/me.spreadzhao.sb/files/attachments.zip
```

Open **More → Attachments → Import USB pack**. Alternatively, transfer the ZIP to Downloads and use **Import offline ZIP**. Allow space for both the uncompressed ZIP and the extracted objects during import. Use **Verify notebook attachments** to scan the selected local tree, skip `.git`, deduplicate pointers and recheck every object. Folder scans require all files access. Importing and viewing individual attachments work with the folder picker alone.

After verification, delete the transfer copy to reclaim space. For the USB path above, run

```sh
adb shell rm /sdcard/Android/data/me.spreadzhao.sb/files/attachments.zip
```

### Optional WebDAV downloads

The default APK has no Internet permission. To enable WebDAV build and install the following variant over the same application.

```sh
nix develop .#android -c android/build-apk -Pwebdav=true
adb install -r target/SecondBrain-WebDAV.apk
```

In **More → Attachments → Set up WebDAV**, enter the HTTPS URL of the flat directory and a dedicated read-only account for HTTP Basic authentication. The app issues a GET for each missing object when opened. It rejects redirects. **Download missing attachments** scans the whole checkout. In a subfolder you can also download just that folder. Both commands verify existing files, retry damaged files and keep scanning after a 404. Run the command again after a connection failure.

The app encrypts the configuration per selected tree using a key in [Android Keystore](https://developer.android.com/privacy-and-security/keystore). **Disconnect** removes the saved configuration for that tree and keeps downloaded files. Disconnect before switching to the offline APK if you want to erase the configuration. No credentials are passed to Bash. Shell queries in this build have network access and run as the app's user. Enabling them requires a separate trust decision.

## Shell queries

For a trusted local checkout, open **More → Shell queries → Open settings**, allow [all files access](https://developer.android.com/training/data-storage/manage-all-files), then return and choose **Trust and run**. If permission is already granted, only the trust step appears. You can also start from **Enable shell queries** in a note. Reading and inspecting query source still work with queries disabled.

**Only enable this for repositories whose scripts you trust.** Opening a note then automatically executes its `sb-query` fences with the app's permissions. Bash can read, change or delete files in shared storage outside the notebook. Scripts start in the repository root and have access beyond it. Changing folders clears trust. Choose **More → Shell queries → Disable queries** to stop automatic execution. Revoke the Android permission separately in system settings.

- Kotlin calls Rust on a background thread. [The shared runner](../src/serve/query/shell.rs) runs Bash with `--noprofile --norc -e -o pipefail`, captures stdout as Markdown and expands fences once. Each block has a 120-second timeout and 16 MiB per output stream. Leaving the page cancels the current query. On a fresh visit to a note up to 256 KiB, the reader can display the content before the first query while Bash runs. Anchor links, search targets and restored scroll positions wait for the complete result.
- The desktop app still starts Bash from its usual environment. Android uses the bundled Bash, jq and a small `sb read` executable built from [the same document reader](../src/document.rs). Other commands come from `/system/bin`. Android utilities such as `find` and `stat` may lack GNU options.
- For directory queries on emulated shared storage, Android scans directories in parallel and caches ordered JSONL records in private app storage (up to 8 MiB per snapshot, trimmed to 24 MiB at startup of the next query). Requests with the same directory and fields within one render share a snapshot. On each new render, Bash runs again. The reader checks directory identity and timestamps to decide whether to list the tree again and checks each note’s identity, size and timestamps to detect edits. Metadata-only requests can skip Markdown body parsing, and a note without a `data-todo` marker needs no body parsing for `todos`. **Refresh** clears the record cache. Queries requesting `source` or `nodes` use the streaming desktop reader.
- Markdown and static HTML tables, lists and links become Compose blocks. Interactive HTML from a trusted query can run inline scripts and styles in a local WebView. See [Interactive query results](#interactive-query-results).

### Interactive query results

Return a self-contained HTML block from `sb-query` to add custom controls. For example, this counter runs entirely on the device after the initial query.

```sb-query
cat <<'HTML'
<div><button type="button">Count</button> <output>0</output></div>
<script>
const count = document.querySelector('output')
document.querySelector('button').onclick = () => count.value = Number(count.value) + 1
</script>
HTML
```

The reader combines adjacent HTML blocks from one successful query. Include related controls, output and scripts together. Separate queries have separate documents. Scripts in Markdown examples, ordinary notes and failed query output do not run. The reader supplies basic theme colors, font sizing and narrow-screen table styles. Notebook-wide stylesheets, external scripts, network requests and direct file access are disabled inside the widget. Use inline CSS and data URLs for embedded images.

User taps on note links return to the native reader. A [WebMessagePort](https://developer.android.com/reference/android/webkit/WebMessagePort) reports layout height to Compose. The bridge has no shell, storage or credential API. The reader keeps one paused widget in memory so returning to an unchanged result can retain its controls. Refreshing, changing folders and process restarts can reset its state.

## Build and install

The script builds an arm64-v8a APK for Android 11 and later. Install Android SDK Platform 36, Build Tools 36.1.0, Platform Tools and NDK 27.0.12077973. Set `ANDROID_HOME` if the SDK is outside `$HOME/Android/Sdk`. Run from the project root.

```sh
nix develop .#android -c android/build-apk
"${ANDROID_HOME:-$HOME/Android/Sdk}/platform-tools/adb" install -r target/SecondBrain.apk
```

The Nix shell provides Cargo, the matching Rust library sources, and JDK 21. It builds the target standard library from source. With rustup, JDK 21 and the Android SDK available, use `rustup target add aarch64-linux-android` followed by `android/build-apk`. The build signs with the local Android debug key and verifies the APK. Keep that key to install updates over a previous build.

The Gradle wrapper pins Gradle 9.4.1. Open `android/` as a project in Android Studio or invoke `android/gradlew -p android :app:assembleRelease` in the Android shell. The first build needs access to the Gradle distribution, Maven Central and Google Maven. The first native build also uses curl, a host C compiler, GNU Make and the NDK. [The tool build script](native/build-tools) pins and checks the source archives for GNU Bash 5.3, jq 1.8.2 and Oniguruma 6.9.10. The APK contains their license files under `assets/licenses/`. When redistributing, include the corresponding sources and build scripts as required by the bundled licenses, including Bash's GPL.

After filling the caches, use `android/build-apk --offline`. The release build uses R8 and resource shrinking.

## Renderer

`crates/markdown` contains the CommonMark extension set, frontmatter extraction and bare URL detection shared by both readers. A separate Cargo package in `android/native` keeps the web server, Node build and HTML renderer out of the APK. The Gradle `buildRust` task runs Cargo and supplies `libsb_android.so` to each Android build variant.

The Kotlin sources live in [the app module](app/src/main/kotlin/me/spreadzhao/sb).

- `Native.kt` loads the library. Its static JNI methods call `parse` once per Markdown note and `hidden` once per folder with ignore rules. R8 keeps these names intact.
- `Repository.kt` reads files and walks directories on the I/O dispatcher. Inline images decode on demand at the display width with a 12 MiB cache. The full-screen viewer uses [Zoomable](https://github.com/usuiat/Zoomable) for Compose gestures and limits image decoding to 3200 pixels per side.
- `Note.kt` reads UTF-8 event pairs from a single byte array and builds Compose `AnnotatedString` blocks off the UI thread.
- `Article.kt` lays out visible blocks in a `LazyColumn`. `ReaderScreen.kt` and `Files.kt` use Material 3 app bars, menus, search fields and bottom sheets. The system picker and Android intents handle storage access and external attachments.

The repository uses Storage Access Framework document IDs. It resolves decoded relative paths within the selected tree, applies `.sb/ignore` before directory-level `.gitignore` files, and keeps ignored resources accessible via explicit links. It never traverses `.git`. Text files are limited to 4 MiB. Broad storage access is used for shell queries and local attachment scans.

The shared Markdown parser distinguishes math from code. `Formula.kt` uses [RaTeX for Android](https://github.com/erweixin/RaTeX) to lay out visible equations in Rust on a background dispatcher and draw them on a native Canvas with bundled KaTeX fonts. Inline equations use Compose text placeholders, including in tables. Display equations are centered with horizontal scrolling. A bounded cache retains layouts in em units so they can be reused at different text sizes. Typesetting works offline. The RaTeX and font licenses are in `assets/licenses/RaTeX/` in the APK.

The mobile reader handles Markdown, text, selected inline HTML conventions, tasks, tables and local images. It shows Mermaid as source. Syntax highlighting and backlinks remain web features.

## Verification

```sh
nix develop -c cargo test --locked
nix develop .#android -c cargo test --manifest-path android/native/Cargo.toml --locked
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
nix develop .#android -c android/gradlew -p android :app:lintRelease
```

For a device check, select a checkout with a dashboard table, follow an internal link, navigate using the outline and press Back. Confirm that the previous scroll position returns. Reopen the app to verify persistent folder access. Check scrolling with `adb shell dumpsys gfxinfo me.spreadzhao.sb` and memory with `adb shell dumpsys meminfo me.spreadzhao.sb`.

The headless smoke test uses a separate debug application ID. It checks pipes, process substitution, UTF-8 and date filters, then renders a counter and follows a relative link on a private virtual display. To include a reviewed note, supply `-e folder /path/to/notebook -e note NAME.md -e sha256 DIGEST` to `am instrument` before the component name. For the example Posts dashboard, add `-e table true` to exercise the notebook's own pagination, search, tags, starred results and height changes. Supplying only the folder runs a fixed, read-only task count.

```sh
nix develop .#android -c android/gradlew -p android :app:installDebug :app:installDebugAndroidTest
adb shell appops set --uid me.spreadzhao.sb.debug MANAGE_EXTERNAL_STORAGE allow
adb shell am instrument -w -e search true me.spreadzhao.sb.debug.test/me.spreadzhao.sb.QuerySmokeTest
adb shell am instrument -w me.spreadzhao.sb.debug.test/me.spreadzhao.sb.QuerySmokeTest
adb shell appops set --uid me.spreadzhao.sb.debug MANAGE_EXTERNAL_STORAGE default
```

Run `adb shell am instrument -w -e preview true me.spreadzhao.sb.debug.test/me.spreadzhao.sb.QuerySmokeTest` to send a pinch gesture to the Compose viewer on a private display. This test needs no storage permission. It also saves a synthetic properties screenshot in the debug cache.

For a reviewed dashboard starting with a simple `sb read --fields …` pipeline, add `-e benchmark true` alongside the note, folder and digest. This clears the debug record cache, times a cold and warm read, runs the dashboard repeatedly and reports the expanded Markdown digest and render timings. Use this only with scripts that are safe to repeat.

Use `adb shell am instrument -w -e math true me.spreadzhao.sb.debug.test/me.spreadzhao.sb.QuerySmokeTest` for a private-display formula check. This saves light and dark examples as `cache/math-light.png` and `cache/math-dark.png` inside the debug app. With the debug app’s all files access enabled, add `-e folder /path/to/notebook` to count parsed inline and display formulas, missing fonts and typesetting failures in Markdown files up to 4 MiB. This check skips `.git` and never executes notebook scripts.

The search check covers Unicode fuzzy matching, nested properties, the provider callback, and jumping past expanded queries. Add `-e folder /path/to/notebook` to that check for scan timings and result digests from a local notebook.

The attachment smoke test needs Python 3, OpenSSL and adb. It uses a temporary HTTPS server over USB and synthetic data in the debug app. It checks ZIP import, corrupt input, cache repair, missing objects, redirects and offline reads. It requires no storage permission or NAS account.

```sh
nix develop .#android -c android/gradlew -p android -Pwebdav=true :app:installDebug :app:installDebugAndroidTest
android/test-attachments
```
