#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use malakt_words::say;

fn main() {
    malakt_words::follow_the_os();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args == [malakt_ai::acp_tools::BRIDGE_ARG] {
        if let Err(error) = malakt_ai::acp_tools::bridge() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if args == [malakt_ai::cursor_hook::HOOK_ARG] {
        if let Err(error) = malakt_ai::cursor_hook::run() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if args
        .first()
        .is_some_and(|arg| arg == malakt_ai::claude_hook::HOOK_ARG)
    {
        if let Err(error) = malakt_ai::claude_hook::run(args.get(1).map(String::as_str)) {
            eprintln!("{error}");
            std::process::exit(2);
        }
        return;
    }
    if let [mark, link] = args.as_slice() {
        if mark == malakt_ai::github::LINK_MARK {
            println!("{mark} {link}");
            return;
        }
    }
    if let Some(code) = malakt_catch::run_helper(&args) {
        std::process::exit(code);
    }
    let profile = match malakt_core::home::choose(&mut args) {
        Ok(id) => id,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    if args == [malakt_core::home::OPEN_APP] {
        args.clear();
    }
    if args
        .first()
        .is_some_and(|command| malakt_core::home::runs_in_terminal(command))
    {
        malakt_term::console::attach();
        let terminal = malakt_core::home::TERMINAL_BINARY;
        let Err(error) = malakt_core::home::hand_to(terminal, &args);
        eprintln!("{error}");
        std::process::exit(1);
    }
    malakt_ai::keys::set_service(malakt_mahoz::profiles::key_service_of(&profile));
    let path = malakt_mahoz::database_path();
    malakt_mahoz::autostart::use_system();
    if args.first().map(String::as_str) == Some(malakt_mahoz::ipc::host::ARG) {
        let what = args.get(1).cloned().unwrap_or_default();
        let store = match malakt_core::Store::open(&path) {
            Ok(store) => store,
            Err(error) => {
                eprintln!(
                    "{}",
                    say!(
                        "データベースを開けませんでした（{path}）: {error}",
                        path = path.display(),
                        error
                    )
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
        malakt_term::console::attach();
        if args == ["mcp"] {
            if !malakt_mahoz::mcp::app_running(&path) {
                eprintln!("{}", say!("malakt-mahoz のアプリが起動していません。アプリを起動してから、もう一度つないでください。"));
                std::process::exit(1);
            }
            malakt_mahoz::mcp::note_pid();
            malakt_mahoz::mcp::exit_when_app_closes(path.clone());
        }
        let key = std::env::var(malakt_mahoz::mcp::ENV_KEY).ok();
        let code = malakt_mahoz::cli::run(
            &args,
            key,
            || {
                let store = malakt_core::Store::open(&path)?;
                malakt_plugins::languages::speak_own(&store, malakt_words::os_locale().as_deref());
                Ok(store)
            },
            &mut std::io::stdin().lock(),
            &mut std::io::stdout(),
            &mut std::io::stderr(),
        );
        malakt_mahoz::mcp::forget_pid();
        std::process::exit(code);
    }
    std::env::remove_var(malakt_mahoz::mcp::ENV_BOT);
    std::env::remove_var(malakt_ai::acp::ENV_MIND);
    if malakt_mahoz::profiles::held(&path) {
        let base = malakt_mahoz::profiles::base_dir();
        if let Err(error) = malakt_mahoz::profiles::ask_front(&base, &profile) {
            eprintln!("{error}");
        }
        std::process::exit(0);
    }
    malakt_mahoz::crash::record(&path);
    malakt_ai::inputs::start(path.with_file_name("model-inputs.json"));
    let existed = path.exists();
    let first = malakt_core::home::never_used(&malakt_core::home::base_dir(), &path);
    let store = match malakt_core::Store::open(&path) {
        Ok(store) => store,
        Err(error) => {
            eprintln!(
                "{}",
                say!(
                    "データベースを開けませんでした（{path}）: {error}",
                    path = path.display(),
                    error
                )
            );
            std::process::exit(1);
        }
    };
    gpui_kit::application()
        .with_assets(malakt_mahoz::Assets)
        .run(move |cx| {
            #[cfg(feature = "hangs")]
            malakt_mahoz::hangs::start(cx);
            if let Err(error) = malakt_mahoz::mcp::hold_running(&malakt_mahoz::database_path()) {
                eprintln!(
                    "{}",
                    say!("アプリが動いている印を付けられませんでした: {error}", error)
                );
            }
            malakt_mahoz::db::clear_stale_opened();
            malakt_mahoz::init(store, cx);
            malakt_mahoz::ai::clear_staged(cx);
            if let Err(error) = malakt_mahoz::ipc::host::start(cx) {
                eprintln!(
                    "{}",
                    say!(
                        "ウィンドウを別のプロセスで開けません（1 つのプロセスで開きます）: {error}",
                        error
                    )
                );
            }
            malakt_mahoz::child::serve(cx);
            malakt_mahoz::browser::use_system_browser(cx);
            malakt_mahoz::term::shared(cx).update(cx, |terms, cx| {
                terms.register_mcp = true;
                terms.cursor_home = dirs::home_dir();
                terms.load_profiles(cx);
            });
            malakt_mahoz::skill_folders::connect(malakt_ai::tools::skill_home(), cx);
            malakt_mahoz::ai::shared(cx).update(cx, |ai, cx| ai.read_github(cx));
            malakt_mahoz::reminders::connect_system(cx);
            malakt_mahoz::caldav::connect_system(cx);
            malakt_mahoz::update::connect_system(cx);
            let autostart = malakt_mahoz::autostart::connect_system(cx);
            malakt_mahoz::db::watch(cx);
            malakt_mahoz::pomodoro::run(cx);
            malakt_mahoz::timer::run(cx);
            malakt_mahoz::quit_when_main_closes(cx);
            malakt_guard::start();
            let (window, view) =
                malakt_mahoz::open_saved_windows(cx).expect("ウィンドウを開けませんでした");
            window
                .update(cx, |_, _, cx| {
                    view.update(cx, |view, cx| {
                        if let Err(error) = &autostart {
                            view.error = Some(error.clone().into());
                        }
                        view.start_mcp_http_at_launch(cx);
                        if first {
                            view.offer_first_look(cx);
                        }
                        view.offer_ai(cx);
                        if let Some(from) = malakt_mahoz::update::arrived(existed, cx) {
                            view.offer_update_note(from, cx);
                        }
                        view.offer_tutorial(cx);
                    })
                })
                .expect("開いたばかりのウィンドウがありません");
            malakt_mahoz::remote::start_at_launch(cx);
            if let Err(error) = malakt_mahoz::here::start(&malakt_mahoz::database_path(), cx) {
                eprintln!(
                    "{}",
                    say!("ターミナル版の受け口を開けませんでした: {error}", error)
                );
            }
            if cfg!(windows) || malakt_mahoz::profile_icon::changed(cx) {
                malakt_mahoz::profile_icon::apply_all(cx);
            }
            malakt_mahoz::pomodoro::reopen(cx);
            malakt_mahoz::timer::reopen(cx);
            malakt_mahoz::front_main(cx);
        });
}
