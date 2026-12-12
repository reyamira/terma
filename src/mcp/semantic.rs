use super::{Context, Terma, blocking, format_error};
use crate::operations::semantic::{
    AssertSemanticCountRequest, AssertSemanticRequest, QuerySemanticRequest, SemanticActionRequest,
    SemanticSnapshot, SemanticTarget, WaitSemanticCountRequest, WaitSemanticRequest,
};
use crate::session;

impl Terma {
    pub(super) async fn get_semantic_snapshot(
        &self,
        request: SemanticTarget,
    ) -> Result<SemanticSnapshot, String> {
        if !(1..=30_000).contains(&request.deadline_ms) {
            return Err("deadlineMs must be between 1 and 30000".into());
        }
        blocking(move || request.run().map_err(format_error)).await
    }

    pub(super) async fn semantic_action(
        &self,
        request: SemanticActionRequest,
    ) -> Result<session::SemanticActionResult, String> {
        blocking(move || request.run().map_err(format_error)).await
    }

    pub(super) async fn query_semantic(
        &self,
        request: QuerySemanticRequest,
    ) -> Result<session::conditions::SemanticCollection, String> {
        if !(1..=30_000).contains(&request.params.deadline_ms) {
            return Err("deadlineMs must be between 1 and 30000".into());
        }
        blocking(move || request.run().map_err(format_error)).await
    }

    pub(super) async fn wait_semantic(
        &self,
        request: WaitSemanticRequest,
        context: Context,
    ) -> Result<session::conditions::QueryMatch, String> {
        let request = request.prepare().map_err(format_error)?;
        tokio::select! {
            biased;
            _ = self.events.cancelled(&context) => Err("semantic wait cancelled or MCP client disconnected".into()),
            result = request.run() => result.map_err(format_error),
        }
    }

    pub(super) async fn assert_semantic(
        &self,
        request: AssertSemanticRequest,
    ) -> Result<session::conditions::QueryMatch, String> {
        blocking(move || request.run().map_err(format_error)).await
    }

    pub(super) async fn wait_semantic_count(
        &self,
        request: WaitSemanticCountRequest,
        context: Context,
    ) -> Result<session::conditions::SemanticCountMatch, String> {
        if !(1..=30_000).contains(&request.params.timeout_ms) {
            return Err("timeoutMs must be between 1 and 30000".into());
        }
        let request = request.prepare().map_err(format_error)?;
        tokio::select! {
            biased;
            _ = self.events.cancelled(&context) => Err("semantic wait cancelled or MCP client disconnected".into()),
            result = request.run() => result.map_err(format_error),
        }
    }

    pub(super) async fn assert_semantic_count(
        &self,
        request: AssertSemanticCountRequest,
    ) -> Result<session::conditions::SemanticCountMatch, String> {
        if !(1..=30_000).contains(&request.params.deadline_ms) {
            return Err("deadlineMs must be between 1 and 30000".into());
        }
        blocking(move || request.run().map_err(format_error)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn semantic_operation(name: &str) -> serde_json::Value {
        crate::operations::registry()
            .operations(operation_contract::Surface::Mcp)
            .as_array()
            .unwrap()
            .iter()
            .find(|operation| operation["tool"] == name)
            .unwrap()
            .clone()
    }

    fn schema_shape<'a>(
        root: &'a serde_json::Value,
        schema: &'a serde_json::Value,
    ) -> &'a serde_json::Value {
        if let Some(reference) = schema["$ref"].as_str() {
            return schema_shape(
                root,
                root.pointer(reference.strip_prefix('#').unwrap()).unwrap(),
            );
        }
        if let Some(branches) = schema["anyOf"].as_array()
            && let Some(branch) = branches.iter().find(|branch| branch["type"] != "null")
        {
            return schema_shape(root, branch);
        }
        schema
    }

    fn schema_allows_null(root: &serde_json::Value, schema: &serde_json::Value) -> bool {
        if let Some(reference) = schema["$ref"].as_str() {
            return schema_allows_null(
                root,
                root.pointer(reference.strip_prefix('#').unwrap()).unwrap(),
            );
        }
        if schema["type"] == "null"
            || schema["type"]
                .as_array()
                .is_some_and(|types| types.iter().any(|kind| kind == "null"))
        {
            return true;
        }
        ["anyOf", "oneOf"].iter().any(|keyword| {
            schema[*keyword].as_array().is_some_and(|branches| {
                branches
                    .iter()
                    .any(|branch| schema_allows_null(root, branch))
            })
        })
    }

    #[test]
    fn semantic_actions_reject_misspelled_identity_guards() {
        let request = serde_json::json!({
            "name": "app", "action": "activate", "control": "submit", "elementId": 7
        });
        assert!(serde_json::from_value::<SemanticActionRequest>(request).is_err());
    }

    #[test]
    fn semantic_conditions_reject_unknown_fields_and_wrong_timeout_names() {
        for field in ["elementId", "timeout", "deadlineMs"] {
            let mut value = serde_json::json!({
                "name": "app", "state": "enabled", "control": "submit"
            });
            value[field] = 7.into();
            assert!(serde_json::from_value::<WaitSemanticRequest>(value).is_err());
        }
        for field in ["elementId", "timeout", "timeoutMs"] {
            let mut value = serde_json::json!({
                "name": "app", "state": "enabled", "control": "submit"
            });
            value[field] = 7.into();
            assert!(serde_json::from_value::<AssertSemanticRequest>(value).is_err());
        }
    }

    #[test]
    fn publishes_exclusive_semantic_query_schemas() {
        let tools = crate::operations::registry().operations(operation_contract::Surface::Mcp);
        for name in [
            "semantic_action",
            "wait_semantic",
            "assert_semantic",
            "query_semantic",
            "wait_semantic_count",
            "assert_semantic_count",
        ] {
            let tool = tools
                .as_array()
                .unwrap()
                .iter()
                .find(|tool| tool["tool"] == name)
                .unwrap();
            let schema = &tool["inputSchema"];
            let alternatives = schema["oneOf"].as_array().unwrap();
            for (field, other, kind) in [
                ("control", "selector", "string"),
                ("selector", "control", "object"),
            ] {
                let alternative = alternatives
                    .iter()
                    .find(|branch| branch["required"] == serde_json::json!([field]))
                    .unwrap();
                assert_eq!(alternative["properties"][field]["type"], kind);
                assert_eq!(alternative["not"]["required"], serde_json::json!([other]));
            }
        }
    }

    #[test]
    fn publishes_nonnullable_semantic_positions_and_descendant_filters() {
        let tools = crate::operations::registry().operations(operation_contract::Surface::Mcp);
        for name in [
            "semantic_action",
            "wait_semantic",
            "assert_semantic",
            "query_semantic",
            "wait_semantic_count",
            "assert_semantic_count",
        ] {
            let tool = tools
                .as_array()
                .unwrap()
                .iter()
                .find(|tool| tool["tool"] == name)
                .unwrap();
            let schema = &tool["inputSchema"];
            let selector = schema_shape(schema, &schema["properties"]["selector"]);
            let scope = schema_shape(schema, &selector["properties"]["within"]["items"]);
            for (definition, shape) in [("SemanticSelector", selector), ("SemanticScope", scope)] {
                let index = &shape["properties"]["index"];
                assert_eq!(index["type"], "integer", "{name}: {definition}");
                assert_eq!(index["minimum"], 0, "{name}: {definition}");
                assert_eq!(index["maximum"], 4_294_967_295_u64, "{name}: {definition}");
                let properties = &shape["properties"];
                assert_eq!(
                    properties["last"]["type"], "boolean",
                    "{name}: {definition}"
                );
                for field in ["has", "hasNot"] {
                    let filter = &properties[field];
                    assert!(filter.is_object(), "{name}: {definition}.{field}");
                    assert!(
                        !schema_allows_null(schema, filter),
                        "{name}: {definition}.{field}"
                    );
                }
                assert_eq!(shape["additionalProperties"], false, "{name}: {definition}");
            }
        }
    }

    #[test]
    fn semantic_requests_preserve_nested_descendant_filters_and_positions() {
        let selector = serde_json::json!({
            "role": "button", "last": true,
            "has": {"control": "icon"},
            "hasNot": {
                "role": "alert", "index": 0,
                "within": [{"role": "group", "last": true}],
                "has": {"name": "Error"}
            },
            "within": [{
                "role": "row", "name": "Personal Account", "last": true,
                "has": {"name": "Account"}, "hasNot": {"role": "alert"}
            }]
        });
        let mut value = serde_json::json!({
            "name": "app", "selector": selector, "action": "activate"
        });
        let action: SemanticActionRequest = serde_json::from_value(value.clone()).unwrap();
        value.as_object_mut().unwrap().remove("action");
        let read: QuerySemanticRequest = serde_json::from_value(value.clone()).unwrap();
        value["state"] = "enabled".into();
        let wait: WaitSemanticRequest = serde_json::from_value(value.clone()).unwrap();
        let assertion: AssertSemanticRequest = serde_json::from_value(value.clone()).unwrap();
        value.as_object_mut().unwrap().remove("state");
        value["count"] = 1.into();
        let wait_count: WaitSemanticCountRequest = serde_json::from_value(value.clone()).unwrap();
        let assert_count: AssertSemanticCountRequest = serde_json::from_value(value).unwrap();
        for request in [
            serde_json::to_value(&action).unwrap(),
            serde_json::to_value(&read).unwrap(),
            serde_json::to_value(&wait).unwrap(),
            serde_json::to_value(&assertion).unwrap(),
            serde_json::to_value(&wait_count).unwrap(),
            serde_json::to_value(&assert_count).unwrap(),
        ] {
            assert_eq!(request["selector"], selector);
            assert!(!request.as_object().unwrap().contains_key("control"));
        }
        for parts in [
            action.params.query,
            read.params.query,
            wait.params.query,
            assertion.params.query,
            wait_count.params.query,
            assert_count.params.query,
        ] {
            let query =
                session::conditions::SemanticQuery::from_parts(parts.control, parts.selector)
                    .unwrap();
            let session::conditions::SemanticQuery::Selector(actual) = query else {
                panic!("expected semantic selector");
            };
            assert_eq!(serde_json::to_value(actual).unwrap(), selector);
        }
    }

    #[test]
    fn semantic_requests_reject_malformed_descendant_filters() {
        for selector in [
            serde_json::json!({"role": "row", "last": null}),
            serde_json::json!({"role": "row", "last": 1}),
            serde_json::json!({"role": "row", "has": null}),
            serde_json::json!({"role": "row", "hasNot": null}),
            serde_json::json!({"role": "row", "has": []}),
            serde_json::json!({"role": "row", "has": ["save"]}),
            serde_json::json!({"role": "row", "within": [["profile"]]}),
            serde_json::json!({"role": "row", "hasNot": "alert"}),
            serde_json::json!({"role": "row", "has": {"name": null}}),
            serde_json::json!({"role": "row", "hasNot": {"role": "alert", "unknown": true}}),
            serde_json::json!({"role": "row", "within": [{"role": "group", "has": null}]}),
            serde_json::json!({"role": "row", "within": [{"role": "group", "hasNot": {"control": null}}]}),
        ] {
            let value = serde_json::json!({"name": "app", "selector": selector});
            assert!(serde_json::from_value::<QuerySemanticRequest>(value.clone()).is_err());
            let mut action = value.clone();
            action["action"] = "activate".into();
            assert!(serde_json::from_value::<SemanticActionRequest>(action).is_err());
            let mut condition = value.clone();
            condition["state"] = "enabled".into();
            assert!(serde_json::from_value::<WaitSemanticRequest>(condition.clone()).is_err());
            assert!(serde_json::from_value::<AssertSemanticRequest>(condition).is_err());
            let mut count = value;
            count["count"] = 0.into();
            assert!(serde_json::from_value::<WaitSemanticCountRequest>(count.clone()).is_err());
            assert!(serde_json::from_value::<AssertSemanticCountRequest>(count).is_err());
        }
    }

    #[test]
    fn semantic_collection_requests_enforce_read_only_parameters() {
        for target in [
            serde_json::json!({"control": "submit"}),
            serde_json::json!({"selector": {"role": "button", "index": 0}}),
            serde_json::json!({
                "selector": {
                    "name": "Delete", "index": 4_294_967_295_u64,
                    "within": [{"role": "row", "index": 1}]
                }
            }),
        ] {
            let mut value = serde_json::json!({"name": "app"});
            value
                .as_object_mut()
                .unwrap()
                .extend(target.as_object().unwrap().clone());
            let request: QuerySemanticRequest = serde_json::from_value(value).unwrap();
            assert!(!request.params.count_only);
            assert_eq!(request.params.deadline_ms, 1000);
            session::conditions::SemanticQuery::from_parts(
                request.params.query.control,
                request.params.query.selector,
            )
            .unwrap();
        }
        let request: QuerySemanticRequest = serde_json::from_value(serde_json::json!({
            "name": "app", "control": "submit", "countOnly": true,
            "window": "editor", "deadlineMs": 1
        }))
        .unwrap();
        assert!(request.params.count_only);
        assert_eq!(request.window.as_deref(), Some("editor"));
        assert_eq!(request.params.deadline_ms, 1);
        for (field, value) in [
            ("control", serde_json::Value::Null),
            ("selector", serde_json::Value::Null),
            ("countOnly", serde_json::Value::Null),
            ("countOnly", serde_json::json!("true")),
            ("element", serde_json::json!(7)),
            ("state", serde_json::json!("enabled")),
            ("timeoutMs", serde_json::json!(1000)),
            ("count_only", serde_json::json!(true)),
        ] {
            let mut request = serde_json::json!({"name": "app", "control": "submit"});
            request[field] = value;
            assert!(
                serde_json::from_value::<QuerySemanticRequest>(request).is_err(),
                "{field}"
            );
        }
        for index in [
            serde_json::Value::Null,
            serde_json::json!(-1),
            serde_json::json!(4_294_967_296_u64),
            serde_json::json!(1.5),
        ] {
            for selector in [
                serde_json::json!({"role": "button", "index": index}),
                serde_json::json!({"role": "button", "within": [{"role": "row", "index": index}]}),
            ] {
                assert!(
                    serde_json::from_value::<QuerySemanticRequest>(
                        serde_json::json!({"name": "app", "selector": selector})
                    )
                    .is_err()
                );
            }
        }
    }

    #[test]
    fn semantic_count_requests_require_unsigned_counts_and_exact_options() {
        for waiting in [false, true] {
            for count in [0, 4_294_967_295_u64] {
                let value = serde_json::json!({
                    "name": "app", "selector": {"role": "row", "index": 2}, "count": count,
                    "window": "editor"
                });
                let (query, actual_count, window) = if waiting {
                    let request: WaitSemanticCountRequest = serde_json::from_value(value).unwrap();
                    assert_eq!(request.params.timeout_ms, 5000);
                    (request.params.query, request.params.count, request.window)
                } else {
                    let request: AssertSemanticCountRequest =
                        serde_json::from_value(value).unwrap();
                    assert_eq!(request.params.deadline_ms, 1000);
                    (request.params.query, request.params.count, request.window)
                };
                assert_eq!(u64::from(actual_count), count);
                assert_eq!(window.as_deref(), Some("editor"));
                session::conditions::SemanticQuery::from_parts(query.control, query.selector)
                    .unwrap();
            }
            let wrong_limit = if waiting { "deadlineMs" } else { "timeoutMs" };
            for (field, value) in [
                ("count", serde_json::Value::Null),
                ("count", serde_json::json!(-1)),
                ("count", serde_json::json!(4_294_967_296_u64)),
                ("count", serde_json::json!(1.5)),
                ("count", serde_json::json!("3")),
                ("control", serde_json::Value::Null),
                ("selector", serde_json::Value::Null),
                ("element", serde_json::json!(7)),
                ("state", serde_json::json!("enabled")),
                ("countOnly", serde_json::json!(true)),
                ("timeout", serde_json::json!(1000)),
                (wrong_limit, serde_json::json!(1000)),
            ] {
                let mut request = serde_json::json!({"name": "app", "control": "rows", "count": 3});
                request[field] = value;
                let invalid = if waiting {
                    serde_json::from_value::<WaitSemanticCountRequest>(request).is_err()
                } else {
                    serde_json::from_value::<AssertSemanticCountRequest>(request).is_err()
                };
                assert!(invalid, "{field}");
            }
            let missing_count = serde_json::json!({"name": "app", "control": "rows"});
            if waiting {
                assert!(serde_json::from_value::<WaitSemanticCountRequest>(missing_count).is_err());
            } else {
                assert!(
                    serde_json::from_value::<AssertSemanticCountRequest>(missing_count).is_err()
                );
            }
        }
    }

    #[test]
    fn publishes_required_count_and_count_only_receipts() {
        for (name, limit, default) in [
            ("wait_semantic_count", "timeoutMs", 5000),
            ("assert_semantic_count", "deadlineMs", 1000),
        ] {
            let tool = semantic_operation(name);
            let schema = &tool["inputSchema"];
            let required = schema["required"].as_array().unwrap();
            assert!(required.iter().any(|value| value == "name"));
            assert!(required.iter().any(|value| value == "count"));
            let properties = &schema["properties"];
            assert_eq!(properties["count"]["type"], "integer");
            assert_eq!(properties["count"]["minimum"], 0);
            assert_eq!(properties["count"]["maximum"], 4_294_967_295_u64);
            assert_eq!(properties[limit]["default"], default);
            assert_eq!(properties[limit]["minimum"], 1);
            assert_eq!(properties[limit]["maximum"], 30_000);
            for field in ["element", "state", "countOnly"] {
                assert!(properties.get(field).is_none());
            }
            let output = &tool["outputSchema"];
            let properties = output["properties"].as_object().unwrap();
            assert_eq!(properties.len(), 2);
            assert!(properties.contains_key("pane"));
            assert!(properties.contains_key("count"));
        }
    }

    #[test]
    fn semantic_requests_accept_direct_selectors_and_reject_null_queries() {
        let action: SemanticActionRequest = serde_json::from_value(serde_json::json!({
            "name": "app",
            "action": "activate",
            "selector": {
                "role": "button", "name": "Save Changes",
                "within": [{"role": "dialog", "name": "Profile"}]
            }
        }))
        .unwrap();
        session::conditions::SemanticQuery::from_parts(
            action.params.query.control,
            action.params.query.selector,
        )
        .unwrap();
        for waiting in [false, true] {
            let value = serde_json::json!({
                "name": "app", "state": "enabled", "selector": {"name": "Save Changes"}
            });
            let query = if waiting {
                serde_json::from_value::<WaitSemanticRequest>(value)
                    .unwrap()
                    .params
                    .query
            } else {
                serde_json::from_value::<AssertSemanticRequest>(value)
                    .unwrap()
                    .params
                    .query
            };
            session::conditions::SemanticQuery::from_parts(query.control, query.selector).unwrap();
        }

        for field in ["control", "selector"] {
            let mut value = serde_json::json!({"name": "app", "action": "activate"});
            value[field] = serde_json::Value::Null;
            assert!(serde_json::from_value::<SemanticActionRequest>(value).is_err());
            for waiting in [false, true] {
                let mut value = serde_json::json!({"name": "app", "state": "enabled"});
                value[field] = serde_json::Value::Null;
                if waiting {
                    assert!(serde_json::from_value::<WaitSemanticRequest>(value).is_err());
                } else {
                    assert!(serde_json::from_value::<AssertSemanticRequest>(value).is_err());
                }
            }
        }
    }

    #[tokio::test]
    async fn semantic_handlers_reject_mixed_or_missing_queries_before_transport() {
        for query in [
            serde_json::json!({}),
            serde_json::json!({"control": "submit", "selector": {"role": "button"}}),
        ] {
            let mut value = serde_json::json!({"name": "unused-session", "action": "activate"});
            value
                .as_object_mut()
                .unwrap()
                .extend(query.as_object().unwrap().clone());
            let request = serde_json::from_value(value).unwrap();
            let error = Terma::default()
                .semantic_action(request)
                .await
                .expect_err("invalid action target");
            assert!(
                error.contains("control") && error.contains("selector"),
                "{error}"
            );

            let mut value = serde_json::json!({"name": "unused-session"});
            value
                .as_object_mut()
                .unwrap()
                .extend(query.as_object().unwrap().clone());
            let request = serde_json::from_value(value).unwrap();
            let error = Terma::default()
                .query_semantic(request)
                .await
                .expect_err("invalid collection target");
            assert!(
                error.contains("control") && error.contains("selector"),
                "{error}"
            );

            let mut value = serde_json::json!({"name": "unused-session", "state": "enabled"});
            value
                .as_object_mut()
                .unwrap()
                .extend(query.as_object().unwrap().clone());
            let request = serde_json::from_value(value).unwrap();
            let error = Terma::default()
                .assert_semantic(request)
                .await
                .expect_err("invalid assertion target");
            assert!(
                error.contains("control") && error.contains("selector"),
                "{error}"
            );

            let mut value = serde_json::json!({"name": "unused-session", "count": 0});
            value
                .as_object_mut()
                .unwrap()
                .extend(query.as_object().unwrap().clone());
            let request = serde_json::from_value(value).unwrap();
            let error = Terma::default()
                .assert_semantic_count(request)
                .await
                .expect_err("invalid count assertion target");
            assert!(
                error.contains("control") && error.contains("selector"),
                "{error}"
            );
        }
    }

    #[tokio::test]
    async fn semantic_collection_reads_reject_invalid_deadlines_and_targets() {
        for deadline in [0, 30_001] {
            let request = serde_json::from_value(serde_json::json!({
                "name": "unused-session", "control": "submit", "deadlineMs": deadline
            }))
            .unwrap();
            let error = Terma::default()
                .query_semantic(request)
                .await
                .expect_err("invalid collection deadline");
            assert_eq!(error, "deadlineMs must be between 1 and 30000");
        }
        let request = serde_json::from_value(serde_json::json!({
            "name": "unused-session", "control": "submit", "window": "editor", "pane": 3
        }))
        .unwrap();
        let error = Terma::default()
            .query_semantic(request)
            .await
            .expect_err("conflicting pane and window");
        assert_eq!(
            error,
            "window and pane cannot be combined; pane ids are already globally stable"
        );
        let request = serde_json::from_value(serde_json::json!({
            "name": "unused-session",
            "selector": {"role": "button", "within": [{"control": "profile", "index": 0}]}
        }))
        .unwrap();
        let error = Terma::default()
            .query_semantic(request)
            .await
            .expect_err("indexed exact-ID scope");
        assert!(error.contains("control scope"), "{error}");
    }

    #[tokio::test]
    async fn semantic_count_assertions_reject_invalid_deadlines_and_targets() {
        for deadline in [0, 30_001] {
            let request = serde_json::from_value(serde_json::json!({
                "name": "unused-session", "control": "rows", "count": 0, "deadlineMs": deadline
            }))
            .unwrap();
            let error = Terma::default()
                .assert_semantic_count(request)
                .await
                .expect_err("invalid count deadline");
            assert_eq!(error, "deadlineMs must be between 1 and 30000");
        }
        let request = serde_json::from_value(serde_json::json!({
            "name": "unused-session", "control": "rows", "count": 0,
            "window": "editor", "pane": 3
        }))
        .unwrap();
        let error = Terma::default()
            .assert_semantic_count(request)
            .await
            .expect_err("conflicting pane and window");
        assert_eq!(
            error,
            "window and pane cannot be combined; pane ids are already globally stable"
        );
    }
}
