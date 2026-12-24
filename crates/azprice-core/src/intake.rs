//! AI-ready intake Markdown generator, deterministic `azprice-intake/v1` manifest importer,
//! and iterative follow-up `.md` generator for closing gaps with any external AI tool.

use crate::model::{default_hours, Estimate, Question, Resource};
use crate::rules::{catalog, expand, kind_def};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

pub const INTAKE_SCHEMA: &str = "azprice-intake/v1";

/// Privacy rules printed in every intake file the app generates (starter and follow-up): the file
/// and the user's answers go to an outside AI service.
pub const PRIVACY_RULES: &str = "## Privacy rules (strict)\n\nThis file and the answers you give are sent to an outside AI service. Never include, and never ask for:\n- passwords, API keys, certificates, connection strings, or tenant or subscription IDs;\n- real people's names, or any student or staff data;\n- real device or server names, serial numbers, or real public IP addresses.\n\nUse generic names (for example `app-vm-01`) and private address ranges (for example `10.10.0.0/16`).\n\n";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct IntakeOptions {
    #[serde(default)]
    pub project_name: String,
    /// e.g. "test-to-azure", "new-landing-zone", "modernize"
    #[serde(default)]
    pub scenario: String,
    #[serde(default)]
    pub environments: Vec<String>,
    #[serde(default)]
    pub primary_region: String,
    #[serde(default)]
    pub secondary_region: String,
    /// Optional category filter (e.g. ["Compute", "Networking", "Data", "Storage", "Security", "Monitoring"]).
    #[serde(default)]
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct IntakeGap {
    pub resource_id: String,
    pub resource_name: String,
    pub kind: String,
    pub source: String,
    pub message: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub learn_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntakeImportResult {
    pub estimate: Estimate,
    pub gaps: Vec<IntakeGap>,
    pub warnings: Vec<String>,
}

fn format_param_summary(kind: &crate::rules::KindDef) -> String {
    if kind.params.is_empty() {
        return "none".into();
    }
    kind.params
        .iter()
        .map(|p| {
            let req = if p.required { "*" } else { "" };
            if !p.options.is_empty() {
                let opts: Vec<&str> = p.options.iter().copied().filter(|o| !o.is_empty()).collect();
                format!("`{}{}` [{}]", p.key, req, opts.join(" | "))
            } else if !p.default.is_empty() {
                format!("`{}{}` ({}, default `{}`)", p.key, req, p.kind, p.default)
            } else {
                format!("`{}{}` ({})", p.key, req, p.kind)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Generates a self-contained Markdown intake guide that a user can hand to ANY external AI tool
/// (ChatGPT, Claude, Copilot, Gemini, or a local model) to interview them about their existing
/// environment and output a compatible `azprice-intake/v1` manifest.
pub fn generate_starter_intake(opts: &IntakeOptions) -> String {
    let project = if opts.project_name.trim().is_empty() { "Azure Migration Estimate" } else { opts.project_name.trim() };
    let envs = if opts.environments.is_empty() {
        vec!["Prod".to_string(), "Nonprod".to_string()]
    } else {
        opts.environments.iter().map(|e| e.trim().to_string()).filter(|e| !e.is_empty()).collect()
    };
    let primary = if opts.primary_region.trim().is_empty() { "eastus2" } else { opts.primary_region.trim() };
    let secondary = opts.secondary_region.trim();
    let scenario_label = match opts.scenario.as_str() {
        "new-landing-zone" => "New Azure Landing Zone",
        "modernize" => "Application Modernization to Azure",
        _ => "Test / On-Premises Environment Migration to Azure",
    };

    let mut out = String::new();
    out.push_str(&format!("# Azure Pricing & Architecture Intake: {project}\n\n"));
    out.push_str(&format!("Standard intake template for the Cost Estimator for Azure (`{INTAKE_SCHEMA}`). Give this whole file to an AI assistant (ChatGPT, Claude, Copilot, Gemini or a local model), answer its questions, then load the file it gives back on the app's **Import Design** page. The app reads it with no AI and no API key.\n\n"));

    out.push_str(PRIVACY_RULES);

    out.push_str("## Instructions for Your AI Assistant\n\n");
    out.push_str(&format!(
        "You are helping the user plan a **{scenario_label}**. Act as a senior Azure architect: be direct, and if a choice is a bad idea or overpriced, say so and explain why. Your output is a structured configuration that the **Cost Estimator for Azure** desktop app imports (`{INTAKE_SCHEMA}`).\n\n"
    ));
    out.push_str("Follow these rules strictly:\n");
    out.push_str("1. **Interview first, never guess.** Ask in small batches (a few questions at a time), not one long list. Use the discovery questions below. Propose a design, let the user react, then write the output.\n");
    out.push_str("2. **Never invent prices, totals or usage.** Only give resources, SKUs, sizes, counts, hours and network placement. The app prices every meter from the official Azure Retail Prices API. Never make up usage figures (GB, operations, queries, emails).\n");
    out.push_str("3. **Mark unknowns honestly.** If the user doesn't know a required value, leave that parameter out, set `\"status\": \"needs-input\"` and add an entry to `\"questions\"`. The app turns these into questions, and its follow-up `.md` sends only the open ones back to you.\n");
    out.push_str("4. **Use exact IDs and values.** Use only the `kind` IDs, parameter keys and option values in the Supported Resource Kinds table, spelled exactly as shown. Use current Azure SKU names (for example `Standard_D4s_v5`); never retired or classic SKUs.\n");
    out.push_str("5. **Nothing silently dropped.** If the design needs a service that is not in the table (for example App Service, AKS, Azure Files, Application Gateway, PostgreSQL, Redis), list it under **Not priced by the tool** and add it to `\"unmapped\"` with a short reason.\n");
    out.push_str("6. **Always include network placement for diagrams and Bicep.** Define `vnet` resources with `addressSpace` (CIDR), link peered VNets through `connectsTo` (VNet ids), and set `vnet` (the VNet's name) and `subnet` on every VM, scale set, firewall, Bastion, VPN gateway, NAT gateway and private endpoint.\n");
    out.push_str("7. **Don't write Bicep or ARM templates.** The app generates Bicep from the estimate.\n");
    out.push_str(&format!("8. **Target environments:** {}. **Primary region:** `{primary}`", envs.join(", ")));
    if !secondary.is_empty() {
        out.push_str(&format!(". **Secondary / DR region:** `{secondary}`"));
    }
    out.push_str(" (change these if the user says otherwise; use Azure region IDs such as `eastus2`).\n\n");

    out.push_str("## Discovery Questions to Ask the User\n\n");
    out.push_str("- **Scope:** Environments (for example Prod and Nonprod), Azure regions, and whether a secondary or disaster-recovery region is needed.\n");
    out.push_str("- **Workloads & Compute:** What servers, apps, or services are needed? Windows or Linux? Approximate vCPUs, RAM, OS/data disk sizes. Which run 24/7, and which can shut down after business hours (for example 220 hours a month instead of 730)?\n");
    out.push_str("- **Databases & Storage:** Any SQL databases (size in GB, vCores, zone redundancy, backup retention) or blob storage (GB, Hot or Cool, LRS/ZRS/GRS/GZRS redundancy)?\n");
    out.push_str("- **Connectivity:** How does on-premises connect (site-to-site VPN, point-to-site VPN for staff, none)? On-premises address ranges? Hub-and-spoke VNets?\n");
    out.push_str("- **Security:** Azure Firewall (Basic/Standard/Premium), Bastion for admin access, Front Door with WAF, private endpoints, DDoS protection, Defender for Cloud plans, Key Vault.\n");
    out.push_str("- **Operations:** Log Analytics GB ingested a month and retention days, VM backups, and internet data out (GB a month).\n");
    out.push_str("- **Commitments:** For VMs that run steadily, would the user commit to a 1- or 3-year reservation or savings plan?\n\n");

    out.push_str("## Field Reference\n\n");
    out.push_str("| Field | Meaning |\n| --- | --- |\n");
    out.push_str("| `id` | Short unique id, lowercase with hyphens (for example `prod-web-vm`). |\n");
    out.push_str("| `name` | Display name. Generic, never a real server name. |\n");
    out.push_str("| `kind` | One of the Kind IDs below. |\n");
    out.push_str("| `environment` | For example `Prod` or `Nonprod`. |\n");
    out.push_str("| `region` | Azure region ID, for example `eastus2`. |\n");
    out.push_str("| `quantity` | How many identical units (whole number, 1 or more). |\n");
    out.push_str("| `hours` | Hours a month it runs, 1 to 744. 730 is always on. Only for kinds billed by the hour. |\n");
    out.push_str("| `commitment` | `payg`, `ri-1y`, `ri-3y` (reservations), `sp-1y` or `sp-3y` (savings plans). VMs and scale sets only; everything else `payg`. |\n");
    out.push_str("| `params` | Settings from the Parameters column. Leave out what is unknown. |\n");
    out.push_str("| `vnet`, `subnet` | Where the resource sits: the VNet's `name` and the subnet name. |\n");
    out.push_str("| `connectsTo` | Ids of resources this connects to (VNet peerings, private endpoint targets). |\n");
    out.push_str("| `status` | `known`, or `needs-input` when something required is missing. |\n");
    out.push_str("| `notes` | Short free text: assumptions, reasons. |\n\n");

    out.push_str("## Supported Resource Kinds (Generated Live from App Catalog)\n\n");
    out.push_str("Parameters marked with `*` are required for pricing. Use exact `kind` IDs and option values.\n\n");
    out.push_str("| Kind ID | Category | Label | Parameters |\n");
    out.push_str("| --- | --- | --- | --- |\n");
    let filter_cats: HashSet<String> = opts.categories.iter().map(|c| c.to_ascii_lowercase()).collect();
    for k in catalog() {
        if !filter_cats.is_empty() && !filter_cats.contains(&k.category.to_ascii_lowercase()) && k.id != "vnet" {
            continue;
        }
        out.push_str(&format!("| `{}` | {} | {} | {} |\n", k.id, k.category, k.label, format_param_summary(&k)));
    }
    out.push('\n');

    out.push_str("## Required Output Format\n\n");
    out.push_str("When the design is agreed, output one Markdown file with these sections, in this order:\n");
    out.push_str("1. **Summary:** a few lines on the architecture.\n");
    out.push_str("2. **Design decisions:** what you chose and why, and the cheaper or pricier options the user passed on.\n");
    out.push_str("3. **Not priced by the tool:** services the design needs that are not in the table (or \"None\").\n");
    out.push_str("4. **Open questions:** everything still unknown (also in `questions`).\n");
    out.push_str("5. **One** fenced `json` code block in this exact schema. Questions use `{ \"resourceId\": \"...\", \"text\": \"...\" }`; unmapped items use `{ \"name\": \"...\", \"reason\": \"...\" }`.\n\n");
    out.push_str("The user saves the whole answer as a `.md` file and opens it on the app's **Import Design** page.\n\n");
    out.push_str("```json\n");
    out.push_str(&format!(
        r#"{{
  "schema": "{INTAKE_SCHEMA}",
  "name": "{project}",
  "description": "Short summary of the architecture",
  "environments": {:?},
  "primaryRegion": "{primary}",
  "resources": [
    {{
      "id": "prod-hub-vnet",
      "name": "Prod Hub VNet",
      "kind": "vnet",
      "environment": "{}",
      "region": "{primary}",
      "quantity": 1,
      "hours": 730,
      "commitment": "payg",
      "params": {{ "addressSpace": "10.10.0.0/16" }},
      "vnet": "",
      "subnet": "",
      "connectsTo": ["prod-app-vnet"],
      "status": "known",
      "notes": ""
    }},
    {{
      "id": "prod-app-vnet",
      "name": "Prod App Spoke VNet",
      "kind": "vnet",
      "environment": "{}",
      "region": "{primary}",
      "quantity": 1,
      "hours": 730,
      "commitment": "payg",
      "params": {{ "addressSpace": "10.11.0.0/16" }},
      "vnet": "",
      "subnet": "",
      "connectsTo": [],
      "status": "known",
      "notes": ""
    }},
    {{
      "id": "prod-web-vm",
      "name": "Prod Web Server",
      "kind": "vm",
      "environment": "{}",
      "region": "{primary}",
      "quantity": 2,
      "hours": 730,
      "commitment": "payg",
      "params": {{ "sku": "Standard_D2s_v5", "os": "linux", "osDisk": "P10", "osDiskRedundancy": "LRS" }},
      "vnet": "Prod App Spoke VNet",
      "subnet": "snet-app",
      "connectsTo": [],
      "status": "known",
      "notes": ""
    }}
  ],
  "questions": [],
  "unmapped": []
}}"#,
        envs,
        envs.first().map(String::as_str).unwrap_or("Prod"),
        envs.first().map(String::as_str).unwrap_or("Prod"),
        envs.first().map(String::as_str).unwrap_or("Prod"),
    ));
    out.push_str("\n```\n");
    out
}

/// Extracts the JSON manifest from raw JSON or a Markdown document containing a fenced JSON block.
pub fn extract_intake_json(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed.starts_with('{') && trimmed.contains(INTAKE_SCHEMA) {
        return Some(trimmed);
    }
    // Scan ```json ... ``` or ``` ... ``` blocks and pick the one containing the schema marker.
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        let after_fence = &rest[start + 3..];
        let Some(nl) = after_fence.find('\n') else {
            break;
        };
        let body = &after_fence[nl + 1..];
        let Some(end) = body.find("```") else {
            break;
        };
        let block = body[..end].trim();
        if block.starts_with('{') && block.contains(INTAKE_SCHEMA) {
            return Some(block);
        }
        rest = &body[end + 3..];
    }
    None
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIntake {
    #[serde(default)]
    schema: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    primary_region: String,
    #[serde(default)]
    resources: Vec<RawIntakeResource>,
    #[serde(default)]
    questions: Vec<RawIntakeQuestion>,
    #[serde(default)]
    unmapped: Vec<RawUnmapped>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIntakeResource {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    environment: String,
    #[serde(default)]
    region: String,
    #[serde(default)]
    quantity: Option<Value>,
    #[serde(default)]
    hours: Option<Value>,
    #[serde(default)]
    commitment: String,
    #[serde(default)]
    params: BTreeMap<String, Value>,
    #[serde(default)]
    vnet: String,
    #[serde(default)]
    subnet: String,
    #[serde(default)]
    connects_to: Vec<String>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    notes: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIntakeQuestion {
    #[serde(default)]
    resource_id: String,
    #[serde(default)]
    resource_name: String,
    #[serde(default)]
    text: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawUnmapped {
    #[serde(default)]
    name: String,
    #[serde(default)]
    reason: String,
}

fn val_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn parse_u32_val(v: Option<&Value>, default: u32) -> u32 {
    v.map(val_str)
        .and_then(|s| s.parse::<Decimal>().ok())
        .and_then(|d| d.round().to_string().parse::<u32>().ok())
        .map(|n| n.max(1))
        .unwrap_or(default)
}

fn parse_decimal_val(v: Option<&Value>, default: Decimal) -> Decimal {
    v.map(val_str).and_then(|s| s.parse::<Decimal>().ok()).filter(|d| *d >= Decimal::ZERO).unwrap_or(default)
}

const VALID_COMMITMENTS: [&str; 5] = ["payg", "ri-1y", "ri-3y", "sp-1y", "sp-3y"];

/// Validates an estimate against pricing rules (`expand`) AND strict schema checks (unknown/misspelled
/// parameter keys, omitted required parameters, invalid select options, commitment, and hours).
pub fn pricing_gaps(est: &Estimate) -> Vec<IntakeGap> {
    let mut gaps = Vec::new();
    for r in &est.resources {
        let def = kind_def(&r.kind);
        let hint = def.as_ref().map(|k| format!("Parameters: {}", format_param_summary(k))).unwrap_or_default();
        let learn_url = r.learn_refs.first().map(|l| l.url.clone()).unwrap_or_default();

        // Commitment and hours validation.
        if !VALID_COMMITMENTS.contains(&r.commitment.as_str()) {
            gaps.push(IntakeGap {
                resource_id: r.id.clone(),
                resource_name: r.name.clone(),
                kind: r.kind.clone(),
                source: "intake-schema".into(),
                message: format!("Invalid commitment '{}'; expected one of: {}.", r.commitment, VALID_COMMITMENTS.join(", ")),
                hint: hint.clone(),
                learn_url: learn_url.clone(),
            });
        }
        if r.hours <= Decimal::ZERO || r.hours > Decimal::from(744) {
            gaps.push(IntakeGap {
                resource_id: r.id.clone(),
                resource_name: r.name.clone(),
                kind: r.kind.clone(),
                source: "intake-schema".into(),
                message: format!("Invalid hours '{}'; expected a number between 1 and 744.", r.hours),
                hint: hint.clone(),
                learn_url: learn_url.clone(),
            });
        }

        if let Some(ref k) = def {
            // Check unknown / misspelled param keys.
            for key in r.params.keys() {
                if !k.params.iter().any(|p| p.key == key) {
                    gaps.push(IntakeGap {
                        resource_id: r.id.clone(),
                        resource_name: r.name.clone(),
                        kind: r.kind.clone(),
                        source: "intake-schema".into(),
                        message: format!("Unknown parameter '{key}' for kind '{}'.", r.kind),
                        hint: hint.clone(),
                        learn_url: learn_url.clone(),
                    });
                }
            }
            // Check required params explicitly provided (never silently fall back to catalog defaults)
            // and validate select options.
            for p in &k.params {
                let val = r.params.get(p.key).map(|s| s.trim()).unwrap_or("");
                if p.required && val.is_empty() {
                    gaps.push(IntakeGap {
                        resource_id: r.id.clone(),
                        resource_name: r.name.clone(),
                        kind: r.kind.clone(),
                        source: "intake-schema".into(),
                        message: format!("Missing required parameter '{}' ({}).", p.key, p.label),
                        hint: hint.clone(),
                        learn_url: learn_url.clone(),
                    });
                } else if !val.is_empty() && p.kind == "select" && !p.options.is_empty() {
                    if !p.options.iter().any(|o| !o.is_empty() && o.eq_ignore_ascii_case(val)) {
                        let allowed: Vec<&str> = p.options.iter().copied().filter(|o| !o.is_empty()).collect();
                        gaps.push(IntakeGap {
                            resource_id: r.id.clone(),
                            resource_name: r.name.clone(),
                            kind: r.kind.clone(),
                            source: "intake-schema".into(),
                            message: format!("Invalid value '{val}' for '{}'; expected one of: {}.", p.key, allowed.join(", ")),
                            hint: hint.clone(),
                            learn_url: learn_url.clone(),
                        });
                    }
                }
            }
        }

        if let Err(e) = expand(r) {
            let msg = e.to_string();
            if !gaps.iter().any(|g| g.resource_id == r.id && g.message == msg) {
                gaps.push(IntakeGap {
                    resource_id: r.id.clone(),
                    resource_name: r.name.clone(),
                    kind: r.kind.clone(),
                    source: "pricing".into(),
                    message: msg,
                    hint,
                    learn_url,
                });
            }
        }
    }
    for q in &est.questions {
        if q.answer.trim().is_empty() && !q.text.trim().is_empty() {
            let r = est.resources.iter().find(|r| r.id == q.resource_id);
            let already = gaps.iter().any(|g| g.resource_id == q.resource_id && g.message == q.text);
            if !already {
                gaps.push(IntakeGap {
                    resource_id: q.resource_id.clone(),
                    resource_name: r.map(|x| x.name.clone()).unwrap_or_else(|| "General".into()),
                    kind: r.map(|x| x.kind.clone()).unwrap_or_default(),
                    source: "question".into(),
                    message: q.text.clone(),
                    hint: r.and_then(|x| kind_def(&x.kind)).map(|k| format!("Parameters: {}", format_param_summary(&k))).unwrap_or_default(),
                    learn_url: r.and_then(|x| x.learn_refs.first()).map(|l| l.url.clone()).unwrap_or_default(),
                });
            }
        }
    }
    gaps
}

/// Deterministically imports an `azprice-intake/v1` JSON or Markdown document into an `Estimate`
/// and reports every pricing/completeness gap.
pub fn parse_intake_markdown(text: &str, id_seed: &str) -> Result<IntakeImportResult, String> {
    let json_text = extract_intake_json(text)
        .ok_or_else(|| format!("No '{INTAKE_SCHEMA}' JSON block was found in this document."))?;
    let raw: RawIntake = serde_json::from_str(json_text).map_err(|e| format!("Invalid intake JSON: {e}"))?;
    if raw.schema != INTAKE_SCHEMA {
        return Err(format!("Unsupported intake schema '{}'; expected '{INTAKE_SCHEMA}'.", raw.schema));
    }

    let known_kinds: HashSet<&'static str> = catalog().into_iter().map(|k| k.id).collect();
    let default_region = raw.primary_region.trim().to_ascii_lowercase().replace(' ', "");
    let mut resources = Vec::new();
    let mut warnings = Vec::new();
    let mut used_ids = HashSet::new();

    for (idx, r) in raw.resources.into_iter().enumerate() {
        let mut kind = r.kind.trim().to_ascii_lowercase();
        let mut notes = r.notes.trim().to_string();
        if !known_kinds.contains(kind.as_str()) {
            warnings.push(format!("Resource '{}' used unknown kind '{kind}'; imported as a note.", r.name));
            notes = format!("Unrecognized kind '{kind}' (no pricing rule). {notes}").trim().to_string();
            kind = "note".into();
        }
        let mut id = r.id.trim().to_string();
        if id.is_empty() || !used_ids.insert(id.clone()) {
            id = format!("{id_seed}-r{idx}");
            used_ids.insert(id.clone());
        }
        let region = {
            let reg = r.region.trim().to_ascii_lowercase().replace(' ', "");
            if reg.is_empty() { default_region.clone() } else { reg }
        };
        let status = match r.status.trim() {
            "known" | "assumed" | "needs-input" => r.status.trim().to_string(),
            _ => "known".into(),
        };
        let mut params: BTreeMap<String, String> = r
            .params
            .iter()
            .map(|(k, v)| (k.trim().to_string(), val_str(v)))
            .filter(|(k, v)| !k.is_empty() && !v.is_empty())
            .collect();
        // Normalize select-option casing to the catalog's exact spelling (e.g. "premium" -> "Premium")
        // so case-sensitive pricing rules always match cleanly.
        if let Some(def) = kind_def(&kind) {
            for p in &def.params {
                if p.kind == "select" && !p.options.is_empty() {
                    if let Some(cur) = params.get_mut(p.key) {
                        if let Some(&canon) = p.options.iter().find(|o| !o.is_empty() && o.eq_ignore_ascii_case(cur)) {
                            *cur = canon.to_string();
                        }
                    }
                }
            }
        }
        resources.push(Resource {
            id,
            name: if r.name.trim().is_empty() { format!("Resource {}", idx + 1) } else { r.name.trim().to_string() },
            kind,
            environment: r.environment.trim().to_string(),
            region,
            quantity: parse_u32_val(r.quantity.as_ref(), 1),
            hours: parse_decimal_val(r.hours.as_ref(), default_hours()),
            commitment: if r.commitment.trim().is_empty() { "payg".into() } else { r.commitment.trim().to_string() },
            params,
            vnet: r.vnet.trim().to_string(),
            subnet: r.subnet.trim().to_string(),
            connects_to: r.connects_to.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            status,
            source: if r.source.trim().is_empty() { "AI Intake".into() } else { r.source.trim().to_string() },
            notes,
            learn_refs: vec![],
        });
    }

    // Add unmapped services as note resources so they remain visible and tracked.
    for (idx, u) in raw.unmapped.into_iter().enumerate() {
        if u.name.trim().is_empty() {
            continue;
        }
        let id = format!("{id_seed}-unmapped-{idx}");
        resources.push(Resource {
            id,
            name: u.name.trim().to_string(),
            kind: "note".into(),
            environment: String::new(),
            region: default_region.clone(),
            quantity: 1,
            hours: default_hours(),
            commitment: "payg".into(),
            params: BTreeMap::new(),
            vnet: String::new(),
            subnet: String::new(),
            connects_to: vec![],
            status: "needs-input".into(),
            source: "AI Intake (unmapped)".into(),
            notes: if u.reason.trim().is_empty() { "Not in the pricing catalog yet; model as a custom meter if billable.".into() } else { u.reason.trim().to_string() },
            learn_refs: vec![],
        });
    }

    // Resolve `connectsTo` entries by ID or case-insensitive resource name.
    let by_id: HashSet<String> = resources.iter().map(|r| r.id.clone()).collect();
    let by_name: HashMap<String, String> = resources.iter().map(|r| (r.name.to_ascii_lowercase(), r.id.clone())).collect();
    for r in &mut resources {
        r.connects_to = r
            .connects_to
            .iter()
            .filter_map(|target| {
                if by_id.contains(target) {
                    Some(target.clone())
                } else {
                    by_name.get(&target.to_ascii_lowercase()).cloned()
                }
            })
            .collect();
    }

    let questions: Vec<Question> = raw
        .questions
        .into_iter()
        .filter(|q| !q.text.trim().is_empty())
        .enumerate()
        .map(|(i, q)| {
            let rid = if !q.resource_id.trim().is_empty() && by_id.contains(q.resource_id.trim()) {
                q.resource_id.trim().to_string()
            } else {
                by_name.get(&q.resource_name.trim().to_ascii_lowercase()).cloned().unwrap_or_default()
            };
            Question { id: format!("{id_seed}-q{i}"), text: q.text.trim().to_string(), resource_id: rid, answer: String::new() }
        })
        .collect();

    // Run deterministic pricing & schema validation and mark any incomplete/invalid resource as needs-input.
    let mut estimate = Estimate {
        id: id_seed.to_string(),
        name: if raw.name.trim().is_empty() { "Imported Intake".into() } else { raw.name.trim().to_string() },
        description: raw.description.trim().to_string(),
        source_document: format!("{INTAKE_SCHEMA} manifest"),
        created_at: String::new(),
        updated_at: String::new(),
        resources,
        questions,
    };
    let gaps = pricing_gaps(&estimate);
    for g in &gaps {
        if let Some(r) = estimate.resources.iter_mut().find(|r| r.id == g.resource_id) {
            r.status = "needs-input".into();
        }
        if g.source != "question" && !estimate.questions.iter().any(|q| q.resource_id == g.resource_id && q.text.contains(&g.message)) {
            estimate.questions.push(Question {
                id: format!("{}-gap-{}", g.resource_id, estimate.questions.len()),
                text: format!("{}: {}", g.resource_name, g.message),
                resource_id: g.resource_id.clone(),
                answer: String::new(),
            });
        }
    }
    Ok(IntakeImportResult { estimate, gaps, warnings })
}

/// Imported text as one line without code marks, so it cannot add instructions of its own to a
/// file that an AI reads.
fn one_line(s: &str) -> String {
    s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ").replace('`', "'")
}

/// Generates a follow-up `.md` file that locks in already-accepted resources and asks the user's
/// external AI to resolve only the remaining pricing, question, and Bicep/network gaps.
pub fn generate_followup_intake(est: &Estimate, extra_gaps: &[IntakeGap]) -> String {
    let mut all_gaps = pricing_gaps(est);
    for g in extra_gaps {
        if !all_gaps.iter().any(|x| x.resource_id == g.resource_id && x.message == g.message) {
            all_gaps.push(g.clone());
        }
    }

    let mut out = String::new();
    out.push_str(&format!("# Follow-Up Azure Intake: {}\n\n", one_line(&est.name)));
    out.push_str(PRIVACY_RULES);
    out.push_str("## Instructions for Your AI Assistant\n\n");
    out.push_str(&format!(
        "The user imported a draft configuration into the **Cost Estimator for Azure** (`{INTAKE_SCHEMA}`). **{} resource(s)** are already loaded, and **{} open gap(s)** remain before the estimate and Bicep configuration are complete.\n\n",
        est.resources.len(),
        all_gaps.len()
    ));
    out.push_str("1. **Keep all existing valid resources intact** (preserve their `id`, `name`, `kind`, and valid `params`).\n");
    out.push_str("2. **Ask the user ONLY the open items listed below** in plain English. Suggest sensible defaults where helpful, and explain tradeoffs briefly.\n");
    out.push_str("3. **Output the complete updated `azprice-intake/v1` JSON block** with the answers filled in (changing fixed resources' `status` to `\"known\"` and removing answered entries from `\"questions\"`).\n\n");

    out.push_str("## Open Items to Resolve\n\n");
    if all_gaps.is_empty() {
        out.push_str("_No open gaps were found! This configuration is ready for pricing, diagrams, and Bicep generation._\n\n");
    } else {
        for (i, g) in all_gaps.iter().enumerate() {
            let target = if g.resource_id.is_empty() {
                one_line(&g.resource_name)
            } else {
                let kind = if g.kind.is_empty() { String::new() } else { format!(", kind `{}`", one_line(&g.kind)) };
                format!("{} (`{}`{kind})", one_line(&g.resource_name), one_line(&g.resource_id))
            };
            out.push_str(&format!("{}. **{}** [{}]: {}\n", i + 1, target, g.source, one_line(&g.message)));
            if !g.hint.is_empty() {
                out.push_str(&format!("   - Valid schema: {}\n", g.hint));
            }
            if !g.learn_url.is_empty() {
                out.push_str(&format!("   - Reference: {}\n", one_line(&g.learn_url)));
            }
        }
        out.push('\n');
    }

    // Embed the current manifest so the external AI can update it cleanly without losing state.
    let envs: Vec<String> = {
        let mut s: Vec<String> = est.resources.iter().map(|r| r.environment.clone()).filter(|e| !e.is_empty()).collect();
        s.sort();
        s.dedup();
        s
    };
    let primary_region = est.resources.iter().find(|r| !r.region.is_empty()).map(|r| r.region.clone()).unwrap_or_default();
    let manifest = serde_json::json!({
        "schema": INTAKE_SCHEMA,
        "name": est.name,
        "description": est.description,
        "environments": envs,
        "primaryRegion": primary_region,
        "resources": est.resources,
        "questions": est.questions.iter().filter(|q| q.answer.trim().is_empty()).map(|q| serde_json::json!({
            "resourceId": q.resource_id,
            "text": q.text
        })).collect::<Vec<_>>(),
        "unmapped": []
    });

    out.push_str("## Current Configuration (Preserve Accepted Resources)\n\n");
    out.push_str("```json\n");
    // Backticks occur only inside JSON strings, so this keeps the same data and cannot end the block.
    out.push_str(&serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".into()).replace("```", "\\u0060\\u0060\\u0060"));
    out.push_str("\n```\n");
    out
}
