use anyhow::Result;
use wasmi::{Config, Engine, Linker, StoreLimits, StoreLimitsBuilder};
use wasmi_wasi::WasiCtx;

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
