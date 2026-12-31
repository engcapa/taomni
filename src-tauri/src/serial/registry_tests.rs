use super::*;

fn identity(n: u64) -> Identity {
    Identity {
        fs: 5,
        inode: n,
        changed: 1,
        nanos: 8,
    }
}
fn sample(n: u32) -> Witness {
    let v = 10 * u64::from(n) + 30;
    Witness {
        node: (188, n),
        route: [n as u8; 32],
        class_link: identity(v),
        target: identity(v + 1),
        dev_file: identity(v + 2),
        device_link: identity(v + 3),
    }
}
fn root() -> Snapshot {
    Snapshot::new([identity(1), identity(2), identity(3)])
}
fn one() -> Snapshot {
    let mut snapshot = root();
    snapshot.insert(Port::Usb(2), sample(2)).unwrap();
    snapshot
}

#[test]
fn r1456_serial_only_two_exact_numeric_kernel_name_families_are_visible() {
    for name in ["ttyUSB0", "ttyACM2", "ttyACM4095", "ttyUSB23"] {
        assert_eq!(Port::parse(name.as_bytes()).unwrap().unwrap().name(), name);
    }
    for name in [
        ".", "..", "tty", "ttyS0", "ttyC0", "ptmx", "ACM1", "usbPort", "TTYUSB1",
    ] {
        assert!(Port::parse(name.as_bytes()).unwrap().is_none());
    }
    for bad in [
        "ttyUSB",
        "ttyUSB+1",
        "ttyACM01",
        "ttyUSB1/..",
        "ttyACM0\n",
        "ttyUSB4096",
        "ttyUSB９",
        "ttyUSB4-x",
    ] {
        assert!(Port::parse(bad.as_bytes()).is_err());
    }
    assert!(Port::parse(b"ttyACM\xff").is_err());
}

#[test]
fn r1456_serial_dev_attribute_is_one_canonical_unsigned_pair_with_a_single_lf() {
    assert_eq!(device_number(b"188:0\n").unwrap(), (188, 0));
    assert_eq!(device_number(b"166:1048575\n").unwrap(), (166, 1048575));
    for bad in [
        "0:0\n",
        "01:0\n",
        "188:01\n",
        "1:+2\n",
        "1:2:3\n",
        "1:\n",
        "1:1",
        "1:2\r\n",
        "1:2\n\n",
        " 1:2\n",
        "x:2\n",
        "4096:1\n",
        "166:1048576\n",
        "1:0\nsecret",
    ] {
        assert!(device_number(bad.as_bytes()).is_err());
    }
}

#[test]
fn r1456_serial_ordinary_relative_kernel_links_only_never_virtual_aliased_or_external_targets() {
    for path in [
        "devices/pci0000:00/0000:00:14.0/usb1/1-1/1-1:1.0/ttyUSB2/tty/ttyUSB2",
        "devices/platform/soc/usb1/1-1/tty/ttyUSB2",
    ] {
        let raw = format!("../../{path}");
        assert_eq!(physical(raw.as_bytes(), "ttyUSB2").unwrap(), path);
        assert!(physical(raw.as_bytes(), "ttyUSB1").is_err());
    }
    for bad in [
        "/sys/devices/a/b/tty/ttyUSB2",
        "../../../devices/a/b/tty/ttyUSB2",
        "../../devices/virtual/a/tty/ttyUSB2",
        "../../devices/a/../tty/ttyUSB2",
        "../../devices/a//tty/ttyUSB2",
        "../../devices/a/./tty/ttyUSB2",
        "../../devices/a/b/tty/ttyUSB2/",
        "../../devices/a/b/node/ttyUSB2",
        "../../devices/a/b/tty/ttyUSB2\n",
        "../../devices/a/b\n/tty/ttyUSB2",
        "../../other/a/b/tty/ttyUSB2",
    ] {
        assert!(physical(bad.as_bytes(), "ttyUSB2").is_err(), "{bad}");
    }
    assert!(
        physical(
            format!("../../devices/a/{}/tty/ttyUSB2", "a".repeat(1025)).as_bytes(),
            "ttyUSB2"
        )
        .is_err()
    );
}

#[test]
fn r1456_serial_cross_registry_proofs_are_unique_complete_and_numerically_ordered() {
    let mut a = one();
    a.insert(Port::Usb(10), sample(10)).unwrap();
    a.insert(Port::Acm(11), sample(11)).unwrap();
    a.insert(Port::Acm(2), sample(12)).unwrap();
    let mut b = root();
    for (port, id) in [
        (Port::Acm(2), 12),
        (Port::Usb(10), 10),
        (Port::Acm(11), 11),
        (Port::Usb(2), 2),
    ] {
        b.insert(port, sample(id)).unwrap();
    }
    assert_eq!(
        a.stable(&b, &|| true).unwrap().names,
        ["ttyACM2", "ttyACM11", "ttyUSB2", "ttyUSB10"]
    );
    assert!(root().stable(&root(), &|| true).unwrap().names.is_empty());
}

#[test]
fn r1456_serial_duplicate_ids_aliases_and_more_than_thirty_two_targets_fail_as_a_group() {
    assert!(one().insert(Port::Usb(2), sample(3)).is_err());
    let mark = sample(2);
    for item in [
        Witness {
            node: mark.node,
            ..sample(3)
        },
        Witness {
            class_link: mark.class_link,
            ..sample(3)
        },
        Witness {
            target: mark.target,
            ..sample(3)
        },
        Witness {
            dev_file: mark.dev_file,
            ..sample(3)
        },
        Witness {
            device_link: mark.device_link,
            ..sample(3)
        },
    ] {
        assert!(one().insert(Port::Acm(4), item).is_err());
    }
    let mut all = root();
    for n in 0..32 {
        all.insert(Port::Usb(n), sample(n)).unwrap();
    }
    assert_eq!(
        all.insert(Port::Usb(42), sample(42)).unwrap_err(),
        Failure::Limit
    );
}

#[test]
fn r1456_serial_disappearance_hotplug_parent_rename_and_same_name_replacement_change_the_proof() {
    let original = one().stable(&one(), &|| true).unwrap().fingerprint;
    assert!(one().stable(&root(), &|| true).is_err());
    let mut added = one();
    added.insert(Port::Usb(3), sample(3)).unwrap();
    assert!(one().stable(&added, &|| true).is_err());
    for i in 0..9 {
        let change = || {
            let mut newer = one();
            let record = newer.rows.get_mut(&Port::Usb(2)).unwrap();
            match i {
                0 => record.route[0] ^= 1,
                1 => record.node.1 += 1,
                2 => record.class_link.nanos += 1,
                3 => record.target.inode += 1,
                4 => record.dev_file.changed += 1,
                5 => record.device_link.fs += 1,
                _ => newer.roots[i - 6].inode += 1,
            }
            newer
        };
        assert!(one().stable(&change(), &|| true).is_err());
        assert_ne!(
            original,
            change().stable(&change(), &|| true).unwrap().fingerprint
        );
    }
}

#[test]
fn r1456_serial_revoked_final_observation_never_releases_any_part_of_a_registration() {
    let checks = std::cell::Cell::new(0);
    assert!(
        one()
            .stable(&one(), &|| {
                checks.set(checks.get() + 1);
                checks.get() == 1
            })
            .is_err()
    );
    assert_eq!(checks.get(), 2);
}
