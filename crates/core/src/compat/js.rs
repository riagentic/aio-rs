//! Numbers as JavaScript writes them (all pure), for a port of a TS app
//! whose output (an SVG path, a label, a file) must stay byte-identical:
//! Rust's `{:.1}` rounds a tie to even and prints `-0.0`, and `{}` writes
//! `1e21` as `1000000000000000000000`.
//!
//! ```
//! use aio::compat::js;
//!
//! assert_eq!(js::to_fixed(1.25, 1), "1.3", "a tie rounds up, as `toFixed`");
//! assert_eq!(js::to_fixed(-0.0, 1), "0.0");
//! assert_eq!(js::round(-2.5), -2.0, "`Math.round`: a tie towards +∞");
//! assert_eq!(js::number(1e21), "1e+21", "`String(x)`");
//! ```

/// `x` as JavaScript's `String(x)` writes it: the shortest digits that
/// read back as `x`, in plain form from 1e-6 up to 1e21, else with an
/// exponent; `-0` is `0`; `NaN`, `Infinity`, `-Infinity`.
pub fn number(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    if !x.is_finite() {
        return if x.is_nan() {
            "NaN"
        } else if x > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        }
        .into();
    }
    // Rust's shortest round-trip digits and exponent: `d.ddde±x`.
    let e = format!("{:e}", x.abs());
    let (mant, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let mut digits: String = mant.chars().filter(char::is_ascii_digit).collect();
    // Of two neighbours equally near (`x` an exact tie), Rust takes the
    // upper, JS the even one (`2.2727432250976562`, not `…63`). Only 16 or
    // 17 digits can tie: two decimals of 15 never read as one double.
    let k = digits.len();
    if k >= 16 {
        let exact = exact_digits(x.abs());
        if exact.len() == k + 1 && exact.ends_with('5') && (exact.as_bytes()[k - 1] - b'0').is_multiple_of(2) {
            // The lower even neighbour is only a shortest form if it still
            // reads back as `x`: just below a power of two the spacing is
            // half as wide, so it can land on the double before `x`.
            let lower = &exact[..k];
            let said = match lower.len() {
                0 | 1 => format!("{lower}e{exp}"),
                _ => format!("{}.{}e{exp}", &lower[..1], &lower[1..]),
            };
            if said.parse::<f64>() == Ok(x.abs()) {
                digits = lower.trim_end_matches('0').to_string();
            }
        }
    }
    let (k, n) = (digits.len() as i64, exp.parse::<i64>().unwrap_or(0) + 1);
    let sign = if x < 0.0 { "-" } else { "" };
    let body = match () {
        () if k <= n && n <= 21 => format!("{digits}{}", "0".repeat((n - k) as usize)),
        () if 0 < n && n <= 21 => format!("{}.{}", &digits[..n as usize], &digits[n as usize..]),
        () if -6 < n && n <= 0 => format!("0.{}{digits}", "0".repeat((-n) as usize)),
        () => {
            let rest = if k > 1 { format!(".{}", &digits[1..]) } else { String::new() };
            format!("{}{rest}e{}{}", &digits[..1], if n > 0 { "+" } else { "-" }, (n - 1).abs())
        }
    };
    format!("{sign}{body}")
}

/// `x.toFixed(digits)`: `digits` after the point, the exact value rounded
/// with a tie away from zero (`1.25` -> `1.3`; `1.005` is just under its
/// tie, so `1.00`); `-0` is `0.0`, a negative that rounds to zero keeps its
/// sign (`-0.00`); from 1e21 up, `NaN` and the infinities, [`number`].
/// Panics past 100 digits, where JavaScript throws a `RangeError`.
pub fn to_fixed(x: f64, digits: u8) -> String {
    assert!(digits <= 100, "toFixed takes 0 to 100 digits, not {digits}");
    if x.is_nan() || x.abs() >= 1e21 {
        return number(x);
    }
    let (d, abs) = (usize::from(digits), x.abs());
    let sign = if x < 0.0 { "-" } else { "" };
    // Rust rounds the exact value too, but a tie to even: on a tie, write
    // one more digit (exact: a 5), drop it and add one in the last place.
    if !tie(abs, digits) {
        return format!("{sign}{abs:.d$}");
    }
    let mut s = format!("{abs:.*}", d + 1).into_bytes();
    s.pop();
    if s.last() == Some(&b'.') {
        s.pop();
    }
    let mut i = s.len();
    loop {
        if i == 0 {
            s.insert(0, b'1');
            break;
        }
        i -= 1;
        match s[i] {
            b'.' => {}
            b'9' => s[i] = b'0',
            c => {
                s[i] = c + 1;
                break;
            }
        }
    }
    format!("{sign}{}", String::from_utf8(s).unwrap_or_default())
}

/// Finite `x > 0` as `m·2^e`, `m` odd.
fn parts(x: f64) -> (u64, i32) {
    let bits = x.to_bits();
    let (exp, frac) = ((bits >> 52) as i32 & 0x7ff, bits & ((1 << 52) - 1));
    let (m, e) = if exp == 0 { (frac, -1074) } else { (frac | 1 << 52, exp - 1075) };
    (m >> m.trailing_zeros(), e + m.trailing_zeros() as i32)
}

/// Is finite `x >= 0` exactly halfway between two numbers of `digits`
/// decimals? `x·10^d = m·5^d·2^(e+d)` (`m` odd) has a fraction of exactly
/// ½ when `e + d = -1`.
fn tie(x: f64, digits: u8) -> bool {
    x != 0.0 && parts(x).1 + i32::from(digits) == -1
}

/// Every significant digit of finite `x > 0`'s exact value: `m·2^e` has
/// `-e` decimals.
fn exact_digits(x: f64) -> String {
    let d = usize::try_from(-parts(x).1).unwrap_or(0);
    let s = format!("{x:.d$}");
    s.chars().filter(char::is_ascii_digit).collect::<String>().trim_start_matches('0').trim_end_matches('0').into()
}

/// `Math.round(x)`: the nearest integer, a tie towards +∞ (`-2.5` -> `-2`,
/// `2.5` -> `3`); between -0.5 and -0 it is `-0`. `NaN` and the infinities
/// are themselves.
pub fn round(x: f64) -> f64 {
    let f = x.floor();
    // `x - floor(x)` is exact, so `0.49999999999999994` stays under the tie.
    let r = if x - f >= 0.5 { f + 1.0 } else { f };
    if r == 0.0 && x.is_sign_negative() { -0.0 } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each from node: `String(x)`.
    #[test]
    fn numbers_are_written_as_javascript_writes_them() {
        for (x, js) in [
            (1.0, "1"),
            (-0.0, "0"),
            (0.1, "0.1"),
            (-2.5, "-2.5"),
            (100.0, "100"),
            (1e21, "1e+21"),
            (1e20, "100000000000000000000"),
            (123456789012345680000.0, "123456789012345680000"),
            (1.5e-6, "0.0000015"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (123e-20, "1.23e-18"),
            (5e-324, "5e-324"),
            (f64::MAX, "1.7976931348623157e+308"),
            (9007199254740993.0, "9007199254740992"),
            (u64::MAX as f64, "18446744073709552000"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
            // Exact ties (each literal reads as the tie): the even neighbour.
            (2.2727432250976562, "2.2727432250976562"),
            (0.5509719848632812, "0.5509719848632812"),
            (-89712289574976.12, "-89712289574976.12"),
            (14.761734008789062, "14.761734008789062"),
            // 2^-24: the lower even neighbour reads as the previous double.
            (5.960464477539063e-8, "5.960464477539063e-8"),
        ] {
            assert_eq!(number(x), js, "{x:e}");
        }
    }

    /// Each from node: `x.toFixed(d)`.
    #[test]
    fn to_fixed_rounds_a_tie_away_from_zero_as_javascript_does() {
        for (x, d, js) in [
            (1.005, 2, "1.00"),
            (1.5, 0, "2"),
            (2.5, 0, "3"),
            (0.5, 0, "1"),
            (-0.5, 0, "-1"),
            (-2.5, 0, "-3"),
            (0.125, 2, "0.13"),
            (0.375, 2, "0.38"),
            (-0.125, 2, "-0.13"),
            (1.45, 1, "1.4"),
            (1.55, 1, "1.6"),
            (-0.0001, 2, "-0.00"),
            (-0.0, 2, "0.00"),
            (0.0, 0, "0"),
            (123.456, 1, "123.5"),
            (1e21, 2, "1e+21"),
            (1e20, 2, "100000000000000000000.00"),
            (-1e21, 3, "-1e+21"),
            (f64::NAN, 2, "NaN"),
            (f64::INFINITY, 1, "Infinity"),
            (1125899906842624.2, 1, "1125899906842624.3"),
            (1125899906842624.8, 1, "1125899906842624.8"),
            (5e-324, 2, "0.00"),
            (0.000001, 7, "0.0000010"),
            (999.995, 2, "1000.00"),
            (9.5, 0, "10"),
            (99.5, 0, "100"),
            (0.05, 1, "0.1"),
            (1.25, 1, "1.3"),
            (1.35, 1, "1.4"),
            (123.456, 10, "123.4560000000"),
            (9007199254740992.0, 2, "9007199254740992.00"),
            (0.1, 20, "0.10000000000000000555"),
            (
                1.23e-10,
                100,
                "0.0000000001229999999999999888422768137255427361997917046210204716771841049194335937500000000000000000",
            ),
        ] {
            assert_eq!(to_fixed(x, d), js, "({x}).toFixed({d})");
        }
    }

    /// Each from node: `Math.round(x)`, `-0` told from `0`.
    #[test]
    fn round_takes_a_tie_towards_plus_infinity_as_math_round() {
        for (x, js) in [
            (0.5, 1.0),
            (1.5, 2.0),
            (2.5, 3.0),
            (-0.5, -0.0),
            (-1.5, -1.0),
            (-2.5, -2.0),
            (0.49999999999999994, 0.0),
            (-0.49999999999999994, -0.0),
            (-0.4, -0.0),
            (-0.0, -0.0),
            (0.0, 0.0),
            (4503599627370495.5, 4503599627370496.0),
            (-4503599627370495.5, -4503599627370495.0),
            (1e21, 1e21),
            (-7.5, -7.0),
            (2.4, 2.0),
            (f64::INFINITY, f64::INFINITY),
            (f64::NEG_INFINITY, f64::NEG_INFINITY),
        ] {
            let r = round(x);
            assert!(r == js && r.is_sign_negative() == js.is_sign_negative(), "Math.round({x}) = {js}, not {r}");
        }
        assert!(round(f64::NAN).is_nan());
    }
}
