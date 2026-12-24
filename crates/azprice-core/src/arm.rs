//! Import an ARM template (or a Bicep file compiled to ARM) into an estimate draft, without an AI.
//!
//! Each resource type the pricing rules know becomes a resource of that kind, with the SKU, tier,
//! size and count read from the template. Values the template does not give (usage, a parameter
//! with no default, a location left to the resource group) are never guessed: the resource is
//! marked needs-input and a question says what to fill in. Types with no charge of their own
//! (NSGs, NICs, subnets, role assignments...) are left out and counted in a warning; other types
//! become a note.

use crate::armexpr::{text, Eval, Scope};
use crate::model::{Estimate, Question, Resource};
use crate::rules::{catalog, expand, RuleError};
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateImport {
    pub estimate: Estimate,
    pub warnings: Vec<String>,
}

/// Resource types with no charge of their own (lowercase; a trailing '/' matches every child type).
const NO_CHARGE: &[&str] = &[
    "microsoft.resources/resourcegroups",
    "microsoft.resources/deploymentscripts",
    "microsoft.network/networksecuritygroups",
    "microsoft.network/routetables",
    "microsoft.network/networkinterfaces",
    "microsoft.network/applicationsecuritygroups",
    "microsoft.network/virtualnetworks/subnets",
    "microsoft.network/localnetworkgateways",
    "microsoft.network/connections",
    "microsoft.network/firewallpolicies",
    "microsoft.network/firewallpolicies/",
    "microsoft.network/privateendpoints/",
    "microsoft.network/privatednszones/",
    "microsoft.network/dnszones/",
    "microsoft.network/dnsresolvers",
    "microsoft.network/dnsforwardingrulesets/",
    "microsoft.network/frontdoorwebapplicationfirewallpolicies",
    "microsoft.network/loadbalancers/",
    "microsoft.network/natgateways/",
    "microsoft.cdn/profiles/",
    "microsoft.compute/availabilitysets",
    "microsoft.compute/virtualmachines/extensions",
    "microsoft.compute/virtualmachinescalesets/extensions",
    "microsoft.managedidentity/",
    "microsoft.authorization/",
    "microsoft.insights/diagnosticsettings",
    "microsoft.insights/actiongroups",
    "microsoft.sql/servers",
    "microsoft.sql/servers/firewallrules",
    "microsoft.sql/servers/administrators",
    "microsoft.sql/servers/virtualnetworkrules",
    "microsoft.sql/servers/databases/",
    "microsoft.storage/storageaccounts/",
    "microsoft.keyvault/vaults/",
    "microsoft.operationalinsights/workspaces/",
    "microsoft.communication/emailservices/",
    "microsoft.communication/communicationservices",
    "microsoft.appconfiguration/configurationstores/",
    "microsoft.recoveryservices/vaults/",
];

fn no_charge(t: &str) -> bool {
    NO_CHARGE.iter().any(|n| if let Some(prefix) = n.strip_suffix('/') { t.starts_with(&format!("{prefix}/")) } else { t == *n })
}

/// One resource read from the template, before ids and questions.
struct Found {
    name: String,
    kind: String,
    region: Result<String, String>,
    environment: String,
    quantity: u32,
    params: BTreeMap<String, String>,
    /// Values the template did not give: (what, why). Each becomes a question.
    unresolved: Vec<(String, String)>,
    /// Questions the rules cannot raise themselves (a count the template cannot know).
    asks: Vec<String>,
    notes: Vec<String>,
    source: String,
    assumed: bool,
    /// Placement: the VNet and subnet names, from a subnet id in the resource (or its NIC's).
    vnet: String,
    subnet: String,
    /// Every resource id the resource's properties point at.
    refs: Vec<String>,
    /// Ids of resources this one connects to (a private endpoint's target, a peering's remote VNet).
    links: Vec<String>,
    /// For a child resource ("server/db"), the parent's name, so a link to the parent finds it.
    parent: String,
}

impl Found {
    fn new(name: String, kind: &str, region: Result<String, String>, environment: String, quantity: u32, source: String, assumed: bool) -> Found {
        Found {
            name,
            kind: kind.into(),
            region,
            environment,
            quantity,
            params: BTreeMap::new(),
            unresolved: vec![],
            asks: vec![],
            notes: vec![],
            source,
            assumed,
            vnet: String::new(),
            subnet: String::new(),
            refs: vec![],
            links: vec![],
            parent: String::new(),
        }
    }
}

struct Walk {
    found: Vec<Found>,
    skipped: BTreeMap<String, usize>,
    warnings: Vec<String>,
    /// NIC name (lowercase) -> (VNet, subnet), so a VM is placed through its NIC.
    nics: BTreeMap<String, (String, String)>,
}

/// The name after `/<ty>/` in a resource id (case ignored).
fn id_name(id: &str, ty: &str) -> Option<String> {
    let lower = id.to_ascii_lowercase();
    let key = format!("/{}/", ty.to_ascii_lowercase());
    let at = lower.find(&key)? + key.len();
    let name = id[at..].split('/').next()?;
    (!name.is_empty()).then(|| name.to_string())
}

fn subnet_of(id: &str) -> Option<(String, String)> {
    Some((id_name(id, "virtualNetworks")?, id_name(id, "subnets")?))
}

/// The last name in a resource id: `/providers/Microsoft.Sql/servers/sql1` -> `sql1`.
fn last_name(id: &str) -> Option<String> {
    let after = id.to_ascii_lowercase().rfind("/providers/")?;
    let segs: Vec<&str> = id[after + "/providers/".len()..].split('/').collect();
    (segs.len() >= 3).then(|| segs[segs.len() - 1].to_string())
}

/// Every resource id in `v`: each expression string is evaluated on its own, and one that cannot be
/// read is just skipped (placement is a convenience, never a price).
fn id_strings(v: &Value, sc: &Scope, out: &mut Vec<String>) {
    fn collect(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) if s.to_ascii_lowercase().contains("/providers/") && out.len() < 200 => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| collect(x, out)),
            Value::Object(o) => o.values().for_each(|x| collect(x, out)),
            _ => {}
        }
    }
    match v {
        Value::String(_) => {
            if let Ok(x) = sc.eval(v) {
                collect(&x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| id_strings(x, sc, out)),
        Value::Object(o) => o.values().for_each(|x| id_strings(x, sc, out)),
        _ => {}
    }
}

/// Values from an ARM parameters file (`{"parameters": {"x": {"value": ...}}}`, with or without the
/// deploymentParameters `$schema`). Values are literal. A Key Vault `reference` is not read: the
/// parameter stays unresolved, so anything priced from it becomes a question.
pub fn parameter_values(json: &str) -> Result<BTreeMap<String, Eval>, String> {
    let doc: Value = serde_json::from_str(json).map_err(|e| format!("The parameters file is not valid JSON: {e}"))?;
    let schema = doc.get("$schema").and_then(Value::as_str).unwrap_or_default().to_lowercase();
    if schema.contains("deploymenttemplate") {
        return Err("The parameters file is a template, not a parameters file.".into());
    }
    let params = doc.get("parameters").and_then(Value::as_object).ok_or("The parameters file has no \"parameters\" object.")?;
    Ok(params
        .iter()
        .map(|(k, v)| {
            let val = match (v.get("value"), v.get("reference")) {
                (Some(x), _) => Ok(x.clone()),
                (None, Some(_)) => Err(format!("parameter '{k}' is a Key Vault reference, which the importer does not read")),
                (None, None) => Err(format!("parameter '{k}' has no value in the parameters file")),
            };
            (k.to_lowercase(), val)
        })
        .collect())
}

/// Reads `json` (an ARM template) into an estimate draft. `params_json` is an optional parameters
/// file whose values win over the template's defaults. `region` fills `resourceGroup().location`.
pub fn import_template(name: &str, json: &str, params_json: Option<&str>, region: &str, id_seed: &str) -> Result<TemplateImport, String> {
    let tpl: Value = serde_json::from_str(json).map_err(|e| format!("This is not a valid ARM template (JSON): {e}"))?;
    let schema = tpl.get("$schema").and_then(Value::as_str).unwrap_or_default().to_lowercase();
    if !schema.contains("deploymenttemplate") || tpl.get("resources").is_none() {
        return Err("This JSON is not an ARM deployment template (no deploymentTemplate $schema or no resources). A parameters file cannot be imported on its own.".into());
    }
    let region = region.trim().to_lowercase().replace(' ', "");
    let rg = if region.is_empty() { None } else { Some(region.clone()) };
    let given = match params_json.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => parameter_values(p)?,
        None => BTreeMap::new(),
    };
    let declared: Vec<String> = tpl.get("parameters").and_then(Value::as_object).map(|m| m.keys().map(|k| k.to_lowercase()).collect()).unwrap_or_default();
    let unknown: Vec<&String> = given.keys().filter(|k| !declared.contains(k)).collect();
    let mut pre_warnings = Vec::new();
    if !unknown.is_empty() {
        pre_warnings.push(format!("The parameters file sets {} that the template does not declare; they were ignored.", unknown.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(", ")));
    }
    let scope = Scope::for_template(&tpl, given, rg);
    let mut w = Walk { found: Vec::new(), skipped: BTreeMap::new(), warnings: pre_warnings, nics: BTreeMap::new() };
    walk(&tpl, &scope, 1, &mut w, 0);

    // Placement: a subnet id in the resource, or the subnet of a NIC it points at.
    for f in &mut w.found {
        if !f.vnet.is_empty() || f.kind == "vnet" {
            continue;
        }
        let placed = f.refs.iter().find_map(|r| subnet_of(r)).or_else(|| f.refs.iter().filter_map(|r| id_name(r, "networkInterfaces")).find_map(|n| w.nics.get(&n.to_lowercase()).cloned()));
        if let Some((v, sn)) = placed {
            f.vnet = v;
            f.subnet = sn;
        }
    }

    let mut warnings = w.warnings;
    if !w.skipped.is_empty() {
        let list: Vec<String> = w.skipped.iter().map(|(t, n)| format!("{t} ({n})")).collect();
        warnings.push(format!("Left out {} resource(s) with no charge of their own: {}.", w.skipped.values().sum::<usize>(), list.join(", ")));
    }
    if w.found.is_empty() {
        warnings.push("The template has no resource the calculator prices.".into());
    }

    let kinds = catalog();
    let mut resources = Vec::new();
    let mut questions = Vec::new();
    // Links resolve after every resource has its id: by name, or by the parent's name for a child
    // (a private endpoint to SQL server "sql1" reaches its databases).
    let mut links: Vec<(usize, Vec<String>, bool)> = Vec::new();
    let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (n, f) in w.found.into_iter().enumerate() {
        let first = resources.len();
        by_name.entry(f.name.to_lowercase()).or_default().push(first);
        if !f.parent.is_empty() {
            by_name.entry(f.parent.to_lowercase()).or_default().push(first);
        }
        if !f.links.is_empty() {
            links.push((first, f.links.clone(), f.kind == "vnet-peering"));
        }
        let id = format!("{id_seed}-r{n}");
        let uses_qty = kinds.iter().find(|k| k.id == f.kind).is_some_and(|k| k.uses_quantity);
        let copies = if uses_qty || f.quantity <= 1 { 1 } else { f.quantity };
        for c in 0..copies {
            if resources.len() >= MAX_RESOURCES as usize {
                let note = format!("The template has more than {MAX_RESOURCES} resources; the rest were not counted.");
                if !warnings.contains(&note) {
                    warnings.push(note);
                }
                break;
            }
            let rid = if copies == 1 { id.clone() } else { format!("{id}-{c}") };
            let mut unresolved = f.unresolved.clone();
            let region = match &f.region {
                Ok(r) => r.clone(),
                Err(why) => {
                    unresolved.push(("region".into(), why.clone()));
                    String::new()
                }
            };
            let mut notes = f.notes.clone();
            if f.assumed {
                notes.push("A condition in the template could not be evaluated, so this resource may not be deployed.".into());
            }
            let mut r = Resource {
                id: rid.clone(),
                name: if copies == 1 { f.name.clone() } else { format!("{} ({})", f.name, c + 1) },
                kind: f.kind.clone(),
                environment: f.environment.clone(),
                region,
                quantity: if uses_qty { f.quantity.max(1) } else { 1 },
                hours: crate::model::default_hours(),
                commitment: "payg".into(),
                params: f.params.clone(),
                vnet: f.vnet.clone(),
                subnet: f.subnet.clone(),
                connects_to: vec![],
                status: if f.assumed { "assumed".into() } else { "known".into() },
                source: f.source.clone(),
                notes: notes.join(" "),
                learn_refs: vec![],
            };
            for (what, why) in &unresolved {
                questions.push(Question { id: format!("{rid}-q{}", questions.len()), text: format!("{}: set {what} ({why}).", r.name), resource_id: rid.clone(), answer: String::new() });
            }
            for a in &f.asks {
                questions.push(Question { id: format!("{rid}-q{}", questions.len()), text: format!("{}: {a}", r.name), resource_id: rid.clone(), answer: String::new() });
            }
            let mut needs = !unresolved.is_empty() || !f.asks.is_empty();
            if let Err(e @ (RuleError::Missing(_) | RuleError::Invalid(_))) = expand(&r) {
                needs = true;
                if !questions.iter().any(|q| q.resource_id == rid) {
                    questions.push(Question { id: format!("{rid}-check"), text: format!("{}: {e}", r.name), resource_id: rid.clone(), answer: String::new() });
                }
            }
            if needs {
                r.status = "needs-input".into();
            }
            resources.push(r);
        }
    }

    for (from, targets, peering) in links {
        // A peering connects its local VNet to the remote one, the way the diagram draws peerings.
        let from = if peering {
            let local = resources[from].vnet.to_lowercase();
            match by_name.get(&local).and_then(|ix| ix.iter().copied().find(|&i| resources[i].kind == "vnet")) {
                Some(i) => i,
                None => continue,
            }
        } else {
            from
        };
        for t in targets {
            let Some(name) = last_name(&t) else { continue };
            for &i in by_name.get(&name.to_lowercase()).map(Vec::as_slice).unwrap_or(&[]) {
                if i != from && (!peering || resources[i].kind == "vnet") {
                    let id = resources[i].id.clone();
                    if !resources[from].connects_to.contains(&id) {
                        resources[from].connects_to.push(id);
                    }
                }
            }
        }
    }

    let estimate = Estimate {
        id: id_seed.to_string(),
        name: name.to_string(),
        description: "Imported from an ARM template or Bicep file (read by the app, no AI).".into(),
        source_document: name.to_string(),
        created_at: String::new(),
        updated_at: String::new(),
        resources,
        questions,
    };
    Ok(TemplateImport { estimate, warnings })
}

/// Azure allows 800 copies in one loop. A larger number in a file is a mistake or hostile.
const MAX_COPIES: u32 = 800;
const MAX_RESOURCES: u32 = 5000;

/// A copy count or capacity read from the template, within the limit.
fn capped(v: &Value, what: &str, warnings: &mut Vec<String>) -> u32 {
    let n = v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(1);
    if n > u64::from(MAX_COPIES) {
        warnings.push(format!("{what}: the count {n} is more than {MAX_COPIES}; {MAX_COPIES} were counted. Check the quantity."));
        return MAX_COPIES;
    }
    n as u32
}

/// The template's resources: an array, or (language version 2.0) an object keyed by symbolic name.
fn resources_of(tpl: &Value) -> Vec<(String, &Value)> {
    match tpl.get("resources") {
        Some(Value::Array(a)) => a.iter().map(|r| (String::new(), r)).collect(),
        Some(Value::Object(o)) => o.iter().map(|(k, r)| (k.clone(), r)).collect(),
        _ => vec![],
    }
}

fn walk(tpl: &Value, sc: &Scope, mult: u32, w: &mut Walk, depth: u32) {
    if depth > 8 {
        w.warnings.push("Deployments nest more than 8 levels deep; the deeper ones were not read.".into());
        return;
    }
    for (sym, res) in resources_of(tpl) {
        walk_resource(res, &sym, "", sc, mult, w, depth);
    }
}

fn walk_resource(res: &Value, sym: &str, parent_type: &str, sc: &Scope, mult: u32, w: &mut Walk, depth: u32) {
    let raw_type = res.get("type").and_then(Value::as_str).unwrap_or_default();
    let ty = if parent_type.is_empty() || raw_type.contains('.') { raw_type.to_string() } else { format!("{parent_type}/{raw_type}") };
    if res.get("existing").and_then(Value::as_bool) == Some(true) {
        // Still walk non-existing child resources nested under an existing parent (e.g., new DBs or peerings).
        if let Some(children) = res.get("resources").and_then(Value::as_array) {
            for c in children {
                walk_resource(c, "", &ty, sc, mult, w, depth);
            }
        }
        return;
    }
    let t = ty.to_lowercase();
    let mut assumed = false;
    if let Some(c) = res.get("condition") {
        match sc.eval(c) {
            Ok(Value::Bool(false)) => return,
            Ok(Value::Bool(true)) => {}
            Ok(Value::String(s)) if s.eq_ignore_ascii_case("false") => return,
            _ => assumed = true,
        }
    }
    let mut count = 1u32;
    if let Some(copy) = res.get("copy") {
        match copy.get("count").map(|c| sc.eval(c)) {
            Some(Ok(v)) => count = capped(&v, &ty, &mut w.warnings),
            _ => {
                w.warnings.push(format!("{ty}: the copy count could not be read, so one was counted. Check the quantity."));
                assumed = true;
            }
        }
        if count == 0 {
            return;
        }
    }
    let mult = mult.saturating_mul(count).min(MAX_RESOURCES);

    if t == "microsoft.resources/deployments" {
        let props = res.get("properties");
        let Some(inner) = props.and_then(|p| p.get("template")) else {
            w.warnings.push(format!("Deployment '{}' links to a template by URL; linked templates are not read.", display_name(res, sym, sc)));
            return;
        };
        let inner_scope = props.and_then(|p| p.get("expressionEvaluationOptions")).and_then(|o| o.get("scope")).and_then(Value::as_str).is_some_and(|s| s.eq_ignore_ascii_case("inner"));
        if inner_scope {
            let given: BTreeMap<String, Eval> = props
                .and_then(|p| p.get("parameters"))
                .and_then(Value::as_object)
                .map(|m| m.iter().filter_map(|(k, v)| v.get("value").map(|x| (k.to_lowercase(), sc.eval(x)))).collect())
                .unwrap_or_default();
            let child = Scope::for_template(inner, given, sc.rg_location.clone());
            walk(inner, &child, mult, w, depth + 1);
        } else {
            walk(inner, sc, mult, w, depth + 1);
        }
        return;
    }

    if let Some(children) = res.get("resources").and_then(Value::as_array) {
        for c in children {
            walk_resource(c, "", &ty, sc, mult, w, depth);
        }
    }

    let mut refs = Vec::new();
    if let Some(p) = res.get("properties") {
        id_strings(p, sc, &mut refs);
    }
    if t == "microsoft.network/networkinterfaces" {
        if let Some(placed) = refs.iter().find_map(|r| subnet_of(r)) {
            w.nics.insert(display_name(res, sym, sc).to_lowercase(), placed);
        }
    }
    if no_charge(&t) {
        *w.skipped.entry(short_type(&ty)).or_default() += 1;
        return;
    }
    let mut f = Found::new(display_name(res, sym, sc), "", location(res, sc), environment(res, sc), mult, format!("Template: {ty}"), assumed);
    f.refs = refs;
    if let Some(Ok(Value::String(full))) = res.get("name").map(|n| sc.eval(n)) {
        if let Some((parent, _)) = full.rsplit_once('/') {
            f.parent = parent.rsplit('/').next().unwrap_or(parent).to_string();
        }
    }
    let mut extra: Vec<Found> = Vec::new();
    map(&t, res, sc, &mut f, &mut extra, &mut w.warnings);
    if f.kind == "skip" {
        *w.skipped.entry(short_type(&ty)).or_default() += 1;
        return;
    }
    if f.kind.is_empty() {
        f.kind = "note".into();
        f.notes.insert(0, format!("Imported as {ty}, which has no pricing rule."));
    }
    w.found.push(f);
    w.found.extend(extra);
}

fn short_type(ty: &str) -> String {
    ty.split_once('/').map(|(_, rest)| rest.to_string()).unwrap_or_else(|| ty.to_string())
}

fn display_name(res: &Value, sym: &str, sc: &Scope) -> String {
    let n = res.get("name").map(|n| sc.eval(n));
    match n {
        Some(Ok(Value::String(s))) if !s.is_empty() => s.rsplit('/').next().unwrap_or(&s).to_string(),
        _ if !sym.is_empty() => sym.to_string(),
        _ => res.get("type").and_then(Value::as_str).map(short_type).unwrap_or_else(|| "resource".into()),
    }
}

fn location(res: &Value, sc: &Scope) -> Result<String, String> {
    match res.get("location").map(|l| sc.eval(l)) {
        None => sc.rg_location.clone().ok_or_else(|| "the template gives no location; pick a region".to_string()),
        Some(Ok(Value::String(s))) => {
            let s = s.to_lowercase().replace(' ', "");
            if s == "global" {
                Ok(sc.rg_location.clone().unwrap_or_default())
            } else {
                Ok(s)
            }
        }
        Some(Ok(_)) => Err("the location is not text".into()),
        Some(Err(e)) => Err(e),
    }
}

fn environment(res: &Value, sc: &Scope) -> String {
    let tags = res.get("tags").map(|t| sc.eval(t));
    if let Some(Ok(Value::Object(o))) = tags {
        for key in ["environment", "env"] {
            if let Some((_, Value::String(v))) = o.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
                if !v.trim().is_empty() {
                    return v.trim().to_string();
                }
            }
        }
    }
    "Default".into()
}

/// Reads `path` from the resource. None: not in the template (the rule's default applies);
/// Some(Err): present but unreadable.
fn get(res: &Value, path: &[&str], sc: &Scope) -> Option<Eval> {
    let mut v = res;
    for p in path {
        v = v.as_object()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(p)).map(|(_, x)| x)?;
    }
    Some(sc.eval(v))
}

impl Found {
    /// Text at `path`, or None. An unreadable value is recorded as a question about `what`.
    fn text(&mut self, res: &Value, path: &[&str], sc: &Scope, what: &str) -> Option<String> {
        match get(res, path, sc)? {
            Ok(Value::Null) => None,
            Ok(v) => text(&v).ok().filter(|s| !s.is_empty()),
            Err(e) => {
                self.unresolved.push((what.into(), e));
                None
            }
        }
    }
    fn set(&mut self, key: &str, v: impl Into<String>) {
        self.params.insert(key.into(), v.into());
    }
}

fn disk_tier(sku: &str, size_gb: u64) -> Option<String> {
    let prefix = match sku.to_lowercase().as_str() {
        s if s.starts_with("premium_") => "P",
        s if s.starts_with("standardssd_") => "E",
        s if s.starts_with("standard_") => "S",
        _ => return None,
    };
    let sizes: &[(u64, &str)] = &[(4, "1"), (8, "2"), (16, "3"), (32, "4"), (64, "6"), (128, "10"), (256, "15"), (512, "20"), (1024, "30"), (2048, "40"), (4096, "50"), (8192, "60"), (16384, "70"), (32767, "80")];
    let (_, n) = sizes.iter().find(|(cap, n)| size_gb <= *cap && !(prefix == "S" && ["1", "2", "3"].contains(n)))?;
    Some(format!("{prefix}{n}"))
}

fn redundancy_of(sku: &str) -> &'static str {
    if sku.to_lowercase().ends_with("_zrs") {
        "ZRS"
    } else {
        "LRS"
    }
}

/// OS family from a VM's (or scale set's VM profile's) osProfile and storageProfile.
fn os_of(profile: &Value, sc: &Scope) -> Option<&'static str> {
    if matches!(get(profile, &["osProfile", "windowsConfiguration"], sc), Some(Ok(v)) if !v.is_null()) {
        return Some("windows");
    }
    if matches!(get(profile, &["osProfile", "linuxConfiguration"], sc), Some(Ok(v)) if !v.is_null()) {
        return Some("linux");
    }
    if let Some(Ok(Value::String(t))) = get(profile, &["storageProfile", "osDisk", "osType"], sc) {
        return Some(if t.eq_ignore_ascii_case("windows") { "windows" } else { "linux" });
    }
    if let Some(Ok(Value::String(offer))) = get(profile, &["storageProfile", "imageReference", "offer"], sc) {
        let low = offer.to_ascii_lowercase();
        if low.contains("windows") || low.contains("ws20") {
            return Some("windows");
        }
    }
    if let Some(Ok(Value::String(p))) = get(profile, &["storageProfile", "imageReference", "publisher"], sc) {
        return Some(if p.to_lowercase().contains("windows") { "windows" } else { "linux" });
    }
    None
}

/// Inline `storageProfile.dataDisks` on a VM or VMSS become separate managed-disk resources.
fn data_disks(profile: &Value, sc: &Scope, f: &Found, extra: &mut Vec<Found>) {
    let Some(Ok(Value::Array(disks))) = get(profile, &["storageProfile", "dataDisks"], sc) else {
        return;
    };
    for (idx, d) in disks.iter().enumerate() {
        // Attached disks reference a standalone Microsoft.Compute/disks resource already imported;
        // skip them here to avoid double-counting.
        if matches!(get(d, &["createOption"], sc), Some(Ok(Value::String(opt))) if opt.eq_ignore_ascii_case("attach")) {
            continue;
        }
        if d.get("managedDisk").and_then(|m| m.get("id")).is_some() {
            continue;
        }
        let lun = d.get("lun").and_then(Value::as_u64).unwrap_or(idx as u64);
        let ty = get(d, &["managedDisk", "storageAccountType"], sc)
            .and_then(Result::ok)
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_else(|| "StandardSSD_LRS".into());
        let size = get(d, &["diskSizeGB"], sc)
            .and_then(Result::ok)
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
        let mut disk = Found::new(
            format!("{} data disk {lun}", f.name),
            "managed-disk",
            f.region.clone(),
            f.environment.clone(),
            f.quantity,
            f.source.clone(),
            f.assumed,
        );
        disk.vnet = f.vnet.clone();
        disk.subnet = f.subnet.clone();
        if let Some(gb) = size {
            match disk_tier(&ty, gb) {
                Some(tier) => {
                    disk.set("tier", tier);
                    disk.set("redundancy", redundancy_of(&ty));
                }
                None => {
                    disk.kind = "note".into();
                    disk.notes.push(format!("Data disk type {ty} ({gb} GB) has no pricing rule; add it as a custom meter."));
                }
            }
        } else {
            disk.set("redundancy", redundancy_of(&ty));
            disk.asks.push("set the disk tier/size (diskSizeGB was not in the template).".into());
        }
        extra.push(disk);
    }
}

/// The OS disk tier, from its storage type and size. The image's default size is assumed when the
/// template gives none (Windows images are 127 GB, most Linux images 30 GB).
fn os_disk(profile: &Value, sc: &Scope, os: &str, f: &mut Found) {
    let ty = match get(profile, &["storageProfile", "osDisk", "managedDisk", "storageAccountType"], sc) {
        Some(Ok(Value::String(s))) => s,
        _ => return,
    };
    let size = get(profile, &["storageProfile", "osDisk", "diskSizeGB"], sc).and_then(|v| v.ok()).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
    let gb = size.unwrap_or(if os == "windows" { 127 } else { 30 });
    match disk_tier(&ty, gb) {
        Some(tier) => {
            f.set("osDisk", tier);
            f.set("osDiskRedundancy", redundancy_of(&ty));
            if size.is_none() {
                f.notes.push(format!("OS disk size not in the template: the image default ({gb} GB) was assumed."));
            }
        }
        None => f.notes.push(format!("OS disk type {ty} has no pricing rule; add it as a custom meter.")),
    }
}

fn map(t: &str, res: &Value, sc: &Scope, f: &mut Found, extra: &mut Vec<Found>, warnings: &mut Vec<String>) {
    let props = res.get("properties").cloned().unwrap_or(Value::Null);
    match t {
        "microsoft.compute/virtualmachines" => {
            f.kind = "vm".into();
            if let Some(size) = f.text(res, &["properties", "hardwareProfile", "vmSize"], sc, "the VM size") {
                f.set("sku", size);
            } else if !f.unresolved.iter().any(|(w, _)| w == "the VM size") {
                f.unresolved.push(("the VM size".into(), "the template gives none".into()));
            }
            let os = os_of(&props, sc);
            match os {
                Some(o) => f.set("os", o),
                None => f.unresolved.push(("the operating system".into(), "the template's image could not be read".into())),
            }
            os_disk(&props, sc, os.unwrap_or("linux"), f);
            data_disks(&props, sc, f, extra);
            if let Some(Ok(Value::String(l))) = get(res, &["properties", "licenseType"], sc) {
                if l.to_lowercase().starts_with("windows") {
                    f.notes.push("The template uses Azure Hybrid Benefit for Windows; the estimate prices the license. Change it if you bring licenses.".into());
                }
            }
        }
        "microsoft.compute/virtualmachinescalesets" => {
            f.kind = "vmss".into();
            if let Some(size) = f.text(res, &["sku", "name"], sc, "the VM size") {
                f.set("sku", size);
            }
            match get(res, &["sku", "capacity"], sc) {
                Some(Ok(v)) => f.quantity = f.quantity.saturating_mul(capped(&v, "sku.capacity", warnings)).min(MAX_RESOURCES),
                Some(Err(e)) => f.unresolved.push(("the instance count (quantity)".into(), e)),
                None => f.asks.push("set the quantity to the instance count (the template sets none; autoscale decides it).".into()),
            }
            let profile = props.get("virtualMachineProfile").cloned().unwrap_or(Value::Null);
            let os = os_of(&profile, sc);
            match os {
                Some(o) => f.set("os", o),
                None => f.unresolved.push(("the operating system".into(), "the template's image could not be read".into())),
            }
            os_disk(&profile, sc, os.unwrap_or("linux"), f);
            data_disks(&profile, sc, f, extra);
        }
        "microsoft.compute/disks" => {
            let sku = f.text(res, &["sku", "name"], sc, "the disk type").unwrap_or_else(|| "Standard_LRS".into());
            let size = match get(res, &["properties", "diskSizeGB"], sc) {
                Some(Ok(v)) => v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())),
                Some(Err(e)) => {
                    f.unresolved.push(("the disk size".into(), e));
                    None
                }
                None => None,
            };
            if sku.to_lowercase().starts_with("premiumv2") || sku.to_lowercase().starts_with("ultra") {
                f.notes.push(format!("{sku} disks have no pricing rule; add them as custom meters."));
                return;
            }
            f.kind = "managed-disk".into();
            f.set("redundancy", redundancy_of(&sku));
            match size.and_then(|gb| disk_tier(&sku, gb)) {
                Some(tier) => f.set("tier", tier),
                None => {
                    f.params.insert("tier".into(), String::new());
                    if !f.unresolved.iter().any(|(w, _)| w == "the disk size") {
                        f.unresolved.push(("the disk tier".into(), "the template gives no disk size".into()));
                    }
                }
            }
        }
        "microsoft.network/publicipaddresses" => {
            f.kind = "public-ip".into();
            let global = matches!(get(res, &["sku", "tier"], sc), Some(Ok(Value::String(s))) if s.eq_ignore_ascii_case("global"));
            f.set("sku", if global { "global" } else { "standard" });
            if let Some(Ok(Value::String(m))) = get(res, &["properties", "ddosSettings", "protectionMode"], sc) {
                if m.eq_ignore_ascii_case("enabled") {
                    extra.push(Found::new(format!("{} DDoS IP Protection", f.name), "ddos-ip-protection", f.region.clone(), f.environment.clone(), f.quantity, f.source.clone(), f.assumed));
                }
            }
        }
        "microsoft.network/loadbalancers" => {
            let sku = f.text(res, &["sku", "name"], sc, "the SKU").unwrap_or_else(|| "Standard".into());
            if sku.eq_ignore_ascii_case("gateway") || sku.eq_ignore_ascii_case("basic") {
                f.notes.push(format!("{sku} load balancer: no pricing rule."));
                return;
            }
            f.kind = "load-balancer".into();
            let global = matches!(get(res, &["sku", "tier"], sc), Some(Ok(Value::String(s))) if s.eq_ignore_ascii_case("global"));
            f.set("tier", if global { "global" } else { "standard" });
            let count = |k: &str| match get(res, &["properties", k], sc) {
                Some(Ok(Value::Array(a))) => Some(a.len()),
                None => Some(0),
                _ => None,
            };
            match (count("loadBalancingRules"), count("outboundRules")) {
                (Some(a), Some(b)) => f.set("rules", (a + b).to_string()),
                _ => f.unresolved.push(("the rule count".into(), "the template's rules could not be read".into())),
            }
            f.asks.push("enter the GB processed per month (0 if unknown).".into());
        }
        "microsoft.network/natgateways" => {
            f.kind = "nat-gateway".into();
            let v2 = matches!(get(res, &["sku", "name"], sc), Some(Ok(Value::String(s))) if s.eq_ignore_ascii_case("standardv2"));
            f.set("sku", if v2 { "standardv2" } else { "standard" });
            f.asks.push("enter the GB processed per month (0 if unknown).".into());
        }
        "microsoft.network/virtualnetworkgateways" => {
            let gtype = f.text(res, &["properties", "gatewayType"], sc, "the gateway type").unwrap_or_else(|| "Vpn".into());
            if !gtype.eq_ignore_ascii_case("vpn") {
                f.notes.push(format!("{gtype} gateway: no pricing rule yet; add it as a custom meter."));
                return;
            }
            f.kind = "vpn-gateway".into();
            if let Some(s) = f.text(res, &["properties", "sku", "name"], sc, "the gateway SKU") {
                f.set("sku", s);
            }
        }
        "microsoft.network/bastionhosts" => {
            let sku = f.text(res, &["sku", "name"], sc, "the SKU").unwrap_or_else(|| "Basic".into());
            if sku.eq_ignore_ascii_case("developer") {
                f.notes.push("Bastion Developer is free.".into());
                return;
            }
            f.kind = "bastion".into();
            f.set("sku", sku);
            if let Some(n) = f.text(res, &["properties", "scaleUnits"], sc, "the scale units") {
                f.set("instances", n);
            }
        }
        "microsoft.network/azurefirewalls" => {
            f.kind = "firewall".into();
            if let Some(tier) = f.text(res, &["properties", "sku", "tier"], sc, "the firewall tier") {
                f.set("tier", tier);
            }
            f.asks.push("enter the GB processed per month (0 if unknown).".into());
        }
        "microsoft.cdn/profiles" => {
            let sku = f.text(res, &["sku", "name"], sc, "the SKU").unwrap_or_default();
            let tier = match sku.to_lowercase().as_str() {
                "standard_azurefrontdoor" => "Standard",
                "premium_azurefrontdoor" => "Premium",
                _ => {
                    f.notes.push(format!("CDN profile {sku}: no pricing rule."));
                    return;
                }
            };
            f.kind = "front-door".into();
            f.set("tier", tier);
            f.asks.push("enter the GB to clients, GB to origins and requests per month.".into());
        }
        "microsoft.network/privateendpoints" => {
            f.kind = "private-endpoint".into();
            for key in ["privateLinkServiceConnections", "manualPrivateLinkServiceConnections"] {
                if let Some(Value::Array(conns)) = props.get(key) {
                    for c in conns {
                        if let Some(Ok(Value::String(id))) = get(c, &["properties", "privateLinkServiceId"], sc) {
                            f.links.push(id);
                        }
                    }
                }
            }
        }
        "microsoft.network/virtualnetworks" => {
            f.kind = "vnet".into();
            if let Some(Ok(Value::Array(a))) = get(res, &["properties", "addressSpace", "addressPrefixes"], sc) {
                if let Some(Value::String(s)) = a.first() {
                    f.set("addressSpace", s.clone());
                }
            }
            if let Some(Value::Array(peers)) = props.get("virtualNetworkPeerings") {
                for p in peers {
                    let name = display_name(p, "", sc);
                    let mut pf = peering(&f.name, &name, f);
                    if let Some(Ok(Value::String(id))) = get(p, &["properties", "remoteVirtualNetwork", "id"], sc) {
                        pf.links.push(id);
                    }
                    extra.push(pf);
                }
            }
        }
        "microsoft.network/virtualnetworks/virtualnetworkpeerings" => {
            // Child resource named "<vnet>/<peering>".
            let full = match res.get("name").map(|n| sc.eval(n)) {
                Some(Ok(Value::String(s))) => s,
                _ => f.name.clone(),
            };
            let (vnet, name) = full.split_once('/').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_else(|| (String::from("VNet"), full.clone()));
            let mut p = peering(&vnet, &name, f);
            if let Some(Ok(Value::String(id))) = get(res, &["properties", "remoteVirtualNetwork", "id"], sc) {
                p.links.push(id);
            }
            *f = p;
        }
        "microsoft.network/dnszones" | "microsoft.network/privatednszones" => {
            f.kind = "dns-zone".into();
            f.set("type", if t.contains("private") { "private" } else { "public" });
        }
        "microsoft.network/dnsresolvers/inboundendpoints" | "microsoft.network/dnsresolvers/outboundendpoints" | "microsoft.network/dnsforwardingrulesets" => {
            f.kind = "private-dns-resolver".into();
            let key = if t.ends_with("inboundendpoints") {
                "inbound"
            } else if t.ends_with("outboundendpoints") {
                "outbound"
            } else {
                "rulesets"
            };
            for k in ["inbound", "outbound", "rulesets"] {
                f.set(k, if k == key { "1" } else { "0" });
            }
        }
        "microsoft.network/ddosprotectionplans" => f.kind = "ddos-network-protection".into(),
        "microsoft.sql/servers/databases" => {
            if f.name.eq_ignore_ascii_case("master") {
                f.kind = "skip".into();
                return;
            }
            let name = f.text(res, &["sku", "name"], sc, "the SKU").unwrap_or_default();
            let tier = f.text(res, &["sku", "tier"], sc, "the tier").unwrap_or_default();
            let gp = name.to_uppercase().starts_with("GP_") || tier.eq_ignore_ascii_case("GeneralPurpose");
            if !gp || name.to_uppercase().starts_with("GP_S_") {
                f.notes.push(format!("SQL Database {} {}: only General Purpose provisioned has a pricing rule.", tier, name).replace("  ", " "));
                return;
            }
            f.kind = "sql-database".into();
            let vcores = f.text(res, &["sku", "capacity"], sc, "the vCores").or_else(|| name.rsplit('_').next().filter(|s| s.parse::<u32>().is_ok()).map(str::to_string));
            match vcores {
                Some(v) => f.set("vcores", v),
                None => f.unresolved.push(("the vCores".into(), "the template gives no capacity".into())),
            }
            if let Some(Ok(v)) = get(res, &["properties", "zoneRedundant"], sc) {
                f.set("zoneRedundant", if v == Value::Bool(true) || v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")) { "yes" } else { "no" });
            }
            if let Some(Ok(v)) = get(res, &["properties", "maxSizeBytes"], sc) {
                if let Some(b) = v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())) {
                    f.set("storageGb", (Decimal::from(b) / Decimal::from(1_073_741_824u64)).round_dp(2).normalize().to_string());
                }
            }
            if let Some(Ok(Value::String(l))) = get(res, &["properties", "licenseType"], sc) {
                f.set("license", if l.eq_ignore_ascii_case("BasePrice") { "hybrid-benefit" } else { "included" });
            }
            if let Some(Ok(Value::String(b))) = get(res, &["properties", "requestedBackupStorageRedundancy"], sc) {
                let r = match b.to_lowercase().as_str() {
                    "local" => "LRS",
                    "zone" => "ZRS",
                    "geozone" => "RA-GZRS",
                    _ => "RA-GRS",
                };
                f.set("backupRedundancy", r);
            }
        }
        "microsoft.storage/storageaccounts" => {
            let sku = f.text(res, &["sku", "name"], sc, "the redundancy").unwrap_or_else(|| "Standard_LRS".into());
            if sku.to_lowercase().starts_with("premium") {
                f.notes.push(format!("{sku} storage: no pricing rule; add it as a custom meter."));
                return;
            }
            f.kind = "storage-blob".into();
            let red = match sku.split('_').nth(1).unwrap_or("LRS").to_uppercase().as_str() {
                "RAGRS" => "RA-GRS",
                "RAGZRS" => "RA-GZRS",
                "GRS" => "GRS",
                "GZRS" => "GZRS",
                "ZRS" => "ZRS",
                _ => "LRS",
            };
            f.set("redundancy", red);
            match f.text(res, &["properties", "accessTier"], sc, "the access tier").as_deref() {
                Some(t) if t.eq_ignore_ascii_case("cool") => f.set("accessTier", "Cool"),
                Some(t) if !t.eq_ignore_ascii_case("hot") => f.notes.push(format!("Access tier {t} is priced as Hot.")),
                _ => f.set("accessTier", "Hot"),
            }
        }
        "microsoft.keyvault/vaults" => {
            f.kind = "key-vault".into();
            let premium = f.text(res, &["properties", "sku", "name"], sc, "the tier").is_some_and(|s| s.eq_ignore_ascii_case("premium"));
            f.set("tier", if premium { "Premium" } else { "Standard" });
            f.asks.push("enter the operations per month (0 if unknown).".into());
        }
        "microsoft.operationalinsights/workspaces" => {
            f.kind = "log-analytics".into();
            let sku = f.text(res, &["properties", "sku", "name"], sc, "the pricing tier").unwrap_or_else(|| "PerGB2018".into());
            if sku.eq_ignore_ascii_case("capacityreservation") {
                match f.text(res, &["properties", "sku", "capacityReservationLevel"], sc, "the commitment tier") {
                    Some(level) => f.set("pricingTier", level),
                    None => f.set("pricingTier", "Cheapest"),
                }
            } else {
                f.set("pricingTier", "Pay-as-you-go");
            }
            // Total retention is set per table (child resources), so only analytics retention is read.
            if let Some(days) = f.text(res, &["properties", "retentionInDays"], sc, "the analytics retention (days)") {
                f.set("retentionDays", days);
            }
        }
        "microsoft.appconfiguration/configurationstores" => {
            f.kind = "app-configuration".into();
            if let Some(s) = f.text(res, &["sku", "name"], sc, "the tier") {
                let mut c = s.to_lowercase();
                if let Some(first) = c.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                f.set("tier", c);
            }
        }
        "microsoft.communication/emailservices" => f.kind = "email".into(),
        "microsoft.codesigning/codesigningaccounts" => {
            f.kind = "trusted-signing".into();
            if let Some(s) = f.text(res, &["properties", "sku", "name"], sc, "the tier") {
                f.set("tier", if s.eq_ignore_ascii_case("premium") { "Premium" } else { "Basic" });
            }
        }
        "microsoft.security/pricings" => {
            let tier = f.text(res, &["properties", "pricingTier"], sc, "the pricing tier").unwrap_or_default();
            if tier.eq_ignore_ascii_case("free") {
                f.kind = "skip".into();
                return;
            }
            if !f.name.eq_ignore_ascii_case("VirtualMachines") {
                // Pricing names (Microsoft.Security/pricings) and what each plan bills.
                let plan = match f.name.to_ascii_lowercase().as_str() {
                    "storageaccounts" => Some(("Storage", "storage accounts")),
                    "keyvaults" => Some(("Key Vault", "key vaults")),
                    "arm" => Some(("Resource Manager", "subscriptions")),
                    "appservices" => Some(("App Service", "App Service instances")),
                    "sqlservers" => Some(("Azure SQL", "logical SQL servers")),
                    "opensourcerelationaldatabases" => Some(("PostgreSQL", "PostgreSQL and MySQL servers (pick the plan per engine)")),
                    "cosmosdbs" => Some(("Cosmos DB", "100 RU/s units provisioned")),
                    "containers" => Some(("Containers", "vCores of the protected clusters")),
                    _ => None,
                };
                match plan {
                    Some((plan, unit)) => {
                        f.kind = "defender-plan".into();
                        f.set("plan", plan);
                        f.asks.push(format!("set the quantity to the number of {unit} the plan protects."));
                        if plan == "Storage" {
                            f.asks.push("enter the GB scanned for malware per account each month, or 0.".into());
                        }
                    }
                    None => f.notes.push(format!("Defender plan {}: no pricing rule yet.", f.name)),
                }
                return;
            }
            f.kind = "defender-servers".into();
            let plan = f.text(res, &["properties", "subPlan"], sc, "the plan").unwrap_or_else(|| "P2".into()).to_uppercase();
            f.set("plan", plan);
            f.asks.push("set the quantity to the number of servers Defender for Servers protects.".into());
        }
        "microsoft.recoveryservices/vaults" => {
            f.notes.push("Recovery Services vault: add an Azure Backup for VMs item for each protected VM group.".into());
        }
        _ => {}
    }
}

fn peering(vnet_name: &str, name: &str, vnet: &Found) -> Found {
    let mut f = Found::new(format!("{vnet_name} peering {name}"), "vnet-peering", vnet.region.clone(), vnet.environment.clone(), 1, "Template: Microsoft.Network/virtualNetworks/virtualNetworkPeerings".into(), vnet.assumed);
    f.params.insert("scope".into(), "intra-region".into());
    f.asks.push("enter the GB sent from this VNet over the peering each month, and set the scope to global if the VNets are in different regions.".into());
    f.notes.push("One direction of the peering; the other VNet's peering carries the return traffic.".into());
    f.vnet = vnet_name.to_string();
    f
}
