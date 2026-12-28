use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_words::say;

use crate::download_rules::{self, Rules, DEFAULT_PATTERN};
use crate::edits::newer;
use crate::feel;
use crate::render::{app_icon, col, row};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadRow {
    Folder,
    Ask,
    Subfolder,
}

pub struct DownloadSettings {
    pattern: Entity<InputState>,
    pattern_loaded: String,
    error: Option<(DownloadRow, String)>,
    _subscriptions: Vec<Subscription>,
}

impl DownloadSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let downloads = crate::downloads::shared(cx);
        let shown = downloads
            .read(cx)
            .rules
            .subfolder
            .clone()
            .unwrap_or_else(|| DEFAULT_PATTERN.to_owned());
        let pattern_loaded = shown.clone();
        let pattern = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(DEFAULT_PATTERN);
            input.set_value(shown, window, cx);
            input
        });
        let subscriptions = vec![
            cx.observe_in(&downloads, window, |this, _, window, cx| {
                this.sync_pattern(window, cx);
                cx.notify();
            }),
            cx.subscribe(&pattern, |this, input, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let rules = crate::downloads::shared(cx).read(cx).rules.clone();
                if rules.subfolder.is_none() {
                    return;
                }
                let text = input.read(cx).value().trim().to_string();
                this.apply(
                    DownloadRow::Subfolder,
                    Rules {
                        subfolder: Some(text),
                        ..rules
                    },
                    cx,
                );
            }),
        ];
        Self {
            pattern,
            pattern_loaded,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    fn sync_pattern(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = crate::downloads::shared(cx)
            .read(cx)
            .rules
            .subfolder
            .clone()
        else {
            return;
        };
        let shown = self.pattern.read(cx).value();
        if let Some(pattern) = newer(&shown, &mut self.pattern_loaded, now) {
            self.pattern
                .update(cx, |s, cx| s.set_value(pattern, window, cx));
        }
    }

    fn apply(&mut self, at: DownloadRow, rules: Rules, cx: &mut Context<Self>) {
        let saved =
            crate::downloads::shared(cx).update(cx, |downloads, cx| downloads.set_rules(rules, cx));
        self.error = saved.err().map(|e| (at, e));
        cx.notify();
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(say!("保存先にする").into()),
        });
        cx.spawn(async move |this, cx| {
            let folder = match chosen.await {
                Ok(Ok(Some(mut paths))) if !paths.is_empty() => paths.remove(0),
                Ok(Ok(_)) => return,
                Ok(Err(e)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.error = Some((
                            DownloadRow::Folder,
                            say!("保存先のフォルダを選べませんでした: {e}", e),
                        ));
                        cx.notify();
                    });
                    return;
                }
                Err(_) => return,
            };
            let _ = this.update(cx, |this, cx| {
                let rules = crate::downloads::shared(cx).read(cx).rules.clone();
                this.apply(
                    DownloadRow::Folder,
                    Rules {
                        folder: Some(folder),
                        ..rules
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    pub fn control(&mut self, at: DownloadRow, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let rules = crate::downloads::shared(cx).read(cx).rules.clone();
        let error = self
            .error
            .as_ref()
            .filter(|(row, _)| *row == at)
            .map(|(_, e)| e.clone());
        let error_line = |id: &'static str| {
            error.clone().map(|e| {
                div()
                    .id(id)
                    .text_xs()
                    .text_color(theme.danger)
                    .child(e)
                    .test_support()
            })
        };
        match at {
            DownloadRow::Folder => {
                let shown = crate::downloads::root_dir(cx).display().to_string();
                col()
                    .items_end()
                    .gap_1()
                    .child(
                        row()
                            .max_w_full()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div().min_w_0().max_w(px(320.)).child(feel::gloss(
                                    button("download-folder")
                                        .outline()
                                        .small()
                                        .max_w_full()
                                        .tooltip(shown.clone())
                                        .child(
                                            row()
                                                .min_w_0()
                                                .gap_2()
                                                .child(app_icon("folder").small())
                                                .child(div().min_w_0().truncate().child(shown)),
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.choose_folder(cx)),
                                        ),
                                )),
                            )
                            .child(feel::gloss_when(
                                rules.folder.is_some(),
                                button("download-folder-reset")
                                    .icon(app_icon("rotate-ccw"))
                                    .ghost()
                                    .small()
                                    .tooltip(say!("標準（OS のダウンロードのフォルダ）に戻す"))
                                    .when(rules.folder.is_none(), |b| b.invisible().disabled(true))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let rules =
                                            crate::downloads::shared(cx).read(cx).rules.clone();
                                        this.apply(
                                            DownloadRow::Folder,
                                            Rules {
                                                folder: None,
                                                ..rules
                                            },
                                            cx,
                                        );
                                    })),
                            )),
                    )
                    .children(error_line("download-folder-error"))
                    .into_any_element()
            }
            DownloadRow::Ask => crate::render::on_off(
                rules.ask,
                Switch::new("download-ask")
                    .checked(rules.ask)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        let rules = crate::downloads::shared(cx).read(cx).rules.clone();
                        this.apply(DownloadRow::Ask, Rules { ask: *on, ..rules }, cx);
                    })),
                cx,
            ),
            DownloadRow::Subfolder => {
                let on = rules.subfolder.is_some();
                let preview = rules.subfolder.as_deref().map(|pattern| {
                    match download_rules::subfolder(pattern, download_rules::today()) {
                        Ok(path) => crate::downloads::root_dir(cx)
                            .join(path)
                            .display()
                            .to_string(),
                        Err(e) => e,
                    }
                });
                col()
                    .items_end()
                    .gap_2()
                    .child(
                        row()
                            .max_w_full()
                            .min_w_0()
                            .gap_3()
                            .child(
                                div()
                                    .id("download-pattern")
                                    .w(px(220.))
                                    .min_w_0()
                                    .child(
                                        Input::new(&self.pattern)
                                            .small()
                                            .disabled(!on)
                                            .aria_label(say!("日付のフォルダの形式")),
                                    )
                                    .test_support(),
                            )
                            .child(crate::render::on_off(
                                on,
                                Switch::new("download-subfolder").checked(on).on_click(
                                    cx.listener(|this, on: &bool, _, cx| {
                                        let rules =
                                            crate::downloads::shared(cx).read(cx).rules.clone();
                                        let subfolder = on.then(|| {
                                            let text =
                                                this.pattern.read(cx).value().trim().to_string();
                                            if text.is_empty() {
                                                DEFAULT_PATTERN.to_owned()
                                            } else {
                                                text
                                            }
                                        });
                                        this.apply(
                                            DownloadRow::Subfolder,
                                            Rules { subfolder, ..rules },
                                            cx,
                                        );
                                    }),
                                ),
                                cx,
                            )),
                    )
                    .when_some(preview.filter(|_| error.is_none()), |d, preview| {
                        d.child(
                            div()
                                .id("download-pattern-preview")
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(preview)
                                .test_support(),
                        )
                    })
                    .children(error_line("download-pattern-error"))
                    .into_any_element()
            }
        }
    }
}
