use std::collections::{HashMap, HashSet};
use std::fmt;

use anyhow::{Context, Result, ensure};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{MAX_SEMANTIC_ELEMENT, Observation, validate_semantic_identity};

/// An exact role, accessible name, or both. Scopes run from outermost to innermost.
#[derive(Clone, Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SemanticSelector {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "text"
    )]
    pub role: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "text"
    )]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub within: Vec<SemanticScope>,
}

/// Identify a unique ancestor by exact ID or by role and/or accessible name.
#[derive(Clone, Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SemanticScope {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "text"
    )]
    pub control: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "text"
    )]
    pub role: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "text"
    )]
    pub name: Option<String>,
}

// Omission means no constraint. Explicit null must not broaden a query.
fn text<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    String::deserialize(input).map(Some)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SemanticQuery {
    Control(String),
    Selector(SemanticSelector),
}

impl SemanticQuery {
    pub fn from_parts(control: Option<String>, selector: Option<SemanticSelector>) -> Result<Self> {
        let query = match (control, selector) {
            (Some(id), None) => Self::Control(id),
            (None, Some(selector)) => Self::Selector(selector),
            _ => anyhow::bail!("specify exactly one of control or selector"),
        };
        query.validate()?;
        Ok(query)
    }

    pub(super) fn validate(&self) -> Result<()> {
        match self {
            Self::Control(id) => validate_semantic_identity(id, None),
            Self::Selector(selector) => selector.validate(),
        }
    }
}

impl fmt::Display for SemanticQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Control(id) => write!(f, "control {id:?}"),
            Self::Selector(_) => f.write_str("the selected control"),
        }
    }
}

fn validate_fields(role: Option<&str>, name: Option<&str>) -> Result<()> {
    ensure!(
        role.is_some() || name.is_some(),
        "a semantic selector requires a role or name"
    );
    for (field, value) in [("role", role), ("name", name)] {
        if let Some(value) = value {
            ensure!(
                (1..=256).contains(&value.len()),
                "semantic {field} must contain 1 to 256 UTF-8 bytes"
            );
        }
    }
    Ok(())
}

impl SemanticSelector {
    pub fn validate(&self) -> Result<()> {
        validate_fields(self.role.as_deref(), self.name.as_deref())?;
        ensure!(
            self.within.len() <= 8,
            "a semantic selector supports at most 8 scopes"
        );
        for scope in &self.within {
            if let Some(id) = &scope.control {
                ensure!(
                    scope.role.is_none() && scope.name.is_none(),
                    "a control scope cannot include role or name"
                );
                validate_semantic_identity(id, None)?;
            } else {
                validate_fields(scope.role.as_deref(), scope.name.as_deref())?;
            }
        }
        Ok(())
    }

    pub(super) fn resolve<'a>(&self, values: &'a [Value]) -> Result<Option<Node<'a>>> {
        let mut ids = HashSet::with_capacity(values.len());
        let mut children = HashMap::<Option<&str>, Vec<Node>>::new();
        for value in values {
            let node = Node::parse(value)?;
            ensure!(
                node.role.is_some_and(|role| !role.is_empty()),
                "semantic discovery requires a role on every node"
            );
            ensure!(
                ids.insert(node.id),
                "ambiguous semantic snapshot: duplicate control ID"
            );
            children.entry(node.parent).or_default().push(node);
        }

        // Start at roots. A unique ID and at most one parent make cycles unreachable
        // from a root. Counting the first traversal detects cycles and dangling parents.
        let mut scope = None;
        let mut stack = Vec::new();
        for step in self.within.iter().map(Some).chain([None]) {
            let (id, role, name) = match step {
                Some(parent) => (
                    parent.control.as_deref(),
                    parent.role.as_deref(),
                    parent.name.as_deref(),
                ),
                None => (None, self.role.as_deref(), self.name.as_deref()),
            };
            let mut matched = None;
            let mut visited = 0;
            stack.push(scope);
            while let Some(parent) = stack.pop() {
                let Some(nodes) = children.get(&parent) else {
                    continue;
                };
                for node in nodes {
                    visited += 1;
                    if id.is_none_or(|id| id == node.id)
                        && role.is_none_or(|role| Some(role) == node.role)
                        && name.is_none_or(|name| Some(name) == node.label)
                    {
                        ensure!(
                            matched.is_none(),
                            "ambiguous semantic {}: multiple matches; narrow the scope or use an exact control ID",
                            if step.is_some() { "scope" } else { "selector" }
                        );
                        matched = Some(*node);
                    }
                    if children.contains_key(&Some(node.id)) {
                        stack.push(Some(node.id));
                    }
                }
            }
            ensure!(
                scope.is_some() || visited == values.len(),
                "invalid semantic snapshot: missing parent or cycle"
            );
            if step.is_none() || matched.is_none() {
                return Ok(matched);
            }
            scope = matched.map(|node| node.id);
        }
        unreachable!("the last step always selects the target")
    }
}

#[derive(Clone, Copy, Deserialize)]
pub(super) struct Node<'a> {
    pub id: &'a str,
    pub element: u64,
    disabled: bool,
    focused: bool,
    role: Option<&'a str>,
    label: Option<&'a str>,
    parent: Option<&'a str>,
}

impl<'a> Node<'a> {
    pub fn parse(value: &'a Value) -> Result<Self> {
        let node = Self::deserialize(value)
            .ok()
            .context("invalid semantic node: expected id, element, disabled and focused")?;
        ensure!(
            !node.id.is_empty() && node.element <= MAX_SEMANTIC_ELEMENT,
            "invalid semantic node identity"
        );
        Ok(node)
    }

    pub fn observation(self) -> Observation {
        Observation::Present {
            element: self.element,
            disabled: self.disabled,
            focused: self.focused,
        }
    }
}
