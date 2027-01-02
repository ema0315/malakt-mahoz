# Malakt Mahoz

[![CI](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ema0315/malakt-mahoz)](https://github.com/ema0315/malakt-mahoz/releases/latest)
[![License](https://img.shields.io/github/license/ema0315/malakt-mahoz)](LICENSE)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)

AI時代のタスク管理ツール

[English](README.md) | 日本語 | [한국어](README.ko.md) | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md)

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/list-dark.webp"><img alt="タスクの一覧" src="docs/images/list-light.webp"></picture>

<table>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/home-dark.webp"><img alt="ホーム" src="docs/images/home-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/detail-dark.webp"><img alt="タスクの詳細" src="docs/images/detail-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/date-dark.webp"><img alt="開始と期限の入力" src="docs/images/date-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/panes-dark.webp"><img alt="ペイン" src="docs/images/panes-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/stats-dark.webp"><img alt="統計" src="docs/images/stats-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ai-dark.webp"><img alt="AI bot とターミナル" src="docs/images/ai-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/browser-dark.webp"><img alt="アプリ内ブラウザのダウンロード" src="docs/images/browser-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/settings-dark.webp"><img alt="設定" src="docs/images/settings-light.webp"></picture></td></tr>
<tr><td colspan="2" align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/pomodoro-dark.webp"><img alt="ポモドーロ" src="docs/images/pomodoro-light.webp" width="320"></picture></td></tr>
</table>

<div align="center">

## インストール

macOS / Linux

```sh
curl -fsSL https://malakt-mahoz.ema0315.link/install.sh | sh
```

Windows PowerShell

```powershell
irm https://malakt-mahoz.ema0315.link/install.ps1 | iex
```

**[ホームページ](https://malakt-mahoz.ema0315.link/ja)**

</div>

## 機能

| 機能 | 内容 |
|---|---|
| ワークスペース | 入れ子 |
| タスク | 状態、優先度、URL、開始と期限、進捗、ラベル、サブタスク、Markdown の説明、自分・AI・外のエージェントを分けた変更履歴 |
| 予想工数と所要時間 | 所要時間の数え始めと終わりを全体・ワークスペース・タスクで指定。統計も同じ 3 つの単位 |
| 担当者 | 名前だけで登録し、RACI の役を設定。複数人は 1 人ずつ完了 |
| コメント | Markdown、ピン留め、メンション、完了報告、説明へのレビューコメント、ファイルの添付 |
| 添付ファイル | 1 ファイル 100 MiB。超えるファイルは zip に圧縮 |
| タスクの初期値 | ワークスペースごとの担当者・期限・優先度・ラベル・説明の雛形 |
| 検索 | タイトル・説明・ラベル・担当者・URL・コメント・添付のファイル名・アーティファクトの題 |
| ホーム | 期限が 30 日以内と期限切れのタスク |
| 繰り返し | 毎日・平日・毎週・毎月・毎年と数日・数週ごと。AI への指示も指定 |
| 定時タスク | 決まった時刻に雛形から作成 |
| bot のルーティン | 決まった時刻に bot が指示を実行し、結果を通知 |
| 通知 | 期限の予告、完了報告、タイマーとポモドーロの終了 |
| ペイン | 画面を分割し、配置をプリセットに保存 |
| カスタマイズ | テーマ 13 個、レイアウト、密度、背景画像、書体、色、自作テーマ |
| マルチウィンドウ | `Ctrl/⌘ + N`。上のバーの右クリックで常に最前面に表示。Linux は X11 のセッション |
| ポモドーロ | 作業時間をタスクに記録。再生中の音楽の再生・一時停止 |
| タイマー | カウントダウンとストップウォッチ |
| プロファイル | タスク・bot・設定・見た目を分け、同時に使用 |
| ロック | Windows Hello・Touch ID・fprintd のパスキー。`Ctrl + Shift + L`、macOS は `⇧⌘L`。自動ロック |
| エクスポートとインポート | 全データを zip 1 つで移行 |
| 外部通知 | 標準はオフ。正規表現に一致した通知をメインの bot がタスク化 |
| ほかのツールから取り込み | Notion・Redmine・Backlog・ClickUp のエクスポート、Slack のリマインダーと Slack リスト |
| 双方向の同期 | 標準はオフ。CalDAV・Notion・Redmine・Backlog・ClickUp・Slack リスト |
| リマインダーとの連携 | 標準はオフ。macOS の「リマインダー」と同期、Windows の通知を予約 |
| スタートアップ | 標準はオフ |
| 自動アップデート | GitHub Releases から更新 |
| 完了チケット | コマンドからタスクを完了 |
| bots | `Ctrl/⌘ + J` |
| アーティファクト | AI bot が作る HTML・Markdown のページ。JavaScript と localStorage に対応 |
| ターミナル | アプリ内の WSL や zsh で Claude Code を実行 |
| ターミナル版 | `malakt` で同じタスク・bot・シェルをターミナルに表示 |
| MCP サーバー | 外のエージェントからタスクを読み書き。アクセスキーごとの権限、キーなしの条件、HTTP のポート |
| プラグイン | WASM のプラグインで右クリックのコマンドを追加。権限を承認して有効化 |

## 動作を保証する OS

動作を保証するのは次のバージョンです。古い OS でも動くことがあります。

| OS | バージョン |
| --- | --- |
| macOS | 27.3.1 以降 |
| Windows | Windows 11 26H2 以降 |
| Linux | Ubuntu 26.04 LTS 以降 |
| Android | 17 以降 |
| iOS | 27.3.1 以降 |

## 起動とビルド

[mise](https://mise.jdx.dev/) を使います。

```sh
mise install        # Rust を入れる
mise run dev        # 開発用に起動
mise run start      # リリースビルドで起動
mise run first-run  # 初回起動の状態、データは target/first-run
mise run tui        # ターミナル版を起動
mise run build      # 手元で使う target/release/malakt-mahoz
mise run dist       # 配布用の target/dist/malakt-mahoz
```

Linux では次のライブラリが必要です。Ubuntu の場合は次のとおりです。

```sh
sudo apt-get install clang pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev libasound2-dev libzstd-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev
```

データベースは OS のデータ用フォルダの `malakt-mahoz/data.sqlite3` です。ほかのプロファイルは `malakt-mahoz/profiles/<ID>/` です。環境変数 `MALAKT_MAHOZ_DB` で場所を変えられます。

## テスト

```sh
mise run test     # 単体テストと e2e
mise run lint     # 書式と clippy（main の CI では書式は Linux のみ、clippy は OS ごと）
mise run hooks    # コミット前のフックを入れる
mise run bench    # 1 万件のタスクでの時間
mise run mutants  # ミューテーションテスト、cargo-mutants が必要
mise run api      # api/*.tsp からツールの一覧を生成
```

## ドキュメント

- [モバイル版と同期](docs/mobile.md)
- [繰り返し](docs/repeat.md)
- [定時タスク](docs/schedule.md)
- [bot のルーティン](docs/routine.md)
- [完了チケット](docs/tickets.md)
- [bots](docs/ai.md)
- [アーティファクト](docs/artifacts.md)
- [ターミナル](docs/terminal.md)
- [ターミナル版](docs/tui.md)
- [MCP](docs/mcp.md)
- [API の定義](docs/api.md)
- [リマインダーとの連携](docs/reminders.md)
- [スタートアップ](docs/startup.md)
- [CalDAV との同期](docs/caldav.md)
- [Notion との同期](docs/notion.md)
- [Redmine との同期](docs/redmine.md)
- [Backlog との同期](docs/backlog.md)
- [ClickUp との同期](docs/clickup.md)
- [Slack リストとの同期](docs/slack.md)
- [取り込み](docs/import.md)
- [ポモドーロ](docs/pomodoro.md)
- [タイマー](docs/timer.md)
- [自動アップデート](docs/update.md)
- [エクスポートの形式](docs/export.md)

Android 版のページ翻訳は ML Kit の [Google Translate](https://cloud.google.com/translate) を使います。ML Kit の利用状況の計測値は Google に送られます。

## ライセンス

Apache-2.0
