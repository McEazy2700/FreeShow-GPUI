//! Change the value of an existing, simple local variable. The authenticated
//! controller never gains access to the dynamic resolver or action executor.
use super::{Desk, Kind, Project, V, json, model, protected, replace, store, trigger};
use anyhow::{Context as _, Result, bail, ensure};

fn literal(s: &str) -> bool {
    !s.contains(['{', '}'])
        && !s.chars().any(|c| {
            c.is_control() && !matches!(c, '\n' | '\t')
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

/// Limit the API to records with the ordinary number/text schema. In
/// particular, imported extensions (including linked sources) stay read-only.
fn simple(v: &V) -> Result<Kind> {
    ensure!(!protected(v), "Variable is protected");
    let kind = model::Kind::read(v)?;
    let fields = v.as_object().context("Invalid variable")?;
    for (k, value) in fields {
        let ok = match k.as_str() {
            "id" | "name" | "type" => value.is_string(),
            "enabled" | "locked" | "readOnly" | "gpuiProtected" => value.is_boolean(),
            "tags" => value
                .as_array()
                .is_some_and(|tags| tags.iter().all(V::is_string)),
            "number" | "default" | "step" | "minValue" | "maxValue" => kind == Kind::Number,
            "text" => kind == Kind::Text && value.as_str().is_some_and(literal),
            _ => false,
        };
        ensure!(ok, "Only simple local variables can be changed");
    }
    ensure!(
        matches!(kind, Kind::Number | Kind::Text),
        "Unsupported variable type"
    );
    model::validate(v)?;
    Ok(kind)
}

fn operation(kind: Kind, data: &V) -> Result<V> {
    let key = data
        .get("key")
        .map(|k| k.as_str().context("Invalid operation"))
        .transpose()?;
    let value = data.get("value");
    let legacy = data.get("variableAction");
    let op = if let Some(legacy) = legacy {
        let op = legacy.as_str().context("Invalid operation")?;
        ensure!(
            matches!(op, "increment" | "decrement")
                && (matches!(key, None | Some("value" | "number")) || key == Some(op)),
            "Invalid legacy variable operation"
        );
        Some(op)
    } else {
        key
    };

    match (kind, op) {
        (Kind::Number, Some("reset")) => {
            // FreeShow's API resets a counter to zero. Keep its local bounds
            // and never write the unrelated draw-history fields.
            ensure!(value.is_none(), "Reset takes no value");
            Ok(json!({"key":"number","value":0}))
        }
        (Kind::Number, None | Some("value" | "number" | "increment" | "decrement")) => {
            if let Some(n) = value {
                ensure!(n.is_number() || n.is_string(), "Expected a number");
                model::number(n, 0.)?;
            }
            Ok(json!({"key":op.unwrap_or("number"),"value":value}))
        }
        (Kind::Text, None | Some("enabled")) => {
            ensure!(value.is_none_or(V::is_boolean), "Expected a boolean");
            Ok(json!({"key":"enabled","value":value}))
        }
        (Kind::Text, Some("value" | "text")) => {
            let text = value
                .and_then(V::as_str)
                .context("Expected text")?
                .replace("\r\n", "\n");
            ensure!(literal(&text), "Use literal text without dynamic fields");
            Ok(json!({"key":"text","value":text}))
        }
        _ => bail!("Unsupported variable operation"),
    }
}

fn update(
    p: &Project,
    data: &V,
    editing: Option<&str>,
    confirming: Option<&str>,
) -> Result<Option<Project>> {
    let obj = data.as_object().context("Invalid variable request")?;
    ensure!(
        data["action"] == "change_variable"
            && obj.keys().all(|key| matches!(
                key.as_str(),
                "action" | "id" | "name" | "index" | "key" | "value" | "variableAction"
            )),
        "Unexpected variable field"
    );
    ensure!(
        ["id", "name", "index"]
            .iter()
            .filter(|k| obj.contains_key(**k))
            .count()
            == 1,
        "Choose exactly one variable"
    );
    if let Some(name) = data.get("name") {
        model::name(name.as_str().context("Expected a variable name")?)?;
    }
    let manifest = &p
        .interchange_data
        .as_deref()
        .context("No variables in this project")?["manifest"];
    for record in [manifest, &manifest["project"]] {
        ensure!(
            record.is_object()
                && ["locked", "readOnly", "gpuiProtected", "variablesLocked"]
                    .into_iter()
                    .all(|key| record.get(key).is_none_or(|v| v == false)),
            "Project variables are locked"
        );
    }
    ensure!(
        store(p).as_object().is_some_and(|v| v.len() <= model::MAX),
        "Invalid variable list"
    );
    // Reuse the same bounded, non-fuzzy one-based selector as the local
    // controls. It also rejects ambiguous normalized names and large requests.
    let (id, before) = trigger::locate(p, data)?;
    ensure!(
        !id.is_empty()
            && id.len() <= 128
            && !id.contains(['/', '\\'])
            && !id.chars().any(char::is_control),
        "Invalid variable ID"
    );
    ensure!(
        editing != Some(id) && confirming != Some(id),
        "Finish editing this variable first"
    );
    let input = operation(simple(before)?, data)?;
    let next = trigger::change(before, &input, str::to_owned)?;
    if next == *before {
        return Ok(None);
    }
    replace(p, id, Some(before), Some(next), false).map(Some)
}

impl Desk {
    pub(crate) fn change_local_variable(&mut self, data: &V) -> Result<()> {
        ensure!(
            !self.locked && self.page != "Edit",
            "Operator controls are locked"
        );
        let editing = self.variables.form.as_ref().map(|f| f.key.as_str());
        let confirming = self
            .variables
            .confirm
            .as_ref()
            .map(|(key, _, _)| key.as_str());
        if let Some(project) = update(self.project(), data, editing, confirming)? {
            self.install_variables(project);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn fixture() -> Project {
        let mut p = Project::empty();
        p.interchange_data = Some(Arc::new(json!({"manifest":{
            "project":{"id":"test"},"variables":{
                "a":{"name":"Score","type":"number","number":2,"default":3,"step":0.25,"minValue":1,"maxValue":5,"tags":["main"]},
                "z":{"name":"Guest name","type":"text","enabled":true,"text":"Sam"},
                "j":{"name":"Tickets","type":"random_number","number":75},
                "t":{"name":"Team","type":"text_set","activeTextSet":0}
            }
        }})));
        p
    }
    fn apply(p: &Project, mut args: V) -> Result<Option<Project>> {
        args["action"] = json!("change_variable");
        update(p, &args, None, None)
    }
    fn change(p: &Project, args: V) -> Project {
        apply(p, args).unwrap().expect("Changed value")
    }

    #[test]
    fn numbers_accept_free_show_selectors_step_legacy_and_bounded_reset() {
        let start = fixture();
        let p = change(&start, json!({"id":"a","key":"increment"}));
        assert_eq!(store(&p)["a"]["number"], 2.25);
        assert_eq!(store(&start)["a"]["number"], 2);
        let p = change(
            &p,
            json!({"name":"sCoRe","key":"number","variableAction":"decrement","value":"0.75"}),
        );
        assert_eq!(store(&p)["a"]["number"], 1.5);
        // Name order differs from key order.
        let p = change(&p, json!({"index":2,"value":600}));
        assert_eq!(store(&p)["a"]["number"], 5);
        assert!(
            apply(&p, json!({"id":"a","variableAction":"increment"}))
                .unwrap()
                .is_none()
        );
        let p = change(&p, json!({"id":"a","key":"reset"}));
        assert_eq!(store(&p)["a"]["number"], 1);
        let p = change(&p, json!({"id":"a","key":"number"}));
        assert_eq!(store(&p)["a"]["number"], 3);
        assert_eq!(store(&p)["a"]["tags"], json!(["main"]));
        let p = change(&p, json!({"id":"a","key":"value","value":1.33333333}));
        assert_eq!(store(&p)["a"]["number"], 1.333333);
    }

    #[test]
    fn text_is_literal_and_toggling_it_does_not_discard_the_value() {
        let p = change(
            &fixture(),
            json!({"name":"Guest_name","key":"text","value":"Zoë\r\n字幕"}),
        );
        let p = change(&p, json!({"id":"z"}));
        assert_eq!(store(&p)["z"]["enabled"], false);
        assert_eq!(store(&p)["z"]["text"], "Zoë\n字幕");
        let p = change(&p, json!({"index":1,"key":"enabled","value":true}));
        let p = change(&p, json!({"id":"z","key":"value","value":""}));
        assert_eq!(store(&p)["z"]["text"], "");
        assert_eq!(store(&p)["z"]["enabled"], true);
    }

    #[test]
    fn cannot_create_redirect_evaluate_or_edit_unsupported_records() {
        let p = fixture();
        for args in [
            json!({"id":"missing","key":"number","value":2}),
            json!({"name":"Scor","value":2}),
            json!({"id":"a","name":"Score","value":2}),
            json!({"index":0}),
            json!({"index":99}),
            json!({"id":"a","key":"type","value":"text"}),
            json!({"id":"a","key":"step","value":8}),
            json!({"id":"a","key":"expression","value":"1+2"}),
            json!({"id":"a","key":"increment","variableAction":"decrement"}),
            json!({"id":"a","key":"text","value":"new"}),
            json!({"id":"a","value":"NaN"}),
            json!({"id":"a","value":1e25}),
            json!({"id":"a","value":null}),
            json!({"id":"j","key":"randomize"}),
            json!({"id":"t","key":"next"}),
            json!({"id":"z","key":"enabled","value":"true"}),
            json!({"id":"z","key":"value","value":{"nested":true}}),
            json!({"id":"z","key":"text","value":"{slide_notes}"}),
            json!({"id":"z","key":"text","value":"bad\u{202e}"}),
            json!({"id":"z","key":"text","value":"x".repeat(2048)}),
            json!({"id":"z","key":"text","value":"ok","url":"https://invalid.invalid"}),
        ] {
            assert!(apply(&p, args.clone()).is_err(), "{args}");
        }
        assert_eq!(store(&p), store(&fixture()));
    }

    #[test]
    fn protected_pending_and_extended_records_remain_read_only() {
        let request = json!({"action":"change_variable","id":"z","key":"enabled"});
        let p = fixture();
        assert!(update(&p, &request, Some("z"), None).is_err());
        assert!(update(&p, &request, None, Some("z")).is_err());
        for path in [
            "/manifest/project/locked",
            "/manifest/project/readOnly",
            "/manifest/project/variablesLocked",
            "/manifest/variables/z/locked",
            "/manifest/variables/z/readOnly",
            "/manifest/variables/z/gpuiProtected",
            "/manifest/variables/z/external",
        ] {
            let mut p = fixture();
            let doc = Arc::make_mut(p.interchange_data.as_mut().unwrap());
            let (parent, key) = path.rsplit_once('/').unwrap();
            doc.pointer_mut(parent).unwrap()[key] = json!(true);
            assert!(update(&p, &request, None, None).is_err(), "{path}");
        }
        let mut p = fixture();
        let vars =
            &mut Arc::make_mut(p.interchange_data.as_mut().unwrap())["manifest"]["variables"];
        vars["other"] = vars["z"].clone();
        assert!(apply(&p, json!({"name":"guest_name"})).is_err());
    }
}
