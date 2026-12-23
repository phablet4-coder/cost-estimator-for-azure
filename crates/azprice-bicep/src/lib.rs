//! Bicep builder.
//!
//! Everything here is deterministic: the same estimate and answers give the same values,
//! findings and header. No AI writes or approves anything in this crate.

pub mod confine;
pub mod fwrules;
pub mod generate;
pub mod header;
pub mod library;
pub mod net;
pub mod review;
pub mod routes;
pub mod rules;
pub mod values;

pub use fwrules::{starter_rules, StarterRules};
pub use generate::{generate, BicepFiles, AVM_MODULES, PHASE1_KINDS};
pub use header::{cost_header, fingerprint};
pub use library::{check_build, compile_folder_to_arm, compile_to_arm, export_files, find_cli, find_cli_in, is_stale, iso_utc, new_build, BicepBuild, BicepCli, BuildBody, BuildStatus, CheckStep};
pub use review::{apply_advice, mark_overruled, parse_advice, review_prompt, Advice, AdviceItem, LearnNote};
pub use routes::{first_usable_address, plan_routes, RoutePlan};
pub use rules::{check_rules, Finding, Severity};
pub use values::{defaults_for, questions_for, values_for, with_law_tiers, DeployValues, ResourceGroupPlan, SubnetPlan, VnetPlan, WizardQuestion};
