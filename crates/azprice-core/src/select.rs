//! Which price rows a cost line uses.
//!
//! Rules learned from the live API (see HANDOFF.md):
//! - Never filter on `isPrimaryMeterRegion eq true`: many meters (East US 2 data transfer,
//!   VPN Gateway, Bastion, Firewall) exist only as non-primary rows.
//! - Filter values are case-sensitive, so every name here is copied from real API rows.
//! - Spot, Low Priority and DevTest rows come back mixed in with normal prices.
//! - Several networking services are priced under the region `Global`, and Front Door and
//!   DNS under billing zones such as `Zone 1`; the rules set `price_region` for those.

use crate::price::PriceRow;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PriceType {
    Consumption,
    Reservation,
}

impl PriceType {
    pub fn api_name(self) -> &'static str {
        match self {
            PriceType::Consumption => "Consumption",
            PriceType::Reservation => "Reservation",
        }
    }
}

/// Identifies one meter (with all its tiers) in one price region.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeterSpec {
    pub service_name: String,
    /// `armRegionName` to query: a region such as `eastus2`, or `Global`, or `Zone 1`.
    pub price_region: String,
    pub product_name: Option<String>,
    pub sku_name: Option<String>,
    pub meter_name: Option<String>,
    pub arm_sku_name: Option<String>,
    pub price_type: PriceType,
    /// For reservations: "1 Year", "3 Years" (or "5 Years").
    pub reservation_term: Option<String>,
    /// Local filter: `Some(true)` keeps only products ending in " Windows", `Some(false)` drops them.
    pub windows: Option<bool>,
    /// Local filter: the meter name must contain this text.
    pub meter_contains: Option<String>,
}

impl MeterSpec {
    pub fn new(service: &str, region: &str) -> Self {
        MeterSpec {
            service_name: service.into(),
            price_region: region.into(),
            product_name: None,
            sku_name: None,
            meter_name: None,
            arm_sku_name: None,
            price_type: PriceType::Consumption,
            reservation_term: None,
            windows: None,
            meter_contains: None,
        }
    }
    pub fn product(mut self, v: &str) -> Self {
        self.product_name = Some(v.into());
        self
    }
    pub fn sku(mut self, v: &str) -> Self {
        self.sku_name = Some(v.into());
        self
    }
    pub fn meter(mut self, v: &str) -> Self {
        self.meter_name = Some(v.into());
        self
    }
    pub fn arm_sku(mut self, v: &str) -> Self {
        self.arm_sku_name = Some(v.into());
        self
    }
    pub fn windows(mut self, v: bool) -> Self {
        self.windows = Some(v);
        self
    }
    pub fn meter_contains(mut self, v: &str) -> Self {
        self.meter_contains = Some(v.into());
        self
    }
    pub fn reservation(mut self, term: &str) -> Self {
        self.price_type = PriceType::Reservation;
        self.reservation_term = Some(term.into());
        self
    }

    /// The OData `$filter` for this meter. Exact-match fields only; the local filters
    /// (`windows`, `meter_contains`, Spot/Low Priority) are applied by [`select_rows`].
    /// Rows for one filter are cached together, so two specs with the same filter share a fetch.
    pub fn odata_filter(&self) -> String {
        let mut parts = vec![
            format!("serviceName eq '{}'", esc(&self.service_name)),
            format!("armRegionName eq '{}'", esc(&self.price_region)),
            format!("type eq '{}'", self.price_type.api_name()),
        ];
        if let Some(v) = &self.arm_sku_name {
            parts.push(format!("armSkuName eq '{}'", esc(v)));
        }
        if let Some(v) = &self.product_name {
            parts.push(format!("productName eq '{}'", esc(v)));
        }
        if let Some(v) = &self.sku_name {
            parts.push(format!("skuName eq '{}'", esc(v)));
        }
        if let Some(v) = &self.meter_name {
            parts.push(format!("meterName eq '{}'", esc(v)));
        }
        parts.join(" and ")
    }

    /// Short text for error messages and the estimate's audit trail.
    pub fn describe(&self) -> String {
        let mut s = format!("{} / {}", self.service_name, self.price_region);
        for v in [&self.arm_sku_name, &self.product_name, &self.sku_name, &self.meter_name].into_iter().flatten() {
            s.push_str(" / ");
            s.push_str(v);
        }
        if let Some(t) = &self.reservation_term {
            s.push_str(&format!(" / reservation {t}"));
        }
        s
    }
}

fn esc(v: &str) -> String {
    v.replace('\'', "''")
}

/// Does a row match every field of the spec (exact fields and local filters)?
pub fn row_matches(spec: &MeterSpec, r: &PriceRow) -> bool {
    if !r.currency_code.is_empty() && !r.currency_code.eq_ignore_ascii_case("USD") {
        return false;
    }
    if r.service_name != spec.service_name || r.arm_region_name != spec.price_region {
        return false;
    }
    if r.price_type != spec.price_type.api_name() {
        return false;
    }
    let eq = |want: &Option<String>, have: &str| want.as_deref().is_none_or(|w| w == have);
    if !eq(&spec.arm_sku_name, &r.arm_sku_name)
        || !eq(&spec.product_name, &r.product_name)
        || !eq(&spec.sku_name, &r.sku_name)
        || !eq(&spec.meter_name, &r.meter_name)
    {
        return false;
    }
    if let Some(term) = &spec.reservation_term {
        if r.reservation_term.as_deref() != Some(term.as_str()) {
            return false;
        }
    }
    if let Some(w) = spec.windows {
        if r.product_name.ends_with(" Windows") != w {
            return false;
        }
    }
    if let Some(c) = &spec.meter_contains {
        if !r.meter_name.contains(c.as_str()) {
            return false;
        }
    }
    // Spot and Low Priority are separate SKUs of the same armSkuName: never the default price.
    if r.sku_name.contains(" Spot") || r.sku_name.contains(" Low Priority") {
        return false;
    }
    true
}

#[derive(Debug, Clone, PartialEq)]
pub enum SelectError {
    NotFound(String),
    Ambiguous(String),
    MixedUnits(String),
}

impl std::fmt::Display for SelectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SelectError::NotFound(s) => write!(f, "No price found for {s}"),
            SelectError::Ambiguous(s) => write!(f, "More than one price for {s}"),
            SelectError::MixedUnits(s) => write!(f, "Tiers use different units for {s}"),
        }
    }
}

/// The tiers of one meter, lowest tier first, one row per tier.
///
/// Within a tier: keep primary-region rows if there are any, then the latest effective date.
/// If prices still differ the result is `Ambiguous` rather than a guess.
pub fn select_rows(spec: &MeterSpec, rows: &[PriceRow]) -> Result<Vec<PriceRow>, SelectError> {
    let matching: Vec<&PriceRow> = rows.iter().filter(|r| row_matches(spec, r)).collect();
    if matching.is_empty() {
        return Err(SelectError::NotFound(spec.describe()));
    }
    let mut tiers: Vec<Decimal> = matching.iter().map(|r| r.tier_minimum_units).collect();
    tiers.sort();
    tiers.dedup();

    let mut out = Vec::new();
    for t in tiers {
        let mut group: Vec<&PriceRow> = matching.iter().copied().filter(|r| r.tier_minimum_units == t).collect();
        if group.iter().any(|r| r.is_primary_meter_region) {
            group.retain(|r| r.is_primary_meter_region);
        }
        let latest = group.iter().map(|r| r.effective_start_date.as_str()).max().unwrap_or("").to_string();
        group.retain(|r| r.effective_start_date == latest);
        let first = group[0];
        if group.iter().any(|r| r.unit_price != first.unit_price) {
            let prices: Vec<String> = group.iter().map(|r| r.unit_price.to_string()).collect();
            return Err(SelectError::Ambiguous(format!("{} (tier {t}: {})", spec.describe(), prices.join(", "))));
        }
        out.push(first.clone());
    }
    let unit = &out[0].unit_of_measure;
    if out.iter().any(|r| &r.unit_of_measure != unit) {
        return Err(SelectError::MixedUnits(spec.describe()));
    }
    // Ensure tiers do not silently stitch together rows from distinct meters.
    let first_meter = &out[0].meter_id;
    if !first_meter.is_empty() && out.iter().any(|r| !r.meter_id.is_empty() && &r.meter_id != first_meter) {
        return Err(SelectError::Ambiguous(format!("{} (tiers matched multiple meterIds)", spec.describe())));
    }
    Ok(out)
}
