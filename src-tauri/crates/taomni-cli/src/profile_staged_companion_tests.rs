//! Pure invocation contracts. No filesystem or ACL calls.
use super::{
    tests::{ID, args, request},
    *,
};

fn companion_command(db: Database, apply: bool) -> String {
    let mode = if apply { PROTECT_COMPANION } else { COMPANION };
    let old = if apply { SELECT } else { PREVIEW };
    request(apply)
        .replace(old, &format!("{mode} {}", db.name()))
        .replace("--staged-files 2", "--staged-files 3")
}

#[test]
fn r786_companion_cli_accepts_only_one_exact_database_with_pair_and_fixed_independent_confirmations()
 {
    for role in [Database::Sessions, Database::Notes] {
        for apply in [false, true] {
            let raw = companion_command(role, apply);
            let words = args(&raw);
            let parsed = option(&words).unwrap();
            assert_eq!(parsed.database, role);
            assert_eq!(parsed.selected.is_some(), apply);
            assert_eq!(parsed.commit, [0xaa; 32]);
            assert_eq!(parsed.stage, [0xbb; 32]);
            for i in 0..words.len() {
                let mut missing = words.clone();
                missing.remove(i);
                assert!(option(&missing).is_none(), "missing {i}");
                let mut extra = words.clone();
                extra.insert(i, words[i].clone());
                assert!(option(&extra).is_none(), "extra {i}");
            }
            for file in [
                "orchestration.db",
                "vault.db",
                "TAOMNI.db",
                "notes.db-wal",
                ".pending_restore/databases/notes.db",
                "../taomni.db",
                "notes.db.",
                r"C:\profile\taomni.db",
                "taomni.db:stream",
                "notes.db taomni.db",
                "--all",
            ] {
                assert!(
                    option(&args(&raw.replace(role.name(), file))).is_none(),
                    "{file}"
                );
            }
            for invalid in [
                "0".repeat(64),
                "c".repeat(63),
                "A".repeat(64),
                "b".repeat(64),
            ] {
                assert!(option(&args(&raw.replace(&"a".repeat(64), &invalid))).is_none());
            }
            for mode in [PREVIEW, SELECT] {
                let wrong = raw.replacen(words[0].as_str(), mode, 1);
                assert!(option(&args(&wrong)).is_none());
            }
        }
    }
}

#[test]
fn r786_companion_cli_enforces_complete_groups_and_never_accepts_sidecars_or_agent_confirmation() {
    for role in [Database::Sessions, Database::Notes] {
        let raw = companion_command(role, true);
        let original = args(&raw);
        let parsed = option(&original).unwrap();
        assert_eq!(parsed.selected.unwrap().counts, [3, 5, 0]);
        for invalid in ["--staged-files 1", "--staged-files 03", "--staged-files 4"] {
            assert!(option(&args(&raw.replace("--staged-files 3", invalid))).is_none());
        }
        let only_two = args(&raw.replace("--staged-files 3", "--staged-files 2"));
        assert_eq!(option(&only_two).is_some(), role == Database::Sessions);
        for (before, after) in [
            ("--bytes 321", "--bytes 67108863"),
            ("--bytes 321", "--bytes 0"),
            ("--numbered-files 5", "--numbered-files 2"),
            ("--numbered-files 5", "--numbered-files 13"),
            ("--previous-files 0", "--previous-files 5"),
            (
                "--verified-read-only-history",
                "--verified-independent-record",
            ),
            ("--verified-original-journal", "--force"),
        ] {
            assert!(option(&args(&raw.replace(before, after))).is_none());
        }
        for repeat in ["0", "a", "b"] {
            assert!(option(&args(&raw.replace(&"c".repeat(64), &repeat.repeat(64)))).is_none());
        }
    }
}

#[test]
fn r786_companion_cli_binds_database_even_at_equal_lengths_counts_and_witness_bytes() {
    let legacy = args(&request(false));
    let old = option(&legacy).unwrap();
    assert_eq!(old.database, Database::Agent);
    assert_eq!(
        approval(&old, ID, 321, [2, 5, 0], b"proof"),
        "ec0c0e397c934d8fd676f270a7ab304139b15313c1467d6055a99eeaa06dc870"
    );
    let sessions = args(&companion_command(Database::Sessions, false));
    let notes = args(&companion_command(Database::Notes, false));
    let sessions = option(&sessions).unwrap();
    let mut notes = option(&notes).unwrap();
    let token = |a: &Action<'_>| approval(a, ID, 321, [3, 5, 0], b"proof");
    let baseline = token(&notes);
    assert_ne!(baseline, token(&sessions));
    assert_ne!(baseline, token(&old));
    assert_ne!(token(&sessions), token(&old));
    let expected = args(&companion_command(Database::Notes, true));
    assert_eq!(baseline, token(&option(&expected).unwrap()));
    assert_ne!(baseline, approval(&notes, ID, 321, [3, 5, 0], b"new ACL"));
    assert_ne!(baseline, approval(&notes, ID, 322, [3, 5, 0], b"proof"));
    assert_ne!(baseline, approval(&notes, ID, 321, [3, 6, 0], b"proof"));
    notes.profile = r"C:\other";
    assert_ne!(baseline, token(&notes));
    notes.profile = r"C:\profile";
    notes.stage = [0x33; 32];
    assert_ne!(baseline, token(&notes));
    notes.stage = [0xbb; 32];
    notes.commit = [0x33; 32];
    assert_ne!(baseline, token(&notes));
}
