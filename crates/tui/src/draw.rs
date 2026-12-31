use malakt_core::bots::AiBot;
use malakt_core::chats::Marks;
use malakt_core::columns::Column;
use malakt_core::estimate::elapsed_label;
use malakt_core::panes::{Action, PaneId};
use malakt_core::reactions;
use malakt_core::view::{self, DueFormat, DueTone, Priority};
use malakt_core::{Status, Task};
use malakt_term::{style, BACKGROUND};
use malakt_words::say;
use ratatui::layout::{Alignment, Constraint, Layout as Split, Margin, Offset, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use ratatui::Frame;
use serde_json::Value;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{
    App, Cursor, Entry, Go, Of, Pane, Picking, Place, Related, Spot, TaskList, Typing, Unlock, DOCK,
};
use crate::bot::{Chat, Picked, State};
use crate::calls;
use crate::dots;
use crate::editor::Editor;
use crate::filter::Field;
use crate::history::History;
use crate::landing::Landing;
use crate::link::{self, Link};
use crate::manage::Manage;
use crate::model::{Chooser, Known};
use crate::notices::{self, NoticeList};
use crate::pages;
use crate::react::{self, React};
use crate::seat::Seat;
use crate::wire::Refusal;
use malakt_ai::talk::WaitingAct;
use malakt_core::notice::NoticeKind;

const PAGE: Color = Color::Rgb(0x09, 0x09, 0x0b);
const CARD: Color = Color::Rgb(0x1b, 0x1a, 0x1d);
const SIDE: Color = Color::Rgb(0x20, 0x1f, 0x23);
const RAISED: Color = Color::Rgb(0x32, 0x2f, 0x38);
const LINE: Color = Color::Rgb(0x45, 0x3f, 0x4f);
const INK: Color = Color::Rgb(0xf2, 0xef, 0xf5);
const MUTED: Color = Color::Rgb(0xb1, 0xab, 0xba);
const GOLD: Color = Color::Rgb(0xef, 0xc2, 0x5c);
const CHOSEN: Color = Color::Rgb(0x3b, 0x31, 0x21);
const BLUE: Color = Color::Rgb(0x8c, 0xc6, 0xf0);
const GREEN: Color = Color::Rgb(0x7d, 0xcf, 0xa0);
const RED: Color = Color::Rgb(0xf0, 0x8b, 0xa0);
const ORANGE: Color = Color::Rgb(0xec, 0x9a, 0x63);

const SPIN: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

fn ink(color: Color) -> Style {
    Style::new().fg(color)
}

const TITLE_ROOM: usize = 12;

fn wide(text: &str) -> u16 {
    text.width() as u16
}

fn cut(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        used += w;
        out.push(c);
    }
    out + "…"
}

fn fitting<const N: usize>(widths: [usize; N], mut room: usize) -> [bool; N] {
    widths.map(|width| {
        let fits = width > 0 && width <= room;
        if fits {
            room -= width;
        }
        fits
    })
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    text.lines()
        .flat_map(|line| Editor::with(line).rows(width).0)
        .collect()
}

fn put(frame: &mut Frame, area: Rect, line: impl Into<Line<'static>>) {
    frame.render_widget(Paragraph::new(line.into()), area);
}

fn row(area: Rect, y: u16) -> Rect {
    Rect {
        y: area.y + y,
        height: 1,
        ..area
    }
    .intersection(area)
}

pub fn all(app: &mut App, frame: &mut Frame) {
    let whole = frame.area();
    frame.render_widget(Block::new().style(Style::new().bg(PAGE).fg(INK)), whole);
    app.spots.clear();
    app.inner.clear();
    if app.locked {
        let [_, middle, _] = Split::vertical([
            Constraint::Fill(1),
            Constraint::Length(3),
            Constraint::Fill(1),
        ])
        .areas(whole);
        let state = match &app.unlock {
            Unlock::Asking => Line::styled(say!("パスキーを確認中"), ink(INK)),
            Unlock::Closed(Some(Refusal::NoPasskey)) => Line::styled(
                say!("この端末にはパスキーがありません。アプリで解除してください"),
                ink(RED),
            ),
            Unlock::Closed(Some(Refusal::Other(why))) => Line::styled(why.clone(), ink(RED)),
            _ => Line::styled(say!("何かキーを押すとパスキーで解除"), ink(INK)),
        };
        let lines = vec![
            Line::styled(say!("おかえりなさい！"), ink(GOLD)),
            state,
            Line::styled(say!("Ctrl+C か Ctrl+Q で閉じる"), ink(MUTED)),
        ];
        frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), middle);
        return;
    }
    let [top, bottom] = Split::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(whole);
    let side = if app.sidebar && whole.width >= 90 {
        28
    } else {
        0
    };
    let [left, body] =
        Split::horizontal([Constraint::Length(side), Constraint::Fill(1)]).areas(top);
    if side > 0 {
        sidebar(app, frame, left);
    }
    app.area = body;
    let at = |v: f32, start: u16, size: u16| start + (v * f32::from(size)).round() as u16;
    for (id, r) in app.layout.visible() {
        let (x, y) = (at(r.x, body.x, body.width), at(r.y, body.y, body.height));
        let mut area = Rect::new(
            x,
            y,
            at(r.x + r.w, body.x, body.width) - x,
            at(r.y + r.h, body.y, body.height) - y,
        );
        if area.right() == body.right() && area.bottom() == body.bottom() {
            let dock;
            (area, dock) = beside_chat(app, area);
            match dock {
                Some(dock) if dock.height == INPUT_ONLY => input_only(app, frame, dock),
                Some(dock) => pane(app, frame, DOCK, dock),
                None => app.docked = false,
            }
        }
        pane(app, frame, id, area);
    }
    foot(app, frame, bottom);
    if app.help {
        help(app, frame, whole);
    }
}

const INPUT_ONLY: u16 = 3;

fn beside_chat(app: &App, area: Rect) -> (Rect, Option<Rect>) {
    const LIST_AND_DETAIL: u16 = 82;
    let Some(Pane::Bot { chat, .. }) = app.panes.get(&DOCK) else {
        return (area, None);
    };
    if area.height < 12 {
        return (area, None);
    }
    if area.width >= LIST_AND_DETAIL + 44 {
        let width = (area.width * 2 / 5).clamp(44, 60);
        let width = width.min(area.width - LIST_AND_DETAIL);
        let [rest, dock] =
            Split::horizontal([Constraint::Fill(1), Constraint::Length(width)]).areas(area);
        return (rest, Some(dock));
    }
    let asking = |c: &Chat| matches!(c.state, State::Asking(_));
    let height = match area.height {
        24.. => (area.height * 2 / 5).max(10),
        _ if app.docked || app.chats.get(chat).is_some_and(asking) => (area.height / 2).max(7),
        _ => INPUT_ONLY,
    };
    let [rest, dock] =
        Split::vertical([Constraint::Fill(1), Constraint::Length(height)]).areas(area);
    (rest, Some(dock))
}

fn input_only(app: &mut App, frame: &mut Frame, area: Rect) {
    let Some(Pane::Bot { chat, editor, .. }) = app.panes.get(&DOCK) else {
        return;
    };
    let Some(chat) = app.chats.get(chat) else {
        return;
    };
    frame.render_widget(Block::new().style(Style::new().bg(CARD)), area);
    seated(
        app,
        frame,
        area,
        chat,
        (editor, None),
        false,
        &mut Vec::new(),
    );
    let mut title = vec![Span::raw(" ")];
    if !word(Some(chat)).is_empty() {
        title.extend([mark(app, Some(chat)), Span::raw(" ")]);
    }
    title.push(Span::styled(cut(&name_of(app, DOCK), 24), ink(INK)));
    title.push(Span::raw(" "));
    let title = Line::from(title);
    let top = Rect {
        x: area.x + 1,
        width: title.width() as u16,
        ..row(area, 0)
    };
    put(frame, top.intersection(area), title);
    app.inner.insert(DOCK, area);
}

fn tint(bot: &AiBot) -> Color {
    dots::tint(bot).parse().unwrap_or(GOLD)
}

fn portrait(app: &App, frame: &mut Frame, area: Rect, bot: &AiBot, ground: Color) {
    let (Some(grain), Some(picture)) = (app.grain, app.album.get(bot)) else {
        return;
    };
    let lines = picture.lines(
        area.width as usize,
        area.height as usize,
        grain,
        ground,
        app.tall,
    );
    frame.render_widget(Paragraph::new(lines), area);
}

fn word(chat: Option<&Chat>) -> &'static str {
    match chat.map(|c| &c.state) {
        Some(State::Thinking) => say!("考え中"),
        Some(State::Asking(_)) => say!("許可待ち"; "side"),
        Some(State::Failed(_)) => say!("失敗"),
        _ => "",
    }
}

fn mark(app: &App, chat: Option<&Chat>) -> Span<'static> {
    match chat.map(|c| &c.state) {
        Some(State::Thinking) => Span::styled(SPIN[app.tick % SPIN.len()], ink(BLUE)),
        Some(State::Asking(_)) => Span::styled("?", ink(ORANGE).add_modifier(Modifier::BOLD)),
        Some(State::Failed(_)) => Span::styled("!", ink(RED)),
        _ => {
            let bot = chat.and_then(|c| app.bots.iter().find(|b| b.id == c.bot));
            Span::styled("●", ink(bot.map_or(LINE, tint)))
        }
    }
}

fn sidebar(app: &mut App, frame: &mut Frame, area: Rect) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(ink(LINE))
        .style(Style::new().bg(SIDE))
        .title(Line::styled(" Malakt Mahoz ", ink(INK)));
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    let focused = app.panes.get(&app.focus());
    let shown = |go: &Go| match (focused, go) {
        (Some(Pane::Tasks(list)), Go::Tasks(place)) => list.place == *place,
        (Some(Pane::Bot { chat, .. }), Go::Bot(bot)) => {
            app.chats.get(chat).is_some_and(|c| c.bot == *bot)
        }
        (Some(Pane::Shell(a)), Go::Shell(b)) => a == b,
        (Some(Pane::Settings { .. }), Go::Settings) => true,
        (Some(Pane::Notices(_)), Go::Notices) => true,
        (Some(Pane::Pages(_)), Go::Pages) => true,
        (Some(Pane::Home(_)), Go::Home) => true,
        _ => false,
    };
    let mut rows: Vec<(Line<'static>, String, Option<Go>)> = Vec::new();
    let others = app.workspaces.len() + app.shells.len() + 18;
    let faces_fit = app.grain.is_some() && inner.height as usize >= others + app.bots.len() * 3;
    let width = inner.width as usize;
    let head = |rows: &mut Vec<_>, name: &str| {
        rows.push((Line::default(), String::new(), None));
        rows.push((
            Line::styled(name.to_owned(), ink(MUTED)),
            String::new(),
            None,
        ));
    };
    let unread = app.unread;
    rows.push((say!("ホーム").into(), String::new(), Some(Go::Home)));
    rows.push((
        say!("通知").into(),
        if unread > 0 {
            unread.to_string()
        } else {
            String::new()
        },
        Some(Go::Notices),
    ));
    rows.push((
        say!("アーティファクト"; "page").into(),
        String::new(),
        Some(Go::Pages),
    ));
    rows.push((
        say!("すべてのタスク").into(),
        String::new(),
        Some(Go::Tasks(Place::All)),
    ));
    rows.push((
        say!("未所属").into(),
        String::new(),
        Some(Go::Tasks(Place::Unfiled)),
    ));
    head(&mut rows, say!("ワークスペース"; "page"));
    let mut tree = Vec::new();
    branch(app, None, 0, &mut tree);
    let mut folds = Vec::new();
    for (depth, id, name) in tree {
        let name = cut(&name, width.saturating_sub(depth * 2 + 6));
        let parent = app
            .workspaces
            .iter()
            .any(|w| w.parent_id.as_deref() == Some(&*id));
        let fold = match (parent, app.folded.contains(&id)) {
            (false, _) => "  ",
            (true, true) => "▸ ",
            (true, false) => "▾ ",
        };
        if parent {
            folds.push((rows.len(), depth * 2, id.clone()));
        }
        let count = app.counts.get(&id).copied().unwrap_or(0);
        rows.push((
            format!("{}{fold}{name}", "  ".repeat(depth)).into(),
            if count > 0 {
                count.to_string()
            } else {
                String::new()
            },
            Some(Go::Tasks(Place::Workspace(id))),
        ));
    }
    rows.push((
        Line::styled(say!("+ 新規"), ink(MUTED)),
        String::new(),
        Some(Go::NewWorkspace),
    ));
    head(&mut rows, "bot");
    for bot in &app.bots {
        let chat = latest(app, &bot.id);
        rows.push((
            Line::from(vec![
                mark(app, chat),
                Span::raw(format!(" {}", bot_name(app, bot, width.saturating_sub(12)))),
            ]),
            word(chat).into(),
            Some(Go::Bot(bot.id.clone())),
        ));
        if faces_fit {
            for _ in 0..2 {
                let go = Some(Go::Bot(bot.id.clone()));
                rows.push((Line::default(), String::new(), go));
            }
        }
    }
    rows.push((
        Line::styled(say!("+ 新規"), ink(MUTED)),
        String::new(),
        Some(Go::NewBot),
    ));
    head(&mut rows, say!("ターミナル"));
    for (id, tab) in &app.shells {
        let seen = app
            .panes
            .values()
            .any(|p| matches!(p, Pane::Shell(held) if held == id));
        rows.push((
            format!("{} {id}", tab.name).into(),
            if seen {
                String::new()
            } else {
                say!("非表示"; "side").into()
            },
            Some(Go::Shell(*id)),
        ));
    }
    rows.push((
        Line::styled(say!("+ 新規"), ink(MUTED)),
        String::new(),
        Some(Go::NewShell),
    ));
    let last = inner.height.saturating_sub(1);
    for (y, x, id) in folds {
        if (y as u16) < last.saturating_sub(1) {
            let mut mark = row(inner, y as u16);
            mark.x += x as u16;
            mark.width = 2;
            app.spots.push((mark.intersection(inner), Spot::Fold(id)));
        }
    }
    let mut faces = Vec::new();
    let mut under = None;
    let spots: Vec<_> = rows
        .into_iter()
        .take(last.saturating_sub(1) as usize)
        .enumerate()
        .map(|(y, row)| (y as u16, row))
        .chain([(
            last,
            (say!("設定").into(), String::new(), Some(Go::Settings)),
        )])
        .map(|(y, (line, note, go))| {
            let area = row(inner, y);
            let on = go.as_ref().is_some_and(shown);
            if on {
                frame.render_widget(Block::new().style(Style::new().bg(RAISED)), area);
            }
            if let (Some(Go::Bot(id)), true) = (&go, faces_fit) {
                let Some(bot) = app.bots.iter().find(|b| b.id == *id) else {
                    return (area, go);
                };
                if line.width() > 0 {
                    let face = Rect {
                        width: 6,
                        height: 3,
                        ..area
                    };
                    faces.push((face.intersection(inner), bot, on));
                    let beside = Rect {
                        x: area.x + 7,
                        width: area.width - 7,
                        ..area
                    };
                    let chat = latest(app, id);
                    put(
                        frame,
                        beside,
                        Line::raw(bot_name(app, bot, beside.width as usize)),
                    );
                    if !word(chat).is_empty() {
                        let state = vec![
                            mark(app, chat),
                            Span::styled(format!(" {}", word(chat)), ink(MUTED)),
                        ];
                        under = Some((beside.offset(Offset::new(0, 1)), Line::from(state)));
                    }
                } else if let Some((area, state)) = under.take() {
                    put(frame, area, state);
                }
                return (area, go);
            }
            put(frame, area, line);
            let side = wide(&note);
            let right = Rect {
                x: area.right().saturating_sub(side),
                width: side,
                ..area
            };
            put(frame, right, Line::styled(note, ink(MUTED)));
            (area, go)
        })
        .collect();
    for (area, bot, on) in faces {
        portrait(app, frame, area, bot, if on { RAISED } else { SIDE });
    }
    app.spots.extend(
        spots
            .into_iter()
            .filter_map(|(area, go)| Some((area, Spot::Go(go?)))),
    );
}

fn bot_name(app: &App, bot: &AiBot, room: usize) -> String {
    match app.main_bot.as_deref() == Some(&bot.id) {
        true => format!("{} ★", cut(&bot.name, room.saturating_sub(2))),
        false => cut(&bot.name, room),
    }
}

fn latest<'a>(app: &'a App, bot: &str) -> Option<&'a Chat> {
    app.chats
        .values()
        .filter(|c| c.bot == bot)
        .max_by_key(|c| (c.busy(), c.since))
}

fn branch(app: &App, parent: Option<&str>, depth: usize, out: &mut Vec<(usize, String, String)>) {
    for w in &app.workspaces {
        if w.parent_id.as_deref() == parent {
            out.push((depth, w.id.clone(), w.name.clone()));
            if !app.folded.contains(&w.id) {
                branch(app, Some(&w.id), depth + 1, out);
            }
        }
    }
}

fn name_of(app: &App, id: PaneId) -> String {
    match app.panes.get(&id) {
        Some(Pane::Tasks(list)) => match &list.place {
            Place::All => say!("すべてのタスク").into(),
            Place::Unfiled => say!("未所属").into(),
            Place::Workspace(id) => app
                .workspaces
                .iter()
                .find(|w| w.id == *id)
                .map_or("—".into(), |w| w.name.clone()),
        },
        Some(Pane::Bot { chat, .. }) => app
            .chats
            .get(chat)
            .and_then(|c| app.bots.iter().find(|b| b.id == c.bot))
            .map_or("bot".into(), |b| bot_name(app, b, usize::MAX)),
        Some(Pane::Shell(id)) => app.shells.get(id).map_or(say!("ターミナル").into(), |t| {
            format!("{} {id}", t.name)
        }),
        Some(Pane::Settings { .. }) => say!("設定").into(),
        Some(Pane::Notices(_)) => say!("通知").into(),
        Some(Pane::Home(_)) => say!("ホーム").into(),
        Some(Pane::Pages(_)) => say!("アーティファクト"; "page").into(),
        _ => say!("中身を選ぶ").into(),
    }
}

fn pane(app: &mut App, frame: &mut Frame, id: PaneId, area: Rect) {
    let on = app.focus() == id;
    let tabs = app.layout.tabs(id);
    let mut title = vec![Span::raw(" ")];
    let mut names = Vec::new();
    for tab in if tabs.is_empty() { vec![id] } else { tabs } {
        let style = match (tab == id, on) {
            (true, true) => ink(GOLD),
            (true, false) => ink(INK),
            _ => ink(MUTED),
        };
        if let Some(Pane::Bot { chat, .. }) = app.panes.get(&tab) {
            let chat = app.chats.get(chat);
            if !word(chat).is_empty() {
                title.push(mark(app, chat));
                title.push(Span::raw(" "));
            }
        }
        let name = Span::styled(cut(&name_of(app, tab), 24), style);
        let before: usize = title.iter().map(Span::width).sum();
        names.push((before as u16, name.width() as u16, tab));
        title.push(name);
        title.push(Span::raw("  "));
    }
    title.pop();
    title.push(Span::raw(" "));
    let ground = match app.panes.get(&id) {
        Some(Pane::Shell(_)) => Color::from_u32(BACKGROUND),
        _ => CARD,
    };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(ink(if on { GOLD } else { LINE }))
        .style(Style::new().bg(ground).fg(INK))
        .title(Line::from(title));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    app.inner.insert(id, inner);
    if names.len() > 1 {
        for (x, width, tab) in names {
            let spot = Rect::new(area.x + 1 + x, area.y, width, 1).intersection(area);
            app.spots.push((spot, Spot::Tab(tab)));
        }
    }
    let padded = inner.inner(Margin::new(1, 0));
    if padded.width < 4 || padded.height < 2 {
        return;
    }
    let mut rows = Vec::new();
    let mut spots = Vec::new();
    match app.panes.get(&id) {
        Some(Pane::Pick { query, cursor }) => rows = pick(app, frame, padded, query, cursor, on),
        Some(Pane::Tasks(list)) => rows = tasks(app, frame, padded, list, on),
        Some(Pane::Bot {
            chat,
            editor,
            back,
            link,
            picked,
            chooser,
            history,
            react,
        }) => {
            if let Some(react) = react {
                rows = reacting(frame, padded, react, on);
            } else if let Some(history) = history {
                rows = listed(app, frame, padded, history, on);
            } else if let Some(chat) = app.chats.get(chat) {
                let chooser = chooser.as_deref();
                let (links, choices, called);
                (links, choices, rows, called) = talk(
                    app,
                    frame,
                    padded,
                    chat,
                    (editor, chooser),
                    (*back, *link, picked),
                    on,
                );
                spots.extend(called.into_iter().map(|(r, ix)| (r, Spot::Call(id, ix))));
                spots.extend(links.into_iter().map(|(r, url)| (r, Spot::Link(url))));
                spots.extend(choices.into_iter().map(|(r, pressed)| match pressed {
                    Pressed::Say(text) => (r, Spot::Say(id, text)),
                    Pressed::Waiting(said, act) => (r, Spot::Waiting(id, said, act)),
                }));
            }
        }
        Some(Pane::Shell(shell)) => {
            if let Some(tab) = app.shells.get(shell) {
                terminal(frame, inner, &tab.terminal, on);
            }
        }
        Some(Pane::Notices(listed)) => rows = noticed(app, frame, padded, listed, on),
        Some(Pane::Pages(held)) => rows = paged(app, frame, padded, held.as_deref(), on),
        Some(Pane::Home(home)) => rows = landed(app, frame, padded, home, on),
        Some(Pane::Settings {
            page: Some(page), ..
        }) => rows = managed(frame, padded, page, on),
        Some(Pane::Settings {
            at, bot, editor, ..
        }) => {
            let editing = bot.as_deref().filter(|_| editor.is_some());
            rows = settings(app, frame, padded, *at, (editor.as_ref(), editing), on);
        }
        None => {}
    }
    let rows = rows.into_iter().map(|(r, ix)| (r, Spot::Row(id, ix)));
    app.spots.extend(rows);
    app.spots.extend(spots);
}

fn field(frame: &mut Frame, area: Rect, editor: &Editor, hint: &str, on: bool) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(ink(if on { MUTED } else { LINE }));
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    if editor.is_empty() && !on {
        put(frame, inner, Line::styled(hint.to_owned(), ink(MUTED)));
    }
    let (rows, (x, y)) = editor.rows(inner.width as usize);
    let skip = (y + 1).saturating_sub(inner.height as usize);
    for (ix, text) in rows.into_iter().skip(skip).enumerate() {
        put(frame, row(inner, ix as u16), Line::raw(text));
    }
    if on {
        frame.set_cursor_position(Position::new(
            (inner.x + x as u16).min(inner.right()),
            inner.y + (y - skip) as u16,
        ));
    }
}

fn reacting(frame: &mut Frame, area: Rect, react: &React, on: bool) -> Vec<(Rect, usize)> {
    let mut rows = Vec::new();
    let [top, list] = Split::vertical([Constraint::Length(3), Constraint::Fill(1)]).areas(area);
    let hint = match react.on {
        Some(_) => say!("絵文字を検索"),
        None => say!("検索"),
    };
    field(frame, top, &react.query, hint, on);
    let skip = (react.at + 1).saturating_sub(list.height as usize);
    let shown = react.rows().into_iter().enumerate().skip(skip);
    for (y, (ix, one)) in shown.take(list.height as usize).enumerate() {
        let area = row(list, y as u16);
        rows.push((area, ix));
        if react.at == ix {
            frame.render_widget(Block::new().style(Style::new().bg(CHOSEN)), area);
        }
        let text = match one {
            react::Choice::Message(_, line) => format!(" {line}"),
            react::Choice::Emoji(emoji, mine) => {
                let mark = if mine { "✓" } else { " " };
                let name = reactions::name(emoji).unwrap_or_default();
                format!(" {mark} {emoji}  {name}")
            }
        };
        put(frame, area, Line::raw(cut(&text, area.width as usize)));
    }
    rows
}

fn listed(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    history: &History,
    on: bool,
) -> Vec<(Rect, usize)> {
    let mut rows = Vec::new();
    let [top, list] = Split::vertical([Constraint::Length(3), Constraint::Fill(1)]).areas(area);
    field(frame, top, &history.query, say!("検索"), on);
    let found = history.found(|bot| app.bot_name(bot));
    if found.is_empty() {
        let empty = match history.query.is_empty() {
            true => say!("会話はまだありません"),
            false => say!("見つかりません"),
        };
        put(frame, row(list, 1), Line::styled(empty, ink(MUTED)));
    }
    let now = malakt_core::now_ms();
    let skip = (history.at + 1).saturating_sub(list.height as usize);
    let shown = found.into_iter().enumerate().skip(skip);
    for (y, (ix, chat)) in shown.take(list.height as usize).enumerate() {
        let area = row(list, y as u16);
        rows.push((area, ix));
        if history.at == ix {
            frame.render_widget(Block::new().style(Style::new().bg(CHOSEN)), area);
        }
        let ago = view::format_relative(chat.updated, now);
        let room = (area.width as usize / 2).saturating_sub(ago.width() + 3);
        let bot = cut(&app.bot_name(chat.bot.as_deref()), room);
        let about = format!("{bot}  {ago} ");
        let side = wide(&about).min(area.width);
        let [left, right] =
            Split::horizontal([Constraint::Fill(1), Constraint::Length(side)]).areas(area);
        let title = cut(&chat.title, left.width.saturating_sub(2) as usize);
        put(frame, left, Line::raw(format!(" {title}")));
        put(frame, right, Line::styled(about, ink(MUTED)));
    }
    rows
}

fn pick(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    query: &Editor,
    cursor: &Cursor<Go>,
    on: bool,
) -> Vec<(Rect, usize)> {
    let mut rows = Vec::new();
    let [top, list] = Split::vertical([Constraint::Length(3), Constraint::Fill(1)]).areas(area);
    field(frame, top, query, say!("検索"), on);
    let choices = app.choices(&query.text());
    let chosen = cursor.on(&app.picks(&query.text()));
    let skip = (chosen.unwrap_or(cursor.at) + 1).saturating_sub(list.height as usize);
    let shown = choices.into_iter().enumerate().skip(skip);
    for (y, (ix, (kind, name, _))) in shown.take(list.height as usize).enumerate() {
        let area = row(list, y as u16);
        rows.push((area, ix));
        if chosen == Some(ix) {
            frame.render_widget(Block::new().style(Style::new().bg(CHOSEN)), area);
        }
        let pad = " ".repeat(11usize.saturating_sub(kind.width()));
        put(
            frame,
            area,
            Line::from(vec![
                Span::styled(format!(" {kind}{pad}"), ink(MUTED)),
                Span::raw(cut(&name, area.width.saturating_sub(14) as usize)),
            ]),
        );
    }
    rows
}

struct NoticeLine {
    at: Option<usize>,
    left: Line<'static>,
    right: String,
}

fn notice_lines(app: &App, listed: &NoticeList, width: usize, now: i64) -> Vec<NoticeLine> {
    let mut lines = Vec::new();
    let mut heading = String::new();
    for (ix, notice) in app.notices.iter().enumerate() {
        let section = notice.section(&listed.fresh, now);
        if section != heading {
            heading.clone_from(&section);
            lines.push(NoticeLine {
                at: None,
                left: Line::styled(section, ink(MUTED)),
                right: String::new(),
            });
        }
        let fresh = notice.is_new(&listed.fresh);
        let color = if fresh { INK } else { MUTED };
        let dot = if fresh { "● " } else { "  " };
        let lead = match notice.kind {
            NoticeKind::Fault => Span::styled(" !  ", ink(RED)),
            _ => Span::raw("    "),
        };
        let indent = 6;
        let when = notice.when(&listed.fresh, now);
        let whole = notice.title();
        let title = cut(&whole, width.saturating_sub(indent + 1 + when.width()));
        let shortened = title != whole;
        lines.push(NoticeLine {
            at: Some(ix),
            left: Line::from(vec![
                Span::styled(dot, ink(GOLD)),
                lead,
                Span::styled(title, ink(color)),
            ]),
            right: when,
        });
        let room = width.saturating_sub(indent + 1);
        let pad = " ".repeat(indent);
        let below = match listed.opened.as_deref() == Some(notice.id.as_str()) {
            true if shortened => wrap(&notice.text, room.max(1)),
            true => wrap(notice.body(), room.max(1)),
            false => vec![cut(&notice.summary(), room)],
        };
        for text in below {
            lines.push(NoticeLine {
                at: Some(ix),
                left: Line::styled(format!("{pad}{text}"), ink(MUTED)),
                right: String::new(),
            });
        }
    }
    lines
}

fn noticed(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    listed: &NoticeList,
    on: bool,
) -> Vec<(Rect, usize)> {
    let mut rows = Vec::new();
    if app.notices.is_empty() {
        let empty = say!("通知はまだありません。");
        put(frame, row(area, 0), Line::styled(empty, ink(MUTED)));
    }
    let chosen = notices::chosen(&app.notices, listed.held.as_deref());
    let lines = notice_lines(app, listed, area.width as usize, malakt_core::now_ms());
    let height = area.height as usize;
    let first = lines.iter().position(|l| l.at == chosen).unwrap_or(0);
    let last = lines.iter().rposition(|l| l.at == chosen).unwrap_or(0);
    let mut skip = (last + 1).saturating_sub(height).min(first);
    let expanded =
        chosen.is_some_and(|at| listed.opened.as_deref() == Some(app.notices[at].id.as_str()));
    if expanded {
        let below = (last + 1).saturating_sub(height).max(first) - first;
        listed.scroll.set(listed.scroll.get().min(below));
        skip = skip.max(first.min(last)) + listed.scroll.get();
    }
    for (y, shown) in lines.into_iter().skip(skip).take(height).enumerate() {
        let line = row(area, y as u16);
        if let Some(ix) = shown.at {
            rows.push((line, ix));
            if chosen == Some(ix) {
                let back = if on { CHOSEN } else { RAISED };
                frame.render_widget(Block::new().style(Style::new().bg(back)), line);
            }
        }
        put(frame, line, shown.left);
        let side = (wide(&shown.right)).min(line.width);
        let right = Rect {
            x: line.right() - side,
            width: side,
            ..line
        };
        put(frame, right, Line::styled(shown.right, ink(MUTED)));
    }
    rows
}

fn landed(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    home: &Landing,
    on: bool,
) -> Vec<(Rect, usize)> {
    let mine = if home.mine { "✓" } else { " " };
    let mut lines: Vec<(Option<usize>, Line, Line)> = vec![(
        None,
        Line::styled(say!("期限が近いタスク"), ink(MUTED)),
        Line::styled(format!("[{mine}] {}", say!("自分の担当だけ")), ink(MUTED)),
    )];
    if home.due.is_empty() {
        let empty = match home.mine {
            true => say!("自分が担当の、期限が近いタスクはありません。"),
            false => say!("期限が近いタスクはありません。"),
        };
        lines.push((None, Line::styled(empty, ink(MUTED)), Line::default()));
    }
    for (ix, task) in home.due.iter().enumerate() {
        let name = Line::from(vec![
            status_mark(task.status),
            Span::raw(format!(" {}", task.title)),
        ]);
        lines.push((Some(ix), name, Line::from(due(task, app.due_format))));
    }
    lines.push((None, Line::default(), Line::default()));
    let head = Line::styled(say!("ワークスペース"; "page"), ink(MUTED));
    lines.push((None, head, Line::default()));
    let today = view::today();
    let roots = app.workspaces.iter().filter(|w| w.parent_id.is_none());
    for (ix, workspace) in roots.enumerate() {
        let date = workspace
            .date
            .as_deref()
            .map(|date| view::format_date(date, &today))
            .unwrap_or_default();
        let name = Line::raw(workspace.name.clone());
        let date = Line::styled(date, ink(MUTED));
        lines.push((Some(home.due.len() + ix), name, date));
    }
    let chosen = app.home_at(home);
    let at = lines
        .iter()
        .position(|(ix, ..)| ix.is_some() && *ix == chosen)
        .unwrap_or(0);
    let skip = (at + 1).saturating_sub(area.height as usize);
    let mut rows = Vec::new();
    let shown = lines.into_iter().skip(skip).take(area.height as usize);
    for (y, (ix, left, right)) in shown.enumerate() {
        let line = row(area, y as u16);
        if let Some(ix) = ix {
            rows.push((line, ix));
            if chosen == Some(ix) {
                let back = if on { CHOSEN } else { RAISED };
                frame.render_widget(Block::new().style(Style::new().bg(back)), line);
            }
        }
        let side = (right.width() as u16).min(line.width);
        let room = Rect {
            width: line.width.saturating_sub(side + 1),
            ..line
        };
        put(frame, room, left);
        let end = Rect {
            x: line.right() - side,
            width: side,
            ..line
        };
        put(frame, end, right);
    }
    rows
}

fn filters_of(app: &App, frame: &mut Frame, area: Rect, list: &TaskList, at: usize) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(ink(MUTED));
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    let skip = (at + 1).saturating_sub(usize::from(inner.height));
    let fields = Field::shown(&list.place);
    for (y, (ix, field)) in fields.iter().enumerate().skip(skip).enumerate() {
        let line = row(inner, y as u16);
        if line.height == 0 {
            break;
        }
        if ix == at {
            frame.render_widget(Block::new().style(Style::new().bg(CHOSEN)), line);
        }
        let value = field.value(&list.query, &app.people, &app.workspaces);
        let text = format!("{}  {value}", field.label());
        put(frame, line, Line::raw(cut(&text, line.width as usize)));
    }
}

fn paged(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    held: Option<&str>,
    on: bool,
) -> Vec<(Rect, usize)> {
    let mut rows = Vec::new();
    if app.pages.is_empty() {
        let empty = say!("アーティファクトはまだありません。");
        put(frame, row(area, 0), Line::styled(empty, ink(MUTED)));
    }
    let chosen = pages::chosen(&app.pages, held);
    let skip = (chosen.unwrap_or(0) + 1).saturating_sub(area.height as usize);
    let now = malakt_core::now_ms();
    let shown = app.pages.iter().enumerate().skip(skip);
    for (y, (ix, page)) in shown.take(area.height as usize).enumerate() {
        let line = row(area, y as u16);
        rows.push((line, ix));
        if chosen == Some(ix) {
            let back = if on { CHOSEN } else { RAISED };
            frame.render_widget(Block::new().style(Style::new().bg(back)), line);
        }
        let when = view::format_relative(page.updated_at, now);
        let room = (line.width as usize).saturating_sub(2 + when.width());
        put(frame, line, Line::raw(cut(&page.title, room)));
        let side = (wide(&when)).min(line.width);
        let right = Rect {
            x: line.right() - side,
            width: side,
            ..line
        };
        put(frame, right, Line::styled(when, ink(MUTED)));
    }
    rows
}

fn status_mark(status: Status) -> Span<'static> {
    match status {
        Status::NeedsAction => Span::styled("○", ink(MUTED)),
        Status::InProcess => Span::styled("◐", ink(BLUE)),
        Status::Completed => Span::styled("✓", ink(GREEN)),
        Status::Cancelled => Span::styled("×", ink(MUTED)),
    }
}

fn due(task: &Task, format: DueFormat) -> Span<'static> {
    if task.due.is_none() && task.start.is_none() {
        return Span::raw("");
    }
    let (text, tone) = view::due_look(task, &view::now(), format);
    let color = match tone {
        DueTone::Normal => INK,
        DueTone::Muted => MUTED,
        DueTone::Near => BLUE,
        DueTone::Late => RED,
    };
    Span::styled(text, ink(color))
}

fn assignees(app: &App, task: &Task) -> String {
    let names: Vec<&str> = task
        .assignee_ids
        .iter()
        .map(|id| view::person_name(&app.people, id))
        .collect();
    names.join(say!("・"; "list"))
}

fn tasks(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    list: &TaskList,
    on: bool,
) -> Vec<(Rect, usize)> {
    let mut rows = Vec::new();
    let bar = match &list.typing {
        Typing::None => 0,
        Typing::Description(_)
        | Typing::Instruction(_)
        | Typing::Reply { .. }
        | Typing::Edit(_) => {
            let (rows, _) = list.editor.rows(area.width.saturating_sub(4) as usize);
            rows.len().min(10) as u16 + 2
        }
        Typing::Filter(_) => Field::shown(&list.place).len() as u16 + 2,
        Typing::Choose(picking) => {
            let about = told(picking, area.width as usize).len();
            (picking.shown(&list.editor.text()).len().min(8) + about) as u16 + 3
        }
        _ => 3,
    };
    let [head, mut body, bottom] = Split::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(bar),
    ])
    .areas(area);
    let tab = |tab: view::Tab| {
        let style = if list.query.tab == tab {
            ink(INK).add_modifier(Modifier::UNDERLINED)
        } else {
            ink(MUTED)
        };
        let count = list.counts.of(tab);
        Span::styled(format!("{} {count}", tab.label()), style)
    };
    let mut line = vec![
        tab(view::Tab::Open),
        Span::raw("  "),
        tab(view::Tab::Closed),
        Span::raw("  "),
        tab(view::Tab::Others),
    ];
    if !list.query.q.is_empty() {
        line.push(Span::styled(
            format!("  {}", say!("検索: {query}", query = list.query.q)),
            ink(GOLD),
        ));
    }
    let shown = list.query.in_place(list.place == Place::All);
    let filters = shown.active_count() - usize::from(!list.query.q.trim().is_empty());
    if filters > 0 {
        let told = format!("  {} {filters}", say!("絞り込み"));
        line.push(Span::styled(told, ink(GOLD)));
    }
    if list.query.sort != view::Sort::default() || list.query.descending {
        let turned = match list.query.descending {
            true => format!(" ({})", say!("逆順")),
            false => String::new(),
        };
        let sort = format!("  {}{turned}", list.query.sort.label());
        line.push(Span::styled(sort, ink(MUTED)));
    }
    put(frame, head, Line::from(line));
    if let Typing::Filter(filtering) = &list.typing {
        filters_of(app, frame, bottom, list, filtering.at);
    } else if list.typing != Typing::None {
        let hint = match list.typing {
            Typing::Search => say!("キーワード"),
            Typing::Comment => say!("コメント"),
            Typing::Title(_) => say!("タイトル"),
            Typing::Due(_) | Typing::Start(_) => "YYYY-MM-DD",
            Typing::Description(_) => say!("説明"),
            Typing::Estimate(_) => say!("予想工数"),
            Typing::Choose(ref picking) if picking.of == Of::Percent => say!("進捗"),
            Typing::Choose(ref picking) if picking.of == Of::Repeat => say!("繰り返し"),
            Typing::Choose(ref picking) if picking.of == Of::RepeatEvery => say!("間隔"),
            Typing::Choose(ref picking) if picking.of == Of::RepeatDays => say!("曜日"),
            Typing::Choose(ref picking) if picking.of == Of::RepeatTime => say!("時刻"),
            Typing::Instruction(_) => say!("AI への指示"),
            Typing::Choose(ref picking) if picking.of == Of::Url => "URL",
            Typing::Choose(ref picking) if picking.of == Of::Parent => say!("親タスク"),
            Typing::Choose(ref picking) if picking.of == Of::Assignee => say!("担当"),
            Typing::Choose(ref picking) if picking.of == Of::Label => say!("ラベル"),
            Typing::Choose(ref picking) if picking.of == Of::Place => say!("タスクを移動"),
            Typing::Choose(_) => say!("タスクを削除"),
            Typing::Subtask(_) => say!("サブタスクを追加"),
            Typing::Reply { .. } => say!("返信"),
            Typing::Edit(_) => say!("コメント"),
            _ => say!("タスクを追加"),
        };
        let mut input = bottom;
        if let Typing::Choose(picking) = &list.typing {
            let [above, below] =
                Split::vertical([Constraint::Fill(1), Constraint::Length(3)]).areas(bottom);
            options(frame, above, picking, &list.editor.text());
            input = below;
        }
        field(frame, input, &list.editor, hint, on);
    }
    let wide = area.width >= 80;
    if let Some((task, comments)) = list.open.as_ref().filter(|_| wide || !list.on_folder()) {
        let share = if wide { 55 } else { 100 };
        let [rest, right] =
            Split::horizontal([Constraint::Fill(1), Constraint::Percentage(share)]).areas(body);
        let chosen = list.comment.as_deref();
        detail(app, frame, right, task, comments, &list.related, chosen);
        body = rest;
        if body.width == 0 {
            return rows;
        }
    }
    if list.rows.is_empty() {
        put(frame, row(body, 1), Line::styled(list.empty, ink(MUTED)));
    }
    let roomy = body.width >= 60;
    let shown = |column| app.columns.contains(&column);
    let dated = |task: &Task| match shown(Column::Due) {
        true => due(task, app.due_format),
        false => Span::raw(""),
    };
    let dues = list.rows.iter().map(|row| match row {
        Entry::Task { task, .. } => dated(task).width(),
        Entry::Folder { .. } => 0,
    });
    let due_width = dues.max().unwrap_or(0);
    let who = |task: &Task| match shown(Column::Assignee) {
        true => cut(&assignees(app, task), 16),
        false => String::new(),
    };
    let whos = list.rows.iter().map(|row| match row {
        Entry::Task { task, .. } => who(task).width(),
        Entry::Folder { .. } => 0,
    });
    let who_width = whos.max().unwrap_or(0);
    let now = malakt_core::now_ms();
    let timing = view::Timing {
        workspaces: &app.workspaces,
        standard: app.time_standard,
        now,
    };
    let me = app.me();
    let timed = [Column::Updated, Column::Estimate, Column::Elapsed];
    let timed: Vec<Column> = timed.into_iter().filter(|c| roomy && shown(*c)).collect();
    let value = |task: &Task, column| match column {
        Column::Updated => (view::format_relative(task.updated_at, now), MUTED),
        Column::Estimate => {
            let estimate = task.estimate.map(|e| format!("⏳{}", e.label()));
            (estimate.unwrap_or_default(), MUTED)
        }
        _ => match timing.span(task, me.as_deref()) {
            Some(span) => {
                let over = malakt_core::timing::over_estimate(task, Some(span));
                let color = if over { RED } else { MUTED };
                (format!("⌛{}", elapsed_label(span.ms())), color)
            }
            None => (String::new(), MUTED),
        },
    };
    let timed: Vec<(Column, usize)> = timed
        .into_iter()
        .map(|column| {
            let widths = list.rows.iter().map(|row| match row {
                Entry::Task { task, .. } => value(task, column).0.width(),
                Entry::Folder { .. } => 0,
            });
            (column, widths.max().unwrap_or(0))
        })
        .collect();
    let priorities = [say!("高"), say!("中"), say!("低")].map(UnicodeWidthStr::width);
    let priority_width = priorities.into_iter().max().unwrap_or(0);
    let timed_width = |column| {
        let found = timed.iter().find(|(c, width)| *c == column && *width > 0);
        found.map_or(0, |(_, width)| width + 1)
    };
    let wanted = |show: bool, width: usize| if show { width + 2 } else { 0 };
    let [due_fits, priority_fits, who_fits, updated_fits, estimate_fits, elapsed_fits] = fitting(
        [
            due_width,
            wanted(roomy && shown(Column::Priority), priority_width),
            wanted(roomy && who_width > 0, who_width),
            timed_width(Column::Updated),
            timed_width(Column::Estimate),
            timed_width(Column::Elapsed),
        ],
        (body.width as usize).saturating_sub(TITLE_ROOM + 2),
    );
    let timed: Vec<(Column, usize)> = timed
        .into_iter()
        .filter(|(column, _)| match column {
            Column::Updated => updated_fits,
            Column::Estimate => estimate_fits,
            _ => elapsed_fits,
        })
        .collect();
    let skip = (list.at() + 2).saturating_sub(body.height as usize);
    for (y, (ix, entry)) in list.rows.iter().enumerate().skip(skip).enumerate() {
        let area = row(body, y as u16 + 1);
        if area.height == 0 {
            break;
        }
        rows.push((area, ix));
        if list.chosen_row() == Some(ix) {
            let back = if on { CHOSEN } else { RAISED };
            frame.render_widget(Block::new().style(Style::new().bg(back)), area);
        }
        let (task, depth) = match entry {
            Entry::Task { task, depth } => (task, *depth),
            Entry::Folder {
                name,
                depth,
                count,
                open,
                ..
            } => {
                let mark = if *open { "▾" } else { "▸" };
                let line = format!("{} {mark} {name}  {count}", "  ".repeat(*depth));
                put(
                    frame,
                    area,
                    Line::styled(cut(&line, area.width as usize), ink(MUTED)),
                );
                continue;
            }
        };
        let due = match due_fits {
            true => dated(task),
            false => Span::raw(""),
        };
        let pad = match roomy && due_fits {
            true => due_width - due.width(),
            false => 0,
        };
        let pad = Span::raw(" ".repeat(pad));
        let mut right = vec![pad, due, Span::raw(" ")];
        for (column, width) in &timed {
            let (text, color) = value(task, *column);
            let gap = " ".repeat(width - text.width() + 1);
            let at = right.len() - 1;
            right.insert(at, Span::styled(format!("{gap}{text}"), ink(color)));
        }
        if who_fits {
            let who = who(task);
            let gap = " ".repeat(who_width - who.width() + 2);
            right.insert(0, Span::styled(format!("{who}{gap}"), ink(MUTED)));
        }
        if priority_fits {
            let (word, color) = match Priority::of(task.priority) {
                Priority::High => (say!("高"), RED),
                Priority::Mid => (say!("中"), ORANGE),
                Priority::Low => (say!("低"), MUTED),
                Priority::None => ("", MUTED),
            };
            let gap = " ".repeat(priority_width - word.width() + 2);
            right.insert(0, Span::styled(format!("{word}{gap}"), ink(color)));
        }
        let right = Line::from(right);
        let side = (right.width() as u16).min(area.width);
        let [left, _, end] = Split::horizontal([
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(side),
        ])
        .areas(area);
        let count = match shown(Column::Comments) && task.comments.count > 0 {
            true => format!("  💬{}", task.comments.count),
            false => String::new(),
        };
        let room = (left.width as usize).saturating_sub(3 + depth * 2 + count.width());
        let title = cut(&task.title, room);
        let said = match (&task.comments.last, roomy && shown(Column::LastComment)) {
            (Some(last), true) => {
                let when = view::format_relative(last.created_at, now);
                let text = format!("  {}  {when}", view::one_line(&last.body));
                let left_over = room.saturating_sub(title.width());
                match left_over >= 8 {
                    true => cut(&text, left_over),
                    false => String::new(),
                }
            }
            _ => String::new(),
        };
        let style = if task.status.is_open() {
            ink(INK)
        } else {
            ink(MUTED)
        };
        put(
            frame,
            left,
            Line::from(vec![
                Span::raw(" ".repeat(1 + depth * 2)),
                status_mark(task.status),
                Span::styled(format!(" {title}"), style),
                Span::styled(count, ink(MUTED)),
                Span::styled(said, ink(MUTED)),
            ]),
        );
        put(frame, end, right);
    }
    rows
}

fn told(picking: &Picking, width: usize) -> Vec<String> {
    let lines = std::iter::once(picking.asked.as_str()).chain(picking.about.iter().copied());
    let lines = lines.filter(|line| !line.is_empty());
    lines.flat_map(|line| wrap(line, width)).collect()
}

fn options(frame: &mut Frame, area: Rect, picking: &Picking, query: &str) {
    frame.render_widget(Block::new().style(Style::new().bg(SIDE)), area);
    let lines = told(picking, area.width as usize);
    let [top, area] =
        Split::vertical([Constraint::Length(lines.len() as u16), Constraint::Fill(1)]).areas(area);
    for (y, line) in lines.into_iter().enumerate() {
        put(frame, row(top, y as u16), Line::styled(line, ink(GOLD)));
    }
    let shown = picking.shown(query);
    let at = picking.at.min(shown.len().saturating_sub(1));
    let skip = (at + 1).saturating_sub(area.height as usize);
    let rows = shown.into_iter().enumerate().skip(skip);
    for (y, (ix, choice)) in rows.take(area.height as usize).enumerate() {
        let area = row(area, y as u16);
        if ix == at {
            frame.render_widget(Block::new().style(Style::new().bg(CHOSEN)), area);
        }
        let mark = match (choice.new, choice.on) {
            (true, _) => "＋",
            (false, true) => "✓",
            (false, false) => " ",
        };
        let name = cut(&choice.name, area.width.saturating_sub(5) as usize);
        put(frame, area, Line::raw(format!(" {mark} {name}")));
    }
}

fn detail(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    task: &Task,
    comments: &[malakt_core::Comment],
    related: &Related,
    chosen: Option<&str>,
) {
    frame.render_widget(Block::new().style(Style::new().bg(SIDE)), area);
    let inner = area.inner(Margin::new(2, 1));
    let width = inner.width as usize;
    let mut lines: Vec<Line> = wrap(&task.title, width)
        .into_iter()
        .map(|t| Line::styled(t, ink(INK).add_modifier(Modifier::BOLD)))
        .collect();
    lines.push(Line::from(vec![
        status_mark(task.status),
        Span::raw(format!(" {}  ", task.status.label())),
        due(task, app.due_format),
        Span::styled(format!("  {}", assignees(app, task)), ink(MUTED)),
    ]));
    let labelled = |name: &str, value: &str| {
        let text = format!("{name}  {value}");
        wrap(&text, width).into_iter().map(Line::raw)
    };
    let priority = Priority::of(task.priority);
    if priority != Priority::None {
        lines.extend(labelled(say!("優先度"), priority.label()));
    }
    if !task.categories.is_empty() {
        let names = task.categories.join(say!("・"; "list"));
        lines.extend(labelled(say!("ラベル"), &names));
    }
    if let Some(estimate) = task.estimate {
        lines.extend(labelled(say!("予想工数"), &estimate.label()));
    }
    if task.percent > 0 {
        lines.extend(labelled(say!("進捗"), &format!("{}%", task.percent)));
    }
    if let Some(repeat) = &related.repeat {
        lines.extend(labelled(say!("繰り返し"), repeat));
    }
    if let Some(instruction) = &related.instruction {
        lines.extend(labelled(say!("AI への指示"), instruction));
    }
    for url in &task.urls {
        lines.extend(labelled("URL", url));
    }
    if let Some(parent) = &related.parent {
        lines.extend(labelled(say!("親タスク"), parent));
    }
    for name in &related.attached {
        lines.extend(labelled(say!("添付"), name));
    }
    if !related.subtasks.is_empty() {
        lines.push(Line::default());
        lines.push(Line::styled(say!("サブタスク"), ink(MUTED)));
        for (status, title) in &related.subtasks {
            let title = cut(title, width.saturating_sub(2));
            let title = Span::raw(format!(" {title}"));
            lines.push(Line::from(vec![status_mark(*status), title]));
        }
    }
    if !task.description.is_empty() {
        lines.push(Line::default());
        lines.extend(wrap(&task.description, width).into_iter().map(Line::raw));
    }
    let mut skip = 0;
    for comment in comments {
        let who = match &comment.actor {
            malakt_core::Actor::Bot { name, .. } => name.clone(),
            _ => app
                .people
                .iter()
                .find(|p| Some(&p.id) == comment.author_id.as_ref())
                .map_or("—".into(), |p| p.name.clone()),
        };
        let when = view::format_chat_time(comment.created_at, malakt_core::now_ms());
        lines.push(Line::default());
        let start = lines.len();
        let mut marks = String::new();
        if comment.is_edited() {
            marks.push_str(say!("（編集済み）"));
        }
        if comment.pinned {
            marks.push_str("  📌");
        }
        if comment.resolved_at.is_some() {
            marks.push_str("  ");
            marks.push_str(say!("解決済み"));
        }
        let reply = if comment.reply_to.is_some() {
            "↳ "
        } else {
            ""
        };
        let mut said = vec![Line::from(vec![
            Span::styled(format!("{reply}{who}"), ink(GOLD)),
            Span::styled(format!("  {when}{marks}"), ink(MUTED)),
        ])];
        said.extend(wrap(&comment.body, width).into_iter().map(Line::raw));
        if chosen == Some(comment.id.as_str()) {
            said = said
                .into_iter()
                .map(|line| line.style(Style::new().bg(CHOSEN)))
                .collect();
            let end = start + said.len();
            skip = end.saturating_sub(inner.height as usize).min(start);
        }
        lines.extend(said);
    }
    frame.render_widget(Paragraph::new(lines).scroll((skip as u16, 0)), inner);
}

#[derive(Debug, PartialEq)]
enum Pressed {
    Say(String),
    Waiting(u64, WaitingAct),
}

fn queued(width: usize, said: u64) -> Row {
    let state = say!("送信待ち");
    let acts = [
        (say!("止めて送信"), WaitingAct::Now),
        (say!("キャンセル"; "queue"), WaitingAct::Cancel),
    ];
    let taken: usize = acts.iter().map(|(name, _)| name.width() + 4).sum();
    let mut x = width.saturating_sub(state.width() + taken);
    let mut spans = vec![Span::raw(" ".repeat(x)), Span::styled(state, ink(MUTED))];
    x += state.width();
    let mut pressed = Vec::new();
    for (name, act) in acts {
        let label = format!(" {name} ");
        spans.push(Span::raw("  "));
        x += 2;
        let wide = wide(&label);
        pressed.push((x as u16, wide, Pressed::Waiting(said, act)));
        x += usize::from(wide);
        spans.push(Span::styled(label, Style::new().bg(RAISED).fg(INK)));
    }
    let mut row = Row::from(Line::from(spans));
    row.acts = pressed;
    row
}

struct Row {
    line: Line<'static>,
    links: Vec<(u16, u16, usize)>,
    choice: Option<String>,
    selected: bool,
    acts: Vec<(u16, u16, Pressed)>,
}

impl From<Line<'static>> for Row {
    fn from(line: Line<'static>) -> Self {
        Self {
            line,
            links: Vec::new(),
            choice: None,
            selected: false,
            acts: Vec::new(),
        }
    }
}

fn linked(text: &str, width: usize, first: usize, chosen: Option<usize>) -> (Vec<Row>, Vec<Link>) {
    let (text, links) = link::read(text);
    let mut rows = Vec::new();
    let mut at = 0;
    for line in text.split('\n') {
        for row in Editor::with(line).rows(width).0 {
            let mut spans: Vec<Span> = Vec::new();
            let mut places: Vec<(u16, u16, usize)> = Vec::new();
            let mut x = 0;
            for c in row.chars() {
                let on = links.iter().position(|l| (l.from..l.to).contains(&at));
                at += 1;
                let style = match on.map(|ix| ix + first) {
                    Some(ix) if chosen == Some(ix) => Style::new().bg(GOLD).fg(PAGE),
                    Some(_) => ink(BLUE).add_modifier(Modifier::UNDERLINED),
                    None => Style::new(),
                };
                let wide = c.width().unwrap_or(0) as u16;
                if let Some(ix) = on.map(|ix| ix + first) {
                    match places.last_mut().filter(|p| p.2 == ix) {
                        Some(place) => place.1 += wide,
                        None => places.push((x, wide, ix)),
                    }
                }
                x += wide;
                match spans.last_mut().filter(|s| s.style == style) {
                    Some(span) => span.content.to_mut().push(c),
                    None => spans.push(Span::styled(c.to_string(), style)),
                }
            }
            rows.push(Row {
                line: Line::from(spans),
                links: places,
                choice: None,
                selected: false,
                acts: Vec::new(),
            });
        }
        at += 1;
    }
    (rows, links)
}

fn marked(item: &Value, width: usize) -> Vec<Line<'static>> {
    let marks = reactions(item);
    if marks.is_empty() {
        return Vec::new();
    }
    let rows = wrap(&marks, width).into_iter();
    let rows = rows.map(|text| Line::styled(text, ink(MUTED)));
    match item["k"].as_str() {
        Some("user") => rows.map(|line| line.alignment(Alignment::Right)).collect(),
        _ => rows.collect(),
    }
}

fn reactions(item: &Value) -> String {
    let marks = Marks::of(item).reactions.into_iter();
    marks.map(|one| one.emoji).collect::<Vec<_>>().join(" ")
}

fn said(item: &Value, width: usize) -> Vec<Line<'static>> {
    let text = item["t"].as_str().unwrap_or_default();
    let most = (width * 4 / 5).max(10);
    match item["k"].as_str().unwrap_or_default() {
        "user" => {
            let rows = wrap(text, most.saturating_sub(2));
            let wide = rows.iter().map(|r| r.width()).max().unwrap_or(0);
            rows.into_iter()
                .map(|r| {
                    let fill = " ".repeat(wide - r.width());
                    Line::styled(format!(" {r}{fill} "), Style::new().bg(CHOSEN).fg(INK))
                        .alignment(Alignment::Right)
                })
                .collect()
        }
        "tool" => {
            let (mark, color) = match item["s"].as_str() {
                Some("done") => ("✓", GREEN),
                Some("denied") => ("×", MUTED),
                Some("running") => ("…", MUTED),
                _ => ("!", RED),
            };
            vec![Line::from(vec![
                Span::styled(mark, ink(color)),
                Span::styled(
                    format!(" {}", cut(text.lines().next().unwrap_or(""), width - 2)),
                    ink(MUTED),
                ),
            ])]
        }
        "error" => wrap(text, width)
            .into_iter()
            .map(|r| Line::styled(r, ink(RED)))
            .collect(),
        "notice" => vec![Line::styled(cut(text, width), ink(MUTED))],
        kind => {
            let kind = match kind {
                "files" => say!("添付"),
                "refs" => say!("参照"),
                "agent" | "agents" | "talk" => say!("エージェント"),
                "thread" => say!("スレッド"),
                "choices" => {
                    let all = item["c"].as_array().into_iter().flatten();
                    let all: Vec<_> = all.filter_map(Value::as_str).collect();
                    return vec![Line::styled(cut(&all.join(" / "), width), ink(MUTED))];
                }
                _ => return vec![Line::styled(cut(text, width), ink(MUTED))],
            };
            vec![Line::styled(
                format!(
                    "{kind}  {}",
                    cut(text, width.saturating_sub(kind.width() + 2))
                ),
                ink(MUTED),
            )]
        }
    }
}

fn seated(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    chat: &Chat,
    (editor, chooser): (&Editor, Option<&Chooser>),
    on: bool,
    called: &mut Places<usize>,
) -> Vec<(Rect, usize)> {
    let known = Known::read(&app.store);
    let mut spots = Vec::new();
    let [above, input] = Split::vertical([
        Constraint::Fill(1),
        Constraint::Length(input_rows(area, editor)),
    ])
    .areas(area);
    match chooser {
        Some(chooser) => {
            let status = chooser.status(&known, app.around());
            let mut title = chooser.title(&known);
            if status.busy {
                title = format!("{title}　{}", say!("読み込み中"));
            }
            put(frame, row(above, 0), Line::styled(title, ink(MUTED)));
            let mut head = 1;
            if let Some(fault) = &status.fault {
                let fault = cut(fault, above.width as usize);
                put(frame, row(above, head), Line::styled(fault, ink(RED)));
                head += 1;
            }
            if status.reloads && !status.busy {
                let hint = format!("Ctrl+R　{}", say!("モデル一覧を更新"));
                put(frame, row(above, head), Line::styled(hint, ink(MUTED)));
                head += 1;
            }
            let list = Rect {
                y: above.y + head,
                height: above.height.saturating_sub(head),
                ..above
            };
            let rows = chooser.rows(&known, app.around());
            let chosen = chooser.on(&rows);
            let skip = (chosen.unwrap_or(chooser.at()) + 1).saturating_sub(list.height as usize);
            let shown = rows.into_iter().enumerate().skip(skip);
            for (y, (ix, one)) in shown.take(list.height as usize).enumerate() {
                let area = row(list, y as u16);
                spots.push((area, ix));
                if chosen == Some(ix) {
                    frame.render_widget(Block::new().style(Style::new().bg(CHOSEN)), area);
                }
                let mark = if one.now { "✓" } else { " " };
                let note = cut(&one.note, area.width as usize / 2);
                let room = (area.width as usize).saturating_sub(note.width() + 5);
                let name = cut(&one.name, room);
                let gap = " ".repeat(room.saturating_sub(name.width()) + 1);
                let line = vec![
                    Span::styled(format!(" {mark} "), ink(GREEN)),
                    Span::raw(name),
                    Span::styled(format!("{gap}{note}"), ink(MUTED)),
                ];
                put(frame, area, Line::from(line));
            }
            field(frame, input, chooser.query(), say!("検索"), on);
        }
        None => {
            let offered = calls::offered(&app.skills, editor);
            let at = calls::chosen(&offered, editor);
            let skip = (at + 1).saturating_sub(above.height.into());
            for (y, (ix, one)) in (0..above.height).zip(offered.iter().enumerate().skip(skip)) {
                let area = row(above, y);
                called.push((area, ix));
                if ix == at {
                    frame.render_widget(Block::new().style(Style::new().bg(CHOSEN)), area);
                }
                let name = cut(&format!("/{}", one.name), usize::from(area.width) * 3 / 5);
                let room = usize::from(area.width).saturating_sub(name.width() + 3);
                let line = vec![
                    Span::raw(format!(" {name}  ")),
                    Span::styled(cut(&one.about, room), ink(MUTED)),
                ];
                put(frame, area, Line::from(line));
            }
            field(frame, input, editor, say!("メッセージ"), on);
        }
    }
    let spent = chooser
        .is_none()
        .then(|| app.meters.label(chat.id()))
        .flatten();
    let spent = spent.map(|text| format!(" {} ", cut(text, input.width as usize / 2)));
    let spent_width = spent.as_deref().map_or(0, wide);
    if let Some(spent) = spent {
        let border = Rect {
            x: input.x + 2,
            width: spent_width,
            ..row(input, input.height.saturating_sub(1))
        };
        put(frame, border, Line::styled(spent, ink(MUTED)));
    }
    let room = (input.width as usize).saturating_sub(6 + usize::from(spent_width));
    let seat = Seat::of_chat(&app.store, &chat.bot, &chat.saved);
    let label = format!(" {} ", cut(&known.label(&seat, room), room));
    let width = wide(&label);
    let border = Rect {
        x: input.right().saturating_sub(width + 2),
        width,
        ..row(input, input.height.saturating_sub(1))
    };
    put(
        frame,
        border.intersection(input),
        Line::styled(label, ink(MUTED)),
    );
    spots
}

fn input_rows(area: Rect, editor: &Editor) -> u16 {
    let rows = editor.rows(area.width.saturating_sub(4) as usize).0.len() as u16;
    rows.clamp(1, 6) + 2
}

type Places<T> = Vec<(Rect, T)>;

fn talk(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    chat: &Chat,
    (editor, chooser): (&Editor, Option<&Chooser>),
    (back, chosen, picked): (usize, Option<usize>, &Picked),
    on: bool,
) -> (
    Places<String>,
    Places<Pressed>,
    Places<usize>,
    Places<usize>,
) {
    let above = match chooser {
        Some(_) => 13.min(area.height.saturating_sub(4)),
        None => {
            let rows = calls::offered(&app.skills, editor).len().min(calls::ROWS);
            (rows as u16).min(area.height.saturating_sub(4).max(1))
        }
    };
    let [body, bottom] = Split::vertical([
        Constraint::Fill(1),
        Constraint::Length(input_rows(area, editor) + above),
    ])
    .areas(area);
    let bot = app.bots.iter().find(|b| b.id == chat.bot);
    let mut body = body;
    if let Some(bot) = bot.filter(|_| app.grain.is_some() && body.height >= 12) {
        if chat.items().is_empty() {
            let face = Rect::new(
                body.x + body.width.saturating_sub(12) / 2,
                body.y + 1,
                12,
                6,
            );
            portrait(app, frame, face.intersection(body), bot, CARD);
        } else {
            let face = Rect::new(body.x, body.y, 6, 3);
            portrait(app, frame, face.intersection(body), bot, CARD);
            body.y += 4;
            body.height -= 4;
        }
    }
    let width = body.width as usize;
    let mut lines: Vec<Row> = Vec::new();
    let mut links = Vec::new();
    let mut before = "";
    let open = chat.choices();
    let writes_at = chat.queued.first().map(|&(row, _)| row);
    let writes_at = writes_at.filter(|_| !chat.writing.is_empty());
    for (at, item) in chat.items().iter().enumerate() {
        let kind = item["k"].as_str().unwrap_or_default();
        if writes_at == Some(at) {
            lines.push(Line::default().into());
            lines.extend(linked(&chat.writing, width, usize::MAX / 2, None).0);
        }
        if !lines.is_empty() && !(before == "tool" && kind == "tool") {
            lines.push(Line::default().into());
        }
        if kind == "assistant" {
            let text = item["t"].as_str().unwrap_or_default();
            let (rows, found) = linked(text, width, links.len(), chosen);
            lines.extend(rows);
            links.extend(found);
        } else if let Some((_, options)) = open.as_ref().filter(|(of, _)| *of == at) {
            for (ix, one) in options.iter().enumerate() {
                let selected = chat.picked_at(picked) == Some(ix);
                let style = match selected {
                    true => Style::new().bg(CHOSEN).fg(INK),
                    false => ink(BLUE),
                };
                for text in wrap(one, width.saturating_sub(2)) {
                    let mut row = Row::from(Line::styled(format!(" {text} "), style));
                    row.choice = Some((*one).to_owned());
                    row.selected = selected;
                    lines.push(row);
                }
            }
        } else {
            lines.extend(said(item, width).into_iter().map(Row::from));
        }
        lines.extend(marked(item, width).into_iter().map(Row::from));
        let editing = editor.editing.as_ref();
        let editing = editing.filter(|(id, _)| id == chat.id());
        if editing.is_some_and(|&(_, of)| chat.row_of(chat.seated(of, editor.said)) == at) {
            let line = Line::styled(say!("編集"), ink(GOLD));
            lines.push(line.alignment(Alignment::Right).into());
        }
        if let Some(&(_, waiting)) = chat.queued.iter().find(|(row, _)| *row == at) {
            lines.push(queued(width, waiting));
        }
        before = kind;
    }
    if !chat.writing.is_empty() && writes_at.is_none_or(|at| at >= chat.items().len()) {
        lines.push(Line::default().into());
        lines.extend(linked(&chat.writing, width, usize::MAX / 2, None).0);
    }
    match &chat.state {
        State::Failed(_) if chat.failure().is_some() => {}
        State::Idle => {}
        State::Thinking => {
            let past = view::chat_elapsed_label(malakt_core::now_ms() - chat.since);
            lines.push(Line::default().into());
            lines.push(
                Line::from(vec![
                    mark(app, Some(chat)),
                    Span::styled(
                        format!(
                            " {} {}",
                            malakt_ai::doing::titled(
                                chat.title.as_deref(),
                                malakt_ai::doing::of_items(chat.items(), !chat.writing.is_empty())
                            ),
                            past.unwrap_or_default()
                        ),
                        ink(BLUE),
                    ),
                ])
                .into(),
            );
        }
        State::Asking(question) => {
            lines.push(Line::default().into());
            let rows = wrap(question, width.saturating_sub(2));
            lines.extend(
                rows.into_iter()
                    .map(|r| Line::styled(r, ink(ORANGE)).into()),
            );
            lines.push(
                Line::from(vec![
                    Span::styled(" y ", Style::new().bg(GOLD).fg(PAGE)),
                    Span::raw(format!(" {}   ", say!("許可"))),
                    Span::styled(" n ", Style::new().bg(RAISED).fg(INK)),
                    Span::raw(format!(" {}", say!("拒否"))),
                ])
                .into(),
            );
            lines.push(
                Line::from(vec![
                    Span::styled(" a ", Style::new().bg(RAISED).fg(INK)),
                    Span::raw(format!(" {}", say!("このチャットでは常に許可"))),
                ])
                .into(),
            );
        }
        State::Failed(error) => {
            lines.push(Line::default().into());
            let rows = wrap(error, width);
            lines.extend(rows.into_iter().map(|r| Line::styled(r, ink(RED)).into()));
        }
    }
    let room = body.height.saturating_sub(1) as usize;
    let has = |row: &Row| row.selected || row.links.iter().any(|l| Some(l.2) == chosen);
    let back = match lines.iter().position(has) {
        Some(at) => (lines.len() - at).saturating_sub(room.max(1)),
        None => back,
    };
    let end = lines.len().saturating_sub(back).max(room.min(lines.len()));
    let mut spots = Vec::new();
    let mut shown = Vec::new();
    let mut choices = Vec::new();
    for (y, line) in (0u16..).zip(lines.drain(end.saturating_sub(room)..end)) {
        if let Some(choice) = line.choice {
            let spot = Rect::new(body.x, body.y + y, body.width, 1);
            choices.push((spot.intersection(body), Pressed::Say(choice)));
        }
        for (x, width, pressed) in line.acts {
            let spot = Rect::new(body.x + x, body.y + y, width, 1);
            choices.push((spot.intersection(body), pressed));
        }
        for (x, width, ix) in line.links {
            if let Some(link) = links.get(ix) {
                let spot = Rect::new(body.x + x, body.y + y, width, 1);
                spots.push((spot.intersection(body), link.url.clone()));
            }
        }
        shown.push(line.line);
    }
    frame.render_widget(Paragraph::new(shown), body);
    let typing = on && !matches!(chat.state, State::Asking(_));
    let mut called = Vec::new();
    let rows = seated(
        app,
        frame,
        bottom,
        chat,
        (editor, chooser),
        typing,
        &mut called,
    );
    (spots, choices, rows, called)
}

fn settings(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    at: usize,
    (editor, editing): (Option<&Editor>, Option<&str>),
    on: bool,
) -> Vec<(Rect, usize)> {
    let of_bot = app
        .ai_bot(editing)
        .map_or("AI".into(), |bot| say!("{name} の AI", name = bot.name));
    let mut lines: Vec<Result<usize, &str>> = Vec::new();
    for (ix, setting) in app.listed.iter().enumerate() {
        if let Some(heading) = &setting.heading {
            if ix > 0 {
                lines.push(Err(""));
            }
            match setting.key.as_str() {
                "ai.provider" => lines.push(Err(of_bot.as_str())),
                _ => lines.extend(heading.lines().map(Err)),
            }
        }
        lines.push(Ok(ix));
    }
    let chosen = lines.iter().position(|line| *line == Ok(at)).unwrap_or(0);
    let skip = (chosen + 1).saturating_sub(usize::from(area.height));
    let widest = app.listed.iter().map(|s| s.name.width()).max().unwrap_or(0);
    let names = (widest as u16 + 3).min(area.width / 5 * 3);
    let mut rows = Vec::new();
    let shown = lines.iter().skip(skip).take(usize::from(area.height));
    for (y, line) in shown.enumerate() {
        let area = row(area, y as u16);
        let ix = match line {
            Ok(ix) => *ix,
            Err(heading) => {
                put(frame, area, Line::styled(heading.to_string(), ink(MUTED)));
                continue;
            }
        };
        let setting = &app.listed[ix];
        let key = setting.key.as_str();
        rows.push((area, ix));
        if ix == at {
            frame.render_widget(Block::new().style(Style::new().bg(CHOSEN)), area);
        }
        let [left, right] =
            Split::horizontal([Constraint::Length(names), Constraint::Fill(1)]).areas(area);
        put(frame, left, Line::raw(format!(" {}", setting.name)));
        match editor.filter(|_| ix == at) {
            Some(editor) => {
                let secret = key == crate::shared::KEY;
                let (mut lines, (x, y)) = editor.rows(usize::MAX);
                if secret {
                    lines = lines
                        .iter()
                        .map(|l| "•".repeat(l.chars().count()))
                        .collect();
                }
                let before: usize = lines.iter().take(y).map(|l| l.width() + 1).sum();
                let skipped = (before + x).saturating_sub(usize::from(right.width) - 1);
                let line = Line::styled(lines.join(" "), ink(GOLD));
                frame.render_widget(Paragraph::new(line).scroll((0, skipped as u16)), right);
                if on {
                    let x = (before + x - skipped) as u16;
                    frame.set_cursor_position(Position::new(right.x + x, right.y));
                }
            }
            None => {
                let asking = key == crate::head::SETTING && app.choosing_head;
                let color = if asking { GOLD } else { MUTED };
                put(
                    frame,
                    right,
                    Line::styled(app.setting(key, editing).replace('\n', " "), ink(color)),
                );
            }
        }
    }
    rows
}

fn rgb(hex: &str) -> Option<u32> {
    u32::from_str_radix(hex.strip_prefix('#')?, 16).ok()
}

fn managed(frame: &mut Frame, area: Rect, page: &Manage, on: bool) -> Vec<(Rect, usize)> {
    put(
        frame,
        row(area, 0),
        Line::styled(page.of.title().to_owned(), ink(MUTED)),
    );
    let below = Rect {
        y: area.y + 1,
        height: area.height.saturating_sub(1),
        ..area
    };
    let skip = (page.at + 1).saturating_sub(usize::from(below.height));
    let widest = page.lines.iter().map(|l| l.name.width()).max().unwrap_or(0);
    let names = (widest as u16 + 3).min(below.width / 5 * 3);
    let mut rows = Vec::new();
    let shown = page.lines.iter().enumerate().skip(skip);
    for (y, (ix, line)) in shown.take(usize::from(below.height)).enumerate() {
        let area = row(below, y as u16);
        rows.push((area, ix));
        if ix == page.at {
            frame.render_widget(Block::new().style(Style::new().bg(CHOSEN)), area);
        }
        let [left, right] =
            Split::horizontal([Constraint::Length(names), Constraint::Fill(1)]).areas(area);
        put(frame, left, Line::raw(format!(" {}", line.name)));
        match page.editor.as_ref().filter(|_| ix == page.at) {
            Some(editor) => {
                let (typed, (x, y)) = editor.rows(usize::MAX);
                let last = typed.get(y).cloned().unwrap_or_default();
                let skipped = x.saturating_sub(usize::from(right.width).saturating_sub(1));
                let line = Line::styled(last, ink(GOLD));
                frame.render_widget(Paragraph::new(line).scroll((0, skipped as u16)), right);
                if on {
                    let x = (x - skipped) as u16;
                    frame.set_cursor_position(Position::new(right.x + x, right.y));
                }
            }
            None => {
                let value = line.value.replace('\n', " ⏎ ");
                let mut spans = Vec::new();
                if let Some(rgb) = line.swatch.as_deref().and_then(rgb) {
                    let color = Color::from_u32(rgb);
                    spans.push(Span::styled("■ ", Style::new().fg(color)));
                }
                spans.push(Span::styled(value, ink(MUTED)));
                put(frame, right, Line::from(spans));
            }
        }
    }
    rows
}

fn terminal(frame: &mut Frame, area: Rect, terminal: &malakt_term::Terminal, on: bool) {
    let size = (area.width as usize, area.height as usize);
    if terminal.size() != size {
        terminal.resize(size.0, size.1, (8, 16));
    }
    let shot = terminal.snapshot();
    let buffer = frame.buffer_mut();
    for (ix, cell) in shot.cells.iter().enumerate() {
        let (x, y) = ((ix % shot.cols) as u16, (ix / shot.cols) as u16);
        if x >= area.width || y >= area.height || cell.style & style::SPACER != 0 {
            continue;
        }
        let mut look = Style::new()
            .fg(Color::from_u32(cell.fg))
            .bg(Color::from_u32(cell.bg));
        for (bit, modifier) in [
            (style::BOLD, Modifier::BOLD),
            (style::ITALIC, Modifier::ITALIC),
            (style::UNDERLINE, Modifier::UNDERLINED),
        ] {
            if cell.style & bit != 0 {
                look = look.add_modifier(modifier);
            }
        }
        let mut text = cell.c.to_string();
        if let Ok(at) = shot.combining.binary_search_by_key(&ix, |(at, _)| *at) {
            text.push_str(&shot.combining[at].1);
        }
        buffer[(area.x + x, area.y + y)]
            .set_symbol(&text)
            .set_style(look);
    }
    if let Some((x, y, _)) = shot.cursor.filter(|_| on) {
        frame.set_cursor_position(Position::new(area.x + x as u16, area.y + y as u16));
    }
}

fn foot_keys(app: &App) -> Vec<(&'static str, &'static str)> {
    if app.prefix {
        vec![
            ("?", say!("一覧"; "keys")),
            ("v", say!("右に分割")),
            ("-", say!("下に分割")),
            ("hjkl", say!("移動")),
            ("i", say!("チャット")),
            ("Space", say!("中身を変える"; "keys")),
            ("x", say!("閉じる")),
            ("q", say!("画面を閉じる"; "keys")),
            ("t", say!("タブ")),
            ("z", say!("拡大"; "pane")),
            ("r", say!("リサイズ")),
        ]
    } else if app.resizing {
        vec![
            ("hjkl", say!("リサイズ")),
            ("Enter", say!("終了"; "terminal")),
        ]
    } else {
        match app.panes.get(&app.focus()) {
            Some(Pane::Tasks(list)) if matches!(list.typing, Typing::Filter(_)) => vec![
                ("↑↓", say!("選ぶ")),
                ("Enter", say!("変更")),
                ("Esc", say!("閉じる")),
            ],
            Some(Pane::Tasks(list)) if matches!(list.typing, Typing::Choose(_)) => vec![
                ("↑↓", say!("選ぶ")),
                ("Enter", say!("決定")),
                ("Esc", say!("閉じる")),
            ],
            Some(Pane::Tasks(list)) if list.typing != Typing::None => {
                let enter = match list.typing {
                    Typing::Search => say!("検索"),
                    Typing::Comment => say!("送信"),
                    Typing::Title(_)
                    | Typing::Due(_)
                    | Typing::Start(_)
                    | Typing::Description(_)
                    | Typing::Estimate(_)
                    | Typing::Instruction(_)
                    | Typing::Edit(_) => say!("保存"),
                    Typing::Reply { .. } => say!("送信"),
                    _ => say!("追加"),
                };
                vec![
                    ("Enter", enter),
                    ("Alt+Enter", say!("改行")),
                    ("Esc", say!("キャンセル")),
                ]
            }
            Some(Pane::Tasks(list)) if list.chosen_comment().is_some() => vec![
                ("J/K", say!("コメント")),
                ("E", say!("編集")),
                ("R", say!("返信")),
                ("V", say!("解決済みにする")),
                ("P", say!("ピン留め")),
                ("Delete", say!("削除")),
                ("Esc", say!("閉じる")),
            ],
            Some(Pane::Tasks(list)) if list.open.is_some() => vec![
                ("c", say!("コメント")),
                ("J/K", say!("選ぶ")),
                ("Space", say!("完了")),
                ("s", say!("進行中")),
                ("x", say!("中止")),
                ("e", say!("タイトル")),
                ("p", say!("優先度")),
                ("d", say!("期限")),
                ("w", say!("担当")),
                ("l", say!("ラベル")),
                ("n", say!("説明")),
                ("b", say!("開始日")),
                ("t", say!("サブタスクを追加")),
                ("m", say!("移動")),
                ("Del", say!("削除")),
                ("u", say!("元に戻す")),
                ("Esc", say!("閉じる")),
            ],
            Some(Pane::Tasks(list)) if list.chosen_row().is_none() || list.on_folder() => {
                let mut keys = vec![
                    ("a", say!("追加")),
                    ("/", say!("検索")),
                    ("Tab", say!("タブを切り替え")),
                ];
                if list.on_folder() {
                    keys.insert(1, ("Enter", say!("開閉")));
                }
                keys
            }
            Some(Pane::Tasks(_)) => vec![
                ("a", say!("追加")),
                ("Space", say!("完了")),
                ("s", say!("進行中")),
                ("Enter", say!("詳細")),
                ("/", say!("検索")),
                ("o", say!("アプリで開く")),
                ("Tab", say!("タブを切り替え")),
                ("e", say!("タイトル")),
                ("p", say!("優先度")),
                ("d", say!("期限")),
                ("w", say!("担当")),
                ("l", say!("ラベル")),
                ("n", say!("説明")),
                ("b", say!("開始日")),
                ("t", say!("サブタスクを追加")),
                ("m", say!("移動")),
                ("Del", say!("削除")),
                ("u", say!("元に戻す")),
                ("x", say!("中止")),
                ("r", say!("並び順")),
                ("R", say!("逆順")),
                ("f", say!("絞り込み")),
            ],
            Some(Pane::Bot { react: Some(_), .. }) => vec![
                ("↑↓", say!("選ぶ")),
                ("Enter", say!("決定")),
                ("Esc", say!("戻る")),
            ],
            Some(Pane::Bot {
                history: Some(_), ..
            }) => vec![
                ("↑↓", say!("選ぶ")),
                ("Enter", say!("開く")),
                ("Esc", say!("戻る")),
            ],
            Some(Pane::Bot {
                chooser: Some(_), ..
            }) => vec![
                ("↑↓", say!("選ぶ")),
                ("Enter", say!("決定")),
                ("Esc", say!("戻る")),
            ],
            Some(Pane::Bot { editor, .. })
                if editor.editing.is_some() && calls::offered(&app.skills, editor).is_empty() =>
            {
                vec![("Enter", say!("保存")), ("Esc", say!("キャンセル"))]
            }
            Some(Pane::Bot { editor, .. }) if !calls::offered(&app.skills, editor).is_empty() => {
                vec![
                    ("↑↓", say!("選ぶ")),
                    ("Enter", say!("決定")),
                    ("Esc", say!("閉じる")),
                ]
            }
            Some(Pane::Bot { link: Some(_), .. }) => vec![
                ("Enter", say!("リンクを開く")),
                ("Tab", say!("前のリンク")),
                ("Esc", say!("キャンセル")),
            ],
            Some(Pane::Bot { chat, .. }) => match app.chats.get(chat) {
                Some(chat) if matches!(chat.state, State::Asking(_)) => vec![],
                chat => {
                    let mut keys = vec![
                        ("Enter", say!("送信")),
                        ("Alt+Enter", say!("改行")),
                        ("Ctrl+N", say!("新しいチャット")),
                        ("Ctrl+O", say!("会話の一覧")),
                        ("Ctrl+R", say!("リアクションを付ける")),
                        ("PageUp / PageDown", say!("スクロール")),
                    ];
                    if chat.is_some_and(|chat| chat.state == State::Thinking) {
                        keys.insert(0, ("Esc", say!("停止")));
                    }
                    if chat.is_some_and(|chat| !chat.queued.is_empty()) {
                        keys.insert(0, ("Ctrl+X", say!("キャンセル"; "queue")));
                        keys.insert(0, ("Ctrl+S", say!("止めて送信")));
                    }
                    if chat.is_some_and(|chat| chat.choices().is_some()) {
                        keys.insert(0, ("↑↓", say!("選ぶ")));
                    }
                    if chat.is_some_and(|chat| chat.links() > 0) {
                        keys.push(("Tab", say!("リンク")));
                    }
                    keys
                }
            },
            Some(Pane::Settings { .. }) if app.choosing_head => vec![("Esc", say!("キャンセル"))],
            Some(Pane::Settings {
                page: Some(page), ..
            }) if page.editor.is_some() => {
                vec![("Enter", say!("保存")), ("Esc", say!("キャンセル"))]
            }
            Some(Pane::Settings { page: Some(_), .. }) => {
                vec![("Enter", say!("変更")), ("Esc", say!("戻る"))]
            }
            Some(Pane::Settings {
                editor: Some(_), ..
            }) => vec![("Enter", say!("保存")), ("Esc", say!("キャンセル"))],
            Some(Pane::Settings { .. }) => vec![("Enter", say!("変更"))],
            Some(Pane::Pages(_)) => vec![("Enter", say!("アプリで開く"))],
            Some(Pane::Home(_)) => vec![("Enter", say!("開く")), ("m", say!("自分の担当だけ"))],
            Some(Pane::Notices(listed))
                if listed.opened.as_deref()
                    == notices::chosen(&app.notices, listed.held.as_deref())
                        .map(|at| app.notices[at].id.as_str())
                    && listed.opened.is_some() =>
            {
                vec![("Enter", say!("閉じる")), ("c", say!("コピー"))]
            }
            Some(Pane::Notices(_)) => vec![("Enter", say!("開く"))],
            Some(Pane::Pick { .. }) => vec![("↑↓", say!("選ぶ")), ("Enter", say!("開く"))],
            _ => vec![],
        }
    }
}

fn foot(app: &mut App, frame: &mut Frame, area: Rect) {
    let area = area.inner(Margin::new(1, 0));
    if app.quit_asked.is_some() {
        let ask = say!("もう一度 Ctrl+C で閉じる");
        put(frame, area, Line::styled(ask, ink(GOLD)));
        return;
    }
    if let Some(notice) = &app.notice {
        put(frame, area, Line::styled(notice.clone(), ink(RED)));
        return;
    }
    if let Some(naming) = &app.naming {
        let label = format!("{}  ", naming.label());
        let room = area.width.saturating_sub(wide(&label));
        let (rows, (x, y)) = naming.editor.rows(room.max(1) as usize);
        let text = rows.into_iter().nth(y).unwrap_or_default();
        frame.set_cursor_position(Position::new(area.x + wide(&label) + x as u16, area.y));
        let line = Line::from(vec![Span::styled(label, ink(GOLD)), Span::raw(text)]);
        put(frame, area, line);
        return;
    }
    let keys = foot_keys(app);
    let look = if app.prefix {
        Style::new().bg(GOLD).fg(PAGE)
    } else {
        Style::new().bg(RAISED).fg(MUTED)
    };
    let mut spans = vec![Span::styled(format!(" {} ", app.head.label()), look)];
    let width = (spans[0].width() as u16).min(area.width);
    app.spots.push((Rect { width, ..area }, Spot::Head));
    let mut room = area.width.saturating_sub(width);
    for (key, name) in keys {
        let taken = wide(key) + wide(name) + 3;
        if taken > room {
            break;
        }
        room -= taken;
        spans.push(Span::styled(format!("  {key} "), ink(INK)));
        spans.push(Span::styled((*name).to_owned(), ink(MUTED)));
    }
    put(frame, area, Line::from(spans));
}

fn help(app: &App, frame: &mut Frame, whole: Rect) {
    let mut keys = app.keys.help();
    keys.retain(|(key, _)| {
        let action = app.keys.action(key, false);
        !matches!(
            action,
            Some(Action::Presets | Action::PopOut | Action::Help)
        )
    });
    for (_, about) in &mut keys {
        let told = malakt_words::tell(about);
        *about = told.split(['（', '(']).next().unwrap_or(told).trim_end();
    }
    keys.push(("i".into(), say!("チャット")));
    keys.push(("Space".into(), say!("中身を変える")));
    keys.push(("s".into(), say!("左のメニュー")));
    keys.push((",".into(), say!("名前を変更")));
    keys.push(("Ctrl+L".into(), say!("ロック")));
    keys.push(("q / Ctrl+Q".into(), say!("画面を閉じる")));
    keys.push(("Ctrl+C × 2".into(), say!("画面を閉じる")));
    let room = whole.height.saturating_sub(2) as usize;
    let columns = if keys.len() > room && whole.width >= 100 {
        2
    } else {
        1
    };
    let tall = keys.len().div_ceil(columns);
    let (w, h) = (
        (50 * columns as u16).min(whole.width),
        (tall as u16 + 2).min(whole.height),
    );
    let area = Rect::new((whole.width - w) / 2, (whole.height - h) / 2, w, h);
    let lines: Vec<Line> = (0..tall)
        .map(|y| {
            let mut spans = Vec::new();
            for (key, about) in keys.iter().skip(y).step_by(tall) {
                let used: usize = spans.iter().map(Span::width).sum();
                let start = if used == 0 { 0 } else { 48 };
                spans.push(Span::raw(" ".repeat(start - used.min(start))));
                spans.push(Span::styled(format!("  {key:<14}"), ink(GOLD)));
                spans.push(Span::raw(*about));
            }
            Line::from(spans)
        })
        .collect();
    frame.render_widget(Clear, area);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(ink(GOLD))
        .style(Style::new().bg(CARD).fg(INK))
        .title(format!(" {} ", say!("キー"; "help")));
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_message_can_be_pressed_where_its_buttons_are_written() {
        let row = queued(60, 7);
        let text: String = row.line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text.width(), 60);
        let pressed: Vec<_> = row
            .acts
            .iter()
            .map(|(x, wide, act)| {
                let before: String = text
                    .chars()
                    .scan(0, |at, c| {
                        let start = *at;
                        *at += c.width().unwrap_or(0);
                        Some((start, c))
                    })
                    .filter(|(at, _)| (usize::from(*x)..usize::from(x + wide)).contains(at))
                    .map(|(_, c)| c)
                    .collect();
                (before, act)
            })
            .collect();
        assert_eq!(
            pressed,
            [
                (
                    " 止めて送信 ".to_owned(),
                    &Pressed::Waiting(7, WaitingAct::Now)
                ),
                (
                    " キャンセル ".to_owned(),
                    &Pressed::Waiting(7, WaitingAct::Cancel)
                ),
            ]
        );
    }

    #[test]
    fn many_reactions_are_wrapped_to_the_pane() {
        let item = serde_json::json!({"k": "user", "t": "k3", "r": [
            {"e": "👍"}, {"e": "🎉"}, {"e": "👀"}, {"e": "🚀"},
        ]});
        let rows = marked(&item, 6);
        assert!(rows.len() > 1);
        assert!(rows.iter().all(|row| row.width() <= 6));
    }

    #[test]
    fn reactions_of_both_sides_are_written_together() {
        let item = serde_json::json!({"k": "assistant", "t": "k3", "r": [
            {"e": "👍"}, {"e": "🎉", "bot": true},
        ]});
        assert_eq!(reactions(&item), "👍 🎉");
        assert_eq!(reactions(&serde_json::json!({"k": "user", "t": "k3"})), "");
    }

    #[test]
    fn help_lists_only_the_keys_that_work_here() {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = std::sync::mpsc::channel();
        let mut app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        app.help = true;
        let text = shown(&mut app);
        assert!(text.contains("右に分割") && text.contains("画面を閉じる"));
        assert!(!text.contains("プリセット") && !text.contains("別ウィンドウ"));
    }

    #[test]
    fn help_on_a_low_screen_shows_every_key_in_two_columns() {
        let (_dir, mut app) = open_app();
        app.help = true;
        for height in [24, 40] {
            let text = shown_at(&mut app, 100, height);
            assert!(text.contains("右に分割") && text.contains("画面を閉じる"));
        }
    }

    #[test]
    fn a_narrow_foot_leaves_out_the_keys_that_do_not_fit() {
        let (_dir, mut app) = open_app();
        app.prefix = true;
        let text = shown_in(&mut app, 40);
        assert!(text.contains("?一覧") && text.contains("v右に分割"));
        assert!(!text.contains("下に"));
    }

    #[test]
    fn the_foot_of_an_empty_list_has_only_the_keys_that_work() {
        let (_dir, mut app) = open_app();
        let text = shown(&mut app);
        assert!(text.contains("a追加") && text.contains("/検索"));
        assert!(!text.contains("Space完了") && !text.contains("Enter詳細"));
    }

    #[test]
    fn a_question_of_the_bot_is_answered_with_the_keys_beside_it() {
        let (_dir, mut app) = open_app();
        let mut chat = Chat::new("c4", &app.bots[0].id);
        chat.state = State::Asking("h3vz8n".into());
        app.chats.insert("c4".into(), chat);
        app.panes.insert(
            0,
            Pane::Bot {
                chat: "c4".into(),
                editor: Editor::default(),
                back: 0,
                link: None,
                picked: None,
                chooser: None,
                history: None,
                react: None,
            },
        );
        let text = shown(&mut app);
        assert!(text.contains("y許可") && !text.contains("Enter送信"));
    }

    #[test]
    fn the_ai_settings_are_under_the_name_of_their_bot() {
        let (_dir, mut app) = open_app();
        app.bots[0].name = "v8rk3t".into();
        app.sidebar = false;
        app.panes.insert(
            0,
            Pane::Settings {
                at: 0,
                bot: None,
                editor: None,
                page: None,
            },
        );
        let text = shown(&mut app);
        let at = |word: &str| text.find(word).unwrap();
        assert!(at("ターミナル版") < at("v8rk3tのAI"));
        assert!(at("v8rk3tのAI") < at("モデル") && at("モデル") < at("アプリと共通"));
        assert_eq!(text.matches("v8rk3t").count(), 1);
    }

    #[test]
    fn the_keys_are_told_in_english() {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = std::sync::mpsc::channel();
        let mut app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        app.prefix = true;
        let text = malakt_words::within(malakt_words::Lang::En, || shown_in(&mut app, 200));
        assert!(text.contains("?Keys") && text.contains("SpaceChange"));
        assert!(text.contains("qDetach"));
    }

    fn shown(app: &mut App) -> String {
        shown_in(app, 100)
    }

    fn shown_in(app: &mut App, width: u16) -> String {
        shown_at(app, width, 40)
    }

    fn shown_at(app: &mut App, width: u16, height: u16) -> String {
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut screen = ratatui::Terminal::new(backend).unwrap();
        screen.draw(|frame| all(app, frame)).unwrap();
        let cells = screen.backend().buffer().content();
        let text: String = cells.iter().map(|c| c.symbol()).collect();
        text.replace(' ', "")
    }

    #[test]
    fn nothing_is_drawn_where_the_ime_shows_its_letters_while_a_field_is_typed_in() {
        for (on, hinted) in [(true, false), (false, true)] {
            let backend = ratatui::backend::TestBackend::new(30, 3);
            let mut screen = ratatui::Terminal::new(backend).unwrap();
            screen
                .draw(|frame| field(frame, frame.area(), &Editor::default(), "k3v8x1", on))
                .unwrap();
            let cells = screen.backend().buffer().content();
            let text: String = cells.iter().map(|c| c.symbol()).collect();
            assert_eq!(text.contains("k3v8x1"), hinted);
        }
    }

    #[test]
    fn a_bot_pane_says_its_name_and_state_once() {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = std::sync::mpsc::channel();
        let mut app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        app.bots[0].name = "v8rk3t".into();
        let mut chat = Chat::new("c4", &app.bots[0].id);
        chat.push("items", serde_json::json!({"k": "user", "t": "k3"}));
        chat.state = State::Thinking;
        app.chats.insert("c4".into(), chat);
        app.panes.insert(
            0,
            Pane::Bot {
                chat: "c4".into(),
                editor: Editor::default(),
                back: 0,
                link: None,
                picked: None,
                chooser: None,
                history: None,
                react: None,
            },
        );
        app.sidebar = false;
        let text = shown(&mut app);
        assert_eq!(text.matches("v8rk3t").count(), 1);
        assert_eq!(text.matches("考え中").count(), 1);
    }

    #[test]
    fn a_narrow_list_shows_the_chosen_folder_and_not_the_open_task() {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = std::sync::mpsc::channel();
        let app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        let mut store = malakt_core::Store::open_in_memory().unwrap();
        let task = store.add_task_in(None, "q7xk2m").unwrap();
        let mut list = TaskList::of(crate::app::Place::All);
        list.rows = vec![
            Entry::Folder {
                id: "k7".into(),
                name: "t4hz9w".into(),
                depth: 0,
                count: 1,
                open: false,
            },
            Entry::Task {
                task: task.clone().into(),
                depth: 0,
            },
        ];
        list.open = Some((task, Vec::new()));
        for (width, at, folder) in [(79, 0, true), (79, 1, false), (80, 0, true), (80, 1, true)] {
            list.choose(at);
            let backend = ratatui::backend::TestBackend::new(width, 20);
            let mut screen = ratatui::Terminal::new(backend).unwrap();
            screen
                .draw(|frame| drop(tasks(&app, frame, frame.area(), &list, true)))
                .unwrap();
            let cells = screen.backend().buffer().content();
            let text: String = cells.iter().map(|cell| cell.symbol()).collect();
            assert_eq!(text.contains("t4hz9w"), folder, "{width} {at}");
        }
    }

    #[test]
    fn a_list_shows_the_counts_of_the_tabs_and_the_columns_of_the_app() {
        let (_dir, mut app) = open_app();
        app.sidebar = false;
        let me = app.me().unwrap();
        let mut draft = malakt_core::TaskDraft::titled("q7xk2m");
        draft.due = Some("2020-01-02".into());
        draft.assignee_ids = vec![me];
        app.store.create_task(None, &draft).unwrap();
        app.people[0].name = "v8rk3t".into();
        let mut list = TaskList::of(crate::app::Place::All);
        list.rows = vec![Entry::Task {
            task: app.store.listed_tasks(malakt_core::Scope::All).unwrap()[0].clone(),
            depth: 0,
        }];
        list.counts.open = 7;
        for hidden in [false, true] {
            app.columns = match hidden {
                true => Vec::new(),
                false => vec![Column::Assignee, Column::Due],
            };
            let backend = ratatui::backend::TestBackend::new(90, 6);
            let mut screen = ratatui::Terminal::new(backend).unwrap();
            screen
                .draw(|frame| drop(tasks(&app, frame, frame.area(), &list, true)))
                .unwrap();
            let cells = screen.backend().buffer().content();
            let text: String = cells.iter().map(|cell| cell.symbol()).collect();
            let text = text.replace(' ', "");
            assert!(text.contains("未完了7"));
            assert_eq!(text.contains("v8rk3t"), !hidden);
            assert_eq!(text.contains("2020"), !hidden);
        }
    }

    #[test]
    fn a_list_shows_the_estimate_and_the_last_comment_when_the_app_does() {
        let (_dir, mut app) = open_app();
        app.sidebar = false;
        let mut draft = malakt_core::TaskDraft::titled("q7xk2m");
        draft.estimate = malakt_core::estimate::parse("3h");
        let task = app.store.create_task(None, &draft).unwrap();
        app.store.add_comment(&task.id, None, "v8rk3t").unwrap();
        let mut list = TaskList::of(crate::app::Place::All);
        list.rows = vec![Entry::Task {
            task: app.store.listed_tasks(malakt_core::Scope::All).unwrap()[0].clone(),
            depth: 0,
        }];
        for shown in [false, true] {
            app.columns = match shown {
                true => vec![Column::Estimate, Column::LastComment],
                false => Vec::new(),
            };
            let backend = ratatui::backend::TestBackend::new(90, 6);
            let mut screen = ratatui::Terminal::new(backend).unwrap();
            screen
                .draw(|frame| drop(tasks(&app, frame, frame.area(), &list, true)))
                .unwrap();
            let cells = screen.backend().buffer().content();
            let text: String = cells.iter().map(|cell| cell.symbol()).collect();
            assert_eq!(text.contains("v8rk3t"), shown);
            assert_eq!(text.contains('⏳'), shown);
        }
    }

    #[test]
    fn the_detail_shows_the_fields_the_app_shows_beside_the_title() {
        let (_dir, app) = open_app();
        let mut draft = malakt_core::TaskDraft::titled("q7xk2m");
        draft.priority = 1;
        draft.categories = vec!["k3v8".into()];
        draft.urls = vec!["https://q7xk2mvp.example".into()];
        let mut store = malakt_core::Store::open_in_memory().unwrap();
        let task = store.create_task(None, &draft).unwrap();
        let related = Related {
            parent: Some("h3nd8w".into()),
            repeat: None,
            instruction: None,
            subtasks: vec![(Status::Completed, "t4hz9w".into())],
            attached: vec!["m2kx9p".into()],
        };
        let backend = ratatui::backend::TestBackend::new(60, 30);
        let mut screen = ratatui::Terminal::new(backend).unwrap();
        screen
            .draw(|frame| detail(&app, frame, frame.area(), &task, &[], &related, None))
            .unwrap();
        let cells = screen.backend().buffer().content();
        let text: String = cells.iter().map(|cell| cell.symbol()).collect();
        let text = text.replace(' ', "");
        for part in [
            "優先度高",
            "ラベルk3v8",
            "q7xk2mvp.example",
            "親タスクh3nd8w",
            "添付m2kx9p",
            "サブタスク",
            "✓t4hz9w",
        ] {
            assert!(text.contains(part), "{part}");
        }
    }

    #[test]
    fn the_main_bot_is_marked_where_its_name_is_shown() {
        let (_dir, mut app) = open_app();
        app.bots[0].name = "v8rk3t".into();
        app.grain = None;
        assert!(shown(&mut app).contains("v8rk3t★"));
        app.main_bot = None;
        assert!(!shown(&mut app).contains('★'));
    }

    #[test]
    fn the_columns_of_a_task_row_are_shown_whole_or_not_at_all() {
        let (_dir, mut app) = open_app();
        app.columns = vec![
            Column::Priority,
            Column::Assignee,
            Column::Due,
            Column::Updated,
        ];
        let mut store = malakt_core::Store::open_in_memory().unwrap();
        let person = store.create_person("q7xk2mvp", false).unwrap();
        let draft = malakt_core::TaskDraft {
            priority: 1,
            due: Some("2001-02-03".into()),
            assignee_ids: vec![person.id.clone()],
            ..malakt_core::TaskDraft::titled("t4hz9w")
        };
        let task = store.create_task(None, &draft).unwrap();
        app.people = vec![person];
        let mut list = TaskList::of(crate::app::Place::All);
        list.rows = vec![Entry::Task {
            task: task.clone().into(),
            depth: 0,
        }];
        for language in malakt_words::every() {
            malakt_words::showing(language, || {
                let squeezed = |text: &str| text.replace(' ', "");
                let ago = view::format_relative(task.updated_at, task.updated_at);
                let due = view::due_look(&task, &view::now(), app.due_format).0;
                for (width, whole) in [(66, true), (40, false)] {
                    let backend = ratatui::backend::TestBackend::new(width, 6);
                    let mut screen = ratatui::Terminal::new(backend).unwrap();
                    screen
                        .draw(|frame| drop(tasks(&app, frame, frame.area(), &list, false)))
                        .unwrap();
                    let cells = screen.backend().buffer().content();
                    let text: String = cells.iter().map(|cell| cell.symbol()).collect();
                    let text = squeezed(&text);
                    assert!(text.contains(&squeezed(&due)), "{text}");
                    assert_eq!(text.contains(&squeezed(&ago)), whole, "{text}");
                    assert_eq!(text.contains("q7xk2mvp"), whole, "{text}");
                }
            });
        }
    }

    #[test]
    fn a_column_that_does_not_fit_leaves_its_room_to_the_next() {
        assert_eq!(fitting([4, 0, 7, 3], 10), [true, false, false, true]);
        assert_eq!(fitting([4, 6], 10), [true, true]);
        assert_eq!(fitting([4, 7], 10), [true, false]);
    }

    #[test]
    fn the_foot_of_a_settings_page_saves_only_while_a_text_is_typed() {
        let (_dir, mut app) = open_app();
        for (typing, keys) in [
            (false, [("Enter", "変更"), ("Esc", "戻る")]),
            (true, [("Enter", "保存"), ("Esc", "キャンセル")]),
        ] {
            let mut page = Manage::new(crate::manage::Page::Skills);
            page.editor = typing.then(|| Editor::with("k3v8"));
            app.panes.insert(
                0,
                Pane::Settings {
                    at: 0,
                    bot: None,
                    editor: None,
                    page: Some(Box::new(page)),
                },
            );
            assert_eq!(foot_keys(&app), keys);
        }
    }

    #[test]
    fn the_key_of_links_is_told_only_for_a_chat_with_a_link() {
        let (_dir, mut app) = open_app();
        app.panes.insert(
            0,
            Pane::Bot {
                chat: "c4".into(),
                editor: Editor::default(),
                back: 0,
                link: None,
                picked: None,
                chooser: None,
                history: None,
                react: None,
            },
        );
        for (said, linked) in [
            ("k3v8x1", false),
            ("[k3v8x1](https://q7xk2mvp.example)", true),
        ] {
            let mut chat = Chat::new("c4", &app.bots[0].id);
            chat.push("items", serde_json::json!({"k": "assistant", "t": said}));
            app.chats.insert("c4".into(), chat);
            assert_eq!(foot_keys(&app).contains(&("Tab", "リンク")), linked);
        }
    }

    #[test]
    fn the_field_of_a_choice_is_named_by_what_is_chosen() {
        let (_dir, app) = open_app();
        for (of, hint) in [(Of::Place, "タスクを移動"), (Of::Delete, "タスクを削除")] {
            let mut list = TaskList::of(crate::app::Place::All);
            list.typing = Typing::Choose(Picking {
                task: "w4n9zt".into(),
                of,
                options: Vec::new(),
                at: 0,
                about: Vec::new(),
                asked: String::new(),
            });
            let backend = ratatui::backend::TestBackend::new(90, 6);
            let mut screen = ratatui::Terminal::new(backend).unwrap();
            screen
                .draw(|frame| drop(tasks(&app, frame, frame.area(), &list, false)))
                .unwrap();
            let cells = screen.backend().buffer().content();
            let text: String = cells.iter().map(|cell| cell.symbol()).collect();
            assert!(text.replace(' ', "").contains(hint), "{hint}");
        }
    }

    #[test]
    fn long_wide_titles_are_cut_inside_the_width() {
        assert_eq!(cut("吾輩は猫である", 9), "吾輩は猫…");
    }

    fn open_app() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = std::sync::mpsc::channel();
        let app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        (dir, app)
    }

    #[test]
    fn a_low_filter_panel_scrolls_to_the_chosen_field() {
        let (_dir, app) = open_app();
        let list = TaskList::of(crate::app::Place::All);
        let backend = ratatui::backend::TestBackend::new(40, 4);
        let mut screen = ratatui::Terminal::new(backend).unwrap();
        let at = Field::ALL.len() - 1;
        screen
            .draw(|frame| filters_of(&app, frame, frame.area(), &list, at))
            .unwrap();
        let cells = screen.backend().buffer().content();
        let text: String = cells.iter().map(|c| c.symbol()).collect();
        assert!(text.replace(' ', "").contains("絞り込みを解除"));
    }

    #[test]
    fn a_long_text_typed_in_a_settings_page_stays_in_sight() {
        let mut page = Manage::new(crate::manage::Page::Skills);
        page.lines = vec![crate::manage::Line {
            name: "q7".to_owned(),
            value: String::new(),
            press: crate::manage::Press::Nothing,
            swatch: None,
        }];
        let text = format!("{}k3v8", "m".repeat(60));
        page.editor = Some(crate::editor::Editor::with(&text));
        let backend = ratatui::backend::TestBackend::new(30, 3);
        let mut screen = ratatui::Terminal::new(backend).unwrap();
        screen
            .draw(|frame| {
                managed(frame, frame.area(), &page, true);
            })
            .unwrap();
        let cells = screen.backend().buffer().content();
        let text: String = cells.iter().map(|c| c.symbol()).collect();
        assert!(text.contains("k3v8"));
    }

    #[test]
    fn the_thinking_mark_turns_with_the_time() {
        let (_dir, mut app) = open_app();
        let mut chat = Chat::new("c4", &app.bots[0].id);
        chat.state = State::Thinking;
        app.tick = 13;
        assert_eq!(mark(&app, Some(&chat)).content, "⠸");
    }

    #[test]
    fn a_link_on_the_second_line_is_found_where_it_is_written() {
        let (rows, _) = linked("k3\nhttps://q7xk2mvp.example", 80, 0, None);
        assert_eq!(rows[1].links, [(0, 24, 0)]);
    }

    #[test]
    fn attached_files_are_named_as_such() {
        let lines = said(&serde_json::json!({"k": "files", "t": "q7"}), 40);
        assert_eq!(lines[0].spans[0].content, "添付  q7");
    }

    fn dock(app: &mut App) {
        app.chats
            .insert("c4".into(), Chat::new("c4", &app.bots[0].id));
        app.panes.insert(
            DOCK,
            Pane::Bot {
                chat: "c4".into(),
                editor: Editor::default(),
                back: 0,
                link: None,
                picked: None,
                chooser: None,
                history: None,
                react: None,
            },
        );
    }

    #[test]
    fn the_chat_takes_the_right_of_a_wide_pane_and_the_bottom_of_a_narrow_one() {
        let (_dir, mut app) = open_app();
        dock(&mut app);
        for (area, rest, chat) in [
            ((126, 40), (82, 40), (44, 40)),
            ((125, 40), (125, 24), (125, 16)),
            ((60, 24), (60, 14), (60, 10)),
            ((60, 23), (60, 20), (60, 3)),
            ((60, 12), (60, 9), (60, 3)),
        ] {
            let (left, dock) = beside_chat(&app, Rect::new(0, 0, area.0, area.1));
            let dock = dock.unwrap();
            assert_eq!((left.width, left.height), rest);
            assert_eq!((dock.width, dock.height), chat);
        }
        assert_eq!(beside_chat(&app, Rect::new(0, 0, 60, 11)).1, None);
    }

    #[test]
    fn a_small_screen_shows_only_the_input_until_the_chat_is_used() {
        let (_dir, mut app) = open_app();
        app.bots[0].name = "v8rk3t".into();
        dock(&mut app);
        app.sidebar = false;
        let text = shown_at(&mut app, 80, 24);
        assert!(text.contains("v8rk3t") && text.contains("メッセージ"));
        assert_eq!(app.inner[&DOCK].height, 3);
        app.docked = true;
        assert!(shown_at(&mut app, 80, 24).contains("Enter送信"));
        assert_eq!(app.inner[&DOCK].height, 9);
        app.docked = false;
        app.chats.get_mut("c4").unwrap().state = State::Asking("h3vz8n".into());
        assert!(shown_at(&mut app, 80, 24).contains("h3vz8n"));
    }

    #[test]
    fn a_screen_too_low_for_the_chat_returns_to_the_pane() {
        let (_dir, mut app) = open_app();
        dock(&mut app);
        app.docked = true;
        let text = shown_at(&mut app, 80, 12);
        assert!(!app.docked && text.contains("a追加"));
    }

    #[test]
    fn the_foot_of_the_tasks_gives_each_key_one_meaning() {
        use crossterm::event::KeyCode;
        let (_dir, mut app) = open_app();
        let once = |app: &App| {
            let mut keys: Vec<&str> = foot_keys(app).iter().map(|(key, _)| *key).collect();
            let all = keys.len();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), all);
        };
        let press = |app: &mut App, code| {
            app.key(crossterm::event::KeyEvent::new(
                code,
                crossterm::event::KeyModifiers::NONE,
            ));
        };
        once(&app);
        press(&mut app, KeyCode::Char('a'));
        for c in "q7xk2mvp".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Esc);
        once(&app);
        press(&mut app, KeyCode::Enter);
        once(&app);
        press(&mut app, KeyCode::Char('c'));
        press(&mut app, KeyCode::Char('q'));
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('J'));
        once(&app);
    }

    #[test]
    fn a_long_title_of_a_notice_leaves_room_for_its_time() {
        let (_dir, mut app) = open_app();
        app.store.add_fault_notice(&"q7xk2mvp".repeat(20)).unwrap();
        app.go(crate::app::Go::Notices);
        let lines = notice_lines(&app, &NoticeList::default(), 40, malakt_core::now_ms());
        let line = lines.iter().find(|line| line.at.is_some()).unwrap();
        assert_eq!(line.left.width() + 1 + line.right.width(), 40);
    }

    #[test]
    fn only_the_chosen_field_of_the_filter_panel_is_highlighted() {
        let (_dir, app) = open_app();
        let list = TaskList::of(crate::app::Place::All);
        let backend = ratatui::backend::TestBackend::new(40, 20);
        let mut screen = ratatui::Terminal::new(backend).unwrap();
        screen
            .draw(|frame| filters_of(&app, frame, frame.area(), &list, 1))
            .unwrap();
        let cells = screen.backend().buffer();
        assert_eq!(
            [1, 2, 3].map(|y| cells[(2, y)].bg == CHOSEN),
            [false, true, false]
        );
    }

    #[test]
    fn the_spent_amount_is_written_into_the_lower_edge_of_the_input() {
        let (_dir, mut app) = open_app();
        dock(&mut app);
        app.docked = true;
        app.meters.keep("c4", Some("q7xk2mvp".into()));
        let backend = ratatui::backend::TestBackend::new(100, 40);
        let mut screen = ratatui::Terminal::new(backend).unwrap();
        screen.draw(|frame| all(&mut app, frame)).unwrap();
        let cells = screen.backend().buffer();
        let row = |y: u16| -> Vec<&str> { (0..100).map(|x| cells[(x, y)].symbol()).collect() };
        let line = (0..40)
            .map(|y| row(y).concat())
            .find(|line| line.contains(" q7xk2mvp "))
            .unwrap();
        let (before, after) = line.split_once(" q7xk2mvp ").unwrap();
        let corner = before.rfind(['╰', '└']).unwrap();
        assert!(!before[corner..].contains(['╯', '┘']));
        assert!(after.contains(['╯', '┘']));
    }

    #[test]
    fn the_spent_amount_stays_at_the_left_end_of_an_input_beside_the_sidebar() {
        let (_dir, mut app) = open_app();
        dock(&mut app);
        app.docked = true;
        app.meters.keep("c4", Some("q7xk2mvp".into()));
        for width in [100, 160] {
            let backend = ratatui::backend::TestBackend::new(width, 40);
            let mut screen = ratatui::Terminal::new(backend).unwrap();
            screen.draw(|frame| all(&mut app, frame)).unwrap();
            let cells = screen.backend().buffer();
            let line = (0..40)
                .map(|y| {
                    let row: Vec<&str> = (0..width).map(|x| cells[(x, y)].symbol()).collect();
                    row.concat()
                })
                .find(|line| line.contains(" q7xk2mvp "))
                .unwrap();
            let (before, _) = line.split_once(" q7xk2mvp ").unwrap();
            assert!(before.ends_with("╰─"), "{line}");
        }
    }
}
