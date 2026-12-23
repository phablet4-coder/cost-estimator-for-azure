//! `unitOfMeasure` text: "1 Hour", "100 Hours", "1/Month", "1 GB/Month", "10K", "1M", "1".
//! A price applies per `per` units of `label`.

use rust_decimal::Decimal;

#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    pub per: Decimal,
    pub label: String,
}

pub fn parse_unit(text: &str) -> Unit {
    let s = text.trim();
    let num_end = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let (num, rest) = s.split_at(num_end);
    let mut per: Decimal = num.parse().unwrap_or(Decimal::ONE);
    if per <= Decimal::ZERO {
        per = Decimal::ONE;
    }
    let mut rest = rest;
    let is_suffix_boundary = |r: &str| r.is_empty() || r.starts_with([' ', '/']);
    if let Some(r) = rest.strip_prefix('K').filter(|r| is_suffix_boundary(r)) {
        per *= Decimal::from(1_000);
        rest = r;
    } else if let Some(r) = rest.strip_prefix('M').filter(|r| is_suffix_boundary(r)) {
        // "1M" is a million; "1 MB" or "1Month" is not a million-multiplier.
        per *= Decimal::from(1_000_000);
        rest = r;
    }
    let label = rest.trim_start_matches([' ', '/']).trim().to_string();
    Unit { per, label }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn parses_known_units() {
        assert_eq!(parse_unit("1 Hour"), Unit { per: d("1"), label: "Hour".into() });
        assert_eq!(parse_unit("100 Hours"), Unit { per: d("100"), label: "Hours".into() });
        assert_eq!(parse_unit("1/Month"), Unit { per: d("1"), label: "Month".into() });
        assert_eq!(parse_unit("1 GB/Month"), Unit { per: d("1"), label: "GB/Month".into() });
        assert_eq!(parse_unit("10K"), Unit { per: d("10000"), label: "".into() });
        assert_eq!(parse_unit("10K/Month"), Unit { per: d("10000"), label: "Month".into() });
        assert_eq!(parse_unit("1M"), Unit { per: d("1000000"), label: "".into() });
        assert_eq!(parse_unit("1 MB"), Unit { per: d("1"), label: "MB".into() });
        assert_eq!(parse_unit("1"), Unit { per: d("1"), label: "".into() });
        assert_eq!(parse_unit("1/Hour"), Unit { per: d("1"), label: "Hour".into() });
        assert_eq!(parse_unit("0"), Unit { per: d("1"), label: "".into() });
        assert_eq!(parse_unit("0 Hours"), Unit { per: d("1"), label: "Hours".into() });
        assert_eq!(parse_unit("1Month"), Unit { per: d("1"), label: "Month".into() });
        assert_eq!(parse_unit("1MB"), Unit { per: d("1"), label: "MB".into() });
    }
}
