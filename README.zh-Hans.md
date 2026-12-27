# Malakt Mahoz

[![CI](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ema0315/malakt-mahoz)](https://github.com/ema0315/malakt-mahoz/releases/latest)
[![License](https://img.shields.io/github/license/ema0315/malakt-mahoz)](LICENSE)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)

AI 时代的任务管理工具

[日本語](README.md) | [한국어](README.ko.md) | 简体中文 | [繁體中文](README.zh-Hant.md)

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/list-dark.webp"><img alt="任务列表" src="docs/images/zh-hans/list-light.webp"></picture>
<sub>任务列表</sub>

<table>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/home-dark.webp"><img alt="首页" src="docs/images/zh-hans/home-light.webp"></picture><br><sub>首页</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/detail-dark.webp"><img alt="任务详情" src="docs/images/zh-hans/detail-light.webp"></picture><br><sub>任务详情</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/date-dark.webp"><img alt="开始日期与期限的输入" src="docs/images/zh-hans/date-light.webp"></picture><br><sub>开始日期与期限的输入</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/panes-dark.webp"><img alt="窗格" src="docs/images/zh-hans/panes-light.webp"></picture><br><sub>窗格</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/stats-dark.webp"><img alt="统计" src="docs/images/zh-hans/stats-light.webp"></picture><br><sub>统计</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/ai-dark.webp"><img alt="AI bot 与终端" src="docs/images/zh-hans/ai-light.webp"></picture><br><sub>AI bot 与终端</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/browser-dark.webp"><img alt="应用内浏览器的下载" src="docs/images/zh-hans/browser-light.webp"></picture><br><sub>应用内浏览器的下载</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/settings-dark.webp"><img alt="设置" src="docs/images/zh-hans/settings-light.webp"></picture><br><sub>设置</sub></td></tr>
<tr><td colspan="2" align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-hans/pomodoro-dark.webp"><img alt="番茄钟（独立窗口）" src="docs/images/zh-hans/pomodoro-light.webp" width="320"></picture><br><sub>番茄钟（独立窗口）</sub></td></tr>
</table>

## 功能

- **工作区**：可以嵌套。任务也可以不放进任何工作区
- **任务**：状态、优先级、URL（可多个。排列在标题下方，点击后在应用内浏览器打开）、开始日期与期限（按日语输入，如「明日」「11/27 14時」。列表中显示为「11/24～11/27」或「あと 3 日」）、进度、标签（按工作区）、子任务、说明（Markdown）、变更历史（谁在何时创建、把什么改成了什么。区分记录本人、AI 和外部代理）
- **预估工时与耗时**：预估工时按月、日、小时、分钟组合指定，如“1 天 3 小时”。耗时从哪里开始计算、到哪里结束（创建时、指派负责人时、改为进行中时、开始日期 → 完成、本人部分完成），可按全局、工作区、任务选择。统计分任务、工作区和全局（[docs/timing.md](docs/timing.md)）
- **负责人**：只填名字即可登记，可以设置角色（RACI）。多人时可以逐人完成
- **评论**：Markdown、置顶、`@名字`、完成报告、针对说明文字的审阅评论、评论并完成、中止并评论、重新开始并评论（负责人针对本人部分）、添加附件（粘贴、拖放，图片直接显示）
- **附件**：每个文件 100 MiB（超出的文件压缩为 zip）
- **新建任务的默认值**：按工作区设置负责人、期限、优先级、标签、说明模板
- **列表**：搜索（标题、说明、标签、负责人、URL、评论、附件文件名、工件标题）、筛选、排序、多选批量修改
- **首页**：期限在 30 天内的任务和已过期的任务
- **重复**：每天、工作日、每周某天、每月某日、每年，以及每隔几天或几周。到时间后创建下一次的任务。还可以写下创建时让 AI 做的事（如起草报告）（[docs/repeat.md](docs/repeat.md)）
- **定时任务**：按工作区，在每个指定时间用模板（与任务相同的字段和给 AI 的指示）创建新任务（[docs/schedule.md](docs/schedule.md)）
- **bot 例行任务**：按工作区，在每个指定时间由 bot 执行指示（如撰写本周总结），结果以通知发出。也可以立即执行一次（[docs/routine.md](docs/routine.md)）
- **通知**：临近期限的任务（可选择提前几分钟、几天提醒。[docs/notices.md](docs/notices.md)）、他人的完成报告、计时器和番茄钟结束
- **窗格**：分割画面，为布局命名并保存为预设
- **自定义**：13 个主题、布局、密度、背景图片、字体优先顺序（界面与等宽）、颜色。可保存自己的主题
- **多窗口**：`Ctrl/⌘ + N`。任何窗口都可以通过顶部栏右键菜单的「常に最前面に表示」置于最前。置顶期间栏右侧显示图钉，点击即可取消。按窗口记忆，下次打开时仍置顶（Linux 仅限 X11 会话）
- **番茄钟**（独立窗口）：选择任务，计量工作与休息，并把工作时间记到任务上。工作或休息开始时可以播放或暂停系统中正在播放的音乐（[docs/pomodoro.md](docs/pomodoro.md)）
- **计时器**（独立窗口）：倒计时和秒表。倒计时归零时发出通知（[docs/timer.md](docs/timer.md)）
- **个人资料**：像 Chrome 的个人资料一样，把任务、bot、设置和外观完全分开，在不同窗口中同时使用。可以为每个个人资料的应用图标添加标记（[docs/profiles.md](docs/profiles.md)）
- **锁定**：通行密钥（Windows Hello、Touch ID、fprintd）。按 `Ctrl + Shift + L`（macOS 为 `⇧⌘L`）或右键点击顶部栏。可选择无操作时自动锁定的时间。锁定期间系统通知照常送达（[docs/lock.md](docs/lock.md)）
- **导出与导入**：把全部数据导出为一个 zip，在另一台设备上导入
- **外部通知**（默认关闭）：用正则表达式规则挑选其他应用或应用内浏览器页面的通知，由主 bot 创建任务（[docs/catch.md](docs/catch.md)）
- **从其他工具导入**：Notion、Redmine、Backlog、ClickUp 的导出文件，以及 Slack 的提醒和 Slack 列表。相同内容不会重复导入（[docs/import.md](docs/import.md)）
- **与提醒事项联动**（默认关闭）：与 macOS 的“提醒事项”同步，预约 Windows 通知（[docs/reminders.md](docs/reminders.md)）
- **开机启动**（默认关闭）：登录电脑时启动（[docs/startup.md](docs/startup.md)）
- **CalDAV 同步**（默认关闭）：将 Fastmail、Nextcloud 服务器上的任务与工作区双向同步（[docs/caldav.md](docs/caldav.md)）
- **Notion 同步**（默认关闭）：将 Notion 数据库与工作区双向同步（[docs/notion.md](docs/notion.md)）
- **Redmine 同步**（默认关闭）：将 Redmine 项目的工单与工作区双向同步（[docs/redmine.md](docs/redmine.md)）
- **Backlog 同步**（默认关闭）：将 Backlog 项目的课题与工作区双向同步（[docs/backlog.md](docs/backlog.md)）
- **ClickUp 同步**（默认关闭）：将 ClickUp 列表的任务与工作区双向同步（[docs/clickup.md](docs/clickup.md)）
- **Slack 列表同步**（默认关闭）：通过 Slack CLI 将 Slack 列表的条目与工作区双向同步（[docs/slack.md](docs/slack.md)）
- **自动更新**：替换为 GitHub Releases 上的新版本（[docs/update.md](docs/update.md)）
- **完成票据**：用命令将任务设为完成（[docs/tickets.md](docs/tickets.md)）
- **bots**：`Ctrl/⌘ + J`（[docs/ai.md](docs/ai.md)）
- **工件**：AI bot 制作的单页（HTML、Markdown 或两者组合）。可使用 JavaScript 和 localStorage，从任务详情、说明、评论以及 AI bot 回复中的标签在应用内浏览器打开（[docs/artifacts.md](docs/artifacts.md)）
- **终端**：在应用内打开 WSL 或 zsh，直接运行 Claude Code 这类工具（[docs/terminal.md](docs/terminal.md)）
- **终端版**：用 `malakt` 在终端中并列显示与应用相同的任务、bot 和 shell（[docs/tui.md](docs/tui.md)）
- **MCP 服务器**：从 Claude Code 这类代理读写任务。通过访问密钥，可按代理选择是否只读、锁定时能否使用。也可以设定无密钥即可使用的条件（时间段、锁定时），还可以开放 HTTP 端口（[docs/mcp.md](docs/mcp.md)）
- **插件**：用 WASM 插件为任务和工作区的右键菜单添加命令。只有确认权限并批准后的插件才会启用（[docs/plugins.md](docs/plugins.md)）

## 支持的系统

| OS | 版本 |
| --- | --- |
| macOS | 27.3.1 及以上 |
| Windows | Windows 11 26H2 及以上 |
| Linux | Ubuntu 26.04 LTS 及以上 |

## 启动与构建

使用 [mise](https://mise.jdx.dev/)。

```sh
mise install        # 安装 Rust
mise run dev        # 以开发模式启动
mise run start      # 以发布构建启动
mise run first-run  # 以首次启动状态启动（不使用日常数据，数据保留在 target/first-run）
mise run tui        # 启动终端版
mise run build      # 生成 target/release/malakt-mahoz（本机使用）
mise run dist       # 生成 target/dist/malakt-mahoz（用于分发）
```

Linux 需要以下库（以 Ubuntu 为例）。

```sh
sudo apt-get install clang pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev libasound2-dev libzstd-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev
```

数据库位于系统数据目录的 `malakt-mahoz/data.sqlite3`（其他个人资料为 `malakt-mahoz/profiles/<ID>/`）。可用环境变量 `MALAKT_MAHOZ_DB` 更改位置。

## 测试

```sh
mise run test       # 单元测试与 e2e
mise run lint       # 格式与 clippy
mise run hooks      # 安装在提交前检查格式与 cargo check 的钩子
mise run bench      # 1 万条任务下列表、搜索、导出的耗时
mise run mutants    # 变异测试（需要 cargo-mutants）
mise run api        # 根据 API 定义（api/*.tsp）重新生成工具列表
```

## 文档

文档以日语编写。

- [移动版与设备间同步（试用版）](docs/mobile.md)
- [重复任务](docs/repeat.md)
- [定时任务](docs/schedule.md)
- [bot 例行任务](docs/routine.md)
- [完成票据](docs/tickets.md)
- [bots](docs/ai.md)
- [工件](docs/artifacts.md)
- [终端](docs/terminal.md)
- [终端版](docs/tui.md)
- [从 Claude Code 这类工具使用（MCP）](docs/mcp.md)
- [API 定义（TypeSpec）](docs/api.md)
- [与提醒事项联动](docs/reminders.md)
- [开机启动](docs/startup.md)
- [CalDAV 同步](docs/caldav.md)
- [Notion 同步](docs/notion.md)
- [Redmine 同步](docs/redmine.md)
- [Backlog 同步](docs/backlog.md)
- [ClickUp 同步](docs/clickup.md)
- [Slack 列表同步](docs/slack.md)
- [从其他工具导入](docs/import.md)
- [番茄钟](docs/pomodoro.md)
- [计时器](docs/timer.md)
- [自动更新](docs/update.md)
- [导出格式](docs/export.md)

## 许可证

Apache-2.0
