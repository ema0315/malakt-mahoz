# プラグイン

プラグインで、タスクやワークスペースの右クリックのメニューのコマンド、プラグインの設定、タスクの詳細の欄、タスクの一覧の列、アプリの中の AI と MCP のツールを追加できます。プラグインは [WebAssembly](https://webassembly.org/) の WASM で、[Extism](https://extism.org/) の上で動きます。アプリの操作には、MCP やアプリの中の AI と同じ[ツール](api.md)を使います。

![タスクの右クリックのメニューに出た「Markdown でコピー」](images/plugins-task-menu.webp)

## 置く場所

フォルダーの直下に、`plugin.toml` と WASM のファイルを入れたプラグインごとのフォルダーを置きます。

| フォルダー | 変え方 |
| --- | --- |
| 標準の `~/.malakt-mahoz/plugins` | 設定の「プラグイン」でオフにできる。データベースのフォルダーとは別 |
| 設定で追加したフォルダー | 設定の「プラグイン」の「フォルダーを追加」。いくつでも追加できる |
| 環境変数 `MALAKT_MAHOZ_PLUGINS` のフォルダー | OS のパスの区切りで複数。macOS・Linux は `:`、Windows は `;` |

上の表の順に読み、同じ ID のプラグインがあれば先に見つけたものを使います。

```
~/.malakt-mahoz/plugins/
  task-markdown/
    plugin.toml
    plugin.wasm
```

![設定の「プラグイン」の一覧とフォルダー](images/plugins-settings.webp)

## 有効化

見つけたプラグインは、最初は無効です。設定の「プラグイン」でスイッチを押すと、プラグインに許す権限、コマンドの場所、詳細の欄、一覧の列、AI と MCP のツールが出ます。「有効にする」を押すと有効になります。ロックが有効なら、パスキーでも確認します。

![有効にするときの、権限とコマンドの場所の確認](images/plugins-approve.webp)

有効にしたときの `plugin.toml` と WASM の中身のハッシュを覚えます。そのあとでファイルが変わったら「変更あり」になり、もう一度有効にするまで動きません。

## plugin.toml

```toml
id = "task-markdown"          # 64 文字までの英小文字・数字・-。承認はこの ID で覚える
name = "Markdown でコピー"     # 1〜60 文字
version = "1.0.0"
api = 1                       # 使う API の版。今は 1
description = "タスクとサブタスクを Markdown のチェックリストにしてコピーする"
permissions = ["read"]        # read・write
wasm = "plugin.wasm"          # plugin.toml のフォルダーの中のファイル。省くと plugin.wasm

[[commands]]
id = "copy"                   # 英小文字・数字・-
title = "Markdown でコピー"    # メニューに出す名前
on = "task"                   # task はタスクの右クリック、workspace はワークスペースの右クリック

[[settings]]                  # 設定の「プラグイン」のつまみのボタンで変える項目
id = "due"                    # 英小文字・数字・-
title = "期限を付ける"
type = "toggle"               # toggle はオンとオフ、text は 1000 文字までの文字、select は options から選ぶ
default = true                # 省くと toggle はオフ、text は空、select は options の最初

[[settings]]
id = "bar"
title = "進み具合の印"
type = "select"
options = ["■□", "●○"]

[[fields]]                    # タスクの詳細の「説明」の下に出す欄
id = "progress"
title = "サブタスクの進み具合"

[[columns]]                   # タスクの一覧の表の右に追加する列
id = "subtasks"
title = "サブタスク"

[[tools]]                     # アプリの中の AI と MCP に出すツール
name = "checklist"            # 英小文字・数字・_。AI と MCP には「<プラグインの id>__<name>」で出る
description = "タスクとサブタスクを Markdown のチェックリストにする"
[tools.input]                 # type = "object" の引数の JSON Schema。省くと引数なし
type = "object"
required = ["task_id"]
[tools.input.properties.task_id]
type = "string"
```

書いていない項目があると読み込みません。設定の「プラグイン」に、どのファイルの何が正しくないかが出ます。

| 権限 | 呼べるツール |
| --- | --- |
| `read` | `list_` と `get_` で始まるもの |
| `write` | 作る・書き換える・削除する、それ以外のもの |

`add_attachment` と `add_schedule_attachment` の PC のファイルを読むツールと、シェル・GitHub・Slack のアプリの中の AI だけのツールは呼べません。プラグインは、ファイルとネットワークにも触れられません。WASI は付けますが、フォルダーを渡さず、ネットワークも許さないので、使えるのは時計と乱数です。HTTP の関数は付けません。

## 設定

`[[settings]]` があるプラグインは、設定の「プラグイン」の行につまみのボタンが出ます。押すと設定の画面が開き、オンとオフはスイッチ、文字は入力欄、選ぶものはメニューで変えます。入力欄は Enter か、ほかを押したときに保存します。値は変えた項目だけを保存するので、画面を開いている間に AI がほかの項目を変えても、古い値に戻しません。保存先はプラグインごとの設定 `plugins.values.<id>` です。

設定の値は、どの関数の入力にも `settings` で渡ります。`settings` は項目の id から値への対応で、保存していない項目は `default` の値です。

## 関数の約束

WASM は、使うものの関数を出します。入力と出力は JSON です。出力にほかの項目があると失敗にします。

| 関数 | いつ呼ぶか | 入力 | 出力 |
| --- | --- | --- | --- |
| `command` | 右クリックのコマンドを押したとき | `on = "task"` なら `{"command": "<コマンドの id>", "task_id": "…", "settings": {…}}`、`on = "workspace"` なら `{"command": "…", "workspace_id": "…", "settings": {…}}` | `{"notice": "画面に出す通知", "copy": "クリップボードに入れる文字"}`。どちらも省けます。空の出力でもかまいません |
| `field` | 詳細を開いたとき、データが変わったとき | `{"field": "<欄の id>", "task_id": "…", "settings": {…}}` | `{"markdown": "欄に出す Markdown"}`。`null` か空なら欄を出しません |
| `column` | 一覧を出したとき、一覧かデータが変わったとき | 今出ているタスクの `{"column": "<列の id>", "task_ids": ["…"], "settings": {…}}` | `{"values": {"<タスクの id>": "200 文字までのセルの文字"}}`。ないタスクのセルは空 |
| `tool` | AI か MCP がツールを呼んだとき | `{"tool": "<ツールの name>", "args": {…}, "settings": {…}}` | ツールの結果として返す文字。ふつうは JSON。空なら `{}` |

詳細の欄と一覧の列は描くたびに作り直すので、`write` の権限があっても読むツールだけを呼べます。一覧の列は、表の幅に入る分だけ出します。見出しにホバーすると、プラグインの名前が出ます。列を作れなかったときは、見出しが赤くなり、画面のエラーに理由が出ます。

アプリの操作は、名前空間 `extism:host/user` のホストの関数 `call_tool` で行います。

- 入力は `{"name": "get_task", "args": {"id": "…"}}` の形です
- 返事は `{"ok": <ツールの結果>}` か `{"error": "<文>"}` です

ツールの名前と引数は `malakt-mahoz api` で出せます。書き込みは、ツールの呼び出し 1 回ずつ `Ctrl/⌘ + Z` で元に戻す段になり、変更履歴にはプラグインの名前が残ります。

1 回の呼び出しは 5 秒、メモリ 64 MiB までで、超えたら止めます。`call_tool` でアプリの返事を待つ間は 5 秒に数えません。コマンドが失敗したら、画面にプラグインの名前とコマンドと理由が出ます。欄が失敗したら、欄に理由が出ます。

## 作り方

Extism の PDK がある言語で作れます。見本は Rust の [examples/plugins/task-markdown](../examples/plugins/task-markdown) です。

```sh
mise run plugin-example     # 見本をビルドして plugin.wasm を作り直す
```

| 言語 | PDK | WASM にするもの |
| --- | --- | --- |
| Rust | [extism-pdk](https://github.com/extism/rust-pdk) | `cargo build --target wasm32-unknown-unknown` |
| Go | [go-pdk](https://github.com/extism/go-pdk) | [TinyGo](https://tinygo.org/) の `tinygo build -target wasip1 -buildmode=c-shared`。1.24 以降のふつうの Go の `GOOS=wasip1 go build -buildmode=c-shared` でも作れるが、ファイルが大きくなる |
| JavaScript | [js-pdk](https://github.com/extism/js-pdk) | `extism-js` |
| ほか | Zig、C、AssemblyScript、.NET、Haskell | 各 PDK の手順 |

## アプリの大きさ

Wasmtime を使う Extism を入れたことで、アプリの実行ファイルは約 15 MB 大きくなりました。コンパイルしたプラグインのキャッシュはディスクに置きません。

## AI からの操作

アプリの中の AI は `list_plugins`、`run_plugin_command`、`set_plugin_enabled`、`plugin_folder`、`set_plugin_default_folder`、`set_plugin_setting` を使えます。有効にするときは承認の画面を出し、ユーザーが「有効にする」を押したときだけ有効になります。

## プラグインのツール

有効なプラグインの `[[tools]]` は、アプリの中の AI と MCP の `tools/list` に `<プラグインの id>__<name>` の名前で出ます。説明の頭には「プラグイン「<name>」のツール。」が付きます。呼ばれると関数 `tool` が動き、その出力が AI と MCP への結果になります。プラグインが呼ぶツールは、ほかの関数と同じく権限の分だけです。

- 毎日の声かけのような読むだけの実行と、MCP の読み取りのみの接続では、`write` の権限がないプラグインのツールだけを使えます
- 無効にしたプラグインと、有効にしたあとでファイルが変わったプラグインのツールは出ません。呼ばれたら、そのことを返します
