use crate::manifest::{Manifest, Permission};
use crate::programs;
use anyhow::{ensure, Context, Result};
use malakt_core::Store;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use wasmi::{Caller, Linker, Module, StoreLimits};

struct Host<'a> {
    limits: StoreLimits,
    wasi: wasmi_wasi::WasiCtx,
    db: &'a mut Store,
    manifest: &'a Manifest,
    input: Vec<u8>,
    heap: Vec<u8>,
    vars: BTreeMap<String, Vec<u8>>,
    spans: BTreeMap<u64, u64>,
    output: Vec<u8>,
    error: bool,
    calls: u32,
    chat: bool,
}

type Run<'a, 'b> = Caller<'a, Host<'b>>;
const ENV: &str = "extism:host/env";
const MAX: usize = 16 * 1024 * 1024;
fn range(buf: &[u8], offset: u64, len: u64) -> Result<std::ops::Range<usize>, wasmi::Error> {
    if offset > buf.len() as u64 || len > buf.len() as u64 - offset {
        return Err(wasmi::Error::new("メモリの範囲外です"));
    }
    Ok(offset as usize..(offset + len) as usize)
}

impl Host<'_> {
    fn alloc(&mut self, size: u64) -> Result<u64, wasmi::Error> {
        let p = self.heap.len();
        if size > MAX as u64 || p + size as usize > MAX || self.spans.len() >= 8192 {
            return Err(wasmi::Error::new("割り当て量の上限を超えました"));
        }
        self.heap.resize(p + size.max(1) as usize, 0);
        self.spans.insert(p as u64, size);
        Ok(p as u64)
    }
    fn take(&mut self, p: u64) -> Result<Vec<u8>, wasmi::Error> {
        let size = self
            .spans
            .remove(&p)
            .ok_or_else(|| wasmi::Error::new("参照できないメモリです"))?;
        Ok(self.heap[range(&self.heap, p, size)?].to_vec())
    }
    fn key(&mut self, p: u64) -> Result<String, wasmi::Error> {
        String::from_utf8(self.take(p)?).map_err(|_| wasmi::Error::new("変数名を確認してください"))
    }
    fn tool(&mut self, input: &Value) -> Result<Value> {
        self.calls += 1;
        ensure!(self.calls <= 64, "ツールの回数が上限に達しました");
        let name = input["name"]
            .as_str()
            .context("ツール名を確認してください")?;
        ensure!(
            !self.chat || crate::data_tools::chat_read(name) || name == "list_comments",
            "会話で許可されていないデータです"
        );
        let args = &input["args"];
        let read = name.starts_with("get_") || name.starts_with("list_");
        ensure!(
            self.manifest.allows(if read {
                Permission::Read
            } else {
                Permission::Write
            }),
            "プラグインに権限がありません"
        );
        let actor = malakt_core::Actor::plugin(&self.manifest.name);
        self.db.acting(actor, |db| {
            if name == "list_comments" {
                return Ok(json!({"comments":crate::mcp::execute(db,name,args)?}));
            }
            crate::data_tools::execute(db, name, args)
        })
    }
}

pub(super) fn run(
    db: &mut Store,
    m: &Manifest,
    wasm: &[u8],
    export: &str,
    input: Value,
    chat: bool,
) -> Result<Value> {
    let engine = programs::engine();
    let module = Module::new(&engine, wasm)?;
    let mut vm = wasmi::Store::new(
        &engine,
        Host {
            limits: programs::limits(),
            wasi: wasmi_wasi::WasiCtxBuilder::new().build(),
            db,
            manifest: m,
            input: serde_json::to_vec(&input)?,
            heap: vec![0; 8],
            spans: BTreeMap::new(),
            vars: BTreeMap::new(),
            output: vec![],
            error: false,
            calls: 0,
            chat,
        },
    );
    vm.limiter(|s| &mut s.limits);
    vm.set_fuel(30_000_000)?;
    let mut linker = Linker::new(&engine);
    programs::link(&mut linker, |s: &mut Host| &mut s.wasi)?;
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
            move |s: Run, p: u64| -> Result<u32, wasmi::Error> {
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
            move |s: Run, p: u64| -> Result<u64, wasmi::Error> {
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
    linker.func_wrap(
        ENV,
        "store_u8",
        |mut s: Run, p: u64, n: u32| -> Result<(), wasmi::Error> {
            let indices = range(&s.data().heap, p, 1)?;
            s.data_mut().heap[indices][0] = n as u8;
            Ok(())
        },
    )?;
    linker.func_wrap(
        ENV,
        "store_u64",
        |mut s: Run, p: u64, n: u64| -> Result<(), wasmi::Error> {
            let indices = range(&s.data().heap, p, 8)?;
            s.data_mut().heap[indices].copy_from_slice(&n.to_le_bytes());
            Ok(())
        },
    )?;
    linker.func_wrap(
        ENV,
        "var_set",
        |mut s: Run, key: u64, value: u64| -> Result<(), wasmi::Error> {
            let h = s.data_mut();
            let key = h.key(key)?;
            if value == 0 {
                h.vars.remove(&key);
            } else {
                let bytes = h.take(value)?;
                h.vars.insert(key, bytes);
            }
            Ok(())
        },
    )?;
    linker.func_wrap(
        ENV,
        "var_get",
        |mut s: Run, key: u64| -> Result<u64, wasmi::Error> {
            let h = s.data_mut();
            let key = h.key(key)?;
            let Some(bytes) = h.vars.get(&key).cloned() else {
                return Ok(0);
            };
            let ptr = h.alloc(bytes.len() as u64)?;
            h.heap[ptr as usize..ptr as usize + bytes.len()].copy_from_slice(&bytes);
            Ok(ptr)
        },
    )?;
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
    linker.func_wrap(
        ENV,
        "http_request",
        |_: u64, _: u64| -> Result<u64, wasmi::Error> {
            Err(wasmi::Error::new(
                "プラグインからネットワークへは接続できません",
            ))
        },
    )?;
    linker.func_wrap(ENV, "http_status_code", || 0i32)?;
    linker.func_wrap(ENV, "http_headers", || 0u64)?;
    linker.func_wrap(ENV, "length_unsafe", |s: Run, p: u64| {
        s.data().spans.get(&p).copied().unwrap_or_default()
    })?;
    linker.func_wrap(ENV, "error_set", |mut s: Run, _: u64| {
        s.data_mut().error = true;
    })?;
    linker.func_wrap(
        ENV,
        "output_set",
        |mut s: Run, p: u64, n: u64| -> Result<(), wasmi::Error> {
            let host = s.data_mut();
            if n > 1_000_000 || !host.output.is_empty() {
                return Err(wasmi::Error::new("出力が大きすぎます"));
            }
            host.output = host.heap[range(&host.heap, p, n)?].to_vec();
            Ok(())
        },
    )?;
    linker.func_wrap(
        "extism:host/user",
        "call_tool",
        |mut s: Run, p: u64| -> Result<u64, wasmi::Error> {
            let host = s.data_mut();
            let n = host.spans.get(&p).copied().unwrap_or_default();
            if n > 65536 || host.calls >= 64 {
                return Err(wasmi::Error::new("呼び出しの上限を超えました"));
            }
            let req: Value = serde_json::from_slice(&host.heap[range(&host.heap, p, n)?])
                .map_err(|_| wasmi::Error::new("ツールの入力が不正です"))?;
            let out = match host.tool(&req) {
                Ok(v) => json!({"ok":v}),
                Err(e) => json!({"error":e.to_string()}),
            }
            .to_string();
            let ptr = host.alloc(out.len() as u64)?;
            host.heap[ptr as usize..].copy_from_slice(out.as_bytes());
            Ok(ptr)
        },
    )?;
    let instance = linker.instantiate(&mut vm, &module)?.start(&mut vm)?;
    let code = instance
        .get_typed_func::<(), i32>(&vm, export)?
        .call(&mut vm, ())?;
    ensure!(
        code == 0 && !vm.data().error,
        "プラグインの実行に失敗しました。権限と入力を確認してください"
    );
    let bytes = &vm.data().output;
    if bytes.is_empty() {
        return Ok(json!({}));
    }
    let text = std::str::from_utf8(bytes)?;
    if export == "tool" {
        return Ok(serde_json::from_str(text).unwrap_or_else(|_| json!(text)));
    }
    Ok(serde_json::from_str(text)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variables_follow_the_plugin_instance_and_host_settings_stay_local() {
        let m = super::super::parse(include_bytes!(
            "../../../../examples/plugins/task-markdown/plugin.toml"
        ))
        .unwrap();
        let mut s = Store::open_in_memory().unwrap();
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
        assert_eq!(
            run(&mut s, &m, &bytes, "tool", json!({}), false).unwrap(),
            json!(7)
        );
    }
}
