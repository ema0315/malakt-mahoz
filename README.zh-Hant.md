# Malakt Mahoz

[![CI](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ema0315/malakt-mahoz)](https://github.com/ema0315/malakt-mahoz/releases/latest)
[![License](https://img.shields.io/github/license/ema0315/malakt-mahoz)](LICENSE)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)

AI 時代的任務管理工具

[English](README.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [简体中文](README.zh-Hans.md) | 繁體中文

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/list-dark.webp"><img alt="任務列表" src="docs/images/zh-hant/list-light.webp"></picture>

<table>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/home-dark.webp"><img alt="主頁" src="docs/images/zh-hant/home-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/detail-dark.webp"><img alt="任務詳情" src="docs/images/zh-hant/detail-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/date-dark.webp"><img alt="開始日期與期限" src="docs/images/zh-hant/date-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/panes-dark.webp"><img alt="面板" src="docs/images/zh-hant/panes-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/stats-dark.webp"><img alt="統計" src="docs/images/zh-hant/stats-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/ai-dark.webp"><img alt="AI bot 與終端" src="docs/images/zh-hant/ai-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/browser-dark.webp"><img alt="應用內瀏覽器的下載" src="docs/images/zh-hant/browser-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/settings-dark.webp"><img alt="設定" src="docs/images/zh-hant/settings-light.webp"></picture></td></tr>
<tr><td colspan="2" align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/pomodoro-dark.webp"><img alt="番茄鐘" src="docs/images/zh-hant/pomodoro-light.webp" width="320"></picture></td></tr>
</table>

<div align="center">

## 安裝

macOS / Linux

```sh
curl -fsSL https://malakt-mahoz.ema0315.link/install.sh | sh
```

Windows PowerShell

```powershell
irm https://malakt-mahoz.ema0315.link/install.ps1 | iex
```

**[官方網站](https://malakt-mahoz.ema0315.link)**

</div>

## 功能

| 功能 | 內容 |
|---|---|
| 工作區 | 可巢狀 |
| 任務 | 狀態、優先級、URL、開始日期與期限、進度、標籤、子任務、Markdown 說明，以及區分本人、AI 和外部代理的變更歷史 |
| 預估工時與耗時 | 耗時的起點和終點可按全域、工作區、任務指定，統計也分這三級 |
| 負責人 | 只填名字即可登記，可設定 RACI 角色。多人時逐人完成 |
| 評論 | Markdown、置頂、提及、完成報告、針對說明的審閱評論、新增附件 |
| 附件 | 每個檔案 100 MiB，超出的檔案壓縮為 zip |
| 任務預設值 | 按工作區設定負責人、期限、優先級、標籤和說明範本 |
| 搜尋 | 標題、說明、標籤、負責人、URL、評論、附件檔名、工件標題 |
| 主頁 | 30 天內到期和已過期的任務 |
| 重複任務 | 每天、工作日、每週、每月、每年或每隔幾天、幾週，可附帶給 AI 的指示 |
| 定時任務 | 在指定時間用範本建立 |
| bot 例行任務 | bot 在指定時間執行指示，並以通知傳送結果 |
| 通知 | 到期提醒、完成報告、計時器和番茄鐘結束 |
| 面板 | 分割畫面，將版面配置儲存為預設 |
| 自訂 | 13 個主題、版面配置、密度、背景圖片、字型、顏色和自訂主題 |
| 多視窗 | `Ctrl/⌘ + N`。右鍵點選頂部欄可設定視窗置頂，Linux 需 X11 工作階段 |
| 番茄鐘 | 把工作時間記到任務上，可播放或暫停音樂 |
| 計時器 | 倒數計時和碼錶 |
| 個人資料 | 任務、bot、設定和外觀分開，可同時使用 |
| 鎖定 | Windows Hello、Touch ID、fprintd 通行金鑰。`Ctrl + Shift + L`，macOS 為 `⇧⌘L`。支援自動鎖定 |
| 匯出與匯入 | 用一個 zip 遷移全部資料 |
| 外部通知 | 預設關閉。主 bot 把符合正規表示式的通知建立為任務 |
| 從其他工具匯入 | Notion、Redmine、Backlog、ClickUp 的匯出檔案，Slack 提醒和 Slack 列表 |
| 雙向同步 | 預設關閉。CalDAV、Notion、Redmine、Backlog、ClickUp、Slack 列表 |
| 提醒事項聯動 | 預設關閉。與 macOS 的「提醒事項」同步，預約 Windows 通知 |
| 開機啟動 | 預設關閉 |
| 自動更新 | 從 GitHub Releases 更新 |
| 完成票據 | 用命令完成任務 |
| bots | `Ctrl/⌘ + J` |
| 工件 | AI bot 製作的 HTML、Markdown 頁面，支援 JavaScript 和 localStorage |
| 終端 | 在應用內的 WSL 或 zsh 中執行 Claude Code |
| 終端版 | 用 `malakt` 在終端中顯示相同的任務、bot 和 shell |
| MCP 伺服器 | 外部代理讀寫任務，支援按存取金鑰設定權限、免金鑰條件和 HTTP 連接埠 |
| 外掛 | WASM 外掛新增右鍵命令，批准權限後啟用 |

## 保證執行的系統

保證執行的版本如下。更早的版本也可能執行。

| OS | 版本 |
| --- | --- |
| macOS | 27.3.1 及以上 |
| Windows | Windows 11 26H2 及以上 |
| Linux | Ubuntu 26.04 LTS 及以上 |
| Android | 17 及以上 |
| iOS | 27.3.1 及以上 |

## 啟動與建置

使用 [mise](https://mise.jdx.dev/)。

```sh
mise install        # 安裝 Rust
mise run dev        # 以開發模式啟動
mise run start      # 以發佈版啟動
mise run first-run  # 以首次啟動狀態執行，資料在 target/first-run
mise run tui        # 啟動終端版
mise run build      # 本機使用的 target/release/malakt-mahoz
mise run dist       # 散布用的 target/dist/malakt-mahoz
```

Linux 需要以下函式庫。Ubuntu 上執行：

```sh
sudo apt-get install clang pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev libasound2-dev libzstd-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev
```

資料庫位於系統資料夾的 `malakt-mahoz/data.sqlite3`，其他個人資料位於 `malakt-mahoz/profiles/<ID>/`。可用環境變數 `MALAKT_MAHOZ_DB` 變更位置。

## 測試

```sh
mise run test     # 單元測試和 e2e
mise run lint     # 格式和 clippy
mise run hooks    # 安裝提交前掛鉤
mise run bench    # 1 萬條任務的耗時
mise run mutants  # 變異測試，需要 cargo-mutants
mise run api      # 從 api/*.tsp 產生工具清單
```

## 文件

文件以日語撰寫。

- [行動版與同步](docs/mobile.md)
- [重複任務](docs/repeat.md)
- [定時任務](docs/schedule.md)
- [bot 例行任務](docs/routine.md)
- [完成票據](docs/tickets.md)
- [bots](docs/ai.md)
- [工件](docs/artifacts.md)
- [終端](docs/terminal.md)
- [終端版](docs/tui.md)
- [MCP](docs/mcp.md)
- [API 定義](docs/api.md)
- [提醒事項聯動](docs/reminders.md)
- [開機啟動](docs/startup.md)
- [CalDAV 同步](docs/caldav.md)
- [Notion 同步](docs/notion.md)
- [Redmine 同步](docs/redmine.md)
- [Backlog 同步](docs/backlog.md)
- [ClickUp 同步](docs/clickup.md)
- [Slack 列表同步](docs/slack.md)
- [匯入](docs/import.md)
- [番茄鐘](docs/pomodoro.md)
- [計時器](docs/timer.md)
- [自動更新](docs/update.md)
- [匯出格式](docs/export.md)

Android 版的頁面翻譯透過 ML Kit 使用 [Google Translate](https://cloud.google.com/translate)。ML Kit 的使用指標會傳送給 Google。

## 授權

Apache-2.0
