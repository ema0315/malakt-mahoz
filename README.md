# Malakt Mahoz

[![CI](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ema0315/malakt-mahoz)](https://github.com/ema0315/malakt-mahoz/releases/latest)
[![License](https://img.shields.io/github/license/ema0315/malakt-mahoz)](LICENSE)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)

AI時代のタスク管理ツール 

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/list-dark.webp"><img alt="タスクの一覧" src="docs/images/list-light.webp"></picture>
<sub>タスクの一覧</sub>

<table>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/home-dark.webp"><img alt="ホーム" src="docs/images/home-light.webp"></picture><br><sub>ホーム</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/detail-dark.webp"><img alt="タスクの詳細" src="docs/images/detail-light.webp"></picture><br><sub>タスクの詳細</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/date-dark.webp"><img alt="開始と期限の入力" src="docs/images/date-light.webp"></picture><br><sub>開始と期限の入力</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/panes-dark.webp"><img alt="ペイン" src="docs/images/panes-light.webp"></picture><br><sub>ペイン</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/stats-dark.webp"><img alt="統計" src="docs/images/stats-light.webp"></picture><br><sub>統計</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ai-dark.webp"><img alt="AI bot とターミナル" src="docs/images/ai-light.webp"></picture><br><sub>AI bot とターミナル</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/browser-dark.webp"><img alt="アプリ内ブラウザのダウンロード" src="docs/images/browser-light.webp"></picture><br><sub>アプリ内ブラウザのダウンロード</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/settings-dark.webp"><img alt="設定" src="docs/images/settings-light.webp"></picture><br><sub>設定</sub></td></tr>
<tr><td colspan="2" align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/pomodoro-dark.webp"><img alt="別ウィンドウのポモドーロ" src="docs/images/pomodoro-light.webp" width="320"></picture><br><sub>別ウィンドウのポモドーロ</sub></td></tr>
</table>

## 機能

| 機能 | できること |
| --- | --- |
| ワークスペース | 入れ子にできます。タスクはどこにも入れずに置くこともできます |
| タスク | 状態、優先度、URL、開始と期限、進捗、ワークスペースごとのラベル、サブタスク、Markdown の説明、変更履歴を持ちます。URL はいくつでも付けられ、タイトルの下に並び、押すとアプリ内ブラウザで開きます。開始と期限は「明日」「11/27 14時」のように入力し、一覧では「11/24～11/27」か「あと 3 日」で出ます。変更履歴には、誰がいつ作り、何をどう変えたかを、自分・AI・外のエージェントに分けて残します |
| [予想工数と所要時間](docs/timing.md) | 予想工数は「1日3時間」のように月・日・時間・分を組み合わせて決めます。所要時間をどこから数えてどこで終わりにするかを、全体・ワークスペース・タスクで選べます。統計はタスク・ワークスペース・全体で出ます |
| 担当者 | 名前だけで登録でき、RACI の役を付けられます。複数人のときは 1 人ずつ完了にできます |
| コメント | Markdown、ピン留め、`@名前`、完了報告、説明の文章に付けるレビューコメント、コメントして完了・中止にしてコメント・再開してコメント、ファイルの添付があります。担当者が完了にするのは自分の分です。ファイルは貼り付けとドロップで添付でき、画像はその場で出ます |
| 添付ファイル | 1 ファイル 10 MiB、1 タスク 500 件まで |
| タスク追加時の標準 | ワークスペースごとに担当者・期限・優先度・ラベル・説明の雛形を決めます |
| 一覧 | タイトル・説明・ラベル・担当者・URL・コメント・添付のファイル名・アーティファクトの題からの検索、絞り込み、並べ替え、複数選択での一括変更 |
| ホーム | 期限が 30 日以内のタスクと期限が過ぎたタスク |
| [繰り返し](docs/repeat.md) | 毎日・平日・毎週◯曜・毎月◯日・毎年と、何日・何週間ごと。時刻が来ると次の回のタスクを作ります。回を作ったときに AI に頼むことも書けます |
| [定時タスク](docs/schedule.md) | ワークスペースごとに、決まった時刻が来るたびに、タスクと同じ項目と AI への指示を入れた雛形から新しいタスクを作ります |
| [bot のルーティン](docs/routine.md) | ワークスペースごとに、決まった時刻が来るたびに bot が指示を実行し、結果を通知に出します。今すぐ 1 回実行もできます |
| [通知](docs/notices.md) | 何分前・何日前に知らせるかを選べる期限が近いタスク、ほかの人からの完了報告、タイマーとポモドーロの終わり |
| ペイン | 画面を分けて、配置に名前を付けてプリセットとして保存します |
| カスタマイズ | テーマ 13 個、レイアウト、密度、背景の画像、画面と等幅の書体の優先順、色。自分のテーマを保存できます |
| マルチウィンドウ | `Ctrl/⌘ + N` で開きます。どのウィンドウも、上のバーの右クリックの「常に最前面に表示」で最前面に出せます。出している間はバーの右にピンが出て、押すと元に戻ります。ウィンドウごとに覚えて、次に開いたときも最前面に出ます。Linux では X11 のセッションだけで使えます |
| [ポモドーロ](docs/pomodoro.md) | 別ウィンドウで、タスクを選んで作業と休憩を測り、作業時間をタスクに残します。作業や休憩の始まりに OS で再生中の音楽を再生・一時停止できます |
| [タイマー](docs/timer.md) | 別ウィンドウのカウントダウンとストップウォッチ。カウントダウンが 0 になると通知が出ます |
| [プロファイル](docs/profiles.md) | Chrome のプロファイルのように、タスク・bot・設定・見た目を丸ごと分けて、別のウィンドウで同時に使います。プロファイルごとにアプリのアイコンに印を付けられます |
| [ロック](docs/lock.md) | OS のパスキーでロックします。`Ctrl + Shift + L` か、上のバーの右クリックでロックし、macOS のキーは `⇧⌘L` です。操作がないときに自動でロックする時間を選べます。ロック中も OS の通知は届きます |
| エクスポート / インポート | 全データを zip 1 つに書き出し、別の端末で取り込みます |
| [ほかのツールからの取り込み](docs/import.md) | Notion・Redmine・Backlog・ClickUp のエクスポートと、Slack のリマインダー・Slack リスト。同じものは二度取り込みません |
| [リマインダーとの連携](docs/reminders.md) | 標準はオフ。macOS の「リマインダー」と同期し、Windows では通知を予約します |
| [スタートアップ](docs/startup.md) | 標準はオフ。PC にログインしたときに起動します |
| [CalDAV との同期](docs/caldav.md) | 標準はオフ。CalDAV のサーバーのタスクを、ワークスペースと両方向に同期します |
| [Notion との同期](docs/notion.md) | 標準はオフ。Notion のデータベースを、ワークスペースと両方向に同期します |
| [Redmine との同期](docs/redmine.md) | 標準はオフ。Redmine のプロジェクトのチケットを、ワークスペースと両方向に同期します |
| [Backlog との同期](docs/backlog.md) | 標準はオフ。Backlog のプロジェクトの課題を、ワークスペースと両方向に同期します |
| [ClickUp との同期](docs/clickup.md) | 標準はオフ。ClickUp のリストのタスクを、ワークスペースと両方向に同期します |
| [Slack リストとの同期](docs/slack.md) | 標準はオフ。Slack リストの項目を、Slack CLI でワークスペースと両方向に同期します |
| [自動アップデート](docs/update.md) | GitHub Releases の新しい版に入れ替えます |
| [完了チケット](docs/tickets.md) | コマンドからタスクを完了にします |
| [bots](docs/ai.md) | `Ctrl/⌘ + J` で開きます |
| [アーティファクト](docs/artifacts.md) | AI bot が作る、HTML か Markdown の 1 枚のページ。JavaScript と localStorage が使え、タスクの詳細・説明・コメント・AI bot の返事のチップからアプリ内ブラウザで開きます |
| [ターミナル](docs/terminal.md) | アプリの中で WSL や zsh を開き、エージェントの CLI をそのまま動かします |
| [MCP サーバー](docs/mcp.md) | エージェントからタスクを読み書きします。アクセスキーで、エージェントごとに読み取りのみか、ロック中も使えるかを選べます。キーなしで使える時間帯とロック中の扱いも決められ、HTTP のポートでも開けます |
| [プラグイン](docs/plugins.md) | WASM のプラグインで、タスクやワークスペースの右クリックにコマンドを追加します。動くのは、許す権限を確認して承認したプラグインだけです |

## 起動とビルド

[mise](https://mise.jdx.dev/) を使います。

```sh
mise install        # Rust を入れる
mise run dev        # 開発用に起動する
mise run start      # リリースビルドで起動する
mise run build      # 手元で使う target/release/malakt-mahoz を作る
mise run dist       # 配布する target/dist/malakt-mahoz を作る
```

Ubuntu では、次のライブラリが要ります。

```sh
sudo apt-get install clang pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev libasound2-dev libzstd-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev
```

データベースは OS のデータ用フォルダの `malakt-mahoz/data.sqlite3` です。ほかのプロファイルのデータベースは `malakt-mahoz/profiles/<ID>/` にあります。環境変数 `MALAKT_MAHOZ_DB` で場所を変えられます。

## テスト

```sh
mise run test       # ユニットテストとシナリオテスト
mise run lint       # 書式と clippy
mise run verify     # 書式、clippy、テスト
mise run hooks      # コミットの前に verify を走らせるフックを入れる
mise run bench      # 1 万件のタスクでの一覧・検索・エクスポートの時間
mise run mutants    # cargo-mutants でミューテーションテスト
mise run api        # api/*.tsp の API の定義からツールの一覧を作り直す
```

## ドキュメント

`docs/` の文書は、`site/` の SvelteKit でドキュメントサイトにもなります。`mise run site` で手元で開けます。文書を追加したら、`site/src/lib/nav.ts` の並びにも追加します。

- [繰り返しのタスク](docs/repeat.md)
- [定時タスク](docs/schedule.md)
- [bot のルーティン](docs/routine.md)
- [完了チケット](docs/tickets.md)
- [bots](docs/ai.md)
- [アーティファクト](docs/artifacts.md)
- [ターミナル](docs/terminal.md)
- [エージェントから使う MCP サーバー](docs/mcp.md)
- [API の定義](docs/api.md)
- [リマインダーとの連携](docs/reminders.md)
- [スタートアップ](docs/startup.md)
- [CalDAV との同期](docs/caldav.md)
- [Notion との同期](docs/notion.md)
- [Redmine との同期](docs/redmine.md)
- [Backlog との同期](docs/backlog.md)
- [ClickUp との同期](docs/clickup.md)
- [Slack リストとの同期](docs/slack.md)
- [ほかのツールからの取り込み](docs/import.md)
- [ポモドーロ](docs/pomodoro.md)
- [タイマー](docs/timer.md)
- [自動アップデート](docs/update.md)
- [エクスポートの形式](docs/export.md)
- [設計](docs/design.md)
- [テストとリリース](docs/testing.md)

## ライセンス

Apache-2.0
