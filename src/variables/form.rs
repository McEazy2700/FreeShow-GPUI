use super::*;
use model::*;

#[derive(Debug, Clone)]
pub(crate) enum Edit {
    Flag,
    Animate,
    Linear,
    Disabled,
    Active,
    Previous,
    Next,
    Add,
    Remove,
    Left,
    Right,
    Column,
    DropColumn(usize),
}

/// Keep only the current row in native edit widgets, even when a project
/// contains thousands of people or multiple prize ranges.
pub(super) struct Form {
    pub key: String,
    pub old: Option<V>,
    base: V,
    pub kind: Kind,
    pub name: Field,
    pub tags: Field,
    pub animate: bool,
    pub linear: bool,
    pub duration: Field,
    pub flag: bool,
    pub disabled: bool,
    pub headers: Vec<Field>,
    pub cells: Vec<Field>,
    keys: Vec<String>,
    pub rows: Vec<V>,
    pub row: usize,
    pub active: usize,
}
fn label(v: &V, default: &str) -> String {
    match v {
        V::String(s) => s.clone(),
        V::Number(n) => n.to_string(),
        _ => default.to_owned(),
    }
}
impl Form {
    pub fn new(
        key: String,
        base: V,
        fresh: bool,
        w: &mut Window,
        cx: &mut Context<Desk>,
    ) -> Result<Self> {
        ensure!(
            serde_json::to_vec(&base)?.len() <= 512 * 1024,
            "Variable is too large to edit"
        );
        let kind = Kind::read(&base)?;
        let name = field(string(&base["name"]), "Variable name", 1, w, cx);
        let tags = field(
            &array(&base["tags"])
                .iter()
                .filter_map(V::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            "Tags separated by commas",
            1,
            w,
            cx,
        );
        let mut headers = vec![];
        let mut keys = vec![];
        let mut rows = vec![];
        let mut active = 0;
        match kind {
            Kind::Rows => {
                keys = array(&base["textSetKeys"])
                    .iter()
                    .map(|k| string(k).to_owned())
                    .collect();
                ensure!(
                    keys.len() <= MAX_KEYS && array(&base["textSets"]).len() <= MAX_ROWS,
                    "Text set is too large"
                );
                if keys.is_empty() {
                    keys.push("Name".into());
                }
                headers = keys.iter().map(|k| field(k, "Column", 1, w, cx)).collect();
                rows = array(&base["textSets"]).to_vec();
                if rows.is_empty() {
                    rows.push(json!({}));
                }
                active = base["activeTextSet"]
                    .as_u64()
                    .unwrap_or(0)
                    .min(rows.len() as u64 - 1) as usize;
            }
            Kind::Random => {
                rows = array(&base["sets"]).to_vec();
                ensure!(rows.len() <= 256, "Too many ranges");
                if rows.is_empty() {
                    rows.push(json!({}));
                }
            }
            _ => rows.push(base.clone()),
        }
        ensure!(rows.iter().all(V::is_object), "Invalid variable row");
        let flag = if kind == Kind::Text {
            base["enabled"] != false
        } else {
            base["eachNumberOnce"] == true
        };
        let mut form = Self {
            key,
            old: (!fresh).then(|| base.clone()),
            animate: base["animate"] == true,
            linear: base["animateTowardsResult"] == true,
            duration: field(&reveal::seconds(&base).to_string(), "Seconds", 1, w, cx),
            base,
            kind,
            name,
            tags,
            flag,
            disabled: false,
            headers,
            cells: vec![],
            keys,
            rows,
            row: active,
            active,
        };
        form.load(w, cx);
        Ok(form)
    }
    fn load(&mut self, w: &mut Window, cx: &mut Context<Desk>) {
        let item = &self.rows[self.row];
        self.disabled = item["disabled"] == true;
        let values: Vec<_> = match self.kind {
            Kind::Text => vec![label(&item["text"], "")],
            Kind::Number => [
                ("number", "0"),
                ("default", "0"),
                ("step", "1"),
                ("minValue", "0"),
                ("maxValue", "1000"),
            ]
            .map(|(k, d)| label(&item[k], d))
            .into(),
            Kind::Random => vec![
                label(&item["name"], ""),
                label(&item["minValue"], "1"),
                label(&item["maxValue"], "1000"),
            ],
            Kind::Rows => self.keys.iter().map(|key| label(&item[key], "")).collect(),
        };
        self.cells = values
            .iter()
            .map(|s| {
                field(
                    s,
                    "Value",
                    if self.kind == Kind::Text { 3 } else { 1 },
                    w,
                    cx,
                )
            })
            .collect();
    }
    fn collect(&self, cx: &App) -> Result<V> {
        let mut item = self.rows[self.row].clone();
        let cell = |i| value(&self.cells[i], cx);
        match self.kind {
            Kind::Text => {
                item["text"] = json!(cell(0));
                item["enabled"] = json!(self.flag);
            }
            Kind::Number => {
                for (i, k) in ["number", "default", "step", "minValue", "maxValue"]
                    .iter()
                    .enumerate()
                {
                    item[*k] = numeric(number(&json!(cell(i)), 0.)?);
                }
            }
            Kind::Random => {
                item["name"] = json!(cell(0).trim());
                item["minValue"] = json!(integer(&json!(cell(1)), 1)?);
                item["maxValue"] = json!(integer(&json!(cell(2)), 1000)?);
                item["disabled"] = json!(self.disabled);
            }
            Kind::Rows => {
                for (i, k) in self.keys.iter().enumerate() {
                    item[k] = json!(cell(i));
                }
            }
        }
        Ok(item)
    }
    pub fn edit(&mut self, edit: Edit, w: &mut Window, cx: &mut Context<Desk>) -> Result<()> {
        use Edit::*;
        match edit {
            Animate => {
                self.animate = !self.animate;
                return Ok(());
            }
            Linear => {
                self.linear = !self.linear;
                return Ok(());
            }
            Flag => {
                self.flag = !self.flag;
                return Ok(());
            }
            Disabled => {
                self.disabled = !self.disabled;
                return Ok(());
            }
            Active => {
                self.active = self.row;
                return Ok(());
            }
            Column => {
                ensure!(self.keys.len() < MAX_KEYS, "Up to 32 columns");
                let k = format!("column-{}", id());
                self.keys.push(k);
                self.headers.push(field("", "Column", 1, w, cx));
                self.cells.push(field("", "Value", 1, w, cx));
                return Ok(());
            }
            DropColumn(n) => {
                ensure!(
                    self.keys.len() > 1 && n < self.keys.len(),
                    "Keep at least one column"
                );
                let key = self.keys.remove(n);
                self.headers.remove(n);
                self.cells.remove(n);
                for row in &mut self.rows {
                    row.as_object_mut().unwrap().remove(&key);
                }
                return Ok(());
            }
            _ => {}
        }
        if !matches!(edit, Remove) {
            self.rows[self.row] = self.collect(cx)?;
        }
        match edit {
            Previous => self.row = self.row.saturating_sub(1),
            Next => self.row = (self.row + 1).min(self.rows.len() - 1),
            Add => {
                ensure!(
                    self.rows.len()
                        < if self.kind == Kind::Random {
                            256
                        } else {
                            MAX_ROWS
                        },
                    "Too many rows"
                );
                self.row = self.rows.len();
                self.rows.push(json!({}));
            }
            Remove => {
                ensure!(self.rows.len() > 1, "Keep at least one row");
                self.rows.remove(self.row);
                if self.active > self.row {
                    self.active -= 1;
                }
                self.active = self.active.min(self.rows.len() - 1);
                self.row = self.row.min(self.rows.len() - 1);
            }
            Left | Right => {
                let old = self.row;
                self.row = if matches!(edit, Left) {
                    old.saturating_sub(1)
                } else {
                    (old + 1).min(self.rows.len() - 1)
                };
                self.rows.swap(old, self.row);
                if self.active == old {
                    self.active = self.row;
                } else if self.active == self.row {
                    self.active = old;
                }
            }
            _ => unreachable!(),
        }
        self.load(w, cx);
        Ok(())
    }
    pub fn save(&self, cx: &App) -> Result<V> {
        let current = self.collect(cx)?;
        let mut v = self.base.clone();
        match self.kind {
            Kind::Number | Kind::Text => v = current,
            Kind::Random => {
                let mut rows = self.rows.clone();
                rows[self.row] = current;
                v["sets"] = json!(rows);
                v["eachNumberOnce"] = json!(self.flag);
                if self.animate || v["animate"] == true {
                    v["animate"] = json!(self.animate);
                    if self.animate {
                        let duration = number(&json!(value(&self.duration, cx)), 3.)?;
                        ensure!(
                            (0.1..=10.).contains(&duration),
                            "Draw duration must be 0.1 to 10 seconds"
                        );
                        v["animationDuration"] = numeric(duration);
                        v["animateTowardsResult"] = json!(self.linear);
                    }
                }
            }
            Kind::Rows => {
                let mut rows = self.rows.clone();
                rows[self.row] = current;
                let headers = self
                    .headers
                    .iter()
                    .map(|f| value(f, cx).trim().to_owned())
                    .collect::<Vec<_>>();
                for row in &mut rows {
                    let map = row.as_object_mut().unwrap();
                    let values = self
                        .keys
                        .iter()
                        .map(|key| map.remove(key).unwrap_or_else(|| json!("")))
                        .collect::<Vec<_>>();
                    for (key, item) in headers.iter().zip(values) {
                        ensure!(!map.contains_key(key), "Duplicate or hidden column name");
                        map.insert(key.clone(), item);
                    }
                }
                v["textSets"] = V::Array(rows);
                v["textSetKeys"] = json!(headers);
                v["activeTextSet"] = json!(self.active);
            }
        }
        v["name"] = json!(value(&self.name, cx).trim());
        let tags = value(&self.tags, cx);
        if !tags.is_empty() || !v["tags"].is_null() {
            v["tags"] = json!(
                tags.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            );
        }
        validate(&v)?;
        Ok(v)
    }
}
