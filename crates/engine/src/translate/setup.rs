use super::*;

/// A session's creation, with what the hub set it up with in its options: the scene layer's base
/// as its scene, and what the layer adds — whether someone answers (yes, unless the layer says
/// no), its naming, its prompt, its own tools, allowed outright in a session nobody answers —
/// and the skill directories it sees.
pub(super) fn set_up(mut params: Value, setup: &SessionSetup) -> Value {
    if !params.is_object() {
        params = json!({});
    }
    let scene = setup.scene.as_ref();
    if let Some(scene) = scene {
        params["scene"] = json!(scene.base);
    }
    let obj = params.as_object_mut().expect("an object just now");
    let options = obj.entry("options").or_insert_with(|| json!({}));
    if !options.is_object() {
        *options = json!({});
    }
    let options = options.as_object_mut().expect("an object just now");
    let attended = scene.and_then(|s| s.attended).unwrap_or(true);
    options.insert("attended".into(), json!(attended));
    // A person answers the model's questions and an MCP server's forms too; without them the
    // session has no `AskUserQuestion` and the server is told no.
    if attended && setup.person {
        options.insert(PROMPT_TYPES.into(), json!([PERMISSION, QUESTION, MCP_ELICITATION]));
    }
    if let Some(scene) = scene {
        if let Some(on) = scene.auto_name {
            options.insert("auto_name".into(), json!(on));
        }
        let blocks = harnix_engine_link::append_blocks(Some(scene), None);
        if !blocks.is_empty() {
            let settings = options.entry("settings").or_insert_with(|| json!({}));
            if !settings.is_object() {
                *settings = json!({});
            }
            settings["prompt"] = json!({"append": blocks});
        }
        // Nobody answers a session that is unattended: its own tools run without an ask, each
        // entry allowing that tool alone (`permit`); a deny or an ask in any settings layer still
        // wins over it.
        if !scene.tools.is_empty() {
            let decls: Vec<Value> = scene
                .tools
                .iter()
                .map(|t| {
                    let mut decl = host_tool_decl(t.spec());
                    if !attended {
                        decl["permit"] = json!("allow");
                    }
                    decl
                })
                .collect();
            options.insert("host_tools".into(), json!(decls));
        }
    }
    if !setup.skill_dirs.is_empty() {
        let dirs: Vec<Value> = setup.skill_dirs.iter().map(|d| json!({"path": d.display().to_string()})).collect();
        options.insert("skill_dirs".into(), json!(dirs));
    }
    params
}

/// `harnix.session.respond`'s answer as the engine takes it: a question's `decline` gives a
/// reason (the model reads "has not answered: <reason>"), an MCP server's gives none.
/// `session.resume`'s params for a session as `from` describes it.
pub(super) fn resume_params(session: &str, from: &SessionInfo) -> Value {
    let mut params = json!({"session_id": session, "options": {"attended": true}});
    if let Some(scene) = from.scene() {
        params["scene"] = json!(scene);
    }
    if let Some(root) = from.project_root() {
        params["project_root"] = root.clone();
    }
    params
}

/// `session.setPermissionMode`'s answer: the mode the session is in now, the one asked for (`asked`
/// when the answer does not say), and whether the settings held it to a narrower one.
pub(super) fn permission_mode_choice(answer: &Value, asked: &str) -> Answer<PermissionModeChoice> {
    let text = |k: &str| answer.get(k).and_then(Value::as_str);
    let mode = text("mode").ok_or_else(|| RpcError::new(harnix_contract::codes::INTERNAL_ERROR, "the engine did not say which permission mode the session is in"))?;
    let clamped = answer.get("clamped").and_then(Value::as_bool).unwrap_or(false);
    Ok(PermissionModeChoice::new(mode, text("requested").unwrap_or(asked), clamped))
}

/// `config.getProvider`'s answer, cut to what a client offers to switch a session to: each
/// provider's models — its strongest tier first, the one a session gets — whether the engine has a
/// key for it, and the provider the route starts at. No key, no address.
pub(super) fn model_choices(answer: &Value) -> harnix_contract::wire::EngineProviders {
    use harnix_contract::wire::{EngineProviders, ProviderModels};
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_string);
    let providers = answer["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let id = text(p.get("id"))?;
            let tiers = p.get("tiers");
            let default_model = text(tiers.and_then(|t| t.get("strong")));
            // An entry is a model's id, or an object with its id and what the engine knows of it;
            // the tiers' models are offered too, the engine accepting any of them.
            let mut models: Vec<String> = p["models"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| e.as_str().or_else(|| e.get("id")?.as_str()).map(str::to_string))
                .collect();
            for tier in ["strong", "balanced", "fast"] {
                if let Some(m) = text(tiers.and_then(|t| t.get(tier))) {
                    if !models.contains(&m) {
                        models.push(m);
                    }
                }
            }
            let credential_present = p.get("credential_present").and_then(Value::as_bool).unwrap_or(false);
            Some((id, ProviderModels { default_model, models, credential_present }))
        })
        .collect();
    let default_provider = text(answer["order"].as_array().and_then(|o| o.first()));
    EngineProviders { providers, default_provider }
}

/// `session.setModel`'s params: the session, and each key the choice says — `null` for effort or
/// thinking gives the session's own back to the settings'.
pub(super) fn set_model_params(session: &str, choice: &ModelChoice) -> Value {
    let mut params = json!({"session_id": session});
    if let Some(model) = &choice.model {
        params["model"] = json!(model);
    }
    if let Some(provider) = &choice.provider {
        params["provider"] = json!(provider);
    }
    if let Some(effort) = &choice.effort {
        params["effort"] = json!(effort);
    }
    if let Some(thinking) = &choice.thinking {
        params["thinking"] = json!(thinking);
    }
    params
}

pub(super) fn respond_params(mut params: Value) -> Value {
    let kind = params.get("prompt_type").and_then(Value::as_str).map(str::to_string);
    if let Some(Value::Object(answer)) = params.get_mut("answer") {
        if answer.get("type").and_then(Value::as_str) == Some("decline") {
            match kind.as_deref() {
                Some(QUESTION) => {
                    answer.entry("reason").or_insert_with(|| json!(DECLINED));
                }
                Some(MCP_ELICITATION) => {
                    answer.remove("reason");
                }
                _ => {}
            }
        }
    }
    params
}
