use super::{Desk, DropAt, Order, source};
use crate::{Cmd, Show, V, json, position::protected_intact, show::make_item};
use gpui::{Context, Focusable, Window};
use std::{collections::BTreeSet, sync::Arc};

fn sample() -> Show {
    let mut s = Show::new("Stack", &[("Intro", "Back")]);
    let id = s.cues[0].id.clone();
    let mut back = make_item("Back");
    back["id"] = json!("duplicate");
    back["actions"] = json!({"showTimer":2,"unknown":{"field":55}});
    back["metadata"] = json!({"opaque":[1,2,3]});
    let mut locked = make_item("Locked");
    locked["locked"] = json!(true);
    let mut hidden = make_item("Hidden");
    hidden["hidden"] = json!(true);
    let mut top = make_item("Front");
    top["id"] = back["id"].clone();
    let mut readonly = make_item("Read only");
    readonly["readOnly"] = json!(true);
    s.data["slides"][&id]["items"] = json!([
        back, locked, hidden,
        {"type":"clock","clock":{"type":"digital","dateFormat":"none","seconds":true},
        "style":"left:12px;top:111px;width:230px;height:120px;","extension":2},
        {"type":"future","custom":{"keep":"me"}}, make_item("Middle"), readonly, top
    ]);
    s.compile().unwrap();
    s
}

#[test]
fn multi_move_preserves_all_object_keys_and_pins_hidden_or_protected_indices() {
    let mut show = sample();
    let before = show.clone();
    let cue = show.cues[0].clone();
    let old = source(&before, &cue);
    let ids = BTreeSet::from([0, 5]);
    let plan = Order::plan(&show, &cue, &ids, 5, DropAt::Front)
        .unwrap()
        .unwrap();
    assert_eq!(plan.selected, BTreeSet::from([5, 7]));
    assert_eq!(plan.primary, 7);
    plan.apply(&mut show, &cue).unwrap();
    protected_intact(&before, &show, &cue).unwrap();
    for (to, from) in [3, 1, 2, 7, 4, 0, 6, 5].into_iter().enumerate() {
        assert_eq!(source(&show, &cue)[to], old[from]);
    }
    let saved = Show::parse(&String::from_utf8(show.export().unwrap()).unwrap()).unwrap();
    assert_eq!(saved.data, show.data);
    assert_eq!(saved.cues[0].layers.last().unwrap().text, "Middle");
}

#[test]
fn reject_bad_target_and_mixed_protection_without_touching_the_document() {
    let mut show = sample();
    let cue = show.cues[0].clone();
    let old = show.data.clone();
    for bad in [1, 2, 4, 6, 8, usize::MAX] {
        assert!(Order::plan(&show, &cue, &BTreeSet::from([0, bad]), 0, DropAt::Front).is_err());
    }
    let single = BTreeSet::from([0]);
    assert!(Order::plan(&show, &cue, &single, 0, DropAt::Gap(99)).is_err());
    assert!(Order::plan(&show, &cue, &single, 7, DropAt::Back).is_err());
    assert!(
        Order::plan(&show, &cue, &single, 0, DropAt::Back)
            .unwrap()
            .is_none()
    );
    let plan = Order::plan(&show, &cue, &single, 0, DropAt::Forward)
        .unwrap()
        .unwrap();
    assert_eq!(plan.primary, 3);
    assert_eq!(old, show.data);
    show.data["slides"][&cue.id]["items"][3]["locked"] = json!(true);
    let changed = show.data.clone();
    assert!(plan.apply(&mut show, &cue).is_err());
    assert_eq!(changed, show.data);
    show.order()[0]["readOnly"] = json!(true);
    assert!(Order::plan(&show, &cue, &single, 0, DropAt::Front).is_err());
}

#[test]
fn all_gap_moves_keep_relative_order_and_remap_selected_ordinal() {
    let mut show = Show::new("Stack", &[("Intro", "Test")]);
    let id = show.cues[0].id.clone();
    show.data["slides"][&id]["items"] =
        V::Array((0..6).map(|i| make_item(&i.to_string())).collect());
    show.compile().unwrap();
    let cue = &show.cues[0];
    for bits in 1..64 {
        let chosen = (0..6)
            .filter(|i| (1 << i) & bits != 0)
            .collect::<BTreeSet<usize>>();
        let primary = *chosen.last().unwrap();
        for gap in 0..=6 {
            let mut moved = show.clone();
            let mut selected = chosen.clone();
            let mut pointer = primary;
            if let Some(p) = Order::plan(&show, cue, &chosen, primary, DropAt::Gap(gap)).unwrap() {
                p.apply(&mut moved, cue).unwrap();
                selected = p.selected;
                pointer = p.primary;
            }
            assert_eq!(source(&moved, cue)[pointer], source(&show, cue)[primary]);
            for flag in [false, true] {
                let pick = |indices: &BTreeSet<usize>, doc: &Show| {
                    source(doc, cue)
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| indices.contains(i) == flag)
                        .map(|(_, v)| v.clone())
                        .collect::<Vec<_>>()
                };
                assert_eq!(pick(&chosen, &show), pick(&selected, &moved));
            }
        }
    }
}

#[test]
fn labels_use_short_plain_identifiers_without_full_paths_or_remote_uris() {
    use super::view::label;
    assert_eq!(
        label(&json!({"src":"C:\\Service\\Still.png"}), None).2,
        "Still.png"
    );
    assert!(
        label(
            &json!({"src":"https://example.invalid/path?query=private"}),
            None
        )
        .2
        .is_empty()
    );
    let text = label(&json!({"name":"abc\n".repeat(100)}), None).2;
    assert!(!text.contains('\n') && text.chars().count() == 56);
}

impl Desk {
    pub(crate) fn layers_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let redo = self.redo.clone();
        self.handle(Cmd::Page("Edit"), w, cx);
        let before = self.show().data.clone();
        let program = self.screen.current.as_ref().map(|c| c.text.clone());
        let undo = self.undo.len();
        self.handle(Cmd::AddBox, w, cx);
        assert_eq!(self.editor.style.item, 1, "{}", self.status);
        self.layer_shelf.open = true;
        // Select the underlying layer, then extend above it and re-enter
        // a native text input from the multi-selection.
        self.select_layer(0, false, w, cx).unwrap();
        assert_eq!(self.editor.style.item, 0);
        self.select_layer(1, true, w, cx).unwrap();
        assert_eq!(self.layer_selection(), BTreeSet::from([0, 1]));
        assert!(self.focus_layer_text(1, w, cx).unwrap());
        assert_eq!(self.editor.style.item, 1);
        assert!(self.editor.body.read(cx).focus_handle(cx).is_focused(w));
        assert!(!self.editor.position.active());
        let drag = self.layer_drag(1, &Arc::new(self.layer_selection()), "Test".into());
        self.editor
            .body
            .update(cx, |f, cx| f.set_value("Draft label", w, cx));
        self.move_layers(&drag, DropAt::Gap(0), w, cx).unwrap();
        assert_eq!(self.cue().layers[0].text, "Draft label");
        assert_eq!(self.editor.style.item, 0);
        assert!(self.editor.canvas_focus.is_focused(w));
        assert!(self.move_layers(&drag, DropAt::Front, w, cx).is_err());
        assert_eq!(self.undo.len(), undo + 3);
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(self.cue().layers[1].text, "Draft label");
        self.handle(Cmd::Undo(true), w, cx);
        assert_eq!(self.cue().layers[0].text, "Draft label");
        for _ in 0..3 {
            self.handle(Cmd::Undo(false), w, cx);
        }
        self.redo = redo;
        assert_eq!(self.show().data, before);
        assert_eq!(
            self.screen.current.as_ref().map(|c| c.text.clone()),
            program
        );
        self.handle(Cmd::Page("Show"), w, cx);
        assert!(!self.layer_shelf.open);
    }
}
