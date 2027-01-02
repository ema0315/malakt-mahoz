use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::gauge::CLAUDE_AGENT;
use malakt_ai::keys::Source;
use malakt_ai::Provider;
use malakt_words::{mark, say};
use std::rc::Rc;

use crate::ai::{self, Choice, GithubAccount, KeyState, Session, Watch, Whose, WATCH_MINUTES};
use crate::ai_pick::{AiPicker, Kind, PickerEvent};
use crate::ai_view::{appear, chip, icon_button};
use crate::edits::newer;
use crate::feel::{self, Lit};
use crate::render::app_icon;
use crate::shadow::{Elevate, Elevation};
use malakt_ai::provider::{normalize_target, Compat, Shape};

mod autonomy;
mod bots;
mod catch;
mod choice;
mod routines;

mod schedules;
mod skills;

const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

const CONTROL_WIDTH: Pixels = px(220.);

fn row() -> Div {
    div().flex().flex_row().items_center()
}

fn col() -> Div {
    div().flex().flex_col()
}

fn fold_mark(id: impl Into<ElementId>, open: bool, muted: Hsla) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .child(
            app_icon(if open {
                "chevron-down"
            } else {
                "chevron-right"
            })
            .small()
            .text_color(muted),
        )
        .test_support()
}

fn name_input(
    state: &Entity<InputState>,
    id: &'static str,
    label: &'static str,
    theme: &gpui_kit::component::Theme,
) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .ml(px(-8.))
        .mr_1()
        .child(
            Input::new(state)
                .id(id)
                .aria_label(label)
                .text_sm()
                .bg(theme.background)
                .border_color(theme.ring)
                .px_2(),
        )
        .into_any_element()
}

fn name_label(name: impl IntoElement, enabled: bool, muted: Hsla) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_sm()
        .when(!enabled, |d| d.text_color(muted))
        .child(name)
        .into_any_element()
}

fn delete_button(
    id: impl Into<ElementId>,
    open: bool,
    group: SharedString,
) -> crate::press::Unpressed {
    button(id)
        .icon(app_icon("trash"))
        .tooltip(say!("削除"))
        .ghost()
        .xsmall()
        .when(!open, |b| {
            b.opacity(0.).group_hover(group, |s| s.opacity(1.))
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiGroup {
    Bots,
    Model,
    Behavior,
    Skills,
    Routines,
    Schedules,
    Github,
    Catch,
}

impl AiGroup {
    pub const ALL: [AiGroup; 8] = [
        AiGroup::Bots,
        AiGroup::Model,
        AiGroup::Behavior,
        AiGroup::Skills,
        AiGroup::Routines,
        AiGroup::Schedules,
        AiGroup::Github,
        AiGroup::Catch,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AiGroup::Bots => "bot",
            AiGroup::Model => say!("モデル"),
            AiGroup::Behavior => say!("動作"),
            AiGroup::Skills => say!("スキル"; "all"),
            AiGroup::Routines => say!("ルーティン"; "all"),
            AiGroup::Schedules => say!("定時タスク"; "all"),
            AiGroup::Github => "GitHub",
            AiGroup::Catch => say!("外部通知"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiRow {
    Bots,
    Service,
    Custom,
    Server,
    Model,
    Effort,
    AgentShell,
    ClaudeQuota,
    Coordinator,
    ChatGpt,
    GrokBuild,
    UsageShell,
    Key,
    AutoRun,
    Autonomy,
    Skills,
    Routines,
    Schedules,
    Arrange,
    Track,
    BrowserLinks,
    Shell,
    AcpShell,
    Account,
    Watch,
    WatchMinutes,
    WatchInstruction,
    CatchOs,
    CatchRules,
    CatchRecent,
}

impl AiRow {
    pub const ALL: [AiRow; 30] = [
        AiRow::Bots,
        AiRow::Service,
        AiRow::Custom,
        AiRow::Server,
        AiRow::ChatGpt,
        AiRow::GrokBuild,
        AiRow::UsageShell,
        AiRow::Key,
        AiRow::Model,
        AiRow::Effort,
        AiRow::AgentShell,
        AiRow::ClaudeQuota,
        AiRow::Coordinator,
        AiRow::AutoRun,
        AiRow::Autonomy,
        AiRow::Arrange,
        AiRow::Track,
        AiRow::BrowserLinks,
        AiRow::Shell,
        AiRow::AcpShell,
        AiRow::Skills,
        AiRow::Routines,
        AiRow::Schedules,
        AiRow::Account,
        AiRow::Watch,
        AiRow::WatchMinutes,
        AiRow::WatchInstruction,
        AiRow::CatchOs,
        AiRow::CatchRules,
        AiRow::CatchRecent,
    ];

    pub fn group(self) -> AiGroup {
        match self {
            AiRow::Bots => AiGroup::Bots,
            AiRow::Service
            | AiRow::Custom
            | AiRow::Server
            | AiRow::Model
            | AiRow::Effort
            | AiRow::AgentShell
            | AiRow::ClaudeQuota
            | AiRow::Coordinator
            | AiRow::ChatGpt
            | AiRow::GrokBuild
            | AiRow::UsageShell
            | AiRow::Key => AiGroup::Model,
            AiRow::AutoRun
            | AiRow::Autonomy
            | AiRow::Arrange
            | AiRow::Track
            | AiRow::BrowserLinks
            | AiRow::Shell
            | AiRow::AcpShell => AiGroup::Behavior,
            AiRow::Skills => AiGroup::Skills,
            AiRow::Routines => AiGroup::Routines,
            AiRow::Schedules => AiGroup::Schedules,
            AiRow::Account | AiRow::Watch | AiRow::WatchMinutes | AiRow::WatchInstruction => {
                AiGroup::Github
            }
            AiRow::CatchOs | AiRow::CatchRules | AiRow::CatchRecent => AiGroup::Catch,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            AiRow::Bots => "bot",
            AiRow::Service => say!("サービス"),
            AiRow::Custom => say!("名前と接続先"),
            AiRow::Server => say!("サーバー"),
            AiRow::Model => say!("モデル"),
            AiRow::Effort => say!("考える深さ"),
            AiRow::AgentShell => say!("シェル"),
            AiRow::ClaudeQuota => say!("実験的機能を有効にする"),
            AiRow::Coordinator => say!("振り分けのモデル"),
            AiRow::ChatGpt => say!("ChatGPT アカウント"),
            AiRow::GrokBuild => say!("Grok Build アカウント"),
            AiRow::UsageShell => say!("使用量のシェル"),
            AiRow::Key => say!("API キー"),
            AiRow::AutoRun => say!("オート実行"),
            AiRow::Autonomy => say!("自動の範囲"),
            AiRow::Skills => say!("スキル"; "all"),
            AiRow::Routines => say!("ルーティン"; "all"),
            AiRow::Schedules => say!("定時タスク"; "all"),
            AiRow::Arrange => say!("新しいタスクを整える"),
            AiRow::Track => say!("コメントから進捗を更新する"),
            AiRow::BrowserLinks => say!("リンクのブラウザ取得"),
            AiRow::Shell => say!("AI のタブのシェル"),
            AiRow::AcpShell => say!("ACP のシェル"),
            AiRow::Account => say!("gh のアカウント"),
            AiRow::Watch => say!("定期チェック"),
            AiRow::WatchMinutes => say!("間隔"),
            AiRow::WatchInstruction => say!("AI への指示"),
            AiRow::CatchOs => say!("ほかのアプリの通知"),
            AiRow::CatchRules => say!("ルール"; "all"),
            AiRow::CatchRecent => say!("最近の通知"),
        }
    }

    pub fn note(self) -> Option<&'static str> {
        Some(match self {
            AiRow::Coordinator => say!("考え中に送ったメッセージの振り分け"),
            AiRow::AutoRun => say!("コマンド実行を確認なしで行う"),
            AiRow::ClaudeQuota => say!("使用量を設定なしで表示"),
            AiRow::Routines => say!("bot への指示を定期実行"),
            AiRow::Schedules => {
                say!("タスクを定期作成")
            }
            AiRow::Arrange => say!("リンクを読んでタイトルと説明を整える"),
            AiRow::Track => say!("状態と期限も更新"),
            AiRow::BrowserLinks => {
                say!("CLI で読めないリンクを、アプリ内ブラウザのログインで読む")
            }
            AiRow::Watch => {
                say!("issue・プルリクエストの進展をコメント")
            }
            AiRow::CatchRules => {
                say!("上から最初に一致したルールを使う")
            }
            _ => return None,
        })
    }

    pub fn former(self) -> &'static [&'static str] {
        match self {
            AiRow::Coordinator => &[mark!(
                "考え中に送ったメッセージを、続きか並列かに振り分ける"
            )],
            AiRow::Shell => &[mark!("AI のコマンドを動かすシェル")],
            AiRow::AcpShell => &[mark!("ACP エージェントを起動する標準のシェル")],
            AiRow::UsageShell => &[mark!("使用量を読む codex を動かすシェル")],
            AiRow::AgentShell => &[mark!("ACP エージェントを起動するシェル")],
            AiRow::Routines => &[mark!(
                "決まった時刻に、bot がワークスペースで指示を実行する"
            )],
            AiRow::Schedules => &[mark!(
                "決まった時刻に新しいタスクを作り、AI への指示があれば AI が実行する"
            )],
            AiRow::Arrange => &[mark!(
                "タスクを作ると、AI がリンクを読んでタイトルと説明を整える"
            )],
            AiRow::Track => &[mark!(
                "タスクにコメントを書くと、AI が進捗・状態・期限を更新する"
            )],
            AiRow::BrowserLinks => &[mark!(
                "gh で読めない GitHub のリンクを、アプリ内ブラウザのログインで読む"
            )],
            AiRow::Account => &[
                mark!("アカウント"),
                mark!("gh でログインしているアカウント"),
            ],
            AiRow::Watch => &[mark!(
                "タスクの issue・プルリクエストに進展があれば、AI がタスクにコメントする"
            )],
            AiRow::CatchOs => &[mark!("OS の通知"), mark!("ほかのアプリの通知を受け取る")],
            AiRow::CatchRules => &[mark!(
                "上から順に見て、最初に合ったルールの指示でメイン bot が動く"
            )],
            _ => &[],
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            AiRow::Bots => say!("AI bot ボット キャラクター 名前 インストラクション 指示 アイコン 動き アニメーション 吹き出し 記憶 覚えたこと"),
            AiRow::Service => {
                say!("AI Claude ChatGPT OpenCode Cursor プロバイダー 接続先 ローカル Ollama LM Studio Gemini Google OpenRouter xAI Grok DeepSeek Groq Mistral OpenAI 互換 ACP エージェント Claude Code Codex Copilot goose Qwen pi")
            }
            AiRow::Custom => say!("AI サービス 接続先 ベース URL OpenAI 互換 ACP エージェント コマンド 追加 削除"),
            AiRow::Server => {
                say!("AI ローカル Ollama LM Studio llama.cpp vLLM LocalAI Jan URL ポート localhost")
            }
            AiRow::Model => "AI",
            AiRow::Effort => say!("AI 考える"),
            AiRow::AgentShell => say!("AI ACP エージェント シェル ターミナル プロファイル WSL PowerShell"),
            AiRow::Autonomy => say!("AI 許可 確認 拒否 コマンド 権限"),
            AiRow::ClaudeQuota => say!("AI Claude Code ACP 実験的 使用量"),
            AiRow::ChatGpt => say!("AI ChatGPT OpenAI サインイン ログイン プラン SSO"),
            AiRow::GrokBuild => say!("AI Grok Build Cursor サインイン ログイン プラン SSO"),
            AiRow::Key => say!("AI キー 鍵"),
            AiRow::Shell => say!("ターミナル シェル"),
            AiRow::AcpShell => say!("AI ACP エージェント ターミナル シェル WSL PowerShell"),
            AiRow::UsageShell => say!("AI ChatGPT codex 使用量 ターミナル シェル WSL"),
            AiRow::Account => say!("gh ログイン"),
            AiRow::BrowserLinks => say!("AI GitHub gh CLI リンク ブラウザ ログイン 取得"),
            AiRow::Skills => say!("AI スキル ルール SKILL.md 手順 指示 前提 プロンプト ワークスペース"),
            AiRow::Routines => {
                say!("AI bot ルーティン 定時 定期 毎週 毎日 毎月 まとめ 報告 今すぐ実行 ワークスペース")
            }
            AiRow::Schedules => {
                say!("定時 定期 毎週 毎日 毎月 報告 繰り返し スケジュール ワークスペース")
            }
            AiRow::CatchOs | AiRow::CatchRules | AiRow::CatchRecent => {
                say!("AI bot メイン 外部通知 通知 受信 チャット 正規表現 ルール フィルター タスク化")
            }
            _ => "AI",
        }
    }

    pub fn wide(self) -> bool {
        matches!(
            self,
            AiRow::Bots
                | AiRow::Service
                | AiRow::Custom
                | AiRow::Server
                | AiRow::Model
                | AiRow::Skills
                | AiRow::Routines
                | AiRow::Schedules
                | AiRow::WatchInstruction
                | AiRow::CatchRules
                | AiRow::CatchRecent
        )
    }

    pub fn follows_place(self) -> bool {
        matches!(
            self,
            AiRow::Service
                | AiRow::Custom
                | AiRow::Model
                | AiRow::Effort
                | AiRow::AgentShell
                | AiRow::ClaudeQuota
                | AiRow::Key
                | AiRow::ChatGpt
                | AiRow::GrokBuild
        )
    }

    pub fn shown_for(self, pick: &Session, cx: &App) -> bool {
        let session = ai::shared(cx).read(cx);
        match self {
            AiRow::Custom => pick.provider.is_custom(),
            AiRow::Server => pick.provider == Provider::Local,
            AiRow::Effort => !pick.effort_choices().is_empty() || !pick.model_controls().is_empty(),
            AiRow::Coordinator => !session.provider.runs_cli(),
            AiRow::ChatGpt => pick.provider == Provider::ChatGpt,
            AiRow::GrokBuild => pick.provider == Provider::GrokBuild,
            AiRow::UsageShell => pick.on_chatgpt_plan(),
            AiRow::AgentShell => pick.provider.is_agent(),
            AiRow::ClaudeQuota => pick.provider.as_str() == CLAUDE_AGENT,
            AiRow::Key => {
                !matches!(pick.provider, Provider::ChatGpt | Provider::GrokBuild)
                    && !pick.provider.is_agent()
            }
            AiRow::WatchMinutes | AiRow::WatchInstruction => session.watch.enabled,
            AiRow::CatchOs => crate::catch::shared(cx).read(cx).supported,
            AiRow::CatchRecent => !crate::catch::shared(cx).read(cx).recent.is_empty(),
            _ => true,
        }
    }
}

#[derive(Clone)]
pub struct SetUp {
    provider: Provider,
    shell: Option<String>,
    whose: Whose,
}

impl EventEmitter<SetUp> for AiSettings {}

pub struct AiSettings {
    expects_wanted: std::cell::Cell<bool>,
    window: AnyWindowHandle,
    session: Entity<Session>,
    home: Entity<Session>,
    pick: Entity<Session>,
    fitting: Option<Entity<Session>>,
    fitting_for: Whose,
    chosen: Option<Choice>,
    pick_watch: Option<Subscription>,
    key_input: Entity<InputState>,
    local_input: Entity<InputState>,
    local_loaded: String,
    key_optional: bool,
    key_editing: bool,
    model_input: Entity<InputState>,
    autonomy_open: bool,
    command_input: Entity<InputState>,
    watch_input: Entity<TextareaState>,
    watch_loaded: String,
    focus: FocusHandle,
    pub bot_open: Option<String>,
    bot_loaded: (String, String),
    skill_loaded: skills::Loaded,
    bot_name: Entity<InputState>,
    bot_text: Entity<TextareaState>,
    bot_icon_query: Entity<InputState>,
    bot_icons_open: bool,
    bots_error: Option<SharedString>,
    pub skills_scope: Option<String>,
    skill_open: Option<String>,
    skill_name: Entity<InputState>,
    skill_about: Entity<InputState>,
    skill_body: Entity<TextareaState>,
    skills_error: Option<SharedString>,
    pub routines_scope: Option<String>,
    routine_open: Option<String>,
    routine_loaded: (String, String),
    routine_name: Entity<InputState>,
    routine_branch_loaded: (String, String),
    routine_repo: Entity<InputState>,
    routine_branch: Entity<InputState>,
    routine_prompt: Entity<TextareaState>,
    routines_error: Option<SharedString>,
    catch_open: Option<String>,
    catch_loaded: catch::CatchTexts,
    catch_inputs: catch::CatchInputs,
    catch_error: Option<SharedString>,
    pub schedules_scope: Option<String>,
    schedule_open: Option<String>,
    schedule_loaded: schedules::ScheduleTexts,
    schedule_title: Entity<InputState>,
    schedule_ai: Entity<TextareaState>,
    schedule_inputs: schedules::TemplateInputs,
    schedules_error: Option<SharedString>,
    schedule_attaching: usize,
    pub model_open: bool,
    model_scroll: UniformListScrollHandle,
    pub service_picker: Entity<AiPicker>,
    custom_name: Entity<InputState>,
    custom_url: Entity<InputState>,
    custom_shown: Option<&'static Compat>,
    custom_loaded: (String, String),
    custom_removing: bool,
    _subscriptions: Vec<Subscription>,
}

impl AiSettings {
    pub fn save_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_open_bot(cx);
        self.save_open_skill(cx);
        self.save_open_routine(cx);
        self.save_open_catch(cx);
        self.save_open_schedule(window, cx);
    }

    pub(crate) fn keep_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_open(window, cx);
        self.save_custom(cx);
        self.save_local_url(cx);
    }

    pub(crate) fn has_typed_key(&self, cx: &App) -> bool {
        !self.key_input.read(cx).value().is_empty()
    }

    pub(crate) fn editing_catch(&self) -> bool {
        self.catch_open.is_some()
    }

    pub(crate) fn window(&self) -> AnyWindowHandle {
        self.window
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let session = ai::shared(cx);
        let optional = !session.read(cx).provider.needs_key();
        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(if optional { mark!("任意") } else { "" })
        });
        let local_url = session.read(cx).local_url.clone();
        let local_loaded = local_url.clone();
        let local_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(mark!("自動で探す"));
            state.set_value(local_url, window, cx);
            state
        });
        let model_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(mark!("検索、またはモデル ID を入力"))
        });
        let service_picker =
            cx.new(|cx| AiPicker::new(session.clone(), "ai-service-row", window, cx));
        let command_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(mark!("コマンドの先頭")));
        let custom_name = cx.new(|cx| InputState::new(window, cx).placeholder(mark!("名前")));
        let custom_url =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://example.com/v1"));
        let instruction = session.read(cx).watch.instruction.clone();
        let watch_loaded = instruction.clone();
        let watch_input = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).placeholder(mark!("AI への指示"));
            state.set_value(instruction, window, cx);
            state
        });
        let bot_name = cx.new(|cx| InputState::new(window, cx));
        let bot_text = cx.new(|cx| TextareaState::new(window, cx));
        let bot_icon_query = cx.new(|cx| InputState::new(window, cx).placeholder(mark!("検索")));
        let skill_name = cx.new(|cx| InputState::new(window, cx));
        let skill_about = cx.new(|cx| InputState::new(window, cx).placeholder(mark!("使うとき")));
        let skill_body = cx.new(|cx| TextareaState::new(window, cx).placeholder(mark!("指示")));
        let routine_name = cx.new(|cx| InputState::new(window, cx));
        let routine_repo = cx.new(|cx| InputState::new(window, cx).placeholder("owner/name"));
        let routine_branch = cx.new(|cx| InputState::new(window, cx).placeholder("main"));
        let routine_prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .submit_on_enter(true)
                .auto_grow(2, 8)
                .placeholder(mark!("bot への指示"))
        });
        let schedule_title = cx.new(|cx| InputState::new(window, cx));
        let schedule_ai = cx.new(|cx| {
            TextareaState::new(window, cx)
                .submit_on_enter(true)
                .auto_grow(2, 8)
                .placeholder(mark!("AI への指示"))
        });
        let schedule_inputs = schedules::TemplateInputs::new(window, cx);
        crate::term::shared(cx).update(cx, |terms, cx| terms.load_profiles(cx));
        let catch_inputs = catch::CatchInputs::new(window, cx);
        let mut subscriptions = schedule_inputs.subscribe(window, cx);
        subscriptions.extend(catch_inputs.subscribe(window, cx));
        subscriptions.push(cx.observe(&crate::catch::shared(cx), |_, _, cx| cx.notify()));
        subscriptions.extend([
            cx.subscribe_in(
                &routine_name,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_routine_name(cx);
                    }
                },
            ),
            cx.subscribe_in(
                &routine_repo,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_routine_branch(cx);
                    }
                },
            ),
            cx.subscribe_in(
                &routine_branch,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_routine_branch(cx);
                    }
                },
            ),
            cx.subscribe_in(
                &routine_prompt,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(
                        event,
                        InputEvent::PressEnter { shift: false, .. } | InputEvent::Blur
                    ) {
                        this.save_routine_prompt(cx);
                    }
                },
            ),
            cx.subscribe_in(
                &schedule_title,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_schedule_title(cx);
                    }
                },
            ),
            cx.subscribe_in(
                &schedule_ai,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(
                        event,
                        InputEvent::PressEnter { shift: false, .. } | InputEvent::Blur
                    ) {
                        this.save_schedule_ai(cx);
                    }
                },
            ),
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    crate::skill_folders::refresh(cx);
                }
            }),
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.observe_in(&session, window, |this, _, window, cx| {
                this.choose_fitted(cx);
                this.sync_inputs(window, cx)
            }),
            cx.observe(&service_picker, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &service_picker,
                window,
                |this, _, event: &PickerEvent, window, cx| match event {
                    PickerEvent::Added => {
                        this.stop_fitting(cx);
                        this.focus_custom(window, cx)
                    }
                    PickerEvent::Picked | PickerEvent::Resend => {
                        this.stop_fitting(cx);
                    }
                    PickerEvent::Unset(provider) => this.fit(*provider, cx),
                },
            ),
            cx.on_release(|this, cx| {
                if let Some(fitting) = this.fitting.take() {
                    this.session
                        .update(cx, |s, cx| s.release_guest(&fitting, cx));
                }
            }),
            cx.subscribe_in(
                &custom_name,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_custom(cx);
                    }
                },
            ),
            cx.subscribe_in(&custom_url, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.save_custom(cx);
                }
            }),
            cx.observe(&crate::term::shared(cx), |_, _, cx| cx.notify()),
            cx.observe_in(&crate::db::shared(cx), window, |this, _, window, cx| {
                this.reload_open_bot(window, cx);
                this.reload_open_skill(window, cx);
                this.reload_open_routine(window, cx);
                this.reload_open_catch(window, cx);
                this.reload_open_schedule(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &command_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.add_command(window, cx);
                    }
                },
            ),
            cx.subscribe_in(&bot_name, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.save_bot_name(cx);
                }
            }),
            cx.subscribe_in(&bot_text, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Blur) {
                    this.save_bot_text(cx);
                }
            }),
            cx.subscribe_in(
                &bot_icon_query,
                window,
                |_, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(&skill_name, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.save_skill_name(cx);
                }
            }),
            cx.subscribe_in(
                &skill_about,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_skill_about(cx);
                    }
                },
            ),
            cx.subscribe_in(&skill_body, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Blur) {
                    this.save_skill_body(cx);
                }
            }),
            cx.subscribe_in(
                &local_input,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_local_url(cx);
                    }
                },
            ),
            cx.subscribe_in(
                &key_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.save_key(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &model_input,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        let typed = input.read(cx).value().trim().to_owned();
                        if typed.is_empty() {
                            return;
                        }
                        let model = this
                            .model_groups(cx)
                            .into_iter()
                            .flat_map(|(_, models)| models)
                            .next()
                            .map_or(typed, |m| m.to_string());
                        this.pick.update(cx, |s, cx| s.set_model(&model, cx));
                        input.update(cx, |s, cx| s.set_value("", window, cx));
                        this.model_open = false;
                        cx.notify();
                    }
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
        ]);
        let mut this = Self {
            expects_wanted: Default::default(),
            window: window.window_handle(),
            focus: cx.focus_handle(),
            home: session.clone(),
            pick: session.clone(),
            fitting: None,
            fitting_for: Whose::Talk,
            chosen: None,
            pick_watch: None,
            session,
            key_input,
            local_input,
            local_loaded,
            key_optional: optional,
            key_editing: false,
            autonomy_open: false,
            command_input,
            model_input,
            watch_input,
            watch_loaded,
            bot_open: None,
            bot_loaded: Default::default(),
            skill_loaded: Default::default(),
            bot_name,
            bot_text,
            bot_icon_query,
            bot_icons_open: false,
            bots_error: None,
            skills_scope: None,
            skill_open: None,
            skill_name,
            skill_about,
            skill_body,
            skills_error: None,
            routines_scope: None,
            routine_open: None,
            routine_loaded: Default::default(),
            routine_name,
            routine_branch_loaded: Default::default(),
            routine_repo,
            routine_branch,
            routine_prompt,
            routines_error: None,
            catch_open: None,
            catch_loaded: Default::default(),
            catch_inputs,
            catch_error: None,
            schedules_scope: None,
            schedule_open: None,
            schedule_loaded: Default::default(),
            schedule_title,
            schedule_ai,
            schedule_inputs,
            schedules_error: None,
            schedule_attaching: 0,
            model_open: false,
            model_scroll: UniformListScrollHandle::new(),
            service_picker,
            custom_name,
            custom_url,
            custom_shown: None,
            custom_loaded: Default::default(),
            custom_removing: false,
            _subscriptions: subscriptions,
        };
        this.sync_custom(window, cx);
        this
    }

    pub fn follow(&mut self, session: Entity<Session>, cx: &mut Context<Self>) {
        if self.home == session {
            return;
        }
        self.stop_fitting(cx);
        self.service_picker
            .update(cx, |p, cx| p.set_session(session.clone(), cx));
        self.home = session.clone();
        self.show_pick(session, cx);
    }

    fn show_pick(&mut self, session: Entity<Session>, cx: &mut Context<Self>) {
        self.pick_watch = Some(cx.observe(&session, |this, _, cx| this.sync_pick(cx)));
        self.pick = session;
        self.model_open = false;
        self.key_editing = false;
        self.sync_pick(cx);
    }

    pub fn fit(&mut self, provider: Provider, cx: &mut Context<Self>) {
        let shell = self.home.read(cx).shell_beside(provider);
        let whose = Whose::Talk;
        self.set_up(
            SetUp {
                provider,
                shell,
                whose,
            },
            cx,
        );
    }

    pub fn picked(&self) -> &Entity<Session> {
        &self.pick
    }

    pub fn set_up(&mut self, ask: SetUp, cx: &mut Context<Self>) {
        let SetUp {
            provider,
            shell,
            whose,
        } = ask;
        self.stop_fitting(cx);
        if whose == Whose::Talk && provider == self.home.read(cx).provider {
            return;
        }
        let fitting = self.session.update(cx, |s, cx| {
            if provider == Provider::Local && !s.local_searching {
                s.search_local(cx);
            }
            s.new_fitting(provider, shell, whose.clone(), cx)
        });
        self.fitting = Some(fitting.clone());
        self.fitting_for = whose;
        self.chosen = None;
        self.show_pick(fitting, cx);
    }

    pub fn stop_fitting(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(fitting) = self.fitting.take() else {
            return false;
        };
        self.show_pick(self.home.clone(), cx);
        self.session
            .update(cx, |s, cx| s.release_guest(&fitting, cx));
        true
    }

    fn set_up_from_menu(&self, whose: Whose, cx: &mut Context<Self>) -> choice::SetUp {
        let settings = cx.entity().downgrade();
        Rc::new(move |provider, shell, cx| {
            let ask = SetUp {
                provider,
                shell,
                whose: whose.clone(),
            };
            let _ = settings.update(cx, |this, cx| {
                this.set_up(ask.clone(), cx);
                cx.emit(ask);
            });
        })
    }

    fn set_agent_shell(&mut self, shell: Option<&str>, cx: &mut Context<Self>) {
        self.pick.update(cx, |s, cx| s.set_agent_profile(shell, cx));
        if self.fitting.is_none() {
            return;
        }
        let home = self.home.read(cx);
        if self.fitting_for == Whose::Talk || !home.provider.is_agent() {
            self.home.update(cx, |s, cx| s.set_agent_profile(shell, cx));
        }
    }

    fn choose_fitted(&mut self, cx: &mut Context<Self>) {
        let Some(fitting) = &self.fitting else {
            return;
        };
        let fitting = fitting.read(cx);
        if !self.session.read(cx).can_use(fitting) {
            return;
        }
        let choice = fitting.choice();
        if self.chosen.as_ref() == Some(&choice) {
            return;
        }
        let first = self.chosen.replace(choice.clone()).is_none();
        match self.fitting_for.clone() {
            Whose::Talk => self.home.update(cx, |s, cx| s.take_fitted(&choice, cx)),
            Whose::Bot(id) if first => self
                .session
                .update(cx, |s, cx| s.set_bot_choice(&id, choice, cx)),
            Whose::Routine(id) if first => self
                .session
                .update(cx, |s, cx| s.set_routine_choice(&id, Some(choice), cx)),
            Whose::Bot(_) | Whose::Routine(_) => {}
        }
    }

    fn sync_pick(&mut self, cx: &mut Context<Self>) {
        self.choose_fitted(cx);
        let moved = self.key_optional == self.pick.read(cx).provider.needs_key()
            || self.picked_custom(cx) != self.custom_shown;
        if moved {
            let (this, window) = (cx.entity(), self.window);
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| this.sync_inputs(window, cx))
                });
            });
        }
        cx.notify();
    }

    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let optional = !self.pick.read(cx).provider.needs_key();
        if self.key_optional != optional {
            self.key_optional = optional;
            let placeholder = if optional { mark!("任意") } else { "" };
            crate::language::hint_line(&self.key_input, placeholder, window, cx);
        }
        self.sync_custom(window, cx);
        self.sync_local_url(window, cx);
        self.sync_watch(window, cx);
    }

    fn sync_local_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.session.read(cx).local_url.clone();
        let shown = malakt_ai::local::normalize(&self.local_input.read(cx).value());
        if let Some(url) = newer(&shown, &mut self.local_loaded, now) {
            self.local_input
                .update(cx, |s, cx| s.set_value(url, window, cx));
        }
    }

    fn sync_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.session.read(cx).watch.instruction.clone();
        let shown = self.watch_input.read(cx).value();
        if let Some(text) = newer(&shown, &mut self.watch_loaded, now) {
            self.watch_input
                .update(cx, |s, cx| s.set_value(text, window, cx));
        }
    }

    fn picked_custom(&self, cx: &App) -> Option<&'static Compat> {
        let picked = self.pick.read(cx).provider;
        let known = self.session.read(cx).custom(picked).unwrap_or(picked);
        known.compat().filter(|c| c.is_custom())
    }

    fn sync_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.picked_custom(cx);
        let same = match (shown, self.custom_shown) {
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let other = shown != self.custom_shown;
        self.custom_shown = shown;
        if other {
            self.custom_removing = false;
        }
        if let Some(compat) = shown {
            let (name, url) = (compat.name.to_owned(), compat.base.to_owned());
            let shown_name = self.custom_name.read(cx).value();
            let shown_url = normalize_target(&self.custom_url.read(cx).value(), compat.shape);
            let (loaded_name, loaded_url) = &mut self.custom_loaded;
            if other {
                *loaded_name = shown_name.to_string();
                loaded_url.clone_from(&shown_url);
            }
            if let Some(name) = newer(&shown_name, loaded_name, name) {
                self.custom_name
                    .update(cx, |s, cx| s.set_value(name, window, cx));
            }
            if let Some(url) = newer(&shown_url, loaded_url, url) {
                self.custom_url
                    .update(cx, |s, cx| s.set_value(url, window, cx));
            }
            self.custom_url.update(cx, |s, cx| {
                s.set_placeholder(compat.shape.example(), window, cx)
            });
        }
        cx.notify();
    }

    pub fn keep_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        if window
            .focused(cx)
            .is_none_or(|f| !self.focus.contains(&f, window))
        {
            return;
        }
        self.focus.focus(window, cx);
    }

    pub fn focus_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_custom(window, cx);
        self.custom_name.update(cx, |s, cx| s.focus(window, cx));
    }

    fn set_custom_shape(&mut self, shape: Shape, cx: &mut Context<Self>) {
        let Some(shown) = self.custom_shown else {
            return;
        };
        let provider = Provider::Compat(shown);
        let name = self.custom_name.read(cx).value().to_string();
        let url = self.custom_url.read(cx).value().to_string();
        self.session
            .update(cx, |s, cx| s.edit_custom(provider, &name, &url, shape, cx));
    }

    fn save_custom(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = self.custom_shown else {
            return;
        };
        let name = self.custom_name.read(cx).value();
        let url = normalize_target(&self.custom_url.read(cx).value(), shown.shape);
        let (opened_name, opened_url) = &self.custom_loaded;
        if name.trim() != opened_name.trim() || url != *opened_url {
            self.set_custom_shape(shown.shape, cx);
        }
    }

    pub fn close_open(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.model_open {
            self.close_models(window, cx);
        } else if self.fitting.is_some() && !self.key_editing {
            self.stop_fitting(cx);
        } else if self.fitting.is_some() {
            self.cancel_key(window, cx);
        } else if self.bot_icons_open || self.bot_open.is_some() {
            self.cancel_bot(window, cx);
        } else if self.skill_open.is_some() {
            self.cancel_skill(window, cx);
        } else if self.routine_open.is_some() {
            self.cancel_routine(window, cx);
        } else if self.catch_open.is_some() {
            self.cancel_catch(window, cx);
        } else if self.schedule_open.is_some() {
            self.cancel_schedule(window, cx);
        } else if self.key_editing {
            self.cancel_key(window, cx);
        } else {
            return false;
        }
        true
    }

    fn close_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.model_open {
            cx.propagate();
            return;
        }
        self.keep_keys(window, cx);
        self.model_open = false;
        cx.notify();
    }

    pub fn toggle_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model_open = !self.model_open;
        if self.model_open {
            self.model_input.update(cx, |s, cx| s.focus(window, cx));
            self.pick.update(cx, |s, cx| s.want_models(cx));
        }
        cx.notify();
    }

    fn set_watch(&mut self, change: impl FnOnce(&mut Watch), cx: &mut Context<Self>) {
        let mut watch = self.session.read(cx).watch.clone();
        watch.instruction = self.watch_input.read(cx).value().to_string();
        change(&mut watch);
        self.session.update(cx, |s, cx| s.set_watch(watch, cx));
    }

    fn save_local_url(&mut self, cx: &mut Context<Self>) {
        let url = self.local_input.read(cx).value().to_string();
        if malakt_ai::local::normalize(&url) == self.local_loaded {
            return;
        }
        self.session.update(cx, |s, cx| s.set_local_url(&url, cx));
    }

    fn pick_server(&mut self, base: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.local_input
            .update(cx, |s, cx| s.set_value(base.to_owned(), window, cx));
        self.session.update(cx, |s, cx| s.set_local_url(base, cx));
    }

    fn account_row(&self, grok: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let session = self.pick.read(cx);
        let (error, signing, own) = match grok {
            true => (&session.grok_error, &session.grok, Source::GrokBuild),
            false => (&session.chatgpt_error, &session.chatgpt, Source::ChatGpt),
        };
        let error = error.clone();
        let id =
            move |chatgpt: &'static str, build: &'static str| if grok { build } else { chatgpt };
        let go_on = match grok {
            true => say!("Grok Build で続ける"),
            false => say!("ChatGPT で続ける"),
        };
        let errors = |d: Div| {
            d.children(error.clone().map(|e| {
                div()
                    .id(id("ai-chatgpt-error", "ai-grok-error"))
                    .text_xs()
                    .text_color(theme.danger)
                    .child(e)
                    .test_support()
            }))
        };
        if matches!(session.key, KeyState::Unknown) {
            return div()
                .id(id("ai-chatgpt-state", "ai-grok-state"))
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(say!("確認中…"))
                .test_support()
                .into_any_element();
        }
        let body = match (signing, &session.key) {
            (ai::ChatGptSignIn::Waiting(_), _) => row()
                .gap_1()
                .child(
                    button(id("ai-chatgpt-waiting", "ai-grok-waiting"))
                        .label(say!("ブラウザでサインイン中"))
                        .outline()
                        .small()
                        .loading(true)
                        .disabled(true)
                        .on_click(|_, _, _| {}),
                )
                .child(feel::gloss(
                    icon_button(
                        id("ai-chatgpt-cancel", "ai-grok-cancel"),
                        "x",
                        say!("キャンセル"),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pick.update(cx, |s, cx| match grok {
                            true => s.cancel_grok(cx),
                            false => s.cancel_chatgpt(cx),
                        })
                    })),
                )),
            (signing, KeyState::Present { masked, source }) if *source == own => row()
                .gap_1()
                .child(
                    row()
                        .id(id("ai-chatgpt-state", "ai-grok-state"))
                        .gap_2()
                        .pr_1()
                        .child(
                            app_icon("circle-user-round")
                                .size_4()
                                .text_color(theme.muted_foreground),
                        )
                        .child(div().text_sm().child(masked.clone()))
                        .tooltip(move |window, cx| {
                            match grok {
                                true => gpui_kit::component::tooltip::Tooltip::new(say!(
                                    "Grok Build のプランを使用中"
                                )),
                                false => gpui_kit::component::tooltip::Tooltip::new(say!(
                                    "ChatGPT のプランを使用中"
                                )),
                            }
                            .build(window, cx)
                        })
                        .test_support(),
                )
                .child(feel::gloss(
                    icon_button(
                        id("ai-chatgpt-sign-out", "ai-grok-sign-out"),
                        "log-out",
                        say!("サインアウト"),
                    )
                    .disabled(matches!(signing, ai::ChatGptSignIn::SigningOut))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pick.update(cx, |s, cx| match grok {
                            true => s.sign_out_grok(cx),
                            false => s.sign_out_chatgpt(cx),
                        });
                    })),
                )),
            _ => row().child(
                button(id("ai-chatgpt-sign-in", "ai-grok-sign-in"))
                    .label(go_on)
                    .outline()
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pick.update(cx, |s, cx| match grok {
                            true => s.sign_in_grok(cx),
                            false => s.sign_in_chatgpt(cx),
                        });
                    })),
            ),
        };
        errors(col().items_end().gap_1().child(body)).into_any_element()
    }

    fn save_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key_input.read(cx).value().to_string();
        self.pick.update(cx, |s, cx| s.save_key(&key, cx));
        self.keys_changed(cx);
        if self.pick.read(cx).error.is_none() {
            self.key_input
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.key_editing = false;
            cx.notify();
        }
    }

    fn keys_changed(&mut self, cx: &mut Context<Self>) {
        if self.pick != self.session {
            self.session.update(cx, |s, cx| s.refresh_key(cx));
        }
    }

    pub fn focus_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.pick.read(cx).key, KeyState::Present { .. }) {
            self.key_input.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    fn edit_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.key_editing = true;
        self.key_input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn cancel_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_keys(window, cx);
        self.key_editing = false;
        self.key_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    fn model_groups(&self, cx: &App) -> Vec<(SharedString, Vec<SharedString>)> {
        let query = self.model_input.read(cx).value().to_string();
        crate::ai_pick::model_groups(self.pick.read(cx), &query)
    }

    pub fn control(&self, row_kind: AiRow, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let instructs = matches!(row_kind, AiRow::WatchInstruction | AiRow::CatchRules);
        if instructs && !self.expects_wanted.replace(true) {
            cx.defer(crate::ai::want_expects);
        }
        let theme = cx.theme().clone();
        let session = if row_kind.follows_place() {
            self.pick.read(cx)
        } else {
            self.session.read(cx)
        };
        let provider = session.provider;
        let model = session.model().to_owned();
        let version = session.agent_version().map(str::to_owned);
        match row_kind {
            AiRow::Service => {
                let open = self.service_picker.read(cx).open().is_some();
                let button = feel::gloss(
                    button("ai-service-open")
                        .outline()
                        .small()
                        .w_full()
                        .justify_between()
                        .accessibility_label(provider.full_label())
                        .child(crate::ai_pick::service_name(provider, true))
                        .dropdown_caret(true)
                        .selected(open)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.service_picker
                                .update(cx, |p, cx| p.toggle(Kind::Service, window, cx));
                        })),
                );
                col()
                    .w_full()
                    .gap_2()
                    .child(button)
                    .when(open, |d| {
                        d.child(
                            div()
                                .rounded(feel::md())
                                .border_1()
                                .border_color(theme.border)
                                .bg(theme.background)
                                .elevate(Elevation::Mid, cx)
                                .child(self.service_picker.clone()),
                        )
                    })
                    .children(version.map(|version| {
                        div()
                            .id("ai-agent-version")
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .font_family(theme.mono_font_family.clone())
                            .child(format!("v{version}"))
                            .test_support()
                    }))
                    .into_any_element()
            }
            AiRow::Custom => {
                if self.custom_removing {
                    return row()
                        .w_full()
                        .gap_2()
                        .child(
                            div()
                                .id("ai-custom-ask")
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .child(say!(
                                    "「{name}」を本当に削除していいですか？",
                                    name = provider.label()
                                ))
                                .test_support(),
                        )
                        .child(
                            button("ai-custom-keep")
                                .label(say!("キャンセル"))
                                .ghost()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.custom_removing = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            button("ai-custom-remove-yes")
                                .label(say!("削除"))
                                .danger()
                                .small()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.session
                                        .update(cx, |s, cx| s.remove_custom(provider, cx));
                                    this.stop_fitting(cx);
                                })),
                        )
                        .into_any_element();
                }
                let shape = provider.compat().map(|c| c.shape);
                let mut shapes = row().gap_1().flex_wrap();
                for (ix, each) in Shape::ALL.into_iter().enumerate() {
                    shapes = shapes.child(
                        chip(
                            ("ai-custom-shape", ix),
                            each.label(),
                            shape == Some(each),
                            cx,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_custom_shape(each, cx)
                        }))
                        .test_support(),
                    );
                }
                let inputs = row()
                    .w_full()
                    .gap_1()
                    .child(
                        Input::new(&self.custom_name)
                            .id("ai-custom-name")
                            .aria_label(say!("名前"))
                            .small()
                            .w(px(140.))
                            .flex_none(),
                    )
                    .child(
                        Input::new(&self.custom_url)
                            .id("ai-custom-url")
                            .aria_label(shape.unwrap_or(Shape::OpenAi).target_label())
                            .small()
                            .flex_1(),
                    )
                    .child(feel::gloss(
                        icon_button("ai-custom-remove", "trash", say!("サービスを削除")).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.custom_removing = true;
                                cx.notify();
                            }),
                        ),
                    ));
                col()
                    .w_full()
                    .gap_2()
                    .child(inputs)
                    .child(shapes)
                    .into_any_element()
            }
            AiRow::Server => {
                let servers =
                    malakt_ai::local::offered(&session.local_found, session.local_server.as_ref());
                let mut chips = row().gap_1().flex_wrap();
                for (ix, server) in servers.into_iter().enumerate() {
                    let active = session.local_server.as_ref() == Some(&server);
                    let address: SharedString = server.address().to_owned().into();
                    let base = server.base.clone();
                    chips = chips.child(
                        chip(("ai-local-server", ix), server.kind.label(), active, cx)
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(address.clone())
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.pick_server(&base, window, cx)
                            }))
                            .test_support(),
                    );
                }
                let searching = session.local_searching;
                col()
                    .w_full()
                    .gap_2()
                    .child(
                        row()
                            .gap_1()
                            .child(
                                Input::new(&self.local_input)
                                    .id("ai-local-url")
                                    .aria_label(say!("サーバーの URL"))
                                    .small()
                                    .flex_1(),
                            )
                            .child(if searching {
                                div()
                                    .size_6()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(gpui_kit::component::spinner::Spinner::new().small())
                                    .into_any_element()
                            } else {
                                feel::gloss(
                                    icon_button("ai-local-search", "refresh-cw", say!("探し直す"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.session.update(cx, |s, cx| s.search_local(cx));
                                        })),
                                )
                                .into_any_element()
                            }),
                    )
                    .child(chips)
                    .when_some(session.local_error.clone(), |d, error| {
                        d.child(
                            div()
                                .id("ai-local-error")
                                .text_xs()
                                .text_color(theme.danger)
                                .child(error)
                                .test_support(),
                        )
                    })
                    .into_any_element()
            }
            AiRow::Model => {
                let model_open = self.model_open;
                let button = feel::gloss(
                    button("ai-model-open")
                        .outline()
                        .small()
                        .w_full()
                        .justify_between()
                        .label(
                            if model.is_empty()
                                && provider.compat().is_some()
                                && !provider.is_agent()
                            {
                                SharedString::from(say!("未選択"))
                            } else if model.is_empty() {
                                session.default_model_label()
                            } else {
                                session.model_label(&model)
                            },
                        )
                        .when(!model.is_empty(), |b| b.tooltip(model.clone()))
                        .dropdown_caret(true)
                        .selected(model_open)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_models(window, cx)),
                        ),
                );
                col()
                    .w_full()
                    .gap_2()
                    .child(button)
                    .when(model_open, |d| d.child(self.model_list(cx)))
                    .on_action(cx.listener(|this, _: &crate::Dismiss, window, cx| {
                        this.close_models(window, cx)
                    }))
                    .on_action(cx.listener(
                        |this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                            this.close_models(window, cx)
                        },
                    ))
                    .into_any_element()
            }
            AiRow::Effort => {
                let mut rows = col().gap_2();
                let efforts = session.effort_choices();
                if !efforts.is_empty() {
                    let shown = session.effort_label();
                    let mut chips = row().gap_1().flex_wrap();
                    for e in efforts {
                        chips = chips.child(
                            chip(
                                format!("ai-effort-{}", e.as_str()),
                                e.label(),
                                e.label() == shown,
                                cx,
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.pick.update(cx, |s, cx| s.set_effort(e, cx));
                            }))
                            .test_support(),
                        );
                    }
                    rows = rows.child(chips);
                }
                let values = session.model_values(session.model());
                for (ix, control) in session.model_controls().into_iter().enumerate() {
                    let current =
                        malakt_ai::cursor::param_value(&values, &control.id).unwrap_or_default();
                    let mut chips = row().gap_1().flex_wrap();
                    for (cix, choice) in control.choices.iter().enumerate() {
                        let label = Some(malakt_ai::cursor::value_label(&control, &choice.value))
                            .filter(|l| !l.is_empty())
                            .unwrap_or_else(|| choice.label.clone());
                        let (id, value) = (control.id.clone(), choice.value.clone());
                        chips = chips.child(
                            chip(
                                ("ai-model-param", ix * 16 + cix),
                                label,
                                choice.value == current,
                                cx,
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.pick
                                    .update(cx, |s, cx| s.set_model_param(&id, &value, cx));
                            }))
                            .test_support(),
                        );
                    }
                    rows = rows.child(chips);
                }
                rows.into_any_element()
            }
            AiRow::Coordinator => {
                let settings = cx.entity().downgrade();
                let set = session
                    .coordinator_set()
                    .then(|| session.coordinator_model());
                let shown: SharedString = match &set {
                    Some(id) => session.model_label(id),
                    None => say!("今のモデル").into(),
                };
                let models: Vec<(String, SharedString)> = session
                    .recommended_models()
                    .iter()
                    .map(|m| (m.to_string(), session.model_label(m)))
                    .collect();
                button("ai-coordinator")
                    .label(shown)
                    .outline()
                    .small()
                    .dropdown_caret(true)
                    .pop_menu(move |mut menu, _, _| {
                        let choices =
                            std::iter::once((None, SharedString::from(say!("今のモデル")))).chain(
                                models
                                    .iter()
                                    .map(|(id, name)| (Some(id.clone()), name.clone())),
                            );
                        for (id, name) in choices {
                            let settings = settings.clone();
                            let checked = id == set;
                            menu = menu.item(PopupMenuItem::new(name).checked(checked).on_click(
                                move |_, _, cx| {
                                    let _ = settings.update(cx, |this, cx| {
                                        this.session.update(cx, |s, cx| {
                                            s.set_coordinator(id.as_deref(), cx)
                                        });
                                    });
                                },
                            ));
                        }
                        menu
                    })
                    .into_any_element()
            }
            AiRow::ChatGpt => self.account_row(false, cx),
            AiRow::GrokBuild => self.account_row(true, cx),
            AiRow::Key => {
                let saved = match &session.key {
                    KeyState::Present { masked, source }
                        if !self.key_editing && *source != Source::None =>
                    {
                        Some((masked.clone(), *source))
                    }
                    _ => None,
                };
                if matches!(session.key, KeyState::Unknown) {
                    return div()
                        .id("ai-key-state")
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(say!("確認中…"))
                        .test_support()
                        .into_any_element();
                }
                if let Some((masked, source)) = saved {
                    let (icon, place): (&str, SharedString) = match source {
                        Source::Keychain => ("key-round", say!("OS のキーチェーン").into()),
                        Source::Env | Source::None => (
                            "variable",
                            say!("環境変数 {name}", name = provider.env_var()).into(),
                        ),
                        Source::ChatGpt => ("circle-user-round", say!("ChatGPT アカウント").into()),
                        Source::GrokBuild => {
                            ("circle-user-round", say!("Grok Build アカウント").into())
                        }
                    };
                    return row()
                        .gap_1()
                        .child(
                            row()
                                .id("ai-key-state")
                                .gap_2()
                                .pr_1()
                                .child(app_icon(icon).size_4().text_color(theme.muted_foreground))
                                .child(div().text_sm().child(masked))
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(place.clone())
                                        .build(window, cx)
                                })
                                .test_support(),
                        )
                        .child(feel::gloss(
                            icon_button("ai-key-edit", "pen", say!("API キーを変更")).on_click(
                                cx.listener(|this, _, window, cx| this.edit_key(window, cx)),
                            ),
                        ))
                        .when(source == Source::Keychain, |d| {
                            d.child(feel::gloss(
                                icon_button("ai-key-delete", "trash", say!("API キーを削除"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pick.update(cx, |s, cx| s.delete_key(cx));
                                        this.keys_changed(cx);
                                    })),
                            ))
                        })
                        .into_any_element();
                }
                let editing = self.key_editing
                    && matches!(&session.key, KeyState::Present { source, .. } if *source != Source::None);
                let errors: Vec<SharedString> = [
                    match &session.key {
                        KeyState::Failed(e) => Some(e.clone()),
                        _ => None,
                    },
                    session.error.clone(),
                ]
                .into_iter()
                .flatten()
                .map(|e| ai::brief_note(&e))
                .collect();
                col()
                    .flex_1()
                    .when(narrow, |d| d.w(CONTROL_WIDTH).max_w_full())
                    .when(!narrow, |d| d.min_w(CONTROL_WIDTH))
                    .gap_1()
                    .child(
                        row()
                            .id("ai-key-editor")
                            .w_full()
                            .gap_1()
                            .when(editing, |d| {
                                d.key_context("AiKeyEditor").on_action(cx.listener(
                                    |this, _: &crate::CancelKeyEdit, window, cx| {
                                        this.cancel_key(window, cx)
                                    },
                                ))
                            })
                            .child(
                                Input::new(&self.key_input)
                                    .id("ai-key-input")
                                    .aria_label(say!("API キー"))
                                    .small()
                                    .flex_1(),
                            )
                            .child(feel::gloss(
                                icon_button("ai-key-save", "check", say!("API キーを保存"))
                                    .primary()
                                    .on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.save_key(window, cx)
                                        }),
                                    ),
                            ))
                            .when(editing, |d| {
                                d.child(feel::gloss(
                                    icon_button("ai-key-cancel", "x", say!("キャンセル")).on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.cancel_key(window, cx)
                                        }),
                                    ),
                                ))
                            }),
                    )
                    .children(
                        errors
                            .into_iter()
                            .map(|error| div().text_xs().text_color(theme.danger).child(error)),
                    )
                    .into_any_element()
            }
            AiRow::Autonomy => self.autonomy_editor(cx),
            AiRow::AutoRun => crate::render::on_off(
                session.auto_run,
                Switch::new("ai-auto")
                    .checked(session.auto_run)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.session.update(cx, |s, cx| s.set_auto_run(on, cx));
                    })),
                cx,
            ),
            AiRow::Bots => self.bots_editor(cx),
            AiRow::Skills => self.skills_editor(true, cx),
            AiRow::Routines => self.routines_editor(true, cx),
            AiRow::Schedules => self.schedules_editor(true, cx),
            AiRow::CatchOs => self.catch_os(cx),
            AiRow::CatchRules => self.catch_editor(cx),
            AiRow::CatchRecent => self.catch_recent(cx),
            AiRow::Arrange => crate::render::on_off(
                session.arrange,
                Switch::new("ai-arrange")
                    .checked(session.arrange)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.session.update(cx, |s, cx| s.set_arrange(on, cx));
                    })),
                cx,
            ),
            AiRow::Track => crate::render::on_off(
                session.track,
                Switch::new("ai-track")
                    .checked(session.track)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.session.update(cx, |s, cx| s.set_track(on, cx));
                    })),
                cx,
            ),
            AiRow::BrowserLinks => crate::render::on_off(
                session.browser_links,
                Switch::new("ai-browser-links")
                    .checked(session.browser_links)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let on = *on;
                        this.session.update(cx, |s, cx| s.set_browser_links(on, cx));
                    })),
                cx,
            ),
            AiRow::Shell => self.shell_choice(cx).into_any_element(),
            AiRow::AcpShell => self.acp_shell_choice(cx).into_any_element(),
            AiRow::UsageShell => self.usage_shell_choice(cx).into_any_element(),
            AiRow::AgentShell => self.agent_shell_choice(cx).into_any_element(),
            AiRow::ClaudeQuota => {
                let on = crate::usage::claude_quota_on(cx);
                crate::render::on_off(
                    on,
                    Switch::new("ai-claude-quota")
                        .checked(on)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            let on = *on;
                            this.session.update(cx, |s, cx| s.set_claude_quota(on, cx));
                            cx.notify();
                        })),
                    cx,
                )
            }
            AiRow::Account => {
                let (account, signed_in): (SharedString, bool) = match session.github() {
                    GithubAccount::Login(login) => (format!("@{login}").into(), true),
                    GithubAccount::Missing => (say!("gh にログインしていません").into(), false),
                    GithubAccount::Unknown => ("".into(), false),
                };
                row()
                    .gap_2()
                    .child(
                        app_icon("github")
                            .size_4()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .id("ai-github-account")
                            .max_w(CONTROL_WIDTH)
                            .truncate()
                            .text_sm()
                            .when(!signed_in, |d| d.text_color(theme.muted_foreground))
                            .child(account)
                            .test_support(),
                    )
                    .child(feel::gloss(
                        icon_button("ai-github-read", "refresh-cw", say!("gh から読み直す"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.session.update(cx, |s, cx| s.read_github(cx));
                            })),
                    ))
                    .into_any_element()
            }
            AiRow::Watch => {
                let watch = session.watch.clone();
                let status = session.watch_status.clone();
                let busy = session.busy;
                col()
                    .items_end()
                    .gap_1()
                    .child(
                        row()
                            .gap_1()
                            .child(feel::gloss(
                                icon_button("ai-watch-now", "play", say!("今すぐチェック"))
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.session.update(cx, |s, cx| {
                                            s.check_github(cx);
                                        });
                                    })),
                            ))
                            .child(crate::render::on_off(
                                watch.enabled,
                                Switch::new("ai-watch").checked(watch.enabled).on_click(
                                    cx.listener(|this, on: &bool, _, cx| {
                                        let on = *on;
                                        this.set_watch(|w| w.enabled = on, cx);
                                    }),
                                ),
                                cx,
                            )),
                    )
                    .when_some(status, |d, status| {
                        d.child(
                            div()
                                .id("ai-watch-status")
                                .max_w(CONTROL_WIDTH)
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(status)
                                .test_support(),
                        )
                    })
                    .into_any_element()
            }
            AiRow::WatchMinutes => {
                let current = session.watch.minutes;
                let mut minutes_row = row().gap_1().flex_wrap().justify_end();
                for minutes in WATCH_MINUTES {
                    let text = malakt_core::prefs::watch_label(minutes);
                    minutes_row = minutes_row.child(
                        chip(
                            ("ai-watch-minutes", minutes as usize),
                            text,
                            current == minutes,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_watch(|w| w.minutes = minutes, cx);
                        }))
                        .test_support(),
                    );
                }
                minutes_row.into_any_element()
            }
            AiRow::WatchInstruction => row()
                .w_full()
                .gap_1()
                .items_end()
                .child(
                    div()
                        .id("ai-watch-instruction")
                        .flex_1()
                        .min_w_0()
                        .child(Textarea::new(&self.watch_input).h(px(72.)))
                        .test_support(),
                )
                .child(feel::gloss(
                    icon_button("ai-watch-save", "check", say!("保存"))
                        .on_click(cx.listener(|this, _, _, cx| this.set_watch(|_| {}, cx))),
                ))
                .into_any_element(),
        }
    }

    fn model_row(&self, at: Option<usize>, m: &SharedString, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(ix) = at else {
            return div()
                .w_full()
                .h_full()
                .flex()
                .flex_col()
                .justify_end()
                .px_2()
                .pb_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(m.clone())
                .into_any_element();
        };
        let session = self.pick.read(cx);
        let active = m.as_ref() == session.model();
        let chosen = m.clone();
        row()
            .id(("ai-model", ix))
            .w_full()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(feel::md())
            .items_center()
            .text_sm()
            .cursor_pointer()
            .when(active, |d| d.bg(theme.accent))
            .lit(theme.muted, cx)
            .active(|s| s.opacity(0.6))
            .child(
                div()
                    .w_4()
                    .flex_none()
                    .when(active, |d| d.child(app_icon("check").size_4())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(session.model_label(m)),
            )
            .children(
                session
                    .model_abilities(m)
                    .into_iter()
                    .map(|(icon, _)| app_icon(icon).size_3p5().text_color(theme.muted_foreground)),
            )
            .tooltip({
                let abilities: Vec<&str> = session
                    .model_abilities(m)
                    .into_iter()
                    .map(|(_, name)| name)
                    .collect();
                let tip: SharedString = if abilities.is_empty() {
                    m.clone()
                } else {
                    say!(
                        "{model}（{list}）",
                        model = m,
                        list = abilities.join(say!("・"))
                    )
                    .into()
                };
                move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                }
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.pick.update(cx, |s, cx| s.set_model(&chosen, cx));
                this.model_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                this.model_open = false;
                cx.notify();
            }))
            .test_support()
            .into_any_element()
    }

    fn model_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let session = self.pick.read(cx);
        let provider = session.provider;
        let groups = self.model_groups(cx);
        let none = groups.is_empty();
        let mut items: Vec<(Option<usize>, SharedString)> = Vec::new();
        let mut ix = 0usize;
        for (group, names) in groups {
            items.push((None, group));
            for m in names {
                items.push((Some(ix), m));
                ix += 1;
            }
        }
        let measured = items.iter().position(|(at, _)| at.is_some());
        let count = items.len();
        let busy = session.models_busy();
        let fault = session.models_fault().filter(|_| provider.is_agent());
        let list = uniform_list(
            "ai-model-rows",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| this.model_row(items[i].0, &items[i].1, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .with_width_from_item(measured)
        .with_sizing_behavior(ListSizingBehavior::Infer)
        .max_h(px(260.))
        .track_scroll(&self.model_scroll)
        .p_1();
        let mut models = div()
            .id("ai-model-list")
            .relative()
            .child(crate::scroll::area(
                "ai-model-list",
                &self.model_scroll,
                list,
            ))
            .child(crate::scroll::bar("ai-model-list", &self.model_scroll));
        if none && !busy {
            models = models.child(
                div()
                    .px_2()
                    .py_2()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(say!("Enter で、入力した ID を使います")),
            );
        }
        col()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .elevate(Elevation::Mid, cx)
            .child(
                row()
                    .gap_1()
                    .p_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        Input::new(&self.model_input)
                            .id("ai-model-input")
                            .aria_label(say!("モデルを検索"))
                            .small()
                            .flex_1(),
                    )
                    .when(
                        provider == Provider::Claude
                            || provider.catalog_url().is_some()
                            || provider.is_agent()
                            || session.on_chatgpt_plan(),
                        |d| {
                            let pick = self.pick.clone();
                            d.child(crate::ai_pick::refresh(
                                "ai-fetch-models",
                                busy,
                                move |cx| pick.update(cx, |s, cx| s.fetch_models(cx)),
                            ))
                        },
                    ),
            )
            .children(fault.map(|fault| crate::ai_pick::fault_line("ai-models-fault", fault, cx)))
            .child(models)
            .with_animation("ai-model-list-in", appear(), |el, delta| el.opacity(delta))
            .into_any_element()
    }

    fn shell_choice(&self, cx: &mut Context<Self>) -> Div {
        let terms = crate::term::shared(cx).read(cx);
        let chosen = terms.ai_profile.clone();
        let standard = say!(
            "標準（{name}）",
            name = malakt_ai::shell::Shell::standard().name()
        );
        let shown = match chosen {
            Some(_) => crate::term::agent_shell_label(chosen.as_deref(), cx),
            None => terms.ai_shell().name(),
        };
        profile_choice(
            "shell-choice",
            chosen,
            standard,
            shown,
            say!("標準に戻す"),
            Rc::new(|id, cx| {
                crate::term::shared(cx).update(cx, |terms, cx| terms.set_ai_profile(id, cx))
            }),
            cx,
        )
    }

    fn acp_shell_choice(&self, cx: &mut Context<Self>) -> Div {
        let terms = crate::term::shared(cx).read(cx);
        let chosen = terms.acp_profile.clone();
        let standard = say!("標準（{name}）", name = terms.standard_acp_shell().name());
        let shown = match chosen {
            Some(_) => crate::term::agent_shell_label(chosen.as_deref(), cx),
            None => standard.clone(),
        };
        profile_choice(
            "acp-shell-choice",
            chosen,
            standard,
            shown,
            say!("標準に戻す"),
            Rc::new(|id, cx| {
                crate::term::shared(cx).update(cx, |terms, cx| terms.set_acp_profile(id, cx))
            }),
            cx,
        )
    }

    fn agent_shell_choice(&self, cx: &mut Context<Self>) -> Div {
        let chosen = self.pick.read(cx).agent_profile.clone();
        let follow = crate::term::agent_shell_choices(cx)
            .into_iter()
            .next()
            .map(|(label, _)| label)
            .unwrap_or_default();
        let shown = match chosen {
            Some(_) => crate::term::agent_shell_label(chosen.as_deref(), cx),
            None => follow.clone(),
        };
        let settings = cx.entity().downgrade();
        profile_choice(
            "agent-shell-choice",
            chosen,
            follow,
            shown,
            say!("標準に戻す"),
            Rc::new(move |id, cx| {
                let _ = settings.update(cx, |this, cx| this.set_agent_shell(id, cx));
            }),
            cx,
        )
    }

    fn usage_shell_choice(&self, cx: &mut Context<Self>) -> Div {
        let watched = crate::usage::Watched::of(self.pick.read(cx), cx);
        watched.look("see", cx);
        let terms = crate::term::shared(cx).read(cx);
        let chosen = terms.usage_profile.clone();
        let follow = say!("AI のタブと同じ（{name}）", name = terms.ai_shell().name());
        let shown = match chosen {
            Some(_) => crate::term::agent_shell_label(chosen.as_deref(), cx),
            None => follow.clone(),
        };
        profile_choice(
            "usage-shell-choice",
            chosen,
            follow,
            shown,
            say!("AI のタブと同じにする"),
            Rc::new(|id, cx| {
                crate::term::shared(cx).update(cx, |terms, cx| terms.set_usage_profile(id, cx))
            }),
            cx,
        )
    }

    pub fn wanting(&self, narrow: bool, cx: &mut Context<Self>) -> Option<Div> {
        self.fitting.as_ref()?;
        let theme = cx.theme().clone();
        let asked = [AiRow::Custom, AiRow::Server, AiRow::ChatGpt, AiRow::Key];
        let rows: Vec<AiRow> = asked
            .into_iter()
            .filter(|r| r.shown_for(self.pick.read(cx), cx))
            .collect();
        let mut card = crate::render::setting_card(cx);
        for (ix, row_kind) in rows.into_iter().enumerate() {
            let control = self.control(row_kind, narrow, cx);
            card = card.child(crate::render::setting_line(
                row_kind.name(),
                row_kind.note(),
                control,
                row_kind.wide(),
                ix == 0,
                narrow,
                false,
                &theme,
            ));
        }
        Some(card)
    }

    pub fn render_all(&self, narrow: bool, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let mut all = col().gap_4();
        let fits = |group: &AiGroup| self.fitting.is_none() || *group == AiGroup::Model;
        for group in AiGroup::ALL.into_iter().filter(fits) {
            let rows: Vec<AiRow> = AiRow::ALL
                .into_iter()
                .filter(|r| r.group() == group && r.shown_for(self.pick.read(cx), cx))
                .collect();
            let single = rows.len() == 1;
            let mut card = crate::render::setting_card(cx);
            for (ix, row_kind) in rows.into_iter().enumerate() {
                let control = self.control(row_kind, narrow, cx);
                let repeated = single && row_kind.name() == group.label();
                card = card.child(crate::render::setting_line(
                    if repeated { "" } else { row_kind.name() },
                    row_kind.note(),
                    control,
                    row_kind.wide(),
                    ix == 0,
                    narrow,
                    false,
                    &theme,
                ));
            }
            all = all.child(
                col()
                    .gap_2()
                    .child(
                        div()
                            .px_1()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(group.label()),
                    )
                    .child(card),
            );
        }
        all
    }
}

impl Render for AiSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_inputs(window, cx);
        let narrow = window.viewport_size().width < crate::render::NARROW;
        self.render_all(narrow, cx)
            .id("ai-settings-body")
            .track_focus(&self.focus)
    }
}

type SetProfile = Rc<dyn Fn(Option<&str>, &mut App)>;

fn profile_choice(
    id: &'static str,
    chosen: Option<String>,
    unset: String,
    shown: String,
    reset_tip: &'static str,
    set: SetProfile,
    cx: &mut Context<AiSettings>,
) -> Div {
    let terms = crate::term::shared(cx).read(cx);
    let mut options: Vec<(SharedString, bool, Option<String>)> =
        vec![(unset.into(), chosen.is_none(), None)];
    for profile in terms.profiles() {
        options.push((
            profile.name.clone().into(),
            chosen.as_deref() == Some(profile.id.as_str()),
            Some(profile.id.clone()),
        ));
    }
    let muted = cx.theme().muted_foreground;
    let menu = button(id)
        .outline()
        .w_full()
        .h_8()
        .child(
            row()
                .min_w_0()
                .gap_2()
                .child(
                    div()
                        .id(SharedString::from(format!("{id}-name")))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .aria_label(shown.clone())
                        .child(shown)
                        .test_support(),
                )
                .child(app_icon("chevron-down").small().text_color(muted)),
        )
        .pop_menu({
            let set = set.clone();
            move |mut menu, _, _| {
                for (label, checked, id) in options.iter().cloned() {
                    let set = set.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(checked)
                            .on_click(move |_, _, cx| set(id.as_deref(), cx)),
                    );
                }
                menu
            }
        });
    row()
        .gap_1()
        .child(
            div()
                .w(CONTROL_WIDTH)
                .min_w_0()
                .flex()
                .justify_end()
                .child(menu),
        )
        .child(feel::gloss_when(
            chosen.is_some(),
            button(SharedString::from(format!("{id}-reset")))
                .icon(app_icon("rotate-ccw"))
                .ghost()
                .small()
                .tooltip(reset_tip)
                .when(chosen.is_none(), |b| b.invisible().disabled(true))
                .on_click(move |_, _, cx| set(None, cx)),
        ))
}
