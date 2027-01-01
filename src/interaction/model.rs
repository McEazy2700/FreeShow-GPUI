//! In-memory, server-authoritative interaction rounds. The imported document is
//! never retained or serialized to clients. Only explicitly public keys survive.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, hash_map::RandomState},
    hash::BuildHasher,
    time::{Duration, Instant},
};

const MAX_PLAYERS: usize = 500;
const MAX_INPUTS: usize = 128;
const MAX_REPLIES: usize = 8;
const MAX_ANSWER_BYTES: usize = 4096;

fn checked(s: &str, limit: usize) -> Result<&str> {
    ensure!(
        s.len() <= limit
            && !s.trim().is_empty()
            && !s
                .chars()
                .any(|c| c.is_control()
                    || matches!(c, '\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
        "Invalid or oversized text"
    );
    Ok(s.trim())
}
fn number(v: &Value) -> Result<f64> {
    v.as_f64()
        .or_else(|| {
            let s = v.as_str()?;
            if s.len() > 64 {
                return None;
            }
            s.trim().parse().ok()
        })
        .filter(|n| n.is_finite() && n.abs() <= 10_000_000.)
        .context("Invalid number")
}
fn display(v: &Value) -> String {
    match v {
        Value::Array(a) => a.iter().map(display).collect::<Vec<_>>().join(", "),
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), |x| x.to_string()),
        _ => v.as_str().unwrap_or_default().to_owned(),
    }
}
fn slots(parts: Vec<String>, sep: &str) -> Vec<String> {
    std::iter::once(parts.join(sep)).chain(parts).collect()
}

struct Reply {
    player: usize,
    value: Value,
    correct: bool,
    elapsed: Duration,
}

struct Question {
    public: Value,
    choices: Vec<String>,
    key: Value,
    replies: Vec<Reply>,
    credited: HashSet<usize>,
    counts: [u8; MAX_PLAYERS],
}

impl Question {
    fn parse(i: usize, v: &Value) -> Result<Self> {
        let kind = v["type"].as_str().context("Missing question type")?;
        let prompt = v["question"].as_str().context("Missing question")?;
        ensure!(
            prompt.len() <= 4096 && !prompt.contains('\0'),
            "Invalid question"
        );
        let allowed: &[&str] = match kind {
            "heading" => &["none"],
            "text" => &["input"],
            "number" => &["input", "slider", "number_range", "time_range"],
            "multi_choice" => &["buttons", "checkbox", "dropdown", "radio"],
            _ => bail!("Unknown question type"),
        };
        let control = v["inputType"].as_str().unwrap_or(allowed[0]);
        ensure!(allowed.contains(&control), "Invalid input type");
        let mut public = json!({"index":i,"question":prompt,"type":kind,"inputType":control});
        let mut key = Value::Null;
        let mut choices = Vec::new();
        let answer = &v["answer"];
        match kind {
            "multi_choice" => {
                let opts = v["options"].as_array().context("Missing choices")?;
                ensure!(
                    (1..=64).contains(&opts.len()),
                    "Choose between 1 and 64 options"
                );
                let mut correct = Vec::new();
                for opt in opts {
                    let label =
                        checked(opt["value"].as_str().context("Invalid choice")?, 256)?.to_owned();
                    ensure!(!choices.contains(&label), "Duplicate choice");
                    if opt["isAnswer"] == true {
                        correct.push(label.clone());
                    }
                    choices.push(label);
                }
                ensure!(
                    control == "checkbox" || correct.len() <= 1,
                    "Use checkboxes for multiple correct choices"
                );
                ensure!(
                    correct.iter().map(String::len).sum::<usize>() <= MAX_ANSWER_BYTES,
                    "Answer is too long"
                );
                if !correct.is_empty() {
                    key = json!(correct);
                }
                if v["randomize"] == true {
                    let seed = RandomState::new();
                    choices.sort_by_cached_key(|label| seed.hash_one(label));
                }
                public["options"] = choices.iter().map(|s| json!({"value":s})).collect();
            }
            "number" => {
                let bound = |k: &str, d: f64| if v[k].is_null() { Ok(d) } else { number(&v[k]) };
                let (min, max) = (bound("min", 0.)?, bound("max", 1000.)?);
                ensure!(min <= max, "Reversed numeric range");
                public["min"] = json!(min);
                public["max"] = json!(max);
                if !answer.is_null() && answer != "" {
                    let n = number(answer)?;
                    // The upstream editor uses -1 for a blank numeric key.
                    if n != -1. || min <= -1. {
                        ensure!((min..=max).contains(&n), "Answer outside range");
                        key = json!(n);
                    }
                }
            }
            "text" => {
                public["allowMultiple"] = json!(v["allowMultiple"] == true);
                if !answer.is_null() {
                    let s = answer.as_str().context("Invalid text answer")?;
                    if !s.trim().is_empty() {
                        key = json!(checked(s, 512)?);
                    }
                }
            }
            _ => {}
        }
        Ok(Self {
            public,
            choices,
            key,
            replies: vec![],
            credited: HashSet::new(),
            counts: [0; MAX_PLAYERS],
        })
    }

    fn capacity(&self) -> usize {
        if self.public["type"] == "heading" {
            0
        } else if self.public["allowMultiple"] == true {
            MAX_REPLIES
        } else {
            1
        }
    }

    fn reply(
        &mut self,
        player: usize,
        v: &Value,
        elapsed: Duration,
        budget: &mut usize,
    ) -> Result<()> {
        ensure!(
            (self.counts[player] as usize) < self.capacity(),
            "Already answered"
        );
        let (value, correct) = match self.public["type"].as_str() {
            Some("number") => {
                let n = number(v)?;
                ensure!(
                    n >= self.public["min"].as_f64().unwrap()
                        && n <= self.public["max"].as_f64().unwrap(),
                    "Number outside range"
                );
                let value = if n.fract() == 0. {
                    json!(n as i64)
                } else {
                    json!(n)
                };
                (value, self.key.as_f64() == Some(n))
            }
            Some("text") => {
                let s = checked(v.as_str().context("Text required")?, 512)?;
                (
                    json!(s),
                    self.key
                        .as_str()
                        .is_some_and(|k| k.to_lowercase() == s.to_lowercase()),
                )
            }
            Some("multi_choice") => {
                let many = self.public["inputType"] == "checkbox";
                let selected = v
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or(std::slice::from_ref(v));
                ensure!(
                    !selected.is_empty()
                        && selected.len() <= self.choices.len()
                        && (many || selected.len() == 1),
                    "Invalid selection count"
                );
                let mut unique = HashSet::new();
                let mut bytes = 0;
                for option in selected {
                    let s = option.as_str().context("Invalid choice")?;
                    bytes += s.len();
                    ensure!(
                        bytes <= MAX_ANSWER_BYTES
                            && self.choices.iter().any(|c| c == s)
                            && unique.insert(s),
                        "Invalid or repeated choice"
                    );
                }
                let correct = self.key.as_array().is_some_and(|keys| {
                    keys.len() == selected.len() && keys.iter().all(|k| selected.contains(k))
                });
                (
                    if many {
                        json!(selected)
                    } else {
                        selected[0].clone()
                    },
                    correct,
                )
            }
            _ => bail!("Headings have no answers"),
        };

        if self.counts[player] > 0 {
            ensure!(
                !self
                    .replies
                    .iter()
                    .any(|r| r.player == player && r.value == value),
                "Already submitted"
            );
        }
        // Account for value nodes as well as string bytes. Limit total
        // retained responses, including all simultaneous questions.
        let cost = std::mem::size_of::<Reply>()
            + match &value {
                Value::Array(a) => a
                    .iter()
                    .map(|v| std::mem::size_of::<Value>() + v.as_str().unwrap_or_default().len())
                    .sum::<usize>(),
                v => v.as_str().unwrap_or_default().len(),
            };
        *budget = budget.checked_sub(cost).context("Response limit reached")?;
        self.counts[player] += 1;
        self.replies.push(Reply {
            player,
            value,
            correct,
            elapsed,
        });
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Scoring {
    Incremental,
    Falloff,
    Speed,
}
struct Player {
    name: String,
    score: u64,
}
#[derive(Clone, Copy)]
enum Phase {
    Waiting,
    Open,
    Sealed,
    Delay(Instant),
    Revealed(Option<Instant>),
}

pub(super) struct Game {
    name: String,
    questions: Vec<Question>,
    require_name: bool,
    random_names: bool,
    all: bool,
    limit: u64,
    until_next: u64,
    after_answer: u64,
    scoring: Scoring,
    points: u64,
    ids: HashMap<String, usize>,
    players: Vec<Player>,
    phase: Phase,
    index: Option<usize>,
    began: Instant,
    elapsed: u64,
    tick_value: u64,
    budget: usize,
    reviewed_players: usize,
}

impl Game {
    pub(super) fn new(doc: &Value) -> Result<Self> {
        let inputs = doc["inputs"]
            .as_array()
            .context("Expected an interaction with inputs")?;
        ensure!(
            (1..=MAX_INPUTS).contains(&inputs.len()),
            "Use 1 to 128 inputs"
        );
        let questions: Vec<Question> = inputs
            .iter()
            .enumerate()
            .map(|(i, v)| Question::parse(i, v).with_context(|| format!("Input {}", i + 1)))
            .collect::<Result<_>>()?;
        let o = &doc["options"];
        if o["allAtOnce"] == true {
            let bytes = questions
                .iter()
                .map(|q| serde_json::to_vec(&q.public).map(|b| b.len()))
                .sum::<serde_json::Result<usize>>()?;
            ensure!(bytes <= 200 * 1024, "Too much content for all-at-once mode");
        }
        let (scoring, default_points) = match o["scoreSystem"].as_str().unwrap_or("incremental") {
            "incremental" => (Scoring::Incremental, 1),
            "falloff" => (Scoring::Falloff, 10),
            "speed" => (Scoring::Speed, 100),
            _ => bail!("Unsupported score system"),
        };
        let bounded = |k: &str, d: u64, max: u64| -> Result<u64> {
            if o[k].is_null() {
                return Ok(d);
            }
            o[k].as_u64()
                .filter(|n| *n <= max)
                .with_context(|| format!("Invalid {k}"))
        };
        Ok(Self {
            name: checked(doc["name"].as_str().unwrap_or("Interaction"), 256)?.to_owned(),
            questions,
            require_name: o["requireName"] != false,
            random_names: o["randomNames"] == true,
            all: o["allAtOnce"] == true,
            limit: bounded("maxTime", 0, 86400)?,
            until_next: bounded("timeUntilNext", 0, 86400)?,
            after_answer: bounded("maxTimeAnswer", 0, 86400)?,
            scoring,
            points: bounded("scorePoints", default_points, 1_000_000)?,
            ids: HashMap::new(),
            players: vec![],
            phase: Phase::Waiting,
            index: None,
            began: Instant::now(),
            elapsed: 0,
            tick_value: 0,
            budget: 0,
            reviewed_players: 0,
        })
    }

    pub(super) fn navigate(&mut self, forward: bool, now: Instant) -> Result<bool> {
        match (self.index, forward) {
            (None, false) => return Ok(false),
            (None, true) => self.start(0, now)?,
            (Some(i), true) if !self.revealed() && !self.questions[i].key.is_null() => {
                self.close(now)
            }
            (Some(i), true) if i + 1 < self.questions.len() => self.start(i + 1, now)?,
            (Some(_), true) => return Ok(false),
            (Some(0), false) => {
                self.index = None;
                self.phase = Phase::Waiting;
                self.tick_value = 0;
                self.elapsed = 0;
            }
            (Some(i), false) => self.start(i - 1, now)?,
        }
        Ok(true)
    }

    pub(super) fn active(&self) -> Option<usize> {
        self.index
    }

    pub(super) fn join(&mut self, id: &str, name: &str) -> Result<()> {
        ensure!(checked(id, 128)? == id, "Invalid player ID");
        if let Some(i) = self.ids.get(id) {
            ensure!(
                !self.require_name || self.players[*i].name == checked(name, 80)?,
                "Player already joined"
            );
            return Ok(());
        }
        let n = self.players.len();
        ensure!(n < MAX_PLAYERS, "Session is full");
        let name = if self.require_name {
            checked(name, 80)?.to_owned()
        } else if self.random_names {
            let seed = RandomState::new().hash_one(n) as usize;
            let word = [
                "Fox", "Panda", "Otter", "Deer", "Owl", "Bear", "Seal", "Hare",
            ][seed % 8];
            format!("{word} #{}", n + 1)
        } else {
            format!("User #{}", n + 1)
        };
        self.ids.insert(id.to_owned(), n);
        self.players.push(Player { name, score: 0 });
        Ok(())
    }

    pub(super) fn start(&mut self, index: usize, now: Instant) -> Result<()> {
        ensure!(index < self.questions.len(), "No such input");
        if self.all && matches!(self.phase, Phase::Open) {
            return self.focus(index);
        }
        for q in &mut self.questions {
            q.replies.clear();
            q.counts.fill(0);
        }
        self.tick_value = 0;
        self.budget = 4 * 1024 * 1024;
        self.index = Some(index);
        self.began = now;
        self.elapsed = 0;
        self.phase = Phase::Open;
        Ok(())
    }

    pub(super) fn focus(&mut self, index: usize) -> Result<()> {
        ensure!(
            self.all && self.index.is_some() && index < self.questions.len(),
            "Cannot focus this question"
        );
        self.index = Some(index);
        Ok(())
    }

    fn accepting(&self, now: Instant) -> bool {
        matches!(self.phase, Phase::Open)
            && now >= self.began
            && (self.all
                || self.limit == 0
                || now.duration_since(self.began).as_secs() < self.limit)
    }

    pub(super) fn answer(&mut self, id: &str, attempt: &Value, now: Instant) -> Result<()> {
        ensure!(self.accepting(now), "Voting is closed");
        let player = *self.ids.get(id).context("Join before answering")?;
        let i = attempt["index"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .context("Missing input index")?;
        ensure!(self.all || self.index == Some(i), "Wrong question");
        self.questions
            .get_mut(i)
            .context("Invalid question")?
            .reply(
                player,
                &attempt["value"],
                now.duration_since(self.began),
                &mut self.budget,
            )
    }

    fn score(&mut self, index: usize) {
        let q = &mut self.questions[index];
        q.replies.sort_by_key(|r| r.elapsed);
        if q.key.is_null() {
            return;
        }
        let mut seen = HashSet::new();
        for r in q.replies.iter().filter(|r| r.correct) {
            let rank = seen.len() as u64;
            if !seen.insert(r.player) || !q.credited.insert(r.player) {
                continue;
            }
            let points = match self.scoring {
                Scoring::Incremental => self.points,
                Scoring::Falloff => self.points.saturating_sub(rank).max(1),
                Scoring::Speed => {
                    let limit = if self.limit == 0 {
                        30.
                    } else {
                        self.limit as f64
                    };
                    (self.points as f64 * (1. - (r.elapsed.as_secs_f64() / limit).min(1.))).round()
                        as u64
                }
            };
            self.players[r.player].score += points;
        }
    }

    pub(super) fn close(&mut self, now: Instant) {
        let Some(i) = self.index else { return };
        if matches!(self.phase, Phase::Revealed(_)) {
            return;
        }
        if self.all {
            for j in 0..self.questions.len() {
                self.score(j)
            }
        } else {
            self.score(i)
        }
        // New arrivals may join between questions. Never add their unreviewed
        // names to results the operator may already have published.
        self.reviewed_players = self.players.len();
        self.elapsed = self.elapsed_at(now);
        let delay = if self.questions[i].key.is_null() {
            self.until_next
        } else {
            self.after_answer
        };
        let next = (!self.all && self.limit > 0 && delay > 0 && i + 1 < self.questions.len())
            .then(|| now + Duration::from_secs(delay));
        self.phase = Phase::Revealed(next);
    }

    fn elapsed_at(&self, now: Instant) -> u64 {
        if !matches!(self.phase, Phase::Open) {
            return self.elapsed;
        }
        let s = now.saturating_duration_since(self.began).as_secs();
        if self.limit > 0 && !self.all {
            s.min(self.limit)
        } else {
            s
        }
    }

    pub(super) fn tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        while let Some(i) = self.index {
            match self.phase {
                Phase::Open
                    if !self.all && self.limit > 0 && self.elapsed_at(now) >= self.limit =>
                {
                    let at = self.began + Duration::from_secs(self.limit);
                    self.elapsed = self.limit;
                    if self.until_next == 0 {
                        self.phase = Phase::Sealed;
                    } else if !self.questions[i].key.is_null() {
                        self.phase = Phase::Delay(at + Duration::from_secs(self.until_next));
                    } else {
                        self.close(at)
                    }
                }
                Phase::Delay(at) if now >= at => self.close(at),
                Phase::Revealed(Some(at)) if now >= at => {
                    if self.start(i + 1, at).is_err() {
                        break;
                    }
                }
                _ => break,
            }
            changed = true;
        }
        let elapsed = match self.phase {
            Phase::Delay(_) | Phase::Revealed(Some(_)) => {
                now.saturating_duration_since(self.began).as_secs()
            }
            _ => self.elapsed_at(now),
        };
        changed |= elapsed != self.tick_value;
        self.tick_value = elapsed;
        changed
    }
    fn time(&self, now: Instant) -> String {
        if self.all || !self.accepting(now) {
            return String::new();
        }
        let s = self.elapsed_at(now);
        let s = if self.limit > 0 {
            self.limit.saturating_sub(s)
        } else {
            s
        };
        format!("{}:{:02}", s / 60, s % 60)
    }

    fn auto_time(&self, now: Instant) -> String {
        let (label, at) = match self.phase {
            Phase::Delay(t) => ("answer", t),
            Phase::Revealed(Some(t)) => ("next", t),
            _ => return String::new(),
        };
        let seconds = at.saturating_duration_since(now).as_secs_f64().ceil() as u64;
        format!("Until {label}: {seconds:02}s")
    }

    fn visible(&self) -> impl Iterator<Item = (usize, &Question)> {
        self.questions
            .iter()
            .enumerate()
            .filter(|(i, _)| self.index.is_some() && (self.all || Some(*i) == self.index))
    }

    fn view(&self, player: Option<usize>, now: Instant, moderator: bool) -> Value {
        let open = self.accepting(now);
        let inputs: Vec<Value> = self
            .visible()
            .filter(|(i, _)| !moderator || !self.revealed() || self.index == Some(*i))
            .map(|(_, q)| {
                let mut v = q.public.clone();
                let count = player.map_or(0, |p| q.counts[p] as usize);
                v["answered"] = json!(count > 0);
                v["canAnswer"] = json!(player.is_some() && open && count < q.capacity());
                v
            })
            .collect();
        let mut view = json!({
            "name":self.name,
            "inputIndex":self.index.map_or(-1,|i|i as i64),
            "inputCount":self.questions.len(),
            "closed":!open,
            "options":{"requireName":self.require_name,"randomNames":self.random_names,"allAtOnce":self.all,"maxTime":if self.all{0}else{self.limit}},
            "time":self.time(now),
            "joined":player.is_some(),
            "score":player.map_or(0,|p|self.players[p].score)
        });
        view["currentInputs"] = Value::Array(inputs);
        view
    }

    pub(super) fn player_view(&self, id: &str, now: Instant) -> Value {
        self.view(self.ids.get(id).copied(), now, false)
    }

    fn revealed(&self) -> bool {
        matches!(self.phase, Phase::Revealed(_))
    }

    fn revealed_question(&self) -> Option<&Question> {
        self.index
            .filter(|_| self.revealed())
            .map(|i| &self.questions[i])
    }

    fn leaders(&self) -> Vec<&Player> {
        if !self.revealed() {
            return vec![];
        }
        let mut sorted: Vec<_> = self.players[..self.reviewed_players].iter().collect();
        sorted.sort_by_key(|p| std::cmp::Reverse(p.score));
        sorted
    }

    fn tally(&self) -> (Vec<usize>, Vec<String>) {
        let Some(q) = self.revealed_question() else {
            return Default::default();
        };
        let mut counts = vec![0usize; q.choices.len()];
        if !counts.is_empty() {
            let choices: HashMap<_, _> = q
                .choices
                .iter()
                .enumerate()
                .map(|(i, s)| (s.as_str(), i))
                .collect();
            for r in &q.replies {
                for v in r
                    .value
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or(std::slice::from_ref(&r.value))
                {
                    if let Some(&i) = v.as_str().and_then(|s| choices.get(s)) {
                        counts[i] += 1
                    }
                }
            }
        }
        let n = q.replies.len().max(1);
        let percentages = counts
            .iter()
            .map(|count| format!("{}%", (100 * count + n / 2) / n))
            .collect();
        (counts, percentages)
    }

    pub(super) fn moderator_view(&self, now: Instant) -> Value {
        let mut v = self.view(None, now, true);
        let q = self.revealed_question();
        let (counts, percentages) = self.tally();
        v["players"] = json!(self.players.len());
        v["responses"] = json!(self.index.map_or(0, |i| self.questions[i].replies.len()));
        v["elapsed"] = json!(self.elapsed_at(now));
        v["revealed"] = json!(self.revealed());
        v["leaderboard"] = self
            .leaders()
            .iter()
            .map(|p| json!({"name":p.name,"score":p.score}))
            .collect();
        v["answers"] = q
            .into_iter()
            .flat_map(|q| &q.replies)
            .map(|r| json!({"name":self.players[r.player].name,"value":r.value}))
            .collect();
        v["currentAnswer"] = json!(q.map_or_else(String::new, |q| display(&q.key)));
        v["answerCounts"] = json!(counts);
        v["percentages"] = json!(percentages);
        v["autoTimerText"] = json!(self.auto_time(now));
        v
    }

    pub(super) fn fields(&self, now: Instant) -> Value {
        let q = self.revealed_question();
        let players = if self.revealed() {
            self.players[..self.reviewed_players]
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            String::new()
        };
        let prompts = self
            .visible()
            .map(|(_, q)| display(&q.public["question"]))
            .collect();
        let choices = self
            .index
            .filter(|_| !self.all)
            .map_or_else(Vec::new, |i| self.questions[i].choices.clone());
        let percentages = if !self.all { self.tally().1 } else { vec![] };
        let replies = q
            .into_iter()
            .flat_map(|q| &q.replies)
            .map(|r| display(&r.value))
            .collect();
        let latest = q
            .and_then(|q| q.replies.last())
            .map_or_else(String::new, |r| {
                display(
                    r.value
                        .as_array()
                        .and_then(|a| a.last())
                        .unwrap_or(&r.value),
                )
            });
        let leaders = self
            .leaders()
            .into_iter()
            .map(|p| format!("{}: {}", p.name, p.score))
            .collect();
        json!({
            "interaction_players":players,
            "interaction_players_count":self.players.len().to_string(),
            "interaction_question":slots(prompts,"\n"),
            "interaction_input_options":slots(choices,"\n"),
            "interaction_option_percentages":slots(percentages,"\n"),
            "interaction_time":self.time(now),
            "interaction_answer":q.map_or_else(String::new,|q|display(&q.key)),
            "interaction_player_answers":slots(replies,", "),
            "interaction_player_answer_latest":latest,
            "interaction_leaderboard":slots(leaders,"\n")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiz(options: Value) -> Game {
        Game::new(&json!({
            "name":"Quiz",
            "lastConnection":{"id":"private-id","secret":"private-key"},
            "history":[{"time":100,"leaderboard":[{"name":"private-history","score":99}]}],
            "options":options,
            "inputs":[
                {"question":"Color?","type":"multi_choice","inputType":"buttons","options":[{"value":"Red","custom":"private-unknown"},{"value":"Blue","isAnswer":true}]},
                {"question":"Word?","type":"text","allowMultiple":true,"answer":"Écho"},
                {"question":"Number?","type":"number","min":-1,"max":2.5,"answer":0,"inputType":"slider"},
                {"question":"Choose two","type":"multi_choice","inputType":"checkbox","options":[{"value":"A","isAnswer":true},{"value":"B"},{"value":"C","isAnswer":true}]},
                {"question":"Survey","type":"heading"},
                {"question":"Comment","type":"text"}
            ],
        })).unwrap()
    }
    fn submit(g: &mut Game, id: &str, index: usize, v: Value, at: Instant) -> Result<()> {
        g.answer(
            id,
            &json!({"index":index,"value":v,"time":0,"score":10000,"name":"forged"}),
            at,
        )
    }
    fn after(at: Instant, s: u64) -> Instant {
        at + Duration::from_secs(s)
    }

    #[test]
    fn lobby_and_player_protocol_never_include_names_history_or_keys() {
        let now = Instant::now();
        let mut g = quiz(json!({"allAtOnce":true,"private":"private-option"}));
        assert_eq!(g.active(), None);
        let waiting = g.player_view("private-id", now);
        assert_eq!(waiting["inputIndex"], -1);
        assert_eq!(waiting["currentInputs"], json!([]));
        assert_eq!(waiting["joined"], false);
        assert!(g.start(6, now).is_err());
        g.join("private-id", "private-player").unwrap();
        assert!(submit(&mut g, "private-id", 1, json!("my-word"), now).is_err());
        g.start(0, now).unwrap();
        assert!(submit(&mut g, "unknown", 1, json!("my-word"), now).is_err());
        submit(&mut g, "private-id", 1, json!("my-word"), now).unwrap();
        for v in [
            g.moderator_view(now),
            g.fields(now),
            g.player_view("private-id", now),
        ] {
            assert!(!v.to_string().contains("private"));
            assert!(!v.to_string().contains("my-word"));
            assert!(!v.to_string().contains("Écho"));
            assert!(!v.to_string().contains("isAnswer"));
        }
        let v = g.player_view("private-id", now);
        assert_eq!(v["currentInputs"][1]["answered"], true);
        assert_eq!(v["currentInputs"][1]["canAnswer"], true);
        assert_eq!(v["currentInputs"][4]["canAnswer"], false);
        g.close(now);
        g.focus(1).unwrap();
        let closed = g.player_view("private-id", now);
        assert_eq!(closed["closed"], true);
        assert_eq!(closed["currentInputs"][1]["canAnswer"], false);
        for hidden in [
            "private",
            "my-word",
            "Écho",
            "isAnswer",
            "forged",
            "currentAnswer",
            "leaderboard",
        ] {
            assert!(!closed.to_string().contains(hidden));
        }
        assert_eq!(
            g.moderator_view(now)["answers"],
            json!([{"name":"private-player","value":"my-word"}])
        );
    }

    #[test]
    fn exact_checkbox_sets_and_projected_slots_follow_upstream_order() {
        let now = Instant::now();
        let mut g = quiz(json!({}));
        g.join("1", "First").unwrap();
        g.join("2", "Second").unwrap();
        g.start(3, now).unwrap();
        for bad in [
            json!(["A", "A"]),
            json!(["Z"]),
            json!([]),
            json!([null]),
            json!(["A", ["B"]]),
        ] {
            assert!(submit(&mut g, "1", 3, bad, now).is_err());
        }
        submit(&mut g, "1", 3, json!(["B"]), now).unwrap();
        submit(&mut g, "2", 3, json!(["C", "A"]), now).unwrap();
        assert!(submit(&mut g, "2", 3, json!(["A", "C"]), now).is_err());
        assert_eq!(g.moderator_view(now)["responses"], 2);
        assert_eq!(g.moderator_view(now)["percentages"], json!([]));
        let before = g.fields(now);
        assert_eq!(before["interaction_players_count"], "2");
        assert_eq!(before["interaction_players"], "");
        assert_eq!(
            before["interaction_question"],
            json!(["Choose two", "Choose two"])
        );
        assert_eq!(
            before["interaction_input_options"],
            json!(["A\nB\nC", "A", "B", "C"])
        );
        assert_eq!(before["interaction_leaderboard"], json!([""]));
        assert_eq!(before["interaction_option_percentages"], json!([""]));
        g.close(now);
        let fields = g.fields(now);
        assert_eq!(fields.as_object().unwrap().len(), 10);
        assert_eq!(fields["interaction_players"], "First, Second");
        assert_eq!(fields["interaction_answer"], "A, C");
        assert_eq!(
            fields["interaction_player_answers"],
            json!(["B, C, A", "B", "C, A"])
        );
        assert_eq!(
            fields["interaction_option_percentages"],
            json!(["50%\n50%\n50%", "50%", "50%", "50%"])
        );
        assert_eq!(fields["interaction_player_answer_latest"], "A");
        assert_eq!(
            fields["interaction_leaderboard"],
            json!(["Second: 1\nFirst: 0", "Second: 1", "First: 0"])
        );
        assert_eq!(g.moderator_view(now)["answerCounts"], json!([1, 1, 1]));
    }

    #[test]
    fn text_normalization_distinct_submissions_and_no_repeat_credit() {
        let now = Instant::now();
        let mut g = quiz(json!({"scorePoints":5}));
        g.join("id", "Name").unwrap();
        for round in 0..2 {
            g.start(1, now).unwrap();
            assert_eq!(g.moderator_view(now)["responses"], 0);
            for bad in [
                json!("   "),
                json!({"value":"Écho"}),
                json!("x".repeat(513)),
                json!("a\nb"),
            ] {
                assert!(submit(&mut g, "id", 1, bad, now).is_err());
            }
            submit(&mut g, "id", 1, json!("  éCHo "), now).unwrap();
            assert!(submit(&mut g, "id", 1, json!("éCHo"), now).is_err());
            submit(&mut g, "id", 1, json!("Écho"), now).unwrap();
            for i in 2..8 {
                submit(&mut g, "id", 1, json!(i.to_string()), now).unwrap();
            }
            assert!(submit(&mut g, "id", 1, json!("another"), now).is_err());
            assert_eq!(
                g.player_view("id", now)["currentInputs"][0]["canAnswer"],
                false
            );
            assert_eq!(g.player_view("id", now)["score"], round * 5);
            g.close(now);
            g.close(now);
            assert_eq!(g.player_view("id", now)["score"], 5);
        }
    }

    #[test]
    fn all_at_once_preserves_answers_while_changing_focus_and_scores_every_question() {
        let now = Instant::now();
        let mut g = quiz(json!({"allAtOnce":true,"maxTime":3,"timeUntilNext":1}));
        g.join("i", "Player").unwrap();
        g.start(0, now).unwrap();
        let late = after(now, 3600);
        g.tick(late);
        assert_eq!(g.fields(late)["interaction_time"], "");
        assert_eq!(g.fields(late)["interaction_question"][3], "Number?");
        assert_eq!(g.fields(late)["interaction_input_options"], json!([""]));
        assert_eq!(g.player_view("i", late)["options"]["maxTime"], 0);
        submit(&mut g, "i", 0, json!("Blue"), late).unwrap();
        assert!(submit(&mut g, "i", 4, json!("Heading"), late).is_err());
        assert!(submit(&mut g, "i", 6, json!("Out of range"), late).is_err());
        for v in [
            json!("NaN"),
            json!("inf"),
            json!(false),
            json!([]),
            json!(2.6),
            json!(-2),
        ] {
            assert!(submit(&mut g, "i", 2, v, late).is_err());
        }
        g.start(2, late).unwrap();
        submit(&mut g, "i", 2, json!("0.00"), late).unwrap();
        g.close(late);
        assert_eq!(g.fields(late)["interaction_answer"], "0");
        assert_eq!(g.player_view("i", late)["score"], 2);
        assert_eq!(
            g.moderator_view(late)["currentInputs"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(g.moderator_view(late)["currentInputs"][0]["index"], 2);
        assert_eq!(
            g.player_view("i", late)["currentInputs"]
                .as_array()
                .unwrap()
                .len(),
            6
        );
        g.focus(0).unwrap();
        assert_eq!(g.moderator_view(late)["percentages"], json!(["0%", "100%"]));
        assert_eq!(
            g.fields(late)["interaction_option_percentages"],
            json!([""])
        );
        assert_eq!(g.fields(late)["interaction_player_answers"][1], "Blue");
        assert!(submit(&mut g, "i", 5, json!("Too late"), late).is_err());
    }

    #[test]
    fn uses_server_time_and_stable_submission_order_for_speed_and_falloff() {
        let now = Instant::now();
        for (mode, expected) in [
            ("speed", [80, 80, 50]),
            ("falloff", [10, 9, 8]),
            ("incremental", [1, 1, 1]),
        ] {
            let mut g = quiz(json!({"scoreSystem":mode,"maxTime":10}));
            g.start(0, now).unwrap();
            for id in ["c", "b", "a"] {
                g.join(id, id).unwrap()
            }
            for (id, s) in [("a", 2), ("b", 2), ("c", 5)] {
                submit(&mut g, id, 0, json!("Blue"), after(now, s)).unwrap();
            }
            assert!(submit(&mut g, "a", 1, json!("word"), after(now, 6)).is_err());
            g.close(after(now, 7));
            for (id, score) in ["a", "b", "c"].into_iter().zip(expected) {
                assert_eq!(g.player_view(id, now)["score"], score);
            }
        }
    }

    #[test]
    fn deadlines_block_late_submissions_before_tick_and_wait_for_reveal() {
        let now = Instant::now();
        let mut g = quiz(json!({"maxTime":2}));
        g.join("k", "Kim").unwrap();
        g.start(0, now).unwrap();
        assert!(!g.tick(now));
        assert_eq!(g.fields(now)["interaction_time"], "0:02");
        assert!(g.tick(after(now, 1)));
        assert!(!g.tick(after(now, 1)));
        let end = after(now, 2);
        assert!(submit(&mut g, "k", 0, json!("Blue"), end).is_err());
        assert_eq!(g.player_view("k", end)["closed"], true);
        assert!(g.tick(end));
        assert_eq!(g.moderator_view(end)["revealed"], false);
        assert_eq!(g.fields(end)["interaction_answer"], "");
        assert!(!g.tick(after(now, 30)));
        g.close(after(now, 30));
        assert_eq!(g.fields(end)["interaction_answer"], "Blue");
        assert_eq!(g.moderator_view(end)["percentages"], json!(["0%", "0%"]));
    }

    #[test]
    fn timed_delay_reveal_and_next_remain_anchored_across_late_ticks() {
        let now = Instant::now();
        let mut g = quiz(json!({"maxTime":2,"timeUntilNext":3,"maxTimeAnswer":4}));
        g.start(0, now).unwrap();
        assert!(g.tick(after(now, 2)));
        assert_eq!(
            g.moderator_view(after(now, 2))["autoTimerText"],
            "Until answer: 03s"
        );
        assert!(g.tick(after(now, 5)));
        assert_eq!(
            g.moderator_view(after(now, 5))["autoTimerText"],
            "Until next: 04s"
        );
        assert_eq!(g.fields(after(now, 5))["interaction_answer"], "Blue");
        assert!(g.tick(after(now, 10)));
        assert_eq!(g.active(), Some(1));
        assert_eq!(g.fields(after(now, 10))["interaction_time"], "0:01");
        assert_eq!(g.fields(after(now, 10))["interaction_answer"], "");
        assert!(g.tick(after(now, 100)));
        assert_eq!(g.active(), Some(5));
        assert_eq!(g.moderator_view(after(now, 100))["revealed"], true);
        assert!(!g.tick(after(now, 101)));
    }

    #[test]
    fn anonymous_names_reconnect_safely_and_capacity_is_bounded() {
        let now = Instant::now();
        let mut g = quiz(json!({"requireName":false,"maxTime":0}));
        for i in 0..500 {
            g.join(&i.to_string(), "Should not appear").unwrap();
        }
        g.join("0", "").unwrap();
        assert!(g.join("500", "").is_err());
        g.start(5, now).unwrap();
        let late = after(now, 61);
        assert_eq!(g.fields(late)["interaction_time"], "1:01");
        g.budget = 1;
        assert!(submit(&mut g, "0", 5, json!("X"), late).is_err());
        assert_eq!(g.moderator_view(late)["responses"], 0);
        g.close(late);
        assert_eq!(g.moderator_view(late)["leaderboard"][0]["name"], "User #1");
        assert!(!g.fields(late).to_string().contains("Should not appear"));
        let mut named = quiz(json!({}));
        assert!(named.join("1", "  ").is_err());
        assert!(named.join("", "N").is_err());
        assert!(named.join("1", "a\nb").is_err());
        named.join("1", "N").unwrap();
        named.join("1", "N").unwrap();
        assert!(named.join("1", "different").is_err());
    }

    #[test]
    fn malformed_documents_and_oversized_simultaneous_packets_are_rejected() {
        for input in [
            json!({"type":"unknown","question":"X"}),
            json!({"type":"number","question":"X","min":8,"max":1}),
            json!({"type":"multi_choice","question":"X","options":[{"value":"A"},{"value":"A"}]}),
            json!({"type":"text","question":"X","answer":{}}),
        ] {
            assert!(Game::new(&json!({"inputs":[input]})).is_err());
        }
        let mut doc = json!({"options":{"allAtOnce":true},"inputs":vec![json!({"type":"text","question":"x".repeat(1450)});128]});
        let mut g = Game::new(&doc).unwrap();
        let now = Instant::now();
        g.start(0, now).unwrap();
        assert!(serde_json::to_vec(&g.player_view("", now)).unwrap().len() < 220 * 1024);
        doc["inputs"] = json!(vec![
            json!({"type":"text","question":"x".repeat(4096)});
            128
        ]);
        assert!(Game::new(&doc).is_err());
    }

    #[test]
    fn newcomers_cannot_change_reviewed_names_or_leaderboard() {
        let now = Instant::now();
        let mut g = quiz(json!({}));
        g.start(0, now).unwrap();
        g.join("a", "Original").unwrap();
        g.close(now);
        let prior = g.moderator_view(now)["leaderboard"].clone();
        g.join("b", "Newcomer").unwrap();
        assert_eq!(g.moderator_view(now)["players"], 2);
        assert_eq!(g.moderator_view(now)["leaderboard"], prior);
        assert_eq!(g.fields(now)["interaction_players"], "Original");
        g.start(1, now).unwrap();
        submit(&mut g, "b", 1, json!("Word"), now).unwrap();
        g.close(now);
        assert_eq!(g.fields(now)["interaction_players"], "Original, Newcomer");
    }

    #[test]
    fn randomized_choices_are_stable_between_polls_and_keep_the_correct_key() {
        let now = Instant::now();
        let mut g=Game::new(&json!({
            "name":"Shuffle",
            "options":{"requireName":false,"randomNames":true},
            "inputs":[{"type":"multi_choice","inputType":"radio","randomize":true,"question":"Which?","options":[{"value":"One"},{"value":"Two","isAnswer":true},{"value":"Three"}]}],
        })).unwrap();
        g.start(0, now).unwrap();
        g.join("a", "Secret A").unwrap();
        g.join("b", "Secret B").unwrap();
        let choices = g.player_view("a", now)["currentInputs"][0]["options"].clone();
        assert_eq!(
            choices,
            g.player_view("b", after(now, 1))["currentInputs"][0]["options"]
        );
        assert!(submit(&mut g, "a", 0, json!(["One", "Two"]), now).is_err());
        submit(&mut g, "a", 0, json!("Two"), now).unwrap();
        g.close(now);
        let m = g.moderator_view(now);
        assert!(!m.to_string().contains("Secret"));
        assert_ne!(m["leaderboard"][0]["name"], m["leaderboard"][1]["name"]);
        assert_eq!(m["leaderboard"][0]["score"], 1);
        let i = choices
            .as_array()
            .unwrap()
            .iter()
            .position(|row| row["value"] == "Two")
            .unwrap();
        assert_eq!(m["percentages"][i], "100%");
    }
}
