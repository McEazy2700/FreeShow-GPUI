//! Templates edit source slides. A slide can occur inside a locked group
//! or a locked layout even if the selected occurrence itself is unlocked.
use crate::{Show, V, json};
use anyhow::{Context, Result, ensure};
use std::collections::HashSet;

pub(super) fn check(show: &Show, only: Option<&str>) -> Result<()> {
    ensure!(show.data["locked"] != true, "This show is locked");
    let slides = show.data["slides"].as_object().context("Missing slides")?;
    if let Some(id) = only {
        ensure!(slides.contains_key(id), "Slide no longer exists");
    }

    // Compute parent groups once, rather than expanding their children on
    // every repetition in every layout.
    let mut groups = HashSet::new();
    for (id, slide) in slides {
        let selected = only.is_none_or(|key| id == key);
        if selected {
            ensure!(
                slide.is_object() && (slide["settings"].is_object() || slide["settings"].is_null()),
                "Invalid slide settings"
            );
        }
        if let Some(key) = only
            && !selected
        {
            let contains = slide["children"].as_array().is_some_and(|children| {
                children
                    .iter()
                    .any(|child| child.as_str().or_else(|| child[0].as_str()) == Some(key))
            });
            if !contains {
                continue;
            }
            groups.insert(id.as_str());
        }
        ensure!(
            slide["locked"] != true,
            "Template would change a locked slide or group"
        );
    }
    for layout in show.data["layouts"]
        .as_object()
        .context("Missing layouts")?
        .values()
    {
        for entry in layout["slides"].as_array().into_iter().flatten() {
            if let Some(key) = only
                && entry["id"] != key
                && !entry["id"].as_str().is_some_and(|id| groups.contains(id))
            {
                continue;
            }
            ensure!(
                layout["locked"] != true && entry["locked"] != true,
                "Template would change a locked layout or group"
            );
            if let Some(children) = entry["children"].as_object() {
                ensure!(
                    !children.iter().any(
                        |(id, opts)| only.is_none_or(|key| key == id) && opts["locked"] == true
                    ),
                    "Template would change a locked slide"
                );
            }
        }
    }
    Ok(())
}

// The palette only changes the background. It must not reject unrelated
// locked text boxes or edit their styles.
pub(crate) fn background(show: &mut Show, color: &str) -> Result<()> {
    check(show, None)?;
    show.data["gpuiBackground"] = json!(color);
    let slides = show.data["slides"]
        .as_object_mut()
        .context("Missing slides")?;
    for slide in slides.values_mut() {
        slide["settings"]["color"] = if color == "night" {
            V::Null
        } else {
            json!(color)
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::document::Template;
    use super::*;

    fn show() -> (Show, String, String) {
        let mut show = Show::new("Test", &[("Verse", "A"), ("Chorus", "B")]);
        let parent = show.cues[0].id.clone();
        let child = show.cues[1].id.clone();
        show.order().pop();
        show.data["slides"][&parent]["children"] = json!([[child]]);
        show.data["layouts"]["alternate"] = json!({"slides":[{"id":parent},{"id":parent}]});
        show.compile().unwrap();
        (show, parent, child)
    }

    #[test]
    fn background_palette_preflights_hidden_and_child_slides_before_mutation() {
        let (mut show, _, child) = show();
        show.data["slides"][&child]["locked"] = json!(true);
        let before = show.data.clone();
        assert!(background(&mut show, "#121212").is_err());
        assert_eq!(show.data, before);

        show.data["slides"][&child]["locked"] = json!(false);
        show.data["slides"]["hidden"] = json!({"locked":true,"settings":{"color":"#ededed"}});
        show.data["layouts"]["alternate"]["slides"][0] = json!({"id":"hidden"});
        let before = show.data.clone();
        assert!(background(&mut show, "night").is_err());
        assert_eq!(show.data, before);
    }

    #[test]
    fn saved_template_checks_shared_group_and_occurrence_locks_across_layouts() {
        let (mut show, parent, child) = show();
        let template = Template::from_slide(&show, &parent, "One").unwrap();
        show.data["slides"][&parent]["locked"] = json!(true);
        assert!(template.apply(&show, Some(&child)).is_err());
        show.data["slides"][&parent]["locked"] = json!(false);
        show.data["layouts"]["alternate"]["slides"][1]["children"][&child]["locked"] = json!(true);
        assert!(template.apply(&show, None).is_err());
        assert!(template.apply(&show, Some(&child)).is_err());
        assert!(template.apply(&show, Some(&parent)).is_ok());
        show.data["layouts"]["alternate"]["locked"] = json!(true);
        assert!(template.apply(&show, Some(&parent)).is_err());
        assert!(background(&mut show, "#abcded").is_err());
    }

    #[test]
    fn protected_text_blocks_style_changes_but_not_an_unrelated_background() {
        let (mut show, parent, child) = show();
        let template = Template::from_slide(&show, &parent, "One").unwrap();
        show.data["slides"][&child]["items"][0]["locked"] = json!(true);
        let original = show.data["slides"][&child]["items"].clone();
        assert!(template.apply(&show, None).is_err());
        assert!(template.apply(&show, Some(&child)).is_err());
        assert!(template.apply(&show, Some(&parent)).is_ok());
        background(&mut show, "#121212").unwrap();
        assert_eq!(show.data["slides"][&child]["settings"]["color"], "#121212");
        assert_eq!(show.data["slides"][&child]["items"], original);
        background(&mut show, "night").unwrap();
        assert!(show.data["slides"][&parent]["settings"]["color"].is_null());
    }
}
