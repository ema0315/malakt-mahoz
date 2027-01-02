pub use crate::reply::error_message;
use crate::reply::Trouble;
use crate::script::{self, Script};
use malakt_core::chats;
use malakt_words::say;
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::files::{
    self, chat_user, gemini_user, messages_user, responses_user, user_text, FilePart, Kind, Message,
};
use crate::provider::Effort;

pub use crate::provider::Wire;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Media {
    All,
    Images,
    Takes { pdf: bool, video: bool, audio: bool },
    None,
}

impl Media {
    #[cfg(feature = "reach")]
    pub fn for_model(provider: crate::provider::Provider, model: &str) -> Media {
        use crate::provider::Provider;
        let native = matches!(
            provider,
            Provider::Claude | Provider::OpenAi | Provider::ChatGpt
        );
        let takes = |input| crate::inputs::takes(provider, model, input);
        let pdf = takes("pdf").unwrap_or(native);
        let video = takes("video") == Some(true);
        let audio = takes("audio") == Some(true);
        match (pdf, video || audio) {
            (_, true) => Media::Takes { pdf, video, audio },
            (true, false) => Media::All,
            (false, false) => Media::Images,
        }
    }

    fn pdf(self) -> bool {
        matches!(self, Media::All | Media::Takes { pdf: true, .. })
    }

    fn allows(self, kind: Kind) -> bool {
        match self {
            Media::All => true,
            Media::Images => kind == Kind::Image,
            Media::Takes { pdf, .. } => kind == Kind::Image || kind == Kind::Other || pdf,
            Media::None => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Turn {
    User(String),
    Files(Vec<FilePart>),
    Assistant {
        text: String,
        calls: Vec<ToolCall>,
        raw: Option<(Wire, Value)>,
    },
    Tool {
        id: String,
        name: String,
        output: String,
        is_error: bool,
    },
}

impl Turn {
    pub fn saved(&self) -> chats::Turn {
        match self {
            Turn::User(text) => chats::Turn::User { text: text.clone() },
            Turn::Files(parts) => chats::Turn::Files {
                files: parts.iter().map(FilePart::to_json).collect(),
            },
            Turn::Assistant { text, calls, raw } => chats::Turn::Assistant {
                text: text.clone(),
                calls: calls
                    .iter()
                    .map(|c| chats::Call {
                        id: c.id.clone(),
                        name: c.name.clone(),
                        args: c.args.clone(),
                    })
                    .collect(),
                raw: raw.as_ref().map(|(wire, raw)| chats::Raw {
                    wire: json!(wire),
                    v: raw.clone(),
                }),
            },
            Turn::Tool {
                id,
                name,
                output,
                is_error,
            } => chats::Turn::Tool {
                id: id.clone(),
                name: name.clone(),
                output: output.clone(),
                is_error: *is_error,
            },
        }
    }

    pub fn restored(
        saved: chats::Turn,
        files: impl Fn(Vec<Value>) -> Option<Vec<FilePart>>,
    ) -> Option<Self> {
        Some(match saved {
            chats::Turn::User { text } => Turn::User(text),
            chats::Turn::Files { files: saved } => Turn::Files(files(saved)?),
            chats::Turn::Assistant { text, calls, raw } => Turn::Assistant {
                text,
                calls: calls
                    .into_iter()
                    .map(|c| ToolCall {
                        id: c.id,
                        name: c.name,
                        args: c.args,
                    })
                    .collect(),
                raw: raw.and_then(|raw| Some((serde_json::from_value(raw.wire).ok()?, raw.v))),
            },
            chats::Turn::Tool {
                id,
                name,
                output,
                is_error,
            } => Turn::Tool {
                id,
                name,
                output,
                is_error,
            },
        })
    }
}

pub use crate::api::ToolDef;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reply {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub raw: Option<Value>,
    pub notice: Option<String>,
    pub cut: bool,
    pub cut_in_text: bool,
    pub used: Option<u64>,
}

impl Reply {
    pub fn into_turn(self, wire: Wire) -> Turn {
        Turn::Assistant {
            text: self.text,
            calls: self.calls,
            raw: self.raw.map(|raw| (wire, raw)),
        }
    }
}

pub struct Request<'a> {
    pub model: &'a str,
    pub effort: Effort,
    pub system: &'a str,
    pub turns: &'a [Turn],
    pub tools: &'a [ToolDef],
    pub fallbacks: bool,
    pub prefix_ttl: Option<&'static str>,
    pub media: Media,
    pub plan: bool,
}

const MAX_TOKENS: u64 = 128_000;

const SMALL_MAX_TOKENS: u64 = 16_000;

const NAMESPACE: &str = "malakt";

pub const CONTINUE: &str = "（アプリから: 今の返事は、1 回の返事の長さの上限で途中で切れました。切れた文は会話に残っていて、途中だったツールの呼び出しは実行されていません。どう進めるかは、あなたが決めてください。文の途中なら、同じことを書き直さずに切れたところから続けてください。一度に扱う量が多すぎたのなら、小さく分けてやり直してください（100 件で切れたなら 30 件ずつ処理し、残りは次の回で続ける、など）。頼まれたことが全部終わるまで続けてください。）";

static OUTPUT_CAPS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, u64>>> =
    std::sync::LazyLock::new(Default::default);

pub const ANSWER_NOW: &str = "（アプリから: 返事の本文がないまま終わりました。残りの作業があれば続けて、ユーザーの最後の発言への返事を本文で書いてください。）";

pub fn from_app(text: &str) -> bool {
    text == CONTINUE || text == ANSWER_NOW
}

pub fn output_cap(model: &str) -> u64 {
    let caps = OUTPUT_CAPS.lock().unwrap_or_else(|e| e.into_inner());
    caps.get(model).copied().unwrap_or(MAX_TOKENS)
}

fn smaller_cap(error: &str, sent: u64) -> Option<u64> {
    if !error.contains("max_tokens") {
        return None;
    }
    let numbers = |text: &str| -> Vec<u64> {
        text.split(|c: char| !c.is_ascii_digit())
            .filter_map(|n| n.parse().ok())
            .collect()
    };
    let small = (sent > SMALL_MAX_TOKENS).then_some(SMALL_MAX_TOKENS);
    if error.contains("context") {
        let fits = error.split_once('>').and_then(|(before, after)| {
            let input = numbers(before).into_iter().rev().nth(1)?;
            let window = numbers(after).into_iter().next()?;
            window.checked_sub(input)
        });
        return fits.filter(|n| (1024..sent).contains(n)).or(small);
    }
    let told = numbers(error)
        .into_iter()
        .filter(|n| (1024..sent).contains(n))
        .max();
    told.or(small)
}

pub fn learn_output_cap(model: &str, error: &str) -> bool {
    let Some(cap) = smaller_cap(error, output_cap(model)) else {
        return false;
    };
    let mut caps = OUTPUT_CAPS.lock().unwrap_or_else(|e| e.into_inner());
    caps.insert(model.to_owned(), cap);
    true
}

pub fn body(wire: Wire, request: &Request) -> Value {
    let turns = readable(request.turns, request.media, wire);
    let request = &Request {
        turns: &turns,
        ..*request
    };
    match wire {
        Wire::Messages => messages_body(request),
        Wire::Chat => chat_body(request),
        Wire::Responses => responses_body(request),
        Wire::Cursor => Value::String(cursor_prompt(request)),
        Wire::Ollama => ollama_body(request),
        Wire::Gemini => gemini_body(request),
    }
}

impl Wire {
    pub fn reads(self, answer: &Value) -> bool {
        parse(self, answer).is_ok()
    }
}

pub fn parse(wire: Wire, response: &Value) -> Result<Reply, String> {
    match wire {
        Wire::Messages => messages_parse(response),
        Wire::Chat => chat_parse(response),
        Wire::Responses => responses_parse(response),
        Wire::Cursor => cursor_parse(response),
        Wire::Ollama => ollama_parse(response),
        Wire::Gemini => gemini_parse(response),
    }
}

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn sent_whole(part: &FilePart, media: Media, wire: Wire) -> Option<Vec<u8>> {
    let Media::Takes { video, audio, .. } = media else {
        return None;
    };
    let taken = if part.mime.starts_with("video/") {
        video && matches!(wire, Wire::Gemini | Wire::Chat)
    } else {
        let spoken = matches!(part.mime.as_str(), "audio/wav" | "audio/mpeg");
        audio && (wire == Wire::Gemini || (wire == Wire::Chat && spoken))
    };
    if !taken || part.size > files::MAX_INLINE_BYTES as u64 {
        return None;
    }
    std::fs::read(&part.path).ok()
}

#[cfg(feature = "desktop")]
fn framed(part: &FilePart, shown: &mut Vec<FilePart>) {
    match crate::av::frames(part) {
                    Ok(frames) => {
                        shown.push(FilePart {
                            text: Some("".into()),
                            note: Some(format!(
                                "コマは {} 枚で、ファイル名の秒がその時刻です。音は入っていません",
                                frames.len()
                            )),
                            ..part.clone()
                        });
                        shown.extend(frames.iter().cloned());
                    }
                    Err(crate::av::Fault::Missing) => shown.push(FilePart {
                        note: Some(format!(
                            "ffmpeg がないのでコマを抜き出せません。ユーザーには「{}」で入れられると伝えてください",
                            crate::av::INSTALL
                        )),
                        ..part.clone()
                    }),
                    Err(crate::av::Fault::Unreadable) => shown.push(part.clone()),
                }
}

#[cfg(not(feature = "desktop"))]
fn framed(part: &FilePart, shown: &mut Vec<FilePart>) {
    shown.push(part.clone());
}

fn readable(turns: &[Turn], media: Media, wire: Wire) -> Cow<'_, [Turn]> {
    let pdf = |part: &FilePart| part.kind == Kind::Pdf && part.data.is_some();
    let converted = |part: &FilePart| (pdf(part) && !media.pdf()) || part.is_av();
    let any = turns
        .iter()
        .any(|t| matches!(t, Turn::Files(parts) if parts.iter().any(converted)));
    if !any {
        return Cow::Borrowed(turns);
    }
    let turns = turns.iter().map(|turn| {
        let Turn::Files(parts) = turn else {
            return turn.clone();
        };
        let mut shown = Vec::new();
        for part in parts {
            if !converted(part) {
                shown.push(part.clone());
            } else if pdf(part) {
                let read = crate::pdf::read(part, Default::default());
                let text = (!read.text.is_empty()).then(|| read.text.as_str().into());
                shown.push(FilePart {
                    data: None,
                    text,
                    note: read.note.clone(),
                    ..part.clone()
                });
                if media != Media::None {
                    shown.extend(read.pages.iter().cloned());
                }
            } else if let Some(bytes) = sent_whole(part, media, wire) {
                shown.push(FilePart {
                    data: Some(bytes.into()),
                    note: None,
                    ..part.clone()
                });
            } else if part.mime.starts_with("video/") && media != Media::None {
                framed(part, &mut shown);
            } else {
                shown.push(part.clone());
            }
        }
        Turn::Files(shown)
    });
    Cow::Owned(turns.collect())
}

pub fn unread_files(
    turns: &[Turn],
    media: Media,
    wire: Wire,
    to: &dyn Fn() -> String,
) -> Vec<String> {
    let parts = match turns {
        [.., Turn::Files(parts), Turn::User(_)] => parts,
        [.., Turn::Tool { .. }, Turn::Files(parts)] => parts,
        _ => return Vec::new(),
    };
    let unread = |part: &FilePart| {
        let one = [Turn::Files(vec![part.clone()])];
        let shown = readable(&one, media, wire);
        let Turn::Files(shown) = &shown[0] else {
            return false;
        };
        shown.len() == 1 && shown[0].data.is_none() && shown[0].text.is_none()
    };
    let asked = parts.iter().filter(|part| {
        let video = part.mime.starts_with("video/");
        let audio = part.mime.starts_with("audio/");
        (video || audio || part.mime == "application/pdf") && unread(part)
    });
    asked
        .map(|part| unread_notice(part, media, wire, to))
        .collect()
}

fn unread_notice(part: &FilePart, media: Media, wire: Wire, to: &dyn Fn() -> String) -> String {
    let name = &part.name;
    #[cfg(feature = "desktop")]
    if part.mime.starts_with("video/")
        && crate::av::frames(part).err() == Some(crate::av::Fault::Missing)
    {
        return say!(
            "「{name}」の中身は渡せませんでした。ffmpeg を入れると動画のコマを渡せます: {command}",
            name,
            command = crate::av::INSTALL
        );
    }
    let why = why_unread(part, media, wire).told(part.mime.starts_with("video/"));
    say!(
        "「{name}」の中身は、{to} に渡せませんでした: {why}",
        name,
        to = to(),
        why
    )
}

pub fn recipient(service: &str, model: &str) -> String {
    match (service.is_empty(), model.is_empty()) {
        (false, false) => say!("{service} の {model}", service, model),
        (false, true) => service.to_owned(),
        (true, false) => model.to_owned(),
        (true, true) => say!("このモデル").to_owned(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unread {
    File,
    Pdf,
    NoWords,
    NoPages,
    Model,
    Service,
    Format,
    Size,
    Frames,
}

impl Unread {
    fn told(self, video: bool) -> String {
        match self {
            Unread::File => say!("ファイルを読み込めません").to_owned(),
            Unread::Pdf => say!("PDF を開けません").to_owned(),
            Unread::NoWords => {
                say!("このモデルは PDF に対応せず、取り出せる文字もありません").to_owned()
            }
            Unread::NoPages => {
                say!("このモデルは PDF に対応せず、文字もページの画像も取り出せません").to_owned()
            }
            Unread::Model if video => say!("このモデルは動画に対応していません").to_owned(),
            Unread::Model => say!("このモデルは音声に対応していません").to_owned(),
            Unread::Service if video => say!("このサービスには動画を送れません").to_owned(),
            Unread::Service => say!("このサービスには音声を送れません").to_owned(),
            Unread::Format => say!("このサービスに送れる音声は WAV と MP3 だけです").to_owned(),
            Unread::Size => say!(
                "大きさが {n} MB を超えています",
                n = files::MAX_INLINE_BYTES / (1024 * 1024)
            ),
            Unread::Frames => say!("動画のコマを取り出せません").to_owned(),
        }
    }
}

fn why_unread(part: &FilePart, media: Media, wire: Wire) -> Unread {
    if part.mime == "application/pdf" {
        return match &part.data {
            None => Unread::File,
            Some(data) if !crate::pdf::opens(data) => Unread::Pdf,
            Some(_) if media == Media::None => Unread::NoWords,
            Some(_) => Unread::NoPages,
        };
    }
    let video = part.mime.starts_with("video/");
    if video && media != Media::None && cfg!(feature = "desktop") {
        return Unread::Frames;
    }
    let taken = match media {
        Media::Takes {
            video: seen,
            audio: heard,
            ..
        } => {
            if video {
                seen
            } else {
                heard
            }
        }
        _ => false,
    };
    if !taken {
        return Unread::Model;
    }
    if !matches!(wire, Wire::Gemini | Wire::Chat) {
        return Unread::Service;
    }
    if !video && wire == Wire::Chat && !matches!(part.mime.as_str(), "audio/wav" | "audio/mpeg") {
        return Unread::Format;
    }
    if part.size > files::MAX_INLINE_BYTES as u64 {
        return Unread::Size;
    }
    Unread::File
}

fn inline_of(turns: &[Turn], media: Media) -> Vec<Vec<bool>> {
    let groups: Vec<&[FilePart]> = turns
        .iter()
        .filter_map(|t| match t {
            Turn::Files(parts) => Some(parts.as_slice()),
            _ => None,
        })
        .collect();
    files::inline_flags_where(groups.into_iter(), |part| media.allows(part.kind))
}

fn each_turn<'a>(turns: &'a [Turn], flags: &'a [Vec<bool>], mut f: impl FnMut(Step<'a>)) {
    let mut pending: Option<(&'a [FilePart], &'a [bool])> = None;
    let mut group = 0;
    for turn in turns {
        match turn {
            Turn::Files(parts) => {
                if let Some((files, inline)) = pending.take() {
                    f(Step::User(Message {
                        files,
                        inline,
                        text: "",
                    }));
                }
                pending = Some((parts.as_slice(), flags[group].as_slice()));
                group += 1;
            }
            Turn::User(text) => {
                let (files, inline) = pending.take().unwrap_or((&[], &[]));
                f(Step::User(Message {
                    files,
                    inline,
                    text,
                }));
            }
            other => {
                if let Some((files, inline)) = pending.take() {
                    f(Step::User(Message {
                        files,
                        inline,
                        text: "",
                    }));
                }
                f(Step::Other(other));
            }
        }
    }
    if let Some((files, inline)) = pending.take() {
        f(Step::User(Message {
            files,
            inline,
            text: "",
        }));
    }
}

enum Step<'a> {
    User(Message<'a>),
    Other(&'a Turn),
}

fn messages_body(request: &Request) -> Value {
    let mut messages: Vec<Value> = Vec::new();
    let mut results: Vec<Value> = Vec::new();
    let flags = inline_of(request.turns, request.media);
    each_turn(request.turns, &flags, |step| {
        let turn = match step {
            Step::User(message) => {
                if !results.is_empty() {
                    messages.push(json!({"role": "user", "content": std::mem::take(&mut results)}));
                }
                messages.push(json!({"role": "user", "content": messages_user(&message)}));
                return;
            }
            Step::Other(turn) => turn,
        };
        if !matches!(turn, Turn::Tool { .. }) && !results.is_empty() {
            messages.push(json!({"role": "user", "content": std::mem::take(&mut results)}));
        }
        match turn {
            Turn::User(_) | Turn::Files(_) => {}
            Turn::Assistant { text, calls, raw } => {
                let content = match raw {
                    Some((Wire::Messages, raw)) => raw.clone(),
                    _ => {
                        let mut blocks = Vec::new();
                        if !text.is_empty() {
                            blocks.push(json!({"type": "text", "text": text}));
                        }
                        for call in calls {
                            blocks.push(json!({
                                "type": "tool_use",
                                "id": call.id,
                                "name": call.name,
                                "input": call.args,
                            }));
                        }
                        Value::Array(blocks)
                    }
                };
                if content.as_array().is_some_and(|blocks| !blocks.is_empty()) {
                    messages.push(json!({"role": "assistant", "content": content}));
                }
            }
            Turn::Tool {
                id,
                output,
                is_error,
                ..
            } => results.push(json!({
                "type": "tool_result",
                "tool_use_id": id,
                "content": output,
                "is_error": is_error,
            })),
        }
    });
    if !results.is_empty() {
        messages.push(json!({"role": "user", "content": results}));
    }
    let mut tools: Vec<Value> = request
        .tools
        .iter()
        .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}))
        .collect();
    let mut prefix = json!({"type": "ephemeral"});
    if let Some(ttl) = request.prefix_ttl {
        prefix["ttl"] = ttl.into();
    }
    if let Some(last) = tools.last_mut() {
        last["cache_control"] = prefix.clone();
    }
    if messages.last().is_some_and(|m| m["role"] == "user") {
        for block in messages
            .iter_mut()
            .rev()
            .filter(|m| m["role"] == "user")
            .take(2)
            .filter_map(|m| m["content"].as_array_mut()?.last_mut())
        {
            block["cache_control"] = prefix.clone();
        }
    }
    let mut body = json!({
        "model": request.model,
        "max_tokens": output_cap(request.model),
        "stream": true,
        "messages": messages,
        "tools": tools,
    });
    if !request.system.is_empty() {
        body["system"] = json!([{
            "type": "text",
            "text": request.system,
            "cache_control": prefix,
        }]);
    }
    if let Some(effort) = request.effort.wire() {
        body["output_config"] = json!({"effort": effort});
    }
    if request.fallbacks {
        body["fallbacks"] = "default".into();
    }
    body
}

fn messages_parse(response: &Value) -> Result<Reply, String> {
    let content = response
        .get("content")
        .and_then(Value::as_array)
        .ok_or(say!("返事に content がありません"))?;
    let mut reply = Reply {
        raw: Some(Value::Array(content.clone())),
        ..Default::default()
    };
    for block in content {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => reply.text.push_str(&text_of(block, "text")),
            Some("tool_use") => reply.calls.push(ToolCall {
                id: text_of(block, "id"),
                name: text_of(block, "name"),
                args: block.get("input").cloned().unwrap_or_else(|| json!({})),
            }),
            _ => {}
        }
    }
    reply.notice = match response.get("stop_reason").and_then(Value::as_str) {
        Some("refusal") => Some(Trouble::Refusal.headline().into()),
        Some("max_tokens") => Some(Trouble::Truncated.headline().into()),
        _ => None,
    };
    reply.cut = response.get("stop_reason").and_then(Value::as_str) == Some("max_tokens");
    reply.cut_in_text = reply.cut && reply.calls.is_empty();
    if reply.notice.is_some() {
        reply.calls.clear();
        reply.raw = None;
    }
    Ok(reply)
}

fn chat_body(request: &Request) -> Value {
    let mut messages = vec![json!({"role": "system", "content": request.system})];
    let flags = inline_of(request.turns, request.media);
    each_turn(request.turns, &flags, |step| {
        let turn = match step {
            Step::User(message) => {
                messages.push(json!({"role": "user", "content": chat_user(&message)}));
                return;
            }
            Step::Other(turn) => turn,
        };
        match turn {
            Turn::User(_) | Turn::Files(_) => {}
            Turn::Assistant { text, calls, .. } => {
                if text.is_empty() && calls.is_empty() {
                    return;
                }
                let mut message = Map::new();
                message.insert("role".into(), "assistant".into());
                message.insert("content".into(), text.clone().into());
                if !calls.is_empty() {
                    let calls: Vec<Value> = calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.id,
                                "type": "function",
                                "function": {"name": c.name, "arguments": c.args.to_string()},
                            })
                        })
                        .collect();
                    message.insert("tool_calls".into(), calls.into());
                }
                messages.push(Value::Object(message));
            }
            Turn::Tool { id, output, .. } => {
                messages.push(json!({"role": "tool", "tool_call_id": id, "content": output}))
            }
        }
    });
    let tools: Vec<Value> = request
        .tools
        .iter()
        .map(|t| {
            json!({
                "type": "function",
                "function": {"name": t.name, "description": t.description, "parameters": t.schema},
            })
        })
        .collect();
    let mut body = json!({"model": request.model, "messages": messages});
    if !tools.is_empty() {
        body["tools"] = tools.into();
    }
    if let Some(effort) = request.effort.wire() {
        body["reasoning_effort"] = effort.into();
    }
    body
}

fn parse_arguments(name: &str, arguments: Option<&Value>) -> Result<Value, String> {
    match arguments {
        Some(Value::String(s)) if s.trim().is_empty() => Ok(json!({})),
        Some(Value::String(s)) => serde_json::from_str(s).map_err(|e| {
            crate::fault(
                crate::reply::Trouble::BadToolCall.headline(),
                format!("{name}: {e}"),
            )
        }),
        Some(Value::Object(map)) => Ok(Value::Object(map.clone())),
        _ => Ok(json!({})),
    }
}

fn chat_parse(response: &Value) -> Result<Reply, String> {
    let choice = response
        .get("choices")
        .and_then(|c| c.get(0))
        .ok_or(say!("返事に choices がありません"))?;
    let message = choice
        .get("message")
        .ok_or(say!("返事に message がありません"))?;
    let mut reply = Reply {
        text: text_of(message, "content"),
        ..Default::default()
    };
    for call in message
        .get("tool_calls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let function = call
            .get("function")
            .ok_or(say!("tool_calls に function がありません"))?;
        let name = text_of(function, "name");
        reply.calls.push(ToolCall {
            id: text_of(call, "id"),
            args: parse_arguments(&name, function.get("arguments"))?,
            name,
        });
    }
    if let Some(refusal) = message.get("refusal").and_then(Value::as_str) {
        reply.notice = Some(say!(
            "モデルがこの依頼への回答を断りました。{refusal}",
            refusal
        ));
    } else if choice.get("finish_reason").and_then(Value::as_str) == Some("length") {
        reply.notice = Some(Trouble::Truncated.headline().into());
        reply.cut = true;
        reply.cut_in_text = reply.calls.is_empty();
        reply.calls.clear();
    }
    Ok(reply)
}

fn cache_key(request: &Request) -> String {
    let mut hasher = DefaultHasher::new();
    request.system.hash(&mut hasher);
    for tool in request.tools {
        tool.name.hash(&mut hasher);
    }
    format!("malakt-{:016x}", hasher.finish())
}

fn responses_body(request: &Request) -> Value {
    let mut input: Vec<Value> = Vec::new();
    let flags = inline_of(request.turns, request.media);
    each_turn(request.turns, &flags, |step| {
        let turn = match step {
            Step::User(message) => {
                input.push(json!({"role": "user", "content": responses_user(&message)}));
                return;
            }
            Step::Other(turn) => turn,
        };
        match turn {
            Turn::User(_) | Turn::Files(_) => {}
            Turn::Assistant { text, calls, raw } => match raw {
                Some((Wire::Responses, Value::Array(items))) => input.extend(items.iter().cloned()),
                _ => {
                    if !text.is_empty() {
                        input.push(json!({"role": "assistant", "content": text}));
                    }
                    for call in calls {
                        let mut item = json!({
                            "type": "function_call",
                            "call_id": call.id,
                            "name": call.name,
                            "arguments": call.args.to_string(),
                        });
                        if request.plan {
                            item["namespace"] = json!(NAMESPACE);
                        }
                        input.push(item);
                    }
                }
            },
            Turn::Tool { id, output, .. } => input.push(json!({
                "type": "function_call_output",
                "call_id": id,
                "output": output,
            })),
        }
    });
    let tools: Vec<Value> = request
        .tools
        .iter()
        .map(|t| {
            json!({
                "type": "function",
                "name": t.name,
                "description": t.description,
                "parameters": t.schema,
                "strict": false,
            })
        })
        .collect();
    let tools = if request.plan && !tools.is_empty() {
        vec![json!({
            "type": "namespace",
            "name": NAMESPACE,
            "description": "Malakt Mahoz のタスクと画面を読み書きするツール",
            "tools": tools,
        })]
    } else {
        tools
    };
    let mut body = json!({
        "model": request.model,
        "instructions": request.system,
        "input": input,
        "tools": tools,
        "store": false,
        "prompt_cache_key": cache_key(request),
    });
    if !request.tools.is_empty() {
        body["include"] = json!(["reasoning.encrypted_content"]);
    }
    if request.plan {
        body["stream"] = json!(true);
    }
    if let Some(effort) = request.effort.wire() {
        body["reasoning"] = json!({"effort": effort});
    }
    body
}

fn responses_parse(response: &Value) -> Result<Reply, String> {
    let output = response
        .get("output")
        .and_then(Value::as_array)
        .ok_or(say!("返事に output がありません"))?;
    let mut reply = Reply {
        raw: Some(Value::Array(output.clone())),
        ..Default::default()
    };
    for item in output {
        match item.get("type").and_then(Value::as_str) {
            Some("message") => {
                for part in item
                    .get("content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    match part.get("type").and_then(Value::as_str) {
                        Some("output_text") => reply.text.push_str(&text_of(part, "text")),
                        Some("refusal") => {
                            reply.notice = Some(say!(
                                "モデルがこの依頼への回答を断りました。{refusal}",
                                refusal = text_of(part, "refusal")
                            ))
                        }
                        _ => {}
                    }
                }
            }
            Some("function_call") => {
                let name = text_of(item, "name");
                reply.calls.push(ToolCall {
                    id: text_of(item, "call_id"),
                    args: parse_arguments(&name, item.get("arguments"))?,
                    name,
                });
            }
            _ => {}
        }
    }
    if response.get("status").and_then(Value::as_str) == Some("incomplete") {
        reply.notice = Some(say!("返事が途中で終わりました。").into());
        reply.cut = response
            .pointer("/incomplete_details/reason")
            .and_then(Value::as_str)
            == Some("max_output_tokens");
        reply.cut_in_text = reply.cut && reply.calls.is_empty();
        reply.calls.clear();
        reply.raw = None;
    }
    Ok(reply)
}

fn ollama_call_id(index: usize) -> String {
    format!("ollama-{}-{index}", malakt_core::new_id())
}

fn ollama_body(request: &Request) -> Value {
    let mut messages = vec![json!({"role": "system", "content": request.system})];
    let flags = inline_of(request.turns, request.media);
    each_turn(request.turns, &flags, |step| {
        let turn = match step {
            Step::User(message) => {
                let mut user = json!({"role": "user", "content": user_text(&message, true)});
                let images: Vec<Value> = message
                    .files
                    .iter()
                    .zip(message.inline)
                    .filter_map(|(part, &inline)| match (part.kind, &part.data) {
                        (Kind::Image, Some(data)) if inline => Some(files::base64(data).into()),
                        _ => None,
                    })
                    .collect();
                if !images.is_empty() {
                    user["images"] = images.into();
                }
                messages.push(user);
                return;
            }
            Step::Other(turn) => turn,
        };
        match turn {
            Turn::User(_) | Turn::Files(_) => {}
            Turn::Assistant { text, calls, .. } => {
                if text.is_empty() && calls.is_empty() {
                    return;
                }
                let mut message = json!({"role": "assistant", "content": text});
                if !calls.is_empty() {
                    let calls: Vec<Value> = calls
                        .iter()
                        .map(|c| json!({"type": "function", "function": {"name": c.name, "arguments": c.args}}))
                        .collect();
                    message["tool_calls"] = calls.into();
                }
                messages.push(message);
            }
            Turn::Tool { name, output, .. } => {
                messages.push(json!({"role": "tool", "tool_name": name, "content": output}))
            }
        }
    });
    let mut body = json!({"model": request.model, "messages": messages, "stream": false});
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {"name": t.name, "description": t.description, "parameters": t.schema},
                })
            })
            .collect();
        body["tools"] = tools.into();
    }
    if let Some(effort) = request.effort.wire() {
        body["think"] = effort.into();
    }
    body
}

fn ollama_parse(response: &Value) -> Result<Reply, String> {
    let message = response
        .get("message")
        .ok_or(say!("返事に message がありません"))?;
    let mut reply = Reply {
        text: text_of(message, "content"),
        ..Default::default()
    };
    for (index, call) in message
        .get("tool_calls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let function = call
            .get("function")
            .ok_or(say!("tool_calls に function がありません"))?;
        let name = text_of(function, "name");
        reply.calls.push(ToolCall {
            id: ollama_call_id(index),
            args: parse_arguments(&name, function.get("arguments"))?,
            name,
        });
    }
    if response.get("done_reason").and_then(Value::as_str) == Some("length") {
        reply.notice = Some(Trouble::Truncated.headline().into());
        reply.cut = true;
        reply.cut_in_text = reply.calls.is_empty();
        reply.calls.clear();
    }
    Ok(reply)
}

fn gemini_body(request: &Request) -> Value {
    let mut contents: Vec<Value> = Vec::new();
    let mut in_results = false;
    let flags = inline_of(request.turns, request.media);
    each_turn(request.turns, &flags, |step| {
        let turn = match step {
            Step::User(message) => {
                in_results = false;
                contents.push(json!({"role": "user", "parts": gemini_user(&message)}));
                return;
            }
            Step::Other(turn) => turn,
        };
        match turn {
            Turn::User(_) | Turn::Files(_) => {}
            Turn::Assistant { text, calls, raw } => {
                in_results = false;
                if let Some((Wire::Gemini, raw)) = raw {
                    contents.push(raw.clone());
                    return;
                }
                let mut parts = Vec::new();
                if !text.is_empty() {
                    parts.push(json!({"text": text}));
                }
                for call in calls {
                    parts.push(json!({"functionCall": {"name": call.name, "args": call.args}}));
                }
                if !parts.is_empty() {
                    contents.push(json!({"role": "model", "parts": parts}));
                }
            }
            Turn::Tool {
                name,
                output,
                is_error,
                ..
            } => {
                let key = if *is_error { "error" } else { "output" };
                let part = json!({"functionResponse": {"name": name, "response": {key: output}}});
                match contents.last_mut().and_then(|c| c["parts"].as_array_mut()) {
                    Some(parts) if in_results => parts.push(part),
                    _ => contents.push(json!({"role": "user", "parts": [part]})),
                }
                in_results = true;
            }
        }
    });
    let mut body = json!({
        "systemInstruction": {"parts": [{"text": request.system}]},
        "contents": contents,
    });
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "parametersJsonSchema": t.schema,
                })
            })
            .collect();
        body["tools"] = json!([{"functionDeclarations": tools}]);
    }
    body
}

fn gemini_call_id(index: usize) -> String {
    format!("gemini-{}-{index}", malakt_core::new_id())
}

fn gemini_parse(response: &Value) -> Result<Reply, String> {
    let refused = || Reply {
        notice: Some(Trouble::Refusal.headline().into()),
        ..Default::default()
    };
    if response.pointer("/promptFeedback/blockReason").is_some() {
        return Ok(refused());
    }
    let candidate = response
        .pointer("/candidates/0")
        .ok_or(say!("返事に candidates がありません"))?;
    let content = candidate.get("content");
    let parts = content
        .and_then(|c| c.get("parts"))
        .and_then(Value::as_array);
    let mut reply = Reply::default();
    for (index, part) in parts.into_iter().flatten().enumerate() {
        if let Some(call) = part.get("functionCall") {
            let id = call.get("id").and_then(Value::as_str);
            reply.calls.push(ToolCall {
                id: id.map_or_else(|| gemini_call_id(index), str::to_owned),
                name: text_of(call, "name"),
                args: call.get("args").cloned().unwrap_or_else(|| json!({})),
            });
        } else if part.get("thought").and_then(Value::as_bool) != Some(true) {
            reply.text.push_str(&text_of(part, "text"));
        }
    }
    match candidate.get("finishReason").and_then(Value::as_str) {
        Some("MAX_TOKENS") => {
            reply.notice = Some(Trouble::Truncated.headline().into());
            reply.cut = true;
            reply.cut_in_text = reply.calls.is_empty();
            reply.calls.clear();
        }
        Some("SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII") => {
            return Ok(Reply {
                text: reply.text,
                ..refused()
            });
        }
        _ => {
            reply.raw = content
                .filter(|_| parts.is_some_and(|p| !p.is_empty()))
                .cloned()
        }
    }
    Ok(reply)
}

pub(crate) const CURSOR_FENCE: &str = "malakt-tool";

const TOOLS_HEAD: &str = "Answer normally unless you need the app tools below. They are not your functions or MCP tools: call them only by ending your reply with blocks in this format, then wait for results. Read and change the app's data only this way. Every round resends the conversation, so put all calls that do not depend on each other in one reply. Never search the whole computer: look only with these tools or in your working folder, and if that fails, say so. If you have your own shell or file tools, every step of yours resends it too, so run related commands together in one step, print only the fields and lines you need, and wait for jobs with quiet commands.\n\
             ```malakt-tool\n{\"name\": \"tool_name\", \"arguments\": {}}\n```\n\n# ツール\n";
const TOOL_ARGS: &str = "\n  引数: ";
const TALK_HEAD: &str = "\n# これまでの会話\n";
const MCP_HEAD: &str = "Your app tools are the functions of the MCP server `malakt_app`. Read and change the app's data only with them. Never search the whole computer: look only with these tools or in your working folder, and if that fails, say so. If you have your own shell or file tools, run related commands together in one step, print only the fields and lines you need, and wait for jobs with quiet commands.\n";

#[derive(Debug, Clone, PartialEq)]
pub struct Offered {
    pub tools: Vec<ToolDef>,
    pub bare: String,
}

pub fn offered(prompt: &str) -> Option<Offered> {
    let start = prompt.find(TOOLS_HEAD)?;
    let mut rest = &prompt[start + TOOLS_HEAD.len()..];
    let mut tools = Vec::new();
    while let Some(line) = rest.strip_prefix("- ") {
        let (name, after) = line.split_once(": ")?;
        let (description, after) = after.split_once(TOOL_ARGS)?;
        let (schema, after) = after.split_once('\n')?;
        tools.push(ToolDef {
            name: name.to_owned().into(),
            description: description.to_owned().into(),
            schema: serde_json::from_str(schema).ok()?,
        });
        rest = after;
    }
    if tools.is_empty() || !rest.starts_with(TALK_HEAD) {
        return None;
    }
    Some(Offered {
        tools,
        bare: format!("{}{MCP_HEAD}{rest}", &prompt[..start]),
    })
}

pub(crate) fn call_block(name: &str, args: &Value) -> String {
    let block = json!({"name": name, "arguments": args});
    let block = block.to_string().replace("```", "\\u0060\\u0060\\u0060");
    format!("```{CURSOR_FENCE}\n{block}\n```")
}

fn cursor_prompt(request: &Request) -> String {
    let mut prompt = Script::new(request.system);
    if !request.tools.is_empty() {
        prompt.add(TOOLS_HEAD);
    }
    for tool in request.tools {
        prompt.add(&format!(
            "- {}: {}{TOOL_ARGS}{}\n",
            tool.name, tool.description, tool.schema
        ));
    }
    prompt.talk();
    let media = match request.media {
        Media::None => Media::None,
        _ => Media::Images,
    };
    let flags = inline_of(request.turns, media);
    each_turn(request.turns, &flags, |step| {
        let turn = match step {
            Step::User(message) => {
                prompt.says(script::USER, &user_text(&message, true));
                return;
            }
            Step::Other(turn) => turn,
        };
        match turn {
            Turn::User(_) | Turn::Files(_) => {}
            Turn::Assistant { text, calls, .. } => {
                prompt.says(script::ASSISTANT, &cursor_said(text, calls));
            }
            Turn::Tool {
                name,
                output,
                is_error,
                ..
            } => {
                let kind = if *is_error { "エラー" } else { "結果" };
                prompt.says(&format!("ツール {name} の{kind}"), output);
            }
        }
    });
    prompt.finish()
}

fn cursor_said(text: &str, calls: &[ToolCall]) -> String {
    let mut said = Vec::new();
    if !text.is_empty() {
        said.push(text.to_owned());
    }
    for call in calls {
        said.push(call_block(&call.name, &call.args));
    }
    said.join("\n")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Talked {
    sent: String,
    answered: String,
}

impl Talked {
    pub fn new(sent: String, answered: String) -> Self {
        Self { sent, answered }
    }

    pub fn follow<'a>(&self, next: &'a str) -> Option<&'a str> {
        let end = format!("## {}\n", script::ASSISTANT);
        if !self.sent.ends_with(&end) {
            return None;
        }
        let reply = cursor_parse(&json!({"result": self.answered})).ok()?;
        let said = cursor_said(&reply.text, &reply.calls);
        let seen = format!("{}{said}\n\n", self.sent);
        let more = next.strip_prefix(&seen)?;
        (more != end).then_some(more)
    }
}

pub fn calls_tools(text: &str) -> bool {
    cursor_parse(&json!({ "result": text })).is_ok_and(|reply| !reply.calls.is_empty())
}

pub const IMAGES_UNSEEN: &str = "\u{2063}images-unseen\u{2063}";

fn cursor_parse(response: &Value) -> Result<Reply, String> {
    let result = response
        .get("result")
        .and_then(Value::as_str)
        .ok_or(say!("Grok Build の出力に result がありません"))?;
    let mut reply = Reply::default();
    let seen = result.strip_prefix(IMAGES_UNSEEN);
    if seen.is_some() {
        let told = say!("このモデルは画像を受け付けないので、画像を外して送りました。");
        reply.notice = Some(told.into());
    }
    let mut rest = seen.unwrap_or(result);
    let open = format!("```{CURSOR_FENCE}");
    while let Some(start) = rest.find(&open) {
        reply.text.push_str(&rest[..start]);
        let after = &rest[start + open.len()..];
        let Some(end) = after.find("```") else {
            return Err(say!("Grok Build の返事のツール呼び出しが、途中で切れています").into());
        };
        let block: Value = serde_json::from_str(after[..end].trim())
            .map_err(|e| crate::fault(crate::reply::Trouble::BadToolCall.headline(), e))?;
        reply.calls.push(ToolCall {
            id: format!("cursor-{}", reply.calls.len()),
            name: text_of(&block, "name"),
            args: block.get("arguments").cloned().unwrap_or_else(|| json!({})),
        });
        rest = &after[end + 3..];
    }
    reply.text.push_str(rest);
    reply.text = crate::fence::without_empty(&reply.text).trim().to_owned();
    Ok(reply)
}

pub fn strip_thinking(turns: &mut [Turn]) -> bool {
    let mut stripped = false;
    for turn in turns {
        let Turn::Assistant { raw, .. } = turn else {
            continue;
        };
        let Some((Wire::Messages, Value::Array(blocks))) = raw else {
            continue;
        };
        let before = blocks.len();
        blocks.retain(|block| {
            !matches!(
                block["type"].as_str(),
                Some("thinking" | "redacted_thinking")
            )
        });
        stripped |= blocks.len() != before;
        if blocks.is_empty() {
            *raw = None;
        }
    }
    stripped
}

pub fn is_thinking_mismatch(error: &str) -> bool {
    error.contains("`signature` in `thinking` block")
}

pub fn failed_the_same_before(turns: &[Turn], call: &ToolCall, error: &str) -> bool {
    turns.iter().any(|turn| {
        let Turn::Tool {
            id,
            output,
            is_error: true,
            ..
        } = turn
        else {
            return false;
        };
        output.starts_with(error)
            && turns.iter().any(|earlier| match earlier {
                Turn::Assistant { calls, .. } => calls.iter().any(|c| {
                    c.id == *id && c.id != call.id && c.name == call.name && c.args == call.args
                }),
                _ => false,
            })
    })
}

pub fn repeated_failure_note(name: &str) -> String {
    format!(
        "\n\n{name} with the same arguments has already failed with the same error. Do not repeat the same call: fix the arguments according to the error message. If you cannot, stop calling the tool and tell the user what could not be done."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "list_tasks".into(),
            description: "タスクの一覧".into(),
            schema: json!({"type": "object", "properties": {}}),
        }]
    }

    fn conversation(raw: Option<(Wire, Value)>) -> Vec<Turn> {
        vec![
            Turn::User("でニャーニャ".into()),
            Turn::Assistant {
                text: "とんと見".into(),
                calls: vec![
                    ToolCall {
                        id: "a".into(),
                        name: "list_tasks".into(),
                        args: json!({"query": "だ彼"}),
                    },
                    ToolCall {
                        id: "b".into(),
                        name: "list_people".into(),
                        args: json!({}),
                    },
                ],
                raw,
            },
            Turn::Tool {
                id: "a".into(),
                name: "list_tasks".into(),
                output: "[]".into(),
                is_error: false,
            },
            Turn::Tool {
                id: "b".into(),
                name: "list_people".into(),
                output: "失敗".into(),
                is_error: true,
            },
            Turn::Assistant {
                text: "は記憶して".into(),
                calls: vec![],
                raw: None,
            },
        ]
    }

    fn request<'a>(turns: &'a [Turn], tools: &'a [ToolDef], effort: Effort) -> Request<'a> {
        Request {
            model: "m",
            effort,
            system: "system",
            turns,
            tools,
            fallbacks: false,
            prefix_ttl: None,
            media: Media::All,
            plan: false,
        }
    }

    #[test]
    fn why_a_file_is_not_passed_follows_the_model_the_service_and_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = crate::files::Shelf::new(dir.path());
        let pdf = shelf
            .put("h4nd.pdf", b"%PDF-1.4\nq7xk2mvp".to_vec())
            .unwrap();
        assert_eq!(why_unread(&pdf, Media::Images, Wire::Chat), Unread::Pdf);
        let mut sound = shelf.put("z3pw.ogg", vec![0; 8]).unwrap();
        sound.mime = "audio/ogg".into();
        sound.path = dir.path().join("q7xk2mvp");
        let takes = Media::Takes {
            pdf: false,
            video: false,
            audio: true,
        };
        assert_eq!(why_unread(&sound, Media::Images, Wire::Chat), Unread::Model);
        assert_eq!(why_unread(&sound, takes, Wire::Messages), Unread::Service);
        assert_eq!(why_unread(&sound, takes, Wire::Chat), Unread::Format);
        sound.size = crate::files::MAX_INLINE_BYTES as u64;
        assert_eq!(why_unread(&sound, takes, Wire::Gemini), Unread::File);
        sound.size += 1;
        assert_eq!(why_unread(&sound, takes, Wire::Gemini), Unread::Size);
    }

    #[test]
    fn a_recipient_names_the_service_and_the_model_it_has() {
        let both = recipient("q7xk2mvp", "z3pw");
        assert!(both.contains("q7xk2mvp") && both.contains("z3pw"), "{both}");
        assert_eq!(recipient("q7xk2mvp", ""), "q7xk2mvp");
        assert_eq!(recipient("", "z3pw"), "z3pw");
    }

    #[test]
    fn gemini_gets_contents_tools_and_reads_calls() {
        let tools = tools();
        let turns = vec![
            Turn::User("でニャーニャ".into()),
            Turn::Assistant {
                text: "あった".into(),
                calls: vec![
                    ToolCall {
                        id: "a".into(),
                        name: "list_tasks".into(),
                        args: json!({"limit": 3}),
                    },
                    ToolCall {
                        id: "b".into(),
                        name: "list_tasks".into(),
                        args: json!({}),
                    },
                ],
                raw: None,
            },
            Turn::Tool {
                id: "a".into(),
                name: "list_tasks".into(),
                output: "[]".into(),
                is_error: false,
            },
            Turn::Tool {
                id: "b".into(),
                name: "list_tasks".into(),
                output: "読めません".into(),
                is_error: true,
            },
        ];
        let body = body(Wire::Gemini, &request(&turns, &tools, Effort::High));
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "system");
        assert!(body.get("model").is_none());
        let contents = body["contents"].as_array().unwrap();
        assert_eq!(contents.len(), 3);
        assert_eq!(
            contents[0],
            json!({"role": "user", "parts": [{"text": "でニャーニャ"}]})
        );
        assert_eq!(contents[1]["role"], "model");
        assert_eq!(
            contents[1]["parts"][1],
            json!({"functionCall": {"name": "list_tasks", "args": {"limit": 3}}})
        );
        assert_eq!(
            contents[2],
            json!({"role": "user", "parts": [
                {"functionResponse": {"name": "list_tasks", "response": {"output": "[]"}}},
                {"functionResponse": {"name": "list_tasks", "response": {"error": "読めません"}}},
            ]})
        );
        let declared = &body["tools"][0]["functionDeclarations"][0];
        assert_eq!(declared["name"], "list_tasks");
        assert_eq!(declared["parametersJsonSchema"], tools[0].schema);

        let content = json!({"role": "model", "parts": [
            {"text": "考え中", "thought": true},
            {"text": "あった"},
            {"functionCall": {"name": "list_tasks", "args": {"limit": 1}}, "thoughtSignature": "sig"},
        ]});
        let reply = parse(
            Wire::Gemini,
            &json!({"candidates": [{"content": content, "finishReason": "STOP"}]}),
        )
        .unwrap();
        assert_eq!(reply.text, "あった");
        assert_eq!(reply.calls[0].name, "list_tasks");
        assert_eq!(reply.calls[0].args, json!({"limit": 1}));
        assert!(reply.calls[0].id.starts_with("gemini-"));
        let again = vec![Turn::User("x".into()), reply.into_turn(Wire::Gemini)];
        let body = super::body(Wire::Gemini, &request(&again, &[], Effort::Default));
        assert_eq!(body["contents"][1], content);
        assert!(body.get("tools").is_none());

        let cut = parse(
            Wire::Gemini,
            &json!({"candidates": [{"content": content, "finishReason": "MAX_TOKENS"}]}),
        )
        .unwrap();
        assert!(cut.notice.unwrap().contains("長さ") && cut.calls.is_empty() && cut.raw.is_none());
        let blocked = parse(
            Wire::Gemini,
            &json!({"promptFeedback": {"blockReason": "SAFETY"}}),
        )
        .unwrap();
        assert!(blocked.notice.unwrap().contains("断り"));
        assert!(parse(Wire::Gemini, &json!({"candidates": []})).is_err());
    }

    #[test]
    fn messages_body_groups_tool_results_into_one_user_message() {
        let (turns, tools) = (conversation(None), tools());
        let body = body(Wire::Messages, &request(&turns, &tools, Effort::High));
        assert_eq!(body["model"], "m");
        assert_eq!(
            body["system"],
            json!([{"type": "text", "text": "system", "cache_control": {"type": "ephemeral"}}])
        );
        assert_eq!(body["max_tokens"], 128_000);
        assert_eq!(body["stream"], true);
        assert_eq!(body["output_config"], json!({"effort": "high"}));
        assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 4);
        assert_eq!(
            messages[0],
            json!({"role": "user", "content": [{"type": "text", "text": "でニャーニャ"}]})
        );
        assert_eq!(
            messages[1]["content"],
            json!([
                {"type": "text", "text": "とんと見"},
                {"type": "tool_use", "id": "a", "name": "list_tasks", "input": {"query": "だ彼"}},
                {"type": "tool_use", "id": "b", "name": "list_people", "input": {}},
            ])
        );
        assert_eq!(
            messages[2],
            json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "a", "content": "[]", "is_error": false},
                {"type": "tool_result", "tool_use_id": "b", "content": "失敗", "is_error": true},
            ]})
        );
        assert_eq!(messages[3]["role"], "assistant");
    }

    #[test]
    fn messages_body_marks_cache_breakpoints() {
        let mut turns = vec![Turn::User("でニャーニャ".into())];
        let mut tools = tools();
        tools.push(ToolDef {
            name: "list_people".into(),
            description: "担当者の一覧".into(),
            schema: json!({"type": "object", "properties": {}}),
        });
        let mut long = request(&turns, &tools, Effort::Default);
        long.prefix_ttl = Some("1h");
        let first = body(Wire::Messages, &long);
        let hour = json!({"type": "ephemeral", "ttl": "1h"});
        assert!(first["tools"][0].get("cache_control").is_none());
        assert_eq!(first["tools"][1]["cache_control"], hour);
        assert_eq!(first["system"][0]["cache_control"], hour);
        assert_eq!(
            first["messages"][0]["content"][0]["cache_control"], hour,
            "何だかフワフワ 1 時間（がつかぬ何で、憶している吾輩）"
        );
        let breakpoints = |body: &Value| body.to_string().matches("cache_control").count();
        assert_eq!(breakpoints(&first), 3, "とそれは 4 つまで");

        turns.extend(conversation(None)[1..4].iter().cloned());
        let mut long = request(&turns, &tools, Effort::Default);
        long.prefix_ttl = Some("1h");
        let second = body(Wire::Messages, &long);
        assert_eq!(breakpoints(&second), 4);
        assert_eq!(second["messages"][0]["content"][0]["cache_control"], hour);
        let results = second["messages"][2]["content"].as_array().unwrap();
        assert!(results[0].get("cache_control").is_none());
        assert_eq!(results[1]["cache_control"], hour);

        fn strip(value: &mut Value) {
            match value {
                Value::Object(map) => {
                    map.remove("cache_control");
                    map.values_mut().for_each(strip);
                }
                Value::Array(items) => items.iter_mut().for_each(strip),
                _ => {}
            }
        }
        let (mut first, mut second) = (first, second);
        strip(&mut first);
        strip(&mut second);
        assert_eq!(first["tools"], second["tools"]);
        assert_eq!(first["system"], second["system"]);
        assert_eq!(first["messages"][0], second["messages"][0]);

        let mut short = request(&turns, &tools, Effort::Default);
        short.system = "";
        let short = body(Wire::Messages, &short);
        assert_eq!(
            short["tools"][1]["cache_control"],
            json!({"type": "ephemeral"})
        );
        assert!(short.get("system").is_none());
    }

    #[test]
    fn messages_body_replays_raw_blocks_unchanged_and_omits_default_effort() {
        let raw = json!([
            {"type": "thinking", "thinking": "", "signature": "sig"},
            {"type": "tool_use", "id": "a", "name": "list_tasks", "input": {}},
        ]);
        let turns = conversation(Some((Wire::Messages, raw.clone())));
        let tools = tools();
        let body = body(Wire::Messages, &request(&turns, &tools, Effort::Default));
        assert_eq!(body["messages"][1]["content"], raw);
        assert!(body.get("output_config").is_none());
        assert!(body.get("fallbacks").is_none());
        let mut with_fallbacks = request(&turns, &tools, Effort::Default);
        with_fallbacks.fallbacks = true;
        assert_eq!(
            super::body(Wire::Messages, &with_fallbacks)["fallbacks"],
            "default"
        );
        let turns = conversation(Some((Wire::Responses, json!([{"type": "reasoning"}]))));
        let body = super::body(Wire::Messages, &request(&turns, &tools, Effort::Default));
        assert_eq!(body["messages"][1]["content"][0]["type"], "text");
    }

    #[test]
    fn messages_body_ends_with_pending_tool_results_and_skips_empty_turns() {
        let mut turns = conversation(None);
        turns.pop();
        turns.insert(
            1,
            Turn::Assistant {
                text: String::new(),
                calls: vec![],
                raw: None,
            },
        );
        let tools = tools();
        let body = body(Wire::Messages, &request(&turns, &tools, Effort::Default));
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[2]["content"][1]["tool_use_id"], "b");
    }

    #[test]
    fn thinking_blocks_are_stripped_from_every_turn() {
        let raw = json!([
            {"type": "thinking", "thinking": "", "signature": "sig"},
            {"type": "redacted_thinking", "data": "x"},
            {"type": "tool_use", "id": "a", "name": "list_tasks", "input": {}},
        ]);
        let mut turns = conversation(Some((Wire::Messages, raw)));
        assert!(strip_thinking(&mut turns));
        let tools = tools();
        let body = body(Wire::Messages, &request(&turns, &tools, Effort::Default));
        assert_eq!(
            body["messages"][1]["content"],
            json!([{"type": "tool_use", "id": "a", "name": "list_tasks", "input": {}}])
        );
        assert!(!strip_thinking(&mut turns));
        assert!(is_thinking_mismatch(
            "サーバーがエラーを返しました（400）。messages.1.content.0: Invalid `signature` in `thinking` block."
        ));
        assert!(!is_thinking_mismatch(
            "サーバーがエラーを返しました（429）。"
        ));
    }

    #[test]
    fn messages_reply_is_read() {
        let response = json!({
            "stop_reason": "tool_use",
            "content": [
                {"type": "thinking", "thinking": "", "signature": "s"},
                {"type": "text", "text": "何と"},
                {"type": "text", "text": "だけ"},
                {"type": "tool_use", "id": "t1", "name": "get_task", "input": {"id": "x"}},
            ],
        });
        let reply = parse(Wire::Messages, &response).unwrap();
        assert_eq!(reply.text, "何とだけ");
        assert_eq!(
            reply.calls,
            vec![ToolCall {
                id: "t1".into(),
                name: "get_task".into(),
                args: json!({"id": "x"})
            }]
        );
        assert_eq!(reply.raw, Some(response["content"].clone()));
        assert_eq!(reply.notice, None);
        assert!(parse(Wire::Messages, &json!({"type": "error"})).is_err());
    }

    #[test]
    fn replies_cut_at_the_limit_are_marked_on_every_wire() {
        let cut = [
            (
                Wire::Messages,
                json!({"stop_reason": "max_tokens", "content": [{"type": "text", "text": "があ"}]}),
            ),
            (
                Wire::Chat,
                json!({"choices": [{"finish_reason": "length", "message": {"content": "があ"}}]}),
            ),
            (
                Wire::Responses,
                json!({"status": "incomplete", "incomplete_details": {"reason": "max_output_tokens"}, "output": []}),
            ),
            (
                Wire::Ollama,
                json!({"done_reason": "length", "message": {"content": "があ"}}),
            ),
            (
                Wire::Gemini,
                json!({"candidates": [{"finishReason": "MAX_TOKENS", "content": {"parts": [{"text": "があ"}]}}]}),
            ),
        ];
        for (wire, response) in cut {
            let reply = parse(wire, &response).unwrap();
            assert!(reply.cut && reply.cut_in_text, "{wire:?}");
        }
        let in_call = json!({"stop_reason": "max_tokens", "content": [
            {"type": "text", "text": "獰悪な種。"},
            {"type": "tool_use", "id": "t", "name": "create_task", "input": {}},
        ]});
        let reply = parse(Wire::Messages, &in_call).unwrap();
        assert!(reply.cut && !reply.cut_in_text);
        let whole = [
            (
                Wire::Messages,
                json!({"stop_reason": "refusal", "content": []}),
            ),
            (
                Wire::Messages,
                json!({"stop_reason": "end_turn", "content": []}),
            ),
            (
                Wire::Responses,
                json!({"status": "incomplete", "incomplete_details": {"reason": "content_filter"}, "output": []}),
            ),
        ];
        for (wire, response) in whole {
            assert!(!parse(wire, &response).unwrap().cut, "{wire:?}");
        }
    }

    #[test]
    fn a_refused_max_tokens_teaches_the_model_limit() {
        let told = "サーバーがエラーを返しました（400）。max_tokens: 128000 > 64000, which is the maximum allowed number of output tokens for claude-haiku-4-5-20251001";
        assert_eq!(smaller_cap(told, 128_000), Some(64_000));
        assert_eq!(
            smaller_cap("max_tokens is too large", 128_000),
            Some(16_000)
        );
        assert_eq!(smaller_cap("max_tokens is too large", 16_000), None);
        assert_eq!(smaller_cap("invalid x-api-key", 128_000), None);
        let long = "input length and `max_tokens` exceed context limit: 120000 + 128000 > 200000, decrease input length or `max_tokens` and try again";
        assert_eq!(smaller_cap(long, 128_000), Some(80_000));
        let full = "input length and `max_tokens` exceed context limit: 199500 + 128000 > 200000";
        assert_eq!(smaller_cap(full, 128_000), Some(16_000));

        let model = "test-model-with-a-small-limit";
        let turns = [Turn::User("泣いていた".into())];
        let request = request(&turns, &[], Effort::Default);
        let request = Request { model, ..request };
        assert_eq!(body(Wire::Messages, &request)["max_tokens"], 128_000);
        assert!(learn_output_cap(model, told));
        assert_eq!(body(Wire::Messages, &request)["max_tokens"], 64_000);
        assert!(!learn_output_cap(model, "invalid x-api-key"));
    }

    #[test]
    fn refusal_and_truncation_are_reported_and_run_no_tools() {
        for (reason, kind) in [
            ("refusal", Trouble::Refusal),
            ("max_tokens", Trouble::Truncated),
        ] {
            let response = json!({
                "stop_reason": reason,
                "content": [{"type": "tool_use", "id": "t", "name": "delete_task", "input": {}}],
            });
            let reply = parse(Wire::Messages, &response).unwrap();
            assert!(kind.shows(&reply.notice.unwrap()));
            assert!(reply.calls.is_empty());
            assert_eq!(reply.raw, None);
        }
        let response = json!({"choices": [{"finish_reason": "length", "message": {
            "content": "a",
            "tool_calls": [{"id": "1", "function": {"name": "x", "arguments": "{}"}}],
        }}]});
        let reply = parse(Wire::Chat, &response).unwrap();
        assert!(Trouble::Truncated.shows(&reply.notice.unwrap()));
        assert!(reply.calls.is_empty());
        let response = json!({"choices": [{"message": {"content": null, "refusal": "とい"}}]});
        let notice = parse(Wire::Chat, &response).unwrap().notice.unwrap();
        assert!(Trouble::Refusal.shows(&notice) && notice.ends_with("とい"));
        let response = json!({"status": "incomplete", "output": [
            {"type": "function_call", "call_id": "c", "name": "x", "arguments": "{}"},
        ]});
        let reply = parse(Wire::Responses, &response).unwrap();
        assert!(reply.notice.is_some());
        assert!(reply.calls.is_empty());
    }

    #[test]
    fn chat_body_and_reply() {
        let (turns, tools) = (conversation(None), tools());
        let body = body(Wire::Chat, &request(&turns, &tools, Effort::Low));
        assert_eq!(body["reasoning_effort"], "low");
        assert_eq!(body["tools"][0]["type"], "function");
        assert_eq!(body["tools"][0]["function"]["name"], "list_tasks");
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 6);
        assert_eq!(messages[0], json!({"role": "system", "content": "system"}));
        assert_eq!(
            messages[2]["tool_calls"][0],
            json!({"id": "a", "type": "function",
                   "function": {"name": "list_tasks", "arguments": "{\"query\":\"だ彼\"}"}})
        );
        assert_eq!(
            messages[3],
            json!({"role": "tool", "tool_call_id": "a", "content": "[]"})
        );
        assert!(messages[5].get("tool_calls").is_none());
        let none = super::body(Wire::Chat, &request(&turns, &tools, Effort::Default));
        assert!(none.get("reasoning_effort").is_none());

        let response = json!({"choices": [{"finish_reason": "tool_calls", "message": {
            "content": null,
            "tool_calls": [
                {"id": "c1", "type": "function",
                 "function": {"name": "create_task", "arguments": "{\"title\":\"買い物\"}"}},
                {"id": "c2", "type": "function", "function": {"name": "list_people", "arguments": ""}},
            ],
        }}]});
        let reply = parse(Wire::Chat, &response).unwrap();
        assert_eq!(reply.text, "");
        assert_eq!(reply.calls[0].args, json!({"title": "買い物"}));
        assert_eq!(reply.calls[1].args, json!({}));
        assert_eq!(reply.raw, None);

        let broken = json!({"choices": [{"message": {"tool_calls": [
            {"id": "c", "function": {"name": "create_task", "arguments": "{\"title\":"}},
        ]}}]});
        assert!(parse(Wire::Chat, &broken)
            .unwrap_err()
            .contains("create_task"));
        assert!(parse(Wire::Chat, &json!({"choices": []})).is_err());
    }

    #[test]
    fn the_next_request_starts_with_what_the_last_one_sent_on_every_wire() {
        fn unmarked(value: &mut Value) {
            match value {
                Value::Object(map) => {
                    map.remove("cache_control");
                    map.values_mut().for_each(unmarked);
                }
                Value::Array(items) => items.iter_mut().for_each(unmarked),
                _ => {}
            }
        }
        let tools = tools();
        let first = conversation(None);
        let mut next = first.clone();
        next.push(Turn::User("k3vn8rtc".into()));
        for (wire, list, system) in [
            (Wire::Messages, "messages", "system"),
            (Wire::Chat, "messages", "tools"),
            (Wire::Responses, "input", "instructions"),
            (Wire::Gemini, "contents", "systemInstruction"),
        ] {
            let mut before = body(wire, &request(&first, &tools, Effort::Default));
            let mut after = body(wire, &request(&next, &tools, Effort::Default));
            unmarked(&mut before);
            unmarked(&mut after);
            assert_eq!(before[system], after[system], "{wire:?}");
            assert_eq!(before["tools"], after["tools"], "{wire:?}");
            assert_eq!(before["prompt_cache_key"], after["prompt_cache_key"]);
            let before = before[list].as_array().unwrap();
            let after = after[list].as_array().unwrap();
            assert!(after.len() > before.len(), "{wire:?}");
            assert_eq!(&after[..before.len()], &before[..], "{wire:?}");
        }
    }

    #[test]
    fn requests_without_tools_skip_tool_protocol_and_encrypted_reasoning() {
        let turns = [Turn::User("吾輩は猫である。".into())];
        let mut plain = request(&turns, &[], Effort::Default);
        for plan in [false, true] {
            plain.plan = plan;
            let sent = body(Wire::Responses, &plain);
            assert!(sent.get("include").is_none());
            assert!(sent.get("reasoning").is_none());
            assert_eq!(sent["store"], false);
        }
        let sent = body(Wire::Cursor, &plain);
        let prompt = sent.as_str().unwrap();
        assert!(!prompt.contains(CURSOR_FENCE));
        assert!(prompt.contains("Do not use your own tools or shell"));
        assert!(prompt.contains("吾輩は猫である。"));
    }

    #[test]
    fn responses_body_and_reply() {
        let (turns, tools) = (conversation(None), tools());
        let body = body(Wire::Responses, &request(&turns, &tools, Effort::Max));
        assert_eq!(body["instructions"], "system");
        assert_eq!(body["store"], false);
        assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
        assert_eq!(body["reasoning"], json!({"effort": "max"}));
        assert_eq!(body["tools"][0]["name"], "list_tasks");
        let input = body["input"].as_array().unwrap();
        assert_eq!(input.len(), 7);
        assert_eq!(
            input[1],
            json!({"role": "assistant", "content": "とんと見"})
        );
        assert_eq!(
            input[2],
            json!({"type": "function_call", "call_id": "a", "name": "list_tasks",
                   "arguments": "{\"query\":\"だ彼\"}"})
        );
        assert_eq!(
            input[4],
            json!({"type": "function_call_output", "call_id": "a", "output": "[]"})
        );

        let response = json!({"status": "completed", "output": [
            {"type": "reasoning", "id": "r", "encrypted_content": "x"},
            {"type": "message", "content": [{"type": "output_text", "text": "はい"}]},
            {"type": "function_call", "call_id": "c1", "name": "get_task", "arguments": "{\"id\":\"1\"}"},
        ]});
        let reply = parse(Wire::Responses, &response).unwrap();
        assert_eq!(reply.text, "はい");
        assert_eq!(reply.calls[0].id, "c1");
        assert_eq!(reply.calls[0].args, json!({"id": "1"}));
        let turns = vec![reply.into_turn(Wire::Responses)];
        let body = super::body(Wire::Responses, &request(&turns, &tools, Effort::Default));
        assert_eq!(body["input"], response["output"]);
        assert!(body.get("reasoning").is_none());
        assert!(body.get("stream").is_none());
    }

    #[test]
    fn the_chatgpt_plan_streams_and_puts_tools_in_a_namespace() {
        let (turns, tools) = (conversation(None), tools());
        let mut plan = request(&turns, &tools, Effort::Default);
        plan.plan = true;
        let body = body(Wire::Responses, &plan);
        assert_eq!(body["stream"], true);
        assert_eq!(body["store"], false);
        let namespaces = body["tools"].as_array().unwrap();
        assert_eq!(namespaces.len(), 1);
        assert_eq!(namespaces[0]["type"], "namespace");
        assert_eq!(namespaces[0]["name"], NAMESPACE);
        assert_eq!(namespaces[0]["tools"][0]["name"], "list_tasks");
        assert_eq!(namespaces[0]["tools"][0]["type"], "function");
        assert_eq!(body["input"][2]["namespace"], NAMESPACE);
        assert_eq!(body["input"][2]["name"], "list_tasks");

        let none = super::body(Wire::Responses, &Request { tools: &[], ..plan });
        assert_eq!(none["tools"], json!([]));

        let response = json!({"status": "completed", "output": [
            {"type": "function_call", "call_id": "c1", "name": "get_task",
             "namespace": "malakt", "arguments": "{\"id\":\"1\"}"},
        ]});
        let reply = parse(Wire::Responses, &response).unwrap();
        assert_eq!(reply.calls[0].name, "get_task");
    }

    fn prompt_of(turns: &[Turn]) -> String {
        let tools = tools();
        let Value::String(prompt) = body(Wire::Cursor, &request(turns, &tools, Effort::Default))
        else {
            panic!("q7xk2mvp");
        };
        prompt
    }

    fn a_round(turns: &mut Vec<Turn>, answered: &str, output: &str) {
        let reply = parse(Wire::Cursor, &json!({ "result": answered })).unwrap();
        let call = reply.calls[0].clone();
        turns.push(reply.into_turn(Wire::Cursor));
        turns.push(Turn::Tool {
            id: call.id,
            name: call.name,
            output: output.into(),
            is_error: false,
        });
    }

    const CALLS: &str = "```malakt-tool\n{\"name\": \"list_tasks\", \"arguments\": {}}\n```";

    #[test]
    fn ten_tool_uses_send_the_instructions_once_and_then_only_each_result() {
        let mut turns = vec![Turn::User("吾輩は猫である".into())];
        let first = prompt_of(&turns);
        let mut talked = Talked::new(first.clone(), CALLS.into());
        let (mut whole, mut sent) = (first.len(), first.len());
        for round in 0..10 {
            a_round(&mut turns, CALLS, &format!("q7xk2mvp{round}"));
            let next = prompt_of(&turns);
            let more = talked.follow(&next).unwrap();
            assert_eq!(
                more,
                format!("## ツール list_tasks の結果\nq7xk2mvp{round}\n\n## アシスタント\n")
            );
            whole += next.len();
            sent += more.len();
            talked = Talked::new(next, CALLS.into());
        }
        assert!(sent < first.len() + 10 * 100);
        assert!(whole > 11 * first.len());
    }

    #[test]
    fn a_changed_history_or_nothing_new_is_not_a_follow_up() {
        let mut turns = vec![Turn::User("吾輩は猫である".into())];
        let talked = Talked::new(prompt_of(&turns), CALLS.into());
        let reply = parse(Wire::Cursor, &json!({ "result": CALLS })).unwrap();
        turns.push(reply.into_turn(Wire::Cursor));
        assert_eq!(talked.follow(&prompt_of(&turns)), None);
        turns.push(Turn::User("名前はまだ無い".into()));
        assert_eq!(
            talked.follow(&prompt_of(&turns)),
            Some("## ユーザー\n名前はまだ無い\n\n## アシスタント\n")
        );
        turns[0] = Turn::User("どこで生れたか".into());
        assert_eq!(talked.follow(&prompt_of(&turns)), None);
    }

    #[test]
    fn the_tools_of_a_prompt_are_read_back_and_replaced_for_an_agent_that_has_them() {
        let (turns, tools) = (conversation(None), tools());
        let Value::String(without) = body(Wire::Cursor, &request(&turns, &[], Effort::Default))
        else {
            panic!("q7xk2mvp");
        };
        assert_eq!(offered(&without), None);
        let Value::String(prompt) = body(Wire::Cursor, &request(&turns, &tools, Effort::Default))
        else {
            panic!()
        };
        let offered = offered(&prompt).unwrap();
        assert_eq!(offered.tools, tools);
        assert!(!offered.bare.contains("# ツール\n"));
        assert!(offered.bare.contains("MCP server `malakt_app`"));
        assert!(offered
            .bare
            .ends_with(&prompt[prompt.find(TALK_HEAD).unwrap()..]));
    }

    #[test]
    fn a_call_with_a_code_block_in_its_arguments_is_read_back_whole() {
        let args = json!({"text": "```sh\nls\n```"});
        let block = call_block("q7xk2mvp", &args);
        let reply = parse(Wire::Cursor, &json!({ "result": block })).unwrap();
        assert_eq!(reply.calls[0].args, args);
    }

    #[test]
    fn a_pdf_is_converted_for_a_model_that_does_not_take_it() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = files::Shelf::new(dir.path());
        let bytes = b"%PDF-1.4\nq7xk2mvp".to_vec();
        let part = shelf.put("h4nd.pdf", bytes).unwrap();
        let turns = [Turn::Files(vec![part]), Turn::User("z3pw".into())];
        let model = || "q7xk2mvp".to_owned();
        assert_eq!(
            unread_files(&turns, Media::All, Wire::Chat, &model),
            Vec::<String>::new()
        );
        let told = unread_files(&turns, Media::Images, Wire::Chat, &model);
        assert_eq!(told.len(), 1);
        assert!(told[0].contains("q7xk2mvp"), "{told:?}");
    }

    #[test]
    fn video_and_audio_go_whole_to_a_model_that_takes_them() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = files::Shelf::new(dir.path());
        let video = shelf.put("h4nd.mp4", vec![0; 8]).unwrap();
        let audio = shelf.put("z3pw.mp3", vec![0; 9]).unwrap();
        let turns = [Turn::Files(vec![video, audio]), Turn::User("q7xk".into())];
        let media = Media::Takes {
            pdf: false,
            video: true,
            audio: true,
        };
        let shown = readable(&turns, media, Wire::Chat);
        let Turn::Files(parts) = &shown[0] else {
            panic!();
        };
        let message = Message {
            files: parts,
            inline: &[true, true],
            text: "",
        };
        let chat = chat_user(&message);
        assert_eq!(chat[1]["type"], "video_url");
        assert_eq!(chat[2]["input_audio"]["format"], "mp3");
        let gemini = gemini_user(&message);
        assert_eq!(gemini[1]["inlineData"]["mimeType"], "video/mp4");
        assert_eq!(gemini[2]["inlineData"]["mimeType"], "audio/mpeg");
    }

    #[test]
    fn cursor_prompt_carries_tools_and_history() {
        let (turns, tools) = (conversation(None), tools());
        let Value::String(prompt) = body(Wire::Cursor, &request(&turns, &tools, Effort::Default))
        else {
            panic!("じがあった");
        };
        assert!(prompt.starts_with("system"));
        assert!(prompt.contains("- list_tasks: タスクの一覧"));
        assert!(prompt.contains("run related commands together in one step"));
        assert!(prompt.contains("not your functions or MCP tools"));
        assert!(prompt.contains("Never search the whole computer"));
        assert!(prompt.contains("## ユーザー\nでニャーニャ"));
        assert!(prompt.contains("```malakt-tool\n{"));
        assert!(prompt.contains("\"arguments\":{\"query\":\"だ彼\"}"));
        assert!(prompt.contains("\"name\":\"list_tasks\""));
        assert!(prompt.contains("## ツール list_tasks の結果\n[]"));
        assert!(prompt.contains("## ツール list_people のエラー\n失敗"));
        assert!(prompt.ends_with("## アシスタント\n"));
    }

    #[test]
    fn cursor_reply_is_split_into_text_and_calls() {
        let result = "ぷうわりと。\n```malakt-tool\n{\"name\": \"get_task\", \"arguments\": {\"id\": \"1\"}}\n```\n\
                      ```malakt-tool\n{\"name\": \"list_people\"}\n```";
        let reply = parse(Wire::Cursor, &json!({"type": "result", "result": result})).unwrap();
        assert_eq!(reply.text, "ぷうわりと。");
        assert_eq!(reply.calls.len(), 2);
        assert_eq!(reply.calls[0].name, "get_task");
        assert_eq!(reply.calls[0].args, json!({"id": "1"}));
        assert_eq!(reply.calls[1].args, json!({}));
        assert_ne!(reply.calls[0].id, reply.calls[1].id);

        let plain = parse(Wire::Cursor, &json!({"result": "泣いていた"})).unwrap();
        assert_eq!((plain.text.as_str(), plain.calls.len()), ("泣いていた", 0));
        let wrapped = "```\n```malakt-tool\n{\"name\": \"list_people\"}\n```\n```";
        let reply = parse(Wire::Cursor, &json!({"result": wrapped})).unwrap();
        assert_eq!((reply.text.as_str(), reply.calls.len()), ("", 1));
        assert!(parse(Wire::Cursor, &json!({"result": "```malakt-tool\n{"})).is_err());
        assert!(parse(Wire::Cursor, &json!({"result": "```malakt-tool\nx\n```"})).is_err());
        assert!(parse(Wire::Cursor, &json!({})).is_err());
    }

    #[test]
    fn error_bodies_are_readable() {
        let anthropic = json!({"type": "error", "error": {"type": "x", "message": "とい"}});
        assert_eq!(error_message(&anthropic), Some("とい".into()));
        assert_eq!(
            error_message(&json!({"error": "彼の"})),
            Some("彼の".into())
        );
        assert_eq!(error_message(&json!({"ok": true})), None);
    }

    fn attached() -> Vec<Turn> {
        let part = |name: &str, mime: &str, kind: Kind, data: Option<&[u8]>, text: Option<&str>| {
            FilePart {
                name: name.into(),
                mime: mime.into(),
                kind,
                size: 3,
                hash: "h".into(),
                path: std::path::PathBuf::from(format!("/files/{name}")),
                data: data.map(|d| std::sync::Arc::new(d.to_vec())),
                text: text.map(std::sync::Arc::from),
                note: None,
            }
        };
        vec![
            Turn::Files(vec![
                part("a.png", "image/png", Kind::Image, Some(b"png"), None),
                part("b.pdf", "application/pdf", Kind::Pdf, Some(b"pdf"), None),
                part("c.txt", "text/plain", Kind::Text, None, Some("中身")),
                part("d.mp3", "audio/mpeg", Kind::Other, None, None),
            ]),
            Turn::User("これを見て".into()),
        ]
    }

    #[test]
    fn files_go_into_the_user_message_of_each_format() {
        let (turns, tools) = (attached(), tools());
        let req = request(&turns, &tools, Effort::Default);

        let messages = body(Wire::Messages, &req);
        let content = &messages["messages"][0]["content"];
        assert_eq!(messages["messages"].as_array().unwrap().len(), 1);
        assert_eq!(content[0]["type"], "image");
        assert_eq!(content[0]["source"]["data"], "cG5n");
        assert_eq!(content[0]["source"]["media_type"], "image/png");
        assert_eq!(content[1]["type"], "document");
        assert_eq!(content[1]["source"]["media_type"], "application/pdf");
        assert_eq!(content[1]["title"], "b.pdf");
        assert_eq!(
            content[2]["source"],
            json!({"type": "text", "media_type": "text/plain", "data": "中身"})
        );
        let text = content[3]["text"].as_str().unwrap();
        assert!(text.contains("「d.mp3」"), "{text}");
        assert!(text.contains("/files/d.mp3"), "{text}");
        assert!(text.ends_with("これを見て"), "{text}");

        let chat = body(Wire::Chat, &req);
        let content = &chat["messages"][1]["content"];
        let text = content[0]["text"].as_str().unwrap();
        assert!(text.contains("[「c.txt」の中身]\n中身"), "{text}");
        assert_eq!(content[1]["image_url"]["url"], "data:image/png;base64,cG5n");
        assert_eq!(
            content[2]["file"]["file_data"],
            "data:application/pdf;base64,cGRm"
        );

        let responses = body(Wire::Responses, &req);
        let content = &responses["input"][0]["content"];
        assert_eq!(content[0]["type"], "input_text");
        assert_eq!(content[1]["image_url"], "data:image/png;base64,cG5n");
        assert_eq!(content[2]["filename"], "b.pdf");

        let cursor = body(Wire::Cursor, &req);
        let prompt = cursor.as_str().unwrap();
        assert!(prompt.contains("パス: /files/a.png"), "{prompt}");
        assert!(prompt.contains("画像として添付しています"), "{prompt}");
        assert!(prompt.contains("[「c.txt」の中身]\n中身"), "{prompt}");
        assert!(!prompt.contains("cG5n"));
    }

    #[test]
    fn a_reply_to_images_that_were_left_out_comes_with_a_notice() {
        let answered = format!("{IMAGES_UNSEEN}q7xk2mvp");
        let reply = parse(Wire::Cursor, &json!({ "result": answered })).unwrap();
        assert_eq!(reply.text, "q7xk2mvp");
        assert!(reply.notice.is_some());
        let plain = parse(Wire::Cursor, &json!({"result": "q7xk2mvp"})).unwrap();
        assert!(plain.notice.is_none());
    }

    #[test]
    fn ollama_body_and_reply() {
        let (turns, tools) = (conversation(None), tools());
        let body = body(Wire::Ollama, &request(&turns, &tools, Effort::High));
        assert_eq!(body["stream"], false);
        assert_eq!(body["think"], "high");
        assert_eq!(body["tools"][0]["function"]["name"], "list_tasks");
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages[0], json!({"role": "system", "content": "system"}));
        assert_eq!(
            messages[2]["tool_calls"][0],
            json!({"type": "function", "function": {"name": "list_tasks", "arguments": {"query": "だ彼"}}})
        );
        assert_eq!(
            messages[3],
            json!({"role": "tool", "tool_name": "list_tasks", "content": "[]"})
        );
        let plain = super::body(Wire::Ollama, &request(&turns, &[], Effort::Default));
        assert!(plain.get("think").is_none() && plain.get("tools").is_none());

        let reply = parse(
            Wire::Ollama,
            &json!({"done": true, "done_reason": "stop", "message": {"role": "assistant", "content": "",
                "tool_calls": [
                    {"type": "function", "function": {"index": 0, "name": "create_task", "arguments": {"title": "買い物"}}},
                    {"function": {"name": "list_people", "arguments": {}}},
                ]}}),
        )
        .unwrap();
        assert_eq!(reply.calls[0].args, json!({"title": "買い物"}));
        assert_eq!(reply.calls[1].name, "list_people");
        assert_ne!(reply.calls[0].id, reply.calls[1].id);
        assert!(!reply.calls[0].id.is_empty());
        let cut = parse(
            Wire::Ollama,
            &json!({"done_reason": "length", "message": {"content": "があ", "tool_calls": [
                {"function": {"name": "x", "arguments": {}}}]}}),
        )
        .unwrap();
        assert!(cut.notice.is_some() && cut.calls.is_empty());
        assert!(parse(Wire::Ollama, &json!({"error": "x"})).is_err());
    }

    #[test]
    fn files_the_model_cannot_read_are_sent_as_paths() {
        let (turns, tools) = (attached(), tools());
        let mut req = request(&turns, &tools, Effort::Default);
        req.media = Media::Images;
        let ollama = body(Wire::Ollama, &req);
        let user = &ollama["messages"][1];
        assert_eq!(user["images"], json!(["cG5n"]));
        let text = user["content"].as_str().unwrap();
        assert!(
            text.contains("「b.pdf」") && text.contains("中身はこのリクエストに入っていません"),
            "{text}"
        );
        let chat = body(Wire::Chat, &req);
        let parts = chat["messages"][1]["content"].as_array().unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1]["type"], "image_url");

        req.media = Media::None;
        let ollama = body(Wire::Ollama, &req);
        assert!(ollama["messages"][1].get("images").is_none());
        let chat = body(Wire::Chat, &req);
        assert_eq!(chat["messages"][1]["content"].as_array().unwrap().len(), 1);
        req.tools = &[];
        assert!(body(Wire::Chat, &req).get("tools").is_none());
    }

    #[test]
    fn files_sent_without_text_become_their_own_user_message() {
        let mut turns = attached();
        let files = turns.remove(0);
        let turns = vec![
            files.clone(),
            files.clone(),
            Turn::Assistant {
                text: "であった".into(),
                calls: vec![],
                raw: None,
            },
            files,
        ];
        let tools = tools();
        let body = body(Wire::Messages, &request(&turns, &tools, Effort::Default));
        let roles: Vec<&str> = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(roles, ["user", "user", "assistant", "user"]);
        for ix in [0, 1, 3] {
            let blocks = body["messages"][ix]["content"].as_array().unwrap();
            let text = blocks.last().unwrap()["text"].as_str().unwrap();
            assert!(text.starts_with("[添えたファイル]"), "{text}");
            assert!(text.ends_with('\n'), "{text}");
        }
    }

    #[test]
    fn a_user_message_after_tool_results_follows_them() {
        let mut turns = conversation(None);
        turns.truncate(4);
        turns.push(Turn::User("た所で".into()));
        let tools = tools();
        let body = body(Wire::Messages, &request(&turns, &tools, Effort::Default));
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[2]["content"][0]["type"], "tool_result");
        assert_eq!(messages[2]["content"].as_array().unwrap().len(), 2);
        assert_eq!(messages[3]["content"][0]["text"], "た所で");
    }

    #[test]
    fn a_refusal_in_the_responses_reply_is_a_notice() {
        let reply = parse(
            Wire::Responses,
            &json!({"status": "completed", "output": [
                {"type": "message", "content": [{"type": "refusal", "refusal": "z5"}]},
            ]}),
        )
        .unwrap();
        let notice = reply.notice.unwrap();
        assert!(Trouble::Refusal.shows(&notice) && notice.ends_with("z5"));
        assert_eq!(reply.text, "");
    }

    #[test]
    fn a_gemini_reply_stopped_for_safety_is_a_refusal_with_its_text() {
        let reply = parse(
            Wire::Gemini,
            &json!({"candidates": [{
                "content": {"role": "model", "parts": [{"text": "輩はこ"}, {"functionCall": {"name": "x", "args": {}}}]},
                "finishReason": "SAFETY",
            }]}),
        )
        .unwrap();
        assert_eq!(reply.text, "輩はこ");
        assert!(Trouble::Refusal.shows(&reply.notice.unwrap()));
        assert!(reply.calls.is_empty());
        assert_eq!(reply.raw, None);
    }

    #[test]
    fn a_turn_left_with_only_thinking_drops_its_raw_blocks() {
        let raw = json!([{"type": "thinking", "thinking": "", "signature": "sig"}]);
        let mut turns = vec![Turn::Assistant {
            text: "がつか".into(),
            calls: vec![],
            raw: Some((Wire::Messages, raw)),
        }];
        assert!(strip_thinking(&mut turns));
        assert_eq!(
            turns[0],
            Turn::Assistant {
                text: "がつか".into(),
                calls: vec![],
                raw: None,
            }
        );
    }

    #[test]
    fn gemini_gets_inline_images_and_pdfs_with_the_file_note() {
        let (turns, tools) = (attached(), tools());
        let body = body(Wire::Gemini, &request(&turns, &tools, Effort::Default));
        let parts = body["contents"][0]["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 3);
        let text = parts[0]["text"].as_str().unwrap();
        assert!(text.starts_with("[添えたファイル]"), "{text}");
        assert!(text.ends_with("これを見て"), "{text}");
        assert_eq!(
            parts[1],
            json!({"inlineData": {"mimeType": "image/png", "data": "cG5n"}})
        );
        assert_eq!(
            parts[2],
            json!({"inlineData": {"mimeType": "application/pdf", "data": "cGRm"}})
        );
    }

    #[test]
    fn a_tool_call_that_failed_the_same_way_before_is_noticed() {
        let call = |id: &str, args: Value| ToolCall {
            id: id.into(),
            name: "create_task".into(),
            args,
        };
        let first = call("a", json!({"title": "吾輩は"}));
        let turns = vec![
            Turn::User("猫である".into()),
            Turn::Assistant {
                text: String::new(),
                calls: vec![first.clone()],
                raw: None,
            },
            Turn::Tool {
                id: "a".into(),
                name: "create_task".into(),
                output: "q7xk2mvp".into(),
                is_error: true,
            },
        ];
        let again = call("b", json!({"title": "吾輩は"}));
        assert!(failed_the_same_before(&turns, &again, "q7xk2mvp"));
        assert!(!failed_the_same_before(&turns, &again, "h3nd8wzr"));
        let other = call("c", json!({"title": "名前は"}));
        assert!(!failed_the_same_before(&turns, &other, "q7xk2mvp"));
        assert!(repeated_failure_note("create_task").contains("create_task"));
    }

    #[test]
    fn a_service_names_what_it_cannot_be_sent() {
        assert_eq!(
            Unread::Service.told(true),
            say!("このサービスには動画を送れません")
        );
        assert_eq!(
            Unread::Service.told(false),
            say!("このサービスには音声を送れません")
        );
    }
}
