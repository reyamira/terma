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
        deserialize_with = "present"
    )]
    pub role: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub name: Option<String>,
    /// Zero-based position among matches in the provider's node array.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schemars(with = "u32", range(min = 0, max = 4_294_967_295_u32))]
    pub index: Option<u32>,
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
        deserialize_with = "present"
    )]
    pub control: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub role: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub name: Option<String>,
    /// Choose a zero-based role/name match before searching its descendants.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schemars(with = "u32", range(min = 0, max = 4_294_967_295_u32))]
    pub index: Option<u32>,
}

// Omission means no constraint. Explicit null must not broaden a query.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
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
                ensure!(
                    scope.index.is_none(),
                    "a control scope cannot include an index"
                );
                validate_semantic_identity(id, None)?;
            } else {
                validate_fields(scope.role.as_deref(), scope.name.as_deref())?;
            }
        }
        Ok(())
    }

    /// Indexed mutations require support for every step, not just the final target.
    pub(crate) fn is_indexed(&self) -> bool {
        self.index.is_some() || self.within.iter().any(|scope| scope.index.is_some())
    }

    pub(super) fn resolve<'a>(&self, values: &'a [Value]) -> Result<Option<Node<'a>>> {
        unique(self.matches(values)?, "selector")
    }

    pub(super) fn matches<'a>(
        &self,
        values: &'a [Value],
    ) -> Result<impl Iterator<Item = Node<'a>>> {
        let nodes = parse_tree(values)?;
        let included = self.scope_membership(&nodes)?;
        let role = self.role.as_deref();
        let name = self.name.as_deref();
        let matches = nodes
            .into_iter()
            .zip(included)
            .filter_map(move |(node, inside)| (inside && node.matches(role, name)).then_some(node));
        let (skip, limit) = self.index.map_or((0, usize::MAX), |i| (i as usize, 1));
        Ok(matches.skip(skip).take(limit))
    }

    // Mark membership by ancestry, but select in provider order. Children can
    // precede parents in the snapshot, and separate subtrees can interleave.
    fn scope_membership(&self, nodes: &[Node<'_>]) -> Result<Vec<bool>> {
        let mut included = vec![true; nodes.len()];
        if nodes.iter().all(|node| node.parent.is_none()) && self.within.is_empty() {
            return Ok(included);
        }
        let mut children = HashMap::<Option<&str>, Vec<usize>>::new();
        for (position, node) in nodes.iter().enumerate() {
            children.entry(node.parent).or_default().push(position);
        }

        let mut stack = Vec::new();
        let mut mark_descendants = |root, included: &mut [bool]| {
            included.fill(false);
            stack.push(root);
            let mut visited = 0;
            while let Some(id) = stack.pop() {
                if let Some(positions) = children.get(&id) {
                    visited += positions.len();
                    for &position in positions {
                        included[position] = true;
                        stack.push(Some(nodes[position].id));
                    }
                }
            }
            visited
        };
        // Each ID has at most one parent, so cycles and orphans are unreachable
        // from the roots. Check the entire snapshot even for index zero.
        ensure!(
            mark_descendants(None, &mut included) == nodes.len(),
            "invalid semantic snapshot: missing parent or cycle"
        );
        for scope in &self.within {
            let mut candidates = nodes.iter().zip(&included).filter_map(|(&node, &inside)| {
                (inside
                    && scope.control.as_deref().is_none_or(|id| id == node.id)
                    && node.matches(scope.role.as_deref(), scope.name.as_deref()))
                .then_some(node)
            });
            let ancestor = match scope.index {
                Some(index) => candidates.nth(index as usize),
                None => unique(candidates, "scope")?,
            };
            let Some(ancestor) = ancestor else {
                included.fill(false);
                break;
            };
            mark_descendants(Some(ancestor.id), &mut included);
        }
        Ok(included)
    }
}

fn parse_tree(values: &[Value]) -> Result<Vec<Node<'_>>> {
    let mut nodes = Vec::with_capacity(values.len());
    let mut ids = HashSet::with_capacity(values.len());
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
        nodes.push(node);
    }
    Ok(nodes)
}

fn unique<'a>(mut matches: impl Iterator<Item = Node<'a>>, kind: &str) -> Result<Option<Node<'a>>> {
    let first = matches.next();
    ensure!(
        matches.next().is_none(),
        "ambiguous semantic {kind}: multiple matches; narrow the scope, specify an index, or use an exact control ID"
    );
    Ok(first)
}

#[derive(Clone, Copy, Deserialize)]
pub(super) struct Node<'a> {
    pub id: &'a str,
    pub element: u64,
    pub disabled: bool,
    pub focused: bool,
    role: Option<&'a str>,
    label: Option<&'a str>,
    parent: Option<&'a str>,
}

impl<'a> Node<'a> {
    fn matches(self, role: Option<&str>, name: Option<&str>) -> bool {
        role.is_none_or(|role| Some(role) == self.role)
            && name.is_none_or(|name| Some(name) == self.label)
    }

    // Exact IDs need no ancestry index or role metadata.
    pub fn by_id(values: &'a [Value], id: &str) -> Result<Option<Self>> {
        let mut matched = None;
        for value in values {
            let node = Self::parse(value)?;
            if node.id == id {
                ensure!(
                    matched.is_none(),
                    "ambiguous semantic control {id:?}: duplicate ID"
                );
                matched = Some(node);
            }
        }
        Ok(matched)
    }

    fn parse(value: &'a Value) -> Result<Self> {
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
