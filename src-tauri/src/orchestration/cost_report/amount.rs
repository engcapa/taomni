//! Convert the original number token directly. Provider credits may carry
//! a negative sign. Never round a tiny adjustment or pass it through f64.
use super::{Result, invalid};

pub(super) fn dollars(input: &str) -> Result<i128> {
    decimal(input, 9, true)
}

pub(super) fn cents(input: &str) -> Result<i128> {
    // Claude analytics reports six fractional digits in the smallest unit.
    if input
        .split_once('.')
        .is_none_or(|(_, fraction)| fraction.len() != 6)
    {
        return Err(invalid());
    }
    decimal(input, 7, false)
}

fn decimal(input: &str, decimals: i32, scientific: bool) -> Result<i128> {
    if input.is_empty() || input.len() > 80 {
        return Err(invalid());
    }
    let negative = input.starts_with('-');
    let absolute = input.strip_prefix('-').unwrap_or(input);
    let (mantissa, power) = match absolute.split_once(['E', 'e']) {
        None => (absolute, 0),
        Some((mantissa, power)) if scientific && power.len() <= 4 => {
            let power = power.parse::<i32>().map_err(|_| invalid())?;
            if !(-64..=64).contains(&power) {
                return Err(invalid());
            }
            (mantissa, power)
        }
        _ => return Err(invalid()),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((_, "")) => return Err(invalid()),
        Some(pair) => pair,
        None => (mantissa, ""),
    };
    if whole.is_empty()
        || (whole.len() > 1 && whole.starts_with('0'))
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return Err(invalid());
    }
    let mut digits = format!("{whole}{fraction}");
    let shift = decimals + power - fraction.len() as i32;
    if shift < 0 {
        let extra = shift.unsigned_abs() as usize;
        let cut = digits.len().saturating_sub(extra);
        if !digits[cut..].bytes().all(|b| b == b'0') {
            return Err(invalid());
        }
        digits.truncate(cut);
    }
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Ok(0);
    }
    let scale = shift.max(0) as usize;
    if digits.len() + scale > 38 {
        return Err(invalid());
    }
    let value = digits
        .parse::<i128>()
        .map_err(|_| invalid())?
        .checked_mul(10i128.pow(scale as u32))
        .ok_or_else(invalid)?;
    Ok(if negative { -value } else { value })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r212_cost_amounts_keep_signed_decimal_tokens_and_distinct_currency_units() {
        for (raw, want) in [
            ("0.054", 54_000_000),
            ("-0.054", -54_000_000),
            ("0.1200000000", 120_000_000),
            ("0.000000001", 1),
            ("-34e-9", -34),
            ("1.0000000001e+1", 10_000_000_001),
            (
                "9007199254740993.000000001",
                9_007_199_254_740_993_000_000_001,
            ),
        ] {
            assert_eq!(dollars(raw).unwrap(), want);
        }
        assert_eq!(cents("41280.000000").unwrap(), 412_800_000_000);
        assert_eq!(cents("-0.000001").unwrap(), -10);
        for raw in [
            "1e-10",
            "2.1234567891",
            "+.8",
            "1.",
            "-",
            "01",
            "2e100",
            "4e65",
            "1e30",
            "inf",
            "NaN",
            "0/0",
            "2. 5",
            "1e1e1",
        ] {
            assert!(dollars(raw).is_err(), "{raw}");
        }
        for raw in ["1.10", "1.0000001", "10", "1.02e-2", "-.000000"] {
            assert!(cents(raw).is_err(), "{raw}");
        }
    }
}
