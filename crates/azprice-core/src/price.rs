//! Rows from the Azure Retail Prices API (`api-version=2023-01-01-preview`).
//!
//! Prices arrive as JSON numbers. They are converted to `Decimal` through their shortest
//! decimal text (`0.152217` stays exactly `0.152217`), never through float arithmetic.

use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer, Serialize};
use std::str::FromStr;

/// The API version every query uses. Savings plan prices only come back from this version on.
pub const API_VERSION: &str = "2023-01-01-preview";
/// The API endpoint.
pub const API_ENDPOINT: &str = "https://prices.azure.com/api/retail/prices";

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavingsPlanPrice {
    #[serde(deserialize_with = "de_decimal")]
    pub unit_price: Decimal,
    #[serde(default)]
    pub term: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PriceRow {
    #[serde(default)]
    pub currency_code: String,
    #[serde(deserialize_with = "de_decimal", default)]
    pub tier_minimum_units: Decimal,
    #[serde(deserialize_with = "de_decimal")]
    pub unit_price: Decimal,
    #[serde(default)]
    pub arm_region_name: String,
    #[serde(default)]
    pub effective_start_date: String,
    #[serde(default)]
    pub meter_id: String,
    #[serde(default)]
    pub meter_name: String,
    #[serde(default)]
    pub product_name: String,
    #[serde(default)]
    pub sku_name: String,
    #[serde(default)]
    pub service_name: String,
    #[serde(default)]
    pub service_family: String,
    #[serde(default)]
    pub unit_of_measure: String,
    #[serde(rename = "type", default)]
    pub price_type: String,
    #[serde(default)]
    pub is_primary_meter_region: bool,
    #[serde(default)]
    pub arm_sku_name: String,
    #[serde(default)]
    pub reservation_term: Option<String>,
    #[serde(default)]
    pub savings_plan: Option<Vec<SavingsPlanPrice>>,
}

/// One page of the API response.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PricePage {
    #[serde(default)]
    pub items: Vec<PriceRow>,
    #[serde(default)]
    pub next_page_link: Option<String>,
}

/// Parse a JSON array of price rows (the cache format and the test fixtures).
pub fn parse_rows(json: &str) -> Result<Vec<PriceRow>, String> {
    serde_json::from_str(json).map_err(|e| format!("price rows: {e}"))
}

/// Parse one API response page.
pub fn parse_page(json: &str) -> Result<PricePage, String> {
    serde_json::from_str(json).map_err(|e| format!("price page: {e}"))
}

fn de_decimal<'de, D: Deserializer<'de>>(d: D) -> Result<Decimal, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let text = match &v {
        serde_json::Value::Number(n) => {
            // Shortest round-trip text of the number, so 0.152217 stays 0.152217.
            if let Some(f) = n.as_f64() {
                format!("{f}")
            } else {
                n.to_string()
            }
        }
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => "0".to_string(),
        other => return Err(serde::de::Error::custom(format!("not a number: {other}"))),
    };
    Decimal::from_str(&text)
        .or_else(|_| Decimal::from_scientific(&text))
        .map_err(|e| serde::de::Error::custom(format!("bad decimal {text}: {e}")))
}
