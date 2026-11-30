//! `schedule.own.*`: what a package may do with schedules — make them, and manage the ones it
//! made, and nothing else. The rows are open to extensions and carry no capability: a package asks
//! for them by listing them in its manifest's `calls` (the installer shows each), as it asks for
//! `harnix.session.create`.
//!
//! Held to what a package is: its own schedules are the ones whose `created_by` is `ext:<its id>`
//! (another's, and a person's, are not found, so their existence is not told either); each is in
//! one of its own spaces (the router narrows the space a call claims, and a call that names none
//! is refused); a target is a turn in a session of that space or a new session in it, never a task
//! (a flow run in a project is not what a package's space is for); an `origin` is not taken, since
//! a proposal of one that exists is answered with that schedule; and it has at most
//! [`MAX_PER_PACKAGE`] at once.

use std::sync::Arc;

use harnix_ext::{codes, RpcError};

use crate::core::Scheduler;
use crate::wire::{
    CreateParams, Deleted, History, HistoryParams, IdParams, ListParams, Receipt, Schedule, ScheduleList, Target, UpdateParams,
};

/// The most schedules one package keeps at once.
pub const MAX_PER_PACKAGE: usize = 20;

/// The scheduler, as one package may use it: `by` is its subject's label (`ext:<id>`).
pub struct Own {
    scheduler: Arc<Scheduler>,
    by: String,
}

fn missing(id: &str) -> RpcError {
    RpcError::missing(format!("there is no schedule `{id}`"))
}

fn no_tasks() -> RpcError {
    RpcError::refused("a package's schedule delivers a turn to a session of its own space; a task is not one")
}

impl Own {
    pub fn new(scheduler: Arc<Scheduler>, by: &str) -> Self {
        Self { scheduler, by: by.to_string() }
    }

    /// The schedule `id`, when this package made it.
    fn mine(&self, id: &str) -> Result<Schedule, RpcError> {
        let schedule = self.scheduler.get(&IdParams { id: id.to_string(), space: None })?;
        if schedule.created_by == self.by { Ok(schedule) } else { Err(missing(id)) }
    }

    fn all(&self, space: Option<&str>, project: Option<&str>) -> Vec<Schedule> {
        self.scheduler.schedules(space, project).into_iter().filter(|s| s.created_by == self.by).collect()
    }

    /// Its schedules, soonest first; never the engines' jobs.
    pub async fn list(&self, p: ListParams) -> ScheduleList {
        ScheduleList {
            schedules: self.all(p.space.as_deref(), p.project.as_deref()),
            model: Vec::new(),
            unreachable: Vec::new(),
            set_aside: None,
        }
    }

    pub fn get(&self, p: &IdParams) -> Result<Schedule, RpcError> {
        self.mine(&p.id)?;
        self.scheduler.get(p)
    }

    pub async fn create(&self, mut p: CreateParams) -> Result<Schedule, RpcError> {
        if p.space.as_deref().is_none_or(str::is_empty) {
            return Err(RpcError::invalid_params("a package's schedule names its space"));
        }
        if matches!(p.target, Target::Task(_)) {
            return Err(no_tasks());
        }
        p.origin = None;
        if self.all(None, None).len() >= MAX_PER_PACKAGE {
            return Err(RpcError::refused(format!("a package keeps at most {MAX_PER_PACKAGE} schedules")));
        }
        self.scheduler.create(&self.by, p).await
    }

    pub async fn update(&self, p: UpdateParams) -> Result<Schedule, RpcError> {
        self.mine(&p.id)?;
        if matches!(p.target, Some(Target::Task(_))) {
            return Err(no_tasks());
        }
        self.scheduler.update(p).await
    }

    pub async fn delete(&self, p: &IdParams) -> Result<Deleted, RpcError> {
        self.mine(&p.id)?;
        self.scheduler.delete(p).await
    }

    pub async fn set_enabled(&self, p: &IdParams, enabled: bool) -> Result<Schedule, RpcError> {
        self.mine(&p.id)?;
        self.scheduler.set_enabled(p, enabled).await
    }

    pub async fn run_now(&self, p: &IdParams) -> Result<Receipt, RpcError> {
        self.mine(&p.id)?;
        self.scheduler.run_now(p).await
    }

    pub fn history(&self, p: &HistoryParams) -> Result<History, RpcError> {
        self.mine(&p.id)?;
        self.scheduler.history(p)
    }
}

/// The calling subject's label, when it is an extension: the only subject these rows are for.
pub fn subject_of(subject: &harnix_ext::Subject) -> Result<String, RpcError> {
    match subject {
        harnix_ext::Subject::Extension { .. } => Ok(subject.label()),
        _ => Err(RpcError::new(codes::REFUSED, "schedule.own is an extension's: a person manages every schedule through schedule.*")),
    }
}
