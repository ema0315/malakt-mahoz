# Malakt Mahoz

[![CI](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ema0315/malakt-mahoz/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ema0315/malakt-mahoz)](https://github.com/ema0315/malakt-mahoz/releases/latest)
[![License](https://img.shields.io/github/license/ema0315/malakt-mahoz)](LICENSE)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)

AI 시대의 작업 관리 도구

[日本語](README.md) | 한국어 | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md)

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/list-dark.webp"><img alt="작업 목록" src="docs/images/ko/list-light.webp"></picture>
<sub>작업 목록</sub>

<table>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/home-dark.webp"><img alt="홈" src="docs/images/ko/home-light.webp"></picture><br><sub>홈</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/detail-dark.webp"><img alt="작업 상세" src="docs/images/ko/detail-light.webp"></picture><br><sub>작업 상세</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/date-dark.webp"><img alt="시작일과 기한 입력" src="docs/images/ko/date-light.webp"></picture><br><sub>시작일과 기한 입력</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/panes-dark.webp"><img alt="창 분할" src="docs/images/ko/panes-light.webp"></picture><br><sub>창 분할</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/stats-dark.webp"><img alt="통계" src="docs/images/ko/stats-light.webp"></picture><br><sub>통계</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/ai-dark.webp"><img alt="AI bot과 터미널" src="docs/images/ko/ai-light.webp"></picture><br><sub>AI bot과 터미널</sub></td></tr>
<tr><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/browser-dark.webp"><img alt="앱 내 브라우저의 다운로드" src="docs/images/ko/browser-light.webp"></picture><br><sub>앱 내 브라우저의 다운로드</sub></td><td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/settings-dark.webp"><img alt="설정" src="docs/images/ko/settings-light.webp"></picture><br><sub>설정</sub></td></tr>
<tr><td colspan="2" align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/ko/pomodoro-dark.webp"><img alt="포모도로 (별도 창)" src="docs/images/ko/pomodoro-light.webp" width="320"></picture><br><sub>포모도로 (별도 창)</sub></td></tr>
</table>

## 기능

- **워크스페이스**: 중첩할 수 있습니다. 작업을 어디에도 넣지 않고 둘 수도 있습니다
- **작업**: 상태, 우선순위, URL (여러 개. 제목 아래에 나열되며 누르면 앱 내 브라우저에서 열림), 시작일과 기한 (「明日」「11/27 14時」처럼 일본어로 입력. 목록에는 「11/24～11/27」 또는 「あと 3 日」로 표시), 진행률, 라벨 (워크스페이스별), 하위 작업, 설명 (Markdown), 변경 이력 (누가 언제 만들고 무엇을 어떻게 바꿨는지. 본인, AI, 외부 에이전트를 구분해 남김)
- **예상 공수와 소요 시간**: 예상 공수는 「1일 3시간」처럼 월, 일, 시간, 분을 조합해 정합니다. 소요 시간을 어디부터 세고 어디에서 끝낼지 (작성 시, 담당자 지정 시, 진행 중으로 바꾼 시점, 시작일 → 완료, 내 몫의 완료)는 전체, 워크스페이스, 작업 단위로 고를 수 있습니다. 통계는 작업, 워크스페이스, 전체 단위입니다 ([docs/timing.md](docs/timing.md))
- **담당자**: 이름만으로 등록할 수 있고 역할 (RACI)을 붙일 수 있습니다. 여러 명일 때는 한 사람씩 완료할 수 있습니다
- **댓글**: Markdown, 고정, `@이름`, 완료 보고, 설명 본문에 다는 리뷰 댓글, 댓글 달고 완료, 중지하고 댓글, 재개하고 댓글 (담당자는 내 몫), 파일 첨부 (붙여넣기, 드롭. 이미지는 그 자리에서 표시)
- **첨부 파일**: 파일 하나당 100 MiB (넘는 파일은 zip으로 압축)
- **작업 추가 시 기본값**: 워크스페이스별로 담당자, 기한, 우선순위, 라벨, 설명 템플릿
- **목록**: 검색 (제목, 설명, 라벨, 담당자, URL, 댓글, 첨부 파일 이름, 아티팩트 제목), 필터, 정렬, 여러 개 선택해 일괄 변경
- **홈**: 기한이 30일 이내인 작업과 기한이 지난 작업
- **반복**: 매일, 평일, 매주 ○요일, 매월 ○일, 매년, 며칠 또는 몇 주마다. 시각이 되면 다음 회차의 작업을 만듭니다. 회차를 만들 때 AI에게 맡길 일 (보고서 초안 작성)도 적을 수 있습니다 ([docs/repeat.md](docs/repeat.md))
- **정시 작업**: 워크스페이스별로 정해진 시각마다 템플릿 (작업과 같은 항목, AI에 대한 지시)에서 새 작업을 만듭니다 ([docs/schedule.md](docs/schedule.md))
- **bot 루틴**: 워크스페이스별로 정해진 시각마다 bot이 지시 (이번 주 정리 작성)를 실행하고 결과를 알림으로 보냅니다. 지금 한 번 실행할 수도 있습니다 ([docs/routine.md](docs/routine.md))
- **알림**: 기한이 가까운 작업 (몇 분 전, 며칠 전에 알릴지 선택. [docs/notices.md](docs/notices.md)), 다른 사람의 완료 보고, 타이머와 포모도로의 종료
- **창 분할**: 화면을 나누고 배치에 이름을 붙여 프리셋으로 저장
- **사용자 설정**: 테마 13개, 레이아웃, 밀도, 배경 이미지, 글꼴 우선순위 (화면과 고정폭), 색. 나만의 테마 저장
- **멀티 윈도우**: `Ctrl/⌘ + N`. 모든 창은 상단 바 우클릭의 「常に最前面に表示」로 맨 앞에 고정할 수 있습니다. 고정하는 동안 바 오른쪽에 핀이 나타나며 누르면 해제됩니다. 창별로 기억해 다음에 열 때도 맨 앞에 표시됩니다 (Linux는 X11 세션만)
- **포모도로** (별도 창): 작업을 골라 작업 시간과 휴식을 재고 작업 시간을 작업에 남깁니다. 작업이나 휴식이 시작될 때 OS에서 재생 중인 음악을 재생하거나 일시정지할 수 있습니다 ([docs/pomodoro.md](docs/pomodoro.md))
- **타이머** (별도 창): 카운트다운과 스톱워치. 카운트다운이 0이 되면 알림이 옵니다 ([docs/timer.md](docs/timer.md))
- **프로필**: Chrome의 프로필처럼 작업, bot, 설정, 외관을 통째로 나누어 다른 창에서 동시에 사용합니다. 프로필별로 앱 아이콘에 표시를 달 수 있습니다 ([docs/profiles.md](docs/profiles.md))
- **잠금**: 패스키 (Windows Hello, Touch ID, fprintd). `Ctrl + Shift + L` (macOS는 `⇧⌘L`) 또는 상단 바 우클릭. 조작이 없을 때 자동 잠금까지의 시간을 선택할 수 있습니다. 잠금 중에도 OS 알림은 옵니다 ([docs/lock.md](docs/lock.md))
- **내보내기와 가져오기**: 모든 데이터를 zip 하나로 내보내고 다른 기기에서 가져오기
- **외부 알림** (기본 꺼짐): 다른 앱이나 앱 내 브라우저 페이지의 알림을 정규식 규칙으로 골라 메인 bot이 작업으로 만듭니다 ([docs/catch.md](docs/catch.md))
- **다른 도구에서 가져오기**: Notion, Redmine, Backlog, ClickUp의 내보내기 파일과 Slack의 리마인더, Slack 리스트. 같은 항목은 두 번 가져오지 않습니다 ([docs/import.md](docs/import.md))
- **미리 알림 연동** (기본 꺼짐): macOS 「미리 알림」과 동기화, Windows 알림 예약 ([docs/reminders.md](docs/reminders.md))
- **시작 프로그램** (기본 꺼짐): PC에 로그인할 때 실행 ([docs/startup.md](docs/startup.md))
- **CalDAV 동기화** (기본 꺼짐): Fastmail, Nextcloud 서버의 작업을 워크스페이스와 양방향 동기화 ([docs/caldav.md](docs/caldav.md))
- **Notion 동기화** (기본 꺼짐): Notion 데이터베이스를 워크스페이스와 양방향 동기화 ([docs/notion.md](docs/notion.md))
- **Redmine 동기화** (기본 꺼짐): Redmine 프로젝트의 일감을 워크스페이스와 양방향 동기화 ([docs/redmine.md](docs/redmine.md))
- **Backlog 동기화** (기본 꺼짐): Backlog 프로젝트의 과제를 워크스페이스와 양방향 동기화 ([docs/backlog.md](docs/backlog.md))
- **ClickUp 동기화** (기본 꺼짐): ClickUp 리스트의 작업을 워크스페이스와 양방향 동기화 ([docs/clickup.md](docs/clickup.md))
- **Slack 리스트 동기화** (기본 꺼짐): Slack 리스트의 항목을 Slack CLI로 워크스페이스와 양방향 동기화 ([docs/slack.md](docs/slack.md))
- **자동 업데이트**: GitHub Releases의 새 버전으로 교체 ([docs/update.md](docs/update.md))
- **완료 티켓**: 명령으로 작업을 완료 처리 ([docs/tickets.md](docs/tickets.md))
- **bots**: `Ctrl/⌘ + J` ([docs/ai.md](docs/ai.md))
- **아티팩트**: AI bot이 만드는 한 장짜리 페이지 (HTML, Markdown, 그 조합). JavaScript와 localStorage를 쓸 수 있고 작업 상세, 설명, 댓글, AI bot 답변의 칩에서 앱 내 브라우저로 엽니다 ([docs/artifacts.md](docs/artifacts.md))
- **터미널**: 앱 안에서 WSL이나 zsh를 열어 Claude Code 같은 도구를 그대로 실행 ([docs/terminal.md](docs/terminal.md))
- **터미널 버전**: `malakt`로 앱과 같은 작업, bot, 셸을 터미널에 나란히 표시 ([docs/tui.md](docs/tui.md))
- **MCP 서버**: Claude Code 같은 에이전트에서 작업을 읽고 씁니다. 액세스 키로 에이전트별 읽기 전용 여부와 잠금 중 사용 여부를 고를 수 있습니다. 키 없이 쓸 수 있는 조건 (시간대, 잠금 중)도 정할 수 있고 HTTP 포트로도 열 수 있습니다 ([docs/mcp.md](docs/mcp.md))
- **플러그인**: WASM 플러그인으로 작업과 워크스페이스의 우클릭 메뉴에 명령을 추가합니다. 허용 항목을 확인하고 승인한 것만 활성화됩니다 ([docs/plugins.md](docs/plugins.md))

## 지원 OS

| OS | 버전 |
| --- | --- |
| macOS | 27.3.1 이상 |
| Windows | Windows 11 26H2 이상 |
| Linux | Ubuntu 26.04 LTS 이상 |

## 실행과 빌드

[mise](https://mise.jdx.dev/)를 사용합니다.

```sh
mise install        # Rust 설치
mise run dev        # 개발용으로 실행
mise run start      # 릴리스 빌드로 실행
mise run first-run  # 최초 실행 상태로 실행 (평소 데이터는 쓰지 않음. 데이터는 target/first-run에 남음)
mise run tui        # 터미널 버전 실행
mise run build      # target/release/malakt-mahoz 생성 (로컬에서 사용)
mise run dist       # target/dist/malakt-mahoz 생성 (배포용)
```

Linux에서는 다음 라이브러리가 필요합니다 (Ubuntu 예시).

```sh
sudo apt-get install clang pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libfontconfig-dev libfreetype-dev libssl-dev libasound2-dev libzstd-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev
```

데이터베이스는 OS 데이터 폴더의 `malakt-mahoz/data.sqlite3`입니다 (다른 프로필은 `malakt-mahoz/profiles/<ID>/`). 환경 변수 `MALAKT_MAHOZ_DB`로 위치를 바꿀 수 있습니다.

## 테스트

```sh
mise run test       # 단위 테스트와 e2e
mise run lint       # 서식과 clippy
mise run hooks      # 커밋 전에 서식과 cargo check를 확인하는 훅 설치
mise run bench      # 작업 1만 건의 목록, 검색, 내보내기 시간
mise run mutants    # 뮤테이션 테스트 (cargo-mutants 필요)
mise run api        # API 정의 (api/*.tsp)에서 도구 목록 다시 생성
```

## 문서

문서는 일본어로 작성되어 있습니다.

- [모바일 버전과 기기 간 동기화 (시험판)](docs/mobile.md)
- [반복 작업](docs/repeat.md)
- [정시 작업](docs/schedule.md)
- [bot 루틴](docs/routine.md)
- [완료 티켓](docs/tickets.md)
- [bots](docs/ai.md)
- [아티팩트](docs/artifacts.md)
- [터미널](docs/terminal.md)
- [터미널 버전](docs/tui.md)
- [Claude Code 같은 도구에서 사용 (MCP)](docs/mcp.md)
- [API 정의 (TypeSpec)](docs/api.md)
- [미리 알림 연동](docs/reminders.md)
- [시작 프로그램](docs/startup.md)
- [CalDAV 동기화](docs/caldav.md)
- [Notion 동기화](docs/notion.md)
- [Redmine 동기화](docs/redmine.md)
- [Backlog 동기화](docs/backlog.md)
- [ClickUp 동기화](docs/clickup.md)
- [Slack 리스트 동기화](docs/slack.md)
- [다른 도구에서 가져오기](docs/import.md)
- [포모도로](docs/pomodoro.md)
- [타이머](docs/timer.md)
- [자동 업데이트](docs/update.md)
- [내보내기 형식](docs/export.md)

## 라이선스

Apache-2.0
