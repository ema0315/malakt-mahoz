# 機能台帳

これまでに作った機能と、それを確かめるテストの一覧です。機能を足す・作り直すときは、ここに書いてあるテストが通ったままか、置き場所ごとに効いているかを確かめます。考え方は [主体と置き場所](subjects.md) にあります。

- 「テスト」の欄のテストは、どれもリポジトリにあります（`crates/app/tests/places.rs` の `every_feature_in_the_ledger_has_its_tests` が確かめる）。テストのない機能は書けません
- 機能を足す PR では、テストと一緒にこの台帳に行を足します。テストの名前を変えたら、ここも変えます
- `every_place_…` のテストは、右・窓・窓のペイン・ペイン・別のプロセスの窓の 5 か所で同じ操作を確かめます（`crates/app/tests/bot_state.rs` の `every_place!`）
- `every_task_place_…` はタスクの画面をメイン・ペイン・別・別のプロセスの窓の 4 か所に（`crates/app/tests/ui.rs`）、`every_shell_place_…` はターミナルとブラウザを横・ペイン・別・別のプロセスの窓の 4 か所に置いて確かめます（`crates/app/tests/term.rs`、`browser.rs`）

置き場所の書き方:

| 書き方 | 置き場所 |
| --- | --- |
| 右 | タスクの画面の右に出した bot |
| メイン | ウィンドウのタスクの画面（分けていないところ） |
| 横 | チャットの横に出したシェルの場所（ターミナル・ブラウザ） |
| 窓 | bots のウィンドウ |
| 窓のペイン | bots のウィンドウを分けたペイン |
| ペイン | タスクの画面を分けたペイン |
| 別 | ペインを出した別ウィンドウ、追加のウィンドウ |
| どこでも | その主体を置けるすべての場所 |

## bot と会話

| 機能 | PR | 置き場所 | テスト |
| --- | --- | --- | --- |
| 会話の一覧に全 bot の会話を出し、押すとその場所で開く | #301 #310 #337 | どこでも | `every_place_lists_every_chat_and_opens_it_here` |
| 会話の一覧の上の bot で、その場所の bot を替える | #339 | どこでも | `every_place_switches_its_bot_here`、`the_chat_list_switches_bots_and_shows_the_last_message` |
| 新しいチャット（前の会話は一覧に残る） | #66 | どこでも | `every_place_starts_a_new_chat_here` |
| 会話の一覧のごみ箱で会話を消す | #66 | どこでも | `every_place_deletes_a_chat_here` |
| タスク・ワークスペースを落として添える | #59 #161 #379 | どこでも | `a_task_dropped_on_the_chat_is_attached`、`a_workspace_dropped_on_the_chat_is_attached`、`workspaces_and_tasks_are_dropped_on_bots_in_panes_and_other_windows` |
| 貼ったタスク・ワークスペースのリンクを添える | #95 #161 | どこでも | `a_pasted_task_link_is_attached`、`a_workspace_is_attached_from_the_menu_or_a_pasted_link`、`workspace_links_attach_without_a_limit` |
| 貼ったコメントのリンクを添える（本文・書いた人・時刻・所属のタスクを渡す） | #394 | どこでも | `every_place_attaches_a_pasted_comment_link_here`、`a_copied_comment_link_is_attached_and_opens_the_comment` |
| 返事のタスク・issue・PR をチップにし、押すとそのウィンドウでタスクを開く（詳細のメニューの分割・タブはそのウィンドウのペインに出す。ワークスペースのチップは、いちばん最近使ったタスクの画面のウィンドウで開き、なければ新しく開く） | #278 #377 | どこでも | `a_task_in_a_reply_is_a_chip_that_opens_the_task`、`issues_and_prs_in_a_reply_are_chips_that_open_the_task`、`a_task_chip_in_a_chat_window_opens_the_task_in_that_window`、`a_workspace_chip_in_a_chat_window_opens_the_workspace_in_a_task_window`、`refs_open_the_task_that_has_them` |
| 選択肢をボタンで出す（返事のすぐ後ろ） | #238 #265 #365 #381 | どこでも | `the_bot_offers_choices_as_buttons`、`choices_come_after_the_tool_results_and_the_reply`、`choices_cannot_come_without_a_reply`、`choices_only_follow_a_reply` |
| 並列の行は頼んだ bot の会話にだけ出す | #310 #378 | どこでも | `the_parallel_row_shows_only_the_bot_that_asked`、`a_parallel_chat_shows_only_with_the_bot_that_started_it`、`the_work_of_a_bot_shows_only_in_its_own_panes` |
| 自動の実行と失敗の行はメインの bot の会話にだけ出す | #378 | どこでも | `the_work_of_a_bot_shows_only_in_its_own_panes`、`automatic_runs_stay_out_of_the_chat`、`a_failed_run_stays_until_it_is_dismissed` |
| 考え中でも送れ、続きか並列かを振り分ける | #104 #277 #279 #287 #391 | どこでも | `a_new_request_while_thinking_runs_in_parallel`、`a_follow_up_while_thinking_cuts_in_between_tools`、`the_chips_switch_between_follow_up_and_parallel`、`an_arrow_message_moves_the_waiting_follow_up_to_parallel`、`the_router_can_move_the_waiting_follow_up`、`the_arrow_points_at_the_newest_waiting_message_only`、`a_failed_routing_falls_back_to_a_follow_up`、`the_router_moves_the_numbered_waiting_message`、`a_pane_bot_sends_a_waiting_follow_up_to_parallel` |
| 送信待ちの発言の「並列にする」で今の実行を止めずに並列で始め、発言のリンクか並列の行の「続きにする」で頼んだ会話の続きに戻す | #277 #391 #400 | どこでも | `every_place_sends_a_waiting_follow_up_to_parallel_here`、`the_chips_switch_between_follow_up_and_parallel`、`a_pane_bot_takes_its_parallel_chat_back_as_a_follow_up` |
| 考え中に送った発言を、送った瞬間に会話へ出す（送信待ちの書き直し・取り消し、止めたら未送信を出して読んでいないことを知らせる・開き直しても残る） | #400 | どこでも | `a_message_sent_while_thinking_shows_in_the_chat_at_once`、`a_waiting_message_can_be_edited_or_cancelled`、`stopping_tells_the_bot_about_unread_messages`、`waiting_files_show_in_the_chat_and_can_be_cancelled`、`a_bot_reaction_skips_messages_it_has_not_read`、`every_place_sends_a_waiting_follow_up_to_parallel_here` |
| 続きはリンクの中身・添えたタスクと一緒にツールの合間に差し込み、エージェントを待っている間もすぐ bot に渡す | #391 | どこでも | `a_follow_up_with_a_link_cuts_in_with_its_contents`、`a_follow_up_with_a_task_cuts_in_with_the_task`、`a_follow_up_reaches_the_bot_before_any_agent_finishes` |
| 「ストップ」で止める、止めた依頼を残す | #263 #316 | どこでも | `a_stop_message_while_thinking_stops_at_once`、`a_message_that_stops_the_work_cuts_in_at_once`、`a_request_stopped_while_reading_a_link_stays_in_the_conversation`、`the_stop_button_cancels_a_pending_confirmation` |
| 並列の会話を別ウィンドウで見て続きを頼む | #297 | どこでも | `a_parallel_chat_takes_more_requests_in_its_own_window` |
| 並列の会話はコマンドを確認なしで実行する | #330 | どこでも | `a_parallel_chat_runs_commands_without_asking`、`a_parallel_chat_deletes_after_asking_in_the_main_chat` |
| 自分の発言をその場で書き直す | #303 | どこでも | `an_edited_message_is_read_again_by_the_bot`、`an_edit_while_thinking_cuts_in_between_tools`、`an_edit_before_a_stop_is_told_with_the_next_message`、`an_edit_while_agents_still_run_reaches_the_bot_at_once` |
| 返事を書いている途中から出す | #352 | どこでも | `replies_show_while_they_are_written` |
| 返事・自分の発言を選んでコピー、右クリックのメニュー | #32 #154 #157 | どこでも | `own_messages_can_be_selected_and_copied`、`the_message_menu_copies_the_selection_or_the_whole_message`、`the_selection_follows_the_characters` |
| 表示した Markdown（返事・説明・コメント）を選んでコピーすると、元の書き方（`## 見出し`、`**太字**`、`- 箇条書き`、URL）が入る | #397 | どこでも、詳細 | `every_place_copies_markdown_as_written`、`every_task_place_copies_markdown_as_written`、`copies_back_what_was_written`、`copies_chips_and_task_links_as_written` |
| リアクション | #230 #253 | どこでも | `reactions_go_on_messages_from_the_user_and_the_bot`、`the_bot_hears_reactions_and_answers_only_when_needed` |
| 画像・ファイルを添えて送る | #185 #261 | どこでも | `files_are_attached_by_drop_and_paste`、`small_images_pass_through_unchanged` |
| 入力欄の下でサービス・モデル・考える深さを選ぶ | #97 #134 #266 #321 | どこでも | `model_and_effort_are_picked_under_the_input`、`a_bot_in_a_pane_uses_and_keeps_its_own_ai`、`each_bot_keeps_its_own_ai` |
| ツールの行を畳み、かかっている時間を出す | #271 #286 | どこでも | `tool_runs_fold_into_one_row`、`chat_elapsed_counts_seconds_then_minutes_then_hours` |
| bot の会話の出力（AI のタブ）は見たいときだけ開く | #367 #368 | どこでも | `the_ai_terminal_opens_only_when_asked`、`a_bot_pane_opens_its_own_terminal` |
| 日時の区切りと上のバーの bot のボタン | #229 #268 | どこでも | `the_chat_shows_the_bot_in_the_middle_and_times_between_messages`、`chat_time_breaks_come_when_the_day_changes` |
| 狭いチャットでもボタンが重ならない | #36 #233 | どこでも | `the_top_bar_keeps_its_buttons_apart_in_a_narrow_chat` |
| 会話の一覧を左から重ねる・広いチャットでは並べる | #301 #302 #337 | 右、窓 | `the_chat_list_slides_over_a_narrow_chat`、`the_chat_list_sits_beside_a_wide_chat` |
| 設定・会話・実行履歴の × でチャットに戻る | #254 | どこでも | `the_x_on_a_sub_screen_goes_back_to_the_chat` |
| Enter で送り Shift+Enter で改行 | #31 | どこでも | `enter_sends_and_shift_enter_breaks_the_line` |
| 空の会話から bot のアイコンと名前を変える | #308 | どこでも | `the_empty_chat_changes_the_icon_and_name_of_the_bot` |
| bot ごとのインストラクション・覚えたこと・会話 | #212 #229 | どこでも | `each_bot_talks_with_its_own_instructions_and_chats`、`each_chat_stays_with_the_bot_it_was_held_with` |
| bot の設定を保存して読み直す・開いて閉じても変えない・外の書き換えを上書きしない | #316 #320 #335 | 右、カスタマイズ | `opening_and_closing_settings_changes_no_bot`、`what_is_written_in_settings_is_saved_to_that_bot_and_read_back`、`what_is_written_is_saved_when_the_settings_close`、`open_settings_do_not_overwrite_a_bot_changed_elsewhere`、`two_open_settings_do_not_overwrite_each_other`、`a_bot_changed_by_the_ai_survives_open_settings`、`what_is_being_typed_survives_a_change_elsewhere` |
| bot を消す・覚えたことを消す | #212 | カスタマイズ | `deleting_a_bot_removes_only_that_bot`、`forgetting_removes_one_memory_of_that_bot` |
| bot の画像のアイコン | #212 | カスタマイズ | `a_bot_can_use_an_image_as_its_icon`、`a_bot_image_stays_after_a_day_and_after_reopening`、`images_are_not_removed_even_when_nothing_uses_them`、`export_and_import_carry_bot_images` |
| bot と会話をアプリの開き直しで戻す | #18 #320 | 右、窓 | `the_bot_and_its_chat_come_back_after_a_restart`、`the_chat_comes_back_after_a_restart`、`a_saved_chat_is_shown_at_startup` |
| メインの bot（bot を決めていない仕事をする） | #306 #359 #360 | どこでも | `work_without_a_bot_goes_to_the_main_bot`、`automatic_work_uses_the_ai_of_the_main_bot`、`the_main_bot_is_the_chosen_one_or_the_first` |
| bot がほかの bot に指示を送る・作業を分ける | #315 #317 #323 | どこでも | `a_bot_sends_an_instruction_to_another_bot`、`asking_a_missing_bot_fails_with_the_reason`、`stopping_the_asking_bot_stops_the_asked_bot`、`a_bot_splits_its_work_into_conversations_of_its_own`、`bots_asked_in_one_reply_run_at_the_same_time`、`an_asked_bot_deletes_after_asking_in_the_main_chat` |
| bot の確認を上書きしない | #324 | どこでも | `a_stopped_bots_confirmation_gives_way_to_the_next` |
| 会話を切り替えても実行を止めない | #296 #298 | どこでも | `a_bot_stays_working_while_its_chat_runs_behind`、`opening_another_chat_and_coming_back_shows_the_progress`、`a_new_chat_keeps_the_running_agents_going`、`a_typed_command_finishes_after_a_new_chat` |
| 毎日の声かけ | #217 | どこでも | `bots_check_in_every_day_and_the_notice_opens_the_chat`、`a_check_in_set_after_its_time_starts_the_next_day` |
| ルーティン | #284 #292 | ワークスペースの設定 | `a_routine_runs_as_its_bot_in_the_workspace_and_notifies`、`a_failed_routine_is_reported_in_a_notice`、`a_routine_runs_on_its_bot_or_its_own_ai` |
| 左のメニューの bot（足す・押す・出ているペインに移る） | #270 #281 #373 | 左のメニュー | `bots_in_the_sidebar`、`a_bot_in_the_sidebar_brings_its_pane_forward` |
| 動いている bot のアイコンを動かす（画面を作り直さない） | #311 #322 | どこでも | `a_moving_icon_does_not_redraw_the_window` |
| bot をペインに置き、いくつも並べる | #314 | ペイン、窓のペイン | `bots_sit_in_panes_side_by_side_with_their_own_chats`、`bots_side_by_side_line_up_in_their_cards` |
| bots のウィンドウを Ctrl+B でペインに分ける・戻す | #338 #348 | 窓 | `the_bot_window_splits_into_panes_with_ctrl_b`、`the_panes_of_the_bots_window_come_back`、`the_window_chat_stays_while_its_heir_is_shown_twice` |
| bot のペインを会話ごと別ウィンドウに出す | #338 | ペイン、窓のペイン | `a_bot_pane_moves_to_its_own_window_with_its_chat` |
| 会話の一覧をペインに置く | #375 | ペイン、窓のペイン | `the_chat_list_sits_in_a_pane`、`the_chat_list_in_the_bots_window_talks_to_a_bot` |
| ロック中は送れない | #16 | どこでも | `a_locked_app_does_not_talk_to_the_ai` |

## AI の実行

| 機能 | PR | 置き場所 | テスト |
| --- | --- | --- | --- |
| キーがなければ通信しない、キーはキーチェーンに | #3 | 設定 | `nothing_is_sent_without_a_key`、`the_key_is_saved_to_the_keychain_from_settings` |
| AI がツールでタスクを作る・消す前に確認 | #3 #111 | どこでも | `the_ai_creates_a_task_and_the_list_updates`、`deleting_asks_first`、`only_destructive_app_tools_ask_first` |
| アプリの全操作をツールで行う | #111 | どこでも | `the_ai_changes_the_customization`、`the_ai_moves_around_the_screen`、`the_ai_changes_its_own_settings`、`the_ai_edits_workspaces_people_and_exports`、`the_chat_offers_the_app_tools`、`every_app_tool_is_defined_once_with_a_closed_schema_and_a_summary` |
| AI の変更をツール 1 回ずつ元に戻す | #50 #111 | どこでも | `ai_changes_are_undone_one_call_at_a_time`、`edits_made_during_an_update_are_not_undone` |
| ルール（全体・ワークスペース） | #33 #35 #130 | 設定 | `rules_written_in_settings_reach_the_ai`、`workspace_rules_reach_the_ai_in_that_workspace`、`the_workspace_menu_opens_its_rules`、`the_ai_writes_its_own_rules` |
| シェルのコマンドは確認のあとで動く、Ctrl+C で止める | #3 #112 | どこでも | `shell_commands_run_after_confirmation`、`ctrl_c_kills_the_running_command`、`commands_run_in_the_shell_of_the_open_tab`、`the_shell_of_the_ai_tab_can_be_chosen` |
| 止まらない出力のコマンドでも固まらない（出力はまとめて 1 コマに 1 回届き、増えた行だけ折り返す。残す行と持つ出力に上限。上へスクロールして読んでいる行は動かない） | — | どこでも | `endless_output_stays_bounded_and_can_be_stopped`、`reading_above_stays_put_while_old_lines_go`、`paced_output_waits_for_the_receiver`、`rows_wrap_only_what_was_added`、`endless_output_keeps_the_head_and_the_tail` |
| オート実行 | #3 | 設定 | `auto_run_skips_the_confirmations`、`auto_run_does_not_reach_the_periodic_check` |
| GitHub・Slack・ほかの Git のリンクを読んで渡す | #31 #101 #344 | どこでも | `github_links_are_fetched_before_sending`、`slack_links_are_fetched_before_sending`、`other_git_host_links_are_fetched_with_their_own_login`、`a_slack_cli_that_does_not_finish_is_stopped` |
| 読めないリンクをアプリ内ブラウザで読む | #283 | どこでも | `a_github_link_gh_cannot_read_is_read_in_the_browser`、`the_browser_is_not_used_for_links_unless_turned_on`、`a_link_neither_can_read_reports_both_reasons` |
| 自分の GitHub アカウントを伝える | #96 | 設定 | `the_github_account_is_read_from_gh` |
| 新しいタスクを AI が整える | #15 #54 | タスク | `a_new_task_is_arranged_by_the_ai`、`a_task_being_named_waits_for_its_title`、`a_task_being_named_is_arranged_after_the_ai_used_a_tool`、`fetch_notes_never_reach_the_task`、`tasks_from_a_sync_are_not_arranged` |
| コメントから進捗・状態・期限を更新 | #47 #50 #53 | タスク | `a_comment_updates_the_progress`、`comments_are_sent_once_after_a_pause`、`an_update_from_a_comment_touches_only_that_task`、`updates_from_comments_are_turned_off_in_settings`、`a_failed_update_from_a_comment_can_be_retried` |
| bot に向けたコメント（`@名前`・最初の呼びかけ・bot のスレッドへの返信・bot のコメントのすぐあと）を bot への指示にし、bot がコメントで答える（すぐあとのコメントは bot が自分あてかを決める。`@` の候補に bot も出る。取り込んだコメントは、エクスポートからもほかのツールからも渡さない） | — | どこでも | `every_task_place_hands_a_bot_comment_to_the_bot_here`、`a_comment_to_a_bot_is_its_instruction_and_it_answers_in_a_comment`、`a_reply_after_a_bot_comment_goes_to_that_bot`、`imported_comments_are_left_out_but_comments_written_around_an_import_go_to_the_bot`、`names_by_mention_and_call`、`calls_at_the_start`、`calls_the_bot_it_answers`、`a_reply_in_a_bot_thread_calls_that_bot`、`every_task_place_picks_mentions_by_keys_here` |
| GitHub・GitLab の定期チェック | #118 #129 #131 #347 | 裏 | `github_is_checked_once_a_day_by_default`、`progress_on_github_is_summarized_into_a_task_comment`、`the_periodic_check_runs_while_locked`、`progress_on_gitlab_is_summarized_into_a_task_comment`、`the_periodic_check_never_deletes_or_runs_commands` |
| ワークスペースに名前を付けると AI がアイコンを選ぶ | #45 | 左のメニュー | `a_named_workspace_gets_an_icon`、`an_icon_that_cannot_be_picked_is_reported` |
| サービス・モデル・考える深さを設定で選ぶ、表示名 | #17 #84 #134 | 設定 | `provider_model_and_effort_are_chosen_in_settings`、`models_are_shown_by_name`、`shared_effort_from_older_version_moves_to_current_model` |
| 足したサービス（OpenAI・Gemini・Claude 互換） | #266 #267 #269 | 設定 | `a_service_with_its_own_url_is_added_used_and_removed`、`an_added_service_can_follow_gemini_or_claude` |
| ローカル AI | #206 | 設定 | `local_ai_finds_ollama_and_works_without_a_key`、`local_models_without_tools_chat_without_them`、`tools_are_dropped_when_the_server_refuses_them`、`a_local_server_can_be_given_by_url_with_a_key` |
| ChatGPT のアカウントでサインイン | #209 | 設定 | `the_chatgpt_account_is_used_instead_of_the_api_key`、`signing_in_registers_once_and_then_reuses_the_issued_client` |
| 返事が長さの上限で止まらない、ツールの回数で止めない | #309 #299 | どこでも | `a_reply_cut_at_the_length_limit_continues_by_itself`、`many_tool_calls_in_a_row_are_not_cut` |
| 断られた考えのブロックを外してやり直す | #39 | どこでも | `a_rejected_thinking_block_is_dropped_and_retried` |
| プロンプトキャッシュ | #184 | どこでも | `cursor_runs_in_ask_mode_and_hides_the_prompt_and_key`、`the_definitions_read`、`a_reopened_chat_sends_the_same_prefix_so_the_prompt_cache_is_read`、`a_request_waits_while_the_same_prefix_is_being_written_and_then_reads_it` |
| 自動の実行は待たずに同時に動く | #300 | 裏 | `automatic_runs_do_not_wait_for_each_other` |
| エージェントの CLI に並列で頼む・続きを開く | #272 #273 #282 #327 #328 | どこでも | `a_big_request_is_split_into_tasks_and_run_in_parallel`、`stopping_kills_every_parallel_agent`、`an_agent_run_can_be_resumed_in_a_terminal`、`resume_info_is_noted_as_soon_as_an_agent_starts`、`the_shell_refuses_work_for_an_agent_cli`、`the_resume_line_opens_the_same_session` |
| Slack のリンクを Slack CLI を使わずにブラウザだけで読む | #411 | 設定 | `slack_links_are_read_only_in_the_browser_when_chosen`、`the_ai_changes_its_own_settings` |
| 並列の会話・声かけ・エージェントにも bot のキャラとルールを渡す | #411 | どこでも | `a_parallel_chat_speaks_as_its_bot_and_a_failed_link_does_not_fail_it`、`agents_get_the_bot_instructions_and_the_rules`、`bots_check_in_every_day_and_the_notice_opens_the_chat`、`the_brief_carries_the_bot_instructions_and_the_rules` |
| bot がタスクに書いたもの（bot の会話・並列の会話・アプリが始めた実行・bot が起こしたエージェントの CLI とコマンドから MCP やコマンドで書いたもの）を、その bot の名前・顔・星で出す | #16 | どこでも、詳細 | `what_a_bot_writes_is_by_that_bot`、`bot_comments_show_the_bot`、`changes_from_a_bot_agent_are_by_the_bot`、`commands_from_a_bot_are_by_the_bot`、`bot_actors_keep_the_bot_and_what_ran` |
| 並列のエージェントの結果を、終わった順に bot に渡す | #385 | どこでも | `each_agent_result_reaches_the_bot_as_soon_as_it_finishes`、`choices_can_be_picked_while_agents_still_run`、`stopping_after_the_first_agent_result_kills_the_rest` |
| 並べて動かすエージェントの優先度を下げる | #374 | 裏 | `agents_run_in_the_background_and_claude_stays_quiet` |
| ロック中・アプリを閉じるときのエージェント | #296 | 裏 | `running_agents_finish_while_locked`、`quitting_kills_the_agents_of_background_chats` |
| AI のおすすめ | #171 | 起動 | `the_ai_promo_opens_the_chat_without_a_key`、`the_ai_promo_can_be_hidden_for_good`、`the_ai_promo_stays_hidden_with_a_key`、`the_ai_promo_waits_for_the_unlock`、`the_ai_promo_can_switch_to_local_ai` |
| 振り分けのモデルを選ぶ | #104 | 設定 | `the_coordinator_model_is_chosen_in_settings` |
| プラグインのツール | #354 | どこでも | `the_ai_calls_a_tool_a_plugin_added`、`plugins_call_only_the_tools_their_permissions_allow` |

## タスク

| 機能 | PR | 置き場所 | テスト |
| --- | --- | --- | --- |
| タスクの詳細を一覧の右・上に重ねる・カラム | #6 #64 #181 #175 | 詳細 | `detail_panel_resizes_and_keeps_its_width`、`task_detail_slides_out_when_closed`、`three_columns_fit_a_1920_wide_screen` |
| タイトルをその場で書く・ダイアログなしで追加 | #48 | 詳細 | `title_is_edited_in_place`、`works_right_after_first_launch` |
| 追加行（状態・優先度・担当を覚える） | #5 #103 | 一覧 | `quick_add_row_takes_status_and_priority`、`quick_add_row_starts_with_me_and_remembers`、`quick_draft_starts_with_me_and_remembers_the_choice` |
| 担当と役（RACI）、1 人ずつの完了 | #2 #12 #110 #163 #245 | 詳細 | `assignee_roles_and_per_person_completion`、`roles_and_per_person_completion_read_as_changes`、`synced_tasks_hide_roles` |
| 担当者の登録 | #52 #90 | 詳細 | `assignees_are_registered_from_a_menu`、`people_are_added_and_named_in_the_list`、`self_is_always_there_and_workspaces_take_icons` |
| 状態はその場のメニュー | #61 | 詳細、一覧 | `status_changes_from_a_menu_without_a_dialog`、`a_value_menu_opens_and_closes_from_its_button` |
| ラベル（ワークスペースごと、× で外す） | #153 #250 #361 | 詳細 | `categories_are_removed_only_by_their_x`、`labels`、`labels_belong_to_their_workspace` |
| URL を複数付ける | #152 | 詳細 | `urls_are_added_and_removed_under_the_title`、`github_links_read_like_references`、`urls_read_as_added_and_removed` |
| 開始日・期限（時刻、カレンダー、書き方） | #44 #86 #178 | 詳細 | `due_picker_takes_days_times_and_spellings`、`dates_in_many_spellings`、`times_with_and_without_a_date`、`every_task_place_closes_the_detail_pickers_with_escape` |
| 期限の見せ方（範囲・相対・開始日だけ） | #127 #128 #159 | 一覧 | `due_format_is_picked_from_the_due_column_and_settings`、`sorting` |
| コメント（書く・その場で書き直す・メンション・レビュー・説明の選択範囲にコメント） | #2 #394 | どこでも | `comments_edit_mention_review_and_report`、`every_task_place_copies_and_edits_a_comment_here`、`every_task_place_comments_on_a_selected_part_of_the_description_here` |
| コメントして完了・中止にしてコメント・再開してコメント（担当者は完了と再開が自分の分だけ。完了で添えたコメントは完了報告。状態のメニューやダイアログでも同じ） | #405 #406 | どこでも | `every_task_place_comments_and_completes_here`、`an_assignee_completes_and_reopens_only_their_share`、`someone_else_changes_the_whole_task` |
| 完了報告を書く（完了したタスクの「完了報告はまだありません」から） | #406 | どこでも | `every_task_place_writes_a_report_here` |
| 書く欄へのファイルの添付（「ファイルを添付」・貼り付け・ドロップでリンクを入れる。画像は本文の中に絵で出す） | #406 | どこでも | `every_task_place_attaches_files_into_comments_here`、`images_are_shown_and_other_files_are_linked`、`the_link_gets_a_line_of_its_own` |
| メンションの候補をキーで選ぶ（↑↓・Enter・Tab・Esc） | #406 | どこでも | `every_task_place_picks_mentions_by_keys_here` |
| 説明の Markdown とプレビュー | #150 | 詳細 | `markdown_preview_and_click_to_edit`、`task_lists_keep_their_items` |
| 添付 | #2 | 詳細 | `attachments_add_save_and_delete`、`add_list_read_and_delete`、`size_and_count_limits` |
| 変更履歴 | #133 | 詳細 | `history_shows_who_changed_what`、`groups_by_time_and_actor`、`events_read_like_sentences` |
| 繰り返し（AI の指示つき） | #164 #165 #166 | 詳細 | `repeat_is_chosen_in_place_and_makes_the_next_copy`、`a_repeat_runs_its_ai_instruction_on_the_new_copy`、`a_repeat_runs_its_ai_instruction_while_locked`、`a_stopped_repeat_keeps_its_instruction_for_a_retry`、`retrying_a_running_repeat_does_not_restart_it_after_a_stop`、`missed_times_make_only_the_latest_copy` |
| 定時タスク | #168 #177 | ワークスペースの設定 | `a_schedule_makes_a_new_task_and_runs_its_ai_instruction`、`a_schedule_template_takes_every_task_field_from_the_screen`、`each_time_makes_a_new_task_from_the_template` |
| 予想工数・所要時間・統計 | #190 #191 #197 #383 | 詳細、統計 | `estimate_is_typed_picked_and_counted_in_the_stats`、`the_over_estimate_filter_follows_the_clock`、`pr_times_become_the_elapsed_basis`、`every_task_place_closes_the_detail_pickers_with_escape` |
| 完了チケット | #2 | 詳細 | `completion_ticket_issued_here_and_redeemed_by_command`、`my_ticket_completes_the_whole_task_with_a_report` |
| タスクのリンクをコピー・コメントのカード | #14 | 詳細 | `task_link_is_copied_and_opens_from_a_comment_card` |
| コメントのリンクをコピー、開くとコメントまで送って強調 | #394 | どこでも | `a_copied_comment_link_is_attached_and_opens_the_comment`、`every_task_place_copies_and_edits_a_comment_here` |
| タスクの会話 | #66 | 詳細 | `a_task_has_its_own_chat` |
| タスクを 2 つのワークスペースに出す | #2 | 詳細 | `task_shown_in_two_workspaces` |
| 一括変更 | #2 | 一覧 | `bulk_changes_and_full_new_task_form`、`bulk_change_on_filtered_list_touches_only_shown_tasks_and_undoes_once` |
| 行のドラッグで並べ替え・ほかのワークスペース・ウィンドウ・ペインへ | #22 #100 | 一覧、ペイン、別 | `task_rows_are_dragged_to_reorder_and_to_another_workspace`、`rows_are_dragged_while_the_detail_is_open`、`tasks_are_dragged_to_another_window`、`tasks_are_dragged_to_another_pane`、`the_row_menu_copies_and_pastes` |
| 検索（中身まで） | #366 #369 | 一覧 | `the_search_looks_inside_tasks`、`text_has_every_part_of_the_task` |
| 絞り込みの × | #117 | 一覧 | `each_filter_is_cleared_by_its_own_x` |
| 表の列（幅・並び・隠す・並べ替え） | #13 #115 #121 | 一覧 | `table_columns_resize_reorder_hide_and_sort`、`table_values_start_at_the_left_of_the_cell`、`assignee_cell_wraps_without_cutting` |
| 表の「コメント数」「最後のコメント」の列（押すと最新のコメントを開く） | #384 | 一覧 | `table_shows_last_comment_and_comment_count`、`every_task_place_opens_the_newest_comment_from_the_table`、`the_copy_follows_comments` |
| 担当外のタブ（ほかの人だけが担当しているか、自分の分は完了にした未完了のタスク） | #241 | どこでも | `tasks_only_others_hold_go_to_the_others_tab`、`tasks_whose_share_i_finished_go_to_the_others_tab`、`every_task_place_moves_my_finished_share_to_others` |
| すべてのタスクに所属のワークスペース | #288 | 一覧 | `all_tasks_show_their_workspace` |
| 元に戻す・やり直す・貼り付け | #55 | どこでも | `undo_redo_and_paste_work_with_keys`、`edits_are_undone_and_redone_step_by_step` |
| ふつうのキー（F2・Delete・↑↓・Ctrl+N） | #51 | 一覧 | `standard_keys_work_on_the_list` |
| 期限の通知・通知の一覧・完了の通知 | #2 #126 #163 #243 | 通知 | `due_today_reaches_the_notice_list_and_the_os`、`due_alert_timing_can_be_chosen`、`done_notices_can_be_chosen`、`due_alerts_come_at_the_chosen_times_once` |
| OS のリマインダー連携 | #30 | 設定 | `reminders_follow_tasks_once_chosen`、`reminders_refused_by_the_os_turn_back_off`、`tasks_become_reminders_in_a_list_per_workspace` |
| ワークスペースの既定値 | #2 | ワークスペースの設定 | `workspace_defaults_fill_new_tasks`、`defaults_fill_a_new_task` |
| 設定のタスク・ワークスペースのページ | #376 | 設定 | `task_and_workspace_pages_set_the_defaults`、`standard_is_the_old_behavior_and_stores_nothing` |
| どこに置いたタスクの画面でも同じ操作（追加・開く・キーで選ぶ・ダイアログの下でキーを止める・詳細の「…」） | — | メイン、ペイン、別、別のプロセス | `every_task_place_adds_and_opens_a_task_here`、`every_task_place_picks_and_opens_a_task_with_keys`、`every_task_place_holds_the_keys_under_a_dialog`、`every_task_place_moves_the_detail_from_its_menu` |

## ワークスペース

| 機能 | PR | 置き場所 | テスト |
| --- | --- | --- | --- |
| 入れ子・あとから入れる | #1 #62 | 左のメニュー | `nested_workspaces_and_filing_later`、`workspaces_nest_and_keep_order` |
| ドラッグで並べ替え・サブワークスペースにする | #151 | 左のメニュー | `workspaces_are_nested_and_reordered_by_dragging`、`dragging_into_itself_or_cancelled_changes_nothing` |
| サブワークスペースを一覧に畳む・パンくず | #62 #158 | 一覧 | `sub_workspaces_fold_inside_the_task_list`、`breadcrumbs_lead_to_upper_workspaces`、`crumbs_fold_the_middle` |
| アイコン（検索・カテゴリ・自分の画像） | #8 #43 #58 | 左のメニュー | `workspace_icon_is_found_by_search`、`an_image_becomes_a_workspace_icon`、`categories_narrow_the_list` |
| Ctrl+C でワークスペースのリンクをコピー | #379 | 左のメニュー | `ctrl_c_after_clicking_a_workspace_copies_it` |
| 左のメニューの畳み・幅・「…」 | #11 #109 #289 | 左のメニュー | `sidebar_toggles_and_keeps_its_width`、`row_more_sits_inside_the_row`、`tree_caret_has_room_to_press` |
| どこに置いた画面でもワークスペースの既定値・削除の確認・そこへの追加 | — | メイン、ペイン、別、別のプロセス | `every_task_place_handles_its_workspace` |

## ペインとウィンドウ

| 機能 | PR | 置き場所 | テスト |
| --- | --- | --- | --- |
| ペインに分ける・動かす・閉じる・戻す | #26 #28 | ペイン | `panes_split_move_resize_close_and_come_back`、`split_places_the_new_pane_and_moves_there`、`layout_round_trips_through_its_saved_form` |
| 配置のプリセット・名前 | #29 #349 | ペイン | `pane_presets_are_saved_applied_and_deleted`、`the_ai_uses_saved_layouts_and_image_icons` |
| ペインのキー（herdr・tmux） | #232 | ペイン | `keys_map_to_actions_in_both_schemes` |
| 同じ主体を複数のペインに開いても、ペインごとに別々（会話・bot・会話の一覧の検索・タスクの一覧の検索と場所・開いたタスク）。シェルは最後に開いたペインに出る | — | 右、窓、ペイン、窓のペイン、別のプロセスの窓 | `every_place_switches_bots_side_by_side_on_their_own`、`a_pane_in_another_process_shows_the_picked_bot_before_the_owner_answers`、`two_panes_with_the_same_bot_keep_their_own_chats`、`switching_the_bot_in_one_pane_leaves_the_other_pane`、`opening_a_saved_chat_in_one_pane_leaves_the_other_pane`、`two_panes_in_the_bots_window_do_not_follow_each_other`、`searching_in_one_chats_pane_leaves_the_other_pane`、`searching_in_one_list_pane_leaves_the_other_pane`、`opening_a_task_in_one_list_pane_leaves_the_other_pane`、`moving_to_a_workspace_in_one_list_pane_leaves_the_other_pane`、`two_detail_panes_keep_their_own_task`、`the_shell_shows_in_the_terminal_pane_opened_last` |
| ペインの右クリックメニュー・名前で中身を選ぶ | #340 #313 | ペイン | `a_pane_picks_its_content_by_name`、`pane_content_stays_in_card_and_title_menu_switches` |
| ペインをタブに重ねる・タブのドラッグ・ホイールクリック | #343 #345 #348 #363 | ペイン | `panes_stack_as_tabs`、`pane_tabs_are_dragged`、`pane_tabs_are_dropped_on_another_window` |
| タブのあるペインを隣と入れ替えると、タブをまとめて動かす | — | ペイン | `swapping_a_pane_with_tabs_moves_all_its_tabs_to_the_neighbouring_place` |
| 並べたペインを同じ幅にする | #364 | ペイン | `panes_split_evenly_and_come_back_to_even` |
| ターミナルをペインに置く | #338 | ペイン | `the_terminal_sits_in_a_pane_apart_from_bots` |
| タスクの詳細を「…」からペイン・タブ・別のウィンドウに出す | — | 詳細、ペイン、別 | `the_task_detail_moves_to_a_pane_or_a_window` |
| 前に閉じたときの画面に戻す | #25 #290 | どこでも | `the_last_screen_comes_back_after_a_restart`、`the_screen_state_is_saved_in_batches` |
| ウィンドウの変更をほかのウィンドウにも出す | #1 | 別 | `windows_share_changes` |
| メインのウィンドウはない。どのウィンドウを閉じてもほかは開いたまま、最後のウィンドウを閉じたらアプリが終わる（最小化もそのウィンドウだけ） | — | 窓、別 | `the_app_ends_when_its_last_window_closes`、`the_app_ends_after_the_last_window_of_every_process` |
| どのウィンドウにも同じヘッダー（テーマ・分割・bots・更新・通知・プロファイル・設定・最前面）とロックの画面を出し、設定や通知はそのウィンドウの中で開く（bots・並列の会話・シェルのウィンドウも根はタスクの画面と同じ部品） | — | 窓、別 | `every_window_has_the_header_and_opens_settings_in_itself`、`a_locked_bots_window_unlocks_by_itself` |
| 別ウィンドウの位置と、終了したときに開いていたウィンドウを戻す | #19 #89 | 別 | `windows_open_at_quit_are_remembered`、`chat_and_shell_detach_into_their_own_windows` |
| 上のバーの右クリックのメニュー・ロック・最前面 | #144 #200 | どこでも | `header_menu_locks_the_app`、`header_menu_keeps_the_window_on_top`、`the_ai_keeps_windows_on_top` |
| キー操作の一覧（Ctrl+?） | #213 | どこでも | `keys_help_opens_with_ctrl_question`、`keys_help_opens_in_the_timer_window`、`settings_search_has_every_key` |
| 動いた所だけ描き直す | #371 | どこでも | `hovering_redraws_only_that_part`、`a_moving_part_draws_only_itself` |
| ウィンドウを別のプロセスで開く（標準。`MALAKT_SPLIT_WINDOWS=0` のときだけ 1 つのプロセスで開く） | — | 窓、別 | `windows_open_in_their_own_process_unless_turned_off` |
| bots・並列の会話のウィンドウを別のプロセスで開く（会話は親の写しで、操作は親で動く） | — | 窓、別 | `a_mirror_chat_shows_the_owner_chat_and_sends_through_it`、`a_mirror_gets_the_reply_while_it_is_written`、`a_mirror_pane_chat_is_made_by_the_owner`、`a_chat_in_another_process_window_works_like_the_main_one`、`a_list_sends_only_what_changed_from_its_head`、`marked_fields_are_sent_without_the_rest` |
| 別のプロセスのウィンドウのターミナル（シェルは親で動き、子は親の中身から始めた端末の写しに出力を受け取る。打ったもの・大きさは親へ。ずれたら比べて送り直す） | — | 窓、別 | `a_shell_in_another_process_window_works_like_the_main_one`、`a_replica_started_from_a_dump_shows_the_same_screen`、`a_replica_of_a_full_screen_program_shows_the_same_screen`、`a_replica_sends_what_is_typed_and_its_size_to_the_owner`、`a_replica_that_drifted_is_found_and_restarted`、`a_mirror_that_missed_output_catches_up_after_it_settles`、`a_replica_follows_a_real_shell_and_types_into_it` |
| 別のプロセスのウィンドウのブラウザのページ（ページの部品は見せているウィンドウのプロセスに置き、親の AI や操作は子の部品を動かす。ほかのウィンドウが見せている間は「このウィンドウに表示」を出し、取り合わない） | — | 窓、別 | `a_page_in_another_process_window_works_like_the_main_one` |
| 別のプロセスのウィンドウのロック（どのウィンドウでロック・解除しても全部が同じになる。自動のロックはどのウィンドウの操作からも数え直し、親が決める） | — | 窓、別 | `lock_is_the_same_in_another_process_window` |
| 別のプロセスのウィンドウとデータベースの変更（書き換えたプロセスがすぐ知らせ、ほかのプロセスが読み直す。タイマーとポモドーロもどのウィンドウでも同じ） | — | 窓、別 | `a_change_in_another_process_window_shows_at_once` |
| 別のプロセスのウィンドウのダウンロード（一覧は親が持ち、どのウィンドウのツールバーにも同じ一覧が出る。見た・消した・PDF に保存したものも同じ一覧に入る） | — | 窓、別 | `downloads_in_another_process_window_join_the_same_list` |
| 別のプロセスのウィンドウの連携の設定（CalDAV の追加・同期の状態・外す、自動アップデートの切り替えと「更新」、リマインダーとの連携、MCP の HTTP の開始・停止。同期・アップデートの入れ替え・HTTP のサーバーは親だけで動かし、子は親の状態を写して操作を親へ送る。失敗はどのウィンドウにも出る） | — | 窓、別 | `caldav_works_from_another_process_window`、`auto_update_works_from_another_process_window`、`reminders_work_from_another_process_window`、`mcp_http_runs_in_the_app_from_another_process_window` |
| シェルだけのウィンドウを別のプロセスで開く（シェルの場所はそのウィンドウを指し、ターミナルとブラウザのタブはそのプロセスで描く） | — | 窓、別 | `a_shell_window_opens_in_another_process`、`every_window_survives_the_command_line` |
| 追加のタスクの画面のウィンドウ・別ウィンドウに出したペインを別のプロセスで開く（画面の状態は親が受け取って保存し、次の起動で戻す。子のウィンドウの「終了」はアプリ全体を終わらせる。OS の通知は親だけが出す） | — | 窓、別 | `a_main_window_in_another_process_is_saved_by_the_parent`、`only_the_parent_delivers_os_notices`、`every_window_survives_the_command_line` |
| 別のプロセスのウィンドウへのドラッグ（タスクとペインのタブを、ほかのプロセスのウィンドウへ落とせる。動かしている間はそのウィンドウに落とし先を出し、重なっていれば最後に手前に出したウィンドウを選ぶ） | — | 窓、別 | `tasks_are_dragged_to_a_window_of_another_process`、`pane_tabs_are_dropped_on_a_window_of_another_process` |
| 別のプロセスのウィンドウからリンクを開く（ページはすでに開いているシェルだけのウィンドウに出してそのウィンドウを手前に出し、なければいちばん最近使ったタスクの画面のウィンドウのシェルの場所に出す。タスク・コメント・添付・ワークスペースのリンクは、リンクを押したウィンドウで開く） | — | 窓、別 | `a_link_opens_in_the_shell_window_already_open_in_another_process`、`a_link_in_a_bots_window_of_another_process_opens_in_the_shell_of_a_task_window`、`a_task_chip_in_a_bots_window_of_another_process_opens_the_task_in_that_window` |
| 別のプロセスのウィンドウへの AI の画面の操作（いちばん最近使ったタスクの画面のウィンドウが別のプロセスにあれば、そのプロセスで画面のツールを動かして答える） | — | 窓、別 | `ai_view_tools_run_in_the_last_used_window_of_another_process` |
| ほかのプロセスが止まっても待たない（片方のプロセスが重い仕事で止まっている間も、もう片方のウィンドウは操作でき、描き続ける。動き出すと、その間の変化が届く） | — | 窓、別 | `a_window_does_not_wait_for_a_stuck_process` |
| 別のプロセスのウィンドウの bot のターミナル（出力が続く間は足した行だけを送り、古い行を消しても持ち主と同じ行になる） | — | 窓、別 | `a_mirror_shell_keeps_up_with_long_output` |
| ホイールクリックの自動スクロール（クリック・Esc・ホイールで終わる、押したままは離すと終わる、リンクやタブのホイールクリックとは分ける） | #389 | どこでも | `a_wheel_click_scrolls_toward_the_mouse`、`escape_ends_the_scroll`、`holding_the_wheel_scrolls_until_release`、`a_wheel_click_on_a_tab_closes_it_without_scrolling`、`a_wheel_click_on_a_zoom_surface_does_not_start`、`the_wheel_ends_the_scroll`、`every_window_has_the_layer` |
| 押せないまま残ったウィンドウを戻す | #262 | どこでも | `blocked_window_is_enabled_again_after_the_wait` |
| ウィンドウを動かしている間は保存しない | #264 #285 | どこでも | `moves_are_held_while_dragging_and_told_once_at_the_end` |
| どの幅でも描ける・重ならない | #36 | どこでも | `every_screen_renders_at_any_size`、`narrow_widths_keep_the_title_and_never_overlap`、`narrow_window_menu_opens_and_closes` |

## ターミナルとブラウザ

| 機能 | PR | 置き場所 | テスト |
| --- | --- | --- | --- |
| ターミナル（打つ・キー・全画面のプログラム） | #77 #146 | どこでも | `a_terminal_opens_and_runs_what_is_typed`、`keys_go_to_the_program_not_to_the_app`、`a_full_screen_program_takes_the_screen_and_gives_it_back`、`terminal_tab_keys_work_like_a_terminal_app` |
| シェルを選ぶ・タブ・起動できないシェル | #77 | どこでも | `shells_are_chosen_and_tabs_switch_and_close`、`a_shell_that_cannot_start_is_reported`、`a_failed_shell_stays_and_a_finished_one_closes`、`the_ai_shell_is_chosen_in_customize` |
| 終わったシェルを起こし直す（Enter・ボタン・タブの右クリック、起動の失敗は自動で） | #388 | どこでも | `a_finished_shell_restarts_in_the_same_tab`、`a_shell_that_fails_to_start_is_started_again`、`a_closed_tab_is_not_started_again` |
| 選んでコピー・貼り付け・スクロールバー | #113 | どこでも | `text_is_selected_copied_pasted_and_scrolled`、`the_scrollbar_moves_through_the_output`、`shell_output_can_be_selected_and_copied` |
| 場所の大きさに合わせる | #195 | どこでも | `the_terminal_follows_the_size_of_its_place`、`a_new_shell_starts_at_the_size_of_its_place` |
| ファイルのドロップ・リンクを開く・Nerd Font | #88 #173 #174 | どこでも | `dropped_files_are_typed_as_paths`、`only_web_urls_are_opened`、`powerline_triangles_fill_the_cell` |
| シェルの別ウィンドウ（名前・ホイールクリック） | #138 | 別 | `the_terminal_keeps_running_in_its_own_window`、`the_shell_window_is_named_after_its_tab_and_tabs_close_on_middle_click` |
| タスクからターミナルを開く | #77 | タスク | `a_task_opens_a_terminal_with_its_folder_and_context` |
| MCP を登録するボタン | #79 #88 | どこでも | `the_mcp_button_types_the_command_and_registers_cursor`、`claude_is_registered_once_and_again_when_the_app_moves` |
| WSL の MCP サーバーを見張りで止める | #388 | どこでも | `the_server_is_stopped_when_its_input_closes`、`a_server_that_ended_by_itself_is_not_stopped_again`、`the_command_is_placed_and_follows_the_app` |
| ロック中は開けない | #16 | どこでも | `no_terminal_opens_while_locked` |
| アプリ内ブラウザのタブ（URL・ログイン・AI が読む） | #135 #169 | どこでも | `a_task_url_opens_in_a_browser_tab`、`the_url_bar_opens_what_is_typed`、`the_ai_opens_and_reads_a_page`、`tabs_come_back_after_a_restart` |
| リンクを小さなウィンドウで開く（ホイール・Shift・右クリック） | #143 #362 | どこでも | `a_middle_click_opens_the_link_in_a_small_window`、`opening_in_a_new_window_opens_a_window_not_a_tab`、`a_shift_click_opens_a_window`、`open_in_new_window_from_the_menu_opens_a_window` |
| 拡大縮小 | #139 | どこでも | `zooming_the_page_shows_the_zoom_level`、`the_ai_zooms_the_page` |
| メニューの後ろでもページを見せる | #140 #141 #216 | どこでも | `the_page_stays_on_screen_behind_a_menu`、`the_page_comes_back_after_a_right_click_menu` |
| ブラウザのキー | #146 | どこでも | `browser_keys_work_inside_the_page`、`ctrl_l_moves_to_the_url_bar_and_ctrl_r_reloads_the_page`、`ctrl_f_finds_in_the_page`、`app_keys_work_inside_the_page` |
| 小さなウィンドウのバーのメニューとキー | #145 | 別 | `the_small_window_bar_has_the_window_menu`、`the_small_window_takes_the_browser_keys` |
| ダウンロード・PDF・印刷 | #180 #199 #207 #210 #219 | どこでも | `downloads_show_in_the_header_with_a_count`、`ctrl_p_saves_the_page_as_a_pdf`、`print_settings_reach_the_pdf_and_are_remembered`、`the_print_dialog_previews_the_pages`、`pdfs_follow_the_download_rules` |
| 同じ名前のファイルがあるダウンロード・PDF は名前に番号を付けず、保存先を聞く（ブラウザが付けた番号も外す。置き換えるかは保存の画面で選ぶ） | — | どこでも | `a_download_with_a_taken_name_asks_where_instead_of_numbering`、`ctrl_p_saves_the_page_as_a_pdf` |
| 保存先を毎回聞くダウンロードで、場所選びを取り消してもファイルを消さず、最初に置いた場所に残して一覧に出す | — | どこでも | `downloads_move_to_the_chosen_place`、`a_download_with_a_taken_name_asks_where_instead_of_numbering` |
| 手元のファイルを開く | #252 | どこでも | `a_local_file_becomes_a_file_url` |
| アーティファクト | #336 #353 #355 | どこでも | `an_artifact_opens_from_its_task_and_follows_changes`、`an_artifact_opens_from_the_reply_and_the_description`、`artifacts_are_listed_made_edited_and_deleted_by_hand`、`the_artifact_editor_keeps_changes_made_elsewhere`、`an_artifact_page_reads_task_data` |
| どこに置いたターミナルでも開く・打つ・再起動・閉じる | #388 | 横、ペイン、別、別のプロセス | `every_shell_place_opens_runs_restarts_and_closes` |
| どこに置いたブラウザでも開く・戻る・読み込み直す・タブを足す | — | 横、ペイン、別、別のプロセス | `every_shell_place_browses` |
| タスクから開いたページの右にタスクの詳細を並べる（幅・タブごとのタスク・開き直しで戻る・別のウィンドウに出す） | — | 横、ペイン、別、別のプロセス | `every_shell_place_shows_the_task_beside_the_page`、`a_page_remembers_the_task_it_was_opened_from`、`the_task_beside_the_page_comes_back_after_a_restart`、`the_task_beside_the_page_moves_to_its_own_window`、`every_shell_place_takes_esc_in_the_task_beside_the_page`、`every_shell_place_takes_task_keys_in_the_task_beside_the_page`、`the_task_stays_with_its_own_tab_after_a_restart` |

## 見た目と設定

| 機能 | PR | 置き場所 | テスト |
| --- | --- | --- | --- |
| 配色のボタン・フォントとカラー | #38 #183 | どこでも | `theme_buttons_switch_the_colors`、`font_and_colors_are_chosen_in_settings`、`mono_fonts_are_chosen_in_settings` |
| テーマ・背景の画像・カード・レイアウト・密度（どのプロセスのウィンドウで変えても、すべてのウィンドウに出る） | #46 #60 #68 #72 #75 | どこでも | `themes_are_chosen_and_saved_in_settings`、`backdrop_and_cards_are_chosen_in_settings`、`layouts_are_chosen_in_settings`、`density_and_editor_themes`、`a_dropped_image_becomes_the_backdrop`、`the_look_chosen_in_one_process_shows_in_every_process` |
| ホバーの描き方・ふわっと移す | #82 #85 #358 | どこでも | `hover_feel_follows_the_theme`、`without_snap_fades_in` |
| ダイアログの出入りの動き・外を押して閉じる | #74 #162 | どこでも | `dialogs_fade_in_and_out`、`sub_dialogs_fade_out`、`clicking_outside_closes_the_top_dialog` |
| 設定（1 つのウィンドウ・検索・狭い幅） | #124 #136 #214 #234 | 設定 | `the_gear_opens_settings_with_everything_inside`、`settings_search_spans_pages`、`settings_fit_a_narrow_window`、`customize_settings_are_searched` |
| スクロールバー | #125 | どこでも | `every_scroll_has_a_bar`、`the_chat_has_a_scrollbar` |
| bot が返事を書いている間も、前の発言の行とほかの画面を作り直さない（かくかくしない）。新しい発言だけふわっと出す | — | どこでも | `every_place_streams_without_redrawing_the_rest`、`every_place_keeps_still_under_the_pointer`、`a_changed_model_redraws_the_parts_that_read_it`、`redraw_from_redraws_only_the_rows_after`、`far_rows_keep_their_height_without_drawing` |
| 押したときの処理がないボタンを型で防ぐ | #149 | どこでも | `every_button_responds` |
| 未読の数の丸 | #156 | どこでも | `unread_bubble_is_round` |
| 画面の下の知らせ | #105 #380 | どこでも | `notice_closes_after_a_minute` |
| 入力欄の ↑↓ | #123 | どこでも | `up_and_down_go_to_the_ends_in_a_line`、`up_and_down_go_to_the_ends_in_a_textarea`、`up_goes_to_the_start_in_quick_add` |
| Esc は開いているものを 1 つ閉じる（詳細の期限・予想工数のピッカーは、どこに置いたタスクの画面でも詳細より先に閉じ、上に開いたダイアログより後に閉じる） | #51 | どこでも | `escape_after_cancelling_a_name_closes_what_is_open`、`escape_while_naming_a_rule_keeps_the_settings_open`、`every_task_place_closes_the_detail_pickers_with_escape` |

## ロック・同期・データ

| 機能 | PR | 置き場所 | テスト |
| --- | --- | --- | --- |
| パスキーのロック・自動でロック・ロック中の通知 | #16 #119 | どこでも | `lock_hides_every_window`、`lock_changes_only_after_the_passkey`、`auto_lock_after_the_chosen_minutes`、`notices_arrive_while_locked`、`locked_notices_hide_what_was_chosen`、`lock_key_locks_or_opens_the_lock_setting` |
| MCP（アクセスキー・キーなしの決まり・HTTP） | #76 #176 #179 #204 #231 #255 | 設定 | `handshake_and_tool_list`、`access_keys_are_issued_named_limited_and_revoked`、`keyless_rules_are_added_changed_and_removed`、`mcp_opens_over_http_from_the_settings`、`answers_mcp_over_http_with_keys`、`rotate_keeps_settings_and_stops_the_old_secret` |
| 書き出しと取り込み | #1 | 設定 | `export_then_import`、`export_and_import_through_files`、`bad_archives_are_rejected_without_changes` |
| ほかのツールの取り込み | #215 | 一覧、設定 | `importing_another_tools_csv_into_the_workspace`、`importing_from_the_integrations_settings` |
| CalDAV の同期 | #188 #211 #239 #240 | 設定 | `caldav_calendar_syncs_with_a_workspace`、`caldav_calendars_are_checked_on_and_off`、`remote_tasks_come_in_and_changes_go_both_ways`、`tasks_deleted_here_do_not_come_back` |
| Notion・Redmine・Backlog・ClickUp・Slack の同期 | #221 #222 #223 #225 #226 | 設定 | `notion_databases_are_synced_from_the_integrations_settings`、`redmine_projects_are_synced_from_the_integrations_settings`、`backlog_projects_are_synced_from_the_integrations_settings`、`clickup_lists_are_synced_from_the_integrations_settings`、`slack_lists_are_synced_from_the_integrations_settings` |
| アカウントを外す前の確認 | #246 | 設定 | `caldav_account_that_fails_is_not_added` |
| 新しい版を取ってきて閉じたときに入れ替える | #37 #40 | 裏 | `a_new_version_is_installed_when_the_app_closes`、`auto_update_can_be_turned_off`、`a_newer_release_is_downloaded_checked_and_unpacked`、`a_failed_install_keeps_the_current_version` |
| スタートアップ | #182 | 設定 | `autostart_is_switched_in_settings`、`a_failed_autostart_is_shown` |
| プロファイル | #341 | どこでも | `a_new_profile_asks_for_a_name_and_opens_apart`、`renaming_and_icons_keep_changes_from_other_windows`、`removing_asks_first_and_keeps_other_profiles` |
| プラグイン | #194 #354 | 設定、一覧、詳細 | `plugins_are_approved_then_run_from_the_right_click_menu`、`plugin_settings_fields_and_columns` |
| コマンド（CLI） | #2 | 外 | `read_and_write_tasks_through_the_command`、`the_command_serves_mcp_and_prints_its_config` |
| アプリはデータを自動で消さない（通知・完了チケット・変更履歴・AI の待ち行列・会話・添えたファイル・bot の覚えたこと） | — | 裏 | `the_sweep_keeps_every_notice_old_or_read`、`expired_tickets_stay_and_do_not_count_toward_the_limit`、`every_change_of_a_task_is_kept`、`失敗した指示は何件でも待ち行列に残る`、`every_chat_is_kept`、`the_shelf_keeps_one_copy_of_each_file`、`memories_are_kept_up_to_the_limit_and_nothing_is_dropped_past_it` |

## タイマー

| 機能 | PR | 置き場所 | テスト |
| --- | --- | --- | --- |
| ポモドーロ（別ウィンドウ・作業時間・曲。別のプロセスのウィンドウから開いても、アプリに 1 つ） | #186 #196 | 別 | `opens_from_the_new_window_menu`、`measures_work_on_the_chosen_task`、`shows_the_song_playing_now`、`the_window_stays_on_top_after_reopening`、`the_pomodoro_and_timer_opened_in_another_process_open_once_in_the_app` |
| タイマー（カウントダウン・ストップウォッチ） | #201 #202 | 別 | `the_countdown_ends_with_a_notice`、`the_length_is_typed_in_place`、`the_stopwatch_and_the_ai_tools`、`the_pomodoro_and_timer_opened_in_another_process_open_once_in_the_app` |
| 表示テーマ | #325 #332 #334 | 別 | `the_face_is_picked_from_the_bar_menu` |

## 開発の決まり

| 機能 | PR | 置き場所 | テスト |
| --- | --- | --- | --- |
| 置き場所で機能を分けない | — | — | `features_do_not_depend_on_where_they_are_placed`、`the_place_check_finds_branches` |
| 台帳の機能にはテストがある | — | — | `every_feature_in_the_ledger_has_its_tests` |
| push の前に main の行を消していないか | #363 | — | `a_branch_that_drops_a_line_main_added_after_it_started_is_stopped` |
| テストのキーはどの OS でも同じ意味 | #155 | — | `scenario_keys_mean_the_same_on_every_os`、`copy_with_ctrl_c_is_caught` |
| コードにコメントを書かない | #19 | — | `no_source_file_in_the_repository_has_comments` |
