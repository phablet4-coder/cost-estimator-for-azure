//! Money math. Decimal only.

use crate::price::PriceRow;
use crate::unit::parse_unit;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// How compute is bought.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Commitment {
    Payg,
    #[serde(rename = "ri-1y")]
    Ri1y,
    #[serde(rename = "ri-3y")]
    Ri3y,
    #[serde(rename = "sp-1y")]
    Sp1y,
    #[serde(rename = "sp-3y")]
    Sp3y,
}

impl Commitment {
    pub fn parse(s: &str) -> Commitment {
        match s {
            "ri-1y" => Commitment::Ri1y,
            "ri-3y" => Commitment::Ri3y,
            "sp-1y" => Commitment::Sp1y,
            "sp-3y" => Commitment::Sp3y,
            _ => Commitment::Payg,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Commitment::Payg => "payg",
            Commitment::Ri1y => "ri-1y",
            Commitment::Ri3y => "ri-3y",
            Commitment::Sp1y => "sp-1y",
            Commitment::Sp3y => "sp-3y",
        }
    }
    /// The API's term text for reservations and savings plans.
    pub fn term(self) -> Option<&'static str> {
        match self {
            Commitment::Payg => None,
            Commitment::Ri1y | Commitment::Sp1y => Some("1 Year"),
            Commitment::Ri3y | Commitment::Sp3y => Some("3 Years"),
        }
    }
    pub fn months(self) -> Decimal {
        match self {
            Commitment::Ri1y | Commitment::Sp1y => Decimal::from(12),
            Commitment::Ri3y | Commitment::Sp3y => Decimal::from(36),
            Commitment::Payg => Decimal::ONE,
        }
    }
    pub fn is_reservation(self) -> bool {
        matches!(self, Commitment::Ri1y | Commitment::Ri3y)
    }
    pub fn is_savings_plan(self) -> bool {
        matches!(self, Commitment::Sp1y | Commitment::Sp3y)
    }
}

/// Graduated (tiered) cost for `usage` base units.
///
/// `tiers` are one meter's rows, lowest tier first. `tierMinimumUnits` and `unitPrice` are both
/// in the row's priced unit (for "10K" that is blocks of 10,000), so usage is divided by the
/// unit size first. Each tier prices only the units between its minimum and the next tier's.
pub fn graduated(tiers: &[PriceRow], usage: Decimal) -> Decimal {
    if tiers.is_empty() || usage <= Decimal::ZERO {
        return Decimal::ZERO;
    }
    let per = parse_unit(&tiers[0].unit_of_measure).per;
    let q = usage / per;
    let mut total = Decimal::ZERO;
    for (i, row) in tiers.iter().enumerate() {
        let lo = row.tier_minimum_units;
        if q <= lo {
            break;
        }
        let hi = tiers.get(i + 1).map(|n| n.tier_minimum_units);
        let top = match hi {
            Some(h) if q > h => h,
            _ => q,
        };
        total += (top - lo) * row.unit_price;
    }
    total
}

/// The savings plan hourly price on a pay-as-you-go row, if the API lists one for the term.
pub fn savings_plan_hourly(row: &PriceRow, c: Commitment) -> Option<Decimal> {
    let term = c.term()?;
    row.savings_plan.as_ref()?.iter().find(|s| s.term == term).map(|s| s.unit_price)
}

/// Monthly cost of a reservation row: the API's `unitPrice` is the price of the whole term,
/// even though `unitOfMeasure` says "1 Hour".
pub fn reservation_monthly(row: &PriceRow, c: Commitment) -> Decimal {
    row.unit_price / c.months()
}
