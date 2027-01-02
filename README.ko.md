# Malakt Mahoz

[![CI](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ema0315/malakt-mahoz)](https://github.com/ema0315/malakt-mahoz/releases/latest)
[![License](https://img.shields.io/github/license/ema0315/malakt-mahoz)](LICENSE)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)

AI 시대의 작업 관리 도구

[English](README.md) | [日本語](README.ja.md) | 한국어 | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md)

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/list-dark.webp"><img alt="작업 목록" src="docs/images/ko/list-light.webp"></picture>

<table>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/home-dark.webp"><img alt="홈" src="docs/images/ko/home-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/detail-dark.webp"><img alt="작업 상세" src="docs/images/ko/detail-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/date-dark.webp"><img alt="시작일과 기한 입력" src="docs/images/ko/date-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/panes-dark.webp"><img alt="패널" src="docs/images/ko/panes-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/stats-dark.webp"><img alt="통계" src="docs/images/ko/stats-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/ai-dark.webp"><img alt="AI bot과 터미널" src="docs/images/ko/ai-light.webp"></picture></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/browser-dark.webp"><img alt="앱 내 브라우저의 다운로드" src="docs/images/ko/browser-light.webp"></picture></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/settings-dark.webp"><img alt="설정" src="docs/images/ko/settings-light.webp"></picture></td></tr>
<tr><td colspan="2" align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/pomodoro-dark.webp"><img alt="포모도로" src="docs/images/ko/pomodoro-light.webp" width="320"></picture></td></tr>
</table>

<div align="center">

## 설치

macOS / Linux

```sh
curl -fsSL https://malakt-mahoz.ema0315.link/install.sh | sh
```

Windows PowerShell

```powershell
irm https://malakt-mahoz.ema0315.link/install.ps1 | iex
```

**[홈페이지](https://malakt-mahoz.ema0315.link)**

</div>

## 기능

| 기능 | 내용 |
|---|---|
| 워크스페이스 | 중첩 |
| 작업 | 상태, 우선순위, URL, 시작일과 기한, 진행률, 라벨, 하위 작업, Markdown 설명, 본인·AI·외부 에이전트를 구분한 변경 이력 |
| 예상 공수와 소요 시간 | 소요 시간의 시작과 끝을 전체, 워크스페이스, 작업 단위로 지정. 통계도 같은 세 단위 |
| 담당자 | 이름만으로 등록하고 RACI 역할 지정. 여러 명은 한 사람씩 완료 |
| 댓글 | Markdown, 고정, 멘션, 완료 보고, 설명에 다는 리뷰 댓글, 파일 첨부 |
| 첨부 파일 | 파일당 100 MiB. 넘는 파일은 zip으로 압축 |
| 작업 기본값 | 워크스페이스별 담당자, 기한, 우선순위, 라벨, 설명 템플릿 |
| 검색 | 제목, 설명, 라벨, 담당자, URL, 댓글, 첨부 파일 이름, 아티팩트 제목 |
| 홈 | 기한이 30일 이내이거나 지난 작업 |
| 반복 | 매일, 평일, 매주, 매월, 매년, 며칠·몇 주마다. AI에 대한 지시도 지정 |
| 정시 작업 | 정해진 시각에 템플릿에서 생성 |
| bot 루틴 | 정해진 시각에 bot이 지시를 실행하고 결과를 알림 |
| 알림 | 기한 예고, 완료 보고, 타이머와 포모도로 종료 |
| 패널 | 화면을 나누고 배치를 프리셋으로 저장 |
| 사용자 설정 | 테마 13개, 레이아웃, 밀도, 배경 이미지, 글꼴, 색, 직접 만든 테마 |
| 멀티 윈도우 | `Ctrl/⌘ + N`. 상단 바 우클릭으로 항상 위에 표시. Linux는 X11 세션 |
| 포모도로 | 작업 시간을 작업에 기록. 재생 중인 음악의 재생·일시정지 |
| 타이머 | 카운트다운과 스톱워치 |
| 프로필 | 작업, bot, 설정, 외관을 분리해 동시에 사용 |
| 잠금 | Windows Hello, Touch ID, fprintd 패스키. `Ctrl + Shift + L`, macOS는 `⇧⌘L`. 자동 잠금 |
| 내보내기와 가져오기 | 모든 데이터를 zip 하나로 이전 |
| 외부 알림 | 기본 꺼짐. 정규식에 맞는 알림을 메인 bot이 작업으로 생성 |
| 다른 도구에서 가져오기 | Notion, Redmine, Backlog, ClickUp의 내보내기 파일, Slack 리마인더와 Slack 리스트 |
| 양방향 동기화 | 기본 꺼짐. CalDAV, Notion, Redmine, Backlog, ClickUp, Slack 리스트 |
| 미리 알림 연동 | 기본 꺼짐. macOS 「미리 알림」과 동기화, Windows 알림 예약 |
| 시작 프로그램 | 기본 꺼짐 |
| 자동 업데이트 | GitHub Releases에서 업데이트 |
| 완료 티켓 | 명령으로 작업 완료 |
| bots | `Ctrl/⌘ + J` |
| 아티팩트 | AI bot이 만드는 HTML·Markdown 페이지. JavaScript와 localStorage 지원 |
| 터미널 | 앱 안의 WSL이나 zsh에서 Claude Code 실행 |
| 터미널 버전 | `malakt`로 같은 작업, bot, 셸을 터미널에 표시 |
| MCP 서버 | 외부 에이전트에서 작업 읽기·쓰기. 액세스 키별 권한, 키 없이 쓰는 조건, HTTP 포트 |
| 플러그인 | WASM 플러그인으로 우클릭 명령 추가. 권한을 승인해 활성화 |

## 동작을 보장하는 OS

동작을 보장하는 버전은 다음과 같습니다. 이전 버전에서도 동작할 수 있습니다.

| OS | 버전 |
| --- | --- |
| macOS | 27.3.1 이상 |
| Windows | Windows 11 26H2 이상 |
| Linux | Ubuntu 26.04 LTS 이상 |
| Android | 17 이상 |
| iOS | 27.3.1 이상 |

## 실행과 빌드

[mise](https://mise.jdx.dev/)를 사용합니다.

```sh
mise install        # Rust 설치
mise run dev        # 개발용 실행
mise run start      # 릴리스 빌드 실행
mise run first-run  # 최초 실행 상태, 데이터는 target/first-run
mise run tui        # 터미널 버전 실행
mise run build      # 로컬용 target/release/malakt-mahoz
mise run dist       # 배포용 target/dist/malakt-mahoz
```

Linux에서는 다음 라이브러리가 필요합니다. Ubuntu의 경우:

```sh
sudo apt-get install clang pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev libasound2-dev libzstd-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev
```

데이터베이스는 OS 데이터 폴더의 `malakt-mahoz/data.sqlite3`입니다. 다른 프로필은 `malakt-mahoz/profiles/<ID>/`입니다. 환경 변수 `MALAKT_MAHOZ_DB`로 위치를 바꿀 수 있습니다.

## 테스트

```sh
mise run test     # 단위 테스트와 e2e
mise run lint     # 서식과 clippy
mise run hooks    # 커밋 전 훅 설치
mise run bench    # 작업 1만 건 측정
mise run mutants  # 뮤테이션 테스트, cargo-mutants 필요
mise run api      # api/*.tsp에서 도구 목록 생성
```

## 문서

문서는 일본어로 작성되어 있습니다.

- [모바일과 동기화](docs/mobile.md)
- [반복](docs/repeat.md)
- [정시 작업](docs/schedule.md)
- [bot 루틴](docs/routine.md)
- [완료 티켓](docs/tickets.md)
- [bots](docs/ai.md)
- [아티팩트](docs/artifacts.md)
- [터미널](docs/terminal.md)
- [터미널 버전](docs/tui.md)
- [MCP](docs/mcp.md)
- [API 정의](docs/api.md)
- [미리 알림 연동](docs/reminders.md)
- [시작 프로그램](docs/startup.md)
- [CalDAV 동기화](docs/caldav.md)
- [Notion 동기화](docs/notion.md)
- [Redmine 동기화](docs/redmine.md)
- [Backlog 동기화](docs/backlog.md)
- [ClickUp 동기화](docs/clickup.md)
- [Slack 리스트 동기화](docs/slack.md)
- [가져오기](docs/import.md)
- [포모도로](docs/pomodoro.md)
- [타이머](docs/timer.md)
- [자동 업데이트](docs/update.md)
- [내보내기 형식](docs/export.md)

Android 앱의 페이지 번역은 ML Kit의 [Google Translate](https://cloud.google.com/translate)를 사용합니다. ML Kit의 사용 측정값은 Google에 전송됩니다.

## 라이선스

Apache-2.0
