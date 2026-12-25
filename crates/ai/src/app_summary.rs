use serde_json::Value;

pub fn summary(name: &str, args: &Value) -> Option<String> {
    let arg = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
    Some(match name {
        "get_screen" => "画面の状態を取得".into(),
        "navigate" => "画面を移動".into(),
        "open_task" => "タスクを開く".into(),
        "close_task" => "タスクを閉じる".into(),
        "set_list_view" => "一覧の表示を変更".into(),
        "set_columns" => "表の列を変更".into(),
        "set_panels" => "画面の部分を変更".into(),
        "pane" => "ペインを操作".into(),
        "open_dialog" => "ダイアログを開く".into(),
        "open_window" => match arg("kind") {
            "pomodoro" => "ポモドーロのウィンドウを開く".into(),
            "timer" => "タイマーのウィンドウを開く".into(),
            _ => "新しいウィンドウを開く".into(),
        },
        "set_on_top" => match args.get("on").and_then(Value::as_bool) {
            Some(false) => "最前面の表示を解除".into(),
            _ => "常に最前面に表示".into(),
        },
        "open_terminal" => "ターミナルを開く".into(),
        "browser" => match arg("action") {
            "open" => format!("ブラウザで開く: {}", arg("url")),
            "navigate" => format!("ブラウザで移動: {}", arg("url")),
            "open_external" => "OS のブラウザで開く".into(),
            "zoom_in" | "zoom_out" | "zoom_reset" => "ブラウザの拡大率を変更".into(),
            _ => "ブラウザを操作".into(),
        },
        "read_browser" => "ブラウザのページを読む".into(),
        "lock" => "ロックを操作".into(),
        "set_app_options" => "アプリの設定を変更".into(),
        "update_now" => "アップデートして再起動".into(),
        "export_data" => "エクスポート".into(),
        "import_data" => format!("インポート: {}", arg("path")),
        "undo" => "元に戻す".into(),
        "redo" => "やり直す".into(),
        "find_icons" => format!("アイコンを検索: {}", arg("query")),
        "set_workspace_icon" => "ワークスペースのアイコンを変更".into(),
        "set_bot_icon" => "AI bot のアイコンを変更".into(),
        "set_app_icon" => "アプリのアイコンを変更".into(),
        "get_customization" => "カスタマイズを取得".into(),
        "list_fonts" => "書体の一覧を取得".into(),
        "apply_theme" => format!("テーマを変更: {}", arg("name")),
        "save_theme" => format!("テーマを保存: {}", arg("name")),
        "rename_theme" => format!("テーマの名前を変更: {}", arg("new_name")),
        "delete_theme" => format!("テーマを削除: {}", arg("name")),
        "apply_layout" => format!("レイアウトを変更: {}", arg("name")),
        "set_appearance" => "見た目を変更".into(),
        "get_ai_settings" => "AI の設定を取得".into(),
        "set_ai_settings" => "AI の設定を変更".into(),
        "check_github" => "定期チェック".into(),
        "react_to_message" => format!("リアクション: {}", arg("emoji")),
        "ask_choice" => "選択肢を出す".into(),
        "compact_context" => "会話を詰める".into(),
        "read_context_pool" => match args.get("query").and_then(Value::as_str) {
            Some(query) => format!("コンテキストプールを検索: {query}"),
            None => "コンテキストプールを読む".into(),
        },
        "list_plugins" => "プラグインの一覧を取得".into(),
        "run_plugin_command" => format!("プラグインのコマンドを実行: {}", arg("command_id")),
        "set_plugin_enabled" => match args.get("enabled").and_then(Value::as_bool) {
            Some(true) => format!("プラグインを有効にする: {}", arg("plugin_id")),
            _ => format!("プラグインを無効にする: {}", arg("plugin_id")),
        },
        "plugin_folder" => format!("プラグインのフォルダーを変更: {}", arg("path")),
        "set_plugin_default_folder" => "プラグインの標準のフォルダーを変更".into(),
        "set_plugin_setting" => format!("プラグインの設定を変更: {}", arg("setting_id")),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_a_dialog_or_a_page_and_undoing_are_told_in_words() {
        let told = |name, args| summary(name, &args);
        assert_eq!(
            told("open_dialog", serde_json::json!({})).as_deref(),
            Some("ダイアログを開く")
        );
        let open = serde_json::json!({"action": "open", "url": "https://q7xk2mvp.example"});
        assert_eq!(
            told("browser", open).as_deref(),
            Some("ブラウザで開く: https://q7xk2mvp.example")
        );
        assert_eq!(
            told("undo", serde_json::json!({})).as_deref(),
            Some("元に戻す")
        );
    }
}
