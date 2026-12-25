use malakt_core::bots::AiBot;
use malakt_core::panes::{Action, PaneId};
use malakt_core::view::{self, DueFormat, DueTone, Priority};
use malakt_core::{Status, Task};
use malakt_term::{style, BACKGROUND};
use ratatui::layout::{Alignment, Constraint, Layout as Split, Margin, Offset, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use ratatui::Frame;
use serde_json::Value;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{
    App, Entry, Go, Pane, Place, Spot, TaskList, Typing, Unlock, OWN_SETTINGS, SETTINGS,
};
use crate::bot::{Chat, State};
use crate::dots;
use crate::editor::Editor;
use crate::link::{self, Link};
use crate::seat::Seat;
use crate::wire::Refusal;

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
            Unlock::Asking => Line::styled("パスキーを確認中", ink(INK)),
            Unlock::Closed(Some(Refusal::NoPasskey)) => Line::styled(
                "この端末にはパスキーがありません。アプリで解除してください",
                ink(RED),
            ),
            Unlock::Closed(Some(Refusal::Other(why))) => Line::styled(why.clone(), ink(RED)),
            _ => Line::styled("何かキーを押すとパスキーで解除", ink(INK)),
        };
        let lines = vec![
            Line::styled("ロック中", ink(GOLD)),
            state,
            Line::styled("Ctrl+Q で閉じる", ink(MUTED)),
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
        let area = Rect::new(
            x,
            y,
            at(r.x + r.w, body.x, body.width) - x,
            at(r.y + r.h, body.y, body.height) - y,
        );
        pane(app, frame, id, area);
    }
    foot(app, frame, bottom);
    if app.help {
        help(app, frame, whole);
    }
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
        Some(State::Thinking) => "考え中",
        Some(State::Asking(_)) => "返事待ち",
        Some(State::Failed(_)) => "失敗",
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
    let focused = app.panes.get(&app.layout.focus());
    let shown = |go: &Go| match (focused, go) {
        (Some(Pane::Tasks(list)), Go::Tasks(place)) => list.place == *place,
        (Some(Pane::Bot { chat, .. }), Go::Bot(bot)) => {
            app.chats.get(chat).is_some_and(|c| c.bot == *bot)
        }
        (Some(Pane::Shell(a)), Go::Shell(b)) => a == b,
        (Some(Pane::Settings { .. }), Go::Settings) => true,
        _ => false,
    };
    let mut rows: Vec<(Line<'static>, String, Option<Go>)> = Vec::new();
    let others = app.workspaces.len() + app.shells.len() + 13;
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
    rows.push((
        "すべてのタスク".into(),
        String::new(),
        Some(Go::Tasks(Place::All)),
    ));
    rows.push((
        "未所属".into(),
        String::new(),
        Some(Go::Tasks(Place::Unfiled)),
    ));
    head(&mut rows, "ワークスペース");
    let mut tree = Vec::new();
    branch(app, None, 0, &mut tree);
    for (depth, id, name) in tree {
        let name = cut(&name, width.saturating_sub(depth * 2 + 4));
        let count = app.counts.get(&id).copied().unwrap_or(0);
        rows.push((
            format!("{}{name}", "  ".repeat(depth)).into(),
            if count > 0 {
                count.to_string()
            } else {
                String::new()
            },
            Some(Go::Tasks(Place::Workspace(id))),
        ));
    }
    head(&mut rows, "bot");
    for bot in &app.bots {
        let chat = latest(app, &bot.id);
        rows.push((
            Line::from(vec![
                mark(app, chat),
                Span::raw(format!(" {}", cut(&bot.name, width.saturating_sub(12)))),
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
    head(&mut rows, "ターミナル");
    for (id, tab) in &app.shells {
        let seen = app
            .panes
            .values()
            .any(|p| matches!(p, Pane::Shell(held) if held == id));
        rows.push((
            format!("{} {id}", tab.name).into(),
            if seen { String::new() } else { "裏".into() },
            Some(Go::Shell(*id)),
        ));
    }
    rows.push((
        Line::styled("+ 新規", ink(MUTED)),
        String::new(),
        Some(Go::NewShell),
    ));
    let last = inner.height.saturating_sub(1);
    let mut faces = Vec::new();
    let mut under = None;
    let spots: Vec<_> = rows
        .into_iter()
        .take(last.saturating_sub(1) as usize)
        .enumerate()
        .map(|(y, row)| (y as u16, row))
        .chain([(last, ("設定".into(), String::new(), Some(Go::Settings)))])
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
                    put(frame, beside, Line::raw(bot.name.clone()));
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
            branch(app, Some(&w.id), depth + 1, out);
        }
    }
}

fn name_of(app: &App, id: PaneId) -> String {
    match app.panes.get(&id) {
        Some(Pane::Tasks(list)) => match &list.place {
            Place::All => "すべてのタスク".into(),
            Place::Unfiled => "未所属".into(),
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
            .map_or("bot".into(), |b| b.name.clone()),
        Some(Pane::Shell(id)) => app
            .shells
            .get(id)
            .map_or("ターミナル".into(), |t| format!("{} {id}", t.name)),
        Some(Pane::Settings { .. }) => "設定".into(),
        _ => "中身を選ぶ".into(),
    }
}

fn pane(app: &mut App, frame: &mut Frame, id: PaneId, area: Rect) {
    let on = app.layout.focus() == id;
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
            title.push(mark(app, app.chats.get(chat)));
            title.push(Span::raw(" "));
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
        Some(Pane::Pick { query, at }) => rows = pick(app, frame, padded, query, *at, on),
        Some(Pane::Tasks(list)) => rows = tasks(app, frame, padded, list, on),
        Some(Pane::Bot {
            chat,
            editor,
            back,
            link,
        }) => {
            if let Some(chat) = app.chats.get(chat) {
                let links = talk(app, frame, padded, chat, editor, (*back, *link), on);
                spots.extend(links.into_iter().map(|(r, url)| (r, Spot::Link(url))));
            }
        }
        Some(Pane::Shell(shell)) => {
            if let Some(tab) = app.shells.get(shell) {
                terminal(frame, inner, &tab.terminal, on);
            }
        }
        Some(Pane::Settings { at, bot, editor }) => {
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
    if editor.is_empty() {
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

fn pick(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    query: &Editor,
    at: usize,
    on: bool,
) -> Vec<(Rect, usize)> {
    let mut rows = Vec::new();
    let [top, list] = Split::vertical([Constraint::Length(3), Constraint::Fill(1)]).areas(area);
    field(frame, top, query, "検索", on);
    let choices = app.choices(&query.text());
    let skip = (at + 1).saturating_sub(list.height as usize);
    let shown = choices.into_iter().enumerate().skip(skip);
    for (y, (ix, (kind, name, _))) in shown.take(list.height as usize).enumerate() {
        let area = row(list, y as u16);
        rows.push((area, ix));
        if ix == at {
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

fn status_mark(status: Status) -> Span<'static> {
    match status {
        Status::NeedsAction => Span::styled("○", ink(MUTED)),
        Status::InProcess => Span::styled("◐", ink(BLUE)),
        Status::Completed => Span::styled("✓", ink(GREEN)),
        Status::Cancelled => Span::styled("×", ink(MUTED)),
    }
}

fn due(task: &Task) -> Span<'static> {
    if task.due.is_none() {
        return Span::raw("");
    }
    let (text, tone) = view::due_look(task, &view::now(), DueFormat::default());
    let color = match tone {
        DueTone::Normal => INK,
        DueTone::Muted => MUTED,
        DueTone::Near => BLUE,
        DueTone::Late => RED,
    };
    Span::styled(text, ink(color))
}

fn tasks(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    list: &TaskList,
    on: bool,
) -> Vec<(Rect, usize)> {
    let mut rows = Vec::new();
    let bar = u16::from(list.typing != Typing::None) * 3;
    let [head, mut body, bottom] = Split::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(bar),
    ])
    .areas(area);
    let tab = |tab: view::Tab| {
        let style = ink(if list.query.tab == tab { INK } else { LINE });
        Span::styled(tab.label(), style)
    };
    let mut line = vec![
        tab(view::Tab::Open),
        Span::raw("  "),
        tab(view::Tab::Closed),
        Span::raw("  "),
        tab(view::Tab::Others),
    ];
    if !list.query.q.is_empty() {
        line.push(Span::styled(format!("  検索: {}", list.query.q), ink(GOLD)));
    }
    put(frame, head, Line::from(line));
    if list.typing != Typing::None {
        let hint = match list.typing {
            Typing::Search => "キーワード",
            Typing::Comment => "コメント",
            _ => "タスクを追加",
        };
        field(frame, bottom, &list.editor, hint, on);
    }
    let wide = area.width >= 80;
    if let Some((task, comments)) = list.open.as_ref().filter(|_| wide || !list.on_folder()) {
        let share = if wide { 55 } else { 100 };
        let [rest, right] =
            Split::horizontal([Constraint::Fill(1), Constraint::Percentage(share)]).areas(body);
        detail(app, frame, right, task, comments);
        body = rest;
        if body.width == 0 {
            return rows;
        }
    }
    if list.rows.is_empty() {
        put(frame, row(body, 1), Line::styled(list.empty, ink(MUTED)));
    }
    let roomy = body.width >= 60;
    let dues = list.rows.iter().map(|row| match row {
        Entry::Task { task, .. } => due(task).width(),
        Entry::Folder { .. } => 0,
    });
    let due_width = dues.max().unwrap_or(0);
    let skip = (list.at + 2).saturating_sub(body.height as usize);
    for (y, (ix, entry)) in list.rows.iter().enumerate().skip(skip).enumerate() {
        let area = row(body, y as u16 + 1);
        if area.height == 0 {
            break;
        }
        rows.push((area, ix));
        if ix == list.at {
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
        let due = due(task);
        let pad = Span::raw(" ".repeat(if roomy { due_width - due.width() } else { 0 }));
        let mut right = vec![pad, due, Span::raw(" ")];
        if roomy {
            let (word, color) = match Priority::of(task.priority) {
                Priority::High => ("高", RED),
                Priority::Mid => ("中", ORANGE),
                Priority::Low => ("低", MUTED),
                Priority::None => ("  ", MUTED),
            };
            right.insert(0, Span::styled(format!("{word}  "), ink(color)));
        }
        let right = Line::from(right);
        let side = (right.width() as u16).min(area.width / 2);
        let [left, _, end] = Split::horizontal([
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(side),
        ])
        .areas(area);
        let title = cut(
            &task.title,
            (left.width as usize).saturating_sub(3 + depth * 2),
        );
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
            ]),
        );
        put(frame, end, right);
    }
    rows
}

fn detail(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    task: &Task,
    comments: &[malakt_core::Comment],
) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(ink(MUTED))
        .style(Style::new().bg(CARD));
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    let width = inner.width as usize;
    let mut lines: Vec<Line> = wrap(&task.title, width)
        .into_iter()
        .map(|t| Line::styled(t, ink(INK).add_modifier(Modifier::BOLD)))
        .collect();
    let people: Vec<&str> = task
        .assignee_ids
        .iter()
        .filter_map(|id| app.people.iter().find(|p| p.id == *id))
        .map(|p| p.name.as_str())
        .collect();
    lines.push(Line::from(vec![
        status_mark(task.status),
        Span::raw(format!(" {}  ", task.status.label())),
        due(task),
        Span::styled(format!("  {}", people.join("・")), ink(MUTED)),
    ]));
    if !task.description.is_empty() {
        lines.push(Line::default());
        lines.extend(wrap(&task.description, width).into_iter().map(Line::raw));
    }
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
        lines.push(Line::from(vec![
            Span::styled(who, ink(GOLD)),
            Span::styled(format!("  {when}"), ink(MUTED)),
        ]));
        lines.extend(wrap(&comment.body, width).into_iter().map(Line::raw));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

struct Row {
    line: Line<'static>,
    links: Vec<(u16, u16, usize)>,
}

impl From<Line<'static>> for Row {
    fn from(line: Line<'static>) -> Self {
        Self {
            line,
            links: Vec::new(),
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
            });
        }
        at += 1;
    }
    (rows, links)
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
                "files" => "添付",
                "refs" => "参照",
                "agent" | "agents" | "talk" => "エージェント",
                "thread" => "スレッド",
                "choices" => "選択肢",
                _ => return vec![Line::styled(cut(text, width), ink(MUTED))],
            };
            vec![Line::styled(
                format!("[{kind}] {}", cut(text, width)),
                ink(MUTED),
            )]
        }
    }
}

fn model_of(app: &App, chat: &Chat) -> String {
    let seat = Seat::of_chat(&app.store, &chat.bot, &chat.saved);
    malakt_ai::provider::display_name(&seat.model)
}

fn talk(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    chat: &Chat,
    editor: &Editor,
    (back, chosen): (usize, Option<usize>),
    on: bool,
) -> Vec<(Rect, String)> {
    let rows = editor.rows(area.width.saturating_sub(4) as usize).0.len() as u16;
    let [body, bottom] = Split::vertical([
        Constraint::Fill(1),
        Constraint::Length(rows.clamp(1, 6) + 2),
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
            let beside = Rect {
                x: body.x + 8,
                width: body.width.saturating_sub(8),
                ..body
            };
            put(
                frame,
                row(beside, 1),
                Line::styled(model_of(app, chat), ink(MUTED)),
            );
            body.y += 4;
            body.height -= 4;
        }
    }
    let width = body.width as usize;
    let mut lines: Vec<Row> = Vec::new();
    let mut links = Vec::new();
    let mut before = "";
    for (at, item) in chat.items().iter().enumerate() {
        let kind = item["k"].as_str().unwrap_or_default();
        if !lines.is_empty() && !(before == "tool" && kind == "tool") {
            lines.push(Line::default().into());
        }
        if kind == "assistant" {
            let text = item["t"].as_str().unwrap_or_default();
            let (rows, found) = linked(text, width, links.len(), chosen);
            lines.extend(rows);
            links.extend(found);
        } else {
            lines.extend(said(item, width).into_iter().map(Row::from));
        }
        if chat.queued.contains(&at) {
            let line = Line::styled("送信待ち", ink(MUTED));
            lines.push(line.alignment(Alignment::Right).into());
        }
        before = kind;
    }
    if !chat.writing.is_empty() {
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
                    Span::styled(format!(" 考え中 {}", past.unwrap_or_default()), ink(BLUE)),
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
                    Span::raw(" 許可   "),
                    Span::styled(" n ", Style::new().bg(RAISED).fg(INK)),
                    Span::raw(" 拒否"),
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
    let has = |row: &Row| row.links.iter().any(|l| Some(l.2) == chosen);
    let back = match lines.iter().position(has) {
        Some(at) => (lines.len() - at).saturating_sub(room.max(1)),
        None => back,
    };
    let end = lines.len().saturating_sub(back).max(room.min(lines.len()));
    let mut spots = Vec::new();
    let mut shown = Vec::new();
    for (y, line) in (0u16..).zip(lines.drain(end.saturating_sub(room)..end)) {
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
    let hint = "メッセージ";
    field(frame, bottom, editor, hint, typing);
    spots
}

fn settings(
    app: &App,
    frame: &mut Frame,
    area: Rect,
    at: usize,
    (editor, editing): (Option<&Editor>, Option<&str>),
    on: bool,
) -> Vec<(Rect, usize)> {
    put(
        frame,
        row(area, 0),
        Line::styled("ターミナル版", ink(MUTED)),
    );
    let common = OWN_SETTINGS as u16 + 2;
    put(frame, row(area, common), Line::styled("共通", ink(MUTED)));
    let mut rows = Vec::new();
    for (ix, (key, name)) in SETTINGS.iter().enumerate() {
        let y = ix as u16 + if ix < OWN_SETTINGS { 1 } else { 3 };
        let area = row(area, y);
        rows.push((area, ix));
        if ix == at {
            frame.render_widget(Block::new().style(Style::new().bg(CHOSEN)), area);
        }
        let [left, right] =
            Split::horizontal([Constraint::Length(22), Constraint::Fill(1)]).areas(area);
        put(frame, left, Line::raw(format!(" {name}")));
        match editor.filter(|_| ix == at) {
            Some(editor) => {
                let (rows, (x, _)) = editor.rows(usize::MAX);
                put(frame, right, Line::styled(rows.concat(), ink(GOLD)));
                if on {
                    frame.set_cursor_position(Position::new(right.x + x as u16, right.y));
                }
            }
            None => {
                let asking = *key == crate::head::SETTING && app.choosing_head;
                let color = if asking { GOLD } else { MUTED };
                let shown = match (*key, app.ai_bot(editing)) {
                    ("ai.provider" | "ai.model", Some(bot)) => {
                        format!("{} · {}", app.setting(key, editing), bot.name)
                    }
                    _ => app.setting(key, editing),
                };
                put(frame, right, Line::styled(shown, ink(color)));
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

fn foot(app: &mut App, frame: &mut Frame, area: Rect) {
    let area = area.inner(Margin::new(1, 0));
    if let Some(notice) = &app.notice {
        put(frame, area, Line::styled(notice.clone(), ink(RED)));
        return;
    }
    let keys: &[(&str, &str)] = if app.prefix {
        &[
            ("v", "右に分割"),
            ("-", "下に分割"),
            ("hjkl", "移動"),
            ("Space", "中身を変える"),
            ("t", "タブ"),
            ("z", "拡大"),
            ("x", "閉じる"),
            ("r", "リサイズ"),
            ("q", "画面を閉じる"),
            ("?", "一覧"),
        ]
    } else if app.resizing {
        &[("hjkl", "リサイズ"), ("Enter", "終了")]
    } else {
        match app.panes.get(&app.layout.focus()) {
            Some(Pane::Tasks(list)) if list.typing != Typing::None => {
                &[("Enter", "決定"), ("Alt+Enter", "改行"), ("Esc", "やめる")]
            }
            Some(Pane::Tasks(list)) if list.open.is_some() => &[
                ("c", "コメント"),
                ("Space", "完了"),
                ("s", "進行中"),
                ("Esc", "閉じる"),
            ],
            Some(Pane::Tasks(_)) => &[
                ("a", "追加"),
                ("Space", "完了"),
                ("s", "進行中"),
                ("Enter", "詳細"),
                ("/", "検索"),
                ("o", "アプリで開く"),
                ("Tab", "未完了・完了・担当外"),
            ],
            Some(Pane::Bot { link: Some(_), .. }) => &[
                ("Enter", "リンクを開く"),
                ("Tab", "前のリンク"),
                ("Esc", "やめる"),
            ],
            Some(Pane::Bot { .. }) => &[
                ("Enter", "送信"),
                ("Alt+Enter", "改行"),
                ("Ctrl+N", "新しいチャット"),
                ("PageUp", "さかのぼる"),
                ("Tab", "リンク"),
            ],
            Some(Pane::Settings { .. }) => &[("Enter", "変更")],
            Some(Pane::Pick { .. }) => &[("↑↓", "選ぶ"), ("Enter", "開く")],
            _ => &[],
        }
    };
    let look = if app.prefix {
        Style::new().bg(GOLD).fg(PAGE)
    } else {
        Style::new().bg(RAISED).fg(MUTED)
    };
    let mut spans = vec![Span::styled(format!(" {} ", app.head.label()), look)];
    let width = (spans[0].width() as u16).min(area.width);
    app.spots.push((Rect { width, ..area }, Spot::Head));
    for (key, name) in keys {
        spans.push(Span::styled(format!("  {key} "), ink(INK)));
        spans.push(Span::styled((*name).to_owned(), ink(MUTED)));
    }
    put(frame, area, Line::from(spans));
}

fn help(app: &App, frame: &mut Frame, whole: Rect) {
    let mut keys = app.keys.help();
    keys.retain(|(key, _)| {
        let action = app.keys.action(key, false);
        !matches!(action, Some(Action::Presets | Action::PopOut))
    });
    for (_, about) in &mut keys {
        *about = about.split('（').next().unwrap_or(about);
    }
    keys.push(("Space".into(), "中身を変える"));
    keys.push(("s".into(), "左のメニュー"));
    keys.push(("Ctrl+L".into(), "ロック"));
    keys.push(("q / Ctrl+Q".into(), "画面を閉じる"));
    let (w, h) = (
        64.min(whole.width),
        (keys.len() as u16 + 2).min(whole.height),
    );
    let area = Rect::new((whole.width - w) / 2, (whole.height - h) / 2, w, h);
    let lines: Vec<Line> = keys
        .into_iter()
        .map(|(key, about)| {
            Line::from(vec![
                Span::styled(format!("  {key:<14}"), ink(GOLD)),
                Span::raw(about),
            ])
        })
        .collect();
    frame.render_widget(Clear, area);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(ink(GOLD))
        .style(Style::new().bg(CARD).fg(INK))
        .title(" キー ");
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn shown(app: &mut App) -> String {
        let backend = ratatui::backend::TestBackend::new(100, 40);
        let mut screen = ratatui::Terminal::new(backend).unwrap();
        screen.draw(|frame| all(app, frame)).unwrap();
        let cells = screen.backend().buffer().content();
        let text: String = cells.iter().map(|c| c.symbol()).collect();
        text.replace(' ', "")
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
            list.at = at;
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
    fn long_wide_titles_are_cut_inside_the_width() {
        assert_eq!(cut("吾輩は猫である", 9), "吾輩は猫…");
    }

    fn open_app() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = std::sync::mpsc::channel();
        let app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        (dir, app)
    }

    fn drawn(width: u16, height: u16, draw: impl FnOnce(&mut Frame)) -> ratatui::buffer::Buffer {
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut screen = ratatui::Terminal::new(backend).unwrap();
        screen.draw(draw).unwrap();
        screen.backend().buffer().clone()
    }

    fn line(buffer: &ratatui::buffer::Buffer, y: u16) -> String {
        (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect()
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
    fn a_long_name_of_a_nested_workspace_leaves_room_for_its_indent() {
        let (_dir, mut app) = open_app();
        let top = app.store.create_workspace(None, "k7").unwrap().id;
        app.store
            .create_workspace(Some(&top), &"a".repeat(30))
            .unwrap();
        app.workspaces = app.store.workspaces().unwrap();
        let text = shown(&mut app);
        assert!(text.contains(&format!("{}…", "a".repeat(17))));
        assert!(!text.contains(&"a".repeat(18)));
    }

    #[test]
    fn a_long_bot_name_stays_beside_the_face_inside_the_menu() {
        let (_dir, mut app) = open_app();
        app.bots[0].name = "v".repeat(40);
        let buffer = drawn(100, 60, |frame| all(&mut app, frame));
        let (spot, _) = app
            .spots
            .iter()
            .find(|(_, spot)| matches!(spot, Spot::Go(Go::Bot(_))))
            .unwrap();
        assert_eq!(buffer[(9, spot.y)].symbol(), "v");
        assert_eq!(buffer[(27, spot.y)].symbol(), "│");
    }

    #[test]
    fn the_shown_tab_of_a_pane_without_focus_is_written_in_ink() {
        let (_dir, mut app) = open_app();
        let id = app.layout.split(malakt_core::panes::Dir::Right);
        let query = Editor::default();
        app.panes.insert(id, Pane::Pick { query, at: 0 });
        app.sidebar = false;
        let buffer = drawn(100, 40, |frame| all(&mut app, frame));
        assert_eq!(buffer[(2, 0)].fg, INK);
    }

    #[test]
    fn a_short_choice_list_scrolls_to_the_chosen_one() {
        let (_dir, app) = open_app();
        let mut rows = Vec::new();
        drawn(40, 5, |frame| {
            rows = pick(&app, frame, frame.area(), &Editor::default(), 3, true);
        });
        let shown: Vec<usize> = rows.iter().map(|(_, ix)| *ix).collect();
        assert_eq!(shown, [2, 3]);
    }

    #[test]
    fn a_link_on_the_second_line_is_found_where_it_is_written() {
        let (rows, _) = linked("k3\nhttps://q7xk2mvp.example", 80, 0, None);
        assert_eq!(rows[1].links, [(0, 24, 0)]);
    }

    #[test]
    fn attached_files_are_named_as_such() {
        let lines = said(&serde_json::json!({"k": "files", "t": "q7"}), 40);
        assert_eq!(lines[0].spans[0].content, "[添付] q7");
    }

    fn talked(app: &App, chat: &Chat) -> ratatui::buffer::Buffer {
        drawn(40, 30, |frame| {
            let editor = Editor::default();
            talk(app, frame, frame.area(), chat, &editor, (0, None), false);
        })
    }

    #[test]
    fn the_face_of_an_empty_chat_starts_one_row_down() {
        let (_dir, app) = open_app();
        let buffer = talked(&app, &Chat::new("c4", &app.bots[0].id));
        assert_eq!(buffer[(14, 0)].bg, Color::Reset);
        assert_ne!(buffer[(14, 1)].bg, Color::Reset);
    }

    #[test]
    fn what_was_said_starts_below_the_face_in_a_tall_chat() {
        let (_dir, app) = open_app();
        let mut chat = Chat::new("c4", &app.bots[0].id);
        chat.push("items", serde_json::json!({"k": "user", "t": "k3"}));
        let buffer = talked(&app, &chat);
        assert!(line(&buffer, 4).contains("k3"));
    }

    #[test]
    fn a_chosen_link_shows_its_own_keys() {
        let (_dir, mut app) = open_app();
        app.panes.insert(
            0,
            Pane::Bot {
                chat: "c4".into(),
                editor: Editor::default(),
                back: 0,
                link: Some(0),
            },
        );
        assert!(shown(&mut app).contains("リンクを開く"));
    }

    #[test]
    fn only_the_prefix_label_of_the_foot_is_clickable() {
        let (_dir, mut app) = open_app();
        shown(&mut app);
        let (head, _) = app
            .spots
            .iter()
            .find(|(_, spot)| matches!(spot, Spot::Head))
            .unwrap();
        assert_eq!(head.width, 8);
    }
}
