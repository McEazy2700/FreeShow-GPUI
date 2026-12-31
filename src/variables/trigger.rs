use super::*;
use model::*;

/// Arithmetic only. Do not evaluate source as code. Dynamic text expansion
/// runs first and its result is subject to exactly the same grammar.
pub(super) fn expression(s: &str) -> Result<f64> {
    struct Parser<'a> {
        s: &'a str,
    }
    impl Parser<'_> {
        fn take(&mut self, c: char) -> bool {
            self.s = self.s.trim_start();
            if let Some(rest) = self.s.strip_prefix(c) {
                self.s = rest;
                true
            } else {
                false
            }
        }
        fn atom(&mut self, depth: u8) -> Result<f64> {
            ensure!(depth < 24, "Expression is too deeply nested");
            if self.take('-') {
                return Ok(-self.atom(depth + 1)?);
            }
            if self.take('+') {
                return self.atom(depth + 1);
            }
            if self.take('(') {
                let v = self.add(depth + 1)?;
                ensure!(self.take(')'), "Missing closing parenthesis");
                return Ok(v);
            }
            let n = self
                .s
                .bytes()
                .take_while(|b| b.is_ascii_digit() || *b == b'.')
                .count();
            let value = self.s[..n].parse::<f64>().context("Expected a number")?;
            self.s = &self.s[n..];
            Ok(value)
        }
        fn mul(&mut self, depth: u8) -> Result<f64> {
            let mut x = self.atom(depth)?;
            loop {
                if self.take('*') {
                    x *= self.atom(depth)?;
                } else if self.take('/') {
                    x /= self.atom(depth)?;
                } else if self.take('%') {
                    x %= self.atom(depth)?;
                } else {
                    return Ok(x);
                }
                ensure!(x.is_finite(), "Invalid calculation");
            }
        }
        fn add(&mut self, depth: u8) -> Result<f64> {
            let mut x = self.mul(depth)?;
            loop {
                if self.take('+') {
                    x += self.mul(depth)?;
                } else if self.take('-') {
                    x -= self.mul(depth)?;
                } else {
                    return Ok(x);
                }
            }
        }
    }
    ensure!(s.len() <= 1024, "Expression too long");
    let mut parser = Parser { s };
    let result = parser.add(0)?;
    ensure!(
        result.is_finite() && parser.s.trim().is_empty(),
        "Use numbers, parentheses and + − * / %"
    );
    Ok(result)
}
pub fn arguments(spec: &str) -> Result<V> {
    ensure!(spec.len() <= 1024, "Variable step too long");
    let mut parts = spec.splitn(3, '|').map(str::trim);
    let name = parts.next().unwrap_or_default();
    ensure!(!name.is_empty(), "Enter a variable name");
    let mut data = json!({"name":name,"key":parts.next().unwrap_or_default()});
    if let Some(value) = parts.next() {
        data["value"] = json!(value);
    }
    validate_action(&data)?;
    Ok(data)
}
pub(super) fn action(v: &V) -> &str {
    v["variableAction"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| string(&v["key"]))
}
pub fn validate_action(v: &V) -> Result<()> {
    ensure!(
        v.is_object() && serde_json::to_vec(v)?.len() <= 2048,
        "Invalid variable step"
    );
    ensure!(
        !string(&v["id"]).is_empty()
            || !string(&v["name"]).is_empty()
            || v["index"].as_u64().is_some_and(|n| n > 0),
        "Choose a variable"
    );
    ensure!(
        matches!(
            action(v),
            "" | "increment"
                | "decrement"
                | "randomize"
                | "reset"
                | "enabled"
                | "value"
                | "expression"
                | "next"
                | "previous"
                | "text_set"
                | "text"
                | "number"
        ),
        "Unsupported variable operation"
    );
    ensure!(
        !v["value"].is_array() && !v["value"].is_object(),
        "Enter a plain value"
    );
    Ok(())
}
pub fn describe(data: &V) -> String {
    let name = data["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or(data["name"].as_str().filter(|s| !s.is_empty()))
        .map(str::to_owned)
        .unwrap_or_else(|| format!("#{}", data["index"]));
    let op = action(data);
    let detail = if op == "text_set" {
        format!("{} row {}", data["text_set"], data["text_set_number"])
    } else {
        String::new()
    };
    let mut label = format!("{name} • {op} {detail}");
    if !data["value"].is_null() {
        label.push_str(&format!(" • {}", data["value"]));
    }
    label
}

pub(super) fn locate<'a>(p: &'a Project, data: &V) -> Result<(&'a str, &'a V)> {
    validate_action(data)?;
    let vars = store(p)
        .as_object()
        .context("No variables in this project")?;
    if let Some(id) = data["id"].as_str().filter(|s| !s.is_empty()) {
        let (k, v) = vars
            .get_key_value(id)
            .context("Variable no longer exists")?;
        return Ok((k, v));
    }
    if let Some(name) = data["name"].as_str().filter(|s| !s.is_empty()) {
        let key = normalized(name);
        let mut matches = vars
            .iter()
            .filter(|(_, v)| normalized(string(&v["name"])) == key);
        let (k, v) = matches.next().context("No variable with that name")?;
        ensure!(matches.next().is_none(), "Ambiguous variable name");
        return Ok((k, v));
    }
    let index = data["index"]
        .as_u64()
        .and_then(|n| n.checked_sub(1))
        .context("Choose a variable")?;
    let mut items = vars.iter().collect::<Vec<_>>();
    items.sort_by_cached_key(|(_, v)| normalized(string(&v["name"])));
    let (k, v) = items
        .get(index as usize)
        .context("Variable number out of range")?;
    Ok((k, v))
}
pub(super) fn change(original: &V, data: &V, expand: impl Fn(&str) -> String) -> Result<V> {
    ensure!(!protected(original), "Variable is protected");
    let kind = Kind::read(original)?;
    let op = action(data);
    let arg = &data["value"];
    let mut v = original.clone();
    match kind {
        Kind::Number => {
            let (lo, hi) = bounds(original)?;
            let default = number(&v["default"], 0.)?;
            let current = number(&v["number"], default)?;
            let step = number(&v["step"], 1.)?;
            let n = match op {
                "reset" => default,
                "increment" => current + number(arg, step)?,
                "decrement" => current - number(arg, step)?,
                "expression" => expression(&expand(string(arg)))?,
                "number" | "value" | "" => number(arg, default)?,
                _ => anyhow::bail!("Use a numeric operation"),
            };
            v["number"] = numeric(n.clamp(lo, hi));
        }
        Kind::Text => match op {
            "enabled" | "" => {
                let active = match arg {
                    V::Null => v["enabled"] == false,
                    V::Bool(value) => *value,
                    V::String(s) if s == "on" || s == "true" => true,
                    V::String(s) if s == "off" || s == "false" => false,
                    _ => anyhow::bail!("Use on or off"),
                };
                v["enabled"] = json!(active);
            }
            "value" | "text" => v["text"] = json!(expand(arg.as_str().context("Enter text")?)),
            "reset" => {
                v["text"] = json!("");
                v["enabled"] = json!(true);
            }
            _ => anyhow::bail!("Use a text operation"),
        },
        Kind::Random => match op {
            "randomize" | "" => draw(&mut v, random_slot)?,
            "reset" => {
                v["number"] = json!(0);
                v["setLog"] = json!([]);
                v["setName"] = json!("");
            }
            _ => anyhow::bail!("Use randomize or reset"),
        },
        Kind::Rows => {
            let rows = array(&v["textSets"]).len();
            ensure!((1..=MAX_ROWS).contains(&rows), "Enter text set rows first");
            let active = integer(&v["activeTextSet"], 0)?.clamp(0, rows as i64 - 1) as usize;
            let n = match op {
                "next" | "" => (active + 1).min(rows - 1),
                "previous" => active.saturating_sub(1),
                "reset" => 0,
                "value" => {
                    let n = integer(arg, 1)?;
                    ensure!((1..=rows as i64).contains(&n), "Row out of range");
                    n as usize - 1
                }
                "text_set" => {
                    let n = integer(&data["text_set_number"], 1)?;
                    ensure!((0..=rows as i64).contains(&n), "Row out of range");
                    let index = if n == 0 { active } else { n as usize - 1 };
                    let column = string(&data["text_set"]);
                    ensure!(
                        array(&v["textSetKeys"]).iter().any(|k| k == column),
                        "Unknown text set column"
                    );
                    let row = v["textSets"][index]
                        .as_object_mut()
                        .context("Invalid text set row")?;
                    row.insert(
                        column.to_owned(),
                        json!(arg.as_str().context("Enter text")?),
                    );
                    active
                }
                _ => anyhow::bail!("Use a text set operation"),
            };
            v["activeTextSet"] = json!(n);
        }
    }
    validate(&v)?;
    Ok(v)
}
