//! A sub-agent task the host starts (`SessionHost::start_agent`): no turn of the main session, but
//! a sub-agent under it, told the protocol layer, the rules and the skill, handing in by structured
//! output under the station's contract.
//!
//! A run has at most `Runner::set_agents_per_run` of them started at once (a slot each, the claim
//! renewed while one is waited for); a host that runs as many as it will just now (`Busy`) is
//! asked again a little later, which is no failed attempt. Once started, the sub-agent's own
//! session is bound to the task (the flow's tools answer it as the task's) and recorded on it, and
//! what becomes of it comes on its parent's frames, which the main session's watch hands to the
//! task by its tag (`State::agent_news`); its questions are judged there by the task's
//! permissions. When it is over, its own usage is counted on the task and its output handed in; an
//! output the station refuses or still judges unmet starts another sub-agent with what is wrong,
//! at most `CORRECTIONS` times. A claim that is lost (the task cancelled, expired, the run over)
//! stops the sub-agent. After a restart, the host is asked for the claim's sub-agent by its tag:
//! one still running is waited for, one over is taken as it ended, and none (an engine that
//! restarted too) is started again under the same claim. After frames were dropped, and while
//! nothing watches the parent, the host is asked the same.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedReceiver;

use super::dispatch::{apply, dispatcher, fail, fail_for_good_from, fail_from, renew, renew_every, settle, settle_quiet};
use super::host::{AgentError, AgentSpec, AgentStatus, AgentTask, SessionId, TurnEnd};
use super::session::{standing, standing_of, task_message_from, Standing};
use super::state::{AgentNews, Binding, TaskKey};
use super::tools::TOOL_SUBMIT;
use super::turns::{failed_checks, CORRECTIONS};
use super::Runner;
use crate::kernel::host::Placement;
use crate::kernel::protocol::{agent_tag, STRUCTURED_OUTPUT_TOOL};
use crate::kernel::run::Correlation;
use crate::kernel::FlowError;

/// How many sub-agents of one run the runner has started at once, unless told otherwise: fewer
/// than an engine runs under one session by default, so the main Agent can start its own.
pub const AGENTS_PER_RUN: usize = 4;

/// How long a start the host turned away as busy waits before it is asked again, at first and at
/// most (doubling in between).
const BUSY_FIRST: Duration = Duration::from_secs(2);
const BUSY_MOST: Duration = Duration::from_secs(30);

/// How many times a sub-agent the host no longer knows is started again under the same claim.
const RESTARTS: u32 = 1;

pub(crate) struct AgentJob {
    pub(crate) key: TaskKey,
    pub(crate) token: String,
    pub(crate) skill: Option<String>,
    pub(crate) skill_digest: Option<String>,
    pub(crate) rules: Vec<(String, Option<String>)>,
    pub(crate) permissions: Vec<crate::kernel::parts::Granted>,
    pub(crate) writes: Option<crate::kernel::parts::WriteScope>,
    pub(crate) protocol: String,
    pub(crate) output_schema: Option<Value>,
    pub(crate) placement: Placement,
    pub(crate) agent_type: Option<String>,
    pub(crate) description: String,
    pub(crate) resume: bool,
}

/// The tag a claim's sub-agent is started with and found by again: one for each claim, the same
/// for the sub-agents it starts to fix an output.
pub(crate) fn tag_of(key: &TaskKey, token: &str) -> String {
    format!("{}@{token}", agent_tag(&key.run, &key.station, &key.task))
}

pub(crate) async fn agent_task(rn: &Arc<Runner>, job: AgentJob) {
    let key = &job.key;
    let Ok(rec) = rn.engine().record(&key.run).await else {
        return;
    };
    if standing_of(&rec, key, &job.token) != Standing::Claimed {
        return;
    }
    if !rn.host().starts_agents() {
        let why = "the host starts no sub-agents, and the flow engine was built to have it start them";
        fail(rn, key, &job.token, why).await;
        return;
    }
    let parent = match super::main::ensure_main(rn, &key.run).await {
        Ok(s) => s,
        Err(why) => {
            fail(rn, key, &job.token, &why).await;
            return;
        }
    };
    let tag = tag_of(key, &job.token);
    let binding = Binding {
        run: key.run.clone(),
        station: key.station.clone(),
        round: key.round,
        task: key.task.clone(),
        token: job.token.clone(),
        permissions: job.permissions.clone(),
        writes: job.writes.clone(),
    };
    // Waited for before it is started, so nothing it reports is missed.
    let mut news = rn.state.wait_agent(&tag, &parent, binding.clone());
    let a = Agent { rn, job: &job, parent: &parent, tag: &tag, binding: &binding };
    a.carry(&rec, &mut news).await;
    if let Some(side) = rn.state.agent_of(&tag) {
        rn.state.unbind(&side, &job.token);
    }
    rn.state.end_agent_wait(&tag);
}

/// How the wait for a sub-agent ended.
enum Waited {
    Over(AgentTask),
    /// The host no longer knows it.
    Lost,
    /// The host knows a newer one under the claim's tag: that one is the claim's now.
    Instead(AgentTask),
    /// The claim is gone, or the runner stops: nothing more is done.
    Left,
}

struct Agent<'a> {
    rn: &'a Arc<Runner>,
    job: &'a AgentJob,
    parent: &'a SessionId,
    tag: &'a str,
    binding: &'a Binding,
}

impl Agent<'_> {
    fn key(&self) -> &TaskKey {
        &self.job.key
    }

    fn token(&self) -> &str {
        &self.job.token
    }

    async fn carry(&self, rec: &crate::RunRecord, news: &mut UnboundedReceiver<AgentNews>) {
        let (rn, key) = (self.rn, self.key());
        let engine = rn.engine();
        // After a restart: the sub-agent this claim started, if the host still has it.
        let mut current = None;
        if self.job.resume {
            match self.newest().await {
                Ok(t) => current = t,
                Err(e) => tracing::info!(run = key.run, tag = self.tag, error = %e, "the claim's sub-agent not looked up"),
            }
        }
        // Paused before it started: nothing was started, so it goes back to ready and is
        // dispatched again on resume.
        if current.is_none() && rec.is_paused() && !self.job.resume {
            let r = engine.requeue(&key.run, &key.station, &key.task, self.token()).await;
            settle(rn, &key.run, "requeue", r).await;
            return;
        }
        let packs = engine.packs_for(rec.project_root.as_deref());
        let skill = self.job.skill.as_ref().map(|s| (s.as_str(), self.job.skill_digest.as_deref()));
        super::project::place_templates(rec, packs.as_ref(), &key.station);
        let parent_out = crate::kernel::refs::parent_output_dir(rec);
        let message = task_message_from(
            &self.job.protocol,
            &self.job.rules,
            skill,
            packs.as_ref(),
            &super::session::SkillDirs::of(rec, parent_out.as_deref(), engine.project_dir()),
        );
        let slots = rn.state.agent_slots(&key.run, rn.agents_per_run());
        let Some(_slot) = self.slot(slots).await else {
            if let Some(t) = current.filter(|t| !t.status.is_over()) {
                self.stop(&t.task).await;
            }
            return;
        };
        let mut prompt = message.clone();
        let (mut corrections, mut restarts) = (0, 0);
        loop {
            let t = match current.take() {
                Some(t) => t,
                None => match self.start(&prompt).await {
                    Some(t) => t,
                    None => return,
                },
            };
            self.attach(&t).await;
            let from = self.from(&t);
            let over = if t.status.is_over() {
                t
            } else {
                match self.wait(&t.task, news).await {
                    Waited::Over(t) => t,
                    Waited::Left => return,
                    Waited::Instead(t) => {
                        current = Some(t);
                        continue;
                    }
                    Waited::Lost if restarts < RESTARTS => {
                        restarts += 1;
                        continue;
                    }
                    Waited::Lost => {
                        fail_from(rn, key, self.token(), "the host no longer knows the task's sub-agent", &from).await;
                        return;
                    }
                }
            };
            self.note(&over);
            let from = self.from(&over);
            // What the sub-agent's own calls spent, on the task.
            if let Some(u) = over.usage {
                let r = super::dispatch::retried(|| engine.account_from(&key.run, Some((&key.station, &key.task)), u.clone(), &from)).await;
                settle_quiet(rn, &key.run, r).await;
            }
            let output = match over.status {
                AgentStatus::Done => over.output.clone().filter(|v| !v.is_null()),
                AgentStatus::Failed => {
                    let why = over.error.as_deref().unwrap_or("no reason given");
                    // Stopped at a token budget: another sub-agent would be stopped at it too.
                    if why.starts_with(TurnEnd::BUDGET_EXCEEDED) {
                        fail_for_good_from(rn, key, self.token(), &format!("the sub-agent failed: {why}"), &from).await;
                    } else {
                        fail_from(rn, key, self.token(), &format!("the sub-agent failed: {why}"), &from).await;
                    }
                    return;
                }
                _ => {
                    if standing(rn, key, self.token()).await == Standing::Claimed {
                        fail_from(rn, key, self.token(), "the sub-agent was stopped", &from).await;
                    }
                    return;
                }
            };
            // Nothing handed in: the next sub-agent is told so, as the protocol promises, within the
            // same corrections a wrong output gets.
            let Some(output) = output else {
                if corrections < CORRECTIONS && renew(rn, key, self.token()).await {
                    corrections += 1;
                    prompt = not_handed_in(&message);
                    continue;
                }
                if standing(rn, key, self.token()).await == Standing::Claimed {
                    let why = format!("the sub-agent ended without handing its output in with `{STRUCTURED_OUTPUT_TOOL}`");
                    fail_from(rn, key, self.token(), &why, &from).await;
                }
                return;
            };
            let mut problem = None;
            match engine.submit_from(&key.run, &key.station, &key.task, self.token(), output.clone(), dispatcher(), &from).await {
                Ok(o) => apply(rn, Some(&key.run), o).await,
                Err(FlowError::Contract(m)) => problem = Some(m),
                Err(e) => {
                    tracing::debug!(run = key.run, error = %e, "a sub-agent's output not taken");
                    return;
                }
            }
            settle(rn, &key.run, "evaluate", engine.evaluate(&key.run).await).await;
            let wrong = match (standing(rn, key, self.token()).await, problem) {
                (Standing::Gone, _) => return,
                // Taken, and judged: a check the output can fix is the next sub-agent's to fix.
                (Standing::Submitted, _) => match failed_checks(rn, key).await {
                    Some(missing) => format!("the flow took it, but station `{}` is not passed: {missing}", key.station),
                    None => return,
                },
                (Standing::Claimed, Some(m)) => format!("the flow did not take it: {m}"),
                (Standing::Claimed, None) => return,
            };
            if corrections >= CORRECTIONS || !renew(rn, key, self.token()).await {
                if standing(rn, key, self.token()).await == Standing::Claimed {
                    fail_from(rn, key, self.token(), &format!("the sub-agent's output was not right: {wrong}"), &from).await;
                }
                return;
            }
            corrections += 1;
            prompt = correction(&message, &output, &wrong);
        }
    }

    /// A slot of the run's, renewing the claim while every one is taken. `None`: the claim is
    /// gone, or the runner stops.
    async fn slot(&self, slots: Arc<tokio::sync::Semaphore>) -> Option<tokio::sync::OwnedSemaphorePermit> {
        let acquire = slots.acquire_owned();
        tokio::pin!(acquire);
        let every = renew_every(self.rn);
        loop {
            tokio::select! {
                p = &mut acquire => return p.ok(),
                _ = tokio::time::sleep(every) => {
                    if !renew(self.rn, self.key(), self.token()).await {
                        return None;
                    }
                }
                _ = self.rn.cancelled().cancelled() => return None,
            }
        }
    }

    /// Start a sub-agent told `prompt`: asked again, later and later, while the host is busy.
    async fn start(&self, prompt: &str) -> Option<AgentTask> {
        let (rn, key, job) = (self.rn, self.key(), self.job);
        let mut spec = AgentSpec::new(key.run.clone(), self.parent.clone(), self.tag, prompt);
        spec.description = self.description();
        spec.agent_type = job.agent_type.clone();
        spec.model = job.placement.model.clone();
        spec.provider = job.placement.provider.clone();
        spec.output_schema = Some(job.output_schema.clone().unwrap_or_else(|| json!({"type": "object"})));
        spec.disallowed_tools = vec![TOOL_SUBMIT.to_string()];
        spec.token_budget = self.budget_left().await;
        spec.writes = job.writes.clone();
        if let Ok(rec) = rn.engine().record(&key.run).await {
            spec.deny_read = super::fork::deny_read(rn.engine(), &rec).await;
            spec.deny_write = super::project::kept_from_writes(rn.engine(), &rec).for_host();
        }
        let mut backoff = BUSY_FIRST;
        loop {
            match rn.host().start_agent(spec.clone()).await {
                Ok(s) => {
                    let mut t = AgentTask::new(s.task, AgentStatus::Running);
                    t.tag = Some(self.tag.to_string());
                    t.agent = Some(s.agent);
                    return Some(t);
                }
                Err(AgentError::Busy(why)) => {
                    tracing::debug!(run = key.run, tag = self.tag, why, "the host is busy: the sub-agent starts later");
                    if !self.sleep_renewing(backoff).await {
                        return None;
                    }
                    backoff = (backoff * 2).min(BUSY_MOST);
                }
                Err(AgentError::Host(e)) => {
                    fail(rn, key, self.token(), &format!("no sub-agent: {e}")).await;
                    return None;
                }
            }
        }
    }

    /// What is left of the station's `token_budget` for the task, when it has one: what its
    /// attempts so far did not spend.
    async fn budget_left(&self) -> Option<u64> {
        let key = self.key();
        let rec = self.rn.engine().record(&key.run).await.ok()?;
        let budget = rec.def.stations.iter().find(|s| s.id == key.station)?.token_budget?;
        let used = rec.station(&key.station)?.tasks.iter().find(|t| t.id == key.task).map_or(0, |t| t.usage.budgeted());
        Some(budget.saturating_sub(used).max(1))
    }

    /// Sleep `d`, renewing the claim as it goes; `false` when it is gone or the runner stops.
    async fn sleep_renewing(&self, d: Duration) -> bool {
        let every = renew_every(self.rn);
        let until = tokio::time::Instant::now() + d;
        loop {
            let now = tokio::time::Instant::now();
            if now >= until {
                return true;
            }
            tokio::select! {
                _ = tokio::time::sleep((until - now).min(every)) => {}
                _ = self.rn.cancelled().cancelled() => return false,
            }
            if !renew(self.rn, self.key(), self.token()).await {
                return false;
            }
        }
    }

    /// The sub-agent is the task's: its session bound to the task and recorded on it, and noted
    /// among the run's sub-agents.
    async fn attach(&self, t: &AgentTask) {
        let (rn, key) = (self.rn, self.key());
        let Some(side) = t.agent.clone().or_else(|| rn.state.agent_of(self.tag)) else {
            return;
        };
        rn.state.agent_started(self.tag, &t.task, &side);
        rn.state.bind(&side, self.binding.clone());
        let with = json!({"parent": self.parent, "agent_task": t.task});
        let from = Correlation::agent(&t.task, Some(side.to_string()));
        let r = rn
            .engine()
            .attach_session_from(&key.run, &key.station, &key.task, self.token(), &side, None, &with, dispatcher(), &from)
            .await;
        settle_quiet(rn, &key.run, r).await;
        rn.state.note_agent(
            &key.run,
            json!({
                "agent": side, "agent_type": self.job.agent_type, "call": Value::Null, "task": t.task,
                "description": self.description(), "flow": {"station": key.station, "task": key.task},
                "status": Value::Null,
            }),
        );
    }

    /// What a step of the task's came from: the host's task of the sub-agent, and its session.
    fn from(&self, t: &AgentTask) -> Correlation {
        let side = t.agent.clone().or_else(|| self.rn.state.agent_of(self.tag));
        Correlation::agent(&t.task, side.map(|s| s.to_string()))
    }

    /// What became of it, among the run's sub-agents.
    fn note(&self, t: &AgentTask) {
        let Some(side) = t.agent.clone().or_else(|| self.rn.state.agent_of(self.tag)) else {
            return;
        };
        self.rn.state.note_agent(&self.key().run, json!({"agent": side, "status": status_word(t.status)}));
    }

    fn description(&self) -> String {
        if !self.job.description.is_empty() {
            return self.job.description.clone();
        }
        let key = self.key();
        format!("{}/{} of flow run {}", key.station, key.task, key.run)
    }

    /// Wait for sub-agent `task` to be over, renewing the claim; a claim that is lost stops it.
    async fn wait(&self, task: &str, news: &mut UnboundedReceiver<AgentNews>) -> Waited {
        let every = renew_every(self.rn);
        loop {
            let heard = tokio::select! {
                n = news.recv() => n,
                _ = tokio::time::sleep(every) => {
                    if !renew(self.rn, self.key(), self.token()).await {
                        self.stop(task).await;
                        return Waited::Left;
                    }
                    // Nothing watches the parent (its watch ended): watched again, and the host
                    // asked meanwhile.
                    if self.rn.state.watched_run(self.parent).is_some() {
                        continue;
                    }
                    super::main::watch(self.rn, &self.key().run, self.parent, true).await;
                    Some(AgentNews::Lagged)
                }
                _ = self.rn.cancelled().cancelled() => return Waited::Left,
            };
            match heard {
                // The run is forgotten (deleted): nothing more to wait for.
                None => return Waited::Left,
                Some(AgentNews::Task(t)) if t.task == task && t.status.is_over() => return Waited::Over(*t),
                Some(AgentNews::Task(_)) => {}
                Some(AgentNews::Lagged) => match self.newest().await {
                    Ok(Some(t)) if t.task == task && t.status.is_over() => return Waited::Over(t),
                    Ok(Some(t)) if t.task == task => {}
                    Ok(Some(t)) => return Waited::Instead(t),
                    Ok(None) => return Waited::Lost,
                    Err(e) => tracing::debug!(tag = self.tag, error = %e, "the sub-agent not looked up"),
                },
            }
        }
    }

    /// The newest sub-agent under the claim's tag, as the host has it now; none when it has none,
    /// or cannot tell (a host that starts sub-agents tells).
    async fn newest(&self) -> Result<Option<AgentTask>, super::host::HostError> {
        Ok(self.rn.host().agent_tasks(self.parent, self.tag).await?.and_then(|ts| ts.into_iter().last()))
    }

    /// Stop sub-agent `task`, its claim lost: what it spent until then is counted on the task
    /// (nothing else will count it), as the host has it once stopped.
    async fn stop(&self, task: &str) {
        if let Err(e) = self.rn.host().stop_agent(self.parent, task).await {
            tracing::debug!(tag = self.tag, error = %e, "the sub-agent not stopped");
        }
        let Ok(Some(t)) = self.newest().await else { return };
        if let (true, Some(u)) = (t.task == task, t.usage.clone()) {
            let key = self.key();
            let r = self.rn.engine().account_from(&key.run, Some((&key.station, &key.task)), u, &self.from(&t)).await;
            settle_quiet(self.rn, &key.run, r).await;
        }
    }
}

/// How a sub-agent's end is noted among the run's sub-agents.
fn status_word(s: AgentStatus) -> Value {
    match s {
        AgentStatus::Running | AgentStatus::Waiting => Value::Null,
        AgentStatus::Done => "done".into(),
        AgentStatus::Failed => "failed".into(),
        AgentStatus::Stopped => "stopped".into(),
    }
}

/// What the sub-agent that fixes an output is told: the task as before, what the last one handed
/// in, and what is wrong with it.
pub(crate) fn correction(message: &str, output: &Value, wrong: &str) -> String {
    let pretty = serde_json::to_string_pretty(output).unwrap_or_else(|_| output.to_string());
    format!(
        "{message}\n\n## An earlier output\n\nA sub-agent before you handed this in for the task:\n\n```json\n{pretty}\n```\n\n\
         {}. Do what is missing, then hand the whole output in again with `{STRUCTURED_OUTPUT_TOOL}`.\n",
        capitalized(wrong)
    )
}

/// The task told again to a sub-agent after one that ended without handing anything in.
pub(crate) fn not_handed_in(message: &str) -> String {
    format!(
        "{message}\n\n## An earlier attempt\n\nA sub-agent before you ended without handing anything in for the task. \
         Do the task, then hand the output in with `{STRUCTURED_OUTPUT_TOOL}`: that call is how the task is done.\n"
    )
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claims_sub_agent_is_tagged_by_its_task_and_claim() {
        let key = TaskKey { run: "r-1".into(), station: "check".into(), round: 2, task: "a".into() };
        assert_eq!(tag_of(&key, "tok"), "flow:r-1/check/a@tok");
        assert_ne!(tag_of(&key, "tok"), tag_of(&key, "other"), "each claim its own");
    }

    #[test]
    fn a_correction_says_what_was_handed_in_and_what_is_wrong() {
        let text = correction("## Flow protocol\n\nDo it.", &json!({"n": 1}), "the flow did not take it: n must be 2");
        assert!(text.starts_with("## Flow protocol\n\nDo it."), "{text}");
        assert!(text.contains("\"n\": 1"), "{text}");
        assert!(text.contains("The flow did not take it: n must be 2. Do what is missing"), "{text}");
        assert!(text.contains("`StructuredOutput`"), "{text}");
        assert_eq!(status_word(AgentStatus::Waiting), Value::Null);
        assert_eq!(status_word(AgentStatus::Stopped), json!("stopped"));
    }
}
