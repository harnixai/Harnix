//! Workspaces, archived sessions, view preferences, and search.

use std::collections::HashMap;

use harnix_ext::engine::readers::{ReadError, SearchLimits};
use harnix_ext::{codes, Call, RpcError, MAIN_INSTANCE};
use serde_json::{json, Value};

use crate::store::{new_workspace_id, session_key, split_key, SessionMeta, Workspace};
use crate::{default_title, require_session_id, require_str, App};

impl App {
    /// The groups, the view preferences and the per-session overlay. Which workspace a session
    /// belongs to is the client's join (a session's project root against a workspace's path): the
    /// store knows the paths, the hub the roots. The overlay is a note this product keeps about a
    /// session, not a property the hub holds.
    pub(crate) async fn workspaces_list(&self, call: &Call) -> Result<Value, RpcError> {
        self.sweep_notes(call).await;
        let store = self.store.lock().await;
        let state = store.state();
        let sessions: serde_json::Map<String, Value> = state
            .sessions
            .iter()
            .map(|(id, meta)| {
                (
                    id.clone(),
                    json!({"archived": meta.archived}),
                )
            })
            .collect();
        Ok(json!({
            "workspaces": state.workspaces,
            "prefs": state.prefs,
            "sessions": sessions,
        }))
    }

    pub(crate) async fn workspaces_create(&self, params: Value) -> Result<Value, RpcError> {
        let path = params
            .get("path")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(path) = &path {
            if !std::path::Path::new(path).is_dir() {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("not a directory: {path}"),
                ));
            }
        }
        let title = params
            .get("title")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| default_title(path.as_deref()));

        let mut store = self.store.lock().await;
        if let Some(existing) = store.workspace_for(path.as_deref()) {
            return Ok(json!({"workspace": existing, "existed": true}));
        }
        let workspace = Workspace {
            id: new_workspace_id(),
            path,
            title,
            collapsed: false,
            session_order: Vec::new(),
        };
        let created = store.update(|state| {
            state.workspaces.push(workspace);
            state.workspaces.last().cloned()
        });
        Ok(json!({"workspace": created, "existed": false}))
    }

    pub(crate) async fn workspaces_update(&self, params: Value) -> Result<Value, RpcError> {
        let id = require_str(&params, "id")?;
        let mut store = self.store.lock().await;
        let updated = store.update(|state| {
            let workspace = state.workspaces.iter_mut().find(|w| w.id == id)?;
            if let Some(title) = params.get("title").and_then(Value::as_str) {
                let trimmed = title.trim();
                if !trimmed.is_empty() {
                    workspace.title = trimmed.to_string();
                }
            }
            if let Some(collapsed) = params.get("collapsed").and_then(Value::as_bool) {
                workspace.collapsed = collapsed;
            }
            if let Some(order) = params.get("session_order").and_then(Value::as_array) {
                workspace.session_order = order
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect();
            }
            Some(workspace.clone())
        });
        match updated {
            Some(workspace) => Ok(json!({"workspace": workspace})),
            None => Err(RpcError::missing("unknown workspace")),
        }
    }

    /// Move a workspace before another (or to the end). The whole order comes
    /// back, so a client never has to reconstruct it from a delta.
    pub(crate) async fn workspaces_reorder(&self, params: Value) -> Result<Value, RpcError> {
        let id = require_str(&params, "id")?;
        let before = params
            .get("before_id")
            .and_then(Value::as_str)
            .map(str::to_string);
        let mut store = self.store.lock().await;
        let workspaces = store.update(|state| {
            let from = state.workspaces.iter().position(|w| w.id == id)?;
            let moved = state.workspaces.remove(from);
            let at = before
                .as_deref()
                .and_then(|anchor| state.workspaces.iter().position(|w| w.id == anchor))
                .unwrap_or(state.workspaces.len());
            state.workspaces.insert(at, moved);
            Some(state.workspaces.clone())
        });
        match workspaces {
            Some(workspaces) => Ok(json!({"workspaces": workspaces})),
            None => Err(RpcError::missing("unknown workspace")),
        }
    }

    /// Forget the grouping only. Sessions and transcripts are untouched — a
    /// removed workspace's sessions reappear ungrouped.
    pub(crate) async fn workspaces_remove(&self, params: Value) -> Result<Value, RpcError> {
        let id = require_str(&params, "id")?;
        let mut store = self.store.lock().await;
        let workspaces = store.update(|state| {
            state.workspaces.retain(|w| w.id != id);
            state.workspaces.clone()
        });
        Ok(json!({"workspaces": workspaces}))
    }

    pub(crate) async fn session_archive(&self, call: &Call, params: Value) -> Result<Value, RpcError> {
        let session_id = require_session_id(&params)?;
        let instance = claimed_instance(&params);
        let space = claimed_space(&params);
        session_must_exist(call, &instance, space.as_deref(), &session_id).await?;
        let archived = params
            .get("archived")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let key = session_key(&instance, &session_id);
        let mut store = self.store.lock().await;
        store.update(|state| {
            // A session that is not archived needs no note: the table only holds what is set.
            if archived {
                state.sessions.insert(key, SessionMeta { archived, space });
            } else {
                state.sessions.remove(&key);
            }
        });
        Ok(json!({"session_id": session_id, "archived": archived}))
    }

    /// Once per start, forget the notes of sessions the engine no longer has: a note is never
    /// cleaned otherwise, and joins to nothing. Only a plain "no such session" removes one.
    async fn sweep_notes(&self, call: &Call) {
        if self.swept.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let keys: Vec<(String, Option<String>)> = {
            let store = self.store.lock().await;
            store.state().sessions.iter().map(|(k, m)| (k.clone(), m.space.clone())).collect()
        };
        let mut gone = Vec::new();
        for (key, space) in keys {
            let (instance, id) = split_key(&key);
            if let Err(e) = session_must_exist(call, instance, space.as_deref(), id).await {
                if e.code == SESSION_NOT_FOUND {
                    gone.push(key);
                }
            }
        }
        if !gone.is_empty() {
            let mut store = self.store.lock().await;
            store.update(|state| state.sessions.retain(|k, _| !gone.contains(k)));
        }
    }

    pub(crate) async fn prefs_set(&self, params: Value) -> Result<Value, RpcError> {
        let key = require_str(&params, "key")?;
        let value = params.get("value").cloned().unwrap_or(Value::Null);
        let mut store = self.store.lock().await;
        let prefs = store.update(|state| {
            if value.is_null() {
                state.prefs.remove(&key);
            } else {
                state.prefs.insert(key.clone(), value.clone());
            }
            state.prefs.clone()
        });
        Ok(json!({"prefs": prefs}))
    }

    /// Content search across the sessions of the claimed instance (the main one when none is
    /// named) and space (the default one when none is): the ones `engine.session.list` shows
    /// for that claim, most recent first; the scan itself is the engine's `session.search`.
    pub(crate) async fn search(&self, call: &Call, params: Value) -> Result<Value, RpcError> {
        let query = require_str(&params, "query")?;
        let instance = claimed_instance(&params);
        let transcripts = call
            .ext()
            .engine(&instance)
            .ok_or_else(|| RpcError::new(codes::INSTANCE_NOT_FOUND, format!("there is no instance `{instance}` to search")))?
            .transcripts()?;

        let listed = call.call("engine.session.list", list_params(&params)).await?;
        let sessions: Vec<String> = listed
            .get("sessions")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| row.get("session_id").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let mut limits = SearchLimits::default();
        if let Some(limit) = params.get("limit").and_then(Value::as_u64) {
            limits = limits.hits(limit as usize);
        }
        let outcome = transcripts.search(&sessions, &query, &limits).await.map_err(|e| match e {
            ReadError::Unavailable(m) => RpcError::new(codes::INSTANCE_UNAVAILABLE, m),
            other => RpcError::new(codes::INTERNAL_ERROR, other.to_string()),
        })?;

        // The session's title is the engine's name for it, in the list read above.
        let titles: HashMap<String, Value> = listed
            .get("sessions")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| Some((row.get("session_id")?.as_str()?.to_string(), row.get("name")?.clone())))
                    .collect()
            })
            .unwrap_or_default();
        let hits: Vec<Value> = outcome
            .hits
            .iter()
            .map(|hit| {
                json!({
                    "session_id": hit.session_id,
                    "name": titles.get(&hit.session_id).cloned().unwrap_or(Value::Null),
                    "role": hit.role,
                    "snippet": hit.snippet,
                    "ts": hit.ts,
                    "seq": hit.seq,
                })
            })
            .collect();

        Ok(json!({
            "hits": hits,
            "scanned": outcome.scanned,
            "truncated": outcome.truncated,
        }))
    }
}

/// Agix's code for a session that does not exist.
const SESSION_NOT_FOUND: i32 = -32000;

/// The instance a call claims: the main one when it names none.
fn claimed_instance(params: &Value) -> String {
    params.get("instance").and_then(Value::as_str).unwrap_or(MAIN_INSTANCE).to_string()
}

fn claimed_space(params: &Value) -> Option<String> {
    params.get("space").and_then(Value::as_str).map(str::to_string)
}

/// What `engine.session.list` is asked for a search: the claimed instance and space.
fn list_params(params: &Value) -> Value {
    let mut ask = json!({"instance": claimed_instance(params)});
    if let Some(space) = claimed_space(params) {
        ask["space"] = json!(space);
    }
    ask
}

/// Refuse to write a note for a session the engine does not have, as claimed: a mistyped id
/// would leave a note that joins to nothing.
async fn session_must_exist(call: &Call, instance: &str, space: Option<&str>, session_id: &str) -> Result<(), RpcError> {
    let mut ask = json!({"instance": instance, "session_id": session_id});
    if let Some(space) = space {
        ask["space"] = json!(space);
    }
    call.call("engine.session.get", ask).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claim_names_the_instance_and_space_a_session_is_looked_up_in() {
        assert_eq!(claimed_instance(&json!({})), "main");
        assert_eq!(claimed_instance(&json!({"instance": "lab"})), "lab");
        assert_eq!(list_params(&json!({"query": "x"})), json!({"instance": "main"}));
        assert_eq!(
            list_params(&json!({"instance": "lab", "space": "flow"})),
            json!({"instance": "lab", "space": "flow"})
        );
    }
}
