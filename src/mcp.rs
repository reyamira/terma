//! MCP tools for discovering and controlling named Terma sessions.

use std::pin::Pin;
use std::sync::LazyLock;
use std::task::{Context as TaskContext, Poll};

use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    handler::server::router::tool::{ToolRoute, ToolRouter},
    model::{
        CallToolResult, CancelTaskParams, ContentBlock, CustomRequest, CustomResult, GetTaskParams,
        GetTaskResult, Implementation, InitializeRequestParams, InitializeResult,
        ServerCapabilities, ServerConfig, Tool, ToolAnnotations, UpdateTaskParams,
    },
    service::RequestContext,
    transport::stdio,
};
use serde_json::Value;
use tokio::io::{AsyncRead, ReadBuf, Stdin};
use tokio_util::sync::CancellationToken;

use crate::operations::{self, NamedSessionsContract};
use operation_contract::Surface;

mod artifacts;
mod dispatch;
mod events;
mod semantic;
mod tasks;
mod video;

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
    fn tool_router() -> &'static ToolRouter<Self> {
        // Only immutable schemas and handlers are shared. Event handles and cancellation
        // tokens stay on the individual server instance in the request context.
        static ROUTER: LazyLock<ToolRouter<Terma>> = LazyLock::new(|| {
            let mut router = ToolRouter::new();
            let Value::Array(operations) = operations::registry().operations(Surface::Mcp) else {
                unreachable!("the registry returns an array of operations");
            };
            for mut operation in operations {
                let read_only = operation["readOnly"].as_bool().expect("read-only policy");
                // MCP outputSchema describes structured content, not text receipts.
                if operation["outputSchema"]["type"] == "string" {
                    operation.as_object_mut().unwrap().remove("outputSchema");
                }
                let mut tool: Tool = serde_json::from_value(operation).expect("named tool schema");
                tool.annotations = Some(ToolAnnotations::new().read_only(read_only));
                router.add_route(ToolRoute::<Terma>::new_dyn(tool, |ctx| {
                    Box::pin(async move {
                        let arguments = Value::Object(ctx.arguments.unwrap_or_default());
                        let result = match NamedSessionsContract::prepare(
                            Surface::Mcp,
                            &ctx.name,
                            arguments,
                        ) {
                            Ok(request) => ctx.service.dispatch(request, ctx.request_context).await,
                            Err(error) => Err(format!("{}: {error}", ctx.name)),
                        };
                        Ok(result.unwrap_or_else(|message| {
                            CallToolResult::error(vec![ContentBlock::text(message)]).into()
                        }))
                    })
                }));
            }
            router
        });
        &ROUTER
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
    fn default_server_exposes_the_named_operation_contract() {
        let server = Terma::default();
        let mut names = std::collections::BTreeSet::new();
        for op in operations::registry()
            .operations(Surface::Mcp)
            .as_array()
            .unwrap()
        {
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
            assert_eq!(
                tool.annotations.as_ref().unwrap().read_only_hint,
                op["readOnly"].as_bool()
            );
            if let Some(output) = &tool.output_schema {
                assert_eq!(
                    serde_json::to_value(output).unwrap(),
                    op["outputSchema"],
                    "{name}"
                );
                assert_eq!(output["type"], "object", "{name}");
            } else {
                assert_eq!(op["outputSchema"]["type"], "string", "{name}");
            }
        }
        assert_eq!(names.len(), server.router.list_all().len());
    }

    #[test]
    fn cli_shorthand_and_tool_arguments_select_the_same_operation() {
        use serde_json::json;
        let contracts = operations::registry();
        for (command, tool, args, canonical) in [
            (
                "show",
                "get_screen",
                json!({"action":"screen","name":"dev"}),
                json!({"name":"dev"}),
            ),
            (
                "show",
                "get_semantic_snapshot",
                json!({"action":"semantic","name":"dev","deadline-ms":250}),
                json!({"name":"dev","deadlineMs":250}),
            ),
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

    #[test]
    fn rejects_conflicting_mouse_targets() {
        let request: operations::MouseRequest = serde_json::from_value(serde_json::json!({
            "name": "mouse-target-conflict",
            "window": "tests",
            "pane": 3,
            "gesture": {"type": "move", "x": 0, "y": 0}
        }))
        .unwrap();
        let error = request.run().unwrap_err().to_string();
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
        let event = &schema["properties"]["event"]["properties"];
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
        let event = &schema["properties"]["event"];
        assert!(
            operation_contract::SchemaValidator::new(event)
                .unwrap()
                .is_valid(&Value::Null)
        );
        assert_eq!(
            serde_json::to_value(operations::events::NextEvent { event: None }).unwrap(),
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
    }
}
