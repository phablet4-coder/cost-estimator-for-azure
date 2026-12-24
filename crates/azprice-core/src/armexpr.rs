//! A small evaluator for ARM template expressions (`"[parameters('x')]"`), enough to read the
//! values an estimate needs: parameters, variables, the resource group's location, and the
//! functions Bicep emits for names and conditions. Anything else is "unresolved": the importer
//! then asks for the value instead of guessing. Nothing here deploys or calls out.

use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Why a value could not be read (shown to the user).
pub type Unresolved = String;
pub type Eval = Result<Value, Unresolved>;

const MAX_DEPTH: u32 = 32;
const MAX_TEXT: usize = 64 * 1024;
const MAX_WORK: usize = 16 * 1024 * 1024;

fn size(v: &Value) -> usize {
    match v {
        Value::String(s) => 16 + s.len(),
        Value::Array(a) => 16 + a.iter().map(size).sum::<usize>(),
        Value::Object(o) => 16 + o.iter().map(|(k, v)| k.len() + size(v)).sum::<usize>(),
        _ => 16,
    }
}

fn replaced(s: &str, from: &str, to: &str) -> Result<String, Unresolved> {
    let grown = s.matches(from).count().saturating_mul(to.len().saturating_sub(from.len()));
    if s.len().saturating_add(grown) > MAX_TEXT {
        return Err("a text value is too long".into());
    }
    Ok(s.replace(from, to))
}

#[derive(Clone)]
pub enum ParamValue {
    /// Passed in by a parent deployment, already evaluated in the parent's scope.
    Given(Eval),
    /// The template's own `defaultValue`, evaluated in this scope when read.
    Default(Value),
    Missing,
}

#[derive(Clone, Default)]
pub struct Scope {
    /// Lowercase name -> value. ARM parameter and variable names are case-insensitive.
    pub params: BTreeMap<String, ParamValue>,
    pub vars: BTreeMap<String, Value>,
    /// `resourceGroup().location` and `deployment().location`, when the user gave a region.
    pub rg_location: Option<String>,
    /// Bytes of values built so far (a budget against expansion bombs).
    work: std::cell::Cell<usize>,
}

impl Scope {
    /// The scope of a template: its parameters (given values win over defaults) and variables.
    pub fn for_template(tpl: &Value, given: BTreeMap<String, Eval>, rg_location: Option<String>) -> Scope {
        let mut params = BTreeMap::new();
        if let Some(ps) = tpl.get("parameters").and_then(Value::as_object) {
            for (k, def) in ps {
                let key = k.to_lowercase();
                let v = match given.get(&key) {
                    Some(g) => ParamValue::Given(g.clone()),
                    None => match def.get("defaultValue") {
                        Some(d) => ParamValue::Default(d.clone()),
                        // Bicep's optional parameters (`param x string?`) are null when not given.
                        None if def.get("nullable").and_then(Value::as_bool) == Some(true) => ParamValue::Default(Value::Null),
                        None => ParamValue::Missing,
                    },
                };
                params.insert(key, v);
            }
        }
        let vars = tpl.get("variables").and_then(Value::as_object).map(|m| m.iter().map(|(k, v)| (k.to_lowercase(), v.clone())).collect()).unwrap_or_default();
        Scope { params, vars, rg_location, work: Default::default() }
    }

    fn param(&self, name: &str, depth: u32) -> Eval {
        match self.params.get(&name.to_lowercase()) {
            Some(ParamValue::Given(v)) => v.clone(),
            Some(ParamValue::Default(d)) => self.value(d, depth + 1),
            Some(ParamValue::Missing) => Err(format!("parameter '{name}' has no value in the template")),
            None => Err(format!("parameter '{name}' is not declared")),
        }
    }

    /// Evaluates every expression string inside a JSON value.
    pub fn eval(&self, v: &Value) -> Eval {
        self.value(v, 0)
    }

    fn value(&self, v: &Value, depth: u32) -> Eval {
        if depth > MAX_DEPTH {
            return Err("expression nests too deeply".into());
        }
        match v {
            Value::String(s) => self.string(s, depth),
            Value::Array(a) => a.iter().map(|x| self.value(x, depth + 1)).collect::<Result<Vec<_>, _>>().map(Value::Array),
            Value::Object(o) => {
                let mut m = Map::new();
                for (k, x) in o {
                    m.insert(k.clone(), self.value(x, depth + 1)?);
                }
                Ok(Value::Object(m))
            }
            other => Ok(other.clone()),
        }
    }

    fn string(&self, s: &str, depth: u32) -> Eval {
        if let Some(rest) = s.strip_prefix("[[") {
            return Ok(Value::String(format!("[{rest}")));
        }
        match s.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            Some(expr) => {
                let node = Parser::new(expr).parse_all().map_err(|e| format!("could not read '{s}': {e}"))?;
                self.node(&node, depth + 1).map_err(|e| if e.contains('\'') || e.contains("could not") { e } else { format!("{e} in '{s}'") })
            }
            None => Ok(Value::String(s.to_string())),
        }
    }

    fn node(&self, n: &Node, depth: u32) -> Eval {
        if self.work.get() > MAX_WORK {
            return Err("the template's expressions are too expensive to read".into());
        }
        let v = self.node_inner(n, depth)?;
        self.work.set(self.work.get().saturating_add(size(&v)));
        Ok(v)
    }

    fn node_inner(&self, n: &Node, depth: u32) -> Eval {
        if depth > MAX_DEPTH {
            return Err("expression nests too deeply".into());
        }
        match n {
            Node::Str(s) => Ok(Value::String(s.clone())),
            Node::Num(i) => Ok(Value::from(*i)),
            Node::Prop(base, name) => {
                let b = self.node(base, depth + 1)?;
                b.as_object()
                    .and_then(|o| o.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone()))
                    .ok_or_else(|| format!("no property '{name}'"))
            }
            Node::Index(base, idx) => {
                let b = self.node(base, depth + 1)?;
                let i = self.node(idx, depth + 1)?;
                match (&b, &i) {
                    (Value::Array(a), Value::Number(n)) => n.as_u64().and_then(|n| a.get(n as usize)).cloned().ok_or_else(|| "index out of range".into()),
                    (Value::Object(o), Value::String(k)) => o.iter().find(|(x, _)| x.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone()).ok_or_else(|| format!("no property '{k}'")),
                    _ => Err("bad index".into()),
                }
            }
            Node::Call(f, args) => self.call(&f.to_lowercase(), args, depth),
        }
    }

    fn call(&self, f: &str, args: &[Node], depth: u32) -> Eval {
        let arg = |i: usize| -> Eval { args.get(i).map(|a| self.node(a, depth + 1)).unwrap_or_else(|| Err(format!("{f}() is missing an argument"))) };
        let all = || -> Result<Vec<Value>, Unresolved> { args.iter().map(|a| self.node(a, depth + 1)).collect() };
        match f {
            "parameters" => {
                let name = arg(0)?;
                self.param(name.as_str().ok_or("parameter name is not a string")?, depth)
            }
            "variables" => {
                let name = arg(0)?;
                let name = name.as_str().ok_or("variable name is not a string")?;
                let raw = self.vars.get(&name.to_lowercase()).ok_or_else(|| format!("variable '{name}' is not declared"))?;
                self.value(raw, depth + 1)
            }
            "resourcegroup" | "deployment" => match &self.rg_location {
                Some(l) => Ok(serde_json::json!({ "location": l })),
                None => Err("the template uses the resource group's location; pick a region".into()),
            },
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "null" => Ok(Value::Null),
            "if" => {
                let c = truthy(&arg(0)?)?;
                arg(if c { 1 } else { 2 })
            }
            "not" => Ok(Value::Bool(!truthy(&arg(0)?)?)),
            // One false argument makes and() false (one true makes or() true) even when another
            // argument cannot be read.
            "and" | "or" => {
                let decisive = f == "or";
                let mut unread = None;
                for a in args {
                    match self.node(a, depth + 1).and_then(|v| truthy(&v)) {
                        Ok(b) if b == decisive => return Ok(Value::Bool(decisive)),
                        Ok(_) => {}
                        Err(e) => unread = Some(e),
                    }
                }
                unread.map_or(Ok(Value::Bool(!decisive)), Err)
            }
            "equals" => Ok(Value::Bool(loose_eq(&arg(0)?, &arg(1)?))),
            "empty" => Ok(Value::Bool(match arg(0)? {
                Value::Null => true,
                Value::String(s) => s.is_empty(),
                Value::Array(a) => a.is_empty(),
                Value::Object(o) => o.is_empty(),
                _ => false,
            })),
            "coalesce" => {
                for a in args {
                    let v = self.node(a, depth + 1)?;
                    if !v.is_null() {
                        return Ok(v);
                    }
                }
                Ok(Value::Null)
            }
            "concat" => {
                let vs = all()?;
                if vs.iter().all(Value::is_array) {
                    Ok(Value::Array(vs.into_iter().flat_map(|v| v.as_array().cloned().unwrap_or_default()).collect()))
                } else {
                    Ok(Value::String(vs.iter().map(text).collect::<Result<String, _>>()?))
                }
            }
            "format" => {
                let vs = all()?;
                let fmt = vs.first().and_then(Value::as_str).ok_or("format() needs a format string")?;
                let mut out = fmt.to_string();
                for (i, v) in vs.iter().enumerate().skip(1) {
                    out = replaced(&out, &format!("{{{}}}", i - 1), &text(v)?)?;
                }
                Ok(Value::String(out))
            }
            "tolower" => Ok(Value::String(text(&arg(0)?)?.to_lowercase())),
            "toupper" => Ok(Value::String(text(&arg(0)?)?.to_uppercase())),
            "replace" => replaced(&text(&arg(0)?)?, &text(&arg(1)?)?, &text(&arg(2)?)?).map(Value::String),
            "string" => Ok(Value::String(text(&arg(0)?)?)),
            "int" => match arg(0)? {
                Value::Number(n) => Ok(Value::Number(n)),
                Value::String(s) => s.trim().parse::<i64>().map(Value::from).map_err(|_| format!("int('{s}')")),
                _ => Err("int() of a non-number".into()),
            },
            "bool" => Ok(Value::Bool(truthy(&arg(0)?)?)),
            "length" => Ok(Value::from(match arg(0)? {
                Value::Array(a) => a.len(),
                Value::Object(o) => o.len(),
                Value::String(s) => s.chars().count(),
                _ => return Err("length() of a value with no length".into()),
            })),
            "contains" => {
                let (c, x) = (arg(0)?, arg(1)?);
                Ok(Value::Bool(match &c {
                    Value::Array(a) => a.iter().any(|v| loose_eq(v, &x)),
                    Value::Object(o) => x.as_str().is_some_and(|k| o.keys().any(|key| key.eq_ignore_ascii_case(k))),
                    Value::String(s) => s.to_lowercase().contains(&text(&x)?.to_lowercase()),
                    _ => false,
                }))
            }
            "trygetvalue" | "tryget" => {
                let mut v = arg(0)?;
                for a in &args[1..] {
                    let k = self.node(a, depth + 1)?;
                    v = match (&v, &k) {
                        (Value::Object(o), Value::String(k)) => o.iter().find(|(x, _)| x.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone()).unwrap_or(Value::Null),
                        (Value::Array(a), Value::Number(n)) => n.as_u64().and_then(|n| a.get(n as usize)).cloned().unwrap_or(Value::Null),
                        _ => Value::Null,
                    };
                }
                Ok(v)
            }
            "createobject" => {
                let vs = all()?;
                let mut m = Map::new();
                for pair in vs.chunks(2) {
                    let k = pair.first().and_then(Value::as_str).ok_or("createObject() key is not a string")?;
                    m.insert(k.to_string(), pair.get(1).cloned().unwrap_or(Value::Null));
                }
                Ok(Value::Object(m))
            }
            "createarray" => Ok(Value::Array(all()?)),
            // A resource id, enough to tell which VNet, subnet or resource a property points at. The
            // subscription and resource group are "current" unless the template names them.
            "resourceid" | "subscriptionresourceid" => {
                let vs: Vec<String> = all()?.iter().map(text).collect::<Result<_, _>>()?;
                let at = vs.iter().position(|a| a.contains('.') && a.contains('/') && !a.starts_with('/')).ok_or("resourceId() without a resource type")?;
                let (scope, rest) = vs.split_at(at);
                let types: Vec<&str> = rest[0].split('/').collect();
                let names = &rest[1..];
                if types.len() < 2 || names.len() != types.len() - 1 {
                    return Err("resourceId() with the wrong number of names".into());
                }
                let sub = if scope.len() == 2 || (scope.len() == 1 && f == "subscriptionresourceid") { scope[0].as_str() } else { "current" };
                let mut id = format!("/subscriptions/{sub}");
                if f == "resourceid" {
                    id.push_str(&format!("/resourceGroups/{}", scope.last().map(String::as_str).unwrap_or("current")));
                }
                id.push_str(&format!("/providers/{}", types[0]));
                for (t, n) in types[1..].iter().zip(names) {
                    id.push_str(&format!("/{t}/{n}"));
                }
                Ok(Value::String(id))
            }
            "range" => {
                let (start, count) = (arg(0)?.as_i64().ok_or("range() start")?, arg(1)?.as_i64().ok_or("range() count")?);
                if !(0..=10_000).contains(&count) {
                    return Err("range() count out of bounds".into());
                }
                Ok(Value::Array((start..start + count).map(Value::from).collect()))
            }
            "union" => {
                let vs = all()?;
                if vs.iter().all(Value::is_object) {
                    let mut m = Map::new();
                    for v in vs {
                        m.extend(v.as_object().cloned().unwrap_or_default());
                    }
                    Ok(Value::Object(m))
                } else {
                    Err("union() of arrays".into())
                }
            }
            "shallowmerge" => {
                let a = arg(0)?;
                let mut m = Map::new();
                for v in a.as_array().ok_or("shallowMerge() of a non-array")? {
                    m.extend(v.as_object().cloned().unwrap_or_default());
                }
                Ok(Value::Object(m))
            }
            other => Err(format!("{other}() is not read by the importer")),
        }
    }
}

fn truthy(v: &Value) -> Result<bool, Unresolved> {
    match v {
        Value::Bool(b) => Ok(*b),
        Value::String(s) if s.eq_ignore_ascii_case("true") => Ok(true),
        Value::String(s) if s.eq_ignore_ascii_case("false") => Ok(false),
        Value::Number(n) => Ok(n.as_f64().is_some_and(|x| x != 0.0)),
        _ => Err("a condition is not true or false".into()),
    }
}

/// ARM's equals() compares strings case-sensitively; templates that test SKUs often differ only in
/// case, so this compares strings ignoring case. Only used to decide what to read, never to price.
fn loose_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(x), Value::String(y)) => x.eq_ignore_ascii_case(y),
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

/// A value as text, the way concat() and format() print it.
pub fn text(v: &Value) -> Result<String, Unresolved> {
    match v {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        Value::Null => Ok(String::new()),
        _ => Err("an object or array where text was expected".into()),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Str(String),
    Num(i64),
    Call(String, Vec<Node>),
    Prop(Box<Node>, String),
    Index(Box<Node>, Box<Node>),
}

const MAX_PARSE_DEPTH: usize = 64;

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Self {
        Parser { s: s.as_bytes(), i: 0, depth: 0 }
    }

    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> Result<(), String> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("expected '{}'", c as char))
        }
    }

    fn parse_all(mut self) -> Result<Node, String> {
        let n = self.expr()?;
        if self.peek().is_some() {
            return Err("unexpected text after the expression".into());
        }
        Ok(n)
    }

    fn expr(&mut self) -> Result<Node, String> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err("expression is nested too deeply".into());
        }
        self.depth += 1;
        let res = self.expr_inner();
        self.depth -= 1;
        res
    }

    fn expr_inner(&mut self) -> Result<Node, String> {
        let mut n = self.primary()?;
        let mut links = 0;
        loop {
            if matches!(self.peek(), Some(b'.' | b'[')) {
                links += 1;
                if links > MAX_PARSE_DEPTH {
                    return Err("too many property or index accesses".into());
                }
            }
            match self.peek() {
                Some(b'.') => {
                    self.i += 1;
                    // Bicep's safe-dereference `.?` is not emitted in ARM JSON, but tolerate it.
                    if self.peek() == Some(b'?') {
                        self.i += 1;
                    }
                    let name = self.ident()?;
                    n = Node::Prop(Box::new(n), name);
                }
                Some(b'[') => {
                    self.i += 1;
                    let idx = self.expr()?;
                    self.eat(b']')?;
                    n = Node::Index(Box::new(n), Box::new(idx));
                }
                _ => return Ok(n),
            }
        }
    }

    fn ident(&mut self) -> Result<String, String> {
        self.ws();
        let start = self.i;
        while self.i < self.s.len() && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_' || self.s[self.i] == b'$') {
            self.i += 1;
        }
        if start == self.i {
            return Err("expected a name".into());
        }
        Ok(String::from_utf8_lossy(&self.s[start..self.i]).into_owned())
    }

    fn primary(&mut self) -> Result<Node, String> {
        match self.peek() {
            Some(b'\'') => {
                self.i += 1;
                let mut out = Vec::new();
                loop {
                    match self.s.get(self.i) {
                        None => return Err("unterminated string".into()),
                        Some(b'\'') if self.s.get(self.i + 1) == Some(&b'\'') => {
                            out.push(b'\'');
                            self.i += 2;
                        }
                        Some(b'\'') => {
                            self.i += 1;
                            break;
                        }
                        Some(&c) => {
                            out.push(c);
                            self.i += 1;
                        }
                    }
                }
                Ok(Node::Str(String::from_utf8_lossy(&out).into_owned()))
            }
            Some(c) if c.is_ascii_digit() || c == b'-' => {
                let start = self.i;
                self.i += 1;
                while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                    self.i += 1;
                }
                let t = String::from_utf8_lossy(&self.s[start..self.i]).into_owned();
                t.parse().map(Node::Num).map_err(|_| format!("bad number '{t}'"))
            }
            Some(_) => {
                let name = self.ident()?;
                self.eat(b'(')?;
                let mut args = Vec::new();
                if self.peek() != Some(b')') {
                    loop {
                        args.push(self.expr()?);
                        if self.peek() == Some(b',') {
                            self.i += 1;
                        } else {
                            break;
                        }
                    }
                }
                self.eat(b')')?;
                Ok(Node::Call(name, args))
            }
            None => Err("empty expression".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scope() -> Scope {
        let tpl = json!({
            "parameters": {
                "prefix": {"type": "string", "defaultValue": "app"},
                "vmSize": {"type": "string"},
                "location": {"type": "string", "defaultValue": "[resourceGroup().location]"},
                "tier": {"type": "string", "defaultValue": "[if(equals(parameters('prefix'), 'app'), 'Premium', 'Standard')]"}
            },
            "variables": {"name": "[format('{0}-fw', parameters('prefix'))]", "sizes": ["a", "b"]}
        });
        Scope::for_template(&tpl, BTreeMap::new(), Some("eastus2".into()))
    }

    #[test]
    fn reads_parameters_variables_and_functions() {
        let s = scope();
        assert_eq!(s.eval(&json!("[variables('name')]")).unwrap(), json!("app-fw"));
        assert_eq!(s.eval(&json!("[parameters('location')]")).unwrap(), json!("eastus2"));
        assert_eq!(s.eval(&json!("[parameters('tier')]")).unwrap(), json!("Premium"));
        assert_eq!(s.eval(&json!("[variables('sizes')[1]]")).unwrap(), json!("b"));
        assert_eq!(s.eval(&json!("[concat('a', '-', 'b''s')]")).unwrap(), json!("a-b's"));
        assert_eq!(s.eval(&json!("[not(empty(parameters('prefix')))]")).unwrap(), json!(true));
        assert_eq!(s.eval(&json!("[[literal]")).unwrap(), json!("[literal]"));
        assert_eq!(
            s.eval(&json!("[resourceId('Microsoft.Network/virtualNetworks/subnets', 'hub', 'app')]")).unwrap(),
            json!("/subscriptions/current/resourceGroups/current/providers/Microsoft.Network/virtualNetworks/hub/subnets/app")
        );
        assert_eq!(s.eval(&json!("[resourceId('rg-net', 'Microsoft.Sql/servers', 'sql1')]")).unwrap(), json!("/subscriptions/current/resourceGroups/rg-net/providers/Microsoft.Sql/servers/sql1"));
        assert_eq!(s.eval(&json!("plain")).unwrap(), json!("plain"));
    }

    #[test]
    fn unresolved_values_say_why() {
        let s = scope();
        assert!(s.eval(&json!("[parameters('vmSize')]")).unwrap_err().contains("vmSize"));
        assert!(s.eval(&json!("[uniqueString(resourceGroup().id)]")).is_err());
        let no_region = Scope::for_template(&json!({"parameters": {"location": {"type": "string", "defaultValue": "[resourceGroup().location]"}}}), BTreeMap::new(), None);
        assert!(no_region.eval(&json!("[parameters('location')]")).unwrap_err().contains("pick a region"));
    }
}
