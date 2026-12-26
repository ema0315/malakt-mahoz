use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{Disableable, TestSupportExt};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_plugins::shelf::{change, renewed};
use malakt_plugins::{fetch, Fetched, Reply, ShelfChange, State};
use malakt_words::say;

use crate::feel;
use crate::fonts::MonoFont;
use crate::plugins::{allowed_lines, get, refresh};
use crate::press::button;
use crate::render::{app_icon, col, px, row};
use crate::state::{MainView, SubModal};

const TIME: Duration = Duration::from_secs(60);

type Ask = dyn Fn(&str, &str, u64) -> Result<Reply, String> + Send + Sync;

#[derive(Clone)]
pub struct Net(pub Arc<Ask>);

impl Global for Net {}

fn ask(url: &str, accept: &str, max: u64) -> Result<Reply, String> {
    use std::io::Read;
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_global(Some(TIME))
        .user_agent("malakt-mahoz")
        .build()
        .into();
    let mut response = agent
        .get(url)
        .header("accept", accept)
        .call()
        .map_err(|e| malakt_ai::reach::unreached(url, &e))?;
    let location = response.headers().get("location");
    let location = location.and_then(|to| to.to_str().ok()).map(str::to_owned);
    let mut body = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(max + 1)
        .read_to_end(&mut body)
        .map_err(|e| say!("{url} を読めませんでした: {e}", url, e))?;
    Ok(Reply {
        status: response.status().as_u16(),
        location,
        body,
    })
}

#[derive(Default)]
pub struct Adding {
    inputs: Option<(Entity<InputState>, Entity<InputState>)>,
    subscriptions: Vec<Subscription>,
    turn: usize,
    busy: Option<String>,
    pub fetched: Option<Fetched>,
}

impl Adding {
    pub fn fetches(&self, id: &str) -> bool {
        self.busy.as_deref() == Some(id)
    }
}

impl MainView {
    pub fn ask_plugin_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = cx.new(|cx| InputState::new(window, cx).placeholder("https://"));
        let version = cx.new(|cx| InputState::new(window, cx).placeholder(say!("最新")));
        let entered = |input: &Entity<InputState>, cx: &mut Context<Self>| {
            cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.fetch_typed_plugin(cx);
                }
            })
        };
        self.plugin_net.subscriptions = vec![entered(&url, cx), entered(&version, cx)];
        url.update(cx, |input, cx| input.focus(window, cx));
        self.plugin_net.inputs = Some((url, version));
        self.plugin_net.turn += 1;
        self.plugin_net.busy = None;
        self.error = None;
        self.sub_modal = Some(SubModal::FetchPlugin);
        cx.notify();
    }

    fn fetch_typed_plugin(&mut self, cx: &mut Context<Self>) {
        let Some((url, version)) = &self.plugin_net.inputs else {
            return;
        };
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let (url, version) = (text(url), text(version));
        if !url.is_empty() && self.plugin_net.busy.is_none() {
            self.fetch_plugin(String::new(), url, version, cx);
        }
    }

    pub fn update_plugin(&mut self, id: &str, cx: &mut Context<Self>) {
        let origin = get(cx).plugin(id).and_then(|found| found.origin.clone());
        let Some(origin) = origin.filter(|_| self.plugin_net.busy.is_none()) else {
            return;
        };
        let version = origin.version.unwrap_or_default();
        self.fetch_plugin(id.to_owned(), origin.url, version, cx);
    }

    fn fetch_plugin(&mut self, id: String, url: String, version: String, cx: &mut Context<Self>) {
        let asked = self.sub_modal;
        self.plugin_net.turn += 1;
        self.plugin_net.busy = Some(id.clone());
        self.error = None;
        cx.notify();
        let turn = self.plugin_net.turn;
        let net = cx.try_global::<Net>().cloned();
        let net = net.unwrap_or_else(|| Net(Arc::new(ask)));
        let work = cx.background_spawn(async move {
            let send = |url: &_, accept: &str, max: u64| (net.0)(&format!("{url}"), accept, max);
            fetch(&send, &url, &version)
        });
        cx.spawn(async move |this, cx| {
            let fetched = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.plugin_net.turn != turn {
                    return;
                }
                this.plugin_net.busy = None;
                cx.notify();
                if this.sub_modal != asked || this.modal != crate::state::Modal::Appearance {
                    return;
                }
                if let Err(error) = fetched.and_then(|fetched| this.offer_plugin(&id, fetched, cx))
                {
                    this.error = Some(error.into());
                }
            });
        })
        .detach();
    }

    fn offer_plugin(
        &mut self,
        id: &str,
        fetched: Fetched,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        refresh(cx);
        let m = &fetched.manifest;
        if !id.is_empty() && m.id != id {
            return Err(say!("取得したプラグインの ID が違います: {id}", id = m.id));
        }
        let same = renewed(get(cx), &fetched)?.is_some_and(|old| old.hash == fetched.origin.hash);
        if same {
            let name = m.name.clone();
            self.keep(fetched, cx)?;
            self.sub_modal = None;
            self.show_notice(say!("プラグイン「{name}」は最新です", name).into());
            return Ok(());
        }
        self.plugin_net.fetched = Some(fetched);
        self.sub_modal = Some(SubModal::KeepPlugin);
        Ok(())
    }

    fn keep(&mut self, fetched: Fetched, cx: &mut Context<Self>) -> Result<(), String> {
        if !self.unlocked(cx) {
            return Err(say!("アプリがロックされています").into());
        }
        refresh(cx);
        let plugins = get(cx).clone();
        let kept = self.db.update(cx, |db, cx| {
            cx.notify();
            change(
                &mut db.store,
                &plugins,
                ShelfChange::Keep(Box::new(fetched)),
            )
        });
        refresh(cx);
        cx.notify();
        kept
    }

    fn renews(&self, cx: &App) -> Option<(String, String, State)> {
        let fetched = self.plugin_net.fetched.as_ref()?;
        let plugins = get(cx);
        let old = plugins.plugin(&fetched.manifest.id)?;
        let m = &old.manifest;
        Some((m.name.clone(), m.version.clone(), plugins.state(old)))
    }

    fn confirm_keep_plugin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.renews(cx) {
            Some((name, _, State::On)) if self.lock_enabled(cx) => self.with_passkey(
                &say!("プラグイン「{name}」を更新する", name),
                window,
                cx,
                |this, cx| this.keep_plugin(cx),
            ),
            _ => self.keep_plugin(cx),
        }
    }

    fn keep_plugin(&mut self, cx: &mut Context<Self>) {
        if self.sub_modal != Some(SubModal::KeepPlugin) {
            return;
        }
        let Some(fetched) = self.plugin_net.fetched.clone() else {
            return;
        };
        let name = fetched.manifest.name.clone();
        let renewed = self.renews(cx).is_some();
        match self.keep(fetched, cx) {
            Ok(()) => {
                self.sub_modal = None;
                let notice = match renewed {
                    true => say!("プラグイン「{name}」を更新しました", name),
                    false => say!("プラグイン「{name}」を追加しました", name),
                };
                self.show_notice(notice.into());
            }
            Err(error) => self.error = Some(error.into()),
        }
        cx.notify();
    }

    fn close_plugin_net(&mut self, cx: &mut Context<Self>) {
        self.plugin_net.turn += 1;
        self.plugin_net.busy = None;
        self.error = None;
        self.sub_modal = None;
        cx.notify();
    }

    fn net_error(&self, cx: &App) -> Option<Div> {
        let error = self.error.clone()?;
        let danger = cx.theme().danger;
        Some(div().text_sm().text_color(danger).child(error))
    }

    pub(crate) fn plugin_url_dialog(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let Some((url, version)) = &self.plugin_net.inputs else {
            return col();
        };
        let field = |id: &'static str, name: &'static str, input: &Entity<InputState>| {
            col()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(name),
                )
                .child(Input::new(input).id(id).aria_label(name))
        };
        let busy = self.plugin_net.fetches("");
        col()
            .gap_3()
            .child(field("plugin-url", "URL", url))
            .child(field("plugin-version", say!("バージョン"), version))
            .children(self.net_error(cx))
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("plugin-url-cancel")
                            .label(say!("キャンセル"))
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.close_plugin_net(cx))),
                    ))
                    .child(feel::gloss(
                        button("plugin-url-fetch")
                            .icon(app_icon("download"))
                            .label(say!("取得"))
                            .primary()
                            .loading(busy)
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.fetch_typed_plugin(cx))),
                    )),
            )
    }

    pub(crate) fn plugin_warning(&self, cx: &mut Context<Self>) -> (String, Div) {
        let theme = cx.theme().clone();
        let Some(fetched) = &self.plugin_net.fetched else {
            return (say!("プラグイン").into(), col());
        };
        let (m, origin) = (&fetched.manifest, &fetched.origin);
        let old = get(cx).plugin(&m.id).map(|found| &found.manifest);
        let title = match old {
            Some(old) => format!("{} {} → {}", m.name, old.version, m.version),
            None => format!("{} {}", m.name, m.version),
        };
        let source = |id: &'static str, icon: &'static str, text: String| {
            row()
                .id(id)
                .gap_2()
                .text_sm()
                .child(app_icon(icon).size_4().text_color(theme.muted_foreground))
                .child(div().flex_1().min_w_0().mono_font(cx).child(text))
                .test_support()
        };
        let version = match &origin.version {
            Some(version) if *version != origin.revision => {
                format!("{version} ({})", origin.short_revision())
            }
            _ => origin.short_revision().to_owned(),
        };
        let body = col()
            .gap_4()
            .child(
                row()
                    .id("plugin-warning")
                    .gap_2()
                    .p_3()
                    .rounded(feel::md())
                    .bg(theme.warning.opacity(0.16))
                    .text_sm()
                    .child(
                        app_icon("triangle-exclamation-point")
                            .size_4()
                            .text_color(theme.warning),
                    )
                    .child(div().flex_1().min_w_0().child(say!(
                        "ネット上のプラグインです。入手元を信頼できるときだけ追加してください"
                    )))
                    .test_support(),
            )
            .child(
                col()
                    .gap_2()
                    .child(source("plugin-source", "link", origin.url.clone()))
                    .when_some(origin.landed.clone(), |d, to| {
                        d.child(source("plugin-source-landed", "corner-down-right", to))
                    })
                    .child(source("plugin-revision", "tag", version)),
            )
            .when(!m.description.is_empty(), |d| {
                d.child(div().text_sm().child(m.description.clone()))
            })
            .child(allowed_lines(m, old, cx))
            .children(self.net_error(cx))
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("plugin-keep-cancel")
                            .label(say!("キャンセル"))
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.close_plugin_net(cx))),
                    ))
                    .child(feel::gloss(
                        button("plugin-keep")
                            .icon(app_icon("puzzle"))
                            .label(match old {
                                Some(_) => say!("更新する"),
                                None => say!("追加する"),
                            })
                            .primary()
                            .disabled(self.verifying(cx))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.confirm_keep_plugin(window, cx)
                            })),
                    )),
            );
        (title, body)
    }
}
