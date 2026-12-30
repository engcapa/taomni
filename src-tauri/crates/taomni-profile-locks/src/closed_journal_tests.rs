//! No filesystem access. The Windows entry point verifies the exact
//! independently supplied digest before invoking this role parser.
use super::*;

fn closed(f: &Fixture) -> Option<Plan> {
    parse_closed(
        Path::new(ROOT),
        f.state.to_string().as_bytes(),
        f.journal.to_string().as_bytes(),
    )
}

fn families(count: usize) -> Fixture {
    let mut f = Fixture::new();
    let dir = Path::new(ROOT)
        .join("backups")
        .join(format!("restore-{ID}"));
    let rows = f.journal["entries"].as_array_mut().unwrap();
    if count < 3 {
        rows.drain(..4);
    }
    rows.truncate(4 * count);
    for (ordinal, row) in rows.iter_mut().enumerate() {
        row["saved"] = json!(dir.join(ordinal.to_string()));
    }
    f
}

#[test]
fn r711_closed_parser_requires_the_original_sorted_agent_and_compatibility_roles() {
    for n in 1..=3 {
        let f = families(n);
        let p = closed(&f).unwrap();
        let main = if n == 3 { 4 } else { 0 };
        assert_eq!(p.numbered[&main].name, MEMBERS[0]);
        assert_eq!(p.numbered[&(main + 3)].name, MEMBERS[1]);
        assert!(p.stage.is_empty() && p.replacement_order.is_empty());
        assert_eq!(p.previous[0], Some("3".repeat(64)));
        assert!(
            parse(
                Path::new(ROOT),
                f.state.to_string().as_bytes(),
                b"",
                f.journal.to_string().as_bytes()
            )
            .is_none()
        );
        assert!(
            parse_uncommitted(
                Path::new(ROOT),
                f.state.to_string().as_bytes(),
                b"",
                f.journal.to_string().as_bytes()
            )
            .is_none()
        );
        for missing in 0..n * 4 {
            let mut broken = families(n);
            broken.journal["entries"]
                .as_array_mut()
                .unwrap()
                .remove(missing);
            assert!(closed(&broken).is_none());
        }
    }
}

#[test]
fn r711_closed_parser_rejects_a_guess_based_only_on_count_names_or_the_commit_bit() {
    for issue in 0usize..19 {
        let mut f = families(3);
        match issue {
            0 => f.journal["committed"] = json!(false),
            1 => f.journal["profile_generation"] = json!(ID),
            2 => f.state["formatVersion"] = json!(2),
            3 => f.journal["plugin_owners"] = json!(["other"]),
            4 => f.journal["agent_copies"]["directory"] = json!(format!("restore-{ID}/..")),
            5 => f.journal["agent_copies"]["previous"][3] = json!("A".repeat(64)),
            6 => f.journal["entries"][7]["saved_sha256"] = json!(null),
            7 => f.journal["entries"][8]["saved_sha256"] = json!(""),
            8 => {
                f.journal["entries"].as_array_mut().unwrap().swap(4, 8);
            }
            9 => f.journal["entries"][6]["saved"] = f.journal["entries"][5]["saved"].clone(),
            10 => f.journal["entries"][4]["path"] = json!(format!("{ROOT}/other.db")),
            11 => f.journal["entries"][8]["path"] = json!(format!("{ROOT}/vault.db")),
            12 => f.journal["entries"][7]["path"] = f.journal["entries"][4]["path"].clone(),
            13 => {
                f.journal["future"] = json!(true);
            }
            14 => f.journal["entries"][5]["existed"] = json!(true),
            15..=17 => {
                let row = &mut f.journal["entries"][(issue - 15) * 4];
                row["existed"] = json!(false);
                row.as_object_mut().unwrap().remove("saved_sha256");
            }
            _ => {
                f.journal["entries"].as_array_mut().unwrap().drain(8..);
            }
        }
        assert!(closed(&f).is_none(), "{issue}");
    }
    let f = families(2);
    assert!(
        parse_closed(
            Path::new("other"),
            f.state.to_string().as_bytes(),
            f.journal.to_string().as_bytes()
        )
        .is_none()
    );
    assert!(
        parse_closed(
            Path::new(ROOT),
            f.state.to_string().as_bytes(),
            &vec![b' '; CONTROL_LIMIT + 1]
        )
        .is_none()
    );
    assert!(
        parse_closed(
            Path::new(ROOT),
            &vec![b' '; STATE_LIMIT + 1],
            f.journal.to_string().as_bytes()
        )
        .is_none()
    );
}

#[test]
fn r711_closed_compatibility_requires_every_numbered_guard_and_no_extra_file() {
    let f = families(3);
    assert!(f.plan().unwrap().closed_companions(|_| true).is_none());
    let mut all = NOTES.to_vec();
    all.extend(SESSION);
    all.sort_unstable(); // Journal ordinals are lexical, not SQLite role order.
    for originals in 0..256u32 {
        if originals & 0x11 != 0x11 {
            continue;
        }
        let mut f = families(3);
        for i in 0usize..8 {
            let row = &mut f.journal["entries"][if i < 4 { i } else { i + 4 }];
            if originals & (1 << i) != 0 {
                row["existed"] = json!(true);
                row["saved_sha256"] = json!("7".repeat(64));
            }
        }
        let p = closed(&f).unwrap();
        for now in 0..256u32 {
            let count = p.closed_companions(|role| {
                let i = all.iter().position(|n| *n == role).unwrap();
                now & (1 << i) != 0
            });
            assert_eq!(
                count,
                (originals == now).then_some(originals.count_ones() as usize)
            );
        }
    }
}

#[test]
fn r711_closed_requires_both_full_rotation_sets_including_an_empty_previous_family() {
    for prior in [false, true] {
        let mut f = families(2);
        if !prior {
            f.journal["agent_copies"]["previous"][0] = json!(null);
        }
        let p = closed(&f).unwrap();
        let mask = |bits: u32| std::array::from_fn(|index| bits & (1 << index) != 0);
        for old in 0..16 {
            for current in 0..16 {
                let valid = p.published_rotation(mask(old), mask(current)).is_some();
                assert_eq!(valid, old == u32::from(prior) && current == 3);
            }
        }
    }
}
