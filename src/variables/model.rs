use super::*;
use std::collections::{BTreeSet, HashMap};
pub const MAX: usize = 512;
pub const MAX_ROWS: usize = 4096;
pub const MAX_KEYS: usize = 32;
pub const LOG: usize = 4096;
const BOUND: f64 = 1_000_000_000.;
pub fn normalized(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
        .to_lowercase()
}
pub fn name(s: &str) -> Result<&str> {
    let s = s.trim();
    ensure!(
        !s.is_empty()
            && s.len() <= 96
            && !s.contains(['{', '}', '|', '?'])
            && !s.contains("__")
            && !s.chars().any(char::is_control),
        "Use 1–96 bytes without braces, double underscores, | or ?"
    );
    Ok(s)
}
pub fn array(v: &V) -> &[V] {
    v.as_array().map_or(&[], Vec::as_slice)
}
pub fn store(p: &Project) -> &V {
    p.interchange_data
        .as_deref()
        .map(|m| &m["manifest"]["variables"])
        .unwrap_or(&V::Null)
}
pub fn has_lock(v: &V) -> bool {
    v["locked"] == true || v["readOnly"] == true
}
pub fn protected(v: &V) -> bool {
    has_lock(v) || v["gpuiProtected"] == true
}
pub fn number(v: &V, default: f64) -> Result<f64> {
    let n = if v.is_null() {
        default
    } else if let Some(n) = v.as_f64() {
        n
    } else {
        string(v)
            .trim()
            .parse::<f64>()
            .context("Use a valid number")?
    };
    ensure!(
        n.is_finite() && n.abs() <= BOUND,
        "Use numbers between −1 billion and 1 billion"
    );
    Ok(n)
}
pub fn numeric(n: f64) -> V {
    let n = (n * 1_000_000.).round() / 1_000_000.;
    if n.fract() == 0. {
        json!(n as i64)
    } else {
        json!(n)
    }
}
pub fn integer(v: &V, default: i64) -> Result<i64> {
    let n = number(v, default as f64)?;
    ensure!(n.fract() == 0., "Use a whole number");
    Ok(n as i64)
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Number,
    Text,
    Random,
    Rows,
}
impl Kind {
    pub const ALL: [Self; 4] = [Self::Number, Self::Text, Self::Random, Self::Rows];
    pub fn read(v: &V) -> Result<Self> {
        match string(&v["type"]) {
            "number" => Ok(Self::Number),
            "text" => Ok(Self::Text),
            "random_number" => Ok(Self::Random),
            "text_set" => Ok(Self::Rows),
            "" if v["text"].is_string() => Ok(Self::Text),
            "" if v["number"].is_number() => Ok(Self::Number),
            _ => anyhow::bail!("Unsupported variable type"),
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Number => "Number",
            Self::Text => "Text",
            Self::Random => "Random number",
            Self::Rows => "Text set",
        }
    }
    pub fn blank(self) -> V {
        match self {
            Self::Number => {
                json!({"type":"number","number":0,"default":0,"step":1,"minValue":0,"maxValue":1000})
            }
            Self::Text => json!({"type":"text","enabled":true,"text":""}),
            Self::Random => {
                json!({"type":"random_number","sets":[{"name":"Set 1","minValue":1,"maxValue":1000}],"eachNumberOnce":true,"number":0,"setLog":[]})
            }
            Self::Rows => {
                json!({"type":"text_set","textSetKeys":["Name","Role"],"activeTextSet":0,"textSets":[{"Name":"","Role":""}]})
            }
        }
    }
}
pub fn bounds(v: &V) -> Result<(f64, f64)> {
    let low = number(&v["minValue"], 0.)?;
    let high = number(&v["maxValue"], 1000.)?;
    ensure!(low <= high, "The minimum exceeds the maximum");
    Ok((low, high))
}
pub fn validate(v: &V) -> Result<()> {
    name(string(&v["name"]))?;
    ensure!(
        serde_json::to_vec(v)?.len() <= 512 * 1024,
        "Variable exceeds 512 KiB"
    );
    match Kind::read(v)? {
        Kind::Number => {
            let (low, high) = bounds(v)?;
            ensure!(
                number(&v["step"], 1.)? >= 0.000001,
                "Step must be at least 0.000001"
            );
            for key in ["number", "default"] {
                if !v[key].is_null() {
                    ensure!(
                        (low..=high).contains(&number(&v[key], 0.)?),
                        "Value and default must fit the range"
                    );
                }
            }
        }
        Kind::Text => ensure!(
            v["text"].as_str().is_some_and(|s| s.len() <= 65536),
            "Use up to 64 KiB of text"
        ),
        Kind::Random => {
            ranges(v)?;
            ensure!(array(&v["setLog"]).len() <= LOG, "Reset the draw history");
        }
        Kind::Rows => {
            let rows = array(&v["textSets"]);
            let keys = array(&v["textSetKeys"]);
            ensure!(
                (1..=MAX_ROWS).contains(&rows.len()) && (1..=MAX_KEYS).contains(&keys.len()),
                "Use 1–4096 rows and 1–32 columns"
            );
            ensure!(
                rows.iter().all(V::is_object)
                    && (integer(&v["activeTextSet"], 0)? as usize) < rows.len(),
                "Select a valid row"
            );
            let mut labels = BTreeSet::new();
            for k in keys {
                ensure!(
                    labels.insert(normalized(name(string(k))?)),
                    "Column names must be distinct"
                );
            }
        }
    }
    Ok(())
}
/// Perform edits on a new project snapshot. The original and its undo
/// history stay untouched when validation or reference checks fail.
pub fn replace(
    p: &Project,
    key: &str,
    old: Option<&V>,
    next: Option<V>,
    unlock: bool,
) -> Result<Project> {
    ensure!(!key.is_empty() && key.len() <= 512, "Invalid variable ID");
    let before = store(p);
    ensure!(
        before.get(key) == old,
        "Variable changed. Reopen the editor."
    );
    if let Some(old) = old {
        ensure!(
            !has_lock(old) && (!protected(old) || unlock),
            "Variable is protected"
        );
        if unlock {
            let mut copy = old.clone();
            copy["gpuiProtected"] = json!(false);
            ensure!(
                next.as_ref() == Some(&copy),
                "Unlock separately before editing"
            );
        }
    }
    if let Some(v) = &next {
        validate(v)?;
        let token = normalized(string(&v["name"]));
        if let Some(map) = before.as_object() {
            ensure!(
                old.is_some() || map.len() < MAX,
                "Up to 512 variables per project"
            );
            ensure!(
                !map.iter()
                    .any(|(k, q)| k != key && normalized(string(&q["name"])) == token),
                "This variable name is already in use"
            );
        }
    }
    let mut project = p.clone();
    let data = Arc::make_mut(
        project
            .interchange_data
            .get_or_insert_with(|| Arc::new(json!({}))),
    );
    ensure!(data.is_object(), "Invalid project metadata");
    if data["manifest"].is_null() {
        data["manifest"] = json!({"project":{"id":id(),"created":chrono::Utc::now().timestamp_millis(),"parent":"/"},"parentFolder":""});
    }
    let manifest = &mut data["manifest"];
    ensure!(manifest["project"].is_object(), "Invalid project data");
    ensure!(
        !has_lock(&manifest["project"]) && manifest["project"]["variablesLocked"] != true,
        "Project variables are locked"
    );
    if manifest["variables"].is_null() {
        manifest["variables"] = json!({});
    }
    let table = manifest["variables"]
        .as_object_mut()
        .context("Invalid variable data")?;
    if let Some(v) = next {
        table.insert(key.to_owned(), v);
    } else {
        table.remove(key);
    }
    ensure!(
        serde_json::to_vec(table)?.len() <= 8 * 1024 * 1024,
        "Variable data exceeds 8 MiB"
    );
    Ok(project)
}

struct Range {
    name: String,
    first: i64,
    last: i64,
}
fn ranges(v: &V) -> Result<Vec<Range>> {
    let defaults = [V::Null];
    let sets = if v["sets"].is_null() {
        &defaults[..]
    } else {
        array(&v["sets"])
    };
    ensure!(sets.len() <= 256, "Use up to 256 ranges");
    let mut names = BTreeSet::new();
    let mut ranges = vec![];
    for (n, r) in sets.iter().enumerate() {
        if r["disabled"] == true {
            continue;
        }
        let mut label = string(&r["name"]).trim().to_owned();
        if label.is_empty() {
            label = format!("#{}", n + 1);
        }
        ensure!(
            label.len() <= 96 && names.insert(label.clone()),
            "Use distinct range names up to 96 bytes"
        );
        let a = integer(&r["minValue"], 1)?;
        let b = integer(&r["maxValue"], 1000)?;
        ranges.push(Range {
            name: label,
            first: a.min(b),
            last: a.max(b),
        });
    }
    ensure!(!ranges.is_empty(), "Enable at least one range");
    Ok(ranges)
}
pub fn random_slot(max: u64) -> u64 {
    // The version and variant bits fall outside these eight UUID bytes.
    let cap = u64::MAX - u64::MAX % max;
    loop {
        let bytes = uuid::Uuid::new_v4().into_bytes();
        let value = u64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[10], bytes[11], bytes[12], bytes[13],
        ]);
        if value < cap {
            return value % max;
        }
    }
}
/// Select a rank among unused slots directly. Work is proportional to
/// draw history and set count, even when one number remains in a huge range.
pub fn draw(v: &mut V, pick: impl FnOnce(u64) -> u64) -> Result<()> {
    let sets = ranges(v)?;
    let history = array(&v["setLog"]);
    ensure!(history.len() < LOG, "Reset the draw history first");
    let mut used = HashMap::<String, BTreeSet<i64>>::new();
    if v["eachNumberOnce"] == true {
        for item in history {
            // Older exports may store a JSON number instead of a
            // zero-padded string, both represent the same ticket.
            if !item["number"].is_null()
                && let Ok(n) = integer(&item["number"], 0)
            {
                used.entry(string(&item["name"]).to_owned())
                    .or_default()
                    .insert(n);
            }
        }
    }
    let mut available = vec![];
    let mut total = 0;
    for r in &sets {
        let count = (r.last - r.first + 1) as u64
            - used
                .get(&r.name)
                .map_or(0, |s| s.range(r.first..=r.last).count() as u64);
        available.push(count);
        total += count;
    }
    ensure!(total > 0, "All numbers drawn. Reset to draw again.");
    let mut rank = pick(total);
    for (r, count) in sets.iter().zip(available) {
        if rank >= count {
            rank -= count;
            continue;
        }
        let mut number = r.first + rank as i64;
        if let Some(blocked) = used.get(&r.name) {
            for n in blocked.range(r.first..=r.last) {
                if *n > number {
                    break;
                }
                number += 1;
            }
        }
        let width = sets
            .iter()
            .flat_map(|r| [r.first, r.last])
            .map(|n| n.to_string().len())
            .max()
            .unwrap_or(1);
        if v["setLog"].is_null() {
            v["setLog"] = json!([]);
        }
        v["setLog"]
            .as_array_mut()
            .context("Invalid draw history")?
            .insert(
                0,
                json!({"name":r.name,"number":format!("{number:0width$}")}),
            );
        v["setName"] = json!(r.name);
        v["number"] = json!(number);
        return Ok(());
    }
    anyhow::bail!("Invalid draw position")
}
