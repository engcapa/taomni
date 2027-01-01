//! Small public measurement tables only. No formulas, escapes, missing
//! fields, free text, identifiers in the header or implicit coercion.
//! Validate without rewriting bytes covered by the review digest.

pub(super) fn header(name: &str) -> bool {
    matches!(
        name,
        "x" | "y"
            | "z"
            | "sample"
            | "count"
            | "value"
            | "min"
            | "max"
            | "mean"
            | "total"
            | "ratio"
            | "ok"
            | "valid"
    ) || name.strip_prefix('c').is_some_and(|digits| {
        !digits.starts_with('0')
            && digits.bytes().all(|b| b.is_ascii_digit())
            && matches!(digits.parse::<u8>(), Ok(1..=16))
    })
}

pub(super) fn decimal(cell: &str) -> bool {
    let number = cell.strip_prefix('-').unwrap_or(cell);
    let integer = if let Some((whole, fraction)) = number.split_once('.') {
        if !(1..=6).contains(&fraction.len()) || !fraction.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        whole
    } else {
        number
    };
    (1..=9).contains(&integer.len())
        && (integer == "0" || !integer.starts_with('0'))
        && integer.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn valid(text: &str) -> bool {
    measurements(text, ',', false)
}

pub(super) fn valid_tsv(text: &str) -> bool {
    measurements(text, '\t', false)
}

// A separate picker for exports that wrap every header and value in
// double quotes. Only the inner, unescaped measurement tokens are parsed.
pub(super) fn valid_quoted(text: &str) -> bool {
    text.len() <= super::LIMIT && measurements(text, ',', true)
}

// Each command fixes its separator and quoting. Never infer or rewrite a format.
fn measurements(text: &str, separator: char, quoted: bool) -> bool {
    fn token(cell: &str, quoted: bool) -> Option<&str> {
        if quoted {
            cell.strip_prefix('"')?.strip_suffix('"')
        } else {
            Some(cell)
        }
    }
    let crlf = text.contains('\r');
    if (crlf
        && !text
            .split_inclusive('\n')
            .all(|line| !line.ends_with('\n') || line.ends_with("\r\n")))
        || !text.is_ascii()
    {
        return false;
    }
    let mut lines = text.lines();
    let Some(names) = lines.next() else {
        return false;
    };
    let mut fields = Vec::new();
    for raw in names.split(separator) {
        let Some(name) = token(raw, quoted) else {
            return false;
        };
        if fields.len() == 16 || !header(name) || fields.contains(&name) {
            return false;
        }
        fields.push(name);
    }
    if fields.len() < 2 {
        return false;
    }

    let mut booleans = [false; 16];
    let mut rows = 0;
    for line in lines {
        if rows == 128 {
            return false;
        }
        let mut cells = line.split(separator);
        for flag in &mut booleans[..fields.len()] {
            let Some(cell) = cells.next().and_then(|cell| token(cell, quoted)) else {
                return false;
            };
            let boolean = matches!(cell, "true" | "false");
            if (!boolean && !decimal(cell)) || (rows != 0 && *flag != boolean) {
                return false;
            }
            *flag = boolean;
        }
        if cells.next().is_some() {
            return false;
        }
        rows += 1;
    }
    rows > 0
}

#[cfg(test)]
mod tests {
    use super::{valid, valid_quoted, valid_tsv};

    #[test]
    fn r2271_quoted_exports_keep_their_own_picker_and_exact_measurement_grammar() {
        for newline in ["\n", "\r\n"] {
            let body = [
                "\"sample\",\"value\",\"ok\"",
                "\"1\",\"-0.000001\",\"true\"",
                "\"2\",\"999999999.650000\",\"false\"",
            ]
            .join(newline);
            for text in [body.clone(), format!("{body}{newline}")] {
                assert!(valid_quoted(&text));
                assert!(!valid(&text));
                assert!(!valid_tsv(&text));
                assert!(!valid_quoted(&text.replace('"', "")));
                assert!(!valid_quoted(&text.replace(',', "\t")));
            }
        }
    }

    #[test]
    fn r2271_quoted_exports_reject_text_formulas_mixed_quoting_and_type_changes() {
        let valid_row = "\"x\",\"ok\"\n\"1\",\"true\"";
        for bad in [
            "x,\"ok\"\n\"1\",\"true\"",
            "\"x\",\"x\"\n\"1\",\"2\"",
            "\"name\",\"ok\"\n\"1\",\"true\"",
            "\"x\",\"ok\"\r\n\"1\",\"true\"\n",
            "\"x\",\"ok\"\n\"1\",\"true\"\r",
            "\"x\",\"ok\"\n\"1\",true",
            "\"x\",\"ok\"\n1,\"true\"",
            "\"x\",\"ok\"\n\"1\",\"false",
            "\"x\",\"ok\"\n\"1\",\n\"true\"",
            "\"x\",\"ok\"\n\"1\",\"true\"\n\n",
            "\"x\"\n\"1\"",
            "\u{feff}\"x\",\"ok\"\n\"1\",\"true\"",
        ] {
            assert!(!valid_quoted(bad), "{bad:?}");
        }
        for cell in [
            "",
            "x",
            "+1",
            "1+1",
            "01",
            "1e10",
            "NaN",
            "1.1234567",
            "1234567890",
            "=1",
            "@SUM",
            "0,1",
            "1\"\"2",
            "1\\\"2",
            "1\n2",
            "1 ",
            "１",
            "true",
        ] {
            assert!(
                !valid_quoted(&format!("{valid_row}\n\"{cell}\",\"false\"")),
                "{cell:?}"
            );
        }
    }

    #[test]
    fn r2271_quoted_exports_enforce_field_row_and_wire_limits() {
        let header = (1..=16)
            .map(|i| format!("\"c{i}\""))
            .collect::<Vec<_>>()
            .join(",");
        let row = ["\"0\""; 16].join(",");
        assert!(valid_quoted(&format!("{header}\n{row}")));
        assert!(!valid_quoted(&format!("{header},\"x\"\n{row},\"0\"")));
        let pair = "\"x\",\"y\"";
        assert!(valid_quoted(&format!(
            "{pair}{}",
            "\n\"1\",\"2\"".repeat(128)
        )));
        assert!(!valid_quoted(&format!(
            "{pair}{}",
            "\n\"1\",\"2\"".repeat(129)
        )));
        let body = format!(
            "{pair}{}",
            "\n\"123456789.123456\",\"123456789.123456\"".repeat(107)
        );
        let exact = format!("{body}\n\"123456789\",\"12345678\"");
        assert_eq!(exact.len(), 4096);
        assert!(valid_quoted(&exact));
        assert!(!valid_quoted(&(exact + "\n")));
    }

    #[test]
    fn r1741_tsv_admits_only_exact_tabs_and_consistent_public_column_types() {
        for end in ["\n", "\r\n"] {
            let sample = [
                "c1\tvalue\tok",
                "-0\t-9.001000\ttrue",
                "999999999\t0.4\tfalse",
            ]
            .join(end);
            assert!(valid_tsv(&sample));
            assert!(valid_tsv(&(sample.clone() + end)));
            assert!(!valid(&sample));
            assert!(!valid_tsv(&sample.replace('\t', ",")));
            for bad in [
                "1\t1",
                "1\t1\t",
                "1\t\ttrue",
                "\t1\ttrue",
                "1,1,true",
                "1 1 true",
                "1\t1\t0",
                "1\t+1\tfalse",
                "02\t-3\ttrue",
                "1\t=4\tfalse",
                "1\t2.3e4\tfalse",
                "1\t2\tTRUE",
                "1\t 2\tfalse",
            ] {
                assert!(!valid_tsv(&format!("{sample}{end}{bad}")), "{bad:?}");
            }
        }
        for bad in [
            "x\tx\n1\t2",
            "secret\tok\n1\t2",
            "x\ty\n1\t2\r\n",
            "x\ty\r1\t2",
            "x\ty\n1\t2\n\n",
            "x\ty\n1\t\u{200b}2",
            "x\ty\n1\t2\r",
            "x\ty\n1\t2\t3",
            "x\ty",
            "\u{feff}x\ty\n1\t2",
            "x\ty\n1\t2\n1\tfalse",
        ] {
            assert!(!valid_tsv(bad), "{bad:?}");
        }
        assert!(valid_tsv(&("x\ty".to_string() + &"\n-0\t1".repeat(128))));
        assert!(!valid_tsv(&("x\ty".to_string() + &"\n-0\t1".repeat(129))));
        let headers = (1..=16)
            .map(|i| format!("c{i}"))
            .collect::<Vec<_>>()
            .join("\t");
        let row = format!("\n{}", ["1"; 16].join("\t"));
        assert!(valid_tsv(&format!("{headers}{row}")));
        assert!(!valid_tsv(&format!("{headers}\tx{row}\t1")));
    }

    #[test]
    fn r1316_table_accepts_consistent_finite_columns_with_original_line_endings() {
        for separator in ["\n", "\r\n"] {
            let body = ["c1,value,valid", "0,-0.000001,true", "999999999,1,false"].join(separator);
            assert!(valid(&body));
            assert!(valid(&(body + separator)));
        }
        let headers = (1..=16)
            .map(|i| format!("c{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let row = format!("\n{}", ["1"; 16].join(","));
        assert!(valid(&(headers.clone() + &row.repeat(128))));
        assert!(!valid(&(headers.clone() + &row.repeat(129))));
        assert!(!valid(&(headers + ",y" + &row + ",0")));
    }

    #[test]
    fn r1316_table_rejects_private_headings_formula_text_and_ambiguous_numbers() {
        for v in [
            "",
            " 1",
            "+1",
            "1e2",
            "--2",
            "1-3",
            ".1",
            "-.1",
            "0.",
            "00",
            "001.2",
            "0.0000007",
            "1234567890",
            "=1",
            "2+4",
            "@SUM",
            " -1",
            "1 ",
            "\t3",
            "NaN",
            "FALSE",
            "０",
            "null",
            "\"1\"",
            "1\u{200b}",
            "0\r",
            "a@b",
        ] {
            assert!(!valid(&format!("count,ok\n{v},true")), "{v:?}");
        }
        for names in [
            "x,x",
            "x, y",
            "x,name",
            "person,c2",
            "c01,y",
            "c0,y",
            "c17,y",
            "x,y,",
            "x",
            "X,y",
            "a,b",
            "x,\u{feff}y",
            "x,\ry",
            "x,\"y\"",
            "x,@y",
            "x,\u{0}y",
        ] {
            assert!(!valid(&format!("{names}\n1,2")), "{names:?}");
        }
    }

    #[test]
    fn r1316_table_rejects_ragged_rows_mixed_endings_and_type_drift() {
        for body in [
            "x,y",
            "x,y\n",
            "x,y\n1,2\n\n",
            "x,y\n1,2,3",
            "x,y\n1",
            "x,y\n1,2\n3,true",
            "x,y\nfalse,2\n1,2",
            "x,y\r\n1,2\n",
            "x,y\n1,2\r\n3,4",
            "x,y\r1,2",
            "x,y\n1,2\nx,y",
            "x,y\n1,\"2\n3\"",
        ] {
            assert!(!valid(body), "{body:?}");
        }
    }
}
