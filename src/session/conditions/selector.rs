use std::fmt;

use anyhow::{Context, Result, ensure};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{MAX_SEMANTIC_ELEMENT, Observation, validate_semantic_identity};

mod trace;
mod tree;
pub(super) use trace::MatchTrace;
use tree::Tree;

/// Search relative to each candidate, never from the snapshot root.
#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(remote = "Self", untagged, deny_unknown_fields)]
pub enum SemanticRelative {
    Control { control: String },
    Selector(SemanticSelector),
}

/// An exact role, accessible name, or both. Scopes run from outermost to innermost.
#[derive(Clone, Debug, Default, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(remote = "Self", deny_unknown_fields)]
pub struct SemanticSelector {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[ts(optional)]
    pub role: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[ts(optional)]
    pub name: Option<String>,
    /// Zero-based position among matches in the provider's node array.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schemars(with = "u32", range(min = 0, max = 4_294_967_295_u32))]
    #[ts(optional)]
    pub index: Option<u32>,
    /// Choose the last match in provider order instead of an index.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub last: bool,
    /// Require at least one matching strict descendant.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schemars(with = "SemanticRelative")]
    #[ts(optional)]
    pub has: Option<Box<SemanticRelative>>,
    /// Require no matching strict descendant.
    #[serde(
        default,
        rename = "hasNot",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schemars(with = "SemanticRelative")]
    #[ts(optional)]
    pub has_not: Option<Box<SemanticRelative>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub within: Vec<SemanticScope>,
}

/// Identify a unique ancestor by exact ID or by role and/or accessible name.
#[derive(Clone, Debug, Default, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(remote = "Self", deny_unknown_fields)]
pub struct SemanticScope {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[ts(optional)]
    pub control: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[ts(optional)]
    pub role: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[ts(optional)]
    pub name: Option<String>,
    /// Choose a zero-based role/name match before searching its descendants.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schemars(with = "u32", range(min = 0, max = 4_294_967_295_u32))]
    #[ts(optional)]
    pub index: Option<u32>,
    /// Select the last matching ancestor, before searching its descendants.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub last: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schemars(with = "SemanticRelative")]
    #[ts(optional)]
    pub has: Option<Box<SemanticRelative>>,
    #[serde(
        default,
        rename = "hasNot",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    #[schemars(with = "SemanticRelative")]
    #[ts(optional)]
    pub has_not: Option<Box<SemanticRelative>>,
}

// Serde's default struct decoder also accepts positional arrays. In particular,
// `has: ["id"]` could silently become a valid exact-ID constraint. Require an
// object before delegating to the derived decoder, without copying the input.
macro_rules! selector_object {
    ($ty:ty) => {
        impl Serialize for $ty {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                Self::serialize(self, serializer)
            }
        }

        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
                struct Object;
                impl<'de> serde::de::Visitor<'de> for Object {
                    type Value = $ty;

                    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        f.write_str("a semantic selector object")
                    }

                    fn visit_map<M: serde::de::MapAccess<'de>>(
                        self,
                        map: M,
                    ) -> Result<$ty, M::Error> {
                        <$ty>::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                    }
                }
                input.deserialize_map(Object)
            }
        }
    };
}

selector_object!(SemanticRelative);
selector_object!(SemanticSelector);
selector_object!(SemanticScope);

// Omission means no constraint. Explicit null must not broaden a query.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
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
            Self::Control(_) => f.write_str("the requested control"),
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

// A borrowed view keeps selector, scope and relative-ID matching identical.
#[derive(Clone, Copy, Default)]
struct Step<'a> {
    control: Option<&'a str>,
    role: Option<&'a str>,
    name: Option<&'a str>,
    index: Option<u32>,
    last: bool,
    has: Option<&'a SemanticRelative>,
    has_not: Option<&'a SemanticRelative>,
}

impl SemanticScope {
    fn step(&self) -> Step<'_> {
        Step {
            control: self.control.as_deref(),
            role: self.role.as_deref(),
            name: self.name.as_deref(),
            index: self.index,
            last: self.last,
            has: self.has.as_deref(),
            has_not: self.has_not.as_deref(),
        }
    }
}

impl Step<'_> {
    fn requires_filters(self) -> bool {
        self.last || self.has.is_some() || self.has_not.is_some()
    }

    fn validate(self, depth: usize, steps: &mut usize) -> Result<()> {
        ensure!(
            depth <= 8,
            "a semantic selector supports at most 8 nested descendant filters"
        );
        *steps += 1;
        ensure!(
            *steps <= 32,
            "a semantic selector supports at most 32 total steps"
        );
        if let Some(id) = self.control {
            ensure!(
                self.role.is_none() && self.name.is_none(),
                "a control scope cannot include role or name"
            );
            ensure!(
                self.index.is_none(),
                "a control scope cannot include an index"
            );
            ensure!(
                !self.requires_filters(),
                "a control scope cannot include last or descendant filters"
            );
            return validate_semantic_identity(id, None);
        }
        validate_fields(self.role, self.name)?;
        ensure!(
            !self.last || self.index.is_none(),
            "a semantic selector cannot combine index and last"
        );
        for relative in [self.has, self.has_not].into_iter().flatten() {
            match relative {
                SemanticRelative::Control { control } => Step {
                    control: Some(control),
                    ..Self::default()
                }
                .validate(depth + 1, steps)?,
                SemanticRelative::Selector(selector) => selector.validate_at(depth + 1, steps)?,
            }
        }
        Ok(())
    }
}

impl SemanticSelector {
    fn step(&self) -> Step<'_> {
        Step {
            control: None,
            role: self.role.as_deref(),
            name: self.name.as_deref(),
            index: self.index,
            last: self.last,
            has: self.has.as_deref(),
            has_not: self.has_not.as_deref(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        self.validate_at(0, &mut 0)
    }

    fn validate_at(&self, depth: usize, steps: &mut usize) -> Result<()> {
        self.step().validate(depth, steps)?;
        ensure!(
            self.within.len() <= 8,
            "a semantic selector supports at most 8 scopes"
        );
        for scope in &self.within {
            scope.step().validate(depth, steps)?;
        }
        Ok(())
    }

    pub(crate) fn requires_filters(&self) -> bool {
        self.step().requires_filters()
            || self
                .within
                .iter()
                .any(|scope| scope.step().requires_filters())
    }

    /// Indexed mutations require support for every step, not just the final target.
    pub(crate) fn is_indexed(&self) -> bool {
        self.index.is_some() || self.within.iter().any(|scope| scope.index.is_some())
    }

    pub(super) fn resolve<'a>(
        &self,
        values: &'a [Value],
    ) -> Result<(Option<Node<'a>>, MatchTrace)> {
        let (mut matches, trace) = self.matches(values)?;
        ensure!(
            matches.len() <= 1,
            "ambiguous semantic selector: {} matches; narrow the scope, specify an index or last, or use an exact control ID{trace}",
            matches.len()
        );
        Ok((matches.next(), trace))
    }

    pub(super) fn matches<'a>(
        &self,
        values: &'a [Value],
    ) -> Result<(impl ExactSizeIterator<Item = Node<'a>>, MatchTrace)> {
        let tree = Tree::parse(values)?;
        let (positions, trace) = tree.select(self)?;
        Ok((
            positions
                .into_iter()
                .map(move |position| tree.nodes[position]),
            trace,
        ))
    }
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
    // Exact IDs need no ancestry index or role metadata.
    pub fn by_id(values: &'a [Value], id: &str) -> Result<Option<Self>> {
        let mut matched = None;
        for value in values {
            let node = Self::parse(value)?;
            if node.id == id {
                ensure!(
                    matched.is_none(),
                    "ambiguous semantic control: duplicate ID"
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

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{MatchTrace, Node, SemanticQuery, SemanticSelector};

    fn node(id: &str, role: &str, label: &str, parent: Option<&str>) -> Value {
        json!({
            "id": id,
            "role": role,
            "label": label,
            "parent": parent,
            "element": 1,
            "disabled": false,
            "focused": false
        })
    }

    fn trace(values: &[Value], selector: Value) -> String {
        let selector: SemanticSelector = serde_json::from_value(selector).unwrap();
        selector.resolve(values).unwrap().1.to_string()
    }

    fn rows() -> Vec<Value> {
        vec![
            node("private-group", "private-group-role", "private group", None),
            node(
                "private-row-1",
                "private-row-role",
                "private row",
                Some("private-group"),
            ),
            node(
                "private-row-2",
                "private-row-role",
                "private row",
                Some("private-group"),
            ),
            node(
                "private-row-3",
                "private-row-role",
                "other private row",
                Some("private-group"),
            ),
            node(
                "private-button",
                "private-button-role",
                "private button",
                Some("private-row-1"),
            ),
        ]
    }

    #[test]
    fn trace_counts_each_stage_and_reports_position_without_inputs() {
        let values = rows();
        let details = trace(
            &values,
            json!({
                "role": "private-row-role",
                "name": "private row",
                "has": {"role": "private-button-role"},
                "hasNot": {"role": "private-alert-role"},
                "index": 2
            }),
        );
        assert_eq!(
            details,
            "; target: role 3, name 2, has 1, hasNot 1, index 2 out of range (1 match)"
        );
        assert!(!details.contains("private"));
        assert_eq!(
            trace(&values, json!({"role": "private-row-role", "last": true})),
            "; target: role 3, last: 1"
        );
        assert_eq!(
            trace(
                &values,
                json!({"role": "missing-private-role", "last": true})
            ),
            "; target: role 0, last out of range (0 matches)"
        );
        assert_eq!(MatchTrace::default().to_string(), "");
    }

    #[test]
    fn failed_scope_precedes_target_and_successful_scopes_are_omitted() {
        let values = rows();
        assert_eq!(
            trace(
                &values,
                json!({
                    "role": "private-button-role",
                    "within": [
                        {"control": "private-group"},
                        {
                            "role": "private-row-role",
                            "name": "private row",
                            "has": {"role": "private-button-role"},
                            "hasNot": {"role": "private-button-role"}
                        }
                    ]
                })
            ),
            "; scope 2: role 3, name 2, has 1, hasNot 0"
        );
    }

    #[test]
    fn failed_scope_trace_retains_filter_and_position_counts() {
        let values = rows();
        assert_eq!(
            trace(
                &values,
                json!({
                    "role": "private-button-role",
                    "within": [
                        {"control": "private-group"},
                        {"role": "private-row-role", "has": {"role": "private-button-role"}, "index": 1}
                    ]
                })
            ),
            "; scope 2: role 3, has 1, index 1 out of range (1 match)"
        );
        assert_eq!(
            trace(
                &values,
                json!({
                    "name": "private button",
                    "within": [{"control": "private-group"}]
                })
            ),
            "; target: name 1"
        );
        assert_eq!(
            trace(
                &values,
                json!({
                    "role": "private-button-role",
                    "within": [{"role": "private-row-role", "hasNot": {"role": "private-row-role"}, "index": 3}]
                })
            ),
            "; scope 1: role 3, hasNot 3, index 3 out of range (3 matches)"
        );
    }

    #[test]
    fn ambiguity_reports_counts_and_relative_filter_without_private_values() {
        let mut values = rows();
        values.push(node(
            "private-group-2",
            "private-group-role",
            "private group 2",
            None,
        ));
        values.push(node(
            "private-row-4",
            "private-row-role",
            "private row",
            Some("private-group-2"),
        ));
        values.push(node(
            "private-row-5",
            "private-row-role",
            "private row",
            Some("private-group-2"),
        ));
        for filter in ["has", "hasNot"] {
            let selector: SemanticSelector = serde_json::from_value(json!({
                "role": "private-group-role",
                filter: {
                    "role": "private-button-role",
                    "within": [{"role": "private-row-role"}]
                }
            }))
            .unwrap();
            let error = selector.resolve(&values).err().unwrap().to_string();
            assert!(
                error.starts_with(&format!(
                    "{filter} filter: ambiguous semantic scope: 3 matches in scope 1"
                )),
                "{error}"
            );
            assert!(error.contains("specify an index or last"));
            assert!(!error.contains("private"), "{error}");
        }
        let selector: SemanticSelector =
            serde_json::from_value(json!({"role": "private-row-role"})).unwrap();
        let error = selector.resolve(&values).err().unwrap().to_string();
        assert!(error.contains("ambiguous semantic selector: 5 matches"));
        assert!(error.ends_with("; target: role 5"));
        assert!(!error.contains("private"));
        let (matches, details) = selector.matches(&values).unwrap();
        assert_eq!(matches.len(), 5);
        assert_eq!(details.to_string(), "; target: role 5");
        let selector: SemanticSelector = serde_json::from_value(json!({
            "role": "private-button-role",
            "within": [{"role": "private-group-role"}]
        }))
        .unwrap();
        let error = selector.resolve(&values).err().unwrap().to_string();
        assert!(error.contains("ambiguous semantic scope: 2 matches"));
        assert!(error.ends_with("; scope 1: role 2"));
        assert!(!error.contains("private"));
    }

    #[test]
    fn exact_id_query_and_duplicate_error_never_include_id() {
        let id = "private-control-id";
        assert_eq!(
            SemanticQuery::Control(id.into()).to_string(),
            "the requested control"
        );
        let values = [
            node(id, "private-role", "private name", None),
            node(id, "private-role", "private name", None),
        ];
        let error = Node::by_id(&values, id).err().unwrap().to_string();
        assert_eq!(error, "ambiguous semantic control: duplicate ID");
    }
}
