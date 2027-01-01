//! Address outputs by stable IDs. Resolve and validate the complete change
//! before committing, including for displays that are temporarily closed.
use super::*;
use serde_json::{Value, json};

impl Config {
    fn output_id(&self, i: usize) -> &str {
        match i {
            0 => "audience",
            STAGE => "stage",
            _ => self.0[i].routing_id.as_deref().unwrap_or_default(),
        }
    }
    fn routes(&self, id: Option<&str>, stage: bool) -> Result<Vec<usize>> {
        let list: Vec<_> = (0..self.0.len())
            .filter(|&i| {
                self.target(i).is_some() == stage
                    && id.is_none_or(|s| !s.is_empty() && s == self.output_id(i))
            })
            .collect();
        ensure!(!list.is_empty(), "Output unavailable or wrong type");
        Ok(list)
    }
}

impl Manager {
    pub(crate) fn source_output_id(&self, i: usize) -> Option<&str> {
        let profile = self.config.0.get(i)?;
        if self.is_stage(i) || profile.hidden.media {
            return None;
        }
        Some(self.config.output_id(i)).filter(|id| !id.is_empty())
    }
    pub(crate) fn route_state(&self, id: &str) -> Result<(usize, bool)> {
        let i = (0..self.count())
            .find(|&i| !id.is_empty() && self.config.output_id(i) == id)
            .context("Output unavailable")?;
        Ok((i, self.states[i].binding().is_some()))
    }
}
impl Desk {
    pub(crate) fn api_outputs(&self) -> Value {
        let c = &self.displays.config;
        Value::Array((0..c.0.len()).map(|i|{
            let target=c.target(i);
            let stage_id=target.map(|t|match t{Target::Follow=>"follow",Target::Builtin=>"default",Target::Saved(id)=>id.as_str()});
            json!({"id":c.output_id(i),"name":c.title(i),"type":if target.is_some(){"stage"}else{"output"},
                "active":self.outputs[i].is_some(),"stageLayoutId":stage_id,"paired":i==STAGE && self.designer.follows_peer(),
                "sceneStyle":target.is_none() && self.screen.scenes.overrides_style(i)})
        }).collect())
    }
    pub(crate) fn api_stage_layouts(&self) -> Value {
        let mut rows = vec![
            json!({"id":"follow","name":"Follow designer"}),
            json!({"id":"default","name":"Default"}),
        ];
        rows.extend(
            self.designer
                .choices()
                .map(|(id, name)| json!({"id":id,"name":name})),
        );
        Value::Array(rows)
    }
    pub(crate) fn api_apply_style(
        &mut self,
        output: Option<&str>,
        id: &str,
        cx: &App,
    ) -> Result<()> {
        let targets = self.displays.config.routes(output, false)?;
        let style = crate::styles::resolve(id)?;
        let mut next = self.displays.config.clone();
        for i in targets {
            ensure!(
                self.style_editor.as_ref().is_none_or(|e| e.index != i),
                "Close the output style editor first"
            );
            ensure!(
                !self.screen.scenes.overrides_style(i),
                "The live scene controls this style"
            );
            ensure!(
                style.bounds(self.output_size(i, cx)).is_some(),
                "Margins leave no visible screen on {}",
                next.title(i)
            );
            next.0[i].style = style.clone();
        }
        if next != self.displays.config {
            self.displays.commit(next)?;
        }
        Ok(())
    }
    pub(crate) fn api_stage_layout(&mut self, output: Option<&str>, id: &str) -> Result<()> {
        let targets = self.displays.config.routes(output, true)?;
        let target = match id {
            "follow" => Target::Follow,
            "default" => Target::Builtin,
            _ => Target::Saved(id.to_owned()),
        };
        self.assign_stage_outputs(&targets, target)
    }
    pub(super) fn assign_stage_outputs(&mut self, targets: &[usize], target: Target) -> Result<()> {
        ensure!(
            !targets.contains(&STAGE) || !self.designer.follows_peer(),
            "Disconnect the paired stage first"
        );
        target.validate()?;
        self.designer.ensure_saved(&target)?;
        let mut next = self.displays.config.clone();
        for &i in targets {
            next.0[i].stage = Some(target.clone());
        }
        if next != self.displays.config {
            self.displays.commit(next)?;
            for &i in targets {
                self.displays.stage_cache[i] = Cache::default();
            }
        }
        Ok(())
    }
}

#[test]
fn address_survives_reordering_removal_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("displays.json");
    let mut c = Config::default();
    c.0[STAGE].stage = Some(Target::Builtin);
    let a = crate::show::id();
    let b = crate::show::id();
    for id in [&a, &b] {
        c.0.push(Profile {
            routing_id: Some(id.clone()),
            ..Default::default()
        });
    }
    c.save(&path).unwrap();
    let mut c = Config::load(&path, None, &[]).unwrap();
    assert_eq!(c.target(STAGE), Some(&Target::Builtin));
    assert_eq!(c.routes(None, false).unwrap(), [0, 2, 3]);
    assert!(c.routes(Some("stage"), false).is_err());
    assert!(c.routes(Some(&a), true).is_err());
    c.0.remove(2);
    assert!(c.routes(Some(&a), false).is_err());
    assert_eq!(c.routes(Some(&b), false).unwrap(), [2]);
    c.0.push(c.0[2].clone());
    assert!(c.validate().is_err());
}
