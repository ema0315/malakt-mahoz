# Malakt Mahoz

[![CI](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ema0315/malakt-mahoz)](https://github.com/ema0315/malakt-mahoz/releases/latest)
[![License](https://img.shields.io/github/license/ema0315/malakt-mahoz)](LICENSE)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)

AI 时代的任务管理工具

[English](README.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | 简体中文 | [繁體中文](README.zh-Hant.md)

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/list-dark.webp"><img alt="任务列表" src="docs/images/zh-hans/list-light.webp"></picture>

<table>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/home-dark.webp"><img alt="主页" src="docs/images/zh-hans/home-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/detail-dark.webp"><img alt="任务详情" src="docs/images/zh-hans/detail-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/date-dark.webp"><img alt="开始日期与期限" src="docs/images/zh-hans/date-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/panes-dark.webp"><img alt="面板" src="docs/images/zh-hans/panes-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/stats-dark.webp"><img alt="统计" src="docs/images/zh-hans/stats-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/ai-dark.webp"><img alt="AI bot 与终端" src="docs/images/zh-hans/ai-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/browser-dark.webp"><img alt="应用内浏览器的下载" src="docs/images/zh-hans/browser-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/settings-dark.webp"><img alt="设置" src="docs/images/zh-hans/settings-light.webp"></picture></td></tr>
<tr><td colspan="2" align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/pomodoro-dark.webp"><img alt="番茄钟" src="docs/images/zh-hans/pomodoro-light.webp" width="320"></picture></td></tr>
</table>

<div align="center">

## 安装

macOS / Linux

```sh
curl -fsSL https://malakt-mahoz.ema0315.link/install.sh | sh
```

Windows PowerShell

```powershell
irm https://malakt-mahoz.ema0315.link/install.ps1 | iex
```

**[官方网站](https://malakt-mahoz.ema0315.link)**

</div>

## 功能

| 功能 | 内容 |
|---|---|
| 工作区 | 可嵌套 |
| 任务 | 状态、优先级、URL、开始日期与期限、进度、标签、子任务、Markdown 说明，以及区分本人、AI 和外部代理的变更历史 |
| 预估工时与耗时 | 耗时的起点和终点可按全局、工作区、任务指定，统计也分这三级 |
| 负责人 | 只填名字即可登记，可设置 RACI 角色。多人时逐人完成 |
| 评论 | Markdown、置顶、提及、完成报告、针对说明的审阅评论、添加附件 |
| 附件 | 每个文件 100 MiB，超出的文件压缩为 zip |
| 任务默认值 | 按工作区设置负责人、期限、优先级、标签和说明模板 |
| 搜索 | 标题、说明、标签、负责人、URL、评论、附件文件名、工件标题 |
| 主页 | 30 天内到期和已过期的任务 |
| 重复任务 | 每天、工作日、每周、每月、每年或每隔几天、几周，可附带给 AI 的指示 |
| 定时任务 | 在指定时间用模板创建 |
| bot 例行任务 | bot 在指定时间执行指示，并以通知发送结果 |
| 通知 | 到期提醒、完成报告、计时器和番茄钟结束 |
| 面板 | 分割画面，将布局保存为预设 |
| 自定义 | 13 个主题、布局、密度、背景图片、字体、颜色和自定义主题 |
| 多窗口 | `Ctrl/⌘ + N`。右键顶部栏可设置窗口置顶，Linux 需 X11 会话 |
| 番茄钟 | 把工作时间记到任务上，可播放或暂停音乐 |
| 计时器 | 倒计时和秒表 |
| 个人资料 | 任务、bot、设置和外观分开，可同时使用 |
| 锁定 | Windows Hello、Touch ID、fprintd 通行密钥。`Ctrl + Shift + L`，macOS 为 `⇧⌘L`。支持自动锁定 |
| 导出与导入 | 用一个 zip 迁移全部数据 |
| 外部通知 | 默认关闭。主 bot 把匹配正则表达式的通知创建为任务 |
| 从其他工具导入 | Notion、Redmine、Backlog、ClickUp 的导出文件，Slack 提醒和 Slack 列表 |
| 双向同步 | 默认关闭。CalDAV、Notion、Redmine、Backlog、ClickUp、Slack 列表 |
| 提醒事项联动 | 默认关闭。与 macOS 的“提醒事项”同步，预约 Windows 通知 |
| 开机启动 | 默认关闭 |
| 自动更新 | 从 GitHub Releases 更新 |
| 完成票据 | 用命令完成任务 |
| bots | `Ctrl/⌘ + J` |
| 工件 | AI bot 制作的 HTML、Markdown 页面，支持 JavaScript 和 localStorage |
| 终端 | 在应用内的 WSL 或 zsh 中运行 Claude Code |
| 终端版 | 用 `malakt` 在终端中显示相同的任务、bot 和 shell |
| MCP 服务器 | 外部代理读写任务，支持按访问密钥设置权限、免密钥条件和 HTTP 端口 |
| 插件 | WASM 插件添加右键命令，批准权限后启用 |

## 保证运行的系统

保证运行的版本如下。更早的版本也可能运行。

| OS | 版本 |
| --- | --- |
| macOS | 27.3.1 及以上 |
| Windows | Windows 11 26H2 及以上 |
| Linux | Ubuntu 26.04 LTS 及以上 |
| Android | 17 及以上 |
| iOS | 27.3.1 及以上 |

## 启动与构建

使用 [mise](https://mise.jdx.dev/)。

```sh
mise install        # 安装 Rust
mise run dev        # 以开发模式启动
mise run start      # 以发布版启动
mise run first-run  # 以首次启动状态运行，数据在 target/first-run
mise run tui        # 启动终端版
mise run build      # 本机使用的 target/release/malakt-mahoz
mise run dist       # 分发用的 target/dist/malakt-mahoz
```

Linux 需要以下库。Ubuntu 上执行：

```sh
sudo apt-get install clang pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev libasound2-dev libzstd-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev
```

数据库位于系统数据文件夹的 `malakt-mahoz/data.sqlite3`，其他个人资料位于 `malakt-mahoz/profiles/<ID>/`。可用环境变量 `MALAKT_MAHOZ_DB` 更改位置。

## 测试

```sh
mise run test     # 单元测试和 e2e
mise run lint     # 格式和 clippy
mise run hooks    # 安装提交前钩子
mise run bench    # 1 万条任务的耗时
mise run mutants  # 变异测试，需要 cargo-mutants
mise run api      # 从 api/*.tsp 生成工具列表
```

## 文档

文档以日语撰写。

- [移动版与同步](docs/mobile.md)
- [重复任务](docs/repeat.md)
- [定时任务](docs/schedule.md)
- [bot 例行任务](docs/routine.md)
- [完成票据](docs/tickets.md)
- [bots](docs/ai.md)
- [工件](docs/artifacts.md)
- [终端](docs/terminal.md)
- [终端版](docs/tui.md)
- [MCP](docs/mcp.md)
- [API 定义](docs/api.md)
- [提醒事项联动](docs/reminders.md)
- [开机启动](docs/startup.md)
- [CalDAV 同步](docs/caldav.md)
- [Notion 同步](docs/notion.md)
- [Redmine 同步](docs/redmine.md)
- [Backlog 同步](docs/backlog.md)
- [ClickUp 同步](docs/clickup.md)
- [Slack 列表同步](docs/slack.md)
- [导入](docs/import.md)
- [番茄钟](docs/pomodoro.md)
- [计时器](docs/timer.md)
- [自动更新](docs/update.md)
- [导出格式](docs/export.md)

Android 版的页面翻译通过 ML Kit 使用 [Google Translate](https://cloud.google.com/translate)。ML Kit 的使用指标会发送给 Google。

## 许可证

Apache-2.0
