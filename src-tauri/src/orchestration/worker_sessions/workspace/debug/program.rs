//! A single straight-line C17 main. Restrict the compiler input itself,
//! including its preprocessor grammar, before sealing the actual bytes.
//! Only one previously initialized int may be observed across one step.
use super::{Result, denied};
use regex::Regex;
use std::{collections::BTreeMap, sync::LazyLock};

static STATEMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(int[ \t]+)?([a-z][a-z0-9_]{0,30})[ \t]*",
        r"(=|\+=|-=|\*=|/=|%=)[ \t]*",
        r"([a-z][a-z0-9_]{0,30}|0|-?[1-9][0-9]{0,8})",
        r"(?:[ \t]+([+*/%-])[ \t]+([a-z][a-z0-9_]{0,30}|0|-?[1-9][0-9]{0,8}))?[ \t]*;$",
    ))
    .expect("fixed integer assignment")
});

fn operand(s: &str, locals: &BTreeMap<&str, i32>) -> Option<i32> {
    locals.get(s).copied().or_else(|| s.parse().ok())
}

fn compute(lhs: i32, op: &str, rhs: i32) -> Option<i32> {
    match op {
        "+" => lhs.checked_add(rhs),
        "-" => lhs.checked_sub(rhs),
        "*" => lhs.checked_mul(rhs),
        "/" => lhs.checked_div(rhs),
        "%" => lhs.checked_rem(rhs),
        _ => None,
    }
}

fn identifier(s: &str) -> bool {
    !matches!(
        s,
        "auto"
            | "break"
            | "case"
            | "char"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extern"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "inline"
            | "int"
            | "long"
            | "register"
            | "restrict"
            | "return"
            | "short"
            | "signed"
            | "sizeof"
            | "static"
            | "struct"
            | "switch"
            | "typedef"
            | "union"
            | "unsigned"
            | "void"
            | "volatile"
            | "while"
            | "main"
    )
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub(super) struct Sample {
    pub line: u32,
    pub next: u32,
    pub name: String,
    pub prior: i32,
    pub after: i32,
    pub count: usize,
}

impl Sample {
    pub(super) fn parse(bytes: &[u8], requested: u32, name: &str) -> Result<Self> {
        if bytes.len() > 8192
            || !(3..=126).contains(&requested)
            || name.len() > 31
            || !bytes
                .iter()
                .all(|b| b.is_ascii_graphic() || matches!(b, b' ' | b'\n' | b'\t' | b'\r'))
        {
            return Err(denied());
        }
        let raw = std::str::from_utf8(bytes).map_err(|_| denied())?;
        let lines: Vec<_> = raw.lines().map(|s| s.trim_matches([' ', '\t'])).collect();
        let [first, rest @ .., ret, last] = lines.as_slice() else {
            return Err(denied());
        };
        if !(5..=128).contains(&lines.len())
            || !matches!(*first, "int main(void) {" | "int main() {")
            || *last != "}"
            || *ret != "return 0;"
            || rest.iter().any(|s| s.len() > 128)
        {
            return Err(denied());
        }
        let mut locals = BTreeMap::new();
        let mut found = None;
        let mut updating = false;
        for (offset, statement) in rest.iter().enumerate() {
            let line = offset as u32 + 2;
            let parts = STATEMENT.captures(statement).ok_or_else(denied)?;
            let key = parts.get(2).ok_or_else(denied)?.as_str();
            let declare = parts.get(1).is_some();
            let previous = locals.get(key).copied();
            let assignment = &parts[3];
            if !identifier(key)
                || declare == previous.is_some()
                || (declare && (updating || assignment != "=" || locals.len() >= 16))
            {
                return Err(denied());
            }
            updating |= !declare;
            let mut value = operand(&parts[4], &locals).ok_or_else(denied)?;
            if let Some(op) = parts.get(5) {
                let other = operand(&parts[6], &locals).ok_or_else(denied)?;
                value = compute(value, op.as_str(), other).ok_or_else(denied)?;
            }
            if assignment != "=" {
                value = compute(previous.ok_or_else(denied)?, &assignment[..1], value)
                    .ok_or_else(denied)?;
            }
            locals.insert(key, value);
            if requested == line {
                if name != key || declare {
                    return Err(denied());
                }
                found = Some(Self {
                    line,
                    name: key.to_owned(),
                    next: line + 1,
                    count: locals.len(),
                    prior: previous.ok_or_else(denied)?,
                    after: value,
                });
            }
        }
        found.ok_or_else(denied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(statements: &str) -> Vec<u8> {
        format!("int main(void) {{\n{statements}\nreturn 0;\n}}\n").into_bytes()
    }

    #[test]
    fn r921_the_chosen_update_must_have_one_defined_int_on_both_sides_of_the_step() {
        let data = source("int sum = 9;\nint step = -3;\nsum += step * 2;\nsum = sum / step;");
        for (line, prior, after) in [(4, 9, 3), (5, 3, -1)] {
            let want = Sample {
                line,
                next: line + 1,
                name: "sum".into(),
                count: 2,
                prior,
                after,
            };
            assert_eq!(Sample::parse(&data, line, "sum").unwrap(), want);
            let crlf = std::str::from_utf8(&data).unwrap().replace('\n', "\r\n");
            assert_eq!(Sample::parse(crlf.as_bytes(), line, "sum").unwrap(), want);
        }
        for line in [0, 1, 2, 3, 6, 7, 8, u32::MAX] {
            assert!(Sample::parse(&data, line, "sum").is_err());
        }
        for expression in [
            "step", "Sum", "sum+0", "*sum", "sum++", "$pc", "(sum)", "sum;", "&sum",
        ] {
            assert!(Sample::parse(&data, 4, expression).is_err());
        }
    }

    #[test]
    fn r921_macro_calls_directives_uninitialized_reads_and_overflow_never_reach_the_compiler() {
        for extra in [
            "int x = x;",
            "int int = 3;",
            "int y = 3; int z = 4;",
            "int main = 1;",
            "#define x 2",
            "x = 3/*x*/;",
            "x = 5;\\",
            "x = 012;",
            "x = 3u;",
            "x = rand();",
            "x = *(int*)0;",
            "x = 3;\rx = 4;",
            "asm(\"nop\");",
            "x += 999999999 * 999999999;",
            "x = 1 / 0;",
            "x %= 0;",
            "x = -x;",
            "x += z;",
            "x /= x - x;",
            "x++;",
            "x = (x);",
            "x = 1; //",
            "goto x;",
            "x += 1;\nint x2 = 1;",
            "x += 1;\n#include <stdio.h>",
            "x *= 999999999;",
        ] {
            let program = source(&format!("int x = 77;\nx += 1;\n{extra}"));
            assert!(Sample::parse(&program, 3, "x").is_err(), "{extra}");
        }
        for invalid in [
            b"#".as_slice(),
            b"/*",
            b"\0",
            b"\r",
            b"\x1b",
            b"\xef\xbb\xbf",
        ] {
            let mut program = source("int x = 1;\nx += 1;");
            program.extend_from_slice(invalid);
            assert!(Sample::parse(&program, 3, "x").is_err());
        }
    }

    #[test]
    fn r921_straight_line_limits_apply_to_the_whole_original_file_including_every_later_statement()
    {
        let prefix = (0..16)
            .map(|n| format!("int v{n} = {n};\n"))
            .collect::<String>();
        let program = source(&format!("{prefix}{}", vec!["v0 += 1;"; 109].join("\n")));
        let checked = Sample::parse(&program, 126, "v0").unwrap();
        assert_eq!((checked.count, checked.after, checked.next), (16, 109, 127));
        for other in [
            source(&format!("{prefix}int more = 2;\nv0 += 3;")),
            source(&format!("{prefix}{}", vec!["v0 += 1;"; 110].join("\n"))),
            source(&format!("{prefix}v0 += 1;\n{}v0 += 1;", " ".repeat(8192))),
            source(&format!("{prefix}v0 += 1;\nv0 {}+= 1;", " ".repeat(128))),
        ] {
            assert!(Sample::parse(&other, 18, "v0").is_err());
        }
    }
}
