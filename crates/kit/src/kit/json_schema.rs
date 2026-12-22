//! A form's schema read from JSON Schema (aio's `useForm` with a Zod,
//! Valibot or ArkType object): each of those exports one
//! (`z.toJSONSchema`, `@valibot/to-json-schema`, ArkType's
//! `toJsonSchema()`), so one file serves the TypeScript client and the Rust
//! form. Read once (`include_str!` at build time, or a file at run time);
//! a keyword it can't check is refused there, never skipped. What the
//! library ran as code (`.refine`, `.transform`) is a typed Rust step on
//! the field ([`Schema::before`], [`Schema::after`]) or on the whole value
//! ([`Schema::check`], [`Schema::then`]).
use super::forms::FieldOf;
use super::pattern::{Pattern, Unicode};
use super::schema::{Parse, ParseFn, Rule, Schema};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Mutex;

/// What only describes (no rule to check).
const NOTES: &[&str] = &[
    "title",
    "description",
    "default",
    "examples",
    "$comment",
    "readOnly",
    "writeOnly",
    "deprecated",
    "$schema",
    "$id",
    "$anchor",
    // An annotation in JSON Schema 2020-12; Zod writes the check as a `pattern` too.
    "contentEncoding",
];

/// The formats checked when the schema has no `pattern` of its own (Valibot's).
const FORMATS: &[(&str, &str)] = &[
    ("email", "email address"),
    ("uri", "URL"),
    ("url", "URL"),
    ("uuid", "UUID"),
    ("date", "date"),
    ("date-time", "date and time"),
    ("time", "time"),
    ("ipv4", "IPv4 address"),
    ("ipv6", "IPv6 address"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ty {
    Text,
    Number,
    Integer,
    Bool,
    List,
    Object,
    Null,
}

/// What is said of a value that fails: the message, and how far it got
/// (0: the wrong type, 1: not the literal asked for or a field missing,
/// 2: anything else),
/// which picks the alternative a union's message comes from.
type Fail = (Msg, u8);

/// A problem's message: the schema's own, or what broke, worded once the
/// check is done (by the app's [`Schema::says`], else in plain English).
#[derive(Clone, Debug, PartialEq)]
enum Msg {
    Own(String),
    Broke(Said),
}

/// What a JSON Schema check found wrong, for a message in the app's words
/// or language ([`Schema::says`], [`Said::table`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Said {
    /// The keyword broken: `type`, `required`, `minLength`, `maxLength`,
    /// `minimum`, `maximum`, `exclusiveMinimum`, `exclusiveMaximum`,
    /// `multipleOf`, `format`, `pattern`, `enum`, `const`, `minItems`,
    /// `maxItems`, `uniqueItems`, `minProperties`, `maxProperties`,
    /// `anyOf`, `oneOf`.
    pub keyword: &'static str,
    /// What it asks: `3`, `email`, `integer` (for `type` and `required`:
    /// the type), the pattern, the members (`free, pro`); `""` for a union.
    pub limit: String,
    /// For `type`, the value's: `string`, `number`, `boolean`, `array`,
    /// `object` or `null`; else `""`.
    pub got: &'static str,
    /// aio-rs's own words: `At least 3 characters`.
    pub plain: String,
}

impl Said {
    /// The messages of a table, for [`Schema::says`]: a JSON object of
    /// `keyword` or `keyword.limit` (`format.email`, `type.integer`) to a
    /// text where `{limit}` and `{got}` stand for those, and `got.<type>`
    /// for how `{got}` is said (`"got.number": "Zahl"`). A keyword it
    /// lacks keeps its plain message. `tests/fixtures/forms/gen.ts` writes
    /// one from a Zod locale (`z.locales.de()`).
    pub fn table(json: &str) -> Result<impl Fn(&Said) -> Option<String> + 'static, String> {
        let t: HashMap<String, String> = serde_json::from_str(json).map_err(|e| format!("messages: {e}"))?;
        Ok(move |s: &Said| {
            let m = t.get(&format!("{}.{}", s.keyword, s.limit)).or_else(|| t.get(s.keyword))?;
            let got = t.get(&format!("got.{}", s.got)).map_or(s.got, String::as_str);
            Some(m.replace("{limit}", &s.limit).replace("{got}", got))
        })
    }
}

/// What a check found, unworded: `keyword` asked `limit`.
fn broke(keyword: &'static str, limit: impl ToString, plain: impl Into<String>) -> Msg {
    Msg::Broke(Said { keyword, limit: limit.to_string(), got: "", plain: plain.into() })
}

/// The app's wording of a problem ([`Schema::says`]).
type Says = Rc<dyn Fn(&Said) -> Option<String>>;

/// `m` in words: the schema's own, the app's, or plain English.
fn worded(m: Msg, says: Option<&Says>) -> String {
    match m {
        Msg::Own(s) => s,
        Msg::Broke(b) => says.and_then(|f| f(&b)).unwrap_or(b.plain),
    }
}

fn ty_name(t: Option<&Ty>) -> &'static str {
    match t {
        Some(Ty::Text) => "string",
        Some(Ty::Number) => "number",
        Some(Ty::Integer) => "integer",
        Some(Ty::Bool) => "boolean",
        Some(Ty::List) => "array",
        Some(Ty::Object) => "object",
        Some(Ty::Null) => "null",
        None => "",
    }
}

/// The JSON type of `v`.
fn got(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[derive(Debug, Default)]
struct Check {
    types: Vec<Ty>,
    min_len: Option<u64>,
    max_len: Option<u64>,
    /// Each `pattern`: its source and the compiled one.
    patterns: Vec<(String, Pattern)>,
    format: Option<&'static str>,
    min: Option<Value>,
    max: Option<Value>,
    xmin: Option<Value>,
    xmax: Option<Value>,
    multiple_of: Option<Value>,
    one_of: Option<Vec<Value>>,
    items: Option<Box<Check>>,
    prefix: Vec<Check>,
    min_items: Option<u64>,
    max_items: Option<u64>,
    unique: bool,
    props: Vec<(&'static str, Check)>,
    required: Vec<String>,
    /// `additionalProperties`: none (any), `false` (dropped), or their rule.
    extra: Option<Option<Box<Check>>>,
    keys: Option<Box<Check>>,
    min_props: Option<u64>,
    max_props: Option<u64>,
    /// `anyOf` / `oneOf` (`exactly_one`).
    any: Vec<Check>,
    exactly_one: bool,
    /// `allOf`, and a `$ref` (`#`, `#/$defs/..`) beside other keywords.
    all: Vec<Check>,
    refer: Option<String>,
    /// `errorMessage` (ajv-errors): one for all, or one per keyword; ArkType's `message`.
    says: Option<Value>,
}

/// A field's name as a form problem names it: each name kept once.
fn named(name: &str) -> &'static str {
    static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let names = names.get_or_insert_with(HashSet::new);
    match names.get(name) {
        Some(n) => n,
        None => {
            let n: &'static str = Box::leak(name.into());
            names.insert(n);
            n
        }
    }
}

fn num(v: &Value, k: &str) -> Result<Value, String> {
    v.is_number().then(|| v.clone()).ok_or_else(|| format!("{k}: a number"))
}

fn count(v: &Value, k: &str) -> Result<u64, String> {
    v.as_u64().ok_or_else(|| format!("{k}: a count"))
}

fn ty(t: &str) -> Result<Ty, String> {
    Ok(match t {
        "string" => Ty::Text,
        "number" => Ty::Number,
        "integer" => Ty::Integer,
        "boolean" => Ty::Bool,
        "array" => Ty::List,
        "object" => Ty::Object,
        "null" => Ty::Null,
        t => return Err(format!("type {t}: not a JSON Schema type")),
    })
}

fn list<'a>(v: &'a Value, at: &str) -> Result<&'a Vec<Value>, String> {
    v.as_array().ok_or_else(|| format!("{at}: a list"))
}

/// A schema's rules (`at`: where, for what is refused; `refs`: each `$ref` met).
fn check(s: &Value, at: &str, refs: &mut Vec<(String, String)>, u: Unicode) -> Result<Check, String> {
    let mut c = Check::default();
    let o = match s {
        Value::Bool(true) => return Ok(c),
        s => s.as_object().ok_or_else(|| format!("{at}: not a schema"))?,
    };
    let mut format = None;
    for (k, v) in o {
        let k = k.as_str();
        let at = format!("{at}: {k}");
        let mut sub = |v: &Value| check(v, &at, refs, u);
        match k {
            _ if NOTES.contains(&k) => {}
            "type" => {
                c.types = match v {
                    Value::Array(ts) if ts.is_empty() => return Err(format!("{at}: at least one type")),
                    Value::Array(ts) => {
                        ts.iter().map(|t| ty(t.as_str().unwrap_or_default())).collect::<Result<_, _>>()?
                    }
                    t => vec![ty(t.as_str().unwrap_or_default())?],
                }
            }
            // OpenAPI 3.0 (Zod's `target: "openapi-3.0"`).
            "nullable" => match v {
                Value::Bool(true) => c.types.push(Ty::Null),
                Value::Bool(false) => {}
                _ => return Err(format!("{at}: a boolean")),
            },
            "minLength" => c.min_len = Some(count(v, &at)?),
            "maxLength" => c.max_len = Some(count(v, &at)?),
            "pattern" => {
                let src = v.as_str().ok_or_else(|| format!("{at}: a text"))?;
                c.patterns.push((src.to_string(), Pattern::new(src, u).map_err(|e| format!("{at}: {e}"))?));
            }
            "format" => format = Some(v.as_str().ok_or_else(|| format!("{at}: a text"))?),
            "minimum" => c.min = Some(num(v, &at)?),
            "maximum" => c.max = Some(num(v, &at)?),
            "exclusiveMinimum" => c.xmin = Some(num(v, &at)?),
            "exclusiveMaximum" => c.xmax = Some(num(v, &at)?),
            "multipleOf" => {
                v.as_f64().filter(|m| *m > 0.0).ok_or_else(|| format!("{at}: more than 0"))?;
                c.multiple_of = Some(v.clone());
            }
            "enum" => {
                let values = list(v, &at)?;
                if values.is_empty() {
                    return Err(format!("{at}: at least one value"));
                }
                c.one_of = Some(values.clone());
            }
            "const" => c.one_of = Some(vec![v.clone()]),
            "items" if v.is_array() => c.prefix = list(v, &at)?.iter().map(sub).collect::<Result<_, _>>()?,
            "items" | "additionalItems" => c.items = Some(Box::new(sub(v)?)),
            "prefixItems" => c.prefix = list(v, &at)?.iter().map(sub).collect::<Result<_, _>>()?,
            "minItems" => c.min_items = Some(count(v, &at)?),
            "maxItems" => c.max_items = Some(count(v, &at)?),
            "uniqueItems" => c.unique = v.as_bool().ok_or_else(|| format!("{at}: a boolean"))?,
            "properties" => {
                let props = v.as_object().ok_or_else(|| format!("{at}: not an object"))?;
                c.props = props
                    .iter()
                    .map(|(n, s)| Ok((named(n), check(s, &format!("{at}.{n}"), refs, u)?)))
                    .collect::<Result<_, String>>()?;
            }
            "required" => {
                c.required = list(v, &at)?
                    .iter()
                    .map(|r| r.as_str().map(str::to_string).ok_or_else(|| format!("{at}: each a field name")))
                    .collect::<Result<_, _>>()?;
            }
            "additionalProperties" => {
                c.extra = Some(match v {
                    Value::Bool(false) => None,
                    v => Some(Box::new(sub(v)?)),
                })
            }
            "propertyNames" => c.keys = Some(Box::new(sub(v)?)),
            "minProperties" => c.min_props = Some(count(v, &at)?),
            "maxProperties" => c.max_props = Some(count(v, &at)?),
            "anyOf" | "oneOf" => {
                let rules = list(v, &at)?;
                if rules.is_empty() {
                    return Err(format!("{at}: at least one rule"));
                }
                c.any = rules.iter().map(sub).collect::<Result<_, _>>()?;
                c.exactly_one = k == "oneOf";
            }
            "allOf" => {
                let rules = list(v, &at)?;
                if rules.is_empty() {
                    return Err(format!("{at}: at least one rule"));
                }
                c.all.extend(rules.iter().map(sub).collect::<Result<Vec<_>, _>>()?);
            }
            "$ref" => {
                let to = v.as_str().ok_or_else(|| format!("{at}: a text"))?.to_string();
                refs.push((to.clone(), at));
                c.all.push(Check { refer: Some(to), ..Check::default() });
            }
            "errorMessage" => c.says = Some(v.clone()),
            "message" if v.is_string() => c.says = c.says.take().or(Some(v.clone())),
            k => return Err(format!("{at}: `{k}` is not a keyword aio-rs checks: no rule may be skipped")),
        }
    }
    // A `pattern` beside a `format` is the library's own check of it (Zod's,
    // ArkType's): the format is then only its name.
    let patterned = !c.patterns.is_empty() || c.all.iter().any(|a| !a.patterns.is_empty());
    if let Some(f) = format.filter(|_| !patterned) {
        let known = FORMATS.iter().find(|(k, _)| *k == f);
        c.format = Some(known.ok_or_else(|| format!("{at}: format {f}: not one aio-rs checks"))?.0);
    }
    Ok(c)
}

/// A JSON Schema read: its rules by `$ref` (`#`: the form's object).
struct Doc {
    defs: HashMap<String, Check>,
}

/// The rules a `$ref` names that run on the same value (not a field's, an item's).
fn same_value<'a>(c: &'a Check, out: &mut Vec<&'a str>) {
    out.extend(c.refer.as_deref());
    c.all.iter().chain(&c.any).for_each(|a| same_value(a, out));
}

fn doc(text: &str, u: Unicode) -> Result<Doc, String> {
    let s: Value = serde_json::from_str(text).map_err(|e| format!("JSON Schema: {e}"))?;
    let mut top = s.as_object().ok_or("JSON Schema: not an object")?.clone();
    let mut refs = vec![];
    let mut defs = HashMap::new();
    for key in ["$defs", "definitions"] {
        for (n, d) in top.remove(key).as_ref().and_then(Value::as_object).into_iter().flatten() {
            let at = format!("#/{key}/{n}");
            defs.insert(at.clone(), check(d, &format!("JSON Schema {at}"), &mut refs, u)?);
        }
    }
    let root = check(&Value::Object(top), "JSON Schema", &mut refs, u)?;
    defs.insert("#".into(), root);
    if let Some((to, at)) = refs.iter().find(|(to, _)| !defs.contains_key(to)) {
        return Err(format!("{at} {to}: not a `#`, `#/$defs/..` or `#/definitions/..` of this schema"));
    }
    // A `$ref` loop on one value would never end: refused here.
    for start in defs.keys() {
        let (mut seen, mut todo) = (HashSet::new(), vec![start.as_str()]);
        while let Some(at) = todo.pop() {
            let mut next = vec![];
            same_value(&defs[at], &mut next);
            if next.contains(&start.as_str()) {
                return Err(format!("JSON Schema {start}: a $ref loop that checks nothing"));
            }
            todo.extend(next.into_iter().filter(|n| seen.insert(*n)));
        }
    }
    // A rule beside the fields (a union, an `allOf`, an `enum`) would go unchecked: refused.
    let top = &defs["#"];
    let plain = |c: &Check| c.any.is_empty() && c.one_of.is_none() && c.types.iter().all(|t| *t == Ty::Object);
    let form = form_of(&defs);
    if form.props.is_empty() || !form.all.is_empty() || !plain(form) || !plain(top) {
        return Err("JSON Schema: not a form's: one object, its fields in `properties`".into());
    }
    Ok(Doc { defs })
}

/// The form's object: the top, or the one its lone `$ref` names.
fn form_of(defs: &HashMap<String, Check>) -> &Check {
    let top = &defs["#"];
    match &top.all[..] {
        [Check { refer: Some(r), .. }] if top.props.is_empty() => &defs[r],
        _ => top,
    }
}

/// The message for a broken `keyword`: the schema's own (`errorMessage`), else `m`.
fn said(c: &Check, keyword: &str, m: Msg) -> Msg {
    match &c.says {
        Some(Value::String(s)) => Msg::Own(s.clone()),
        Some(Value::Object(o)) => o.get(keyword).and_then(Value::as_str).map_or(m, |s| Msg::Own(s.to_string())),
        _ => m,
    }
}

fn show(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

/// `n` as a whole number, exactly: `i128` holds every `i64` and `u64`, and a
/// whole `f64` up to 2^53 (its neighbours past that aren't numbers an `f64`
/// has).
fn whole(n: &serde_json::Number) -> Option<i128> {
    match (n.as_i64(), n.as_u64()) {
        (Some(i), _) => Some(i128::from(i)),
        (_, Some(u)) => Some(i128::from(u)),
        _ => {
            let f = n.as_f64()?;
            (f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_992.0).then_some(f as i128)
        }
    }
}

/// `a` and `b` as JSON Schema values (pure): numbers by their value (`1`
/// and `1.0` are one number), lists and objects item by item (an object's
/// keys in any order), anything else as written.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => match (whole(a), whole(b)) {
            (Some(a), Some(b)) => a == b,
            _ => a.as_f64() == b.as_f64(),
        },
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// `a` and `b` in order: whole numbers exactly (an `f64` can't tell
/// neighbours past 2^53 apart), others by value.
fn order(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    let (Value::Number(a), Value::Number(b)) = (a, b) else { return None };
    match (whole(a), whole(b)) {
        (Some(a), Some(b)) => Some(a.cmp(&b)),
        _ => a.as_f64()?.partial_cmp(&b.as_f64()?),
    }
}

/// `n` as `(digits, exponent)`: `12.5` is `(125, -1)` (pure).
fn decimal(n: &serde_json::Number) -> Option<(i128, i32)> {
    let s = n.to_string();
    let (m, e) = s.split_once(['e', 'E']).unwrap_or((&s, "0"));
    let (whole, part) = m.split_once('.').unwrap_or((m, ""));
    let e: i32 = e.parse().ok()?;
    Some((format!("{whole}{part}").parse().ok()?, e.checked_sub(part.len() as i32)?))
}

/// The digits of two [`decimal`]s at one exponent (pure).
fn same_scale(a: (i128, i32), b: (i128, i32)) -> Option<(i128, i128)> {
    let e = a.1.min(b.1);
    let at = |(d, x): (i128, i32)| d.checked_mul(10i128.checked_pow(x.abs_diff(e))?);
    Some((at(a)?, at(b)?))
}

/// Whether `n` is a multiple of `by` (a number the schema kept, more than
/// 0): by the exact remainder of the decimals written, `148148.05` of
/// `0.01`; only what no `i128` holds as an `f64` says.
fn multiple(n: &serde_json::Number, by: &Value) -> bool {
    let Value::Number(m) = by else { return true };
    if let (Some(a), Some(b)) = (whole(n), whole(m)) {
        return b != 0 && a % b == 0;
    }
    if let Some((a, b)) = decimal(n).zip(decimal(m)).and_then(|(a, b)| same_scale(a, b)) {
        return b != 0 && a % b == 0;
    }
    match (n.as_f64(), m.as_f64()) {
        (Some(f), Some(m)) if m != 0.0 => ((f / m) - (f / m).round()).abs() <= 1e-9,
        _ => true,
    }
}

impl Check {
    fn nullable(&self, d: &Doc) -> bool {
        self.types.contains(&Ty::Null)
            || self.one_of.as_ref().is_some_and(|e| e.contains(&Value::Null))
            || self.any.iter().any(|a| a.nullable(d))
            || self.all.iter().any(|a| a.refer.is_some() && a.nullable(d))
            || self.refer.as_ref().is_some_and(|r| d.defs[r].nullable(d))
    }
}

/// `v` as `c`'s type: a form holds text, so `"36"` is 36 for a number,
/// `""` is no value unless the field is text (pure).
fn coerce(c: &Check, v: Value) -> Result<Option<Value>, Fail> {
    let wants = |t| c.types.is_empty() || c.types.contains(&t);
    let wrong = |plain: &str| {
        let b = Said { keyword: "type", limit: ty_name(c.types.first()).into(), got: "string", plain: plain.into() };
        (said(c, "type", Msg::Broke(b)), 0)
    };
    Ok(match v {
        Value::Null => None,
        // An untyped `enum` (Valibot's `picklist([1, 2])`): the text is the
        // member it spells, a number or a boolean as well as a string.
        Value::String(s) if c.types.is_empty() && c.one_of.is_some() => {
            let all = c.one_of.as_deref().unwrap_or_default();
            let read = serde_json::from_str::<Value>(s.trim()).ok();
            let spelled = |m: &&Value| m.as_str().map_or_else(|| read.as_ref().is_some_and(|r| same(r, m)), |t| t == s);
            match all.iter().find(|m| m.is_string() && m.as_str() == Some(&s)).or_else(|| all.iter().find(spelled)) {
                Some(m) => Some(m.clone()),
                None if s.trim().is_empty() => None,
                None => Some(Value::String(s)),
            }
        }
        Value::String(s) if wants(Ty::Text) => Some(Value::String(s)),
        Value::String(s) if s.trim().is_empty() => None,
        Value::String(s) if wants(Ty::Integer) || wants(Ty::Number) => {
            let t = s.trim();
            // A whole number as written is kept exactly: an `f64` rounds one
            // past 2^53.
            if let Ok(i) = t.parse::<i64>() {
                Some(Value::from(i))
            } else if let Ok(u) = t.parse::<u64>() {
                Some(Value::from(u))
            } else {
                let n: f64 = t.parse().map_err(|_| wrong("A number"))?;
                match n.fract() == 0.0 && n.abs() < 9e15 {
                    true => Some(Value::from(n as i64)),
                    false => Some(serde_json::Number::from_f64(n).map(Value::Number).ok_or_else(|| wrong("A number"))?),
                }
            }
        }
        Value::String(s) if wants(Ty::Bool) => match s.trim() {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => return Err(wrong("true or false")),
        },
        v => Some(v),
    })
}

/// `v` read as `c` says: its value as the app gets it (none: no value),
/// or why not (pure).
fn read(d: &Doc, c: &Check, v: Value) -> Result<Option<Value>, Fail> {
    if let Some(r) = &c.refer {
        return read(d, &d.defs[r], v);
    }
    // An empty input of a nullable field (Zod's `.nullable()`) is null.
    if matches!(&v, Value::String(s) if s.trim().is_empty()) && c.nullable(d) {
        return Ok(None);
    }
    let Some(mut v) = coerce(c, v)? else { return Ok(None) };
    for a in &c.all {
        match read(d, a, v)? {
            Some(x) => v = x,
            None => return Ok(None),
        }
    }
    let v = own(d, c, v)?;
    if c.any.is_empty() {
        return Ok(Some(v));
    }
    let (mut won, mut wins, mut fails) = (None, 0, vec![]);
    for a in &c.any {
        match read(d, a, v.clone()) {
            Ok(x) => {
                wins += 1;
                won = won.or(Some(x));
                if !c.exactly_one {
                    break;
                }
            }
            Err(f) => fails.push(f),
        }
    }
    let k = if c.exactly_one { "oneOf" } else { "anyOf" };
    match won {
        Some(_) if wins > 1 => Err((said(c, k, broke(k, "", "Fits more than one of its forms")), 2)),
        Some(x) => Ok(x),
        // The alternative that got furthest says why; a tie, the union.
        None => {
            let best = fails.iter().map(|f| f.1).max().unwrap_or_default();
            let mut top = fails.into_iter().filter(|f| f.1 == best);
            match (top.next(), top.next()) {
                (Some((m, l)), None) => Err((said(c, k, m), l)),
                _ => Err((said(c, k, broke(k, "", "Not an allowed value")), best)),
            }
        }
    }
}

/// `v` (of the right shape) checked by `c`'s own keywords; its items and
/// fields read in turn (pure).
fn own(d: &Doc, c: &Check, v: Value) -> Result<Value, Fail> {
    let no =
        |k: &'static str, limit: &dyn ToString, plain: String| Err((said(c, k, broke(k, limit.to_string(), plain)), 2));
    let is = |t: Ty| match (t, &v) {
        (Ty::Text, Value::String(_))
        | (Ty::Bool, Value::Bool(_))
        | (Ty::List, Value::Array(_))
        | (Ty::Object, Value::Object(_))
        | (Ty::Null, Value::Null)
        | (Ty::Number, Value::Number(_)) => true,
        (Ty::Integer, Value::Number(n)) => n.as_f64().is_some_and(|f| f.fract() == 0.0),
        _ => false,
    };
    if !c.types.is_empty() && !c.types.iter().any(|t| is(*t)) {
        let plain = match c.types[0] {
            Ty::Integer if v.is_number() => "A whole number",
            Ty::Integer | Ty::Number => "A number",
            Ty::Bool => "true or false",
            Ty::List => "A list",
            Ty::Object => "An object",
            Ty::Text => "Text",
            Ty::Null => "Nothing",
        };
        let b = Said { keyword: "type", limit: ty_name(c.types.first()).into(), got: got(&v), plain: plain.into() };
        return Err((said(c, "type", Msg::Broke(b)), 0));
    }
    if let Some(e) = c.one_of.as_ref().filter(|e| !e.iter().any(|m| same(m, &v))) {
        let k = if e.len() == 1 { "const" } else { "enum" };
        let all = e.iter().map(show).collect::<Vec<_>>().join(", ");
        return Err((said(c, k, broke(k, &all, format!("One of: {all}"))), 1));
    }
    match v {
        Value::String(ref s) => {
            let n = s.chars().count() as u64;
            let chars = |m: u64| if m == 1 { "character" } else { "characters" };
            if let Some(m) = c.min_len.filter(|m| n < *m) {
                return no("minLength", &m, format!("At least {m} {}", chars(m)));
            }
            if let Some(m) = c.max_len.filter(|m| n > *m) {
                return no("maxLength", &m, format!("At most {m} {}", chars(m)));
            }
            if let Some(f) = c.format.filter(|f| !formatted(f, s)) {
                let name = FORMATS.iter().find(|(k, _)| *k == f).map_or(f, |(_, n)| n);
                return no("format", &f, format!("Not a valid {name}"));
            }
            if let Some((src, _)) = c.patterns.iter().find(|(_, p)| !p.found(s)) {
                return no("pattern", src, "Not in the expected form".into());
            }
            Ok(v)
        }
        Value::Number(ref n) => {
            let bounds = [
                (&c.min, "minimum", "At least"),
                (&c.max, "maximum", "At most"),
                (&c.xmin, "exclusiveMinimum", "More than"),
                (&c.xmax, "exclusiveMaximum", "Less than"),
            ];
            for (b, k, says) in bounds {
                let Some(bv) = b else { continue };
                let broken = match order(&v, bv) {
                    Some(o) => match k {
                        "minimum" => o.is_lt(),
                        "maximum" => o.is_gt(),
                        "exclusiveMinimum" => o.is_le(),
                        _ => o.is_ge(),
                    },
                    None => false,
                };
                if broken {
                    return no(k, &show(bv), format!("{says} {}", show(bv)));
                }
            }
            if let Some(m) = c.multiple_of.as_ref().filter(|m| !multiple(n, m)) {
                let by = m.as_f64().unwrap_or_default();
                return no("multipleOf", m, format!("A multiple of {by}"));
            }
            Ok(v)
        }
        Value::Array(a) => {
            let n = a.len() as u64;
            if let Some(m) = c.min_items.filter(|m| n < *m) {
                return no("minItems", &m, format!("At least {m} items"));
            }
            if let Some(m) = c.max_items.filter(|m| n > *m) {
                return no("maxItems", &m, format!("At most {m} items"));
            }
            let mut out = Vec::with_capacity(a.len());
            for (i, x) in a.into_iter().enumerate() {
                let Some(it) = c.prefix.get(i).or(c.items.as_deref()) else {
                    out.push(x);
                    continue;
                };
                match read(d, it, x).map_err(|(m, l)| (said(c, "items", m), l))? {
                    Some(x) => out.push(x),
                    None if it.nullable(d) => out.push(Value::Null),
                    None => {
                        return Err((
                            said(it, "required", broke("required", ty_name(it.types.first()), "Required")),
                            1,
                        ));
                    }
                }
            }
            if c.unique && out.iter().enumerate().any(|(i, x)| out[..i].iter().any(|y| same(y, x))) {
                return no("uniqueItems", &"", "No item twice".into());
            }
            Ok(Value::Array(out))
        }
        Value::Object(m) => {
            let (out, mut bad) = object(d, c, &m);
            match bad.iter().map(|b| b.1.1).min() {
                Some(l) => Err((bad.swap_remove(0).1.0, l)),
                None => Ok(Value::Object(out)),
            }
        }
        v => Ok(v),
    }
}

/// A problem in an object: on the field it names (none: the object as a whole).
type Bad = (Option<&'static str>, Fail);

/// An object's fields read: what passed, and each problem by the field it
/// is on (none: the object as a whole) (pure).
fn object(d: &Doc, c: &Check, m: &Map<String, Value>) -> (Map<String, Value>, Vec<Bad>) {
    let (mut out, mut bad) = (Map::new(), vec![]);
    for (name, f) in &c.props {
        match prop(d, c, name, f, m.get(*name)) {
            Err(e) => bad.push((Some(*name), e)),
            Ok(Some(v)) => _ = out.insert(name.to_string(), v),
            Ok(None) => {}
        }
    }
    rest(d, c, m, &mut out, &mut bad);
    (out, bad)
}

/// Field `name` (rule `f`) of object `c`, `given` or not: its value (none:
/// left out), or its problem (pure).
fn prop(d: &Doc, c: &Check, name: &str, f: &Check, given: Option<&Value>) -> Result<Option<Value>, Fail> {
    let required = c.required.iter().any(|r| r == name);
    match read(d, f, given.cloned().unwrap_or(Value::Null))? {
        // Required but nullable (Zod's `.nullable()`): an empty input is its null.
        None if required && given.is_some() && f.nullable(d) => Ok(Some(Value::Null)),
        None if required => {
            let own = match c.says.as_ref().and_then(|s| s.get("required")) {
                Some(Value::String(s)) => Some(Msg::Own(s.clone())),
                Some(by) => by.get(name).and_then(Value::as_str).map(|s| Msg::Own(s.to_string())),
                None => None,
            };
            let plain = || said(f, "required", broke("required", ty_name(f.types.first()), "Required"));
            Err((own.unwrap_or_else(plain), 1))
        }
        v => Ok(v),
    }
}

/// What object `c` says beside its fields: required names it hasn't,
/// the other keys, how many there are (pure).
fn rest(d: &Doc, c: &Check, m: &Map<String, Value>, out: &mut Map<String, Value>, bad: &mut Vec<Bad>) {
    for r in c.required.iter().filter(|r| !c.props.iter().any(|(n, _)| n == r) && !m.contains_key(*r)) {
        bad.push((None, (said(c, "required", broke("required", r, format!("{r}: Required"))), 1)));
    }
    // `propertyNames` checks every key in the instance, declared fields included.
    if let Some(kc) = c.keys.as_ref() {
        for k in m.keys() {
            if let Some(e) = read(d, kc, Value::String(k.clone())).err() {
                bad.push((None, e));
            }
        }
    }
    for (k, v) in m.iter().filter(|(k, _)| !c.props.iter().any(|(n, _)| n == k)) {
        match &c.extra {
            None => _ = out.insert(k.clone(), v.clone()),
            Some(None) => {}
            Some(Some(x)) => match read(d, x, v.clone()) {
                Err(e) => bad.push((None, e)),
                Ok(Some(v)) => _ = out.insert(k.clone(), v),
                Ok(None) => {}
            },
        }
    }
    let n = m.len() as u64;
    if let Some(l) = c.min_props.filter(|l| n < *l) {
        bad.push((None, (said(c, "minProperties", broke("minProperties", l, format!("At least {l} entries"))), 2)));
    }
    if let Some(l) = c.max_props.filter(|l| n > *l) {
        bad.push((None, (said(c, "maxProperties", broke("maxProperties", l, format!("At most {l} entries"))), 2)));
    }
}

fn date(s: &str) -> bool {
    let b = s.as_bytes();
    let n = |r: std::ops::Range<usize>| {
        s.get(r).filter(|d| d.bytes().all(|c| c.is_ascii_digit())).and_then(|d| d.parse::<u32>().ok())
    };
    let (Some(y), Some(m), Some(d)) = (n(0..4), n(5..7), n(8..10)) else { return false };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    b.len() == 10 && b[4] == b'-' && b[7] == b'-' && (1..=12).contains(&m) && d >= 1 && d <= days[m as usize - 1]
}

/// `HH:MM:SS(.f)` and, with `zone`, `Z` or `±HH:MM` after it (RFC 3339);
/// without, `HH:MM` too (Valibot's `isoTime()`, an `<input type=time>`).
fn time(s: &str, zone: bool) -> bool {
    let two = |t: &str, max: u32| {
        t.len() == 2 && t.bytes().all(|c| c.is_ascii_digit()) && t.parse::<u32>().is_ok_and(|n| n <= max)
    };
    let (clock, rest) = s.split_at(s.find(['Z', 'z', '+', '-']).unwrap_or(s.len()));
    let (hms, frac) = clock.split_once('.').unwrap_or((clock, "1"));
    let p: Vec<&str> = hms.split(':').collect();
    let off = match rest {
        "" => !zone,
        "Z" | "z" => true,
        r => {
            r.starts_with(['+', '-'])
                && r.get(1..).and_then(|o| o.split_once(':')).is_some_and(|(h, m)| two(h, 23) && two(m, 59))
        }
    };
    (p.len() == 3 || p.len() == 2 && frac == "1" && !zone)
        && two(p[0], 23)
        && two(p[1], 59)
        && p.get(2).is_none_or(|s| two(s, 60))
        && !frac.is_empty()
        && frac.bytes().all(|c| c.is_ascii_digit())
        && off
}

fn formatted(f: &str, s: &str) -> bool {
    let hex = |p: &str, n: usize| p.len() == n && p.bytes().all(|c| c.is_ascii_hexdigit());
    match f {
        "email" => super::schema::email(s),
        "uri" | "url" => super::schema::url(s),
        "uuid" => {
            let p: Vec<&str> = s.split('-').collect();
            p.len() == 5 && [8, 4, 4, 4, 12].iter().zip(&p).all(|(n, p)| hex(p, *n))
        }
        "date" => date(s),
        "date-time" => {
            s.len() > 11 && matches!(s.as_bytes()[10], b'T' | b't' | b' ') && date(&s[..10]) && time(&s[11..], true)
        }
        "time" => time(s, false),
        "ipv4" => s.parse::<std::net::Ipv4Addr>().is_ok(),
        _ => s.parse::<std::net::Ipv6Addr>().is_ok(),
    }
}

/// A form's field name as the Rust struct has it: `firstName`,
/// `first-name` (serde's `rename_all`) are `first_name`, `userID` is
/// `user_id`, `HTTPServer` is `http_server`.
fn rust_name(json: &str) -> &'static str {
    if !json.contains(|c: char| c.is_ascii_uppercase() || c == '-') {
        return named(json);
    }
    if !json.contains(|c: char| c.is_lowercase()) {
        return named(&json.to_lowercase().replace('-', "_"));
    }
    let (mut out, cs) = (String::new(), json.chars().collect::<Vec<_>>());
    for (i, c) in cs.iter().enumerate() {
        match *c {
            '-' => out.push('_'),
            c if c.is_ascii_uppercase() => {
                // A word starts after a lower case letter or a digit, or at
                // the last capital before a lower case one (`HTTPServer`).
                let prev = i.checked_sub(1).map(|j| cs[j]);
                let next_lower = cs.get(i + 1).is_some_and(|n| n.is_lowercase());
                let starts = prev.is_some_and(|p| p.is_lowercase() || p.is_ascii_digit())
                    || prev.is_some_and(|p| p.is_ascii_uppercase()) && next_lower;
                if starts && !out.ends_with('_') {
                    out.push('_');
                }
                out.push(c.to_ascii_lowercase());
            }
            c => out.push(c),
        }
    }
    named(&out)
}

impl Doc {
    fn form(&self) -> &Check {
        form_of(&self.defs)
    }
}

/// One field's step before or after the JSON Schema's checks: its JSON name, and the step.
pub(super) type Step = (&'static str, Rc<dyn Fn(Value) -> Result<Value, String>>);

type Build<T, O> = Rc<dyn Fn(&[Step], &[Step], Option<Says>) -> ParseFn<T, O>>;

/// What [`Schema::json`] keeps so a field's step can be added later.
pub(super) struct Json<T: 'static, O: 'static> {
    build: Build<T, O>,
    fields: Rc<[&'static str]>,
    before: Vec<Step>,
    after: Vec<Step>,
    says: Option<Says>,
}

impl<T, O> Json<T, O> {
    pub(super) fn parse(&self) -> ParseFn<T, O> {
        (self.build)(&self.before, &self.after, self.says.clone())
    }
}

/// `r` as a step on JSON: its value read as `A`, the result written back.
fn step<A: DeserializeOwned + 'static, B: Serialize + 'static>(
    r: Rule<A, B>,
) -> Rc<dyn Fn(Value) -> Result<Value, String>> {
    Rc::new(move |v| {
        let a = serde_json::from_value(v).map_err(|e| e.to_string())?;
        r.run(a).and_then(|b| serde_json::to_value(b).map_err(|e| e.to_string()))
    })
}

impl<T: Clone + PartialEq + Serialize + 'static, O: DeserializeOwned + 'static> Schema<T, O> {
    /// The schema a JSON Schema says (Zod's `z.toJSONSchema(s)`,
    /// Valibot's `toJsonSchema(s)`, ArkType's `t.toJsonSchema()`): an
    /// object whose `properties` are the form's fields by name. Each field's
    /// value is read as its type (a text input's `"36"` is 36), checked by
    /// every keyword those libraries write (nested objects and lists,
    /// unions, `allOf`, `$ref`, ECMAScript `pattern`s, `format`s), and what
    /// passes is deserialized into `O`. A problem is on the field by its
    /// Rust name (`firstName` is `first_name`). Messages are the schema's
    /// `errorMessage` (ajv-errors), else the app's ([`Schema::says`]), else
    /// plain English. A keyword it can't check is an error here, not a rule
    /// skipped.
    pub fn json(text: &str) -> Result<Self, String> {
        Self::json_with(text, Unicode::libraries())
    }

    /// [`json`](Self::json) for patterns of the app's own that name a
    /// Unicode property (`.regex(/^\p{Lu}/u)`, `\p{Script=Greek}`): their
    /// tables are `unicode`, the ones [`aio::unicode!`](aio_core::unicode)
    /// links in for that text and no other:
    /// `Schema::json_with(JOIN, aio::unicode!(JOIN))`, `JOIN` an
    /// `include_str!`. [`json`](Self::json) has what Rust's `char` answers
    /// (`Alphabetic`, `White_Space`, `N`, ...) and the libraries' own (their
    /// emoji checks), and refuses the others, naming this.
    pub fn json_with(text: &str, unicode: Unicode) -> Result<Self, String> {
        let doc = Rc::new(doc(text, unicode)?);
        let fields: Rc<[&'static str]> = doc.form().props.iter().map(|(n, _)| *n).collect();
        let build = Rc::new(move |before: &[Step], after: &[Step], says: Option<Says>| -> ParseFn<T, O> {
            let (doc, before, after) = (doc.clone(), before.to_vec(), after.to_vec());
            // Each field's input and what came of it: a field not edited
            // since is not read again (a keystroke reads one field).
            let seen = RefCell::new(HashMap::<&'static str, (Option<Value>, Result<Option<Value>, Msg>)>::new());
            Rc::new(move |p: &mut Parse<T>| {
                let values = serde_json::to_value(p.values()).unwrap_or_default();
                let empty = Map::new();
                let m = values.as_object().unwrap_or(&empty);
                let form = doc.form();
                let (mut out, mut bad) = (Map::new(), vec![]);
                let mut seen = seen.borrow_mut();
                for (name, f) in &form.props {
                    let given = m.get(*name);
                    let done = match seen.get(name).filter(|(was, _)| was.as_ref() == given) {
                        Some((_, done)) => done.clone(),
                        None => {
                            let steps = |all: &[Step], v: Option<Value>| {
                                all.iter()
                                    .filter(|(n, _)| n == name)
                                    .try_fold(v, |v, (_, step)| v.map(&**step).transpose().map_err(Msg::Own))
                            };
                            let done = steps(&before, given.cloned()).and_then(|v| {
                                let v = prop(&doc, form, name, f, v.as_ref()).map_err(|(m, _)| m)?;
                                steps(&after, v)
                            });
                            seen.insert(name, (given.cloned(), done.clone()));
                            done
                        }
                    };
                    match done {
                        Err(m) => bad.push((rust_name(name), m)),
                        Ok(Some(v)) => _ = out.insert(name.to_string(), v),
                        Ok(None) => {}
                    }
                }
                let mut whole = vec![];
                rest(&doc, form, m, &mut out, &mut whole);
                bad.extend(whole.into_iter().map(|(n, (m, _))| (n.map_or("", rust_name), m)));
                if !bad.is_empty() {
                    bad.into_iter().for_each(|(n, m)| p.problem(n, worded(m, says.as_ref())));
                    return None;
                }
                serde_json::from_value(Value::Object(out)).map_err(|e| p.problem("", e.to_string())).ok()
            })
        });
        Ok(Self::read(Json { build, fields, before: vec![], after: vec![], says: None }))
    }

    fn with_step(mut self, f: &'static str, s: Rc<dyn Fn(Value) -> Result<Value, String>>, after: bool) -> Self {
        let j = self.json.as_mut().expect("a field's step is for a schema read by Schema::json");
        let name = *j
            .fields
            .iter()
            .find(|n| rust_name(n) == f)
            .unwrap_or_else(|| panic!("`{f}`: no such field in the JSON Schema"));
        match after {
            false => j.before.push((name, s)),
            true => j.after.push((name, s)),
        }
        self.parse = j.parse();
        self
    }

    /// Its messages in the app's words or language: `says` gets what broke
    /// ([`Said`]) and gives the message, or none for the plain one (a
    /// schema's own `errorMessage` still wins). [`Said::table`] reads a
    /// table, one per language (a Zod locale's: `gen.ts`); a `says` that
    /// reads the app's language (a signal) re-words the errors when it
    /// changes: `.says(move |s| if lang.get() == "de" { de(s) } else { None })`.
    ///
    /// # Panics
    /// On a schema not read by [`Schema::json`].
    pub fn says(mut self, says: impl Fn(&Said) -> Option<String> + 'static) -> Self {
        let j = self.json.as_mut().expect("`says` is for a schema read by Schema::json");
        j.says = Some(Rc::new(says));
        self.parse = j.parse();
        self
    }

    /// Field `f`'s input through `r` before the JSON Schema checks it (Zod's
    /// `.trim()`, `.toLowerCase()`, `z.preprocess`): `.before(field!(name),
    /// text().trim())`. A refusal is the field's problem.
    ///
    /// # Panics
    /// On a schema not read by [`Schema::json`], or a field it hasn't.
    pub fn before<V: DeserializeOwned + 'static, B: Serialize + 'static>(
        self,
        f: FieldOf<T, V>,
        r: Rule<V, B>,
    ) -> Self {
        self.with_step(f.name, step(r), false)
    }

    /// Field `f`'s value, once the JSON Schema passed it, through `r`, read
    /// as `A` (Zod's `.refine` and `.transform` on a field):
    /// `.after(field!(age), rule::<u8>().check(|a| a % 2 == 0, "Even"))`. A
    /// refusal is the field's problem, said with the others.
    ///
    /// # Panics
    /// On a schema not read by [`Schema::json`], or a field it hasn't.
    pub fn after<V, A: DeserializeOwned + 'static, B: Serialize + 'static>(
        self,
        f: FieldOf<T, V>,
        r: Rule<A, B>,
    ) -> Self {
        self.with_step(f.name, step(r), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::Problems;
    use serde_json::json;

    /// A schema read, its parse as a whole.
    struct Fields(Doc);

    fn fields(text: &str) -> Result<Fields, String> {
        doc(text, aio_core::unicode!(r"\p{L}")).map(Fields)
    }

    impl Fields {
        fn parse(&self, v: &Value) -> Result<Value, Problems> {
            let (out, bad) = object(&self.0, self.0.form(), v.as_object().unwrap());
            let bad: Problems = bad.into_iter().map(|(n, (m, _))| (n.map_or("", rust_name), worded(m, None))).collect();
            if bad.is_empty() { Ok(Value::Object(out)) } else { Err(bad) }
        }
    }

    /// What Zod 4 exports for its signup schema (`z.toJSONSchema`).
    const SIGNUP: &str = r#"{
      "$schema": "https://json-schema.org/draft/2020-12/schema",
      "type": "object",
      "properties": {
        "name": { "type": "string", "minLength": 1, "maxLength": 40 },
        "age": { "type": "integer", "minimum": 18, "maximum": 130 },
        "email": { "type": "string", "format": "email",
          "pattern": "^(?!\\.)(?!.*\\.\\.)([A-Za-z0-9_'+\\-\\.]*)[A-Za-z0-9_+-]@([A-Za-z0-9][A-Za-z0-9\\-]*\\.)+[A-Za-z]{2,}$" },
        "plan": { "type": "string", "enum": ["free", "pro"] },
        "site": { "anyOf": [{ "type": "string", "format": "uri" }, { "type": "null" }] },
        "tags": { "type": "array", "items": { "type": "string", "minLength": 2 }, "maxItems": 2 },
        "code": { "type": "string", "pattern": "^[A-Z]{3}-\\d{2}$", "errorMessage": "Like ABC-12" }
      },
      "required": ["name", "age", "email", "plan"],
      "additionalProperties": false
    }"#;

    #[test]
    fn a_json_schema_checks_each_field_and_reads_text_as_its_type() {
        let f = fields(SIGNUP).unwrap();
        let ok = json!({ "name": "Ada", "age": "36", "email": "ada@x.io", "plan": "pro", "site": "", "tags": ["ab"], "code": "" });
        assert!(f.parse(&ok).is_err(), "code is text: \"\" is a value, and it doesn't match");
        let ok = json!({ "name": "Ada", "age": "36", "email": "ada@x.io", "plan": "pro", "site": "", "tags": ["ab"], "code": "ABC-12" });
        assert_eq!(
            f.parse(&ok),
            Ok(
                json!({ "name": "Ada", "age": 36, "email": "ada@x.io", "plan": "pro", "tags": ["ab"], "code": "ABC-12" })
            ),
            "a nullable field's empty input is null"
        );
        let bad = json!({ "name": "", "age": "12.5", "email": "ada..x@y.io", "plan": "gold", "site": "no", "tags": ["a"], "code": "x" });
        assert_eq!(
            f.parse(&bad).unwrap_err(),
            vec![
                ("age", "A whole number".to_string()),
                ("code", "Like ABC-12".into()),
                ("email", "Not in the expected form".into()),
                ("name", "At least 1 character".into()),
                ("plan", "One of: free, pro".into()),
                ("site", "Not a valid URL".into()),
                ("tags", "At least 2 characters".into()),
            ]
        );
        let missing = f
            .parse(&json!({ "age": "", "name": "A", "email": "a@b.co", "plan": "free", "code": "ABC-12" }))
            .unwrap_err();
        assert_eq!(missing, vec![("age", "Required".to_string())]);
        assert_eq!(f.parse(&json!({ "name": "A", "age": "x" })).unwrap_err()[0], ("age", "A number".into()), "by name");
    }

    #[test]
    fn a_price_is_a_multiple_of_a_cent_however_large() {
        let ok = |n: f64, by: f64| multiple(&serde_json::Number::from_f64(n).unwrap(), &json!(by));
        for n in [0.0, 0.07, 19.99, 111848.18, 148148.05, 333333.1, -148148.05, 1e20] {
            assert!(ok(n, 0.01), "{n}");
        }
        assert!(!ok(111848.185, 0.01) && !ok(0.015, 0.01) && !ok(1e-12, 0.01));
        assert!(ok(3e-7, 1e-7) && ok(1e300, 0.5), "past an i128: as an f64 says");
    }

    /// A whole-number bound or `multipleOf` holds exactly past 2^53, where an
    /// `f64` no longer tells neighbours apart.
    #[test]
    fn whole_number_bounds_and_multiples_are_exact_past_an_f64() {
        let f = fields(
            r#"{ "type": "object", "properties": {
          "n": { "type": "integer", "minimum": 9007199254740992, "maximum": 9007199254740992 },
          "even": { "type": "integer", "multipleOf": 2 } } }"#,
        )
        .unwrap();
        let max = 9007199254740992u64;
        assert_eq!(f.parse(&json!({ "n": max, "even": max })), Ok(json!({ "n": max, "even": max })));
        assert!(f.parse(&json!({ "n": max + 1, "even": max })).is_err(), "one past the maximum");
        assert!(f.parse(&json!({ "n": max, "even": max + 1 })).is_err(), "an odd number");
        // The form's own text, read as its whole number, is exact too.
        assert!(f.parse(&json!({ "n": (max + 1).to_string(), "even": max.to_string() })).is_err());
        assert!(f.parse(&json!({ "n": max.to_string(), "even": (max + 1).to_string() })).is_err());
    }

    /// Zod's `.nullable()` (not `.optional()`) is `required` and takes null:
    /// an empty input, or null, is its value, never `Required`.
    #[test]
    fn a_required_nullable_field_takes_null() {
        let f = fields(
            r#"{ "type": "object",
          "properties": { "site": { "anyOf": [{ "type": "string", "format": "uri" }, { "type": "null" }] } },
          "required": ["site"] }"#,
        )
        .unwrap();
        for empty in [json!(""), json!(null)] {
            assert_eq!(f.parse(&json!({ "site": empty })), Ok(json!({ "site": null })), "{empty}");
        }
        assert_eq!(f.parse(&json!({})).unwrap_err(), vec![("site", "Required".to_string())], "left out");
        // A reference to the nullable shape is nullable too.
        let r = fields(
            r##"{ "type": "object",
          "properties": { "site": { "$ref": "#/$defs/site" } },
          "required": ["site"],
          "$defs": { "site": { "anyOf": [{ "type": "string", "format": "uri" }, { "type": "null" }] } } }"##,
        )
        .unwrap();
        for empty in [json!(""), json!(null)] {
            assert_eq!(r.parse(&json!({ "site": empty })), Ok(json!({ "site": null })), "{empty}");
        }
    }

    /// An `enum` with no `type` (Valibot's `picklist([1, 2, 3])`): the form's
    /// text is the member it spells.
    #[test]
    fn an_untyped_enum_reads_text_as_its_members() {
        let f = fields(r#"{ "type": "object", "properties": { "n": { "enum": [1, 2, "three", true] } } }"#).unwrap();
        assert_eq!(f.parse(&json!({ "n": "2" })), Ok(json!({ "n": 2 })));
        assert_eq!(f.parse(&json!({ "n": "three" })), Ok(json!({ "n": "three" })));
        assert_eq!(f.parse(&json!({ "n": "true" })), Ok(json!({ "n": true })));
        assert!(f.parse(&json!({ "n": "4" })).is_err());
    }

    /// JSON Schema numbers are values: `1` and `1.0` are one number, also
    /// inside `enum`, `const` and the text a member spells.
    #[test]
    fn a_number_is_the_same_number_however_it_is_spelled() {
        let f = fields(
            r#"{ "type": "object", "properties": {
                "n": { "type": "integer", "enum": [1, 2] },
                "c": { "const": 2 },
                "k": { "enum": [1, "one"] }
            } }"#,
        )
        .unwrap();
        for v in [json!({ "n": 1, "c": 2 }), json!({ "n": 1.0, "c": 2.0 })] {
            assert_eq!(f.parse(&v), Ok(v), "1.0 is 1, 2.0 is 2");
        }
        assert_eq!(f.parse(&json!({ "n": 1, "c": 2, "k": "1.0" })), Ok(json!({ "n": 1, "c": 2, "k": 1 })));
        assert!(f.parse(&json!({ "n": 1.5, "c": 2 })).is_err(), "1.5 is no whole number");
        assert!(f.parse(&json!({ "n": 1, "c": 3.0 })).is_err(), "nor is 3 2");
    }

    /// A list's items are the same when their numbers are, however spelled.
    #[test]
    fn items_are_the_same_item_however_a_number_is_spelled() {
        let f = fields(
            r#"{ "type": "object", "properties": {
                "xs": { "type": "array", "uniqueItems": true, "items": { "type": "number" } }
            } }"#,
        )
        .unwrap();
        assert!(f.parse(&json!({ "xs": [1, 1.0] })).is_err(), "1 and 1.0 are one item");
        assert!(f.parse(&json!({ "xs": [1, 1.5] })).is_ok());
    }

    #[derive(Clone, PartialEq, Default, Serialize)]
    struct Signup {
        name: String,
        age: String,
        email: String,
        plan: String,
        site: String,
        code: String,
    }

    #[derive(Debug, PartialEq, serde::Deserialize)]
    struct Person {
        name: String,
        age: u8,
        plan: String,
        site: Option<String>,
    }

    #[test]
    fn a_json_schema_is_a_forms_schema_parsed_into_the_apps_type() {
        let s = Schema::<Signup, Person>::json(SIGNUP).unwrap();
        let v = Signup {
            name: "Ada".into(),
            age: "36".into(),
            email: "ada@x.io".into(),
            plan: "free".into(),
            code: "ABC-12".into(),
            ..Default::default()
        };
        assert_eq!(s.parse(&v), Ok(Person { name: "Ada".into(), age: 36, plan: "free".into(), site: None }));
        let old = Signup { age: "200".into(), ..v.clone() };
        assert_eq!(s.parse(&old).unwrap_err(), vec![("age", "At most 130".to_string())]);
        assert!(Schema::<Signup, Person>::json("{").is_err());
    }

    #[test]
    fn what_it_cant_check_is_refused_when_read() {
        let e = |s: &str| fields(s).err().unwrap();
        assert!(
            e(r#"{"type":"object","properties":{"a":{"type":"string","contentMediaType":"x"}}}"#)
                .contains("a: contentMediaType")
        );
        assert!(
            e(r#"{"type":"object","properties":{"a":{"format":"hostname"}}}"#)
                .contains("hostname: not one aio-rs checks")
        );
        let a = |rule: &str| e(&format!(r#"{{"type":"object","properties":{{"a":{rule}}}}}"#));
        assert!(a(r#"{"pattern":"\\p{Script=Greek}"}"#).contains("Script=Greek"));
        assert!(a(r#"{"not":{}}"#).contains("`not`"));
        assert!(a(r##"{"$ref":"#/$defs/b"}"##).contains("#/$defs/b: not"));
        assert!(a(r#"{"type":"set"}"#).contains("type set"));
        for bad in [r#"{"type":[]}"#, r#"{"enum":[]}"#, r#"{"anyOf":[]}"#, r#"{"oneOf":[]}"#, r#"{"allOf":[]}"#] {
            let e = a(bad);
            assert!(e.contains("at least one"), "{bad}: {e}");
        }
        assert!(
            fields(r#"{"type":"object","properties":{"a":{"type":"string"}},"required":[1]}"#)
                .err()
                .unwrap()
                .contains("each a field name"),
            "a required entry that isn't a name is refused, not dropped"
        );
        for bad in [r#"{"nullable":"yes"}"#, r#"{"uniqueItems":"yes"}"#] {
            let e = a(bad);
            assert!(e.contains("a boolean"), "{bad}: {e}");
        }
        assert!(e(r##"{"properties":{"a":{"$ref":"#/$defs/b"}},"$defs":{"b":{"$ref":"#/$defs/c"},"c":{"anyOf":[{"$ref":"#/$defs/b"}]}}}"##).contains("loop"));
        assert!(e(r#"{"type":"string"}"#).contains("one object"));
        assert!(e(r#"{"properties":{"a":{}},"allOf":[{"required":["a"]}]}"#).contains("one object"));
        assert!(e(r#"{"properties":{"a":{}},"enum":[{"a":1}]}"#).contains("one object"));
        assert!(
            e(r##"{"$ref":"#/$defs/f","anyOf":[{}],"$defs":{"f":{"properties":{"a":{}}}}}"##).contains("one object")
        );
        let by_ref = fields(r##"{"$ref":"#/$defs/f","$defs":{"f":{"properties":{"a":{"type":"integer"}}}}}"##).unwrap();
        assert_eq!(by_ref.parse(&json!({ "a": "x" })).unwrap_err(), vec![("a", "A number".to_string())]);
        assert!(e(r#"{"properties":{"a":{}},"anyOf":[{"required":["a"]}]}"#).contains("one object"));
    }

    #[test]
    fn a_property_name_rule_checks_declared_fields_too() {
        let f = fields(
            r#"{"type":"object","properties":{"a":{"type":"string"},"b":{"type":"string"}},"propertyNames":{"pattern":"^[a-z]$"}}"#,
        )
        .unwrap();
        assert_eq!(f.parse(&json!({"a":"x","b":"y"})), Ok(json!({"a":"x","b":"y"})));
        assert_eq!(
            f.parse(&json!({"a":"x","B":"y"})).unwrap_err(),
            vec![("", "Not in the expected form".to_string())],
            "an additional key"
        );
        let declared =
            fields(r#"{"type":"object","properties":{"a":{"type":"string"}},"propertyNames":{"pattern":"^b$"}}"#)
                .unwrap();
        assert_eq!(
            declared.parse(&json!({"a":"x"})).unwrap_err(),
            vec![("", "Not in the expected form".to_string())],
            "a declared key is a property name too"
        );
    }

    #[test]
    fn nested_objects_lists_unions_and_refs_are_read_as_their_fields() {
        let f = fields(
            r##"{ "type": "object",
          "properties": {
            "addr": { "type": "object", "properties": { "zip": { "type": "integer" }, "street": { "type": "string", "minLength": 1 } },
                      "required": ["zip", "street"], "additionalProperties": false },
            "rows": { "type": "array", "items": { "$ref": "#/$defs/row" } },
            "pair": { "type": "array", "prefixItems": [{ "type": "string" }, { "type": "number" }] },
            "both": { "anyOf": [{ "type": "string", "format": "email" }, { "type": "string", "const": "" }] },
            "kind": { "oneOf": [{ "type": "object", "properties": { "k": { "const": "a" }, "n": { "type": "number", "minimum": 1 } }, "required": ["k", "n"] },
                                { "type": "object", "properties": { "k": { "const": "b" } }, "required": ["k"] }] },
            "tag": { "type": "string", "allOf": [{ "pattern": "^a.*" }, { "pattern": ".*c$" }] },
            "tree": { "$ref": "#/$defs/node" },
            "firstName": { "type": "string", "minLength": 1 }
          },
          "required": ["addr", "firstName"],
          "$defs": {
            "row": { "type": "object", "properties": { "q": { "type": "integer", "minimum": 1 } }, "required": ["q"] },
            "node": { "type": "object", "properties": { "name": { "type": "string", "minLength": 1 },
                      "kids": { "type": "array", "items": { "$ref": "#/$defs/node" } } }, "required": ["name"] }
          } }"##,
        )
        .unwrap();
        let ok = json!({
            "addr": { "zip": "12345", "street": "Main", "note": "dropped" },
            "rows": [{ "q": "2" }], "pair": ["x", "1.5"], "both": "", "kind": { "k": "b" }, "tag": "abc",
            "tree": { "name": "a", "kids": [{ "name": "b", "kids": [] }] }, "firstName": "Ada"
        });
        assert_eq!(
            f.parse(&ok),
            Ok(json!({
                "addr": { "zip": 12345, "street": "Main" }, "rows": [{ "q": 2 }], "pair": ["x", 1.5], "both": "",
                "kind": { "k": "b" }, "tag": "abc", "tree": { "name": "a", "kids": [{ "name": "b", "kids": [] }] },
                "firstName": "Ada"
            }))
        );
        let bad = json!({
            "addr": { "zip": "x", "street": "" }, "rows": [{ "q": 0 }], "pair": [1, 2], "both": "ada@",
            "kind": { "k": "a", "n": 0 }, "tag": "abd", "tree": { "name": "a", "kids": [{ "name": "" }] }, "firstName": ""
        });
        assert_eq!(
            f.parse(&bad).unwrap_err(),
            vec![
                ("addr", "At least 1 character".to_string()),
                ("both", "Not a valid email address".into()),
                ("first_name", "At least 1 character".into()),
                ("kind", "At least 1".into()),
                ("pair", "Text".into()),
                ("rows", "At least 1".into()),
                ("tag", "Not in the expected form".into()),
                ("tree", "At least 1 character".into()),
            ],
            "the furthest alternative says why; a problem is on the Rust field"
        );
        let none = f.parse(&json!({ "addr": { "zip": 1, "street": "x" }, "firstName": "A", "kind": { "k": "c" } }));
        assert_eq!(none.unwrap_err(), vec![("kind", "Not an allowed value".to_string())]);
    }

    #[test]
    fn a_problem_is_named_as_the_rust_field() {
        let names = ["firstName", "first-name", "FIRST_NAME", "userID", "HTTPServer", "page2Url", "name"];
        let rust: Vec<_> = names.iter().map(|n| rust_name(n)).collect();
        assert_eq!(rust, ["first_name", "first_name", "first_name", "user_id", "http_server", "page2_url", "name"]);
    }

    #[test]
    fn messages_are_the_schemas_own() {
        let f = fields(
            r#"{ "type": "object",
          "properties": {
            "name": { "type": "string", "minLength": 1, "maxLength": 3, "errorMessage": { "minLength": "Your name", "maxLength": "Short, please" } },
            "nick": { "type": "string", "minLength": 2, "message": "Two letters at least" },
            "age": { "type": "integer" }
          },
          "required": ["age"], "errorMessage": { "required": { "age": "Your age" } } }"#,
        )
        .unwrap();
        let said = f.parse(&json!({ "name": "", "nick": "a" })).unwrap_err();
        assert_eq!(
            said,
            vec![
                ("age", "Your age".to_string()),
                ("name", "Your name".into()),
                ("nick", "Two letters at least".into())
            ]
        );
        assert_eq!(
            f.parse(&json!({ "name": "abcd", "age": 1 })).unwrap_err(),
            vec![("name", "Short, please".to_string())]
        );
    }

    /// Where `Schema::json` says otherwise on purpose: a form holds text (a
    /// number field's `"1"` is 1); Rust's `None` is null, no value for an
    /// optional field; a field the schema doesn't name is left out (as Zod
    /// does, where Valibot's and ArkType's strict objects refuse it); a date
    /// that doesn't exist is refused (Valibot checks the digits only); a
    /// `time` may have seconds and a zone (Valibot's `isoTime()` has none).
    const ON_PURPOSE: &[&str] = &[
        r#"zod rows [{"q":"1"}]"#,
        r#"valibot rows [{"q":"1"}]"#,
        r#"arktype rows [{"q":"1"}]"#,
        "zod maybe null",
        "valibot maybe null",
        r#"valibot strict {"street":"Main","zip":"12345"}"#,
        r#"valibot strict {"street":"","zip":"12345"}"#,
        r#"valibot strict {"street":"Main","zip":"1234"}"#,
        r#"valibot strict {"street":"Main","x":1,"zip":"12345"}"#,
        r#"arktype strict {"street":"Main","zip":"12345"}"#,
        r#"arktype strict {"street":"","zip":"12345"}"#,
        r#"arktype strict {"street":"Main","zip":"1234"}"#,
        r#"arktype strict {"street":"Main","x":1,"zip":"12345"}"#,
        r#"valibot born "2023-02-29""#,
        r#"valibot at "2023-02-29T12:30:00Z""#,
        r#"valibot clock "08:15:00""#,
        r#"valibot clock "08:15:00.5""#,
        r#"valibot clock "08:15:00Z""#,
        r#"valibot clock "08:15:00+02:00""#,
    ];

    /// What each library said of each value, against what `Schema::json` says.
    fn differs(lib: &str, fixture: &str, u: Unicode) -> Vec<String> {
        let probes: Vec<Value> = serde_json::from_str(fixture).unwrap();
        let mut out = vec![];
        for p in probes {
            let field = p["field"].as_str().unwrap();
            let d = doc(&p["schema"].to_string(), u).unwrap_or_else(|e| panic!("{lib} {field}: {e}"));
            for case in p["cases"].as_array().unwrap() {
                let (v, ok) = (&case[0], case[1].as_bool().unwrap());
                let (_, bad) = object(&d, d.form(), json!({ field: v }).as_object().unwrap());
                let at = format!("{lib} {field} {v}");
                if bad.is_empty() != ok && !ON_PURPOSE.contains(&at.as_str()) {
                    out.push(format!("{at}: library {ok}, aio-rs {bad:?}"));
                }
            }
        }
        out
    }

    #[test]
    fn each_library_and_schema_json_agree_on_every_value() {
        const ZOD: &str = include_str!("../../tests/fixtures/forms/zod.json");
        const VALIBOT: &str = include_str!("../../tests/fixtures/forms/valibot.json");
        const ARKTYPE: &str = include_str!("../../tests/fixtures/forms/arktype.json");
        let mut all = differs("zod", ZOD, aio_core::unicode!(ZOD));
        all.extend(differs("valibot", VALIBOT, aio_core::unicode!(VALIBOT)));
        all.extend(differs("arktype", ARKTYPE, aio_core::unicode!(ARKTYPE)));
        assert!(all.is_empty(), "{} differences:\n{}", all.len(), all.join("\n"));
    }

    /// Each library's own messages, carried by the exports forms.md shows.
    #[test]
    fn a_librarys_own_messages_are_carried_by_its_export() {
        let all: Value = serde_json::from_str(include_str!("../../tests/fixtures/forms/messages.json")).unwrap();
        for lib in ["zod", "valibot"] {
            let f = fields(&all[lib].to_string()).unwrap();
            assert_eq!(
                f.parse(&json!({ "name": "", "email": "x", "age": "3" })).unwrap_err(),
                vec![
                    ("age", "18 or more".to_string()),
                    ("email", "An email, please".into()),
                    ("name", "Your name".into())
                ],
                "{lib}"
            );
            let said = f.parse(&json!({ "name": "abcdef", "email": "a@b.io", "age": "x" })).unwrap_err();
            assert_eq!(
                said,
                vec![("age", "Your age as a number".to_string()), ("name", "Five at most".into())],
                "{lib}"
            );
        }
        let f = fields(&all["arktype"].to_string()).unwrap();
        assert_eq!(
            f.parse(&json!({ "name": "", "email": "x", "age": 3 })).unwrap_err(),
            vec![
                ("age", "18 or more".to_string()),
                ("email", "An email, please".into()),
                ("name", "Your name, five at most".into())
            ]
        );
    }

    type Map2 = std::collections::BTreeMap<String, Value>;

    const SIGNUP_DE: &str = r#"{ "type": "object", "properties": {
        "name": { "type": "string", "minLength": 2 }, "age": { "type": "integer", "minimum": 18 },
        "email": { "type": "string", "format": "email" }, "plan": { "enum": ["free", "pro"] },
        "code": { "type": "string", "pattern": "^[A-Z]+$" }, "nick": { "type": "string", "minLength": 1, "errorMessage": "Ein Spitzname" } },
      "required": ["name", "age", "email", "plan", "code", "nick"] }"#;

    /// A Zod locale's messages (made by `gen.ts` from `z.locales.de()`):
    /// each problem said as Zod says it in German; the schema's own message wins.
    #[test]
    fn a_zod_locale_says_each_problem_as_zod_did() {
        let de = Said::table(include_str!("../../tests/fixtures/forms/zod-de.json")).unwrap();
        let s = Schema::<Map2, Map2>::json(SIGNUP_DE).unwrap().says(de);
        let v: Map2 = serde_json::from_value(json!({
            "name": "a", "age": "x", "email": "a@b", "plan": "gold", "code": "ab", "nick": ""
        }))
        .unwrap();
        let said = s.parse(&v).unwrap_err();
        assert_eq!(
            said,
            vec![
                ("age", "Ungültige Eingabe: erwartet int, erhalten string".to_string()),
                ("code", "Ungültiger String: muss dem Muster ^[A-Z]+$ entsprechen".into()),
                ("email", "Ungültig: E-Mail-Adresse".into()),
                ("name", "Zu klein: erwartet, dass string >=2 Zeichen hat".into()),
                ("nick", "Ein Spitzname".into()),
                ("plan", "Ungültige Option: erwartet eine von free, pro".into()),
            ]
        );
        let missing = s.parse(&serde_json::from_value(json!({ "name": "ab", "age": 3 })).unwrap()).unwrap_err();
        assert_eq!(missing[0], ("age", "Zu klein: erwartet, dass number >=18 ist".to_string()));
        assert_eq!(missing[1], ("code", "Ungültige Eingabe: erwartet string, erhalten undefined".to_string()));
        let plain = Said::table(r#"{ "minLength": "Mindestens {limit}" }"#).unwrap();
        let s = Schema::<Map2, Map2>::json(SIGNUP_DE).unwrap().says(plain);
        let age = s.parse(&serde_json::from_value(json!({ "age": "x" })).unwrap()).unwrap_err();
        assert_eq!(age[0], ("age", "A number".to_string()), "a keyword the table lacks keeps its plain message");
        assert!(Said::table("[]").is_err());
    }

    /// A `says` that reads the app's language re-words the errors shown when it changes.
    #[test]
    fn a_says_that_reads_the_language_rewords_the_errors_when_it_changes() {
        use aio_ui::ui::prelude::*;
        let mut page = air::testing::TestPage::mount(|| {
            let lang = signal(|| "en");
            let de = Said::table(r#"{ "minLength": "Mindestens {limit} Zeichen" }"#).unwrap();
            let json = r#"{ "properties": { "a": { "type": "string", "minLength": 2 } } }"#;
            let s =
                Schema::<Map2, Map2>::json(json).unwrap().says(move |s| if lang.get() == "de" { de(s) } else { None });
            let form = super::super::use_form_schema(|| Map2::from([("a".into(), json!("x"))]), s);
            form.submit();
            rsx! {
                p { "data-t": "e", {form.error("a").unwrap_or_default()} }
                button { "data-t": "de", onclick: move |_| lang.set("de"), "de" }
            }
        });
        page.flush();
        assert_eq!(page.text("e"), "At least 2 characters");
        page.click("de");
        assert_eq!(page.text("e"), "Mindestens 2 Zeichen");
    }

    #[derive(Clone, PartialEq, Default, Serialize)]
    struct Join {
        name: String,
        age: String,
        tags: String,
        pw: String,
        pw2: String,
        note: String,
    }

    #[derive(Debug, PartialEq, serde::Deserialize)]
    struct Member {
        name: String,
        age: u8,
        tags: Vec<String>,
        pw: String,
        pw2: String,
    }

    /// Zod's `z.object({ name: z.string().trim().min(1), age:
    /// z.coerce.number().int().refine(even), tags: z.string().transform(split),
    /// pw: z.string().min(8), pw2: z.string() }).refine(same, { path: ["pw2"] })
    /// .transform(upper)`: its JSON Schema, and each code rule as a Rust step.
    fn join() -> Schema<Join, Member> {
        use super::super::schema::{rule, text};
        let json = r#"{ "type": "object",
          "properties": { "name": { "type": "string", "minLength": 1 }, "age": { "type": "integer" },
            "tags": { "type": "string" }, "pw": { "type": "string", "minLength": 8 }, "pw2": { "type": "string" } },
          "required": ["name", "age", "tags", "pw", "pw2"], "additionalProperties": false }"#;
        Schema::<Join, Member>::json(json)
            .unwrap()
            .before(crate::field!(name), text().trim())
            .after(crate::field!(age), rule::<u8>().check(|a| a % 2 == 0, "An even number"))
            .after(crate::field!(tags), rule::<String>().map(|s| s.split(',').map(str::to_string).collect::<Vec<_>>()))
            .check("pw2", |m: &Member| m.pw == m.pw2, "The passwords differ")
            .then(|m| Ok(Member { name: m.name.to_uppercase(), ..m }))
    }

    #[test]
    fn a_libraries_code_rules_are_rust_steps_around_its_json_schema() {
        let v = Join {
            name: "  ada ".into(),
            age: "36".into(),
            tags: "a,b".into(),
            pw: "12345678".into(),
            pw2: "12345678".into(),
            ..Default::default()
        };
        let m = Member {
            name: "ADA".into(),
            age: 36,
            tags: vec!["a".into(), "b".into()],
            pw: v.pw.clone(),
            pw2: v.pw.clone(),
        };
        assert_eq!(join().parse(&v), Ok(m));
        let bad = Join { name: "   ".into(), age: "35".into(), ..v.clone() };
        assert_eq!(
            join().parse(&bad).unwrap_err(),
            vec![("age", "An even number".to_string()), ("name", "At least 1 character".into())],
            "trimmed before its check; refined after, said with the others"
        );
        let differ = Join { pw2: "x".into(), ..v.clone() };
        assert_eq!(join().parse(&differ).unwrap_err(), vec![("pw2", "The passwords differ".to_string())]);
        let both = Join { age: "x".into(), ..differ };
        assert_eq!(
            join().parse(&both).unwrap_err(),
            vec![("age", "A number".to_string())],
            "the object's rule once the fields pass"
        );
    }

    /// A field not edited since is not read again, nor its steps run.
    #[test]
    fn only_the_edited_field_is_read_again() {
        use super::super::schema::rule;
        let runs = Rc::new(std::cell::Cell::new(0));
        let r = runs.clone();
        let s = join().after(crate::field!(pw), rule::<String>().check(move |_| (r.set(r.get() + 1), true).1, "never"));
        let mut v = Join {
            name: "Ada".into(),
            age: "36".into(),
            tags: "a".into(),
            pw: "12345678".into(),
            pw2: "12345678".into(),
            ..Default::default()
        };
        assert!(s.parse(&v).is_ok());
        v.age = "38".into();
        assert!(s.parse(&v).is_ok());
        assert_eq!(runs.get(), 1, "pw was read once");
        v.pw = "abcdefgh".into();
        assert_eq!(
            s.parse(&v).unwrap_err(),
            vec![("pw2", "The passwords differ".to_string())],
            "the object's rule sees every field"
        );
        assert_eq!(runs.get(), 2);
    }

    #[test]
    #[should_panic(expected = "`note`: no such field in the JSON Schema")]
    fn a_step_on_a_field_the_schema_hasnt_is_refused() {
        _ = join().before(crate::field!(note), super::super::schema::text());
    }

    #[test]
    #[should_panic(expected = "a schema read by Schema::json")]
    fn a_fields_step_is_for_a_json_schema() {
        _ = Schema::<Join, Member>::new(|_| None).before(crate::field!(name), super::super::schema::text());
    }

    #[test]
    fn formats_are_checked_as_their_rfcs_say() {
        let ok = |f, s| formatted(f, s);
        assert!(ok("date", "2024-02-29") && !ok("date", "2023-02-29") && !ok("date", "2024-13-01"));
        assert!(ok("date-time", "2024-02-29T12:30:00Z") && ok("date-time", "2024-02-29T12:30:00.5+02:00"));
        assert!(!ok("date-time", "2024-02-29T12:30:00") && !ok("date-time", "2024-02-29T24:00:00Z"));
        assert!(!ok("date-time", "2024-02-29T12:30:00Z01:00") && !ok("time", "08:15:00Z01:00"));
        assert!(ok("time", "08:15:00") && !ok("time", "8:15:00"));
        assert!(ok("uuid", "123e4567-e89b-12d3-a456-426614174000") && !ok("uuid", "123e4567"));
        assert!(ok("uri", "https://x.io/a?b") && ok("uri", "mailto:a@b.c") && !ok("uri", "x y:z"));
        assert!(ok("ipv4", "192.0.2.1") && ok("ipv6", "::1") && !ok("ipv4", "1.2.3"));
    }
}
