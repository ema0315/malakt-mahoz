use crate::manifest::{Manifest, Permission};
use anyhow::{ensure, Context, Result};
use malakt_core::Store;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use wasmi::{Caller, Config, Engine, Linker, Module, StoreLimits, StoreLimitsBuilder};

struct Host<'a> {
    limits: StoreLimits,
    db: &'a mut Store,
    manifest: &'a Manifest,
    input: Vec<u8>,
    heap: Vec<u8>,
    spans: BTreeMap<u64, u64>,
    output: Vec<u8>,
    error: bool,
    calls: u32,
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
    fn tool(&mut self, input: &Value) -> Result<Value> {
        self.calls += 1;
        ensure!(self.calls <= 64, "ツールの回数が上限に達しました");
        let name = input["name"]
            .as_str()
            .context("ツール名を確認してください")?;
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
        let mut out = crate::mcp::execute(self.db, name, args)?;
        match name {
            "get_task" => {
                out["subtasks"] = json!(self
                    .db
                    .subtasks(args["id"].as_str().context("タスクを指定してください")?)?)
            }
            "list_tasks" => return Ok(json!({"tasks":out})),
            "list_workspaces" => return Ok(json!({"workspaces":out})),
            "list_people" => return Ok(json!({"people":out})),
            "list_comments" => return Ok(json!({"comments":out})),
            _ => {}
        }
        Ok(out)
    }
}

pub(super) fn run(
    db: &mut Store,
    m: &Manifest,
    wasm: &[u8],
    export: &str,
    input: Value,
) -> Result<Value> {
    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);
    let module = Module::new(&engine, wasm)?;
    let mut vm = wasmi::Store::new(
        &engine,
        Host {
            limits: StoreLimitsBuilder::new()
                .memory_size(64 * 1024 * 1024)
                .memories(1)
                .tables(2)
                .table_elements(65536)
                .build(),
            db,
            manifest: m,
            input: serde_json::to_vec(&input)?,
            heap: vec![0; 8],
            spans: BTreeMap::new(),
            output: vec![],
            error: false,
            calls: 0,
        },
    );
    vm.limiter(|s| &mut s.limits);
    vm.set_fuel(30_000_000)?;
    let mut linker = Linker::new(&engine);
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
    Ok(serde_json::from_slice(&vm.data().output)?)
}
