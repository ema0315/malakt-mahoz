# 機能の依存グラフ

矢印は「使う」。コードの `crate::` と `malakt_*::` の参照を機能ごとにまとめた。太い矢印は参照が 10 か所以上。色の付いた箱がその節の機能。

## クレート

```mermaid
flowchart LR
  app --> core
  app --> ai
  app --> passkey
  app --> reminders
  app --> update
  app --> term
  app --> autostart
  app --> guard
  app --> caldav
  app --> catch
  app --> media
  app --> plugins
  ai --> core
  ai --> term
  core --> reminders
  core --> caldav
```

## タスクのまわり

```mermaid
flowchart LR
  classDef here fill:#fde68a,stroke:#92400e
  f00["タスク"]:::here
  f01["ワークスペース"]:::here
  f02["コメント"]:::here
  f04["検索"]:::here
  f17["繰り返し"]:::here
  f18["定時タスク"]:::here
  f16["ルーティン"]:::here
  f15["スキル"]:::here
  f31["工数と所要時間"]:::here
  f32["完了チケット"]:::here
  f20["通知"]:::here
  f21["リマインダー"]:::here
  f22["外部同期"]:::here
  f06["bot"]
  f11["アプリ内ブラウザ"]
  f13["アーティファクト"]
  f05["ペイン"]
  f23["リンクの読み取り"]
  f00 --> f06
  f00 --> f13
  f00 --> f02
  f00 --> f22
  f00 ==> f31
  f00 --> f04
  f00 --> f17
  f01 --> f06
  f01 --> f00
  f01 --> f05
  f02 --> f06
  f02 --> f11
  f02 --> f13
  f02 --> f00
  f02 --> f23
  f17 --> f00
  f18 --> f00
  f18 --> f16
  f18 --> f31
  f18 --> f17
  f18 --> f20
  f16 --> f00
  f16 --> f17
  f16 --> f20
  f15 --> f00
  f31 --> f00
  f32 --> f00
  f32 --> f20
  f20 --> f00
  f21 --> f00
  f21 --> f20
  f22 --> f06
  f22 --> f00
  f22 --> f21
  f22 --> f23
  f22 --> f31
```

## bot と AI

```mermaid
flowchart LR
  classDef here fill:#fde68a,stroke:#92400e
  f06["bot"]:::here
  f07["会話の一覧"]:::here
  f08["AI のツール"]:::here
  f14["AI の設定"]:::here
  f09["エージェントの CLI"]:::here
  f23["リンクの読み取り"]:::here
  f13["アーティファクト"]:::here
  f24["MCP"]:::here
  f25["プラグイン"]:::here
  f19["外部通知"]:::here
  f11["アプリ内ブラウザ"]
  f02["コメント"]
  f29["スタートアップ"]
  f30["タイマーとポモドーロ"]
  f00["タスク"]
  f10["ターミナル"]
  f12["ダウンロードと印刷"]
  f27["プロファイル"]
  f05["ペイン"]
  f21["リマインダー"]
  f16["ルーティン"]
  f15["スキル"]
  f26["ロック"]
  f01["ワークスペース"]
  f32["完了チケット"]
  f18["定時タスク"]
  f31["工数と所要時間"]
  f34["常に最前面"]
  f17["繰り返し"]
  f28["自動更新"]
  f33["設定"]
  f06 ==> f08
  f06 --> f14
  f06 --> f24
  f06 ==> f11
  f06 ==> f09
  f06 ==> f02
  f06 ==> f00
  f06 ==> f10
  f06 --> f25
  f06 ==> f05
  f06 ==> f23
  f06 --> f16
  f06 --> f01
  f06 --> f19
  f06 --> f34
  f06 --> f17
  f06 --> f33
  f07 --> f06
  f07 --> f00
  f08 ==> f06
  f08 --> f11
  f08 --> f09
  f08 --> f29
  f08 --> f30
  f08 --> f00
  f08 --> f10
  f08 --> f25
  f08 --> f05
  f08 --> f21
  f08 --> f23
  f08 --> f26
  f08 --> f19
  f08 --> f34
  f08 --> f28
  f08 --> f33
  f14 ==> f06
  f14 --> f09
  f14 ==> f00
  f14 --> f10
  f14 --> f16
  f14 --> f15
  f14 ==> f19
  f14 --> f18
  f14 --> f31
  f14 --> f17
  f09 --> f08
  f23 --> f09
  f13 --> f08
  f13 --> f11
  f13 --> f00
  f13 --> f12
  f13 --> f25
  f24 --> f08
  f24 --> f06
  f24 --> f29
  f24 --> f00
  f24 --> f10
  f24 --> f25
  f24 --> f27
  f24 --> f26
  f24 --> f32
  f24 --> f34
  f25 --> f08
  f25 --> f24
  f25 --> f06
  f19 --> f00
  f19 --> f10
  f19 --> f27
```

## ウィンドウとアプリ

```mermaid
flowchart LR
  classDef here fill:#fde68a,stroke:#92400e
  f05["ペイン"]:::here
  f10["ターミナル"]:::here
  f11["アプリ内ブラウザ"]:::here
  f12["ダウンロードと印刷"]:::here
  f30["タイマーとポモドーロ"]:::here
  f34["常に最前面"]:::here
  f33["設定"]:::here
  f27["プロファイル"]:::here
  f26["ロック"]:::here
  f28["自動更新"]:::here
  f29["スタートアップ"]:::here
  f35["見張り"]:::here
  f08["AI のツール"]
  f24["MCP"]
  f06["bot"]
  f13["アーティファクト"]
  f09["エージェントの CLI"]
  f02["コメント"]
  f00["タスク"]
  f23["リンクの読み取り"]
  f07["会話の一覧"]
  f19["外部通知"]
  f31["工数と所要時間"]
  f20["通知"]
  f05 --> f08
  f05 --> f24
  f05 ==> f06
  f05 --> f02
  f05 --> f30
  f05 --> f00
  f05 ==> f10
  f05 --> f07
  f05 --> f34
  f10 --> f08
  f10 ==> f24
  f10 --> f06
  f10 ==> f11
  f10 ==> f09
  f10 --> f12
  f10 --> f27
  f11 --> f08
  f11 ==> f13
  f11 --> f02
  f11 --> f00
  f11 ==> f10
  f11 ==> f12
  f11 --> f27
  f11 --> f05
  f11 --> f23
  f11 ==> f19
  f11 --> f34
  f11 --> f33
  f12 --> f11
  f12 --> f00
  f12 --> f10
  f12 --> f05
  f30 --> f00
  f30 --> f27
  f30 --> f05
  f30 --> f34
  f30 --> f33
  f30 --> f20
  f34 --> f06
  f34 --> f30
  f34 --> f05
  f33 --> f06
  f33 --> f00
  f33 --> f27
  f33 --> f31
  f27 --> f24
  f27 --> f06
  f27 --> f29
  f27 --> f33
  f28 --> f24
  f28 --> f27
  f28 --> f05
  f29 --> f27
```

## 基盤

どの機能も使うので、上の図から外した。

| 基盤 | モジュール |
| --- | --- |
| 保存 | `core:store`, `core:schema`, `core:archive`, `core:cache`, `core:undo`, `core:text`, `app:db` |
| プロセス分け | `app:ipc`, `app:child` |
| 画面の基盤 | `app:render`, `app:state`, `app:feel`, `app:press`, `app:part`, `app:shadow`, `app:shimmer`, `app:motion`, `app:caret`, `app:image_view`, `app:scroll`, `app:autoscroll`, `app:date_pick`, `app:cell_menu`, `app:lib`, `app:main`, `app:theme`, `app:fonts`, `app:icons`, `core:icon` |

## 機能とモジュール

| 機能 | モジュール | 使う | 使われる |
| --- | --- | --- | --- |
| タスク | `core:model`, `core:view`, `core:history`, `core:diff`, `core:attachment`, `core:bulk`, `core:defaults`, `core:tasklink`, `core:attachmentlink`, `core:when`, `core:calendar`, `core:links`, `core:actor`, `core:weblink`, `app:history_view`, `app:task_urls`, `app:task_chip`, `app:repeat_view` | bot、アーティファクト、コメント、外部同期、工数と所要時間、検索、繰り返し | AI のツール、AI の設定、MCP、bot、アプリ内ブラウザ、アーティファクト、コメント、タイマーとポモドーロ、ダウンロードと印刷、ペイン、リマインダー、ルーティン、スキル、ワークスペース、会話の一覧、外部同期、外部通知、完了チケット、定時タスク、工数と所要時間、繰り返し、設定、通知 |
| ワークスペース | `core:wslink`, `app:ws_drag` | bot、タスク、ペイン | bot |
| コメント | `core:mention`, `core:commentlink`, `core:markdown`, `core:issueref`, `app:md_copy`, `app:ref_chip` | bot、アプリ内ブラウザ、アーティファクト、タスク、リンクの読み取り | bot、アプリ内ブラウザ、タスク、ペイン |
| 検索 | `core:search` |  | タスク |
| 繰り返し | `core:repeat` | タスク | AI の設定、bot、タスク、ルーティン、定時タスク |
| 定時タスク | `core:schedule` | タスク、ルーティン、工数と所要時間、繰り返し、通知 | AI の設定 |
| ルーティン | `core:routine`, `core:missed` | タスク、繰り返し、通知 | AI の設定、bot、定時タスク |
| スキル | `core:skills`, `core:folders`, `app:skill_folders` | タスク | AI の設定 |
| 工数と所要時間 | `core:estimate`, `core:timing`, `app:estimate_pick`, `app:pr_times`, `app:timing_view`, `app:stats_chart` | タスク | AI の設定、タスク、外部同期、定時タスク、設定 |
| 完了チケット | `core:ticket` | タスク、通知 | MCP |
| 通知 | `core:notice`, `core:alert`, `core:done_notice` | タスク | タイマーとポモドーロ、リマインダー、ルーティン、完了チケット、定時タスク |
| リマインダー | `core:remind`, `app:reminders`, `reminders:*` | タスク、通知 | AI のツール、外部同期 |
| 外部同期 | `core:caldav`, `core:intake`, `app:caldav`, `app:caldav_settings`, `caldav:*` | bot、タスク、リマインダー、リンクの読み取り、工数と所要時間 | タスク |
| bot | `core:bots`, `core:bubbles`, `core:backdrop`, `core:botcall`, `app:ai`, `app:ai_view`, `app:bot_look`, `app:bot_focus`, `app:bubbles`, `app:backdrop`, `app:ai_pick`, `app:chat_spot`, `app:reactions`, `app:agent_chip`, `app:agent_id_chip`, `app:dictation`, `app:warm`, `ai:api`, `ai:wire`, `ai:compact`, `ai:toolbox`, `ai:http`, `ai:provider`, `ai:chatgpt`, `ai:cursor`, `ai:local`, `ai:keys`, `ai:files`, `ai:picture` | AI のツール、AI の設定、MCP、アプリ内ブラウザ、エージェントの CLI、コメント、タスク、ターミナル、プラグイン、ペイン、リンクの読み取り、ルーティン、ワークスペース、外部通知、常に最前面、繰り返し、設定 | AI のツール、AI の設定、MCP、コメント、タスク、ターミナル、プラグイン、プロファイル、ペイン、ワークスペース、会話の一覧、外部同期、常に最前面、設定 |
| 会話の一覧 | `app:chats_pane` | bot、タスク | ペイン |
| AI のツール | `app:ai_tools`, `ai:tools` | bot、アプリ内ブラウザ、エージェントの CLI、スタートアップ、タイマーとポモドーロ、タスク、ターミナル、プラグイン、ペイン、リマインダー、リンクの読み取り、ロック、外部通知、常に最前面、自動更新、設定 | MCP、bot、アプリ内ブラウザ、アーティファクト、エージェントの CLI、ターミナル、プラグイン、ペイン |
| AI の設定 | `app:ai_settings` | bot、エージェントの CLI、タスク、ターミナル、ルーティン、スキル、外部通知、定時タスク、工数と所要時間、繰り返し | bot |
| エージェントの CLI | `ai:agent`, `ai:shell`, `ai:ansi` | AI のツール | AI のツール、AI の設定、bot、ターミナル、リンクの読み取り |
| リンクの読み取り | `ai:forge`, `ai:forge_watch`, `ai:github`, `ai:slack`, `ai:page`, `ai:watch` | エージェントの CLI | AI のツール、bot、アプリ内ブラウザ、コメント、外部同期 |
| アーティファクト | `core:artifact`, `core:artifact_net`, `core:direct`, `core:from_html`, `app:artifact`, `app:artifact_direct`, `app:artifact_chip`, `app:artifact_list`, `app:artifact_history_view`, `app:artifact_save`, `app:artifact_net`, `app:artifact_net_view` | AI のツール、アプリ内ブラウザ、タスク、ダウンロードと印刷、プラグイン | アプリ内ブラウザ、コメント、タスク |
| MCP | `core:access`, `app:mcp`, `app:mcp_http`, `app:mcp_keys`, `app:mcp_register`, `app:cli` | AI のツール、bot、スタートアップ、タスク、ターミナル、プラグイン、プロファイル、ロック、完了チケット、常に最前面 | bot、ターミナル、プラグイン、プロファイル、ペイン、自動更新 |
| プラグイン | `app:plugins`, `app:plugin_views`, `plugins:*` | AI のツール、MCP、bot | AI のツール、MCP、bot、アーティファクト |
| 外部通知 | `core:catch`, `app:catch`, `catch:*` | タスク、ターミナル、プロファイル | AI のツール、AI の設定、bot、アプリ内ブラウザ |
| ペイン | `core:panes`, `app:panes`, `app:pane_pick`, `app:far_drag`, `app:drag_ghost`, `app:drops`, `app:session`, `app:shortcuts`, `app:keys_help` | AI のツール、MCP、bot、コメント、タイマーとポモドーロ、タスク、ターミナル、会話の一覧、常に最前面 | AI のツール、bot、アプリ内ブラウザ、ダウンロードと印刷、タイマーとポモドーロ、ワークスペース、常に最前面、自動更新 |
| ターミナル | `app:term`, `app:shell_keys`, `term:*` | AI のツール、MCP、bot、アプリ内ブラウザ、エージェントの CLI、ダウンロードと印刷、プロファイル | AI のツール、AI の設定、MCP、bot、アプリ内ブラウザ、ダウンロードと印刷、ペイン、外部通知 |
| アプリ内ブラウザ | `app:browser`, `app:webview`, `app:browser_popup`, `app:attachment_page`, `app:extensions` | AI のツール、アーティファクト、コメント、タスク、ターミナル、ダウンロードと印刷、プロファイル、ペイン、リンクの読み取り、外部通知、常に最前面、設定 | AI のツール、bot、アーティファクト、コメント、ターミナル、ダウンロードと印刷 |
| ダウンロードと印刷 | `app:downloads`, `app:downloads_ui`, `app:download_rules`, `app:download_settings`, `app:print_setup`, `app:print_preview`, `app:file_drag` | アプリ内ブラウザ、タスク、ターミナル、ペイン | アプリ内ブラウザ、アーティファクト、ターミナル |
| タイマーとポモドーロ | `core:timer`, `core:pomodoro`, `core:face`, `app:timer`, `app:pomodoro`, `app:clock`, `app:faces`, `app:now_playing`, `media:*` | タスク、プロファイル、ペイン、常に最前面、設定、通知 | AI のツール、ペイン、常に最前面 |
| 常に最前面 | `app:on_top` | bot、タイマーとポモドーロ、ペイン | AI のツール、MCP、bot、アプリ内ブラウザ、タイマーとポモドーロ、ペイン |
| 設定 | `core:prefs`, `app:prefs_view`, `app:app_look`, `app:app_look_view` | bot、タスク、プロファイル、工数と所要時間 | AI のツール、bot、アプリ内ブラウザ、タイマーとポモドーロ、プロファイル |
| プロファイル | `app:profiles`, `app:profile_icon`, `app:profile_menu` | MCP、bot、スタートアップ、設定 | MCP、アプリ内ブラウザ、スタートアップ、タイマーとポモドーロ、ターミナル、外部通知、自動更新、設定 |
| ロック | `core:lock`, `app:passkey`, `passkey:*` |  | AI のツール、MCP |
| 自動更新 | `app:update`, `update:*` | MCP、プロファイル、ペイン | AI のツール |
| スタートアップ | `app:autostart`, `autostart:*` | プロファイル | AI のツール、MCP、プロファイル |
| 見張り | `app:close_guard`, `app:hangs`, `app:crash`, `guard:*` |  |  |
