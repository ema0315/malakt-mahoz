# Malakt Mahoz

[![CI](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ema0315/malakt-mahoz)](https://github.com/ema0315/malakt-mahoz/releases/latest)
[![License](https://img.shields.io/github/license/ema0315/malakt-mahoz)](LICENSE)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)

Task management tools for the AI generation

English | [日本語](README.ja.md) | [한국어](README.ko.md) | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md)

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/en/list-dark.webp"><img alt="Task list" src="docs/images/en/list-light.webp"></picture>

<table>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/en/home-dark.webp"><img alt="Home" src="docs/images/en/home-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/en/detail-dark.webp"><img alt="Task details" src="docs/images/en/detail-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/en/date-dark.webp"><img alt="Start and due dates" src="docs/images/en/date-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/en/panes-dark.webp"><img alt="Panes" src="docs/images/en/panes-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/en/stats-dark.webp"><img alt="Statistics" src="docs/images/en/stats-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/en/ai-dark.webp"><img alt="AI bot and terminal" src="docs/images/en/ai-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/en/browser-dark.webp"><img alt="Downloads in the built-in browser" src="docs/images/en/browser-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/en/settings-dark.webp"><img alt="Settings" src="docs/images/en/settings-light.webp"></picture></td></tr>
<tr><td colspan="2" align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/en/pomodoro-dark.webp"><img alt="Pomodoro" src="docs/images/en/pomodoro-light.webp" width="320"></picture></td></tr>
</table>

<div align="center">

## Install

macOS / Linux

```sh
curl -fsSL https://malakt-mahoz.ema0315.link/install.sh | sh
```

Windows PowerShell

```powershell
irm https://malakt-mahoz.ema0315.link/install.ps1 | iex
```

**[Website](https://malakt-mahoz.ema0315.link)**

</div>

## Features

| Feature | Details |
|---|---|
| Workspaces | Nested |
| Tasks | Status, priority, URLs, start and due dates, progress, labels, subtasks, Markdown description, change history by you, AI and external agents |
| Estimates and time spent | Choose where timing starts and ends for all tasks, a workspace or a task. Statistics at the same three levels |
| Assignees | Register by name, with RACI roles. Each of several assignees can finish their own part |
| Comments | Markdown, pins, mentions, completion reports, review comments on the description, attachments |
| Attachments | 100 MiB per file. Larger files are zipped |
| New task defaults | Assignee, due date, priority, labels and description template per workspace |
| Search | Titles, descriptions, labels, assignees, URLs, comments, attachment names and artifact titles |
| Home | Tasks due within 30 days and overdue tasks |
| Repeating tasks | Daily, weekdays, weekly, monthly, yearly or every few days or weeks, with optional instructions for AI |
| Scheduled tasks | New tasks from a template at set times |
| Bot routines | A bot runs an instruction at set times and sends the result as a notification |
| Notifications | Upcoming due dates, completion reports, timer and Pomodoro ends |
| Panes | Split the window and save layouts as presets |
| Appearance | 13 themes, layout, density, background image, fonts, colors and your own themes |
| Multiple windows | `Ctrl/⌘ + N`. Always on top from the header's context menu. Linux needs an X11 session |
| Pomodoro | Records work time on the task and can play or pause your music |
| Timer | Countdown and stopwatch |
| Profiles | Separate tasks, bots, settings and appearance, usable at the same time |
| Lock | Passkey with Windows Hello, Touch ID or fprintd. `Ctrl + Shift + L`, or `⇧⌘L` on macOS. Optional auto-lock |
| Export and import | All data in one zip file |
| External notifications | Off by default. The main bot turns notifications matching regex rules into tasks |
| Import from other tools | Notion, Redmine, Backlog and ClickUp exports, Slack reminders and Slack Lists |
| Two-way sync | Off by default. CalDAV, Notion, Redmine, Backlog, ClickUp and Slack Lists |
| Reminders | Off by default. Syncs with Reminders on macOS, schedules notifications on Windows |
| Start at login | Off by default |
| Automatic updates | From GitHub Releases |
| Completion tickets | Complete a task from a command |
| bots | `Ctrl/⌘ + J` |
| Artifacts | HTML or Markdown pages made by an AI bot, with JavaScript and localStorage |
| Terminal | WSL or zsh inside the app, running tools such as Claude Code |
| Terminal version | `malakt` shows the same tasks, bots and shells in your terminal |
| MCP server | External agents read and write tasks, with permissions per access key, rules for keyless use and an optional HTTP port |
| Plugins | WASM plugins add commands to context menus and run after you approve their permissions |

## Guaranteed OS versions

Operation is guaranteed on the versions below. The app may also run on older versions.

| OS | Version |
| --- | --- |
| macOS | 27.3.1 or later |
| Windows | Windows 11 26H2 or later |
| Linux | Ubuntu 26.04 LTS or later |
| Android | 17 or later |
| iOS | 27.3.1 or later |

## Build and run

Uses [mise](https://mise.jdx.dev/).

```sh
mise install        # install Rust
mise run dev        # start for development
mise run start      # start a release build
mise run first-run  # start as a first launch, data in target/first-run
mise run tui        # start the terminal version
mise run build      # build target/release/malakt-mahoz for local use
mise run dist       # build target/dist/malakt-mahoz for distribution
```

Linux needs these libraries. On Ubuntu:

```sh
sudo apt-get install clang pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev libasound2-dev libzstd-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev
```

The database is `malakt-mahoz/data.sqlite3` in the OS data folder, or `malakt-mahoz/profiles/<ID>/` for other profiles. `MALAKT_MAHOZ_DB` changes the location.

## Tests

```sh
mise run test     # unit tests and e2e
mise run lint     # formatting and clippy
mise run hooks    # install the pre-commit hook
mise run bench    # timings with 10,000 tasks
mise run mutants  # mutation tests, needs cargo-mutants
mise run api      # regenerate the tool list from api/*.tsp
```

## Documentation

The documents are written in Japanese.

- [Mobile and sync](docs/mobile.md)
- [Repeating tasks](docs/repeat.md)
- [Scheduled tasks](docs/schedule.md)
- [Bot routines](docs/routine.md)
- [Completion tickets](docs/tickets.md)
- [bots](docs/ai.md)
- [Artifacts](docs/artifacts.md)
- [Terminal](docs/terminal.md)
- [Terminal version](docs/tui.md)
- [MCP](docs/mcp.md)
- [API definition](docs/api.md)
- [Reminders](docs/reminders.md)
- [Start at login](docs/startup.md)
- [CalDAV sync](docs/caldav.md)
- [Notion sync](docs/notion.md)
- [Redmine sync](docs/redmine.md)
- [Backlog sync](docs/backlog.md)
- [ClickUp sync](docs/clickup.md)
- [Slack Lists sync](docs/slack.md)
- [Import](docs/import.md)
- [Pomodoro](docs/pomodoro.md)
- [Timer](docs/timer.md)
- [Automatic updates](docs/update.md)
- [Export format](docs/export.md)

The Android app translates web pages with [Google Translate](https://cloud.google.com/translate) through ML Kit. ML Kit sends its usage metrics to Google.

## License

Apache-2.0
