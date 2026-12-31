//! Only host-owned disposable directories and synthetic credentials.
use super::*;
use std::fs;

fn context<'a>(root: &'a Path, program: &'a Path, dispatch: &'a str) -> HomeContext<'a> {
    HomeContext {
        profile: root,
        dispatch,
        generation: "g",
        provider: "acp",
        program,
        worktree: root,
        read_only: true,
        network: false,
        resume: false,
    }
}

fn refused(ctx: &HomeContext<'_>) {
    assert!(prepare(ctx).is_err());
    assert!(current_billing_identity(ctx.profile, ctx.dispatch, ctx.provider, "g", 1).is_err());
    assert!(remove_terminal_home(ctx.profile, ctx.dispatch).is_err());
}

#[test]
fn r1611_same_name_or_another_dispatch_does_not_own_the_original_home() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let program = root.join("program");
    fs::write(&program, b"fixture").unwrap();
    let mut ctx = context(root, &program, "a");
    let home = prepare(&ctx).unwrap();
    let other = prepare(&context(root, &program, "b")).unwrap();
    ctx.resume = true;
    fs::write(other.join("keep"), b"belongs to b").unwrap();
    let original = root.join("original");
    fs::rename(&home, &original).unwrap();
    fs::rename(&other, &home).unwrap();
    refused(&ctx);
    let bindings = root.join("provider-bindings");
    let first = bindings.join("a.json");
    let second = bindings.join("b.json");
    fs::rename(&first, root.join("keep-binding")).unwrap();
    fs::rename(&second, &first).unwrap();
    refused(&ctx);
    assert_eq!(fs::read(home.join("keep")).unwrap(), b"belongs to b");
    fs::rename(&first, &second).unwrap();
    fs::rename(root.join("keep-binding"), &first).unwrap();
    fs::rename(&home, &other).unwrap();
    fs::rename(&original, &home).unwrap();
    assert_eq!(prepare(&ctx).unwrap(), home);
    assert!(remove_terminal_home(root, "a").unwrap().is_empty());
    assert!(remove_terminal_home(root, "a").unwrap().is_empty());
    assert!(other.join("keep").exists() && second.exists());
}

#[test]
fn r1611_a_replaced_parent_cannot_reuse_its_original_child() {
    for (parent, child) in [("provider-bindings", "a.json"), ("provider-homes", "a")] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let program = root.join("program");
        fs::write(&program, b"fixture").unwrap();
        let mut ctx = context(root, &program, "a");
        let home = prepare(&ctx).unwrap();
        ctx.resume = true;
        let dir = root.join(parent);
        let saved = root.join("original");
        fs::rename(&dir, &saved).unwrap();
        ensure_private_directory(&dir).unwrap();
        fs::rename(saved.join(child), dir.join(child)).unwrap();
        refused(&ctx);
        assert!(home.exists() && dir.join(child).exists());
    }
}

#[test]
fn r1612_unbound_or_incomplete_homes_cannot_be_adopted_or_recursively_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let program = root.join("program");
    fs::write(&program, b"fixture").unwrap();
    let mut ctx = context(root, &program, "a");
    let home = prepare(&ctx).unwrap();
    let path = root.join("provider-bindings/a.json");
    let saved = fs::read(&path).unwrap();
    let mut legacy: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    legacy.as_object_mut().unwrap().remove("location").unwrap();
    ctx.resume = true;
    fs::remove_file(&path).unwrap();
    refused(&ctx);
    write_private_file(&path, &serde_json::to_vec(&legacy).unwrap()).unwrap();
    refused(&ctx);
    assert!(home.is_dir() && path.is_file());
    write_private_file(&path, &saved).unwrap();
    let guard = BoundHome::load(root, "a").unwrap();
    write_private_file(&path, &saved).unwrap();
    assert!(guard.check().is_err());
    let held = Directories::open(root, "a").unwrap();
    assert!(held.publish(b"new").is_err());
    assert_eq!(fs::read(&path).unwrap(), saved);
    assert_eq!(prepare(&ctx).unwrap(), home);
}

#[test]
fn r1613_preflight_both_codex_archives_before_moving_either_transcript() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let program = root.join("program");
    fs::write(&program, b"fixture").unwrap();
    let mut ctx = context(root, &program, "c");
    ctx.provider = "codex";
    let seed = root.join("provider-login");
    ensure_private_directory(&seed).unwrap();
    ensure_private_directory(&seed.join("codex")).unwrap();
    let original = seed.join("codex/credential.json");
    write_private_file(&original, b"synthetic").unwrap();
    let home = prepare(&ctx).unwrap();
    let parent = home.join(".codex");
    for dir in ["sessions", "archived_sessions"] {
        fs::create_dir(parent.join(dir)).unwrap();
        fs::write(parent.join(dir).join("log"), dir.as_bytes()).unwrap();
    }
    let root_archive = root.join("provider-history");
    ensure_private_directory(&root_archive).unwrap();
    let archive = root_archive.join("c");
    ensure_private_directory(&archive).unwrap();
    let collision = archive.join("archived_sessions");
    fs::create_dir(&collision).unwrap();
    assert!(remove_terminal_home(root, "c").is_err());
    assert!(collision.is_dir());
    assert!(!archive.join("sessions").exists());
    assert!(parent.join("sessions/log").exists() && parent.join("archived_sessions/log").exists());
    assert!(!parent.join("auth.json").exists());
    assert_eq!(fs::read(&original).unwrap(), b"synthetic");
    fs::remove_dir(&collision).unwrap();
    let moved = remove_terminal_home(root, "c").unwrap();
    assert_eq!(
        moved,
        [archive.join("sessions"), archive.join("archived_sessions")]
    );
    for path in moved {
        assert!(path.join("log").exists());
    }
    assert!(!home.exists() && !root.join("provider-bindings/c.json").exists());
}
