//! Operations on named daemons. The CLI calls the typed implementations directly;
//! MCP prepares and dispatches the same requests through the projected contract.

use std::sync::LazyLock;

use operation_contract::{ContractError, Exposure, Operation, Registry, Surface};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tarpc::{context::Context, server::Serve};
use ts_rs::TS;

use crate::lifecycle::{List, Restart, SessionDetails, SessionList, Start, Target};
use terminal::{
    InteractRequest, LogOutput, Logs, Resize, Screen, ScreenRequest, SendRequest, Wait,
};

pub mod events;
pub mod recording;
pub mod semantic;
pub mod terminal;
pub mod workspace;

fn cli_projection(command: &str, definition: &Value) -> Exposure {
    let mut cli = Exposure::new(Surface::Cli, command);
    let fields = &definition["inputSchema"]["properties"];
    for (external, canonical) in [
        ("cell-width", "cellWidth"),
        ("cell-height", "cellHeight"),
        ("max-bytes", "maxBytes"),
        ("record-pointer", "recordPointer"),
        ("pace-ms", "paceMs"),
        ("wait-for", "waitFor"),
        ("timeout", "timeoutMs"),
        ("count-only", "countOnly"),
        ("deadline-ms", "deadlineMs"),
        ("new_name", "newName"),
        ("change", "changes"),
        ("out", "path"),
        ("pixel-ratio", "pixelRatio"),
        ("tail-ms", "tailMs"),
    ] {
        if fields.get(canonical).is_some() {
            cli = cli.rename(external, canonical);
        }
    }
    cli
}

fn standard(name: &str, definition: &Value) -> Vec<Exposure> {
    vec![
        cli_projection(
            definition["tool"].as_str().expect("CLI command"),
            definition,
        ),
        Exposure::new(Surface::Mcp, name),
    ]
}

#[derive(Debug, Deserialize, Serialize, JsonSchema, TS)]
struct Failure(String);

impl From<ContractError> for Failure {
    fn from(error: ContractError) -> Self {
        Self(error.to_string())
    }
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Self(format!("{error:#}"))
    }
}

#[operation_contract::service]
trait NamedSessions {
    /// Start a detached named terminal using an explicit argument array. Wait for visible readiness separately.
    #[operation(exposures = standard, tool = "start")]
    async fn start_session(request: Start) -> Result<SessionDetails, Failure>;
    /// Stop and relaunch a direct session. Omitted settings are retained. Requires authorization to replace the process.
    #[operation(exposures = standard, tool = "restart")]
    async fn restart_session(request: Restart) -> Result<SessionDetails, Failure>;
    /// Get structured status and launch details for a named terminal session.
    #[operation(exposures = standard, tool = "status")]
    async fn get_session_status(request: Target) -> Result<SessionDetails, Failure>;
    /// List running local Terma sessions. Set all to include exited and unavailable sessions.
    #[operation(exposures = standard, tool = "list")]
    async fn list_sessions(request: List) -> Result<SessionList, Failure>;
    /// Stop a named terminal session and its child process.
    #[operation(exposures = standard, tool = "stop")]
    async fn stop_session(request: Target) -> Result<String, Failure>;
    /// Read the current visible screen of a named terminal session.
    #[operation(exposures = standard, tool = "show")]
    async fn get_screen(request: ScreenRequest) -> Result<Screen, Failure>;
    /// Send typed text, keys, controls, or exact bytes to a named terminal session.
    #[operation(exposures = standard, tool = "send")]
    async fn send_input(request: SendRequest) -> Result<String, Failure>;
    /// Send input, optionally wait for visible text, and return the resulting screen.
    #[operation(exposures = standard, tool = "interact")]
    async fn interact(request: InteractRequest) -> Result<Screen, Failure>;
    /// Wait for visible text without sending input. Use get_screen afterwards to inspect the result.
    #[operation(exposures = standard, tool = "wait")]
    async fn wait_for_text(request: Wait) -> Result<String, Failure>;
    /// Read retained scrolling output, not the current screen. Set ansi to return exact bytes as Base64 instead of text.
    #[operation(exposures = standard, tool = "logs")]
    async fn get_logs(request: Logs) -> Result<LogOutput, Failure>;
    /// Resize a named detached session. Workspaces follow their current human attachment.
    #[operation(exposures = standard, tool = "resize")]
    async fn resize_session(request: Resize) -> Result<String, Failure>;
}

struct Local;

impl NamedSessions for Local {
    async fn start_session(self, ctx: Context, request: Start) -> Result<SessionDetails, Failure> {
        self.get_session_status(
            ctx,
            Target {
                name: request.run()?,
            },
        )
        .await
    }

    async fn restart_session(
        self,
        ctx: Context,
        request: Restart,
    ) -> Result<SessionDetails, Failure> {
        self.get_session_status(
            ctx,
            Target {
                name: request.run()?,
            },
        )
        .await
    }

    async fn get_session_status(
        self,
        _: Context,
        request: Target,
    ) -> Result<SessionDetails, Failure> {
        Ok(request.details()?)
    }

    async fn list_sessions(self, _: Context, request: List) -> Result<SessionList, Failure> {
        Ok(request.summary()?)
    }

    async fn stop_session(self, _: Context, request: Target) -> Result<String, Failure> {
        request.stop()?;
        Ok(format!("stopped {}", request.name))
    }

    async fn get_screen(self, _: Context, request: ScreenRequest) -> Result<Screen, Failure> {
        Ok(request.run()?)
    }

    async fn send_input(self, _: Context, request: SendRequest) -> Result<String, Failure> {
        Ok(request.run()?)
    }

    async fn interact(self, _: Context, request: InteractRequest) -> Result<Screen, Failure> {
        Ok(request.run()?)
    }

    async fn wait_for_text(self, _: Context, request: Wait) -> Result<String, Failure> {
        request.run()?;
        Ok("matched visible text".into())
    }

    async fn get_logs(self, _: Context, request: Logs) -> Result<LogOutput, Failure> {
        Ok(request.run()?)
    }

    async fn resize_session(self, _: Context, request: Resize) -> Result<String, Failure> {
        request.run()?;
        Ok(format!(
            "resized {} to {}x{}",
            request.name, request.cols, request.rows
        ))
    }
}

pub fn registry() -> &'static Registry {
    NamedSessionsContract::registry()
}

/// Contracts for the typed adapters, including connection-bound waits, streams and tasks.
/// The CLI surface describes parsed inputs, after grid and selector shorthand expansion.
pub fn interactive_registry() -> &'static Registry {
    static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
        let tools = crate::mcp::Terma::interactive_routes().list_all();
        Registry::new(tools.into_iter().map(interactive_operation).collect())
            .expect("invalid interactive operation contract")
    });
    &REGISTRY
}

fn interactive_operation(tool: rmcp::model::Tool) -> Operation {
    let name = tool.name.as_ref();
    let (command, read_only) = match name {
        "list_panes" => ("panes", true),
        "list_windows" => ("windows", true),
        "get_workspace_context" => ("current", true),
        "set_workspace_tab_position" => ("tab-position", false),
        "move_workspace_window" => ("move-window", false),
        "create_workspace_window" => ("new-window", false),
        "select_workspace_window" => ("select-window", false),
        "rename_workspace_window" => ("rename-window", false),
        "close_workspace_window" => ("close-window", false),
        "set_workspace_layout" => ("layout", false),
        "focus_workspace_pane" => ("focus", false),
        "close_workspace_pane" => ("close-pane", false),
        "move_workspace_pane" => ("move-pane", false),
        "resize_workspace_pane" => ("resize-pane", false),
        "toggle_workspace_zoom" => ("zoom-pane", false),
        "get_semantic_snapshot" => ("show", true),
        "semantic_action" => ("act", false),
        "query_semantic" => ("query-semantic", true),
        "wait_semantic" => ("wait-semantic", true),
        "assert_semantic" => ("assert-semantic", true),
        "wait_semantic_count" => ("wait-count", true),
        "assert_semantic_count" => ("assert-count", true),
        "subscribe_events" => ("events", true),
        "mark_recording" => ("mark", false),
        "list_markers" => ("markers", true),
        "save_screen" => ("save", false),
        "export_video" => ("video", false),
        // Stream handles belong to one MCP connection. CLI events is a continuous stream.
        "next_event" | "unsubscribe_events" => return mcp_only(tool),
        // CLI click and drag take positional coordinates, not a gesture object.
        "mouse" => return mcp_only(tool),
        _ => panic!("missing CLI projection for {name}"),
    };
    let mut definition = json!({
        "name": name, "description": tool.description, "inputSchema": tool.input_schema,
        "readOnly": read_only,
    });
    definition["tool"] = json!(command);
    let exposures = standard(name, &definition);
    Operation::new(name, name, definition, output_schema(&tool), exposures)
}

fn mcp_only(tool: rmcp::model::Tool) -> Operation {
    let name = tool.name.as_ref();
    Operation::new(
        name,
        name,
        json!({"name": name, "description": tool.description, "inputSchema": tool.input_schema}),
        output_schema(&tool),
        vec![Exposure::new(Surface::Mcp, name)],
    )
}

fn output_schema(tool: &rmcp::model::Tool) -> Value {
    tool.output_schema
        .as_ref()
        .map_or_else(|| json!({"type": "string"}), |s| json!(s))
}

pub(crate) fn dispatch(name: &str, arguments: Value) -> Result<Value, String> {
    let request = NamedSessionsContract::prepare(Surface::Mcp, name, arguments)
        .map_err(|error| error.to_string())?;
    let response =
        futures_executor::block_on(Local.serve().serve(tarpc::context::current(), request))
            .map_err(|error| error.to_string())?;
    NamedSessionsContract::into_result(response)
        .map(|value| value.0)
        .map_err(|error| error.0)
}
