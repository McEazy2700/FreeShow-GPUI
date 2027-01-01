//! Local control of a prepared interaction. Never start a listener or publish
//! participants' replies on receipt of a transport event.
use super::*;

#[derive(Debug, PartialEq)]
pub(crate) enum Transport {
    Start(String),
    Stop(String),
    Navigate(String, bool),
}
impl Transport {
    pub(crate) fn parse(v: &V) -> Result<Self> {
        ensure!(
            v.as_object().is_some_and(|o| o.len() == 2),
            "Specify the interaction ID"
        );
        let id = v["id"]
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 256
                    && s.trim() == *s
                    && !s.chars().any(char::is_control)
            })
            .context("Invalid interaction ID")?
            .to_owned();
        Ok(match string(&v["action"]) {
            "interaction_start" => Self::Start(id),
            "interaction_stop" => Self::Stop(id),
            "interaction_next" => Self::Navigate(id, true),
            "interaction_previous" => Self::Navigate(id, false),
            _ => anyhow::bail!("Unknown interaction action"),
        })
    }
}
impl Panel {
    fn transport(&mut self, project: &Project, cmd: Transport, now: Instant) -> Result<()> {
        ensure!(
            self.client.is_none()
                && self.editor.is_none()
                && self.delete.is_none()
                && self.login.is_none(),
            "Finish the current interaction task"
        );
        match cmd {
            Transport::Start(id) => {
                if let Some(h) = &self.live {
                    ensure!(h.key == id, "End the current interaction first");
                    return Ok(());
                }
                let doc = edit::store(project)
                    .get(&id)
                    .context("Unknown interaction")?;
                let mut host = Host::new(&id, doc)?;
                if doc["inputs"].as_array().is_some_and(|list| list.len() == 1)
                    || doc["options"]["allAtOnce"] == true
                {
                    host.game.start(0, now)?;
                }
                host.changed(now);
                self.live = Some(host);
            }
            Transport::Stop(id) => {
                let h = self.live.as_ref().context("No interaction running")?;
                ensure!(h.key == id, "Interaction is not active");
                self.stop();
            }
            Transport::Navigate(id, forward) => {
                let h = self.live.as_mut().context("Start the interaction first")?;
                ensure!(h.key == id, "Interaction is not active");
                ensure!(
                    !h.ending && !h.consent,
                    "Finish the pending host confirmation"
                );
                if h.game.navigate(forward, now)? {
                    h.published = false;
                    h.changed(now);
                }
            }
        }
        Ok(())
    }
}
impl Desk {
    pub(crate) fn api_interaction(&mut self, cmd: Transport) -> Result<()> {
        ensure!(
            !self.locked && self.popup.is_none(),
            "Finish the current task and unlock output"
        );
        self.interaction
            .transport(&self.selection.project, cmd, Instant::now())?;
        self.refresh_feed_values();
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use Transport::*;
    fn fixture() -> Project {
        let p = Project::empty();
        let quiz = json!({"name":"Local","inputs":[{"question":"Opening","type":"text","answer":"Hidden"},{"question":"Closing","type":"text"}]});
        edit::update(&p, "lab", None, Some(quiz)).unwrap()
    }
    #[test]
    fn navigate_without_network_or_disclosure() {
        let p = fixture();
        let mut panel = Panel::default();
        let now = Instant::now();
        let id = || "lab".to_string();
        let next = || Navigate(id(), true);
        let previous = || Navigate(id(), false);
        panel.transport(&p, Start(id()), now).unwrap();
        assert!(!panel.sharing());
        assert!(panel.live.as_ref().unwrap().game.active().is_none());
        panel.transport(&p, next(), now).unwrap();
        let h = panel.live.as_mut().unwrap();
        assert_eq!(h.resolve("interaction_question", 0), "Opening");
        h.game.join("one", "Speaker").unwrap();
        h.game
            .answer("one", &json!({"index":0,"value":"Hidden"}), now)
            .unwrap();
        panel.transport(&p, next(), now).unwrap();
        let h = panel.live.as_ref().unwrap();
        assert_eq!(h.moderator["revealed"], true);
        assert_eq!(h.resolve("interaction_answer", 0), "");
        assert_eq!(h.resolve("interaction_players", 0), "");
        let round = h.round;
        panel.transport(&p, Start(id()), now).unwrap();
        assert_eq!(panel.live.as_ref().unwrap().round, round);
        panel.transport(&p, next(), now).unwrap();
        assert_eq!(panel.resolve("interaction_question", 0).unwrap(), "Closing");
        panel.transport(&p, next(), now).unwrap();
        assert_eq!(panel.live.as_ref().unwrap().game.active(), Some(1));
        panel.transport(&p, previous(), now).unwrap();
        assert_eq!(panel.live.as_ref().unwrap().game.active(), Some(0));
        panel.transport(&p, previous(), now).unwrap();
        assert_eq!(panel.live.as_ref().unwrap().game.active(), None);
        assert!(panel.transport(&p, Stop("other".into()), now).is_err());
        assert!(panel.live.is_some());
        panel.transport(&p, Stop(id()), now).unwrap();
        assert!(panel.live.is_none());
    }
}
