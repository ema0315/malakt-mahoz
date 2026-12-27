# Malakt Mahoz

[![CI](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ema0315/malakt-mahoz)](https://github.com/ema0315/malakt-mahoz/releases/latest)
[![License](https://img.shields.io/github/license/ema0315/malakt-mahoz)](LICENSE)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)

AI 時代的任務管理工具

[日本語](README.md) | [한국어](README.ko.md) | [简体中文](README.zh-Hans.md) | 繁體中文

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/list-dark.webp"><img alt="任務列表" src="docs/images/zh-hant/list-light.webp"></picture>
<sub>任務列表</sub>

<table>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/home-dark.webp"><img alt="首頁" src="docs/images/zh-hant/home-light.webp"></picture><br><sub>首頁</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/detail-dark.webp"><img alt="任務詳情" src="docs/images/zh-hant/detail-light.webp"></picture><br><sub>任務詳情</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/date-dark.webp"><img alt="開始日期與期限的輸入" src="docs/images/zh-hant/date-light.webp"></picture><br><sub>開始日期與期限的輸入</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/panes-dark.webp"><img alt="窗格" src="docs/images/zh-hant/panes-light.webp"></picture><br><sub>窗格</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/stats-dark.webp"><img alt="統計" src="docs/images/zh-hant/stats-light.webp"></picture><br><sub>統計</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/ai-dark.webp"><img alt="AI bot 與終端" src="docs/images/zh-hant/ai-light.webp"></picture><br><sub>AI bot 與終端</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/browser-dark.webp"><img alt="應用內瀏覽器的下載" src="docs/images/zh-hant/browser-light.webp"></picture><br><sub>應用內瀏覽器的下載</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/settings-dark.webp"><img alt="設定" src="docs/images/zh-hant/settings-light.webp"></picture><br><sub>設定</sub></td></tr>
<tr><td colspan="2" align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hant/pomodoro-dark.webp"><img alt="番茄鐘（獨立視窗）" src="docs/images/zh-hant/pomodoro-light.webp" width="320"></picture><br><sub>番茄鐘（獨立視窗）</sub></td></tr>
</table>

## 功能

- **工作區**：可以巢狀。任務也可以不放進任何工作區
- **任務**：狀態、優先順序、URL（可多個。排列在標題下方，點選後在應用內瀏覽器開啟）、開始日期與期限（按日語輸入，如「明日」「11/27 14時」。列表中顯示為「11/24～11/27」或「あと 3 日」）、進度、標籤（按工作區）、子任務、說明（Markdown）、變更歷史（誰在何時建立、把什麼改成了什麼。區分記錄本人、AI 和外部代理）
- **預估工時與耗時**：預估工時按月、日、小時、分鐘組合指定，如「1 天 3 小時」。耗時從哪裡開始計算、到哪裡結束（建立時、指派負責人時、改為進行中時、開始日期 → 完成、本人部分完成），可按全域、工作區、任務選擇。統計分任務、工作區和全域（[docs/timing.md](docs/timing.md)）
- **負責人**：只填名字即可登記，可以設定角色（RACI）。多人時可以逐人完成
- **評論**：Markdown、置頂、`@名字`、完成報告、針對說明文字的審閱評論、評論並完成、中止並評論、重新開始並評論（負責人針對本人部分）、新增附件（貼上、拖放，圖片直接顯示）
- **附件**：每個檔案 100 MiB（超出的檔案壓縮為 zip）
- **新建任務的預設值**：按工作區設定負責人、期限、優先順序、標籤、說明模板
- **列表**：搜尋（標題、說明、標籤、負責人、URL、評論、附件檔名、成品標題）、篩選、排序、多選批次修改
- **首頁**：期限在 30 天內的任務和已過期的任務
- **重複**：每天、工作日、每週某天、每月某日、每年，以及每隔幾天或幾周。到時間後建立下一次的任務。還可以寫下建立時讓 AI 做的事（如起草報告）（[docs/repeat.md](docs/repeat.md)）
- **定時任務**：按工作區，在每個指定時間用模板（與任務相同的欄位和給 AI 的指示）建立新任務（[docs/schedule.md](docs/schedule.md)）
- **bot 例行任務**：按工作區，在每個指定時間由 bot 執行指示（如撰寫本週總結），結果以通知發出。也可以立即執行一次（[docs/routine.md](docs/routine.md)）
- **通知**：臨近期限的任務（可選擇提前幾分鐘、幾天提醒。[docs/notices.md](docs/notices.md)）、他人的完成報告、計時器和番茄鐘結束
- **窗格**：分割畫面，為佈局命名並儲存為預設
- **自定義**：13 個主題、佈局、密度、背景圖片、字型優先順序（介面與等寬）、顏色。可儲存自己的主題
- **多視窗**：`Ctrl/⌘ + N`。任何視窗都可以透過頂部欄右鍵選單的「常に最前面に表示」置於最前。置頂期間欄右側顯示圖釘，點選即可取消。按視窗記憶，下次開啟時仍置頂（Linux 僅限 X11 會話）
- **番茄鐘**（獨立視窗）：選擇任務，計量工作與休息，並把工作時間記到任務上。工作或休息開始時可以播放或暫停系統中正在播放的音樂（[docs/pomodoro.md](docs/pomodoro.md)）
- **計時器**（獨立視窗）：倒數計時和秒錶。倒數計時歸零時發出通知（[docs/timer.md](docs/timer.md)）
- **個人資料**：像 Chrome 的個人資料一樣，把任務、bot、設定和外觀完全分開，在不同視窗中同時使用。可以為每個個人資料的應用圖示新增標記（[docs/profiles.md](docs/profiles.md)）
- **鎖定**：通行金鑰（Windows Hello、Touch ID、fprintd）。按 `Ctrl + Shift + L`（macOS 為 `⇧⌘L`）或右鍵點選頂部欄。可選擇無操作時自動鎖定的時間。鎖定期間系統通知照常送達（[docs/lock.md](docs/lock.md)）
- **匯出與匯入**：把全部資料匯出為一個 zip，在另一臺裝置上匯入
- **外部通知**（預設關閉）：用正規表示式規則挑選其他應用或應用內瀏覽器頁面的通知，由主 bot 建立任務（[docs/catch.md](docs/catch.md)）
- **從其他工具匯入**：Notion、Redmine、Backlog、ClickUp 的匯出檔案，以及 Slack 的提醒和 Slack 列表。相同內容不會重複匯入（[docs/import.md](docs/import.md)）
- **與提醒事項聯動**（預設關閉）：與 macOS 的「提醒事項」同步，預約 Windows 通知（[docs/reminders.md](docs/reminders.md)）
- **開機啟動**（預設關閉）：登入電腦時啟動（[docs/startup.md](docs/startup.md)）
- **CalDAV 同步**（預設關閉）：將 Fastmail、Nextcloud 伺服器上的任務與工作區雙向同步（[docs/caldav.md](docs/caldav.md)）
- **Notion 同步**（預設關閉）：將 Notion 資料庫與工作區雙向同步（[docs/notion.md](docs/notion.md)）
- **Redmine 同步**（預設關閉）：將 Redmine 專案的工單與工作區雙向同步（[docs/redmine.md](docs/redmine.md)）
- **Backlog 同步**（預設關閉）：將 Backlog 專案的課題與工作區雙向同步（[docs/backlog.md](docs/backlog.md)）
- **ClickUp 同步**（預設關閉）：將 ClickUp 列表的任務與工作區雙向同步（[docs/clickup.md](docs/clickup.md)）
- **Slack 列表同步**（預設關閉）：透過 Slack CLI 將 Slack 列表的條目與工作區雙向同步（[docs/slack.md](docs/slack.md)）
- **自動更新**：替換為 GitHub Releases 上的新版本（[docs/update.md](docs/update.md)）
- **完成票據**：用命令將任務設為完成（[docs/tickets.md](docs/tickets.md)）
- **bots**：`Ctrl/⌘ + J`（[docs/ai.md](docs/ai.md)）
- **成品**：AI bot 製作的單頁（HTML、Markdown 或兩者組合）。可使用 JavaScript 和 localStorage，從任務詳情、說明、評論以及 AI bot 回覆中的標籤在應用內瀏覽器開啟（[docs/artifacts.md](docs/artifacts.md)）
- **終端**：在應用內開啟 WSL 或 zsh，直接執行 Claude Code 這類工具（[docs/terminal.md](docs/terminal.md)）
- **終端版**：用 `malakt` 在終端中並列顯示與應用相同的任務、bot 和 shell（[docs/tui.md](docs/tui.md)）
- **MCP 伺服器**：從 Claude Code 這類代理讀寫任務。透過訪問金鑰，可按代理選擇是否只讀、鎖定時能否使用。也可以設定無金鑰即可使用的條件（時間段、鎖定時），還可以開放 HTTP 埠（[docs/mcp.md](docs/mcp.md)）
- **外掛**：用 WASM 外掛為任務和工作區的右鍵選單新增命令。只有確認許可權並批准後的外掛才會啟用（[docs/plugins.md](docs/plugins.md)）

## 支援的系統

| OS | 版本 |
| --- | --- |
| macOS | 27.3.1 及以上 |
| Windows | Windows 11 26H2 及以上 |
| Linux | Ubuntu 26.04 LTS 及以上 |

## 啟動與構建

使用 [mise](https://mise.jdx.dev/)。

```sh
mise install        # 安裝 Rust
mise run dev        # 以開發模式啟動
mise run start      # 以釋出構建啟動
mise run first-run  # 以首次啟動狀態啟動（不使用日常資料，資料保留在 target/first-run）
mise run tui        # 啟動終端版
mise run build      # 生成 target/release/malakt-mahoz（本機使用）
mise run dist       # 生成 target/dist/malakt-mahoz（用於分發）
```

Linux 需要以下庫（以 Ubuntu 為例）。

```sh
sudo apt-get install clang pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev libasound2-dev libzstd-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev
```

資料庫位於系統資料目錄的 `malakt-mahoz/data.sqlite3`（其他個人資料為 `malakt-mahoz/profiles/<ID>/`）。可用環境變數 `MALAKT_MAHOZ_DB` 更改位置。

## 測試

```sh
mise run test       # 單元測試與 e2e
mise run lint       # 格式與 clippy
mise run hooks      # 安裝在提交前檢查格式與 cargo check 的鉤子
mise run bench      # 1 萬條任務下列表、搜尋、匯出的耗時
mise run mutants    # 變異測試（需要 cargo-mutants）
mise run api        # 根據 API 定義（api/*.tsp）重新生成工具列表
```

## 文件

文件以日語編寫。

- [移動版與裝置間同步（試用版）](docs/mobile.md)
- [重複任務](docs/repeat.md)
- [定時任務](docs/schedule.md)
- [bot 例行任務](docs/routine.md)
- [完成票據](docs/tickets.md)
- [bots](docs/ai.md)
- [成品](docs/artifacts.md)
- [終端](docs/terminal.md)
- [終端版](docs/tui.md)
- [從 Claude Code 這類工具使用（MCP）](docs/mcp.md)
- [API 定義（TypeSpec）](docs/api.md)
- [與提醒事項聯動](docs/reminders.md)
- [開機啟動](docs/startup.md)
- [CalDAV 同步](docs/caldav.md)
- [Notion 同步](docs/notion.md)
- [Redmine 同步](docs/redmine.md)
- [Backlog 同步](docs/backlog.md)
- [ClickUp 同步](docs/clickup.md)
- [Slack 列表同步](docs/slack.md)
- [從其他工具匯入](docs/import.md)
- [番茄鐘](docs/pomodoro.md)
- [計時器](docs/timer.md)
- [自動更新](docs/update.md)
- [匯出格式](docs/export.md)

## 許可證

Apache-2.0
