//! A small WASI Preview 1 stdio subset for a single offline ACP session.
//! No pre-opened directories, inherited environment, network, system time,
//! native handles, subprocesses or extension imports. Every instance starts
//! with fresh linear memory and a finite instruction and transfer budget.
use std::{
    io::{Read, Write},
    ops::Range,
};
use wasmi::{
    Caller, Config, EnforcedLimits, Engine, Error, Extern, Linker, Module, Store, StoreLimits,
    StoreLimitsBuilder,
};

#[path = "wasi_workspace.rs"]
mod workspace;

const NAMESPACE: &str = "wasi_snapshot_preview1";
const ARGS: &[u8] = b"taomni-acp\0--acp\0";
const MAX_TRANSFER: usize = 65536;
const MAX_VECTORS: usize = 64;
const PROGRAM_BYTES: usize = 16 * 1024 * 1024;
const FUEL: u64 = 250_000_000;
const BAD_FD: i32 = 8;
type Result<T> = std::result::Result<T, Error>;

struct Context {
    limits: StoreLimits,
    input: Box<dyn Read>,
    workspace: Option<workspace::Input>,
    output: Box<dyn Write>,
    errors: Box<dyn Write>,
    remaining: [usize; 3],
    calls: usize,
}

fn refused() -> Error {
    Error::new("offline ACP contract violation")
}

fn bounded(ptr: i32, length: usize, total: usize) -> Result<Range<usize>> {
    let start = usize::try_from(ptr).map_err(|_| refused())?;
    let end = start
        .checked_add(length)
        .filter(|end| *end <= total)
        .ok_or_else(refused)?;
    Ok(start..end)
}

fn put(buf: &mut [u8], at: i32, bytes: &[u8]) -> Result<()> {
    let slice = bounded(at, bytes.len(), buf.len())?;
    buf[slice].copy_from_slice(bytes);
    Ok(())
}

fn count(buf: &mut [u8], at: i32, n: usize) -> Result<()> {
    let n = u32::try_from(n).map_err(|_| refused())?;
    put(buf, at, &n.to_le_bytes())
}

fn memory<'a>(caller: &'a mut Caller<'_, Context>) -> Result<(&'a mut [u8], &'a mut Context)> {
    let memory = caller
        .get_export("memory")
        .and_then(Extern::into_memory)
        .ok_or_else(refused)?;
    let (bytes, state) = memory.data_and_store_mut(caller);
    state.calls = state.calls.checked_sub(1).ok_or_else(refused)?;
    Ok((bytes, state))
}

// A short read/write completes after the first non-empty buffer. Reading
// all iovecs would risk waiting for a later prompt before answering this one.
fn buffer(bytes: &[u8], addr: i32, n: i32) -> Result<Range<usize>> {
    let n = usize::try_from(n)
        .ok()
        .filter(|&n| n <= MAX_VECTORS)
        .ok_or_else(refused)?;
    let table = bounded(addr, n * 8, bytes.len())?;
    let mut first = None;
    for entry in bytes[table].chunks_exact(8) {
        let ptr = i32::from_le_bytes(entry[..4].try_into().map_err(|_| refused())?);
        let len = u32::from_le_bytes(entry[4..].try_into().map_err(|_| refused())?) as usize;
        let span = bounded(ptr, len, bytes.len())?;
        if !span.is_empty() && first.is_none() {
            first = Some(span.start..span.start + len.min(MAX_TRANSFER));
        }
    }
    Ok(first.unwrap_or(0..0))
}

fn transfer(
    mut caller: Caller<'_, Context>,
    fd: i32,
    table: i32,
    n: i32,
    out: i32,
    reading: bool,
) -> Result<i32> {
    if fd == 3 && reading {
        let (bytes, state) = memory(&mut caller)?;
        let Some(input) = state.workspace.as_mut().filter(|v| v.available()) else {
            return Ok(BAD_FD);
        };
        let span = buffer(bytes, table, n)?;
        bounded(out, 4, bytes.len())?;
        let done = input.read_snapshot(&mut bytes[span])?;
        count(bytes, out, done)?;
        return Ok(0);
    }
    if !matches!((fd, reading), (0, true) | (1 | 2, false)) {
        return Ok(BAD_FD);
    }
    let (bytes, state) = memory(&mut caller)?;
    let span = buffer(bytes, table, n)?;
    bounded(out, 4, bytes.len())?;
    if span.is_empty() {
        count(bytes, out, 0)?;
        return Ok(0);
    }
    let remaining = &mut state.remaining[fd as usize];
    if *remaining == 0 {
        return Err(refused());
    }
    let span = span.start..span.end.min(span.start + *remaining);
    let done = match fd {
        0 => match state.workspace.as_mut() {
            Some(input) => input.read_command(&mut bytes[span])?,
            None => state.input.read(&mut bytes[span]).map_err(|_| refused())?,
        },
        1 | 2 => {
            let stream = if fd == 1 {
                &mut state.output
            } else {
                &mut state.errors
            };
            let len = span.len();
            stream
                .write_all(&bytes[span])
                .and_then(|_| stream.flush())
                .map_err(|_| refused())?;
            len
        }
        _ => return Err(refused()),
    };
    *remaining -= done;
    count(bytes, out, done)?;
    Ok(0)
}

fn imports(engine: &Engine) -> Result<Linker<Context>> {
    let mut linker = Linker::new(engine);
    linker.func_wrap(
        NAMESPACE,
        "fd_read",
        |c: Caller<'_, Context>, fd: i32, addr: i32, n: i32, out: i32| {
            transfer(c, fd, addr, n, out, true)
        },
    )?;
    linker.func_wrap(
        NAMESPACE,
        "fd_write",
        |c: Caller<'_, Context>, fd: i32, addr: i32, n: i32, out: i32| {
            transfer(c, fd, addr, n, out, false)
        },
    )?;
    linker.func_wrap(
        NAMESPACE,
        "fd_fdstat_get",
        |mut c: Caller<'_, Context>, fd: i32, addr: i32| -> Result<i32> {
            if !(0..=2).contains(&fd)
                && !(fd == 3
                    && c.data()
                        .workspace
                        .as_ref()
                        .is_some_and(workspace::Input::available))
            {
                return Ok(BAD_FD);
            }
            let (buf, _) = memory(&mut c)?;
            let mut stat = [0u8; 24];
            stat[0] = if fd == 3 { 4 } else { 2 }; // Regular file or character device
            stat[8] = if matches!(fd, 0 | 3) { 2 } else { 64 }; // FD_READ or FD_WRITE only
            put(buf, addr, &stat)?;
            Ok(0)
        },
    )?;
    linker.func_wrap(NAMESPACE, "fd_prestat_get", |_: i32, _: i32| BAD_FD)?;
    linker.func_wrap(
        NAMESPACE,
        "fd_prestat_dir_name",
        |_: i32, _: i32, _: i32| BAD_FD,
    )?;
    linker.func_wrap(NAMESPACE, "fd_seek", |_: i32, _: i64, _: i32, _: i32| 70i32)?;
    linker.func_wrap(NAMESPACE, "fd_close", |_: i32| 76i32)?;
    linker.func_wrap(
        NAMESPACE,
        "environ_sizes_get",
        |mut c: Caller<'_, Context>, ptr: i32, size: i32| -> Result<i32> {
            let (buf, _) = memory(&mut c)?;
            count(buf, ptr, 0)?;
            count(buf, size, 0)?;
            Ok(0)
        },
    )?;
    linker.func_wrap(NAMESPACE, "environ_get", |_: i32, _: i32| 0i32)?;
    linker.func_wrap(
        NAMESPACE,
        "args_sizes_get",
        |mut c: Caller<'_, Context>, ptr: i32, size: i32| -> Result<i32> {
            let (buf, _) = memory(&mut c)?;
            count(buf, ptr, 2)?;
            count(buf, size, ARGS.len())?;
            Ok(0)
        },
    )?;
    linker.func_wrap(
        NAMESPACE,
        "args_get",
        |mut c: Caller<'_, Context>, ptr: i32, data: i32| -> Result<i32> {
            let (buf, _) = memory(&mut c)?;
            put(buf, data, ARGS)?;
            count(buf, ptr, data as usize)?;
            count(
                buf,
                ptr.checked_add(4).ok_or_else(refused)?,
                data as usize + b"taomni-acp\0".len(),
            )?;
            Ok(0)
        },
    )?;
    linker.func_wrap(NAMESPACE, "proc_exit", |code: i32| -> Result<()> {
        Err(Error::i32_exit(code))
    })?;
    Ok(linker)
}

fn run(program: &[u8], state: Context, fuel: u64) -> Result<()> {
    if program.is_empty() || program.len() > PROGRAM_BYTES {
        return Err(refused());
    }
    let mut config = Config::default();
    config
        .consume_fuel(true)
        .enforced_limits(EnforcedLimits::strict())
        .set_max_recursion_depth(256);
    let engine = Engine::new(&config);
    let module = Module::new(&engine, program)?;
    let mut store = Store::new(&engine, state);
    store.limiter(|ctx| &mut ctx.limits);
    store.set_fuel(fuel)?;
    let instance = imports(&engine)?.instantiate_and_start(&mut store, &module)?;
    let start = instance.get_typed_func::<(), ()>(&store, "_start")?;
    match start.call(&mut store, ()) {
        Err(e) if e.i32_exit_status() == Some(0) => Ok(()),
        other => other,
    }
}

impl Context {
    fn offline_workspace(
        input: impl Read + 'static,
        output: impl Write + 'static,
        errors: impl Write + 'static,
    ) -> Self {
        let mut state = Self::new(std::io::empty(), output, errors);
        state.workspace = Some(workspace::Input::new(input));
        state
    }

    fn new(
        input: impl Read + 'static,
        output: impl Write + 'static,
        errors: impl Write + 'static,
    ) -> Self {
        Self {
            input: Box::new(input),
            workspace: None,
            output: Box::new(output),
            errors: Box::new(errors),
            calls: 100_000,
            remaining: [16 * 1024 * 1024, 32 * 1024 * 1024, 1024 * 1024],
            limits: StoreLimitsBuilder::new()
                .memory_size(64 * 1024 * 1024)
                .table_elements(8192)
                .instances(1)
                .memories(1)
                .tables(1)
                .trap_on_grow_failure(true)
                .build(),
        }
    }
}

pub(super) fn serve(program: &[u8]) -> Result<()> {
    run(
        program,
        Context::new(std::io::stdin(), std::io::stdout(), std::io::stderr()),
        FUEL,
    )
}

#[cfg(target_os = "macos")]
pub(super) fn serve_workspace(program: &[u8]) -> Result<()> {
    run(
        program,
        Context::offline_workspace(std::io::stdin(), std::io::stdout(), std::io::stderr()),
        FUEL,
    )
}

#[cfg(test)]
#[path = "wasi_workspace_tests.rs"]
mod workspace_tests;

#[cfg(test)]
#[path = "wasi_text_tests.rs"]
mod tests;
