//! Synthetic kernel records only. No interface enumeration, socket, target
//! or request to the operating system occurs in these tests.
use super::*;
use crate::kernel_registry::{Family, physical};
use serde_json::json;

fn stamp(n: u64) -> Identity {
    Identity {
        fs: 9,
        inode: n,
        changed: 100,
        nanos: 500,
    }
}

fn roots() -> Snapshot {
    Snapshot::new([stamp(1), stamp(2)]).unwrap()
}

fn row(index: u32, name: &str, kind: &str, bits: &str, state: &str) -> Result<Entry> {
    let attrs = format!("{index}\n");
    let route = format!("../../devices/virtual/net/{name}");
    Entry::checked(
        name,
        route.as_bytes(),
        [
            attrs.as_bytes(),
            kind.as_bytes(),
            bits.as_bytes(),
            state.as_bytes(),
        ],
        std::array::from_fn(|i| stamp(10 + u64::from(index) * 10 + i as u64)),
    )
}

fn loopback() -> Entry {
    row(1, "private0", "772\n", "0x9\n", "unknown\n").unwrap()
}

fn ordinary(index: u32, state: &str) -> Entry {
    row(index, &format!("sample{index}"), "1\n", "0x1003\n", state).unwrap()
}

fn normal() -> Snapshot {
    let mut shot = roots();
    shot.insert(loopback()).unwrap();
    shot.insert(ordinary(2, "up\n")).unwrap();
    shot
}

#[test]
fn r1466_interface_label_only_selects_one_local_class_link_without_external_or_hidden_paths() {
    for name in ["lo", "enp0s14.1", "vethAB29", "port_a-1", "abcdefghijklmno"] {
        assert_eq!(label(name.as_bytes()).unwrap(), name);
    }
    for name in [
        "",
        ".",
        "..",
        "../net",
        "abcdefghijklmno0",
        "net/lo",
        "example:1",
        "e\n",
        "内网",
        "eth0@a",
        "\0",
    ] {
        assert!(label(name.as_bytes()).is_err());
    }
    assert!(label(b"net\xff").is_err());
    for path in [
        "../../devices/virtual/net/lo",
        "../../devices/pci0000:00/0000:00:12.3/net/lo",
    ] {
        assert!(physical(path.as_bytes(), "lo", Family::Interface).is_ok());
        assert!(physical(path.as_bytes(), "other", Family::Interface).is_err());
        assert!(physical(path.as_bytes(), "lo", Family::Serial).is_err());
    }
    for path in [
        "../../../devices/virtual/net/lo",
        "/sys/devices/virtual/net/lo",
        "../../devices/x/../net/lo",
        "../../devices/virtual/net/lo/",
        "../../devices/a/tty/lo",
        "../../devices/virtual/net/lo\n",
        "../../interfaces/a/net/lo",
    ] {
        assert!(physical(path.as_bytes(), "lo", Family::Interface).is_err());
    }
}

#[test]
fn r1466_shared_registry_retains_the_original_serial_hierarchy_and_virtual_device_rejections() {
    let serial = b"../../devices/pci0000:00/usb1/1-1/1-1:1.0/tty/ttyUSB1";
    assert!(physical(serial, "ttyUSB1", Family::Serial).is_ok());
    assert!(physical(serial, "ttyUSB1", Family::Interface).is_err());
    assert!(
        physical(
            b"../../devices/virtual/usb1/tty/ttyUSB1",
            "ttyUSB1",
            Family::Serial
        )
        .is_err()
    );
    assert!(physical(b"../../devices/a/tty/ttyACM0", "ttyACM0", Family::Serial).is_err());
    assert!(
        physical(
            b"../../devices/virtual/net/ttyACM0",
            "ttyACM0",
            Family::Serial
        )
        .is_err()
    );
}

#[test]
fn r1466_interface_flags_and_numeric_metadata_require_exact_bounded_single_line_values() {
    for raw in ["0x1\n", "0\n", "0x0\n", "0x1003\n", "0xffffffff\n"] {
        assert!(flags(raw.as_bytes()).is_ok());
    }
    for raw in [
        "0x\n",
        "0x01\n",
        "0xAb\n",
        "-1\n",
        "0x1 \n",
        "1\n",
        "0X1\n",
        "0x1\n1\n",
        "0x1\r\n",
        "0x123456789\n",
        "0x1",
    ] {
        assert!(flags(raw.as_bytes()).is_err(), "{raw:?}");
    }
    assert_eq!(
        decimal(b"2147483647\n", i32::MAX as u32).unwrap(),
        i32::MAX as u32
    );
    for raw in [
        "2147483648\n",
        "00\n",
        "01\n",
        "1",
        "1\n\n",
        "1 \n",
        "-1\n",
        "+1\n",
        "99999999999\n",
    ] {
        assert!(decimal(raw.as_bytes(), i32::MAX as u32).is_err());
    }
    assert!(row(0, "sample", "1\n", "0x1\n", "up\n").is_err());
    assert!(row(3, "sample", "65536\n", "0x1\n", "up\n").is_err());
}

#[test]
fn r1466_interface_loopback_is_identified_by_type_and_flags_not_label_or_admin_state() {
    let mut shot = roots();
    shot.insert(row(2, "renamed", "772\n", "0x8\n", "down\n").unwrap())
        .unwrap();
    shot.insert(row(4, "lo", "1\n", "0x1\n", "unknown\n").unwrap())
        .unwrap();
    let result = shot.stable(&shot, &|| true).unwrap();
    assert_eq!(result.counts.enabled, 1);
    assert_eq!(result.counts.unknown, 1);
    assert_eq!(result.counts.disabled, 0);
    assert!(row(2, "lo", "1\n", "0x9\n", "up\n").is_err());
    assert!(row(2, "lo", "772\n", "0x1\n", "up\n").is_err());
    assert!(row(2, "lo", "1\n", "0x0\n", "up\n").is_err());
}

#[test]
fn r1466_interface_unrecognized_state_or_invalid_line_cannot_be_reported_as_unknown() {
    for raw in [
        "",
        "up",
        "UP\n",
        "unknown\r\n",
        "unavailable\n",
        "down \n",
        "up\ndown\n",
        "up\0\n",
        "lowerLayerDown\n",
    ] {
        assert!(row(4, "local", "1\n", "0x1\n", raw).is_err());
    }
}

#[test]
fn r1466_interface_exactly_one_verified_loopback_is_required_before_reporting_zero() {
    let mut empty = roots();
    assert!(matches!(
        empty.stable(&empty, &|| true),
        Err(Failure::Unavailable)
    ));
    empty.insert(ordinary(3, "down\n")).unwrap();
    assert!(empty.stable(&empty, &|| true).is_err());
    let mut sample = roots();
    sample.insert(loopback()).unwrap();
    let result = sample.stable(&sample, &|| true).unwrap();
    assert!(result.counts == Counts::default());
    sample
        .insert(row(3, "another", "772\n", "0x9\n", "unknown\n").unwrap())
        .unwrap();
    assert!(sample.stable(&sample, &|| true).is_err());
}

#[test]
fn r1466_interface_projection_conserves_all_enabled_states_and_omits_labels_paths_and_identifiers()
{
    let states = [
        "up\n",
        "down\n",
        "lowerlayerdown\n",
        "dormant\n",
        "testing\n",
        "notpresent\n",
        "unknown\n",
    ];
    let mut rows = vec![
        loopback(),
        row(100, "private1", "1\n", "0x1002\n", "down\n").unwrap(),
    ];
    for (i, state) in states.iter().enumerate() {
        rows.push(ordinary(21 + i as u32, state));
    }
    let mut a = roots();
    let mut b = roots();
    for item in rows.iter().copied() {
        a.insert(item).unwrap();
    }
    for item in rows.into_iter().rev() {
        b.insert(item).unwrap();
    }
    let shot = a.stable(&b, &|| true).unwrap();
    assert_eq!(
        json!(shot.counts),
        json!({"enabled":7,"disabled":1,"up":1,"down":1,
        "lowerLayerDown":1,"dormant":1,"testing":1,"notPresent":1,"unknown":1})
    );
    assert_eq!(
        shot.fingerprint,
        b.stable(&a, &|| true).unwrap().fingerprint
    );
}

#[test]
fn r1466_interface_aliases_duplicate_indices_and_foreign_mounts_are_never_silently_dropped() {
    assert!(Snapshot::new([stamp(1), stamp(1)]).is_err());
    assert!(Snapshot::new([stamp(0), stamp(1)]).is_err());
    assert!(
        normal()
            .insert(row(2, "renamed", "1\n", "0x1001\n", "up\n").unwrap())
            .is_err()
    );
    assert!(
        normal()
            .insert(row(9, "sample2", "1\n", "0x1001\n", "up\n").unwrap())
            .is_err()
    );
    for i in 0..6 {
        let mut duplicate = ordinary(3, "down\n");
        duplicate.marks[i] = ordinary(2, "up\n").marks[i];
        assert!(normal().insert(duplicate).is_err());
        duplicate.marks[i] = stamp(1);
        assert!(normal().insert(duplicate).is_err());
        duplicate.marks[i].fs += 1;
        assert!(normal().insert(duplicate).is_err());
    }
    let mut overlap = ordinary(4, "up\n");
    overlap.marks[5] = overlap.marks[0];
    assert!(normal().insert(overlap).is_err());
}

#[test]
fn r1466_interface_exactly_sixty_four_observations_allowed_but_no_overflow_or_partial_group() {
    let mut shot = roots();
    shot.insert(loopback()).unwrap();
    for index in 2..=64 {
        shot.insert(ordinary(index, "down\n")).unwrap();
    }
    assert_eq!(shot.stable(&shot, &|| true).unwrap().counts.down, 63);
    assert_eq!(shot.insert(ordinary(65, "down\n")), Err(Failure::Limit));
    assert!(
        !Counts {
            disabled: 64,
            ..Counts::default()
        }
        .valid()
    );
    assert!(
        !Counts {
            enabled: 1,
            up: 1,
            down: 1,
            ..Counts::default()
        }
        .valid()
    );
    assert!(
        !Counts {
            enabled: 255,
            unknown: 255,
            disabled: 3,
            ..Counts::default()
        }
        .valid()
    );
}

#[test]
fn r1466_interface_renames_and_same_count_substitutions_change_the_complete_credential() {
    let baseline = normal();
    let report = baseline.stable(&baseline, &|| true).unwrap();
    for i in 0..12 {
        let mut next = normal();
        let e = next.entries.get_mut(&2).unwrap();
        match i {
            0 => e.name[0] ^= 1,
            1 => e.route[0] ^= 1,
            2 => e.bits ^= 2,
            3 => e.kind = 2,
            4..=9 => e.marks[i - 4].nanos += 1,
            _ => next.roots[i - 10].inode += 500,
        }
        assert!(matches!(
            baseline.stable(&next, &|| true),
            Err(Failure::Changed)
        ));
        let changed = next.stable(&next, &|| true).unwrap();
        assert!(changed.counts == report.counts);
        assert_ne!(changed.fingerprint, report.fingerprint);
    }
    let mut dropped = roots();
    dropped.insert(loopback()).unwrap();
    assert!(baseline.stable(&dropped, &|| true).is_err());
}

#[test]
fn r1466_interface_link_state_changes_or_final_authority_loss_block_aggregate_delivery() {
    let before = normal();
    let mut after = roots();
    after.insert(loopback()).unwrap();
    after.insert(ordinary(2, "lowerlayerdown\n")).unwrap();
    assert!(before.stable(&after, &|| true).is_err());
    let n = std::cell::Cell::new(0);
    assert!(matches!(
        before.stable(&before, &|| {
            n.set(n.get() + 1);
            n.get() == 1
        }),
        Err(Failure::Revoked)
    ));
    assert_eq!(n.get(), 2);
}
