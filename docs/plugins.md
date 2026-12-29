# プラグイン

プラグインで、タスクやワークスペースの右クリックのメニューのコマンド、プラグインの設定、タスクの詳細の欄、タスクの一覧の列、アプリの中の AI と MCP のツールを追加できます。プラグインは [WebAssembly](https://webassembly.org/)（WASM）で、[Extism](https://extism.org/) の上で動きます。iPhone と Android では、同じプラグインを [wasmi](https://github.com/wasmi-labs/wasmi) で動かします。許可と上限はどの端末でも同じです。アプリの操作には、MCP やアプリの中の AI と同じツール（[docs/api.md](api.md)）を使います。

![タスクの右クリックのメニューに出た「Markdown でコピー」](images/plugins-task-menu.webp)

## 置く場所

フォルダーの直下に、プラグインごとのフォルダー（`plugin.toml` と WASM のファイル）を置きます。

| フォルダー | 変え方 |
| --- | --- |
| `~/.malakt-mahoz/plugins`（標準） | 設定の「プラグイン」でオフにできる。データベースのフォルダーとは別 |
| 設定で追加したフォルダー | 設定の「プラグイン」の「フォルダーを追加」。いくつでも追加できる |
| 環境変数 `MALAKT_MAHOZ_PLUGINS` のフォルダー | OS のパスの区切り（macOS・Linux は `:`、Windows は `;`）で複数 |

上の表の順に読み、同じ ID のプラグインがあれば先に見つけたものを使います。

```
~/.malakt-mahoz/plugins/
  task-markdown/
    plugin.toml
    plugin.wasm
```

![設定の「プラグイン」の一覧とフォルダー](images/plugins-settings.webp)

## 有効にする

見つけたプラグインは、最初は無効です。設定の「プラグイン」でスイッチを押すと、プラグインに許すこと（権限）、コマンドの場所、詳細の欄、一覧の列、AI と MCP のツールが出ます。「有効にする」を押すと有効になります。ロックが有効なら、パスキーでも確認します。

![有効にするときの確認（権限とコマンドの場所）](images/plugins-approve.webp)

有効にしたときの `plugin.toml` と WASM の中身（ハッシュ）を覚えます。そのあとでファイルが変わったら「変更あり」になり、もう一度有効にするまで動きません。

## URL から追加

設定の「プラグイン」の「URL から追加」に URL を入れて「取得」を押すと、入手元、バージョン、権限を並べた警告が出ます。「追加する」を押すまでファイルは保存しません。追加したプラグインは無効です。スマホでは「追加」のメニューの「URL」から同じように追加し、一覧の更新ボタンで更新します。PC のプロファイルを開いているときは、PC が取得して PC に保存します。有効にする手順は、フォルダーに置いたプラグインと同じです。保存したあとはオフラインでも動きます。

| 入手元 | URL | バージョン |
| --- | --- | --- |
| gist | gist のページか raw の URL | 40 文字のリビジョン |
| GitHub | リポジトリ、フォルダー、ファイル、タグのページの URL | タグ、コミット、ブランチ |
| ほかのサイト | 1 ファイルのプラグインの URL | ファイルの SHA-256 |

- バージョンを空にすると最新を取得します。バージョンを指定すると、更新しても同じバージョンを取得します。バージョンを変えるときは、同じ URL を新しいバージョンでもう一度追加します。
- 更新は、一覧の更新ボタンを押したときだけです。中身が変わっていたら警告をもう一度出し、増えた権限に「追加」と出します。警告を出したあとでプラグインが変わったら更新しません。もう一度取得してください。有効なプラグインは、更新したあとも有効です。取得に失敗したら、今のバージョンを残します。
- 使える URL は https だけです。転送先も同じ条件で確認し、転送は 5 回までです。ホスト名を IP アドレスに変換した結果を接続と転送のたびに確認し、手元のネットワークのアドレスが 1 つでもあれば接続しません。接続には確認した IP アドレスだけを使い、プロキシは使いません。URL に IP アドレスは書けません。ファイルは 1 つ 32 MB、合計 48 MB までです。
- 入手元、取得したリビジョン、中身のハッシュは、プラグインのフォルダーの `source.json` に記録します。保存したあとでファイルが書き換えられたら「変更あり」になり、更新で取得し直すまで有効にできません。
- 更新で使わなくなったファイルは残し、`source.json` の `left` に記録します。プラグインを削除すると、このファイルも削除します。

## 1 ファイルのプラグイン

plugin.toml に中身も書くと、1 ファイルで公開できます。gist に置くときのファイル名は自由です。gist に `.toml` のファイルがいくつもあるときは、`plugin.toml` を使います。

| 中身 | 書き方 |
| --- | --- |
| WASM | `wasm_base64 = "<base64>"` |
| 背景と通知音 | `[[styles]]` と `[[sounds]]` に `file = "<名前>"` と `data = "<base64>"` |
| 訳 | `[[languages]]` の `table` |

```toml
id = "q7xk2mvp"
name = "t4hz9w"
version = "1.0.0"
api = 1
permissions = ["read"]
wasm_base64 = "AGFzbQEAAAA…"

[[commands]]
id = "k3vn8rtc"
title = "h3nd8wzr"
on = "task"
```

## plugin.toml

```toml
id = "task-markdown"          # 英小文字・数字・-（64 文字まで）。承認はこの ID で覚える
name = "Markdown でコピー"     # 1〜60 文字
version = "1.0.0"
api = 1                       # 使う API のバージョン。今は 1
description = "タスクとサブタスクを Markdown のチェックリストにしてコピーする"
permissions = ["read"]        # read・write
wasm = "plugin.wasm"          # 省くと plugin.wasm。plugin.toml のフォルダーの中のファイル

[[commands]]
id = "copy"                   # 英小文字・数字・-
title = "Markdown でコピー"    # メニューに出す名前
on = "task"                   # task（タスクの右クリック）・workspace（ワークスペースの右クリック）

[[settings]]                  # 設定の「プラグイン」のつまみのボタンで変える項目
id = "due"                    # 英小文字・数字・-
title = "期限を付ける"
type = "toggle"               # toggle（オンとオフ）・text（文字、1000 文字まで）・select（options から選ぶ）
default = true                # 省くと toggle はオフ、text は空、select は options の最初

[[settings]]
id = "bar"
title = "進み具合の印"
type = "select"
options = ["■□", "●○"]

[[fields]]                    # タスクの詳細の「説明」の下に出す欄
id = "progress"
title = "サブタスクの進み具合"

[[columns]]                   # タスクの一覧（表）の右に追加する列
id = "subtasks"
title = "サブタスク"

[[watches]]                   # ルーティンの定期実行。5 分ごとに確認する
id = "latest"                 # 英小文字・数字・-
title = "新しい項目"

[[tools]]                     # アプリの中の AI と MCP に出すツール
name = "checklist"            # 英小文字・数字・_。AI と MCP には「<プラグインの id>__<name>」で出る
description = "タスクとサブタスクを Markdown のチェックリストにする"
[tools.input]                 # 引数の JSON Schema（type = "object"）。省くと引数なし
type = "object"
required = ["task_id"]
[tools.input.properties.task_id]
type = "string"
```

書いていない項目があると読み込みません。設定の「プラグイン」に、どのファイルの何が正しくないかが出ます。

| 権限 | 呼べるツール |
| --- | --- |
| `read` | `list_` と `get_` で始まるもの |
| `write` | それ以外（作る・書き換える・削除する） |
| `files` | ツールではなく、次の「ファイルの読み取り」 |

PC のファイルを読むツール（`add_attachment`、`add_schedule_attachment`）と、アプリの中の AI だけのツール（シェル、GitHub、Slack）は呼べません。WASI は付けますが、フォルダーを渡しません（使えるのは時計と乱数など）。ファイルは次の「ファイルの読み取り」で読むだけで、書き込めません。ネットワークは、「通信」の接続先だけです。

## ファイルの読み取り

PC のファイルを読むプラグインは、`permissions` に `"files"` を書きます。どのファイルとフォルダーを読めるかは、ユーザーが有効にするときの確認で「ファイルを追加」「フォルダーを追加」から選びます。あとから、設定の「プラグイン」のつまみのボタンで追加と取り外しができます。フォルダーを選ぶと、中のファイルも読めます。選んだパスは PC ごとの設定で、ほかの端末には渡りません。

ホストの関数 `read_file`（名前空間 `extism:host/user`）で呼びます。

| 入力 | 返事 |
| --- | --- |
| `{}` | `{"ok": {"granted": [{"path": "…", "directory": true}]}}` |
| `{"path": "<フォルダー>"}` | `{"ok": {"entries": [{"name": "…", "directory": false, "size": 1}]}}` |
| `{"path": "<ファイル>"}` | `{"ok": {"size": 1, "text": "…"}}` |
| `{"path": "…", "as": "base64", "offset": 0, "length": 1}` | `{"ok": {"size": 1, "base64": "…"}}` |

パスは絶対パスです。選んだ範囲の外、`..`、リンクで外に出るパスは `{"error": "<文>"}` になります。1 回に読めるのは 8 MB までで、大きいファイルは `offset` と `length` で分けて読みます。`read_file` は関数 `command`・`tool`・`watch`・`event` で使えます。`files` の権限があるプラグインのツールは、読み取りのみの接続と毎日の声かけでは使えません。`hosts` もあるプラグインは、読んだ中身を接続先に送れることを確認の画面に出します。

アプリ内ブラウザのページのツール（`call_page_tool`）には、プラグインで変換した結果を会話に載せずに渡せます。`input` の中の値の所に `{"$file": "<絶対パス>", "as": "<プラグインの id>__<name>"}` を書くと、アプリがそのツールを `{"path": "<絶対パス>"}` で呼び、返った結果に差し替えます。結果が JSON ならその値、ほかは文字になります。見本は [examples/plugins/file-text](../examples/plugins/file-text) です。

## 通信

外のサービスと連携するプラグインは、接続先のホスト名を `plugin.toml` に書きます。

```toml
hosts = ["api.example.com"]
```

接続先は、有効にするときの確認と、URL から追加するときの警告に出ます。ホストの関数 `request`（名前空間 `extism:host/user`）で呼びます。

- 入力: `{"url": "https://api.example.com/…", "method": "GET", "headers": {}, "body": "…"}`。`url` 以外は省けます。`method` は GET・POST・PUT・PATCH・DELETE
- 返事: `{"ok": {"status": 200, "headers": {…}, "body": "…"}}` か `{"error": "<文>"}`

接続できるのは、`hosts` に書いたホストの https だけです。名前の変換先が手元のネットワークなら接続しません。転送は追わず、`status` と `location` をそのまま返します。返事は UTF-8 の文字で 8 MB まで、待ち時間は 60 秒までで、待つ間は 1 回の呼び出しの 5 秒に数えません。`request` は関数 `command`・`tool`・`watch`・`event` で使えます。接続先があるプラグインのツールは、`write` の権限があるものと同じく、読み取りのみの接続と毎日の声かけでは使えません。

## 表示言語

設定の「言語・Language」の「言語を追加する」か、bot に頼むと、最初から入っているスキル「言語を追加する」で bot が訳してプラグインを作ります。手で作るときは次のとおりです。

次のコマンドで、表示言語のプラグインを作ります。書くのは、できた `words.tsv` の 3 列目だけです。

```sh
malakt-mahoz language fr Français ~/.malakt-mahoz/plugins
```

`language-fr/` に `plugin.toml` と `words.tsv` ができます。同じ名前のフォルダーがあると、書かずにエラーにします。`words.tsv` は UTF-8 のタブ区切りで、1 列目が元の文、2 列目が英語、3 列目が訳です。表計算アプリで編集できます。訳が空の行は英語、英語もない文は日本語で出ます。`plugin.toml` の `[[languages]]` は `id` が言語のコード（小文字、`fr` や `pt-br`）、`title` が一覧に出す名前、`file` が訳のファイルです。`file` の代わりに `table = '''` と `'''` の間へ `words.tsv` の中身を書くと、`plugin.toml` の 1 ファイルだけになります。

設定の「プラグイン」で有効にした言語だけが選べます。訳のファイルを変えたら、もう一度有効にするまで使いません。

訳は文字としてだけ扱います。次のどれかがあると、行の番号と理由を出して、プラグイン全体を読み込みません。

- 制御文字、エスケープシーケンス、文字の向きを変える文字、見えない文字、私用領域の文字
- 元の文にない改行、リンク、`<` `>` `[` `]` `` ` `` `\`
- 元の文と違う `{ }` の名前
- 元の文か英語の長いほうの 4 倍に 40 文字を足した長さを超える訳
- 4 MB を超えるファイル、UTF-8 でないファイル、`plugin.toml` のフォルダーの外のファイル、シンボリックリンク

削除、許可、ロック、サインインの文と、確認のボタンは訳せません。雛形にも入れず、書いてあっても使いません。bot と MCP に渡す文、bot の確認文、ツールの結果にも、プラグインの訳は入りません。

## 設定

`[[settings]]` があるプラグインは、設定の「プラグイン」の行につまみのボタンが出ます。押すと設定の画面が開き、オンとオフはスイッチ、文字は入力欄（Enter か、ほかを押したときに保存）、選ぶものはメニューで変えます。値は変えた項目だけを保存するので、画面を開いている間に AI がほかの項目を変えても、古い値に戻しません。保存先はプラグインごとの設定 `plugins.values.<id>` です。

設定の値は、どの関数の入力にも `settings`（項目の id → 値。保存していない項目は `default`）で渡ります。

## 中身（ABI）

WASM は、使うものの関数を出します。入力と出力は JSON です。出力にほかの項目があると失敗にします。

| 関数 | いつ呼ぶか | 入力 | 出力 |
| --- | --- | --- | --- |
| `command` | 右クリックのコマンドを押したとき | `{"command": "<コマンドの id>", "task_id": "…", "settings": {…}}`（`on = "task"`）か `{"command": "…", "workspace_id": "…", "settings": {…}}`（`on = "workspace"`） | `{"notice": "画面に出す知らせ", "copy": "クリップボードに入れる文字"}`。どちらも省けます。空の出力でもかまいません |
| `field` | 詳細を開いたとき、データが変わったとき | `{"field": "<欄の id>", "task_id": "…", "settings": {…}}` | `{"markdown": "欄に出す Markdown"}`。`null` か空なら欄を出しません |
| `column` | 一覧を出したとき、一覧かデータが変わったとき | `{"column": "<列の id>", "task_ids": ["…"], "settings": {…}}`（今出ているタスク） | `{"values": {"<タスクの id>": "セルの文字（200 文字まで）"}}`。ないタスクのセルは空 |
| `tool` | AI か MCP がツールを呼んだとき | `{"tool": "<ツールの name>", "args": {…}, "settings": {…}}` | ツールの結果として返す文字（ふつうは JSON）。空なら `{}` |
| `watch` | ルーティンで選んだ定期実行を確認するとき（5 分ごと） | `{"watch": "<定期実行の id>", "settings": {…}}` | `{"state": "確認した内容（100000 文字まで）"}`。`null` か空なら前の内容のままにします |
| `event` | タスクが追加・完了されたとき（1 分ごとに確認） | `{"event": "added" か "completed", "tasks": [{"id": "…", "title": "…"}], "settings": {…}}` | 使いません |

ルーティンの「プラグイン」で定期実行を選ぶと、アプリが開いている間、`state` が前回と変わったときだけ bot が指示を実行します。bot には今回と前回の `state` が渡ります。最初の確認では実行しません。`watch` が呼べるのは読むツールと `hosts` の接続先です。

`event` を受け取るには、`plugin.toml` に `events = ["added", "completed"]` のように書きます（`[[…]]` の行より前）。アプリが開いている間、前回のあとに追加・完了されたタスクを、全部のワークスペースからまとめて渡します。有効にする前の分は渡しません。bot・AI・プラグインが行った変更と、同期で入った変更は対象外です。関数が失敗したときは通知を出し、次の確認で同じ分をもう一度渡します。`event` が呼べるのは `permissions` のツールと `hosts` の接続先です。

詳細の欄と一覧の列は描くたびに作り直すので、`write` の権限があっても読むツールだけを呼べます。一覧の列は、表の幅に入る分だけ出し、入らない列は出しません。見出しにホバーすると、プラグインの名前が出ます。列を作れなかったときは、見出しが赤くなり、画面のエラーに理由が出ます。

アプリの操作は、ホストの関数 `call_tool`（名前空間 `extism:host/user`）で行います。

- 入力: `{"name": "get_task", "args": {"id": "…"}}`
- 返事: `{"ok": <ツールの結果>}` か `{"error": "<文>"}`

ツールの名前と引数は `malakt-mahoz api` で出せます。書き込みは、ツールの呼び出し 1 回ずつ元に戻す段になり（`Ctrl/⌘ + Z`）、変更履歴にはプラグインの名前が残ります。

1 回の呼び出しは 5 秒（`call_tool` でアプリの返事を待つ間は数えません）、メモリ 64 MiB までで、超えたら止めます。コマンドが失敗したら、画面にプラグインの名前とコマンドと理由が出ます。欄が失敗したら、欄に理由が出ます。

## 作り方

Extism の PDK がある言語で作れます。見本は Rust です（[examples/plugins/task-markdown](../examples/plugins/task-markdown)）。

```sh
mise run plugin-example     # 見本をビルドして plugin.wasm を作り直す
```

| 言語 | PDK | WASM にするもの |
| --- | --- | --- |
| Rust | [extism-pdk](https://github.com/extism/rust-pdk) | `cargo build --target wasm32-unknown-unknown` |
| Go | [go-pdk](https://github.com/extism/go-pdk) | [TinyGo](https://tinygo.org/)（`tinygo build -target wasip1 -buildmode=c-shared`）。ふつうの Go（1.24 以降、`GOOS=wasip1 go build -buildmode=c-shared`）でも作れるが、ファイルが大きくなる |
| JavaScript | [js-pdk](https://github.com/extism/js-pdk) | `extism-js` |
| ほか | Zig、C、AssemblyScript、.NET、Haskell | 各 PDK の手順 |

## アプリの大きさ

Extism（Wasmtime）を入れたことで、アプリの実行ファイルは約 15 MB 大きくなりました。コンパイルしたプラグインのキャッシュはディスクに置きません。

## AI から

アプリの中の AI は `list_plugins`、`run_plugin_command`、`set_plugin_enabled`、`plugin_folder`、`new_language_plugin`、`set_plugin_default_folder`、`set_plugin_setting` を使えます。有効にするときは承認の画面を出し、ユーザーが「有効にする」を押したときだけ有効になります。

## プラグインのツール

有効なプラグインの `[[tools]]` は、アプリの中の AI と MCP（`tools/list`）に `<プラグインの id>__<name>` の名前で出ます。説明の頭には「プラグイン「<name>」のツール。」が付きます。呼ばれると関数 `tool` が動き、その出力が AI と MCP への結果になります。プラグインが呼ぶツールは、ほかの関数と同じく権限の分だけです。

- 毎日の声かけのような読むだけの実行と、MCP の読み取りのみの接続では、`write` の権限がないプラグインのツールだけを使えます
- 無効にしたプラグインと、有効にしたあとでファイルが変わったプラグインのツールは出ません。呼ばれたら、そう返します

## 時計・会話の背景と通知音

デスクトップのタイマーとポモドーロのパレット、bot の設定の「背景」には、同じプラグインの素材が並びます。標準の 8 背景と 20 音も [studio](../crates/app/plugins/studio/plugin.toml) にまとまっています。標準の素材はアプリに同梱しています。

自分の素材を追加するには、プラグインのフォルダーの下に新しいフォルダーを作り、次の `plugin.toml` と画像・音声を一緒に置きます。設定の「プラグイン」で有効にすると選べます。素材だけのプラグインは WASM や権限が不要です。ファイルを変えたら読み込み直して、もう一度有効にします。素材のファイル名にはフォルダーを含めず、合計 32 MB までにします。

```toml
id = "q7xk2mvp"
name = "朝の窓辺"
version = "1"
api = 1

[[styles]]
id = "k3vn8rtc"
title = "空"
file = "k3vn8rtc.png"
css = "accent-color: #14778c; font-family: serif"

[[sounds]]
id = "h3nd8wzr"
title = "雫"
file = "h3nd8wzr.wav"
```

- 背景と通知音のうち、使う項目だけ書けます。背景の画像を省くときは、たとえば `css = "background-color: #92dbcc; --gradient-end: #e6ecbc"` と書きます。画像は PNG・JPEG・SVG、音は WAV・MP3・FLAC・Ogg Vorbis を使えます。
- `css` は色の指定（`background-color`、`--gradient-end`、`color`、`accent-color` は `#RRGGBB`）と時計の `font-family`（`mono`、`sans`、`serif`、`bold`、`light`）を読みます。スクリプトや外部 URL は実行しません。bot の会話では背景と文字色が反映されます。
- アプリの AI は `list_plugins` の `styles` と `sounds` から ID を選べます。この例では `timer` に `{"action":"set","background":"plugin:q7xk2mvp/k3vn8rtc","sound":"plugin:q7xk2mvp/h3nd8wzr"}` を渡します。bot ごとの背景は `update_ai_bot` の `background` に同じ背景 ID を指定します。
- 時計には `create_image` が返した画像名の先頭に `image:` を付けて指定することもできます。プラグインのスタイルに `css` を重ね、その上から個別の `accent` と `font` が適用されます。各項目は空文字で標準に戻ります。
