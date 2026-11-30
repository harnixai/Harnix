//! A turn's record, as a package's `turn.settled` is told it: how it ended, and nothing else.

use harnix_ext::{ExtId, TurnRecord};
use harnix_pkg_port::SettledTurn;
use serde_json::{json, Value};

/// What the host is told of a turn of `id`'s space that settled: the record's outcome —
/// `stop_reason`, `usage`, `usage_breakdown`, `api_calls`, `tool_calls` (a count), each `null`
/// when the hub did not hear it. The record's steps, tools, project and the rest stay here.
pub fn settled_turn(id: &ExtId, turn: &TurnRecord) -> SettledTurn {
    SettledTurn {
        package: id.to_string(),
        instance: turn.instance.clone(),
        session_id: turn.session_id.clone(),
        turn_id: turn.turn_id.clone(),
        outcome: json!({
            "stop_reason": turn.stop_reason,
            "usage": turn.usage_raw.clone().unwrap_or_else(|| json!(turn.usage)),
            "usage_breakdown": turn.usage_breakdown.clone().unwrap_or(Value::Null),
            "api_calls": turn.api_calls,
            "tool_calls": turn.tool_calls,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_how_it_ended_is_told() {
        let mut record = TurnRecord::new("main", "s1", "t1");
        record.space = "acme.notes".into();
        record.project_root = Some("/home/me/repo".into());
        record.stop_reason = Some("end_turn".into());
        record.usage_raw = Some(json!({"input_tokens": 5, "output_tokens": 2}));
        record.api_calls = Some(2);
        let told = settled_turn(&ExtId::package("acme.notes").unwrap(), &record);
        assert_eq!((told.package.as_str(), told.turn_id.as_str()), ("acme.notes", "t1"));
        assert_eq!(
            told.outcome,
            json!({"stop_reason": "end_turn", "usage": {"input_tokens": 5, "output_tokens": 2}, "usage_breakdown": null, "api_calls": 2, "tool_calls": null})
        );
    }
}
