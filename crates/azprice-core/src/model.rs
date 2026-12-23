//! An estimate: the design manifest the importer builds and the user edits.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub fn default_hours() -> Decimal {
    Decimal::from(crate::HOURS_PER_MONTH)
}

fn default_quantity() -> u32 {
    1
}

fn default_commitment() -> String {
    "payg".into()
}

fn default_status() -> String {
    "known".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnRef {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    pub id: String,
    pub name: String,
    /// A kind id from [`crate::rules::catalog`], for example `vm`, `firewall`, `custom`.
    pub kind: String,
    #[serde(default)]
    pub environment: String,
    /// armRegionName, for example `eastus2`.
    #[serde(default)]
    pub region: String,
    #[serde(default = "default_quantity")]
    pub quantity: u32,
    /// Hours a month it runs. 730 is always on.
    #[serde(default = "default_hours")]
    pub hours: Decimal,
    /// payg, ri-1y, ri-3y, sp-1y, sp-3y (compute only).
    #[serde(default = "default_commitment")]
    pub commitment: String,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    /// Network placement, for the diagram.
    #[serde(default)]
    pub vnet: String,
    #[serde(default)]
    pub subnet: String,
    #[serde(default)]
    pub connects_to: Vec<String>,
    /// known, assumed, needs-input.
    #[serde(default = "default_status")]
    pub status: String,
    /// Where in the design this came from.
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub learn_refs: Vec<LearnRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub resource_id: String,
    #[serde(default)]
    pub answer: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub source_document: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub resources: Vec<Resource>,
    #[serde(default)]
    pub questions: Vec<Question>,
}
