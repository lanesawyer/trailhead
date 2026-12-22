//! Claude Code's `stream-json` output, read a line at a time into the run's events: steps, tool calls, usage and
//! the subscription's usage windows.

use std::collections::{BTreeMap, HashSet};

use serde_json::Value;
use trailhead_factory::{ModelId, RunEvent, Usage};

/// Turns the `stream-json` messages into run events and keeps the final result.
pub(crate) struct Stream {
    pub(crate) model: ModelId,
    pub(crate) max_steps: u32,
    pub(crate) steps: u32,
    pub(crate) seen: HashSet<String>,
    pub(crate) result: Option<Value>,
    pub(crate) session_id: Option<String>,
    /// The session's usage counted so far, by model. `None` for a session begun by an earlier run that didn't keep its
    /// count: how much of the session's total is this run's can't be told then.
    pub(crate) counted: Option<Counted>,
    /// The main conversation's response in progress: its model, and the output tokens counted for it so far.
    pub(crate) responding: Option<(ModelId, u64)>,
}

/// Usage by model, as [`model_name`] writes it.
pub(crate) type Counted = BTreeMap<String, Usage>;

impl Stream {
    pub(crate) fn new(model: ModelId, max_steps: u32) -> Stream {
        Stream {
            model,
            max_steps,
            steps: 0,
            seen: HashSet::new(),
            result: None,
            session_id: None,
            counted: Some(Counted::new()),
            responding: None,
        }
    }

    pub(crate) fn over_limit(&self) -> bool {
        self.max_steps > 0 && self.steps > self.max_steps
    }

    pub(crate) fn read(&mut self, msg: &Value) -> Vec<RunEvent> {
        let mut out = Vec::new();
        if let Some(id) = msg["session_id"].as_str() {
            self.session_id = Some(id.to_string());
        }
        match msg["type"].as_str() {
            // Claude Code's own messages (errors, notices) are labelled `<synthetic>` and cost nothing.
            Some("assistant") if msg["message"]["model"] == "<synthetic>" => {}
            Some("assistant") => {
                let m = &msg["message"];
                // One model response can arrive as several messages, one per content block, each with its usage.
                let id = m["id"].as_str().unwrap_or_default().to_string();
                if self.seen.insert(id) {
                    self.steps += 1;
                    out.push(RunEvent::StepStarted { step: self.steps });
                    let model = m["model"].as_str().map(|s| ModelId(s.into())).unwrap_or_else(|| self.model.clone());
                    let usage = usage(&m["usage"]);
                    if msg["parent_tool_use_id"].is_null() {
                        self.responding = Some((model.clone(), usage.output_tokens));
                    }
                    out.push(self.count(model, usage));
                }
                for block in m["content"].as_array().into_iter().flatten() {
                    if block["type"] == "tool_use" {
                        let name = block["name"].as_str().unwrap_or("unknown").to_string();
                        out.push(RunEvent::ToolCall { name, detail: detail(&block["input"]) });
                    }
                }
            }
            // The end of a response, with all its output. Only the main conversation's are streamed, not sub-agents'.
            Some("stream_event") if msg["event"]["type"] == "message_delta" && msg["parent_tool_use_id"].is_null() => {
                if let Some((model, counted)) = self.responding.take() {
                    let output = usage(&msg["event"]["usage"]).output_tokens.saturating_sub(counted);
                    if output > 0 {
                        out.push(self.count(model, Usage { output_tokens: output, ..Usage::default() }));
                    }
                }
            }
            // A tool's result going back to the model: the call is over.
            Some("user") => {
                for block in msg["message"]["content"].as_array().into_iter().flatten() {
                    if block["type"] == "tool_result" {
                        out.push(RunEvent::ToolResult);
                    }
                }
            }
            Some("result") => {
                out.extend(self.uncounted(&msg["modelUsage"]));
                self.result = Some(msg.clone());
            }
            Some("rate_limit_event") => out.extend(quota(&msg["rate_limit_info"])),
            _ => {}
        }
        out
    }

    fn count(&mut self, model: ModelId, usage: Usage) -> RunEvent {
        if let Some(counted) = &mut self.counted {
            *counted.entry(model_name(&model.0).into()).or_default() += usage;
        }
        RunEvent::Usage { model, usage }
    }

    /// What the session used beyond what its messages said. A message is written out before its response is over, so
    /// the output tokens a sub-agent's report are only the first few; the result has the session's true totals,
    /// counted from the session's start even when it was resumed.
    fn uncounted(&mut self, totals: &Value) -> Vec<RunEvent> {
        let Some(totals) = totals.as_object() else { return Vec::new() };
        let mut total = Counted::new();
        for (model, u) in totals {
            let n = |k: &str| u[k].as_u64().unwrap_or(0);
            let an_hour = n("cacheCreationEphemeral1hInputTokens");
            *total.entry(model_name(model).into()).or_default() += Usage {
                input_tokens: n("inputTokens"),
                output_tokens: n("outputTokens"),
                cache_read_tokens: n("cacheReadInputTokens"),
                cache_write_tokens: n("cacheCreationInputTokens").saturating_sub(an_hour),
                cache_write_1h_tokens: an_hour,
            };
        }
        let Some(counted) = &mut self.counted else {
            self.counted = Some(total);
            return Vec::new();
        };
        let mut out = Vec::new();
        for (model, total) in total {
            let counted = counted.entry(model.clone()).or_default();
            let more = Usage {
                input_tokens: total.input_tokens.saturating_sub(counted.input_tokens),
                output_tokens: total.output_tokens.saturating_sub(counted.output_tokens),
                cache_read_tokens: total.cache_read_tokens.saturating_sub(counted.cache_read_tokens),
                cache_write_tokens: total.cache_write_tokens.saturating_sub(counted.cache_write_tokens),
                cache_write_1h_tokens: total.cache_write_1h_tokens.saturating_sub(counted.cache_write_1h_tokens),
            };
            if more != Usage::default() {
                *counted += more;
                out.push(RunEvent::Usage { model: ModelId(model), usage: more });
            }
        }
        out
    }
}

/// A model's id without its context window (`[1m]`) or date, which the result's totals and the messages don't always
/// agree on.
fn model_name(id: &str) -> &str {
    let id = id.split('[').next().unwrap_or(id);
    match id.rsplit_once('-') {
        Some((name, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => id,
    }
}

/// A subscription's usage windows from Claude Code's `rate_limit_event`. Observed, not documented: anything
/// missing or renamed yields no reading, and the factory carries on as if it had none.
pub(crate) fn quota(info: &Value) -> Vec<RunEvent> {
    let Some(windows) = info["unifiedWindows"].as_object() else { return Vec::new() };
    windows
        .iter()
        .filter_map(|(window, w)| {
            let used = w["utilization"].as_f64()?;
            warn_unknown_window(window);
            Some(RunEvent::Quota {
                window: window.clone(),
                used_percent: (used * 100.0).round().clamp(0.0, 1000.0) as u32,
                resets_at: w["resetsAt"].as_i64()?,
            })
        })
        .collect()
}

/// Warns, once per window name per process, that Claude Code reported a usage window `pause_at` can't name: a limit
/// on it would silently never match.
pub(crate) fn warn_unknown_window(window: &str) {
    if first_unknown_window(window) {
        tracing::warn!(
            window,
            known = %trailhead_factory::host::USAGE_WINDOWS.join(", "),
            "claude reported a usage window pause_at can't name; a limit on it would never match"
        );
    }
}

/// True the first time an unrecognized window name is seen.
pub(crate) fn first_unknown_window(window: &str) -> bool {
    static WARNED: std::sync::Mutex<Option<HashSet<String>>> = std::sync::Mutex::new(None);
    if trailhead_factory::host::USAGE_WINDOWS.contains(&window) {
        return false;
    }
    let mut warned = WARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    warned.get_or_insert_with(HashSet::new).insert(window.to_string())
}

/// What a tool call is about, in one short line: a Bash command, a file path or a search pattern.
pub(crate) fn detail(input: &Value) -> Option<String> {
    let raw =
        ["command", "file_path", "path", "pattern", "url", "description"].iter().find_map(|k| input[*k].as_str())?;
    let line: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(if line.chars().count() > 120 { format!("{}…", line.chars().take(120).collect::<String>()) } else { line })
}

pub(crate) fn usage(u: &Value) -> Usage {
    let n = |k: &str| u[k].as_u64().unwrap_or(0);
    let an_hour = u["cache_creation"]["ephemeral_1h_input_tokens"].as_u64().unwrap_or(0);
    Usage {
        input_tokens: n("input_tokens"),
        output_tokens: n("output_tokens"),
        cache_read_tokens: n("cache_read_input_tokens"),
        cache_write_tokens: n("cache_creation_input_tokens").saturating_sub(an_hour),
        cache_write_1h_tokens: an_hour,
    }
}
