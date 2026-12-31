//! Local find and replace. Preview a specific immutable set of source shows
//! off the UI thread, then apply in one undoable operation.
use crate::{Cmd, Desk, Field, Input, col, field, row, theme, ui::button, value};
use anyhow::{Result, ensure};
use gpui::{Context, Div, FontWeight, Task, Window, div, prelude::*, px};
use plan::Plan;
mod plan;
#[cfg(test)]
mod tests;
#[derive(Clone, Copy, Debug, PartialEq)]
enum Scope {
    Slide,
    Show,
    Project,
}
#[derive(Clone, Debug, PartialEq)]
struct Options {
    find: String,
    to: String,
    exact: bool,
    words: bool,
    notes: bool,
    scope: Scope,
    show: usize,
    slide: String,
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum Change {
    Scope,
    Case,
    Words,
    Notes,
    Preview,
    Apply,
}
pub(crate) struct Panel {
    find: Field,
    to: Field,
    exact: bool,
    words: bool,
    notes: bool,
    scope: Scope,
    plan: Option<Plan>,
    job: Option<Task<()>>,
    message: String,
}
impl Panel {
    pub fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            find: field("", "Find text", 1, w, cx),
            to: field("", "Replacement (empty deletes matches)", 1, w, cx),
            exact: true,
            words: false,
            notes: false,
            scope: Scope::Show,
            plan: None,
            job: None,
            message: String::new(),
        }
    }
    pub fn clear(&mut self) {
        self.plan = None;
        self.job = None;
        self.message.clear();
    }
}
impl Desk {
    fn replace_options(&self, cx: &Context<Self>) -> Options {
        let p = &self.replacer;
        Options {
            find: value(&p.find, cx),
            to: value(&p.to, cx),
            exact: p.exact,
            words: p.words,
            notes: p.notes,
            scope: p.scope,
            show: self.selection.show,
            slide: self.cue().id.clone(),
        }
    }
    pub(crate) fn replace_action(
        &mut self,
        action: Change,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(self.page == "Replace", "Open Find and replace first");
        if matches!(action, Change::Apply) {
            let plan = self
                .replacer
                .plan
                .take()
                .ok_or_else(|| anyhow::anyhow!("Preview changes first"))?;
            ensure!(
                plan.valid(&self.project().shows, &self.replace_options(cx)),
                "The selection or project changed. Preview again."
            );
            ensure!(!plan.outputs.is_empty(), "No changes to apply");
            self.checkpoint();
            for (i, s) in plan.outputs {
                self.selection.project.shows[i] = s;
            }
            self.changed(w, cx);
            self.replacer.message =
                format!("Applied {} replacements. Use Undo to revert.", plan.count);
            return Ok(());
        }
        let p = &mut self.replacer;
        p.clear();
        match action {
            Change::Case => p.exact = !p.exact,
            Change::Notes => p.notes = !p.notes,
            Change::Words => p.words = !p.words,
            Change::Scope => {
                p.scope = match p.scope {
                    Scope::Slide => Scope::Show,
                    Scope::Show => Scope::Project,
                    Scope::Project => Scope::Slide,
                }
            }
            Change::Preview => {
                let options = self.replace_options(cx);
                let sources = self.project().shows.clone();
                self.replacer.job = Some(cx.spawn(async move |this, cx| {
                    let outcome = cx
                        .background_executor()
                        .spawn(async move { Plan::make(sources, options) })
                        .await;
                    let _ = this.update(cx, |d, cx| {
                        if d.page != "Replace" {
                            return;
                        }
                        d.replacer.job = None;
                        match outcome {
                            Ok(plan) => d.replacer.plan = Some(plan),
                            Err(e) => d.replacer.message = e.to_string(),
                        }
                        cx.notify();
                    });
                }));
            }
            Change::Apply => unreachable!(),
        }
        Ok(())
    }
    pub(crate) fn replace_panel(&self, view: Div, cx: &Context<Self>) -> Div {
        let p = &self.replacer;
        let option = |name: &'static str, cmd, on| {
            button(cx, "", name, Cmd::ReplaceText(cmd)).bg(theme::chrome(if on {
                0x9e005e
            } else {
                0x303543
            }))
        };
        let scope = match p.scope {
            Scope::Slide => "This slide",
            Scope::Show => "This show",
            Scope::Project => "Whole project",
        };
        let mut body=col().flex_none().gap_2().p_3()
        .child(row().justify_between().child(div().font_weight(FontWeight::BOLD).child("Find and replace"))
               .child(button(cx,"close","Close",Cmd::Page("Show"))))
        .child(div().truncate().child(format!("{}  ·  slide {}",self.show().name(),self.selection.cue+1)))
        .child(Input::new(&p.find)).child(Input::new(&p.to))
        .child(row().flex_wrap().gap_1()
          .child(option(scope,Change::Scope,true))
          .child(option("Match case",Change::Case,p.exact))
          .child(option("Whole words",Change::Words,p.words))
          .child(option("Include notes",Change::Notes,p.notes)))
        .child(div().text_size(px(12.)).child("Checks text lines and table cells. Linked slides change everywhere they appear. Locked content is skipped."))
        .child(row().gap_2().child(option("Preview changes",Change::Preview,true))
               .when(p.job.is_some(),|v|v.child("Checking…")))
        .when(!p.message.is_empty(),|v|v.child(p.message.clone()));
        if let Some(plan) = &p.plan {
            if !plan.valid(&self.project().shows, &self.replace_options(cx)) {
                body = body.child("Settings or source changed. Preview again before applying.");
            } else {
                body = body.child(format!(
                    "{} matches in {} shows   ·   {} locked entries skipped",
                    plan.count,
                    plan.outputs.len(),
                    plan.skipped
                ));
                if plan.count > 0 {
                    let verb = if plan.input.to.is_empty() {
                        "Delete"
                    } else {
                        "Replace"
                    };
                    body = body.child(
                        row().gap_2().child(
                            button(
                                cx,
                                "",
                                format!("{verb} all {} matches", plan.count),
                                Cmd::ReplaceText(Change::Apply),
                            )
                            .bg(theme::chrome(0x862643)),
                        ),
                    );
                    if plan.changes.len() == 100 {
                        body = body.child("Showing the first 100 changed lines.");
                    }
                    body = body.children(plan.changes.iter().map(|[label, old, new]| {
                        col()
                            .flex_none()
                            .gap_1()
                            .p_2()
                            .bg(theme::chrome(0x242832))
                            .child(div().text_size(px(12.)).child(label.clone()))
                            .child(div().text_color(theme::chrome(0xff7d95)).child(old.clone()))
                            .child(div().text_color(theme::chrome(0x63efc9)).child(
                                if new.is_empty() {
                                    "[empty]".into()
                                } else {
                                    new.clone()
                                },
                            ))
                    }));
                }
            }
        }
        view.child(
            col()
                .id("replacement-list")
                .size_full()
                .overflow_y_scroll()
                .child(body),
        )
    }
}
