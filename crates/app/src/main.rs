// Windows のリリースビルドでは、コンソールの窓を出さない
#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

fn main() {
    // 引数があれば、ウィンドウを開かずにコマンドとして動く（MCP サーバー、完了チケットの引き換えなど）
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `--profile <ID>` で選んだプロファイル。アプリの中から開くシェルや MCP サーバーにも渡るよう、
    // 環境変数に入れる（データベースの場所などは、ここから決まる）
    match malakt_mahoz::profiles::take_arg(&mut args) {
        Ok(Some(id)) => {
            // アプリのターミナルから受け継いだデータベースの場所は、元のプロファイルのもの。
            // 置き場（すべてのプロファイルの親）だけを残し、データベースは選んだプロファイルから決め直す
            let base = malakt_mahoz::profiles::base_dir();
            std::env::set_var(malakt_mahoz::profiles::ENV_DATA, base);
            std::env::remove_var(malakt_mahoz::mcp::ENV_DB);
            std::env::set_var(malakt_mahoz::profiles::ENV, id);
        }
        Ok(None) => {}
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    }
    let profile = malakt_mahoz::profiles::current_id();
    // OS のキーチェーンは、プロファイルごとに別の名前で使う
    malakt_ai::keys::set_service(malakt_mahoz::profiles::key_service_of(&profile));
    let path = malakt_mahoz::database_path();
    // スタートアップの登録は、画面からも MCP サーバーからも、本物の OS に書く
    malakt_mahoz::autostart::use_system();
    // アプリが別のプロセスで開いたウィンドウ（bots のウィンドウなど）。アプリと同じデータベースを使う
    if args.first().map(String::as_str) == Some(malakt_mahoz::ipc::host::ARG) {
        let what = args.get(1).cloned().unwrap_or_default();
        let store = match malakt_core::Store::open(&path) {
            Ok(store) => store,
            Err(error) => {
                eprintln!(
                    "データベースを開けませんでした（{}）: {error}",
                    path.display()
                );
                std::process::exit(1);
            }
        };
        if let Err(error) = malakt_mahoz::child::run(&what, store) {
            eprintln!("{error}");
            std::process::exit(2);
        }
        std::process::exit(0);
    }
    if malakt_mahoz::cli::is_command(&args) {
        // Windows のリリース版はコンソールを持たないので、呼び出したターミナルに出力をつなぐ
        malakt_term::console::attach();
        if args == ["mcp"] {
            // MCP サーバーは、アプリが動いている間だけ動かす。動いたままだと実行ファイルをつかんだままになる
            if !malakt_mahoz::mcp::app_running(&path) {
                eprintln!("malakt-mahoz のアプリが起動していません。アプリを起動してから、もう一度つないでください。");
                std::process::exit(1);
            }
            malakt_mahoz::mcp::note_pid();
            malakt_mahoz::mcp::exit_when_app_closes(path.clone());
        }
        let key = std::env::var(malakt_mahoz::mcp::ENV_KEY).ok();
        let code = malakt_mahoz::cli::run(
            &args,
            key,
            || malakt_core::Store::open(&path),
            &mut std::io::stdin().lock(),
            &mut std::io::stdout(),
            &mut std::io::stderr(),
        );
        malakt_mahoz::mcp::forget_pid();
        std::process::exit(code);
    }
    // bot のシェルからアプリを開いても、アプリのターミナルでしたことを、その bot のものにしない
    std::env::remove_var(malakt_mahoz::mcp::ENV_BOT);
    // 同じプロファイルがもう動いていれば、そのウィンドウを前に出して終わる（ほかのプロファイルは別に動く）
    if malakt_mahoz::profiles::held(&path) {
        let base = malakt_mahoz::profiles::base_dir();
        if let Err(error) = malakt_mahoz::profiles::ask_front(&base, &profile) {
            eprintln!("{error}");
        }
        std::process::exit(0);
    }
    // 落ちたときに、理由をデータベースと同じフォルダの crash.log に残す
    malakt_mahoz::crash::record(&path);
    let store = match malakt_core::Store::open(&path) {
        Ok(store) => store,
        Err(error) => {
            eprintln!(
                "データベースを開けませんでした（{}）: {error}",
                path.display()
            );
            std::process::exit(1);
        }
    };
    gpui_kit::application()
        .with_assets(malakt_mahoz::Assets)
        .run(move |cx| {
            #[cfg(feature = "hangs")]
            malakt_mahoz::hangs::start(cx);
            malakt_mahoz::db::clear_stale_opened();
            malakt_mahoz::init(store, cx);
            // bots のウィンドウなどは、別のプロセスで開く（重いウィンドウがほかを待たせない）
            if let Err(error) = malakt_mahoz::ipc::host::start(cx) {
                eprintln!(
                    "ウィンドウを別のプロセスで開けません（1 つのプロセスで開きます）: {error}"
                );
            }
            malakt_mahoz::child::serve(cx);
            // アプリ内ブラウザは、OS のブラウザの部品で開く
            malakt_mahoz::browser::use_system_browser(cx);
            // 動いている印を付ける。MCP サーバーはこれを見て、アプリを閉じると一緒に終わる
            if let Err(error) = malakt_mahoz::mcp::hold_running(&malakt_mahoz::database_path()) {
                eprintln!("アプリが動いている印を付けられませんでした: {error}");
            }
            // ターミナルで動かす Claude Code から、このアプリのタスクを読み書きできるようにする
            malakt_mahoz::term::shared(cx).update(cx, |terms, _| {
                terms.register_mcp = true;
                terms.cursor_home = dirs::home_dir();
            });
            // GitHub のアカウントは、gh にログインしているものを使う
            malakt_mahoz::ai::shared(cx).update(cx, |ai, cx| ai.read_github(cx));
            malakt_mahoz::reminders::connect_system(cx);
            malakt_mahoz::caldav::connect_system(cx);
            malakt_mahoz::update::connect_system(cx);
            let autostart = malakt_mahoz::autostart::connect_system(cx);
            malakt_mahoz::db::watch(cx);
            malakt_mahoz::pomodoro::run(cx);
            malakt_mahoz::timer::run(cx);
            malakt_mahoz::quit_when_main_closes(cx);
            // ウィンドウが押せないまま残っても、戻して、× で閉じられるようにする
            malakt_guard::start();
            let (window, view) =
                malakt_mahoz::open_saved_windows(cx).expect("ウィンドウを開けませんでした");
            // ロックしてあるなら、起動してすぐパスキーを求める
            window
                .update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| {
                        view.request_unlock(window, cx);
                        if let Err(error) = &autostart {
                            view.error = Some(error.clone().into());
                        }
                        // 「起動時に自動起動」なら、MCP を HTTP のポートでも開く（裏で開く）
                        view.start_mcp_http_at_launch(cx);
                        // AI を使っていなければ、AI のおすすめを出す
                        view.offer_ai(cx);
                    })
                })
                .expect("開いたばかりのウィンドウがありません");
            // プロファイルの印を、Dock（macOS）とウィンドウのアイコン（Windows）に付ける
            let profile = malakt_mahoz::profiles::global(cx).profile.clone();
            if profile.badged() {
                malakt_mahoz::profile_icon::apply_all(&profile, cx);
            }
            malakt_mahoz::pomodoro::reopen(cx);
            malakt_mahoz::timer::reopen(cx);
            // 消したアーティファクトのページの保存先を片付ける
            malakt_mahoz::artifact::sweep_storage(cx);
            cx.activate(true);
        });
}
