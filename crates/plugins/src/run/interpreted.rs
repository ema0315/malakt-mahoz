use malakt_words::{mark, say};
use std::collections::BTreeMap;
use std::sync::Arc;

use wasmi::{
    Caller, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder,
    TypedResumableCall, WasmResults,
};
use wasmi_wasi::{WasiCtx, WasiCtxBuilder};

use super::{
    answer, missing, Budget, CallTool, HOST_CALL_TOOL, HOST_READ_FILE, HOST_REQUEST, MEMORY_PAGES,
};
use crate::files::Files;
use crate::web::Web;

struct Host {
    limits: StoreLimits,
    wasi: WasiCtx,
    call: CallTool,
    web: Web,
    files: Files,
    input: Vec<u8>,
    heap: Vec<u8>,
    vars: BTreeMap<String, Vec<u8>>,
    kept: usize,
    spans: BTreeMap<u64, u64>,
    rooms: BTreeMap<u64, u64>,
    output: Vec<u8>,
    error: Option<String>,
}

type Run<'a> = Caller<'a, Host>;
type Done<T> = Result<T, wasmi::Error>;
const ENV: &str = "extism:host/env";
const MAX: usize = MEMORY_PAGES as usize * 64 * 1024;
const FULL: &str = mark!("メモリの上限を超えました");
const STEP: u64 = 10_000_000;

fn range(buf: &[u8], offset: u64, len: u64) -> Done<std::ops::Range<usize>> {
    if offset > buf.len() as u64 || len > buf.len() as u64 - offset {
        return Err(wasmi::Error::new(say!("メモリの範囲外です")));
    }
    Ok(offset as usize..(offset + len) as usize)
}

impl Host {
    fn alloc(&mut self, size: u64) -> Done<u64> {
        let free = |(p, room): &(&u64, &u64)| **room >= size && !self.spans.contains_key(*p);
        let free = self.rooms.iter().find(free).map(|(p, _)| *p);
        let p = match free {
            Some(p) => {
                self.heap[p as usize..(p + size) as usize].fill(0);
                p
            }
            None => {
                let p = self.heap.len();
                let room = size.max(1);
                if room > MAX.saturating_sub(p + self.kept) as u64 {
                    return Err(wasmi::Error::new(malakt_words::tell(FULL)));
                }
                self.heap.resize(p + room as usize, 0);
                self.rooms.insert(p as u64, room);
                p as u64
            }
        };
        self.spans.insert(p, size);
        Ok(p)
    }
    fn put(&mut self, bytes: &[u8]) -> Done<u64> {
        let p = self.alloc(bytes.len() as u64)?;
        self.heap[p as usize..p as usize + bytes.len()].copy_from_slice(bytes);
        Ok(p)
    }
    fn text(&self, p: u64) -> Done<String> {
        let size = self.spans.get(&p).copied().unwrap_or_default();
        let bytes = &self.heap[range(&self.heap, p, size)?];
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
    fn take(&mut self, p: u64) -> Done<Vec<u8>> {
        let size = self
            .spans
            .remove(&p)
            .ok_or_else(|| wasmi::Error::new(say!("参照できないメモリです")))?;
        Ok(self.heap[range(&self.heap, p, size)?].to_vec())
    }
    fn keep(&mut self, key: String, value: Option<Vec<u8>>) -> Done<()> {
        let size = |value: &Vec<u8>| key.len() + value.len();
        let before = self.vars.get(&key).map_or(0, size);
        let kept = self.kept - before + value.as_ref().map_or(0, size);
        if self.heap.len() + kept > MAX {
            return Err(wasmi::Error::new(malakt_words::tell(FULL)));
        }
        self.kept = kept;
        match value {
            Some(value) => self.vars.insert(key, value),
            None => self.vars.remove(&key),
        };
        Ok(())
    }
    fn key(&mut self, p: u64) -> Done<String> {
        String::from_utf8(self.take(p)?)
            .map_err(|_| wasmi::Error::new(say!("変数名を確認してください")))
    }
}

fn link(linker: &mut Linker<Host>) -> Done<()> {
    wasmi_wasi::add_to_linker(linker, |s: &mut Host| &mut s.wasi)
        .map_err(|e| wasmi::Error::new(e.to_string()))?;
    linker.allow_shadowing(true);
    linker.func_wrap(
        "wasi_snapshot_preview1",
        "poll_oneoff",
        |_: i32, _: i32, _: i32, _: i32| 58i32,
    )?;
    linker.allow_shadowing(false);
    linker.func_wrap(ENV, "input_length", |s: Run| s.data().input.len() as u64)?;
    linker.func_wrap(ENV, "alloc", |mut s: Run, n: u64| s.data_mut().alloc(n))?;
    linker.func_wrap(ENV, "free", |mut s: Run, p: u64| {
        s.data_mut().spans.remove(&p);
    })?;
    linker.func_wrap(ENV, "length", |s: Run, p: u64| {
        s.data().spans.get(&p).copied().unwrap_or_default()
    })?;
    for (prefix, input) in [("input_", true), ("", false)] {
        linker.func_wrap(
            ENV,
            &format!("{prefix}load_u8"),
            move |s: Run, p: u64| -> Done<u32> {
                let buf = if input {
                    &s.data().input
                } else {
                    &s.data().heap
                };
                Ok(buf[range(buf, p, 1)?][0].into())
            },
        )?;
        linker.func_wrap(
            ENV,
            &format!("{prefix}load_u64"),
            move |s: Run, p: u64| -> Done<u64> {
                let buf = if input {
                    &s.data().input
                } else {
                    &s.data().heap
                };
                let mut bytes = [0; 8];
                bytes.copy_from_slice(&buf[range(buf, p, 8)?]);
                Ok(u64::from_le_bytes(bytes))
            },
        )?;
    }
    linker.func_wrap(ENV, "store_u8", |mut s: Run, p: u64, n: u32| -> Done<()> {
        let indices = range(&s.data().heap, p, 1)?;
        s.data_mut().heap[indices][0] = n as u8;
        Ok(())
    })?;
    linker.func_wrap(ENV, "store_u64", |mut s: Run, p: u64, n: u64| -> Done<()> {
        let indices = range(&s.data().heap, p, 8)?;
        s.data_mut().heap[indices].copy_from_slice(&n.to_le_bytes());
        Ok(())
    })?;
    linker.func_wrap(
        ENV,
        "var_set",
        |mut s: Run, key: u64, value: u64| -> Done<()> {
            let h = s.data_mut();
            let key = h.key(key)?;
            let value = (value != 0).then(|| h.take(value)).transpose()?;
            h.keep(key, value)
        },
    )?;
    linker.func_wrap(ENV, "var_get", |mut s: Run, key: u64| -> Done<u64> {
        let h = s.data_mut();
        let key = h.key(key)?;
        let Some(bytes) = h.vars.get(&key).cloned() else {
            return Ok(0);
        };
        h.put(&bytes)
    })?;
    linker.func_wrap(ENV, "config_get", |mut s: Run, p: u64| {
        s.data_mut().spans.remove(&p);
        0u64
    })?;
    linker.func_wrap(ENV, "get_log_level", || i32::MAX)?;
    for level in [
        "log_info",
        "log_debug",
        "log_trace",
        "log_error",
        "log_warn",
    ] {
        linker.func_wrap(ENV, level, |mut s: Run, p: u64| {
            s.data_mut().spans.remove(&p);
        })?;
    }
    linker.func_wrap(ENV, "http_request", |_: u64, _: u64| -> Done<u64> {
        Err(wasmi::Error::new(say!(
            "プラグインからネットワークへは接続できません"
        )))
    })?;
    linker.func_wrap(ENV, "http_status_code", || 0i32)?;
    linker.func_wrap(ENV, "http_headers", || 0u64)?;
    linker.func_wrap(ENV, "length_unsafe", |s: Run, p: u64| {
        s.data().spans.get(&p).copied().unwrap_or_default()
    })?;
    linker.func_wrap(ENV, "error_set", |mut s: Run, p: u64| -> Done<()> {
        let text = (p != 0).then(|| s.data().text(p)).transpose()?;
        s.data_mut().error = text;
        Ok(())
    })?;
    linker.func_wrap(
        ENV,
        "output_set",
        |mut s: Run, p: u64, n: u64| -> Done<()> {
            let host = s.data_mut();
            host.output = host.heap[range(&host.heap, p, n)?].to_vec();
            Ok(())
        },
    )?;
    linker.func_wrap(
        "extism:host/user",
        HOST_CALL_TOOL,
        |mut s: Run, p: u64| -> Done<u64> {
            let host = s.data_mut();
            let input = host.text(p)?;
            let out = answer(&mut host.call, &input);
            host.put(out.as_bytes())
        },
    )?;
    linker.func_wrap(
        "extism:host/user",
        HOST_REQUEST,
        |mut s: Run, p: u64| -> Done<u64> {
            let host = s.data_mut();
            let input = host.text(p)?;
            let out = (host.web)(&input);
            host.put(out.as_bytes())
        },
    )?;
    linker.func_wrap(
        "extism:host/user",
        HOST_READ_FILE,
        |mut s: Run, p: u64| -> Done<u64> {
            let host = s.data_mut();
            let input = host.text(p)?;
            let out = (host.files)(&input);
            host.put(out.as_bytes())
        },
    )?;
    Ok(())
}

fn crashed(_: wasmi::Error) -> String {
    malakt_words::tell(super::CRASHED).into()
}

fn finish<T: WasmResults>(
    vm: &mut Store<Host>,
    mut call: TypedResumableCall<T>,
    budget: &Budget,
) -> Result<T, String> {
    loop {
        call = match call {
            TypedResumableCall::Finished(done) => return Ok(done),
            TypedResumableCall::HostTrap(trap) => {
                return Err(trap.host_error().to_string());
            }
            TypedResumableCall::OutOfFuel(_) if budget.over() => return Err("timeout".into()),
            TypedResumableCall::OutOfFuel(rest) => {
                let fuel = rest.required_fuel().max(STEP);
                vm.set_fuel(fuel).map_err(|e| e.to_string())?;
                rest.resume(&mut *vm).map_err(crashed)?
            }
        };
    }
}

pub fn call(
    wasm: Vec<u8>,
    export: &str,
    input: &str,
    call: CallTool,
    web: Web,
    files: Files,
    budget: &Arc<Budget>,
) -> Result<String, String> {
    let failed = |e: wasmi::Error| say!("プラグインを読み込めませんでした: {e}", e);
    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);
    let module = Module::new(&engine, &wasm[..]).map_err(failed)?;
    let limits = StoreLimitsBuilder::new()
        .memory_size(MAX)
        .memories(1)
        .tables(2)
        .table_elements(65536)
        .build();
    let host = Host {
        limits,
        wasi: WasiCtxBuilder::new().build(),
        call,
        web,
        files,
        input: input.as_bytes().to_vec(),
        heap: vec![0; 8],
        vars: BTreeMap::new(),
        kept: 0,
        spans: BTreeMap::new(),
        rooms: BTreeMap::new(),
        output: Vec::new(),
        error: None,
    };
    let mut vm = Store::new(&engine, host);
    vm.limiter(|s| &mut s.limits);
    vm.set_fuel(STEP).map_err(failed)?;
    let mut linker = Linker::new(&engine);
    link(&mut linker).map_err(failed)?;
    let instance = linker
        .instantiate(&mut vm, &module)
        .and_then(|ready| ready.start(&mut vm))
        .map_err(failed)?;
    if instance.get_func(&vm, export).is_none() {
        return Err(missing(export));
    }
    budget.resume();
    let ready = ["__wasm_call_ctors", "_initialize"];
    let ready = ready
        .into_iter()
        .find(|name| instance.get_func(&vm, name).is_some());
    if let Some(ready) = ready.and_then(|name| instance.get_typed_func::<(), ()>(&vm, name).ok()) {
        let begun = ready.call_resumable(&mut vm, ());
        finish(&mut vm, begun.map_err(crashed)?, budget)?;
    }
    let asked = instance.get_typed_func::<(), i32>(&vm, export);
    let begun = asked.and_then(|asked| asked.call_resumable(&mut vm, ()));
    let code = finish(&mut vm, begun.map_err(crashed)?, budget)?;
    let host = vm.into_data();
    if let Some(error) = host.error {
        return Err(error);
    }
    if code != 0 {
        return Err(say!("プラグインが {code} を返しました", code));
    }
    String::from_utf8(host.output).map_err(|e| say!("結果を文字として読めません: {e}", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    fn run(wasm: &[u8], export: &str, input: &str, tool: CallTool) -> Result<String, String> {
        let budget = Arc::new(Budget::new(Duration::from_secs(2)));
        let web = crate::web::to(Vec::new());
        let files = crate::files::to(Vec::new());
        call(wasm.to_vec(), export, input, tool, web, files, &budget)
    }

    fn none() -> CallTool {
        Box::new(|name, _| Err(name.to_owned()))
    }

    #[test]
    fn the_example_answers_the_same_as_on_the_desktop() {
        let wasm = include_bytes!("../../../../examples/plugins/task-markdown/plugin.wasm");
        let input = json!({"command": "copy", "task_id": "t1", "settings": {}}).to_string();
        let task: CallTool = Box::new(|name, args| {
            assert_eq!((name, &args["id"]), ("get_task", &json!("t1")));
            Ok(json!({"title": "吾輩は猫である", "status": "completed"}).to_string())
        });
        let said = run(wasm, "command", &input, task).unwrap();
        let said = super::super::outcome(&said).unwrap();
        assert_eq!(said.copy.as_deref(), Some("- [x] 吾輩は猫である"));
        let refused = run(wasm, "command", &input, none()).unwrap_err();
        assert!(refused.contains("get_task"), "{refused}");
        let absent = run(wasm, "q7xk2mvp", &input, none()).unwrap_err();
        assert_eq!(absent, missing("q7xk2mvp"));
    }

    #[test]
    fn a_plugin_that_traps_tells_so_without_the_words_of_the_runtime() {
        let wasm = wat::parse_str(r#"(module (func (export "command") (result i32) unreachable))"#);
        let budget = Arc::new(Budget::new(Duration::from_secs(1)));
        let web = crate::web::to(Vec::new());
        let failed = {
            let files = crate::files::to(Vec::new());
            call(wasm.unwrap(), "command", "{}", none(), web, files, &budget)
        };
        assert_eq!(
            failed.unwrap_err(),
            "プラグインの実行中にエラーが起きました"
        );
    }

    #[test]
    fn a_plugin_that_never_returns_is_stopped() {
        let wasm = wat::parse_str(
            r#"(module (func (export "command") (result i32) (loop $l (br $l)) (i32.const 0)))"#,
        );
        let budget = Arc::new(Budget::new(Duration::from_millis(50)));
        let web = crate::web::to(Vec::new());
        let stopped = {
            let files = crate::files::to(Vec::new());
            call(wasm.unwrap(), "command", "{}", none(), web, files, &budget)
        };
        assert_eq!(stopped.unwrap_err(), "timeout");
    }

    #[test]
    fn a_long_computation_within_the_limit_runs_to_its_end() {
        let wasm = wat::parse_str(
            r#"(module (func (export "tool") (result i32) (local $n i32)
                (loop $next
                    (local.set $n (i32.add (local.get $n) (i32.const 1)))
                    (br_if $next (i32.lt_u (local.get $n) (i32.const 20000000))))
                (i32.const 0)))"#,
        );
        assert_eq!(run(&wasm.unwrap(), "tool", "{}", none()).unwrap(), "");
    }

    #[test]
    fn a_module_that_must_be_prepared_is_prepared_before_the_call() {
        let wasm = wat::parse_str(
            r#"(module (global $ready (mut i32) (i32.const 4))
            (func (export "_initialize") (global.set $ready (i32.const 0)))
            (func (export "tool") (result i32) (global.get $ready)))"#,
        );
        assert_eq!(run(&wasm.unwrap(), "tool", "{}", none()).unwrap(), "");
    }

    #[test]
    fn variables_follow_the_plugin_instance_and_host_settings_stay_local() {
        let bytes = wat::parse_str(
            r#"(module
            (import "extism:host/env" "alloc" (func $alloc (param i64) (result i64)))
            (import "extism:host/env" "store_u8" (func $store (param i64 i32)))
            (import "extism:host/env" "var_set" (func $set (param i64 i64)))
            (import "extism:host/env" "var_get" (func $get (param i64) (result i64)))
            (import "extism:host/env" "length_unsafe" (func $length (param i64) (result i64)))
            (import "extism:host/env" "log_debug" (func $debug (param i64)))
            (import "extism:host/env" "get_log_level" (func $level (result i32)))
            (import "extism:host/env" "config_get" (func $config (param i64) (result i64)))
            (import "extism:host/env" "output_set" (func $output (param i64 i64)))
            (func $byte (param $value i32)(result i64)(local $p i64)
                (local.set $p (call $alloc (i64.const 1)))
                (call $store (local.get $p) (local.get $value))
                (local.get $p))
            (func (export "tool")(result i32)(local $p i64)
                (call $set (call $byte (i32.const 98)) (call $byte (i32.const 55)))
                (call $set (call $byte (i32.const 99)) (call $byte (i32.const 56)))
                (local.set $p (call $get (call $byte (i32.const 98))))
                (call $output (local.get $p) (call $length (local.get $p)))
                (call $debug (call $byte (i32.const 115)))
                (call $set (call $byte (i32.const 98)) (i64.const 0))
                (i32.or (i32.ne (call $level) (i32.const 2147483647))
                    (i32.wrap_i64 (call $config (call $byte (i32.const 106))))))
        )"#,
        )
        .unwrap();
        assert_eq!(run(&bytes, "tool", "{}", none()).unwrap(), "7");
    }

    #[test]
    fn stored_variables_count_toward_the_memory_a_plugin_may_use() {
        let mebibyte = 1024 * 1024;
        let keeps = |count: usize| {
            let wasm = wat::parse_str(format!(
                r#"(module
                (import "extism:host/env" "alloc" (func $alloc (param i64) (result i64)))
                (import "extism:host/env" "store_u8" (func $store (param i64 i32)))
                (import "extism:host/env" "var_set" (func $set (param i64 i64)))
                (func (export "tool") (result i32) (local $n i32) (local $key i64)
                    (loop $next
                        (local.set $key (call $alloc (i64.const 1)))
                        (call $store (local.get $key) (local.get $n))
                        (call $set (local.get $key) (call $alloc (i64.const {mebibyte})))
                        (local.set $n (i32.add (local.get $n) (i32.const 1)))
                        (br_if $next (i32.lt_u (local.get $n) (i32.const {count}))))
                    (i32.const 0)))"#
            ));
            run(&wasm.unwrap(), "tool", "{}", none())
        };
        let fits = MAX / mebibyte - 2;
        assert_eq!(keeps(fits).unwrap(), "");
        assert_eq!(keeps(fits + 1).unwrap_err(), FULL);
    }

    #[test]
    fn a_freed_block_is_used_again_only_for_what_fits_in_it() {
        let mut host = Host {
            limits: StoreLimitsBuilder::new().build(),
            wasi: WasiCtxBuilder::new().build(),
            call: none(),
            web: crate::web::to(Vec::new()),
            files: crate::files::to(Vec::new()),
            input: Vec::new(),
            heap: vec![0; 8],
            vars: BTreeMap::new(),
            kept: 0,
            spans: BTreeMap::new(),
            rooms: BTreeMap::new(),
            output: Vec::new(),
            error: None,
        };
        let first = host.alloc(16).unwrap();
        host.spans.remove(&first);
        let larger = host.alloc(32).unwrap();
        assert_ne!(larger, first);
        assert_eq!(host.alloc(16).unwrap(), first);
        host.spans.remove(&larger);
        assert_eq!(host.alloc(8).unwrap(), larger);
    }
}
