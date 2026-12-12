//! Named sessions belong to the local daemon, not the caller. The JSON Lines
//! driver and its TypeScript client own embedded sessions instead.

use anyhow::{Result, ensure};
use clap::{Args, ValueEnum};
use operation_contract::{ContractError, Exposure, Registry, Surface};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use tarpc::server::Serve;
use ts_rs::TS;

use crate::{session, shot};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ValueEnum, JsonSchema, TS)]
#[serde(rename_all = "lowercase")]
pub enum HostProfile {
    /// Respond to OpenTUI startup queries and support opt-in semantic snapshots, actions and events.
    Opentui,
}

#[derive(Args, Debug, Deserialize, Serialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
struct LaunchOptions {
    /// Terminal width in cells (start default: 80).
    #[arg(long)]
    #[schemars(range(min = 1))]
    cols: Option<u16>,
    /// Terminal height in cells (start default: 24).
    #[arg(long)]
    #[schemars(range(min = 1))]
    rows: Option<u16>,
    /// Cell width in pixels (start default: 9).
    #[arg(long)]
    #[schemars(range(min = 1))]
    cell_width: Option<u16>,
    /// Cell height in pixels (start default: 18).
    #[arg(long)]
    #[schemars(range(min = 1))]
    cell_height: Option<u16>,
    /// Maximum retained raw terminal bytes (start default: 16777216).
    #[arg(long)]
    max_bytes: Option<usize>,
    /// Working directory for the command.
    #[arg(long)]
    cwd: Option<PathBuf>,
    /// Write private output and input to this recording file. Replaces existing contents.
    #[arg(long)]
    record: Option<PathBuf>,
    /// Color environment policy (start default: auto).
    #[arg(long, value_enum)]
    color: Option<shot::ColorMode>,
    /// Terminal host compatibility profile.
    #[arg(long, value_enum)]
    host: Option<HostProfile>,
}

#[derive(Args, Debug, Deserialize, Serialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Start {
    /// Unused local session name.
    name: String,
    #[command(flatten)]
    #[serde(flatten)]
    options: LaunchOptions,
    /// Record structured pointer events in a version 2 recording. Requires record.
    #[arg(long, requires = "record")]
    #[serde(default)]
    record_pointer: bool,
    /// Executable and arguments as separate strings. No implicit shell.
    #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
    #[schemars(length(min = 1))]
    command: Vec<String>,
}

#[derive(Args, Debug, Deserialize, Serialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Restart {
    /// Existing direct session, not a workspace.
    name: String,
    #[command(flatten)]
    #[serde(flatten)]
    options: LaunchOptions,
    /// Enable structured pointer recording. Requires a new or retained recording path.
    #[arg(long)]
    #[serde(default)]
    record_pointer: bool,
    /// Replacement executable and arguments. Omit to reuse the prior command.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    #[serde(default)]
    #[schemars(with = "Vec<String>", length(min = 1))]
    command: Option<Vec<String>>,
}

#[derive(Args, Debug, Deserialize, Serialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// Name of a running or inspectable exited session.
    pub name: String,
}

#[derive(Args, Debug, Deserialize, Serialize, JsonSchema, TS)]
#[serde(deny_unknown_fields)]
pub struct List {
    /// Include retained exited sessions and stale sockets.
    #[arg(long)]
    #[serde(default)]
    all: bool,
}

impl LaunchOptions {
    fn resolve(
        self,
        mut launch: session::SessionLaunch,
        record_pointer: bool,
    ) -> Result<session::SessionLaunch> {
        launch.cols = self.cols.unwrap_or(launch.cols);
        launch.rows = self.rows.unwrap_or(launch.rows);
        launch.cell_width = self.cell_width.unwrap_or(launch.cell_width);
        launch.cell_height = self.cell_height.unwrap_or(launch.cell_height);
        launch.max_bytes = self.max_bytes.unwrap_or(launch.max_bytes);
        launch.color = self.color.unwrap_or(launch.color);
        launch.opentui_host |= self.host.is_some();
        launch.cwd = self.cwd.unwrap_or(launch.cwd);
        launch.record = self.record.or(launch.record);
        launch.pointer_recording |= record_pointer;
        shot::validate_geometry(launch.rows, launch.cols)?;
        ensure!(
            launch.cell_width > 0 && launch.cell_height > 0,
            "cell dimensions must be greater than zero"
        );
        ensure!(
            !launch.pointer_recording || launch.record.is_some(),
            "pointer recording requires a .terma recording path"
        );
        ensure!(
            launch.command.first().is_some_and(|s| !s.is_empty()),
            "provide a nonempty executable"
        );
        Ok(launch)
    }
}

impl Start {
    pub fn run(self) -> Result<String> {
        let defaults = shot::Options::default();
        let launch = self.options.resolve(
            session::SessionLaunch {
                command: self.command,
                cwd: std::env::current_dir()?,
                record: None,
                cols: defaults.cols,
                rows: defaults.rows,
                cell_width: defaults.cell_width,
                cell_height: defaults.cell_height,
                max_bytes: defaults.max_bytes,
                color: defaults.color,
                opentui_host: false,
                pointer_recording: false,
            },
            self.record_pointer,
        )?;
        session::start(
            &self.name,
            &launch.command,
            Some(&launch.cwd),
            launch.record.as_deref(),
            &launch.options(),
        )?;
        Ok(self.name)
    }
}

impl Restart {
    pub fn run(self) -> Result<String> {
        session::restart_with(&self.name, |mut previous| {
            if let Some(command) = self.command {
                previous.command = command;
            }
            self.options.resolve(previous, self.record_pointer)
        })?;
        Ok(self.name)
    }
}

impl Target {
    pub fn status(&self) -> Result<session::SessionStatus> {
        session::status(&self.name)
    }

    pub fn stop(&self) -> Result<()> {
        session::stop(&self.name)
    }
}

impl List {
    pub fn run(self) -> Result<Vec<session::NamedSessionStatus>> {
        let mut entries = session::list()?;
        if !self.all {
            entries.retain(|entry| {
                entry
                    .status
                    .as_ref()
                    .is_some_and(|s| s.state == session::SessionState::Running)
            });
        }
        Ok(entries)
    }
}

// The enabled server adds this projection to the ordinary MCP routes. Default
// servers never register a handler for either process-launch operation.
pub(crate) fn launch_surface() -> Surface {
    Surface::Named("mcp-launch".into())
}

fn project(name: &str, definition: &Value, surface: Surface) -> Vec<Exposure> {
    let mut cli = Exposure::new(
        Surface::Cli,
        definition["tool"].as_str().expect("CLI command"),
    );
    if surface != Surface::Mcp {
        cli = cli
            .rename("cell-width", "cellWidth")
            .rename("cell-height", "cellHeight")
            .rename("max-bytes", "maxBytes")
            .rename("record-pointer", "recordPointer");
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
}

struct Local;

impl NamedSessions for Local {
    async fn start_session(
        self,
        ctx: tarpc::context::Context,
        request: Start,
    ) -> Result<SessionDetails, Failure> {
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
        ctx: tarpc::context::Context,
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
        _: tarpc::context::Context,
        request: Target,
    ) -> Result<SessionDetails, Failure> {
        let status = request.status()?;
        Ok(session_details(request.name, status))
    }

    async fn list_sessions(
        self,
        _: tarpc::context::Context,
        request: List,
    ) -> Result<SessionList, Failure> {
        let sessions = request
            .run()?
            .into_iter()
            .map(|entry| {
                let status = entry.status;
                SessionSummary {
                    name: entry.name,
                    state: status.as_ref().map(|value| state(value.state).to_owned()),
                    cols: status.as_ref().map(|value| value.cols),
                    rows: status.as_ref().map(|value| value.rows),
                    recording: status.as_ref().map(|value| value.recording),
                    cwd: status.as_ref().map(|value| path_string(&value.launch.cwd)),
                    command: status.map(|value| value.launch.command),
                    error: entry.error,
                    unavailable: entry.unavailable,
                }
            })
            .collect();
        Ok(SessionList { sessions })
    }

    async fn stop_session(
        self,
        _: tarpc::context::Context,
        request: Target,
    ) -> Result<String, Failure> {
        request.stop()?;
        Ok(format!("stopped {}", request.name))
    }
}

/// Named-session contracts. Embedded sessions have distinct ownership and lifetimes.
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

pub(crate) fn path_string(path: &std::path::Path) -> String {
    path.to_string_lossy().into_owned()
}

pub(crate) fn state(value: session::SessionState) -> &'static str {
    match value {
        session::SessionState::Running => "running",
        session::SessionState::Exited => "exited",
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
struct SessionSummary {
    name: String,
    state: Option<String>,
    command: Option<Vec<String>>,
    cwd: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
    recording: Option<bool>,
    error: Option<String>,
    unavailable: Option<session::UnavailableReason>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
struct SessionList {
    sessions: Vec<SessionSummary>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
struct ProcessExit {
    code: u32,
    signal: Option<String>,
    success: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
struct SessionDetails {
    name: String,
    state: String,
    exit: Option<ProcessExit>,
    command: Vec<String>,
    cwd: String,
    cols: u16,
    rows: u16,
    cell_width: u16,
    cell_height: u16,
    idle_for_ms: Option<u64>,
    has_visible_content: bool,
    recording: bool,
    recording_path: Option<String>,
    logs_truncated: bool,
}

fn session_details(name: String, status: session::SessionStatus) -> SessionDetails {
    SessionDetails {
        name,
        state: state(status.state).to_owned(),
        exit: status.exit.map(|exit| ProcessExit {
            code: exit.code,
            signal: exit.signal,
            success: exit.success,
        }),
        command: status.launch.command,
        cwd: path_string(&status.launch.cwd),
        cols: status.cols,
        rows: status.rows,
        cell_width: status.cell_width,
        cell_height: status.cell_height,
        idle_for_ms: status.idle_for_ms,
        has_visible_content: status.has_visible_content,
        recording: status.recording,
        recording_path: status.launch.record.as_deref().map(path_string),
        logs_truncated: status.logs_truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_trusted_mcp_can_prepare_named_launches() {
        use serde_json::json;

        let args = json!({"name":"demo","command":["printf","%s","--literal"]});
        for tool in ["start_session", "restart_session"] {
            for surface in [Surface::Mcp, Surface::Javascript, Surface::Repl] {
                assert!(registry().prepare(surface, tool, args.clone()).is_err());
            }
            for bad in [
                json!({"command":[]}),
                json!({"command":"echo hi"}),
                json!({"cols":0}),
                json!({"env":{"PATH":"/tmp"}}),
                json!({"cell-width":10}),
            ] {
                let mut request = args.clone();
                request
                    .as_object_mut()
                    .unwrap()
                    .extend(bad.as_object().unwrap().clone());
                assert!(
                    registry().prepare(launch_surface(), tool, request).is_err(),
                    "{tool}: {bad}"
                );
            }
        }
        let cli = registry()
            .prepare(
                Surface::Cli,
                "start",
                json!({
                    "name":"demo", "command":["printf","%s","--literal"], "cell-width":11,
                }),
            )
            .unwrap();
        let mcp = registry()
            .prepare(
                launch_surface(),
                "start_session",
                json!({
                    "name":"demo", "command":["printf","%s","--literal"], "cellWidth":11,
                }),
            )
            .unwrap();
        assert_eq!(cli.operation, mcp.operation);
        assert_eq!(cli.request, mcp.request);
    }

    #[test]
    fn maps_full_session_status_to_the_mcp_contract() {
        let details = session_details(
            "editor".to_owned(),
            session::SessionStatus {
                state: session::SessionState::Exited,
                exit: Some(session::ProcessExit {
                    code: 7,
                    signal: Some("SIGTERM".to_owned()),
                    success: false,
                }),
                cols: 120,
                rows: 40,
                cell_width: 9,
                cell_height: 18,
                idle_for_ms: Some(250),
                has_visible_content: true,
                recording: true,
                logs_truncated: true,
                launch: session::SessionLaunch {
                    command: vec!["nvim".to_owned(), "README.md".to_owned()],
                    cwd: "/tmp/project".into(),
                    record: Some("/tmp/editor.terma".into()),
                    cols: 80,
                    rows: 24,
                    cell_width: 8,
                    cell_height: 16,
                    max_bytes: 1024,
                    opentui_host: false,
                    color: crate::shot::ColorMode::Auto,
                    pointer_recording: false,
                },
            },
        );
        let value = serde_json::to_value(details).unwrap();

        assert_eq!(
            value,
            serde_json::json!({
                "name": "editor",
                "state": "exited",
                "exit": { "code": 7, "signal": "SIGTERM", "success": false },
                "command": ["nvim", "README.md"],
                "cwd": "/tmp/project",
                "cols": 120,
                "rows": 40,
                "cellWidth": 9,
                "cellHeight": 18,
                "idleForMs": 250,
                "hasVisibleContent": true,
                "recording": true,
                "recordingPath": "/tmp/editor.terma",
                "logsTruncated": true,
            })
        );
    }
}
