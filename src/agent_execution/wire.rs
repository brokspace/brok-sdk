//! The `brok-agent-events` JSON lines: what a declared program (or a shard
//! that runs one) prints, one object per line, and what brok-agent reads.
//!
//! ```text
//! {"type":"started","session":"s-1"}
//! {"type":"step","text":"Reading the retry policy"}
//! {"type":"tool_call","class":"read","tool":"read_file","target":"src/retry.rs","outcome":"done"}
//! {"type":"approval_needed","gate":"write","detail":"edit src/retry.rs"}
//! {"type":"usage","input_tokens":1200,"output_tokens":300,"cached_input_tokens":0,"cost_usd":0.01}
//! {"type":"completed","summary":"The retry policy backs off exponentially."}
//! {"type":"failed","reason":"no such file"}
//! ```
//!
//! Unknown types and lines that are not JSON are skipped. A missing `outcome`
//! is `done`, an unknown `gate` is `command` and an unknown `class` is `other`
//! (which no policy allows), so an odd line never widens what a run may do.

use serde_json::{Map, Value, json};

use super::ToolClass;
use super::event::{Event, Outcome, Usage};
use super::policy::Gate;

fn outcome_name(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Started => "started",
        Outcome::Done => "done",
        Outcome::Failed => "failed",
        Outcome::Denied => "denied",
    }
}

/// Reads one line. `None` for a line that is not an event.
pub fn parse_line(line: &str) -> Option<Event> {
    let value: Value = serde_json::from_str(line).ok()?;
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let number = |key: &str| value.get(key).and_then(Value::as_u64);
    let event = match value.get("type")?.as_str()? {
        "started" => Event::Started { session: text("session") },
        "step" => Event::Step { text: text("text").unwrap_or_default() },
        "tool_call" => Event::ToolCall {
            class: text("class").and_then(|c| ToolClass::parse(&c)).unwrap_or(ToolClass::Other),
            tool: text("tool").unwrap_or_else(|| "unknown".into()),
            target: text("target"),
            outcome: match text("outcome").as_deref() {
                Some("started") => Outcome::Started,
                Some("failed") => Outcome::Failed,
                Some("denied") => Outcome::Denied,
                _ => Outcome::Done,
            },
        },
        "approval_needed" => Event::ApprovalNeeded {
            gate: match text("gate").as_deref() {
                Some("write") => Gate::Write,
                Some("network") => Gate::Network,
                Some("connector") => Gate::Connector,
                Some("destructive") => Gate::Destructive,
                _ => Gate::Command,
            },
            detail: text("detail").unwrap_or_default(),
        },
        "usage" => Event::Usage(Usage {
            input_tokens: number("input_tokens"),
            output_tokens: number("output_tokens"),
            cached_input_tokens: number("cached_input_tokens"),
            cost_usd: value.get("cost_usd").and_then(Value::as_f64),
        }),
        "completed" => Event::Completed { summary: text("summary").unwrap_or_default() },
        "failed" => Event::Failed { reason: text("reason").unwrap_or_else(|| "failed".into()) },
        _ => return None,
    };
    Some(event)
}

/// Writes one event as a line (no newline at the end).
pub fn to_line(event: &Event) -> String {
    let value = match event {
        Event::Started { session } => json!({ "type": "started", "session": session }),
        Event::Step { text } => json!({ "type": "step", "text": text }),
        Event::ToolCall { class, tool, target, outcome } => json!({
            "type": "tool_call", "class": class.name(), "tool": tool, "target": target,
            "outcome": outcome_name(*outcome),
        }),
        Event::ApprovalNeeded { gate, detail } => {
            json!({ "type": "approval_needed", "gate": gate.name(), "detail": detail })
        }
        Event::Usage(usage) => {
            let mut map = Map::new();
            map.insert("type".into(), "usage".into());
            for (key, number) in [
                ("input_tokens", usage.input_tokens),
                ("output_tokens", usage.output_tokens),
                ("cached_input_tokens", usage.cached_input_tokens),
            ] {
                if let Some(number) = number {
                    map.insert(key.into(), number.into());
                }
            }
            if let Some(cost) = usage.cost_usd {
                map.insert("cost_usd".into(), cost.into());
            }
            Value::Object(map)
        }
        Event::Completed { summary } => json!({ "type": "completed", "summary": summary }),
        Event::Failed { reason } => json!({ "type": "failed", "reason": reason }),
    };
    value.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_round_trips() {
        let events = [
            Event::Started { session: Some("s-1".into()) },
            Event::Step { text: "reading".into() },
            Event::ToolCall {
                class: ToolClass::Read,
                tool: "read_file".into(),
                target: Some("a.rs".into()),
                outcome: Outcome::Denied,
            },
            Event::ApprovalNeeded { gate: Gate::Write, detail: "edit a.rs".into() },
            Event::Usage(Usage {
                input_tokens: Some(3),
                output_tokens: None,
                cached_input_tokens: Some(1),
                cost_usd: Some(0.5),
            }),
            Event::Completed { summary: "done".into() },
            Event::Failed { reason: "no".into() },
        ];
        for event in events {
            assert_eq!(parse_line(&to_line(&event)), Some(event));
        }
    }

    #[test]
    fn odd_lines_never_widen_a_run() {
        assert_eq!(parse_line("not json"), None);
        assert_eq!(parse_line(r#"{"type":"mystery"}"#), None);
        let call = parse_line(r#"{"type":"tool_call","class":"everything","tool":"x"}"#).unwrap();
        assert!(matches!(call, Event::ToolCall { class: ToolClass::Other, outcome: Outcome::Done, .. }));
        let ask = parse_line(r#"{"type":"approval_needed","gate":"anything"}"#).unwrap();
        assert!(matches!(ask, Event::ApprovalNeeded { gate: Gate::Command, .. }));
    }
}
