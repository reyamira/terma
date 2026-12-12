//! MCP tools for discovering and controlling named Terma sessions.

use std::pin::Pin;
use std::sync::LazyLock;
use std::task::{Context as TaskContext, Poll};

use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    handler::server::router::tool::{ToolRoute, ToolRouter},
    handler::server::wrapper::Parameters,
    model::{
        CallToolResult, CancelTaskParams, ContentBlock, CustomRequest, CustomResult, GetTaskParams,
        GetTaskResult, Implementation, InitializeRequestParams, InitializeResult,
        ServerCapabilities, ServerConfig, Tool, UpdateTaskParams,
    },
    schemars,
    service::RequestContext,
    tool, tool_router,
    transport::stdio,
};
use serde::Deserialize;
use serde_json::Value;
use tokio::io::{AsyncRead, ReadBuf, Stdin};
use tokio_util::sync::CancellationToken;

use crate::operations::terminal::default_timeout_ms;
use crate::{operations, session};
use operation_contract::Surface;

mod artifacts;
mod events;
mod semantic;
mod tasks;
mod video;
mod workspace;

#[doc(hidden)]
pub use tasks::run_video_task;

use events::EventSubscriptions;

#[derive(Clone)]
pub struct Terma {
    events: EventSubscriptions,
    router: &'static ToolRouter<Self>,
}

impl Default for Terma {
    fn default() -> Self {
        Self {
            events: EventSubscriptions::default(),
            router: Self::tool_router(),
        }
    }
}

impl Terma {
    pub(crate) fn interactive_routes() -> &'static ToolRouter<Self> {
        static ROUTES: LazyLock<ToolRouter<Terma>> = LazyLock::new(|| {
            Terma::workspace_router()
                + Terma::semantic_router()
                + Terma::events_router()
                + Terma::artifacts_router()
                + Terma::mouse_router()
        });
        &ROUTES
    }

    fn tool_router() -> &'static ToolRouter<Self> {
        // Only immutable schemas and handlers are shared. Event handles and cancellation
        // tokens stay on the individual server instance in the request context.
        static ROUTER: LazyLock<ToolRouter<Terma>> = LazyLock::new(|| {
            let mut router = ToolRouter::new();
            register_operations(&mut router);
            let contracts = operations::interactive_registry();
            let tools: Vec<Tool> = serde_json::from_value(contracts.tools(Surface::Mcp))
                .expect("interactive tool schemas");
            for mut tool in tools {
                let route = &Terma::interactive_routes().map[&tool.name];
                tool.output_schema = route.attr.output_schema.clone();
                router.add_route(ToolRoute::new_dyn(tool, move |mut ctx| {
                    let args = Value::Object(ctx.arguments.take().unwrap_or_default());
                    let prepared = match contracts.prepare(Surface::Mcp, &ctx.name, args) {
                        Ok(call) => call,
                        Err(error) => {
                            let message = format!("{}: {error}", ctx.name);
                            return Box::pin(async move {
                                Ok(CallToolResult::error(vec![ContentBlock::text(message)]).into())
                            });
                        }
                    };
                    let Value::Object(arguments) = prepared.request else {
                        unreachable!("tool inputs are objects")
                    };
                    ctx.arguments = Some(arguments);
                    (route.call)(ctx)
                }));
            }
            router
        });
        &ROUTER
    }
}

fn register_operations(router: &mut ToolRouter<Terma>) {
    let operations = operations::registry().operations(Surface::Mcp);
    let tools: Vec<Tool> = serde_json::from_value(operations).expect("named session tool schemas");
    for mut tool in tools {
        // Plain-text receipts have no MCP structured output schema.
        if tool
            .output_schema
            .as_ref()
            .is_some_and(|schema| schema["type"] == "string")
        {
            tool.output_schema = None;
        }
        router.add_route(ToolRoute::new_dyn(tool, move |ctx| {
            Box::pin(async move {
                let arguments = serde_json::Value::Object(ctx.arguments.unwrap_or_default());
                let result = blocking(move || operations::dispatch(&ctx.name, arguments)).await;
                Ok(match result {
                    Ok(serde_json::Value::String(text)) => {
                        CallToolResult::success(vec![ContentBlock::text(text)])
                    }
                    Ok(value) => CallToolResult::structured(value),
                    Err(error) => CallToolResult::error(vec![ContentBlock::text(error)]),
                }
                .into())
            })
        }));
    }
}

type Context = RequestContext<RoleServer>;

#[rmcp::tool_handler(router = self.router)]
impl ServerHandler for Terma {
    fn get_info(&self) -> ServerConfig {
        let mut capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_tasks()
            .build();
        capabilities
            .extensions
            .get_or_insert_default()
            .insert(events::push::EXTENSION.into(), Default::default());
        ServerConfig::new(capabilities)
            .with_server_info(Implementation::new("terma", env!("CARGO_PKG_VERSION")))
    }

    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: Context,
    ) -> Result<InitializeResult, ErrorData> {
        context.peer.set_peer_info(request.clone());
        let mut info = self.negotiate_initialize(&request)?;
        // Only modern discovery advertises the per-request Events and Tasks extensions.
        info.capabilities.extensions = None;
        Ok(info)
    }

    async fn on_custom_request(
        &self,
        request: CustomRequest,
        context: Context,
    ) -> Result<CustomResult, ErrorData> {
        self.events.handle_request(request, context).await
    }

    async fn get_task(
        &self,
        request: GetTaskParams,
        context: Context,
    ) -> Result<GetTaskResult, ErrorData> {
        tasks::lookup(context, request.task_id, false)
            .await
            .map(GetTaskResult::new)
    }

    async fn update_task(
        &self,
        request: UpdateTaskParams,
        context: Context,
    ) -> Result<(), ErrorData> {
        // Exports never request input. Ignore unknown response keys per SEP-2663.
        tasks::lookup(context, request.task_id, false).await?;
        Ok(())
    }

    async fn cancel_task(
        &self,
        request: CancelTaskParams,
        context: Context,
    ) -> Result<(), ErrorData> {
        tasks::lookup(context, request.task_id, true).await?;
        Ok(())
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MouseRequest {
    name: String,
    #[serde(default)]
    #[schemars(
        description = "Optional stable workspace window name; cannot be combined with pane"
    )]
    window: Option<String>,
    #[serde(default)]
    #[schemars(description = "Optional workspace pane id; omit for the active pane")]
    pane: Option<u32>,
    #[schemars(
        description = "Mouse gesture using zero-based, target-local terminal cell coordinates"
    )]
    gesture: crate::mouse::Gesture,
}

#[tool_router(router = mouse_router)]
impl Terma {
    #[tool(
        description = "Send a click, unpressed move, or primary-button drag to a named terminal session"
    )]
    async fn mouse(&self, Parameters(request): Parameters<MouseRequest>) -> Result<String, String> {
        blocking(move || {
            let (input, pace) = request.gesture.into_input().map_err(format_error)?;
            session::mouse_to_in(&request.name, request.window, request.pane, input, pace)
                .map_err(format_error)?;
            Ok(format!("sent input to {}", request.name))
        })
        .await
    }
}

// rmcp drains in-flight responses before cancelling request tokens on EOF.
// Stop live watches immediately without cancelling unrelated work in that drain.
struct ClientInput {
    stdin: Stdin,
    disconnected: CancellationToken,
}

impl AsyncRead for ClientInput {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let remaining = buf.remaining();
        let result = Pin::new(&mut self.stdin).poll_read(cx, buf);
        if let Poll::Ready(read) = &result
            && (read.is_err() || (remaining > 0 && buf.remaining() == remaining))
        {
            self.disconnected.cancel();
        }
        result
    }
}

pub async fn serve() -> anyhow::Result<()> {
    let server = Terma::default();
    let (stdin, stdout) = stdio();
    let input = ClientInput {
        stdin,
        disconnected: server.events.disconnected.clone(),
    };
    server.serve((input, stdout)).await?.waiting().await?;
    Ok(())
}

async fn blocking<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|error| format!("terminal operation task failed: {error}"))?
}

fn format_error(error: anyhow::Error) -> String {
    format!("{error:#}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_server_exposes_both_operation_families() {
        let server = Terma::default();
        let mut names = std::collections::BTreeSet::new();
        for registry in [operations::registry(), operations::interactive_registry()] {
            for op in registry.operations(Surface::Mcp).as_array().unwrap() {
                let name = op["tool"].as_str().unwrap();
                assert!(names.insert(name.to_owned()), "duplicate tool: {name}");
                let tool = server
                    .router
                    .get(name)
                    .unwrap_or_else(|| panic!("missing {name}"));
                assert_eq!(
                    serde_json::to_value(&tool.input_schema).unwrap(),
                    op["inputSchema"],
                    "{name}"
                );
                if let Some(output) = &tool.output_schema {
                    assert_eq!(
                        serde_json::to_value(output).unwrap(),
                        op["outputSchema"],
                        "{name}"
                    );
                    assert_eq!(output["type"], "object", "{name}");
                }
            }
        }
        assert_eq!(names.len(), server.router.list_all().len());
    }

    #[test]
    fn cli_shorthand_and_tool_arguments_select_the_same_operation() {
        use serde_json::json;
        let contracts = operations::interactive_registry();
        for (command, tool, args, canonical) in [
            (
                "rename-window",
                "rename_workspace_window",
                json!({"name":"dev","window":"one","new_name":"two"}),
                json!({"name":"dev","window":"one","newName":"two"}),
            ),
            (
                "wait-count",
                "wait_semantic_count",
                json!({"name":"dev","selector":{"role":"row"},"count":2,"timeout":250}),
                json!({"name":"dev","selector":{"role":"row"},"count":2,"timeoutMs":250}),
            ),
            (
                "events",
                "subscribe_events",
                json!({"name":"dev","semantic":true,"change":[]}),
                json!({"name":"dev","semantic":true,"changes":[]}),
            ),
            (
                "video",
                "export_video",
                json!({"input":"demo.terma","out":"demo.mp4","tail-ms":10}),
                json!({"input":"demo.terma","path":"demo.mp4","tailMs":10}),
            ),
        ] {
            let cli = contracts.prepare(Surface::Cli, command, args).unwrap();
            let mcp = contracts.prepare(Surface::Mcp, tool, canonical).unwrap();
            assert_eq!(cli.operation, mcp.operation);
            assert_eq!(cli.request, mcp.request);
        }
    }

    #[tokio::test]
    async fn rejects_conflicting_mouse_targets() {
        let request = serde_json::from_value(serde_json::json!({
            "name": "mouse-target-conflict",
            "window": "tests",
            "pane": 3,
            "gesture": {"type": "move", "x": 0, "y": 0}
        }))
        .unwrap();
        let error = Terma::default()
            .mouse(Parameters(request))
            .await
            .unwrap_err();
        assert_eq!(
            error,
            "window and pane cannot be combined; pane ids are already globally stable"
        );
    }

    #[test]
    fn publishes_targeted_mouse_gestures() {
        let tools = Terma::tool_router().list_all();
        let mouse = tools
            .iter()
            .find(|tool| tool.name.as_ref() == "mouse")
            .unwrap();
        let schema = serde_json::to_value(&mouse.input_schema).unwrap();
        let properties = schema["properties"].as_object().unwrap();
        assert_eq!(properties.len(), 4);
        for field in ["gesture", "name", "pane", "window"] {
            assert!(properties.contains_key(field), "missing mouse {field}");
        }
        let required = schema["required"].as_array().unwrap();
        assert_eq!(required.len(), 2);
        for field in ["gesture", "name"] {
            assert!(required.iter().any(|value| value == field));
        }

        let gesture = &properties["gesture"];
        let gesture = gesture
            .get("$ref")
            .and_then(|reference| reference.as_str())
            .map(|reference| {
                schema
                    .pointer(reference.strip_prefix('#').unwrap())
                    .unwrap()
            })
            .unwrap_or(gesture);
        let variants = gesture["oneOf"].as_array().unwrap();
        assert_eq!(variants.len(), 3);
        for gesture_type in ["click", "move", "drag"] {
            assert!(
                variants
                    .iter()
                    .any(|variant| { variant["properties"]["type"]["const"] == gesture_type })
            );
        }
    }

    #[test]
    fn publishes_event_subscription_schemas() {
        let tools = Terma::tool_router().list_all();
        let subscribe = tools
            .iter()
            .find(|tool| tool.name.as_ref() == "subscribe_events")
            .unwrap();
        let schema = serde_json::to_value(&subscribe.input_schema).unwrap();
        let properties = schema["properties"].as_object().unwrap();
        for field in ["name", "window", "pane", "semantic", "changes", "control"] {
            assert!(properties.contains_key(field), "missing subscribe {field}");
        }
        assert_eq!(schema["required"], serde_json::json!(["name"]));
        let schema = serde_json::to_value(subscribe.output_schema.as_ref().unwrap()).unwrap();
        assert!(schema["properties"].get("subscription").is_some());
        assert!(schema["properties"].get("event").is_some());
        let event = &schema["$defs"]["Event"]["properties"];
        for field in ["seq", "kind", "pane", "window", "cols", "rows", "changes"] {
            assert!(event.get(field).is_some(), "missing event {field}");
        }

        let next = tools
            .iter()
            .find(|tool| tool.name.as_ref() == "next_event")
            .unwrap();
        let schema = serde_json::to_value(&next.input_schema).unwrap();
        assert_eq!(schema["required"], serde_json::json!(["subscription"]));
        assert_eq!(schema["properties"]["timeoutMs"]["default"], 5_000);
        assert_eq!(schema["properties"]["timeoutMs"]["maximum"], 30_000);
        let schema = serde_json::to_value(next.output_schema.as_ref().unwrap()).unwrap();
        let variants = schema["properties"]["event"]["anyOf"].as_array().unwrap();
        assert!(variants.iter().any(|variant| variant["type"] == "null"));
        assert_eq!(
            serde_json::to_value(events::NextEvent { event: None }).unwrap(),
            serde_json::json!({"event": null})
        );

        let unsubscribe = tools
            .iter()
            .find(|tool| tool.name.as_ref() == "unsubscribe_events")
            .unwrap();
        let schema = serde_json::to_value(&unsubscribe.input_schema).unwrap();
        assert_eq!(schema["required"], serde_json::json!(["subscription"]));
        assert_eq!(schema["properties"].as_object().unwrap().len(), 1);
    }

    #[test]
    fn publishes_agent_discovery_fields_in_tool_schemas() {
        let tools = Terma::tool_router().list_all();
        let list = tools
            .iter()
            .find(|tool| tool.name.as_ref() == "list_sessions")
            .unwrap();
        let status = tools
            .iter()
            .find(|tool| tool.name.as_ref() == "get_session_status")
            .unwrap();
        let panes = tools
            .iter()
            .find(|tool| tool.name.as_ref() == "list_panes")
            .unwrap();
        let windows = tools
            .iter()
            .find(|tool| tool.name.as_ref() == "list_windows")
            .unwrap();
        let context = tools
            .iter()
            .find(|tool| tool.name.as_ref() == "get_workspace_context")
            .unwrap();
        let list_schema = serde_json::to_value(list.output_schema.as_ref().unwrap()).unwrap();
        let status_schema = serde_json::to_value(status.output_schema.as_ref().unwrap()).unwrap();
        let pane_schema = serde_json::to_value(panes.output_schema.as_ref().unwrap()).unwrap();
        let window_schema = serde_json::to_value(windows.output_schema.as_ref().unwrap()).unwrap();
        let context_schema = serde_json::to_value(context.output_schema.as_ref().unwrap()).unwrap();

        let summary_properties = &list_schema["properties"]["sessions"]["items"]["properties"];
        assert!(summary_properties.get("command").is_some());
        assert!(summary_properties.get("cwd").is_some());

        let properties = &status_schema["properties"];
        for field in [
            "name",
            "state",
            "exit",
            "command",
            "cwd",
            "cols",
            "rows",
            "cellWidth",
            "cellHeight",
            "idleForMs",
            "hasVisibleContent",
            "recording",
            "recordingPath",
            "logsTruncated",
        ] {
            assert!(properties.get(field).is_some(), "missing {field}");
        }
        let properties = &pane_schema["$defs"]["PaneSummary"]["properties"];
        for field in [
            "id", "active", "visible", "state", "x", "y", "cols", "rows", "title", "command", "cwd",
        ] {
            assert!(properties.get(field).is_some(), "missing pane {field}");
        }
        let properties = &window_schema["$defs"]["WindowSummary"]["properties"];
        for field in [
            "index",
            "name",
            "active",
            "paneCount",
            "activePane",
            "zoomedPane",
            "activity",
            "activityKinds",
            "cols",
            "rows",
        ] {
            assert!(properties.get(field).is_some(), "missing window {field}");
        }
        let properties = &context_schema["properties"];
        for field in [
            "session",
            "workspace",
            "windowId",
            "window",
            "windowIndex",
            "pane",
            "windowActive",
            "paneActive",
            "tabPosition",
        ] {
            assert!(properties.get(field).is_some(), "missing context {field}");
        }
    }

    #[test]
    fn publishes_immediate_screen_reads_without_settling_controls() {
        let tools = Terma::tool_router().list_all();

        for name in ["get_screen", "interact"] {
            let tool = tools
                .iter()
                .find(|tool| tool.name.as_ref() == name)
                .unwrap();
            let schema = serde_json::to_value(&tool.input_schema).unwrap();
            for field in ["settleMs", "deadlineMs"] {
                assert!(schema["properties"].get(field).is_none());
            }
        }

        let save = tools
            .iter()
            .find(|tool| tool.name.as_ref() == "save_screen")
            .unwrap();
        let schema = serde_json::to_value(&save.input_schema).unwrap();
        assert_eq!(schema["properties"]["pixelRatio"]["default"], 2.0);
        assert!(
            schema["required"]
                .as_array()
                .unwrap()
                .contains(&"path".into())
        );

        let interact = tools
            .iter()
            .find(|tool| tool.name.as_ref() == "interact")
            .unwrap();
        let schema = serde_json::to_value(&interact.input_schema).unwrap();
        let timeout = &schema["properties"]["timeoutMs"];
        assert_eq!(timeout["default"], 5_000);
        let description = timeout["description"].as_str().unwrap();
        assert!(description.contains("omit"));
        assert!(description.contains("never send an explicit 5000"));
        assert!(
            !schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == "timeoutMs")
        );
    }
}
