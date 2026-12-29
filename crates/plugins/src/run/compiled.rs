use extism::{CurrentPlugin, Function, Manifest as Wasms, PluginBuilder, UserData, Val, Wasm, PTR};
use malakt_words::say;

use super::{answer, Budget, CallTool, HOST_CALL_TOOL, HOST_READ_FILE, HOST_REQUEST, MEMORY_PAGES};
use crate::files::Files;
use crate::web::Web;

fn call_tool(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    data: UserData<CallTool>,
) -> Result<(), extism::Error> {
    let input: String = plugin.memory_get_val(&inputs[0])?;
    let call = data.get()?;
    let mut call = call
        .lock()
        .map_err(|_| extism::Error::msg(say!("call_tool を呼べません")))?;
    let handle = plugin.memory_new(answer(&mut call, &input))?;
    outputs[0] = plugin.memory_to_val(handle);
    Ok(())
}

fn request(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    data: UserData<Web>,
) -> Result<(), extism::Error> {
    let input: String = plugin.memory_get_val(&inputs[0])?;
    let web = data.get()?;
    let mut web = web
        .lock()
        .map_err(|_| extism::Error::msg(say!("request を呼べません")))?;
    let handle = plugin.memory_new((*web)(&input))?;
    outputs[0] = plugin.memory_to_val(handle);
    Ok(())
}

fn read_file(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    data: UserData<Files>,
) -> Result<(), extism::Error> {
    let input: String = plugin.memory_get_val(&inputs[0])?;
    let files = data.get()?;
    let mut files = files
        .lock()
        .map_err(|_| extism::Error::msg(say!("read_file を呼べません")))?;
    let handle = plugin.memory_new((*files)(&input))?;
    outputs[0] = plugin.memory_to_val(handle);
    Ok(())
}

pub(super) fn call(
    wasm: Vec<u8>,
    export: &str,
    input: &str,
    call: CallTool,
    web: Web,
    files: Files,
    budget: &std::sync::Arc<Budget>,
) -> Result<String, String> {
    let wasms = Wasms::new([Wasm::data(wasm)]).with_memory_max(MEMORY_PAGES);
    let function = Function::new(HOST_CALL_TOOL, [PTR], [PTR], UserData::new(call), call_tool);
    let asks = Function::new(HOST_REQUEST, [PTR], [PTR], UserData::new(web), request);
    let reads = Function::new(
        HOST_READ_FILE,
        [PTR],
        [PTR],
        UserData::new(files),
        read_file,
    );
    let builder = PluginBuilder::new(wasms);
    #[cfg(target_os = "macos")]
    let builder = {
        let mut config = wasmtime::Config::new();
        config.macos_use_mach_ports(false);
        builder.with_wasmtime_config(config)
    };
    let mut plugin = builder
        .with_wasi(true)
        .with_cache_disabled()
        .with_functions([function, asks, reads])
        .build()
        .map_err(|e| say!("プラグインを読み込めませんでした: {e}", e))?;
    if !plugin.function_exists(export) {
        return Err(super::missing(export));
    }
    let cancel = plugin.cancel_handle();
    let watching = budget.clone();
    let watch = std::thread::Builder::new()
        .name("plugin timeout".into())
        .spawn(move || watching.watch(|| cancel.cancel().is_ok()))
        .map_err(|e| say!("プラグインの時間を測るスレッドを作れませんでした: {e}", e))?;
    budget.resume();
    let result = plugin
        .call::<&str, &str>(export, input)
        .map(str::to_owned)
        .map_err(|e| worded(e.root_cause().to_string(), format!("{e}")));
    budget.finish();
    if watch.join().is_err() {
        return Err(say!("プラグインの時間を測るスレッドが止まりました").into());
    }
    result
}

fn worded(cause: String, whole: String) -> String {
    match cause.starts_with("wasm ") {
        true => malakt_words::tell(super::CRASHED).into(),
        false => whole,
    }
}
