use super::*;

fn id(key: &str) -> &str {
    key.strip_prefix('$')
        .or_else(|| key.strip_prefix("variable_"))
        .unwrap_or_default()
}

type Names = std::collections::HashMap<String, String>;
pub(super) type Lookup = Arc<std::sync::OnceLock<Option<Names>>>;

// Preserve the source map's first match when names normalize to the same
// spelling. Very large manifests fall back to a scan without copying names.
fn index(values: &serde_json::Map<String, V>) -> Option<Names> {
    if !(12..=4096).contains(&values.len()) {
        return None;
    }
    let mut remaining = 256 * 1024usize;
    let mut names = Names::with_capacity(values.len());
    for (id, v) in values {
        let name = string(&v["name"]);
        remaining = remaining.checked_sub(id.len())?.checked_sub(name.len())?;
        names.entry(normalized(name)).or_insert_with(|| id.clone());
    }
    Some(names)
}
fn find<'a>(source: &'a Source, name: &str) -> Option<&'a V> {
    let name = normalized(name);
    let v = &source.variable_data.as_ref()?["manifest"]["variables"];
    let values = v.as_object()?;
    if let Some(names) = source.lookup.get_or_init(|| index(values)) {
        return values.get(names.get(&name)?);
    }
    values
        .values()
        .find(|v| normalized(string(&v["name"])) == name)
}

fn number_digits(v: &V) -> usize {
    let Some(sets) = v["sets"].as_array() else {
        return 4;
    };
    sets.iter()
        .filter(|s| s["disabled"] != true)
        .map(|s| {
            let low = s["minValue"].as_i64().unwrap_or(1).to_string().len();
            let high = s["maxValue"].as_i64().unwrap_or(1000).to_string().len();
            low.max(high)
        })
        .max()
        .unwrap_or(1)
}

impl Resolver<'_> {
    fn drawing(&self, v: &V) -> Option<&str> {
        self.desk?.variables.reveal(v)
    }
    pub(super) fn exact_variable(&self, key: &str) -> bool {
        let name = key.strip_prefix("variable_set_").unwrap_or_else(|| id(key));
        if find(self.source, name).is_some() {
            return true;
        }
        let Some((set, field)) = name.split_once("__") else {
            return false;
        };
        find(self.source, set).is_some_and(|v| {
            v["type"] == "text_set"
                && array(&v["textSetKeys"])
                    .iter()
                    .filter_map(V::as_str)
                    .any(|k| normalized(k) == field)
        })
    }
    pub(super) fn variable(&mut self, t: &Token<'_>) -> Option<String> {
        let key = t.key;
        if let Some(link) = key.strip_prefix("#var:") {
            let data = self.source.variable_data.as_deref().unwrap_or(&V::Null);
            let v = &data["manifest"]["variables"][link];
            if v.is_null() {
                return Some(String::new());
            }
            return self.variable_value(v, t, key, "");
        }
        if let Some(name) = key.strip_prefix("variable_set_") {
            return Some(
                find(self.source, name)
                    .filter(|v| {
                        v["enabled"] != false
                            && v["type"] == "random_number"
                            && self.drawing(v).is_none()
                    })
                    .map(|v| scalar(&v["setName"]))
                    .unwrap_or_default(),
            );
        }
        let name = id(key);
        let exact = find(self.source, name);
        if exact.is_none()
            && let Some(base) = name.strip_suffix("_history")
            && let Some(v) = find(self.source, base)
            && v["type"] == "random_number"
            && v["enabled"] != false
        {
            let multiple = v["sets"].as_array().is_some_and(|a| a.len() > 1);
            let mut list = String::new();
            for item in array(&v["setLog"])
                .iter()
                .skip(usize::from(self.drawing(v).is_some()))
                .take(4096)
            {
                if !list.is_empty() {
                    list.push('\n');
                }
                if multiple {
                    list.push_str(&scalar(&item["name"]));
                    list.push_str(": ");
                }
                list.push_str(&scalar(&item["number"]));
                if list.len() > LIMIT {
                    return Some(String::new());
                }
            }
            return Some(list);
        }
        let (base, field) = if exact.is_none() {
            name.split_once("__").unwrap_or((name, ""))
        } else {
            (name, "")
        };
        let Some(v) = exact.or_else(|| find(self.source, base)) else {
            return Some(String::new());
        };
        self.variable_value(v, t, name, field)
    }
    fn variable_value(&mut self, v: &V, t: &Token<'_>, name: &str, field: &str) -> Option<String> {
        if v["enabled"] == false {
            return Some(String::new());
        }
        if v["type"] == "text_set" {
            let rows = array(&v["textSets"]);
            let keys = array(&v["textSetKeys"]);
            if field.is_empty() {
                let mut result = String::new();
                for row in rows.iter().take(4096) {
                    if !result.is_empty() {
                        result.push('\n');
                    }
                    if keys.is_empty() {
                        if let Some(map) = row.as_object() {
                            result.push_str(&join(map.values().filter_map(V::as_str), ", "));
                        }
                    } else {
                        result.push_str(&join(
                            keys.iter()
                                .filter_map(V::as_str)
                                .filter_map(|k| row[k].as_str()),
                            ", ",
                        ));
                    }
                    if result.len() > LIMIT {
                        return Some(String::new());
                    }
                }
                return Some(result);
            }
            let slot = if t.slot == 0 {
                v["activeTextSet"].as_u64().unwrap_or(0) as usize
            } else {
                t.slot - 1
            };
            let Some(row) = rows.get(slot) else {
                return t.fallback.map(|_| String::new());
            };
            return Some(
                row.as_object()
                    .and_then(|m| m.iter().find(|(k, _)| normalized(k) == field))
                    .map(|(_, s)| scalar(s))
                    .unwrap_or_default(),
            );
        }
        if t.slot != 0 {
            return t.fallback.map(|_| String::new());
        }
        if v["type"] == "random_number" {
            if let Some(frame) = self.drawing(v) {
                return Some(frame.to_owned());
            }
            let n = v["number"].as_i64().unwrap_or(0);
            return Some(format!("{n:0width$}", width = number_digits(v)));
        }
        if v["type"] == "number" || v["number"].is_number() && !v["text"].is_string() {
            return Some(if v["number"].is_null() {
                "0".into()
            } else {
                scalar(&v["number"])
            });
        }
        if self.variables.len() >= 8 || self.variables.iter().any(|s| s == name) {
            return None;
        }
        let value = scalar(if v["text"].is_null() {
            &v["value"]
        } else {
            &v["text"]
        });
        if !value.contains('{') {
            return Some(value);
        }
        self.variables.push(name.to_string());
        let text = self.text(&value);
        self.variables.pop();
        Some(text)
    }
}
