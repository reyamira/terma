//! Operations on named daemons. The CLI calls the typed implementations directly;
//! MCP prepares and dispatches the same requests through the projected contract.

use operation_contract::{ContractError, Exposure, Registry, Surface};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tarpc::{context::Context, server::Serve};
use ts_rs::TS;

use crate::lifecycle::{List, Restart, SessionDetails, SessionList, Start, Target};
use terminal::{
    InteractRequest, LogOutput, Logs, Resize, Screen, ScreenRequest, SendRequest, Wait,
};

pub mod terminal;

// Only a server configured for process launch installs these extra routes.
pub(crate) fn launch_surface() -> Surface {
    Surface::Named("mcp-launch".into())
}

fn project(name: &str, definition: &Value, surface: Surface) -> Vec<Exposure> {
    let mut cli = Exposure::new(
        Surface::Cli,
        definition["tool"].as_str().expect("CLI command"),
    );
    let fields = &definition["inputSchema"]["properties"];
    for (external, canonical) in [
        ("cell-width", "cellWidth"),
        ("cell-height", "cellHeight"),
        ("max-bytes", "maxBytes"),
        ("record-pointer", "recordPointer"),
        ("pace-ms", "paceMs"),
        ("wait-for", "waitFor"),
        ("timeout", "timeoutMs"),
    ] {
        if fields.get(canonical).is_some() {
            cli = cli.rename(external, canonical);
        }
    }
    vec![cli, Exposure::new(surface, name)]
}

fn standard(name: &str, definition: &Value) -> Vec<Exposure> {
    project(name, definition, Surface::Mcp)
}

fn launch(name: &str, definition: &Value) -> Vec<Exposure> {
    project(name, definition, launch_surface())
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
    #[operation(exposures = launch, tool = "start")]
    async fn start_session(request: Start) -> Result<SessionDetails, Failure>;
    /// Stop and relaunch a direct session. Omitted settings are retained. Requires authorization to replace the process.
    #[operation(exposures = launch, tool = "restart")]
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

pub(crate) fn dispatch(surface: Surface, name: &str, arguments: Value) -> Result<Value, String> {
    let request = NamedSessionsContract::prepare(surface, name, arguments)
        .map_err(|error| error.to_string())?;
    let response =
        futures_executor::block_on(Local.serve().serve(tarpc::context::current(), request))
            .map_err(|error| error.to_string())?;
    NamedSessionsContract::into_result(response)
        .map(|value| value.0)
        .map_err(|error| error.0)
}
