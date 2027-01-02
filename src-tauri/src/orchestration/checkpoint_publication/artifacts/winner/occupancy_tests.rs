use super::*;

const ROOT: &str = "/project one";
const BASE: &str = "refs/heads/main";

fn record(path: &str, branch: &str, width: usize) -> String {
    format!(
        "worktree {path}\0HEAD {}\0branch refs/heads/{branch}\0\0",
        "a".repeat(width)
    )
}

fn status(text: &str) -> Result<&'static str> {
    classify(ROOT, BASE, 40, || Ok(text.as_bytes().to_vec()))
}

#[test]
fn r2891_only_an_exact_local_checkout_reports_occupancy_in_either_object_format() {
    for width in [40, 64] {
        let main = record(ROOT, "main", width);
        let other = record(ROOT, "main-2", width);
        let linked = record("/linked", "main", width);
        let attempt = record("/候选 目录", "taomni/attempt/a1", width);
        let read = |text: String| classify(ROOT, BASE, width, || Ok(text.into_bytes()));
        assert_eq!(read(main + &attempt).unwrap(), "inUse");
        assert_eq!(read(other.clone() + &attempt).unwrap(), "free");
        assert_eq!(read(other + &attempt + &linked).unwrap(), "inUse");
        assert!(read(record(ROOT, "main", 104 - width)).is_err());
    }
}

#[test]
fn r2891_invalid_targets_and_widths_never_start_a_read() {
    for (name, width) in [
        ("main", 40),
        ("refs/tags/main", 40),
        ("refs/heads/taomni/a", 40),
        ("refs/heads/main~1", 40),
        (BASE, 0),
        (BASE, 41),
    ] {
        assert!(classify(ROOT, name, width, || panic!("unexpected read")).is_err());
    }
    assert!(classify(ROOT, BASE, 40, || Err(changed())).is_err());
}

#[test]
fn r2892_only_a_well_formed_lock_on_the_target_can_confirm_occupancy() {
    let other = record(ROOT, "release", 40);
    let target = record("/other", "main", 40);
    let locked = |row: &str, field: &str| row.replace("\0\0", &format!("\0{field}\0\0"));
    for field in [
        "locked",
        "locked private reason",
        &format!("locked {}", "z".repeat(MAX_REASON)),
    ] {
        assert_eq!(
            status(&(other.clone() + &locked(&target, field))).unwrap(),
            "inUse"
        );
        assert!(status(&(locked(&other, field) + &target)).is_err());
    }
    for field in [
        "locked ",
        "locked \nbranch refs/heads/alt",
        "locked\0locked",
        "locked\0prunable",
        "prunable",
        "prunable missing checkout",
        "bare",
        "detached",
        "rebase",
        "bisect",
        "unknown",
        &format!("locked {}", "z".repeat(MAX_REASON + 1)),
    ] {
        assert!(status(&(other.clone() + &locked(&target, field))).is_err());
    }
}

#[test]
fn r2892_a_detached_or_incomplete_registration_cannot_be_skipped_after_a_hit() {
    let first = record(ROOT, "main", 40);
    let peer = record("/peer", "peer", 40);
    for marker in [
        "detached",
        "detached\0locked",
        "rebase",
        "bisect",
        "bare",
        "",
    ] {
        let ambiguous = peer.replace("branch refs/heads/peer", marker);
        assert!(status(&(first.clone() + &ambiguous)).is_err());
        assert!(status(&(record(ROOT, "other", 40) + &ambiguous)).is_err());
    }
    assert!(status(&(first.clone() + "worktree /bare\0bare\0\0")).is_err());
    assert!(status(&(first + peer.trim_end_matches('\0'))).is_err());
}

#[test]
fn r2893_reject_ambiguous_paths_case_aliases_and_duplicate_branches() {
    let first = record(ROOT, "other", 40);
    for path in [
        ROOT,
        "/PROJECT ONE",
        "",
        "relative",
        "/tmp/../peer",
        "/tmp/./peer",
        "/tmp//peer",
        "/peer/",
        "/peer\nbranch refs/heads/main",
        r"C:\peer",
        &format!("/{}", "x".repeat(MAX_PATH)),
    ] {
        assert!(status(&(first.clone() + &record(path, "main", 40))).is_err());
    }
    let composed = record("/café", "one", 40);
    assert!(status(&(first.clone() + &composed + &record("/cafe\u{301}", "two", 40))).is_err());
    assert!(status(&(record("/peer", "main", 40) + &first)).is_err());
    for branch in [
        "other",
        "Other",
        "Main",
        "main.lock",
        "main/../other",
        "",
        "refs/heads/main",
        "a b",
    ] {
        assert!(status(&(first.clone() + &record("/peer", branch, 40))).is_err());
    }
    assert!(status(&(record(ROOT, "main", 40) + &record("/peer", "main", 40))).is_err());
}

#[test]
fn r2893_drive_roots_match_git_slashes_without_accepting_relative_or_aliased_paths() {
    let first = record("C:/Team One/Repo", "other", 40);
    let read = |text: String| classify(r"\\?\C:\Team One\Repo", BASE, 40, || Ok(text.into_bytes()));
    assert_eq!(read(first.clone()).unwrap(), "free");
    assert_eq!(
        read(first.clone() + &record(r"D:\Work Trees\Try", "main", 40)).unwrap(),
        "inUse"
    );
    for path in [
        r"c:\team one\repo",
        r"\\?\c:\Team One\Repo",
        "C:relative",
        "C:/bad./peer",
        "C:/bad /peer",
        "C:/repo:part",
        r"\\server\share\peer",
        "/peer",
    ] {
        assert!(read(first.clone() + &record(path, "main", 40)).is_err());
    }
}

#[test]
fn r2894_strict_head_and_nul_framing_reject_truncation_and_extra_fields() {
    let good = record(ROOT, "main", 40);
    let id = "a".repeat(40);
    for text in [
        String::new(),
        "\0\0".into(),
        good.replace('\0', "\n"),
        good[..good.len() - 1].into(),
        good.clone() + "\0",
        good.clone() + "tail",
        good.replace(&id, &"0".repeat(40)),
        good.replace(&id, &"A".repeat(40)),
        good.replace(&id, &"g".repeat(40)),
        good.replace(&id, &"a".repeat(39)),
        good.replace("HEAD ", "head "),
        good.replace("HEAD ", "HEAD \0HEAD "),
        good.replace("refs/heads", "refs/tags"),
        good.replace("branch ", "branch refs/heads/b\0branch "),
    ] {
        assert!(status(&text).is_err());
    }
    let mut bytes = good.into_bytes();
    bytes[10] = 0xff;
    assert!(classify(ROOT, BASE, 40, || Ok(bytes)).is_err());
}

#[test]
fn r2894_checkout_count_and_total_bytes_are_bounded_independently() {
    let mut many = record(ROOT, "main", 40);
    for i in 1..MAX_WORKTREES {
        many.push_str(&record(&format!("/tree-{i}"), &format!("t-{i}"), 40));
    }
    assert_eq!(status(&many).unwrap(), "inUse");
    many.push_str(&record("/more", "more", 40));
    assert!(status(&many).is_err());

    let mut large = record(ROOT, "other", 40);
    let path = "x".repeat(MAX_PATH - 5);
    for i in 0..MAX_WORKTREES {
        let mut next = record(&format!("/{i:04}{path}"), &format!("t-{i}"), 40);
        if large.len() + next.len() >= MAX_BYTES {
            let remove = large.len() + next.len() - MAX_BYTES;
            next.drain(14..14 + remove);
            large.push_str(&next);
            break;
        }
        large.push_str(&next);
    }
    assert_eq!(large.len(), MAX_BYTES);
    assert_eq!(status(&large).unwrap(), "free");
    assert!(status(&large.replacen("other", "others", 1)).is_err());
}
