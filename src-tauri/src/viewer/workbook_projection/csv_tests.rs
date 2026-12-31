use super::*;

fn read(raw: &str, requested: &str) -> Result<Vec<Cell>> {
    let layout = inspect(raw.as_bytes(), &|| true)?;
    project(raw.as_bytes(), layout, Area::parse(requested)?, &|| true)
}

#[test]
fn r1426_csv_first_record_is_row_one_and_layout_exposes_no_header_or_text() {
    let raw = "\u{feff}Region,Count,\"Tags, words\"\r\nWest,007,青山\r\n";
    let actual = inspect(raw.as_bytes(), &|| true).unwrap();
    assert_eq!(
        serde_json::to_value(actual).unwrap(),
        serde_json::json!({"rows":2,"columns":3,"bom":true,"endings":"crlf"})
    );
    let cells = read(raw, "B1:C2").unwrap();
    assert_eq!(
        cells
            .iter()
            .map(|v| (v.address.as_str(), v.value.as_str()))
            .collect::<Vec<_>>(),
        [
            ("B1", "Count"),
            ("C1", "Tags, words"),
            ("B2", "007"),
            ("C2", "青山")
        ]
    );
    assert!(cells.iter().all(|c| c.kind == Kind::Text));
    let single = read(raw, "A1").unwrap();
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].value, "Region");
}

#[test]
fn r1426_csv_exact_quotes_spaces_and_blank_positions_survive_including_last_field() {
    let row = ",\" A \"\"quote\"\", B \",\"\",";
    let layout = inspect(row.as_bytes(), &|| true).unwrap();
    assert_eq!(layout.endings, Endings::None);
    assert!(!layout.bom);
    let projected = read(row, "A1:D1").unwrap();
    assert_eq!(projected[1].value, " A \"quote\", B ");
    for i in [0, 2, 3] {
        assert_eq!(projected[i].kind, Kind::Blank);
        assert!(projected[i].value.is_empty());
    }
    assert_eq!(read(row, "C1").unwrap()[0].kind, Kind::Blank);
    for suffix in ["", "\n", "\r\n"] {
        let raw = format!("12.50,0002{suffix}");
        assert_eq!(read(&raw, "A1").unwrap()[0].value, "12.50");
    }
}

#[test]
fn r1426_csv_invalid_quotes_headers_delimiters_and_mixed_breaks_reject_the_whole_source() {
    for source in [
        "",
        "\u{feff}",
        "\u{feff}\u{feff}a,b",
        "a,\u{feff}b",
        "A",
        "A;B",
        "A\tB",
        "A,B\n\n",
        "A,B\r",
        "\nA,B",
        "A,B\r\nC,D\n",
        "A,B\nC,D\r\n",
        "A,B\nC",
        "A,B\nC,D,E",
        "A,\"B",
        "A,\"B\"tail",
        "A,\"B\" ,C",
        "A,B\"",
        "A, \"B\"",
        "A,\"\"\"",
        "A,\"a\nb\"\r\n",
        "A,\"a\r\nb\"\n",
        "A,\"a\rb\"",
        "A,    ",
        "A,\"   \"",
        "A,B\nC,\t",
        "foo,bar\rdata,more",
    ] {
        assert!(inspect(source.as_bytes(), &|| true).is_err(), "{source:?}");
    }
    for raw in [b"a,\xff".as_slice(), b"\xff\xfeA\0,\0B\0".as_slice()] {
        assert!(inspect(raw, &|| true).is_err());
    }
}

#[test]
fn r1426_csv_formulas_links_controls_and_disguised_text_are_never_treated_as_literals() {
    for cell in [
        "=A1",
        " -01",
        "+1",
        "@name",
        " -cmd",
        "＋a",
        "＝B2",
        "−1",
        "\u{200b}a",
        "\u{202e}a",
        "https://host",
        "user@example.org",
        "example.org",
        "www.local",
        "file:///tmp",
        "a\\b",
        "../env",
        "#REF!",
        "a;b",
        "\u{2060}a",
        "<script>",
        "a\u{0}",
        "a\u{2028}",
        "\u{00a0}b",
    ] {
        for row in [format!("OK,{cell}"), format!("OK,\"{cell}\"")] {
            assert!(read(&row, "A1").is_err(), "{row:?}");
        }
    }
}

#[test]
fn r1426_csv_full_geometry_validates_before_projection_and_never_pads_missing_cells() {
    let raw = "A,B\nC,D";
    for area in [
        "a1", "A0", "A1:A1", "C1", "A1:B3", "A2:C2", "A1 B2", "A1,D1", "A1:B2\n",
    ] {
        assert!(read(raw, area).is_err(), "{area}");
    }
    let expected = inspect(raw.as_bytes(), &|| true).unwrap();
    for source in [
        "A,B,C\nD,E,F",
        "A,B",
        "A,B\r\nC,D",
        "\u{feff}A,B\nC,D",
        "A,B\nC,D\nE,F",
    ] {
        assert!(
            project(
                source.as_bytes(),
                expected,
                Area::parse("A1").unwrap(),
                &|| true
            )
            .is_err()
        );
    }
}

#[test]
fn r1426_csv_limits_apply_to_every_field_record_and_input_before_any_release() {
    let good = format!("A,{}", "林".repeat(85));
    let bad = format!("{good}林");
    assert!(read(&good, "B1").is_ok());
    assert!(read(&bad, "A1").is_err());
    let full = format!("{}Z", ",".repeat(63));
    let wide = format!("{full},");
    assert_eq!(read(&full, "BL1").unwrap()[0].value, "Z");
    assert!(read(&wide, "A1").is_err());
    let tall = ",\n".repeat(4096);
    assert!(read(&tall, "B4096").is_ok());
    assert!(read(&(tall + ",\n"), "A1").is_err());
    let rectangle = format!("{full}\n").repeat(2048);
    assert!(read(&rectangle, "A1").is_ok());
    assert!(read(&(rectangle + &full), "A1").is_err());
    assert!(inspect(&vec![b','; LIMIT + 1], &|| true).is_err());
    let long = format!("{},{}\n", "a".repeat(256), "B".repeat(254));
    let exact = long.repeat(1024);
    assert_eq!(exact.len(), LIMIT);
    assert!(read(&exact, "A1").is_ok());
    assert!(read(&(exact + &long), "A1").is_err());
}

#[test]
fn r1426_csv_output_budget_counts_decoded_utf8_and_never_truncates() {
    let row = format!("{}\n", vec!["A".repeat(256); 8].join(","));
    let raw = row.repeat(21);
    assert_eq!(read(&raw, "A1:H8").unwrap().len(), 64);
    assert!(read(&raw, "A1:H9").is_err());
    assert!(read(&raw, "A1:A21").is_err());
    assert!(read(&raw, "A1:I1").is_err());
}

#[test]
fn r1426_csv_cancel_during_late_record_or_final_check_discards_the_first_selected_row() {
    let raw = b"A,B\nC,D\nE,F";
    let layout = inspect(raw, &|| true).unwrap();
    let area = Area::parse("A1:B1").unwrap();
    for until in 0..=5 {
        let count = std::cell::Cell::new(0);
        assert!(
            project(raw, layout, area, &|| {
                count.set(count.get() + 1);
                count.get() <= until
            })
            .is_err()
        );
    }
}

#[test]
fn r1621_quoted_lines_share_one_address_and_preserve_following_rows() {
    for sep in ["\n", "\r\n"] {
        let raw =
            format!("\"A{sep}B\",\"South, west{sep}Say \"\"Hi\"\"{sep}山{sep}07\"{sep}C,D{sep}");
        let layout = inspect(raw.as_bytes(), &|| true).unwrap();
        assert_eq!(
            (layout.rows, layout.columns, layout.max_lines),
            (2, 2, Some(4))
        );
        let cells = read(&raw, "A1:B2").unwrap();
        let result: Vec<_> = cells
            .iter()
            .map(|c| (c.address.as_str(), c.value.as_str()))
            .collect();
        assert_eq!(
            result,
            [
                ("A1", "A\nB"),
                ("B1", "South, west\nSay \"Hi\"\n山\n07"),
                ("A2", "C"),
                ("B2", "D")
            ]
        );
        let single = format!("A,\"a{sep}b\"");
        let actual = inspect(single.as_bytes(), &|| true).unwrap();
        assert_eq!(actual.rows, 1);
        assert_eq!(actual.max_lines, Some(2));
        assert_eq!(actual.endings, layout.endings);
    }
}

#[test]
fn r1622_every_line_and_unselected_record_must_be_inert_and_bounded() {
    for bad in [
        "\nB",
        "A\n",
        "A\n\nB",
        "a\n  \nb",
        "a\nb\nc\nd\ne",
        "a\n=cmd",
        "a\n -1",
        "a\nexample.org",
        "a\n+3",
        "a\n@x",
        "a\nb\rc",
        "a\nb\r\nc",
        "a\n\tb",
        "a\nb\"tail",
    ] {
        let raw = format!("Row,One\nTwo,\"{bad}\"");
        assert!(read(&raw, "A1").is_err(), "{bad:?}");
    }
    assert!(read(&format!("A,\"{}\nB\"", "a".repeat(254)), "B1").is_ok());
    assert!(read(&format!("A,\"{}\nB\"", "山".repeat(85)), "B1").is_err());
    assert!(read(&"a,\"b\nc\"\n".repeat(4096), "B4096").is_ok());
    assert!(read(&"a,\"b\nc\"\n".repeat(4097), "A1").is_err());
}

#[test]
fn r1622_reveal_requires_the_same_approved_maximum_even_outside_the_range() {
    let original = b"A,B\nC,\"D\nE\"";
    let layout = inspect(original, &|| true).unwrap();
    let first = Area::parse("A1").unwrap();
    assert!(project(b"A,B\nC,D", layout, first, &|| true).is_err());
    assert!(project(b"A,B\nC,\"D\nE\nF\"", layout, first, &|| true).is_err());
    let plain = inspect(b"A,B\nC,D", &|| true).unwrap();
    assert!(project(original, plain, first, &|| true).is_err());
}
