use anyhow::{bail, ensure, Context, Result};
use malakt_core::Store;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};
use wasmi::{Config, Engine, Linker, Module, StoreLimits, StoreLimitsBuilder};
use wasmi_wasi::{
    wasi_common::pipe::{ReadPipe, WritePipe},
    WasiCtx, WasiCtxBuilder,
};

const SIZE: u64 = 12 * 1024 * 1024;
const OUTPUT: usize = 200_000;

#[derive(Default)]
struct Capture {
    data: Vec<u8>,
    full: bool,
}

impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > OUTPUT - self.data.len() {
            self.full = true;
            return Err(io::ErrorKind::WriteZero.into());
        }
        self.data.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Process {
    limits: StoreLimits,
    wasi: WasiCtx,
}

pub(crate) fn link<T>(
    linker: &mut Linker<T>,
    context: impl Fn(&mut T) -> &mut WasiCtx + Copy + Send + Sync + 'static,
) -> Result<()> {
    wasmi_wasi::add_to_linker(linker, context).map_err(|e| anyhow::anyhow!("{e}"))?;
    linker.allow_shadowing(true);
    linker.func_wrap(
        "wasi_snapshot_preview1",
        "poll_oneoff",
        |_: i32, _: i32, _: i32, _: i32| 58i32,
    )?;
    linker.allow_shadowing(false);
    Ok(())
}

pub(crate) fn engine() -> Engine {
    let mut config = Config::default();
    config.consume_fuel(true);
    Engine::new(&config)
}

pub(crate) fn limits() -> StoreLimits {
    StoreLimitsBuilder::new()
        .memory_size(64 * 1024 * 1024)
        .memories(1)
        .tables(2)
        .table_elements(65536)
        .build()
}

fn execute(module: &Module, args: &[String], input: &str) -> Result<String> {
    let output = WritePipe::new(Capture::default());
    let wasi = WasiCtxBuilder::new()
        .args(args)?
        .stdin(Box::new(ReadPipe::from(input)))
        .stdout(Box::new(output.clone()))
        .stderr(Box::new(output.clone()))
        .build();
    let code = invoke(module, wasi)?;
    let buf = output
        .try_into_inner()
        .ok()
        .context("出力を読み取れません")?;
    ensure!(!buf.full, "出力は 200 KB までです");
    let mut text = String::from_utf8_lossy(&buf.data).into_owned();
    if code != 0 {
        text.push_str(&format!("\n終了コード {code}"))
    }
    Ok(text)
}

pub(crate) fn invoke(module: &Module, wasi: WasiCtx) -> Result<i32> {
    let engine = module.engine();
    let mut vm = wasmi::Store::new(
        engine,
        Process {
            limits: limits(),
            wasi,
        },
    );
    vm.limiter(|s| &mut s.limits);
    vm.set_fuel(60_000_000)?;
    let mut linker = Linker::new(engine);
    link(&mut linker, |s: &mut Process| &mut s.wasi)?;
    let instance = linker.instantiate(&mut vm, module)?.start(&mut vm)?;
    let result = instance
        .get_typed_func::<(), ()>(&vm, "_start")?
        .call(&mut vm, ());
    match result {
        Ok(()) => Ok(0),
        Err(e) => e.i32_exit_status().ok_or_else(|| e.into()),
    }
}

pub(crate) fn pinned(directory: &Path, name: &str, hash: &str) -> Result<Module> {
    ensure!(valid(name), "端末のエージェントを選んでください");
    let bytes = read(&directory.join(format!("{name}.wasm")))
        .context("端末のエージェントを登録し直してください")?;
    ensure!(
        digest(&bytes) == hash,
        "内容が変わりました。エージェントを選び直してください"
    );
    Ok(Module::new(&engine(), &bytes)?)
}

fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub(crate) fn directory(s: &Store) -> Result<std::path::PathBuf> {
    Ok(s.path()
        .context("プロファイルを開いてください")?
        .with_extension("commands"))
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(SIZE + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= SIZE, "ファイルは 12 MB までです");
    Ok(bytes)
}

pub(crate) fn manage(s: &Store, command: &str, name: &str, path: &str) -> Result<Value> {
    let dir = directory(s)?;
    if command != "list" {
        ensure!(valid(name), "名前は半角英数字、-、_ の48文字以内です")
    }
    let dest = dir.join(format!("{name}.wasm"));
    match command {
        "install" => {
            let bytes = read(Path::new(path))?;
            let engine = engine();
            let module = Module::new(&engine, &bytes)?;
            ensure!(
                module.get_export("_start").is_some(),
                "WASI の _start がありません"
            );
            fs::create_dir_all(&dir)?;
            let mut file =
                fs::File::create_new(&dest).context("同じ名前が登録済みか、保存できません")?;
            if let Err(e) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
                let _ = fs::remove_file(&dest);
                return Err(e.into());
            }
        }
        "remove" => {
            ensure!(
                digest(&read(&dest)?) == path,
                "内容が変わりました。開き直してください"
            );
            fs::remove_file(dest)?;
        }
        "list" => (),
        _ => bail!("操作を確認してください"),
    }
    let mut items = Vec::new();
    if dir.is_dir() {
        for entry in fs::read_dir(dir)? {
            let file = entry?.path();
            if file.extension().and_then(|x| x.to_str()) != Some("wasm") {
                continue;
            }
            let Some(id) = file
                .file_stem()
                .and_then(|x| x.to_str())
                .filter(|x| valid(x))
            else {
                continue;
            };
            items.push(json!({"id":id,"hash":digest(&read(&file)?)}));
        }
    }
    items.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    Ok(json!({"items":items}))
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn run(s: &Store, command: &str, input: &str) -> Result<String> {
    let args = shlex::split(command).context("引用符を閉じてください")?;
    let name = args
        .first()
        .filter(|name| valid(name))
        .context("run のあとにコマンド名を入力してください")?;
    ensure!(input.len() <= 2_000_000, "入力は 2 MB までです");
    let bytes = read(&directory(s)?.join(format!("{name}.wasm")))
        .context("外部コマンドを追加してください")?;
    let engine = engine();
    let module = Module::new(&engine, &bytes)?;
    execute(&module, &args, input)
}
