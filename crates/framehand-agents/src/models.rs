//! The model menu (plan M9 3.6). Names, version numbers, descriptions, the
//! "More models" group and the effort levels all come from the installed CLIs,
//! never from a list in Framehand (P5).

use crate::{claude, codex, AgentResult, Cli};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub cli: Cli,
    /// What the CLI takes as the model.
    pub id: String,
    /// With its version number, e.g. "Name 1.2".
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Under "More models".
    #[serde(default)]
    pub more: bool,
    /// The CLI's own default.
    #[serde(default)]
    pub default: bool,
    /// Effort levels the model takes, lowest first. Empty: it has none.
    #[serde(default)]
    pub efforts: Vec<String>,
    /// The level used when the user picks none, if the CLI says.
    #[serde(default)]
    pub default_effort: Option<String>,
}

/// Ask an installed CLI for its models. No model is called.
pub fn list(cli: Cli, bin: &Path, workdir: &Path) -> AgentResult<Vec<ModelInfo>> {
    Ok(match cli {
        Cli::Claude => from_claude(&claude::list_models(bin, workdir)?),
        Cli::Codex => from_codex(&codex::CodexDriver::list_models(bin, workdir)?),
    })
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(String::from))
        .collect()
}

/// Claude Code names a model "Name" and starts its description with
/// "Name 1.2 · ...". The menu needs the version, so it moves to the name.
fn split_name(name: &str, description: &str) -> (String, String) {
    let (first, rest) = description.split_once(" · ").unwrap_or((description, ""));
    let versioned = first
        .strip_prefix(name)
        .and_then(|r| r.strip_prefix(' '))
        .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()) && !v.contains(' '));
    if versioned {
        (first.to_string(), rest.to_string())
    } else {
        (name.to_string(), description.to_string())
    }
}

pub fn from_claude(models: &Value) -> Vec<ModelInfo> {
    models
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["value"].as_str()?.to_string();
            let (name, description) = split_name(
                m["displayName"].as_str().unwrap_or(&id),
                m["description"].as_str().unwrap_or_default(),
            );
            Some(ModelInfo {
                cli: Cli::Claude,
                name,
                description,
                more: m["overflow"].as_bool().unwrap_or(false),
                default: id == "default",
                efforts: strings(&m["supportedEffortLevels"]),
                default_effort: None,
                id,
            })
        })
        .collect()
}

pub fn from_codex(answer: &Value) -> Vec<ModelInfo> {
    answer["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| !m["hidden"].as_bool().unwrap_or(false))
        .filter_map(|m| {
            let id = m["id"].as_str().or(m["model"].as_str())?.to_string();
            Some(ModelInfo {
                cli: Cli::Codex,
                name: m["displayName"].as_str().unwrap_or(&id).to_string(),
                description: m["description"].as_str().unwrap_or_default().to_string(),
                // Codex marks the ones it has a newer model for.
                more: m["upgrade"].is_string(),
                default: m["isDefault"].as_bool().unwrap_or(false),
                efforts: m["supportedReasoningEfforts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| {
                        e["reasoningEffort"]
                            .as_str()
                            .or(e.as_str())
                            .map(String::from)
                    })
                    .collect(),
                default_effort: m["defaultReasoningEffort"].as_str().map(String::from),
                id,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_versions_move_to_the_name() {
        let v = from_claude(&json!([
            {"value": "default", "displayName": "Default (recommended)",
             "description": "Use the default model (currently Large 2.1)",
             "supportedEffortLevels": ["low", "high"]},
            {"value": "large", "displayName": "Large", "description": "Large 2.1 · For complex work"},
            {"value": "old", "displayName": "Large 1.9", "description": "Older", "overflow": true},
            {"value": "odd", "displayName": "Large", "description": "Large 2 jobs at once"},
        ]));
        assert_eq!(v.len(), 4);
        assert!(v[0].default && v[0].efforts == ["low", "high"]);
        assert_eq!(
            (v[1].name.as_str(), v[1].description.as_str()),
            ("Large 2.1", "For complex work")
        );
        assert!(v[1].efforts.is_empty() && !v[1].more);
        assert_eq!(v[2].name, "Large 1.9");
        assert!(v[2].more);
        assert_eq!(v[3].name, "Large", "a sentence isn't a version");
        assert!(from_claude(&Value::Null).is_empty());
    }

    #[test]
    fn codex_models_as_the_app_server_lists_them() {
        let v = from_codex(&json!({"data": [
            {"id": "a-2", "displayName": "A 2", "description": "New", "hidden": false,
             "isDefault": true, "defaultReasoningEffort": "low", "upgrade": null,
             "supportedReasoningEfforts": [{"reasoningEffort": "low", "description": ""},
                                           {"reasoningEffort": "high", "description": ""}]},
            {"id": "a-1", "displayName": "A 1", "description": "", "upgrade": "a-2",
             "supportedReasoningEfforts": []},
            {"id": "secret", "displayName": "S", "hidden": true},
        ]}));
        assert_eq!(v.len(), 2);
        assert!(v[0].default && !v[0].more);
        assert_eq!(v[0].efforts, ["low", "high"]);
        assert_eq!(v[0].default_effort.as_deref(), Some("low"));
        assert!(v[1].more);
    }
}
