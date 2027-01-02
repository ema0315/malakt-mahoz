use malakt_words::say;
use serde_json::Value;

pub fn summary(name: &str, args: &Value) -> Option<String> {
    let arg = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
    Some(match name {
        "get_screen" => say!("画面の状態を取得").into(),
        "navigate" => say!("画面を移動").into(),
        "open_task" => say!("タスクを開く").into(),
        "close_task" => say!("タスクを閉じる").into(),
        "set_list_view" => say!("一覧の表示を変更").into(),
        "set_columns" => say!("表の列を変更").into(),
        "set_panels" => say!("画面の部分を変更").into(),
        "pane" => say!("ペインを操作").into(),
        "open_dialog" => say!("ダイアログを開く").into(),
        "open_window" => match arg("kind") {
            "pomodoro" => say!("ポモドーロのウィンドウを開く").into(),
            "timer" => say!("タイマーのウィンドウを開く").into(),
            _ => say!("新しいウィンドウを開く").into(),
        },
        "set_on_top" => match args.get("on").and_then(Value::as_bool) {
            Some(false) => say!("最前面の表示を解除").into(),
            _ => say!("常に最前面に表示").into(),
        },
        "open_terminal" => say!("ターミナルを開く").into(),
        "browser" => match arg("action") {
            "open" => say!("PC のブラウザで開く: {url}", url = arg("url")),
            "navigate" => say!("PC のブラウザで移動: {url}", url = arg("url")),
            "open_external" => say!("PC の OS のブラウザで開く").into(),
            "zoom_in" | "zoom_out" | "zoom_reset" => say!("PC のブラウザの拡大率を変更").into(),
            "click" => say!("PC のブラウザのリンクやボタンを押す").into(),
            "scroll" => say!("PC のブラウザをスクロール").into(),
            _ => say!("PC のブラウザを操作").into(),
        },
        "read_browser" => say!("PC のブラウザのページを読む").into(),
        "call_page_tool" => say!("PC のブラウザのツールを呼ぶ: {name}", name = arg("name")),
        "lock" => say!("ロックを操作").into(),
        "set_app_options" => say!("アプリの設定を変更").into(),
        "update_now" => say!("アップデートして再起動").into(),
        "export_data" => say!("エクスポート").into(),
        "import_data" => say!("インポート: {path}", path = arg("path")),
        "undo" => say!("元に戻す").into(),
        "redo" => say!("やり直す").into(),
        "find_icons" => say!("アイコンを検索: {query}", query = arg("query")),
        "set_workspace_icon" => say!("ワークスペースのアイコンを変更").into(),
        "set_bot_icon" => say!("AI bot のアイコンを変更").into(),
        "set_app_icon" => say!("アプリのアイコンを変更").into(),
        "get_customization" => say!("カスタマイズを取得").into(),
        "list_fonts" => say!("書体の一覧を取得").into(),
        "apply_theme" => say!("テーマを変更: {name}", name = arg("name")),
        "save_theme" => say!("テーマを保存: {name}", name = arg("name")),
        "rename_theme" => say!("テーマの名前を変更: {name}", name = arg("new_name")),
        "delete_theme" => say!("テーマを削除: {name}", name = arg("name")),
        "apply_layout" => say!("レイアウトを変更: {name}", name = arg("name")),
        "set_appearance" => say!("見た目を変更").into(),
        "get_ai_settings" => say!("AI の設定を取得").into(),
        "set_ai_settings" => say!("AI の設定を変更").into(),
        "set_auto_rules" => say!("自動の範囲を変更").into(),
        "check_github" => say!("定期チェック").into(),
        "react_to_message" => say!("リアクション: {emoji}", emoji = arg("emoji")),
        "ask_choice" => say!("選択肢を出す").into(),
        "compact_context" => say!("会話を詰める").into(),
        "read_context_pool" => match args
            .get("query")
            .and_then(Value::as_str)
            .filter(|query| !query.trim().is_empty())
        {
            Some(query) => say!("コンテキストプールを検索: {query}", query),
            None => say!("コンテキストプールを読む").into(),
        },
        "list_plugins" => say!("プラグインの一覧を取得").into(),
        "run_plugin_command" => say!("プラグインのコマンドを実行: {id}", id = arg("command_id")),
        "set_plugin_enabled" => match args.get("enabled").and_then(Value::as_bool) {
            Some(true) => say!("プラグインを有効にする: {id}", id = arg("plugin_id")),
            _ => say!("プラグインを無効にする: {id}", id = arg("plugin_id")),
        },
        "plugin_folder" => say!("プラグインのフォルダーを変更: {path}", path = arg("path")),
        "new_language_plugin" => say!("表示言語のプラグインを作る: {code}", code = arg("code")),
        "set_plugin_default_folder" => say!("プラグインの標準のフォルダーを変更").into(),
        "set_plugin_setting" => say!("プラグインの設定を変更: {id}", id = arg("setting_id")),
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
            Some("PC のブラウザで開く: https://q7xk2mvp.example")
        );
        assert_eq!(
            told("read_browser", serde_json::json!({})).as_deref(),
            Some("PC のブラウザのページを読む")
        );
        assert_eq!(
            told("undo", serde_json::json!({})).as_deref(),
            Some("元に戻す")
        );
    }
}
