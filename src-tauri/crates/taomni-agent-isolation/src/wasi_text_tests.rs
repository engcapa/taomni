//! Pure in-memory contract tests. No provider or helper process is launched.
use super::*;
use std::{
    cell::RefCell,
    io::{self, Cursor},
    rc::Rc,
};

#[derive(Clone, Default)]
struct Capture(Rc<RefCell<Vec<u8>>>);
impl Write for Capture {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn module(imports: &str, body: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module {imports}
      (memory (export "memory") 1)
      (func (export "_start") {body}))"#
    ))
    .unwrap()
}
fn empty() -> Context {
    Context::new(io::empty(), io::sink(), io::sink())
}

const STREAMS: &str = r#"
(import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32) (result i32)))
(import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
"#;
const BODY: &str = r#"
(i32.store (i32.const 0) (i32.const 32))
(i32.store (i32.const 4) (i32.const 256))
(if (call $read (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 8)) (then unreachable))
(i32.store (i32.const 4) (i32.load (i32.const 8)))
(if (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 12)) (then unreachable))
(if (i32.ne (i32.load (i32.const 12)) (i32.load (i32.const 8))) (then unreachable))
"#;

#[test]
fn r186_wasi_supplies_only_the_three_streams_and_measures_actual_transfer() {
    let bytes = b"example\nsecond\n";
    let out = Capture::default();
    let err = Capture::default();
    let state = Context::new(Cursor::new(bytes), out.clone(), err.clone());
    run(&module(STREAMS, BODY), state, FUEL).unwrap();
    assert_eq!(*out.0.borrow(), bytes);
    assert!(err.0.borrow().is_empty());
    let mut short = Context::new(Cursor::new(bytes), io::sink(), io::sink());
    short.remaining[1] = 0;
    assert!(run(&module(STREAMS, BODY), short, FUEL).is_err());
    let mut limited = empty();
    limited.calls = 1;
    assert!(run(&module(STREAMS, BODY), limited, FUEL).is_err());
    for alternate in [
        BODY.replace("$read (i32.const 0)", "$read (i32.const 1)"),
        BODY.replace("$write (i32.const 1)", "$write (i32.const 0)"),
        BODY.replace("$write (i32.const 1)", "$write (i32.const 3)"),
        BODY.replace("(i32.const 256)", "(i32.const 65536)"),
    ] {
        assert!(run(&module(STREAMS, &alternate), empty(), FUEL).is_err());
    }
}

#[test]
fn r186_wasi_has_a_fixed_program_name_and_no_inherited_environment() {
    let raw = module(
        r#"
        (import "wasi_snapshot_preview1" "args_sizes_get" (func $size (param i32 i32) (result i32)))
        (import "wasi_snapshot_preview1" "args_get" (func $args (param i32 i32) (result i32)))
        (import "wasi_snapshot_preview1" "environ_sizes_get" (func $env (param i32 i32) (result i32)))
        (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
        "#,
        r#"
        (i32.store (i32.const 0) (i32.const 123))
        (i32.store (i32.const 4) (i32.const 123))
        (drop (call $env (i32.const 0) (i32.const 4)))
        (if (i32.or (i32.load (i32.const 0)) (i32.load (i32.const 4))) (then unreachable))
        (drop (call $size (i32.const 0) (i32.const 4)))
        (if (i32.ne (i32.load (i32.const 0)) (i32.const 2)) (then unreachable))
        (drop (call $args (i32.const 8) (i32.const 32)))
        (i32.store (i32.const 0) (i32.load (i32.const 8)))
        (drop (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 16)))
        "#,
    );
    let out = Capture::default();
    run(
        &raw,
        Context::new(io::empty(), out.clone(), io::sink()),
        FUEL,
    )
    .unwrap();
    assert_eq!(*out.0.borrow(), b"taomni-acp\0--acp\0");
}

#[test]
fn r186_wasi_rejects_unavailable_imports_oversize_memory_exhaustion_and_nonzero_exits() {
    for name in [
        "sock_open",
        "sock_connect",
        "path_open",
        "path_link",
        "proc_raise",
        "clock_time_get",
        "random_get",
    ] {
        let module = module(
            &format!(r#"(import "wasi_snapshot_preview1" "{name}" (func))"#),
            "",
        );
        assert!(run(&module, empty(), FUEL).is_err(), "{name}");
    }
    for body in [
        "(loop $again (br $again))",
        "(drop (memory.grow (i32.const 1024)))",
        "unreachable",
    ] {
        assert!(run(&module("", body), empty(), 1024).is_err());
    }
    let exit = r#"(import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))"#;
    run(&module(exit, "(call $exit (i32.const 0))"), empty(), FUEL).unwrap();
    assert!(run(&module(exit, "(call $exit (i32.const 9))"), empty(), FUEL).is_err());
    assert!(run(&[], empty(), FUEL).is_err());
    assert!(run(b"unrecognized", empty(), FUEL).is_err());
}

#[test]
fn r186_wasi_checks_the_complete_vector_before_an_io_side_effect() {
    let mut buf = vec![0; 70000];
    count(&mut buf, 8, 32).unwrap();
    count(&mut buf, 12, 67000).unwrap();
    assert_eq!(buffer(&buf, 0, 2).unwrap(), 32..32 + 65536);
    count(&mut buf, 16, 70001).unwrap();
    assert!(buffer(&buf, 0, 3).is_err());
    assert!(buffer(&buf, 0, 65).is_err());
    assert!(buffer(&buf, -1, 2).is_err());
    assert!(buffer(&buf, 0, -1).is_err());
    assert!(buffer(&buf, 69993, 1).is_err());
    assert!(bounded(1, usize::MAX, 2).is_err());
}
