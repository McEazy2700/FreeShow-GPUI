use super::{Face, Frame, V, string};

fn clip(s: &str) -> String {
    if s.is_empty() {
        "—".into()
    } else {
        s.chars().take(80).collect()
    }
}
pub(super) fn resolve(v: &V, f: &Frame<'_>) -> (Face, String) {
    let accent = crate::show::color(string(&v["accent"]), 0xf70877);
    let total = f.show.cues.len();
    let n = (f.index + 1).min(total);
    let kind = string(&v["type"]);
    let text = format!("{n}/{total}");
    if kind == "bar" {
        return (
            Face::Bar(n as f32 / total.max(1) as f32, Some(accent)),
            text,
        );
    }
    let mut items = vec![];
    match kind {
        "group" => {
            let mut parent = f.index;
            while parent > 0 && f.show.cues.get(parent).is_some_and(|c| c.child) {
                parent -= 1;
            }
            let visible = |i: &usize| {
                let c = &f.show.cues[*i];
                !c.child && !c.disabled && !c.group.starts_with('~')
            };
            let prior = (0..parent.min(total))
                .rev()
                .filter(visible)
                .take(31)
                .collect::<Vec<_>>();
            for i in prior
                .into_iter()
                .rev()
                .chain((parent..total).filter(visible).take(31))
            {
                let c = &f.show.cues[i];
                let mut name = if v["oneLetter"] == true {
                    c.group
                        .chars()
                        .next()
                        .unwrap_or('—')
                        .to_uppercase()
                        .to_string()
                } else {
                    clip(&c.group)
                };
                if i == parent
                    && v["childProgress"] == true
                    && (f.index != i || f.show.cues.get(i + 1).is_some_and(|c| c.child))
                {
                    name.push_str(&format!(".{}", f.index - i + 1));
                }
                items.push((name, i == parent));
            }
        }
        "project" => {
            let key = string(&v["projectMetadata"]);
            if let Some(shows) = f.project {
                let first = f
                    .project_index
                    .saturating_sub(15)
                    .min(shows.len().saturating_sub(31));
                for (i, s) in shows.iter().enumerate().skip(first).take(31) {
                    let text = if matches!(key, "" | "name") {
                        clip(s.name())
                    } else {
                        let data = s.data["quickAccess"]["metadata"]
                            .get(key)
                            .unwrap_or(&s.data["meta"][key]);
                        if data.is_number() {
                            data.to_string()
                        } else {
                            clip(string(data))
                        }
                    };
                    items.push((text, i == f.project_index));
                }
            } else {
                items.push((clip(f.show.name()), true));
            }
        }
        _ => return (Face::Text(Some(accent)), text),
    }
    let current = items
        .iter()
        .find(|(_, active)| *active)
        .map(|(label, _)| label.clone())
        .unwrap_or_default();
    (Face::Strip(items, accent), current)
}
