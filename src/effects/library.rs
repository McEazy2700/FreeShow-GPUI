use super::*;
use designer::Draft;
impl Running {
    pub(super) fn document(&self) -> V {
        let mut doc = self.spec.raw.clone();
        let m = doc.as_object_mut().unwrap();
        m.remove("id");
        m.remove("isDefault");
        doc["displayDuration"] = json!(self.params.seconds);
        doc["gpuiSpeed"] = json!(self.params.speed);
        doc["opacity"] = json!(self.params.alpha);
        doc["placeUnderSlide"] = json!(self.params.under);
        doc
    }
}
impl Panel {
    pub(super) fn select_key(&mut self, key: &str) -> Result<()> {
        let index = self
            .specs
            .iter()
            .position(|s| s.id == key)
            .context("Choose an effect")?;
        self.select(index)
    }
    fn begin(
        &mut self,
        doc: V,
        key: Option<String>,
        w: &mut Window,
        cx: &mut Context<Desk>,
    ) -> Result<()> {
        ensure!(self.draft.is_none(), "Finish editing the current effect");
        self.draft = Some(Draft::new(doc, key, w, cx)?);
        Ok(())
    }
}
impl Desk {
    pub(super) fn edit_effect(
        &mut self,
        op: Edit,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let p = &mut self.effects;
        let confirmed = p.confirming.take();
        if let Some(pending) = &p.pending {
            if let Edit::Pick(i) = op {
                let doc = pending.items.get(i).context("Choose an effect")?.clone();
                p.begin(doc, None, w, cx)?;
            } else {
                ensure!(op == Edit::Cancel, "Finish choosing the effect first");
            }
            p.pending = None;
            return Ok(());
        }
        if let Some(draft) = p.draft.as_mut() {
            match op {
                Edit::Cancel => p.draft = None,
                Edit::Save => {
                    let doc = draft.document(cx)?;
                    let key = draft.key.clone().unwrap_or_else(crate::show::id);
                    ensure!(
                        draft.key.is_some() == p.library.contains_key(&key),
                        "Effect library changed"
                    );
                    let mut book = p.library.clone();
                    book.insert(key.clone(), doc);
                    p.replace(book)?;
                    p.select_key(&key)?;
                    p.draft = None;
                    self.status = "Saved effect • Take live to publish".into();
                }
                _ => draft.change(op, w, cx)?,
            }
            return Ok(());
        }
        match op {
            Edit::Import => self.import_effect(w, cx),
            Edit::New => {
                let doc = json!({
                    "name":"New effect", "style":"", "background":"", "color":null,
                    "items":[catalog::new_item("stars")?]
                });
                p.begin(doc, None, w, cx)?;
            }
            Edit::Open(copy) => {
                let prior = p.audition.as_ref().context("Choose an effect")?;
                let mut doc = prior.document();
                let key = if copy {
                    doc["name"] = json!(format!(
                        "{} copy",
                        prior.spec.name.chars().take(75).collect::<String>()
                    ));
                    None
                } else {
                    ensure!(
                        p.library.contains_key(&prior.spec.id),
                        "Built-in presets are protected. Use Copy."
                    );
                    Some(prior.spec.id.clone())
                };
                p.begin(doc, key, w, cx)?;
            }
            Edit::Delete => {
                let key = &p.audition.as_ref().context("Choose an effect")?.spec.id;
                ensure!(
                    p.library.contains_key(key),
                    "Built-in presets are protected"
                );
                if confirmed.as_ref() != Some(key) {
                    p.confirming = Some(key.clone());
                    self.status = "Click Confirm delete to remove this saved effect".into();
                    return Ok(());
                }
                let mut book = p.library.clone();
                book.remove(key);
                p.replace(book)?;
                p.audition = None;
                self.status = "Removed from the library. Live output is unchanged.".into();
            }
            Edit::Export => {
                let item = p.audition.as_ref().context("Choose an effect")?;
                let doc = item.document();
                catalog::parse("preview", &doc)?;
                let data = serde_json::to_vec_pretty(&json!({(item.spec.id.clone()):doc}))?;
                self.export_effect(data, cx);
            }
            _ => anyhow::bail!("Open the effect editor first"),
        }
        Ok(())
    }
    fn import_effect(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import FreeShow effect JSON".into()),
        });
        let exec = cx.background_executor().clone();
        cx.spawn_in(w, async move |this, cx| {
            let result = match rx.await {
                Ok(Ok(Some(files))) => {
                    exec.spawn(async move {
                        let path = files.first().context("Choose an effect")?;
                        catalog::import(&catalog::bytes(path)?)
                    })
                    .await
                }
                Ok(Err(e)) => Err(e),
                _ => return,
            };
            let _ = this.update_in(cx, |d, w, cx| {
                let opened = result.and_then(|mut pending| {
                    ensure!(d.drawer == "Effects", "Reopen Effects to import a file");
                    ensure!(
                        d.effects.pending.is_none() && d.effects.draft.is_none(),
                        "Finish the current import first"
                    );
                    if pending.items.len() == 1 && pending.skipped == 0 {
                        d.effects.begin(pending.items.remove(0), None, w, cx)
                    } else {
                        d.effects.pending = Some(pending);
                        Ok(())
                    }
                });
                d.status = opened.map_or_else(
                    |e| e.to_string(),
                    |_| "Review the private preview and save a new effect".into(),
                );
                cx.notify();
            });
        })
        .detach();
    }
    fn export_effect(&self, data: Vec<u8>, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_new_path(
            &dirs::document_dir().unwrap_or_else(home),
            Some("effect.json"),
        );
        let exec = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let status = match rx.await {
                Ok(Ok(Some(mut path))) => {
                    if path.extension().is_none() {
                        path.set_extension("json");
                    }
                    exec.spawn(async move {
                        ensure!(
                            crate::show::local_file(&path)
                                && path
                                    .extension()
                                    .is_some_and(|s| s.eq_ignore_ascii_case("json")),
                            "Choose a local JSON destination"
                        );
                        crate::show::save(&path, &data)
                    })
                    .await
                    .map_or_else(|e| e.to_string(), |_| "Exported effect".into())
                }
                Ok(Err(e)) => e.to_string(),
                _ => return,
            };
            let _ = this.update(cx, |d, cx| {
                d.status = status;
                cx.notify();
            });
        })
        .detach();
    }
}
