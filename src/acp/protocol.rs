use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// Read a list, skipping entries of a shape this version does not know. A newer agy can then add
/// things without breaking the rest of the message.
fn lenient_vec<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let items = Option::<Vec<Value>>::deserialize(d)?.unwrap_or_default();
    Ok(items
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

/// agy answers with this error until the user signs in.
pub fn is_sign_in_error(message: &str) -> bool {
    message
        .to_ascii_lowercase()
        .contains("authentication required")
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub name: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    pub protocol_version: u32,
    #[serde(default)]
    pub agent_info: Option<AgentInfo>,
    #[serde(default)]
    pub agent_capabilities: Value,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub auth_methods: Vec<AuthMethod>,
}

impl InitializeResult {
    pub fn supports_audio_prompt(&self) -> bool {
        self.agent_capabilities
            .pointer("/promptCapabilities/audio")
            .and_then(Value::as_bool)
            == Some(true)
    }

    pub fn supports_embedded_context(&self) -> bool {
        self.agent_capabilities
            .pointer("/promptCapabilities/embeddedContext")
            .and_then(Value::as_bool)
            == Some(true)
    }

    pub fn supports_auto_review(&self) -> bool {
        self.agent_capabilities
            .pointer("/_meta/antigravity/autoReview")
            .and_then(Value::as_bool)
            == Some(true)
    }

    pub fn supports_turn_usage(&self) -> bool {
        self.agent_capabilities
            .pointer("/_meta/antigravity/turnUsage")
            .and_then(Value::as_bool)
            == Some(true)
    }
}

/// A way to sign in, as offered by the agent.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AuthMethod {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// `terminal`: run the agent with `args` in a terminal. Otherwise send `authenticate`.
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub session_id: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default, rename = "_meta")]
    pub meta: Option<Value>,
}

impl SessionSummary {
    pub fn display_title(&self) -> &str {
        self.title
            .as_deref()
            .filter(|t| !t.is_empty())
            .unwrap_or(&self.session_id)
    }

    /// True if agy marked this session as an unresumed headless (`-p` / `stream-json`) run.
    pub fn is_headless(&self) -> bool {
        let Some(meta) = self.meta.as_ref() else {
            return false;
        };
        let check = |obj: &Value| {
            obj.get("headless").and_then(Value::as_bool) == Some(true)
                || obj.get("isHeadless").and_then(Value::as_bool) == Some(true)
                || obj
                    .get("source")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.eq_ignore_ascii_case("headless"))
        };
        check(meta) || meta.get("antigravity").is_some_and(check)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListResult {
    #[serde(default, deserialize_with = "lenient_vec")]
    pub sessions: Vec<SessionSummary>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub model_id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsState {
    #[serde(default, deserialize_with = "lenient_vec")]
    pub available_models: Vec<ModelInfo>,
    #[serde(default)]
    pub current_model_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModesState {
    #[serde(default)]
    pub current_mode_id: Option<String>,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub available_modes: Vec<ModeInfo>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigOptionChoice {
    pub value: String,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigOption {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub current_value: Option<String>,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub options: Vec<ConfigOptionChoice>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStateInit {
    pub session_id: String,
    #[serde(default)]
    pub models: Option<ModelsState>,
    #[serde(default)]
    pub modes: Option<ModesState>,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub config_options: Vec<ConfigOption>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cached_read_tokens: u64,
    #[serde(default)]
    pub cached_write_tokens: u64,
    #[serde(default)]
    pub thought_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptResult {
    #[serde(default)]
    pub stop_reason: Option<String>,
    #[serde(default)]
    pub usage: Option<TokenUsage>,
    #[serde(default, rename = "_meta")]
    pub meta: Option<Value>,
}

impl PromptResult {
    /// Returns `usage` directly, or falls back to `_meta.antigravity.turnUsage` when present.
    pub fn effective_usage(&self) -> Option<TokenUsage> {
        if let Some(u) = &self.usage {
            return Some(u.clone());
        }
        let raw = self.meta.as_ref()?.pointer("/antigravity/turnUsage")?;
        serde_json::from_value(raw.clone()).ok()
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextChunk {
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolLocation {
    pub path: String,
    #[serde(default)]
    pub line: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolContentBlock {
    #[serde(rename_all = "camelCase")]
    Diff {
        path: String,
        #[serde(default)]
        old_text: Option<String>,
        #[serde(default)]
        new_text: String,
    },
    Text {
        #[serde(default)]
        text: String,
    },
    Content {
        #[serde(default)]
        content: Value,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoReviewInfo {
    pub decision: String,
    pub reason: Option<String>,
    pub escalated: bool,
}

/// Extract auto-review metadata from `_meta.antigravity.autoReview` (or `_meta.autoReview`).
pub fn extract_auto_review(meta: Option<&Value>) -> Option<AutoReviewInfo> {
    let raw = meta.and_then(|m| {
        m.pointer("/antigravity/autoReview")
            .or_else(|| m.pointer("/autoReview"))
    })?;
    if let Some(s) = raw.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return None;
        }
        let lower = trimmed.to_ascii_lowercase();
        let escalated = lower.contains("escalat")
            || lower.contains("ask")
            || lower.contains("review")
            || lower.contains("prompt");
        return Some(AutoReviewInfo {
            decision: trimmed.to_string(),
            reason: None,
            escalated,
        });
    }
    let obj = raw.as_object()?;
    let str_key = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| obj.get(*k).and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let bool_key = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| obj.get(*k).and_then(Value::as_bool))
    };
    let reason = str_key(&[
        "reason",
        "trigger",
        "escalationTrigger",
        "escalationReason",
        "explanation",
        "message",
    ]);
    let raw_decision = str_key(&["decision", "status", "outcome", "verdict", "action"]);
    let escalated_flag = bool_key(&["escalated"]);
    let approved_flag = bool_key(&["autoApproved", "approved"]);
    let escalated = escalated_flag == Some(true)
        || approved_flag == Some(false)
        || raw_decision.as_deref().is_some_and(|d| {
            let l = d.to_ascii_lowercase();
            l.contains("escalat")
                || l.contains("ask")
                || l.contains("review")
                || l.contains("prompt")
        });
    let decision = raw_decision.unwrap_or_else(|| {
        if escalated {
            "escalated".to_string()
        } else {
            "auto-approved".to_string()
        }
    });
    Some(AutoReviewInfo {
        decision,
        reason,
        escalated,
    })
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallData {
    pub tool_call_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub args: Option<Value>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub locations: Vec<ToolLocation>,
    #[serde(default)]
    pub raw_input: Option<Value>,
    #[serde(default)]
    pub raw_output: Option<Value>,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub content: Vec<ToolContentBlock>,
    #[serde(default, rename = "_meta")]
    pub meta: Option<Value>,
}

impl ToolCallData {
    pub fn auto_review(&self) -> Option<AutoReviewInfo> {
        extract_auto_review(self.meta.as_ref())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableCommand {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "sessionUpdate", rename_all = "snake_case")]
pub enum SessionUpdate {
    UserMessageChunk {
        content: TextChunk,
    },
    #[serde(rename_all = "camelCase")]
    AgentThoughtChunk {
        content: TextChunk,
        #[serde(default)]
        message_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    AgentMessageChunk {
        content: TextChunk,
        #[serde(default)]
        message_id: Option<String>,
    },
    ToolCall(ToolCallData),
    ToolCallUpdate(ToolCallData),
    #[serde(rename_all = "camelCase")]
    AvailableCommandsUpdate {
        #[serde(default, deserialize_with = "lenient_vec")]
        available_commands: Vec<AvailableCommand>,
    },
    #[serde(rename_all = "camelCase")]
    ConfigOptionUpdate {
        #[serde(default, deserialize_with = "lenient_vec")]
        config_options: Vec<ConfigOption>,
    },
    SessionInfoUpdate {
        #[serde(default)]
        title: Option<String>,
    },
    UsageUpdate {
        #[serde(default)]
        used: u64,
        #[serde(default)]
        size: u64,
    },
    #[serde(rename_all = "camelCase")]
    CurrentModeUpdate {
        #[serde(default)]
        current_mode_id: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUpdateNotification {
    pub session_id: String,
    pub update: SessionUpdate,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionOption {
    pub option_id: String,
    pub name: String,
    #[serde(default)]
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRequestParams {
    pub session_id: String,
    #[serde(default)]
    pub tool_call: Option<ToolCallData>,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub options: Vec<PermissionOption>,
    #[serde(default, rename = "_meta")]
    pub meta: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct PermissionRequest {
    pub rpc_id: Value,
    pub session_id: String,
    pub tool_call: Option<ToolCallData>,
    pub options: Vec<PermissionOption>,
    pub meta: Option<Value>,
}

impl PermissionRequest {
    pub fn auto_review(&self) -> Option<AutoReviewInfo> {
        extract_auto_review(self.meta.as_ref())
            .or_else(|| self.tool_call.as_ref().and_then(ToolCallData::auto_review))
    }
}

/// A question or form from the agent (`elicitation/create`).
#[derive(Debug, Clone)]
pub struct QuestionRequest {
    pub rpc_id: Value,
    pub session_id: String,
    pub message: String,
    pub fields: Vec<QuestionField>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuestionField {
    pub key: String,
    pub title: String,
    pub description: Option<String>,
    pub required: bool,
    /// Answer value and label. Empty for a field the user types into.
    pub choices: Vec<(Value, String)>,
    pub multiple: bool,
    pub number: bool,
    /// Field that takes a typed answer instead of one of the choices.
    pub other_key: Option<String>,
    pub default: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum QuestionAnswer {
    Accept(serde_json::Map<String, Value>),
    Cancel,
}

fn q_index(key: &str) -> Option<usize> {
    key.strip_prefix('q')?.parse::<usize>().ok()
}

impl QuestionRequest {
    pub fn parse(rpc_id: Value, params: &Value) -> Option<Self> {
        if params
            .get("mode")
            .and_then(Value::as_str)
            .is_some_and(|m| m != "form")
        {
            return None;
        }
        let schema = params.get("requestedSchema")?;
        let props = schema.get("properties")?.as_object()?;
        let required: Vec<&str> = schema
            .get("required")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);

        let mut ordered: Vec<(usize, &String, &Value)> = props
            .iter()
            .enumerate()
            .map(|(i, (k, v))| (i, k, v))
            .collect();
        ordered.sort_by_key(|(i, k, _)| {
            let q = q_index(k);
            (q.is_none(), q.unwrap_or(0), *i)
        });

        let mut fields: Vec<QuestionField> = Vec::new();
        for (_, key, spec) in ordered {
            if key
                .strip_suffix("_other")
                .is_some_and(|base| props.contains_key(base))
            {
                continue;
            }
            let kind = spec.get("type").and_then(Value::as_str).unwrap_or("string");
            let source = if kind == "array" {
                spec.get("items").unwrap_or(&Value::Null)
            } else {
                spec
            };
            let mut choices: Vec<(Value, String)> = Vec::new();
            if let Some(list) = ["oneOf", "anyOf"]
                .iter()
                .find_map(|k| source.get(k).and_then(Value::as_array))
            {
                for o in list {
                    if let Some(value) = o.get("const") {
                        let label = text(o, "title").unwrap_or_else(|| plain(value));
                        choices.push((value.clone(), label));
                    }
                }
            } else if let Some(list) = source.get("enum").and_then(Value::as_array) {
                let names = source.get("enumNames").and_then(Value::as_array);
                for (i, value) in list.iter().enumerate() {
                    let label = names
                        .and_then(|n| n.get(i))
                        .map_or_else(|| plain(value), plain);
                    choices.push((value.clone(), label));
                }
            } else if kind == "boolean" {
                choices = vec![
                    (Value::Bool(true), "Yes".to_string()),
                    (Value::Bool(false), "No".to_string()),
                ];
            }
            let other = format!("{key}_other");
            let spec_title = text(spec, "title");
            let spec_desc = text(spec, "description").filter(|d| !d.is_empty());
            let title = spec_title
                .or_else(|| spec_desc.clone())
                .unwrap_or_else(|| key.clone());
            let description = spec_desc.filter(|d| d != &title);
            fields.push(QuestionField {
                title,
                description,
                required: required.contains(&key.as_str()),
                multiple: kind == "array",
                number: matches!(kind, "number" | "integer"),
                other_key: props.contains_key(&other).then_some(other),
                default: spec.get("default").cloned(),
                choices,
                key: key.clone(),
            });
        }
        Some(Self {
            rpc_id,
            session_id: text(params, "sessionId")
                .or_else(|| text(params, "session_id"))
                .unwrap_or_default(),
            message: text(params, "message").unwrap_or_default(),
            fields,
        })
    }
}

/// A JSON value without quotes around strings.
pub fn plain(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_string)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptImage {
    pub mime_type: String,
    pub data_base64: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptAttachment {
    Image {
        mime_type: String,
        data_base64: String,
    },
    Audio {
        mime_type: String,
        data_base64: String,
    },
    Resource {
        uri: String,
        mime_type: String,
        blob_base64: String,
    },
}

#[derive(Debug, Clone)]
pub enum PermissionDecision {
    Selected(String),
    Cancelled,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_agy_initialize_and_updates() {
        let init_json = r#"{
            "protocolVersion": 1,
            "agentCapabilities": {"loadSession": true},
            "agentInfo": {"name": "Antigravity ACP Server", "version": "1.5.22"},
            "authMethods": [{"id": "oauth-personal", "name": "Log in with Google"}]
        }"#;
        let init: InitializeResult = serde_json::from_str(init_json).unwrap();
        assert_eq!(init.protocol_version, 1);
        assert_eq!(init.agent_info.unwrap().name, "Antigravity ACP Server");

        let diff_update = r#"{
            "sessionId": "abc",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "call_1",
                "name": "edit_file",
                "status": "completed",
                "kind": "edit",
                "title": "File src/main.rs",
                "locations": [{"path": "/tmp/main.rs"}],
                "content": [{
                    "type": "diff",
                    "path": "/tmp/main.rs",
                    "oldText": "fn a() {}",
                    "newText": "fn b() {}"
                }]
            }
        }"#;
        let notif: SessionUpdateNotification = serde_json::from_str(diff_update).unwrap();
        match notif.update {
            SessionUpdate::ToolCall(tc) => {
                assert_eq!(tc.name.as_deref(), Some("edit_file"));
                assert!(matches!(
                    tc.content.first(),
                    Some(ToolContentBlock::Diff { .. })
                ));
            }
            _ => panic!("expected ToolCall"),
        }

        let usage_update = r#"{"sessionId":"abc","update":{"sessionUpdate":"usage_update","used":12423,"size":1048576}}"#;
        let u: SessionUpdateNotification = serde_json::from_str(usage_update).unwrap();
        assert!(matches!(
            u.update,
            SessionUpdate::UsageUpdate {
                used: 12423,
                size: 1048576
            }
        ));
    }

    #[test]
    fn unknown_shapes_do_not_break_a_message() {
        let init: SessionStateInit = serde_json::from_value(serde_json::json!({
            "sessionId": "s",
            "models": { "availableModels": [{ "modelId": "a", "name": "A" }, { "new": 1 }] },
            "configOptions": [
                { "id": "fast", "name": "Fast", "type": "boolean", "currentValue": true },
                { "id": "mode", "name": "Mode", "currentValue": "plan", "options": null }
            ]
        }))
        .unwrap();
        assert_eq!(init.models.unwrap().available_models.len(), 1);
        assert_eq!(init.config_options.len(), 1);
        assert_eq!(init.config_options[0].id, "mode");
    }

    #[test]
    fn parses_agent_questions() {
        // Captured from agy 1.5.23, plus the other field types ACP allows
        let q = QuestionRequest::parse(
            serde_json::json!("1"),
            &serde_json::json!({
                "sessionId": "s", "mode": "form", "message": "The agent has a question.",
                "requestedSchema": { "type": "object", "required": ["n"], "properties": {
                    "q1": { "type": "string", "title": "Tea or coffee?", "oneOf": [
                        { "const": "1", "title": "Tea" }, { "const": "2", "title": "Coffee" }] },
                    "q1_other": { "type": "string", "title": "Other" },
                    "many": { "type": "array", "items": { "enum": ["a", "b"] } },
                    "ok": { "type": "boolean", "title": "Sure?" },
                    "n": { "type": "integer", "title": "How many?" }
                } }
            }),
        )
        .unwrap();
        let by = |k: &str| q.fields.iter().find(|f| f.key == k).unwrap();
        assert_eq!(q.fields.len(), 4);
        assert_eq!(by("q1").choices[1].1, "Coffee");
        assert_eq!(by("q1").other_key.as_deref(), Some("q1_other"));
        assert!(by("many").multiple && by("many").choices.len() == 2);
        assert_eq!(by("ok").choices.len(), 2);
        assert!(by("n").required && by("n").number && by("n").choices.is_empty());
    }

    #[test]
    fn sorts_numbered_questions_numerically_and_reads_snake_case_session() {
        let q = QuestionRequest::parse(
            serde_json::json!(2),
            &serde_json::json!({
                "session_id": "sess-123",
                "mode": "form",
                "message": "The agent has 10 questions.",
                "requestedSchema": {
                    "type": "object",
                    "properties": {
                        "q1": { "type": "string", "title": "First", "description": "Extra detail" },
                        "q10": { "type": "string", "title": "Tenth" },
                        "q2": { "type": "string", "title": "Second", "description": "Second" }
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(q.session_id, "sess-123");
        let keys: Vec<&str> = q.fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, ["q1", "q2", "q10"]);
        assert_eq!(q.fields[0].description.as_deref(), Some("Extra detail"));
        assert_eq!(q.fields[1].description, None);
    }

    #[test]
    fn parses_v1530_capabilities_message_ids_auto_review_and_turn_usage() {
        let init: InitializeResult = serde_json::from_value(serde_json::json!({
            "protocolVersion": 1,
            "agentCapabilities": {
                "promptCapabilities": {
                    "image": true,
                    "audio": true,
                    "embeddedContext": true
                },
                "_meta": {
                    "antigravity": {
                        "autoReview": true,
                        "turnUsage": true
                    }
                }
            }
        }))
        .unwrap();
        assert!(init.supports_audio_prompt());
        assert!(init.supports_embedded_context());
        assert!(init.supports_auto_review());
        assert!(init.supports_turn_usage());

        let thought: SessionUpdateNotification = serde_json::from_value(serde_json::json!({
            "sessionId": "s1",
            "update": {
                "sessionUpdate": "agent_thought_chunk",
                "content": { "type": "text", "text": "thinking" },
                "messageId": "step-1"
            }
        }))
        .unwrap();
        assert!(matches!(
            thought.update,
            SessionUpdate::AgentThoughtChunk { message_id: Some(ref id), .. } if id == "step-1"
        ));

        let msg: SessionUpdateNotification = serde_json::from_value(serde_json::json!({
            "sessionId": "s1",
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": { "type": "text", "text": "hello" }
            }
        }))
        .unwrap();
        assert!(matches!(
            msg.update,
            SessionUpdate::AgentMessageChunk {
                message_id: None,
                ..
            }
        ));

        let escalated = extract_auto_review(Some(&serde_json::json!({
            "antigravity": {
                "autoReview": {
                    "decision": "escalated",
                    "escalationTrigger": "destructive command"
                }
            }
        })))
        .unwrap();
        assert!(escalated.escalated);
        assert_eq!(escalated.decision, "escalated");
        assert_eq!(escalated.reason.as_deref(), Some("destructive command"));

        let approved = extract_auto_review(Some(&serde_json::json!({
            "antigravity": { "autoReview": { "autoApproved": true } }
        })))
        .unwrap();
        assert!(!approved.escalated);
        assert_eq!(approved.decision, "auto-approved");

        assert!(extract_auto_review(None).is_none());

        let result: PromptResult = serde_json::from_value(serde_json::json!({
            "stopReason": "end_turn",
            "_meta": {
                "antigravity": {
                    "turnUsage": {
                        "inputTokens": 42,
                        "outputTokens": 12
                    }
                }
            }
        }))
        .unwrap();
        let u = result.effective_usage().unwrap();
        assert_eq!((u.input_tokens, u.output_tokens), (42, 12));
    }
}
