//! Small public measurement tables only. No quoting, formulas, missing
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
    for name in names.split(',') {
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
        let mut cells = line.split(',');
        for flag in &mut booleans[..fields.len()] {
            let Some(cell) = cells.next() else {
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
    use super::valid;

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
