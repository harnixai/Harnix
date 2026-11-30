use super::*;

/// One of Agix's calls, as a link makes it over its stream.
#[async_trait::async_trait]
pub(crate) trait Rpc: Send + Sync + 'static {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError>;
}

/// [`EngineOps`] over Agix's calls.
pub(crate) struct AgixOps(pub(crate) Arc<dyn Rpc>);

impl AgixOps {
    async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.0.call(method, params).await
    }
}

#[async_trait::async_trait]
impl EngineOps for AgixOps {
    async fn create(&self, params: Value, setup: SessionSetup) -> Answer<SessionCreated> {
        self.call(SESSION_CREATE, set_up(params, &setup)).await.map(SessionCreated::new)
    }

    async fn get(&self, session: &str) -> Answer<SessionInfo> {
        self.call(SESSION_GET, json!({"session_id": session})).await.map(SessionInfo::new)
    }

    async fn list(&self) -> Answer<Vec<SessionInfo>> {
        let listed = self.call(SESSION_LIST, json!({})).await?;
        let rows = match listed.get("sessions") {
            Some(Value::Array(rows)) => rows.iter().cloned().map(SessionInfo::new).collect(),
            _ => Vec::new(),
        };
        Ok(rows)
    }

    async fn subscribe(&self, session: &str) -> Answer<Option<Subscribed>> {
        match self.call(SESSION_SUBSCRIBE, json!({"session_id": session})).await {
            Ok(answer) => {
                let pending = match answer.get("pending_prompts") {
                    Some(Value::Array(asks)) => asks.iter().cloned().map(prompt).collect(),
                    _ => Vec::new(),
                };
                Ok(Some(Subscribed::new(answer.get("last_seq").and_then(Value::as_u64), pending)))
            }
            // Only live sessions have subscribers.
            Err(e) if e.code == codes::SESSION_NOT_FOUND => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// A session that recorded options of its own keeps them (its scene layer's tools, prompt and
    /// naming among them); one created before sessions had any is attended, as every session is.
    async fn resume(&self, session: &str, from: &SessionInfo) -> Answer<()> {
        self.call(SESSION_RESUME, resume_params(session, from)).await.map(|_| ())
    }

    async fn history_len(&self, session: &str) -> Answer<u64> {
        let page = self.call(SESSION_HISTORY, json!({"session_id": session, "limit": 0})).await?;
        Ok(page.get("total").and_then(Value::as_u64).unwrap_or(0))
    }

    async fn transcript(&self, session: &str, limit: usize) -> Answer<Vec<Said>> {
        let page = self
            .call(SESSION_HISTORY, json!({"session_id": session, "offset": 0, "limit": limit}))
            .await?;
        let said = page
            .get("messages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|m| Said::new(m.get("role").and_then(Value::as_str).unwrap_or("?"), message_text(m)))
            .collect();
        Ok(said)
    }

    async fn history(&self, session: &str, offset: u64, limit: usize) -> Answer<HistoryPage> {
        let page = self
            .call(SESSION_HISTORY, json!({"session_id": session, "offset": offset, "limit": limit}))
            .await?;
        let text = |m: &Value, k: &str| m.get(k).and_then(Value::as_str).map(str::to_string);
        let messages = page
            .get("messages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(i, m)| {
                let seq = m.get("seq").and_then(Value::as_u64).unwrap_or(offset + i as u64);
                let mut message = Message::new(seq, text(m, "role").unwrap_or_default(), message_text(m));
                message.origin = text(m, "origin");
                message.turn_id = text(m, "turn_id");
                message.id = text(m, "id");
                message.ts = text(m, "ts");
                message
            })
            .collect();
        Ok(HistoryPage::new(page.get("total").and_then(Value::as_u64).unwrap_or(0), messages))
    }

    async fn tasks(&self, session: &str) -> Answer<Tasks> {
        let value = match self.call(SESSION_TASKS, json!({"session_id": session})).await {
            Ok(value) => value,
            // Not in memory: nothing of it is running.
            Err(e) if e.code == codes::SESSION_NOT_FOUND => json!({"active": false, "tasks": []}),
            Err(e) => return Err(e),
        };
        let live: BTreeSet<String> = value
            .get("tasks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|t| task_is_live(t))
            .filter_map(|t| t.get("task_id").and_then(Value::as_str).map(str::to_string))
            .collect();
        Ok(Tasks::new(value, live))
    }

    async fn run_turn(&self, session: &str, input: TurnInput) -> Answer<Value> {
        let params = if input.steer {
            json!({"session_id": session, "turn_id": input.turn_id, "message": input.message, "on_busy": "steer"})
        } else {
            json!({"session_id": session, "turn_id": input.turn_id, "message": input.message, "attachments": input.attachments})
        };
        self.call(SESSION_RUN_TURN, params).await
    }

    async fn interrupt(&self, session: &str) -> Answer<Value> {
        self.call(SESSION_INTERRUPT, json!({"session_id": session})).await
    }

    async fn rename(&self, session: &str, title: &str) -> Answer<Value> {
        self.call(SESSION_RENAME, json!({"session_id": session, "name": title})).await
    }

    async fn set_model(&self, session: &str, choice: &ModelChoice) -> Answer<Value> {
        self.call(SESSION_SET_MODEL, set_model_params(session, choice)).await
    }

    async fn set_prompt(&self, session: &str, append: Option<Option<Vec<harnix_engine_link::AppendBlock>>>, override_text: Option<Option<String>>) -> Answer<Value> {
        let mut params = json!({"session_id": session});
        if let Some(append) = append {
            params["append"] = json!(append);
        }
        if let Some(override_text) = override_text {
            params["override"] = json!(override_text);
        }
        self.call(SESSION_SET_PROMPT, params).await
    }

    async fn set_skill_dirs(&self, session: &str, dirs: &[std::path::PathBuf]) -> Answer<Value> {
        let listed: Vec<Value> = dirs.iter().map(|d| json!({"path": d})).collect();
        self.call(SESSION_SET_SKILL_DIRS, json!({"session_id": session, "skill_dirs": listed})).await
    }

    async fn close(&self, params: Value, delete: bool) -> Answer<Value> {
        self.call(if delete { SESSION_DELETE } else { SESSION_CLOSE }, params).await
    }

    async fn fork(&self, params: Value) -> Answer<SessionCreated> {
        self.call(SESSION_FORK, params).await.map(SessionCreated::new)
    }

    async fn append_entry(&self, session: &str, entry: Entry) -> Answer<Value> {
        let params = json!({"session_id": session, "ns": entry.ns, "event": entry.event, "payload": entry.payload});
        self.call(SESSION_APPEND_ENTRY, params).await
    }

    async fn respond(&self, params: Value) -> Answer<Value> {
        self.call(SESSION_RESPOND, respond_params(params)).await
    }

    async fn passthrough(&self, method: &str, params: Value) -> Answer<Value> {
        self.call(agix_method(method), params).await
    }

    async fn rewind(&self, session: &str, ask: &RewindParams) -> Answer<RewindResult> {
        let params = rewind_params(session, ask)?;
        let answer = self.call(SESSION_REWIND, params).await?;
        Ok(rewound(session, ask, &answer))
    }

    async fn set_permission_mode(&self, session: &str, mode: &str) -> Answer<PermissionModeChoice> {
        let answer = self.call(SESSION_SET_PERMISSION_MODE, json!({"session_id": session, "mode": mode})).await?;
        permission_mode_choice(&answer, mode)
    }

    /// Only `session.resume` says which mode a session is in; for a session in memory it changes
    /// nothing, and the hub asks only of one it has just subscribed to.
    async fn permission_mode(&self, session: &str, from: &SessionInfo) -> Answer<Option<String>> {
        let answer = self.call(SESSION_RESUME, resume_params(session, from)).await?;
        Ok(answer.pointer("/permission/mode").and_then(Value::as_str).map(str::to_string))
    }

    async fn live_turns(&self, session: &str) -> Answer<Vec<String>> {
        let listed = self.call(SESSION_CHECKPOINTS, json!({"session_id": session})).await?;
        let turns = listed.get("turns").and_then(Value::as_array).into_iter().flatten();
        Ok(turns.filter_map(|t| t.get("turn_id").and_then(Value::as_str).map(str::to_string)).collect())
    }

    async fn models(&self) -> Answer<harnix_contract::wire::EngineProviders> {
        Ok(model_choices(&self.call(CONFIG_GET_PROVIDER, json!({})).await?))
    }

    async fn session_skills(&self, session: &str) -> Answer<SessionSkills> {
        let info = self.get(session).await?;
        let status = self.project_status(&info).await;
        // The engine lists a session's own commands only while it is in memory.
        let commands = match info.loaded() {
            true => self.call(COMMANDS_LIST, json!({"session_id": session})).await.ok(),
            false => None,
        };
        let plugins = self.call(PLUGIN_LIST, json!({})).await.ok();
        Ok(skills_of(info.value(), commands.as_ref(), status.as_ref(), plugins.as_ref()))
    }

    async fn settings_hooks(&self, session: &str) -> Answer<SessionHooks> {
        let info = self.get(session).await?;
        let trust = self.project_status(&info).await.and_then(|s| s.get("trust").and_then(Value::as_str).map(str::to_string));
        let project = info.value().get("project_root").and_then(Value::as_str);
        let scene = info.value().get("scene").and_then(Value::as_str);
        let mut tiers = Vec::new();
        for (source, tier) in [(HookSource::Global, "global"), (HookSource::Scene, "scene"), (HookSource::Project, "project")] {
            if (source == HookSource::Scene && scene.is_none()) || (source == HookSource::Project && project.is_none()) {
                continue;
            }
            let ask = json!({"scene": scene, "project_root": project, "tier": tier});
            let settings = self.call(CONFIG_GET, ask).await.ok().map(|a| a.get("settings").cloned().unwrap_or(Value::Null));
            tiers.push((source, settings));
        }
        let (hooks, unread) = hooks_of(&tiers, trust.as_deref());
        Ok(SessionHooks { instance: String::new(), session_id: String::new(), trust, hooks, unread })
    }
}

impl AgixOps {
    /// The status of the session's project, when it has one and the engine says it.
    async fn project_status(&self, info: &SessionInfo) -> Option<Value> {
        let root = info.value().get("project_root").and_then(Value::as_str)?;
        let scene = info.value().get("scene").and_then(Value::as_str);
        self.call(PROJECT_STATUS, json!({"project_root": root, "scene": scene})).await.ok()
    }
}


/// The skills a session sees, from what the engine said of it: `session` (`session.get`), its
/// commands (`commands.list`, absent when it is not in memory), its project's status and the
/// plugin packages. Skills are the commands that expand into a prompt; an MCP server's prompts and
/// the engine's local commands are not.
pub(super) fn skills_of(session: &Value, commands: Option<&Value>, status: Option<&Value>, plugins: Option<&Value>) -> SessionSkills {
    let dirs: Vec<SkillDirRow> = session
        .get("skill_dirs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| {
            Some(SkillDirRow {
                path: d.get("path")?.as_str()?.to_string(),
                package: None,
                state: d.get("state").and_then(Value::as_str).map(str::to_string),
                skills: strings(d.get("skills")),
                shadowed: d
                    .get("shadowed")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|s| Some(ShadowedSkill { skill: s.get("skill")?.as_str()?.to_string(), by: s.get("by")?.as_str()?.to_string() }))
                    .collect(),
            })
        })
        .collect();
    let trust = status.and_then(|s| s.get("trust")).and_then(Value::as_str).map(str::to_string);
    let held: BTreeSet<String> = match trust.as_deref() {
        Some("trusted") => BTreeSet::new(),
        _ => strings(status.and_then(|s| s.get("requires_trust")))
            .into_iter()
            .filter_map(|item| item.strip_prefix("skills/").map(str::to_string))
            .collect(),
    };
    let project = session.get("project_root").and_then(Value::as_str);
    let plugins: Vec<&Value> = plugins
        .and_then(|p| p.get("plugins"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| p.get("enabled").and_then(Value::as_bool).unwrap_or(false))
        .collect();
    let mut skills = Vec::new();
    for command in commands.and_then(|c| c.get("commands")).and_then(Value::as_array).into_iter().flatten() {
        if command.get("kind").and_then(Value::as_str) != Some(PROMPT) {
            continue;
        }
        let Some(name) = command.get("name").and_then(Value::as_str) else { continue };
        let tier = match command.get("source").and_then(Value::as_str) {
            Some("host") => SkillTier::Space,
            Some("project") => SkillTier::Project,
            Some("plugin") => SkillTier::Plugin,
            Some("user") => SkillTier::User,
            Some("builtin") => SkillTier::Builtin,
            _ => continue,
        };
        let mut row = SkillRow {
            name: name.to_string(),
            description: command.get("description").and_then(Value::as_str).unwrap_or_default().to_string(),
            descriptions: command.get("descriptions").and_then(|d| serde_json::from_value(d.clone()).ok()),
            tier,
            dir: None,
            user_tier: None,
            package: None,
            plugin: None,
            withheld: false,
        };
        match tier {
            SkillTier::Space => row.dir = dirs.iter().find(|d| d.skills.iter().any(|s| s == name)).map(|d| d.path.clone()),
            SkillTier::Project => {
                row.dir = project.map(|root| std::path::Path::new(root).join(PROJECT_SKILLS).display().to_string());
                row.withheld = held.contains(name);
            }
            SkillTier::Plugin => {
                if let Some(plugin) = plugins.iter().find(|p| strings(p.get("skills")).iter().any(|s| s == name)) {
                    row.plugin = plugin.get("name").and_then(Value::as_str).map(str::to_string);
                    row.dir = plugin.get("root").and_then(Value::as_str).map(str::to_string);
                }
            }
            SkillTier::User => {
                row.user_tier = match command.get("tier").and_then(Value::as_str) {
                    Some("global") => Some(SkillUserTier::Global),
                    Some("scene") => Some(SkillUserTier::Scene),
                    _ => None,
                };
                // The engine names the skill's own folder; the row names the tier's directory.
                let own = command.get("dir").and_then(Value::as_str).map(std::path::Path::new);
                row.dir = own.and_then(std::path::Path::parent).map(|d| d.display().to_string());
            }
            SkillTier::Builtin => {}
        }
        skills.push(row);
    }
    SessionSkills { instance: String::new(), session_id: String::new(), listed: commands.is_some(), trust, skills, dirs }
}

/// The hooks each settings tier configures (`tiers`, lowest first; `None` for one that could not
/// be read), and the tiers not read. The highest tier that configures an event replaces the lower
/// ones' list for it; a project's counts only when the engine says the project is trusted. A hook
/// is said by its type, its `if` and its `on_error`, never by what it runs.
pub(super) fn hooks_of(tiers: &[(HookSource, Option<Value>)], trust: Option<&str>) -> (Vec<HookRow>, Vec<HookSource>) {
    let project_held = trust != Some("trusted");
    let mut rows = Vec::new();
    let mut unread = Vec::new();
    // The tier whose list each event takes.
    let mut winner: std::collections::BTreeMap<String, HookSource> = std::collections::BTreeMap::new();
    for (source, settings) in tiers {
        let Some(settings) = settings else {
            unread.push(*source);
            continue;
        };
        let withheld = *source == HookSource::Project && project_held;
        let Some(config) = settings.get("hooks").and_then(Value::as_object) else { continue };
        for (event, entries) in config {
            if !withheld {
                winner.insert(event.clone(), *source);
            }
            let entries: Vec<&Value> = match entries {
                Value::Array(list) => list.iter().collect(),
                one @ Value::Object(_) => vec![one],
                _ => Vec::new(),
            };
            for entry in entries {
                // The types the engine runs; any other is `other`.
                let kind = entry
                    .get("type")
                    .and_then(Value::as_str)
                    .filter(|t| matches!(*t, "command" | "prompt" | "http" | "agent"))
                    .unwrap_or("other");
                let on_error = entry.get("on_error").and_then(Value::as_str).filter(|e| matches!(*e, "allow" | "block")).map(str::to_string);
                let mut row = HookRow::new(event.as_str(), *source, kind, entry.get("if").and_then(Value::as_str), on_error);
                row.withheld = withheld;
                row.in_force = !withheld;
                rows.push(row);
            }
        }
    }
    for row in &mut rows {
        if let Some(&by) = winner.get(&row.event).filter(|&&by| by != row.source && !row.withheld) {
            row.replaced_by = Some(by);
            row.in_force = false;
        }
    }
    (rows, unread)
}

pub(super) fn strings(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

/// What a rewind puts back when the ask does not say: the files alone for a tool use (the only
/// scope it takes), both otherwise.
pub(super) fn rewind_scope(ask: &RewindParams) -> RewindScope {
    match (ask.scope, &ask.to) {
        (Some(scope), _) => scope,
        (None, RewindTo::ToolUse(_)) => RewindScope::Files,
        (None, _) => RewindScope::Both,
    }
}

/// A rewind as the engine takes it: exactly one target, the scope always said.
pub(super) fn rewind_params(session: &str, ask: &RewindParams) -> Answer<Value> {
    let mut params = json!({
        "session_id": session,
        "scope": rewind_scope(ask),
        "dry_run": ask.dry_run,
        "fork_first": ask.fork_first,
        "force": ask.force,
        "allow_partial": ask.allow_partial,
    });
    match &ask.to {
        RewindTo::Start => params["to_start"] = json!(true),
        RewindTo::Turn(turn) => params["to_turn"] = json!(turn),
        RewindTo::ToolUse(call) => params["to_tool_use"] = json!(call),
        RewindTo::BeforeTurn(_) => return Err(RpcError::invalid_params("a rewind goes to a turn, a tool use or the start")),
    }
    Ok(params)
}

/// The engine's rewind answer in the hub's terms: a removed turn's prompt as the text it was
/// started with (the composer takes text), the rest as the engine said it.
pub(super) fn rewound(session: &str, ask: &RewindParams, answer: &Value) -> RewindResult {
    let conversation = answer.get("conversation").filter(|c| c.is_object()).map(|c| {
        let count = |k: &str| c.get(k).and_then(Value::as_u64).unwrap_or(0);
        let removed = c.get("removed_turns").and_then(Value::as_array).into_iter().flatten();
        RewoundConversation {
            messages_before: count("messages_before"),
            messages_after: count("messages_after"),
            removed_turns: removed
                .filter_map(|t| {
                    let turn_id = t.get("turn_id").and_then(Value::as_str)?.to_string();
                    let prompt = message_text(&json!({"content": t.get("prompt").cloned().unwrap_or(Value::Null)}));
                    Some(RemovedTurn { turn_id, prompt })
                })
                .collect(),
        }
    });
    let files = answer
        .get("files")
        .filter(|f| f.is_object())
        .map(|f| serde_json::from_value::<RewoundFiles>(f.clone()).unwrap_or_default());
    RewindResult {
        instance: String::new(),
        session_id: session.to_string(),
        rewind_id: answer.get("rewind_id").and_then(Value::as_str).unwrap_or_default().to_string(),
        dry_run: answer.get("dry_run").and_then(Value::as_bool).unwrap_or(ask.dry_run),
        scope: rewind_scope(ask),
        to: ask.to.clone(),
        conversation,
        files,
        fork_session_id: answer.get("fork_session_id").and_then(Value::as_str).map(str::to_string),
    }
}
