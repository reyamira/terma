use std::path::PathBuf;

use anyhow::Result;
use clap::{Args, ValueEnum};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::session;

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WindowScopeRequest {
    #[arg(help = "Name of a running workspace.")]
    pub name: String,
    #[arg(long, help = "List one named window instead of the selected window.")]
    #[serde(default)]
    #[schemars(
        description = "Optional stable workspace window name; omit for the selected window"
    )]
    pub window: Option<String>,
}

impl WindowScopeRequest {
    pub fn run(self) -> Result<Vec<session::PaneStatus>> {
        session::panes_in_window(&self.name, self.window)
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Target")]
pub struct WindowsRequest {
    /// Name of a running or inspectable exited session.
    pub name: String,
}

impl WindowsRequest {
    pub fn run(self) -> Result<Vec<session::WindowStatus>> {
        session::windows(&self.name)
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ContextRequest {
    #[arg(help = "Name of a running workspace.")]
    #[schemars(description = "Named Terma workspace")]
    pub name: String,
    #[arg(long, help = "Stable pane id; omit for the selected pane.")]
    #[serde(default)]
    #[schemars(description = "Optional stable pane id; omit for the selected pane")]
    pub pane: Option<u32>,
}

impl ContextRequest {
    pub fn run(self) -> Result<session::WorkspaceContext> {
        session::workspace_context(&self.name, self.pane)
    }
}

#[derive(Clone, Copy, Debug, ValueEnum, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TabPosition {
    Top,
    Bottom,
}

impl From<TabPosition> for session::TabPosition {
    fn from(position: TabPosition) -> Self {
        match position {
            TabPosition::Top => Self::Top,
            TabPosition::Bottom => Self::Bottom,
        }
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "TabPositionRequest")]
pub struct TabPositionArgs {
    #[arg(help = "Name of a running workspace.")]
    pub name: String,
    #[arg(value_enum, help = "New live tab strip position.")]
    pub position: TabPosition,
}

impl TabPositionArgs {
    pub fn run(self) -> Result<Vec<session::WindowStatus>> {
        session::set_workspace_tab_position(&self.name, self.position.into())
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "MoveWindowRequest")]
pub struct MoveWindowArgs {
    #[arg(help = "Name of a running workspace.")]
    pub name: String,
    #[arg(help = "Exact window name returned by `terma windows`.")]
    pub window: String,
    #[arg(long, help = "Final zero-based tab index.")]
    #[schemars(description = "Final zero-based tab index")]
    pub index: usize,
}

impl MoveWindowArgs {
    pub fn run(self) -> Result<Vec<session::WindowStatus>> {
        session::move_workspace_window(&self.name, self.window, self.index)
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "CreateWindowRequest")]
pub struct NewWindowArgs {
    #[arg(help = "Name of a running workspace.")]
    #[schemars(description = "Named Terma workspace")]
    pub name: String,
    #[arg(
        value_name = "WINDOW",
        help = "Unique window name; defaults to window-N."
    )]
    #[serde(default)]
    #[schemars(description = "Optional unique window name; defaults to window-N")]
    pub window: Option<String>,
    #[arg(long, help = "Working directory for the new window's first pane.")]
    #[serde(default)]
    #[schemars(description = "Optional working directory; defaults to the workspace directory")]
    pub cwd: Option<PathBuf>,
    #[arg(last = true, num_args = 1.., allow_hyphen_values = true, help = "Command and arguments for the first pane; defaults to $SHELL.")]
    #[serde(default)]
    #[schemars(description = "Optional command for the first pane; defaults to $SHELL")]
    pub command: Vec<String>,
}

impl NewWindowArgs {
    pub fn run(self) -> Result<Vec<session::WindowStatus>> {
        session::create_workspace_window(&self.name, self.window, self.command, self.cwd)
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "WindowRequest")]
pub struct WindowActionArgs {
    #[arg(help = "Name of a running workspace.")]
    #[schemars(description = "Named Terma workspace")]
    pub name: String,
    #[arg(help = "Exact window name returned by `terma windows`.")]
    #[schemars(description = "Exact stable workspace window name")]
    pub window: String,
}

impl WindowActionArgs {
    pub fn select(self) -> Result<Vec<session::WindowStatus>> {
        session::select_workspace_window(&self.name, self.window)
    }

    pub fn close(self) -> Result<Vec<session::WindowStatus>> {
        session::close_workspace_window(&self.name, self.window)
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "RenameWindowRequest")]
pub struct RenameWindowArgs {
    #[arg(help = "Name of a running workspace.")]
    pub name: String,
    #[arg(help = "Existing window name.")]
    pub window: String,
    #[arg(help = "New unique window name.")]
    pub new_name: String,
}

impl RenameWindowArgs {
    pub fn run(self) -> Result<Vec<session::WindowStatus>> {
        session::rename_workspace_window(&self.name, self.window, self.new_name)
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LayoutRequest {
    #[schemars(description = "Named Terma workspace")]
    pub name: String,
    #[arg(long)]
    #[serde(default)]
    #[schemars(
        description = "Optional stable workspace window name; omit for the selected window"
    )]
    pub window: Option<String>,
    #[arg(long)]
    #[schemars(description = "Grid columns, either 1 or 2")]
    pub columns: u16,
    #[arg(long)]
    #[schemars(description = "Grid rows, either 1 or 2")]
    pub rows: u16,
    #[arg(last = true, allow_hyphen_values = true)]
    #[serde(default)]
    #[schemars(
        description = "Optional argv for the first pane created while growing the layout; omit to start the workspace shell"
    )]
    pub command: Vec<String>,
}

impl LayoutRequest {
    pub fn run(self) -> Result<Vec<session::PaneStatus>> {
        session::set_workspace_layout_in_window(
            &self.name,
            self.window,
            self.columns,
            self.rows,
            self.command,
        )
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "PaneRequest")]
pub struct PaneActionArgs {
    #[arg(help = "Name of a running workspace.")]
    #[schemars(description = "Named Terma workspace")]
    pub name: String,
    #[arg(long, help = "Stable pane id returned by `terma panes`.")]
    #[schemars(description = "Stable workspace pane id")]
    pub pane: u32,
}

impl PaneActionArgs {
    pub fn focus(self) -> Result<Vec<session::PaneStatus>> {
        session::focus_workspace_pane(&self.name, self.pane)
    }

    pub fn close(self) -> Result<Vec<session::PaneStatus>> {
        session::close_workspace_pane(&self.name, self.pane)
    }

    pub fn zoom(self) -> Result<Vec<session::PaneStatus>> {
        session::toggle_workspace_zoom(&self.name, self.pane)
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "MovePaneRequest")]
pub struct MovePaneArgs {
    #[arg(help = "Name of a running workspace.")]
    pub name: String,
    #[arg(long, help = "Globally stable pane id returned by `terma panes`.")]
    pub pane: u32,
    #[arg(long, help = "Exact destination window name.")]
    pub window: String,
    #[arg(
        long,
        help = "Stack below the destination's active pane instead of splitting to its right."
    )]
    #[serde(default)]
    #[schemars(description = "Stack below the target pane instead of splitting to its right")]
    pub vertical: bool,
}

impl MovePaneArgs {
    pub fn run(self) -> Result<Vec<session::WindowStatus>> {
        session::move_workspace_pane(&self.name, self.pane, self.window, self.vertical)
    }
}

#[derive(Clone, Copy, Debug, ValueEnum, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PaneResizeDirection {
    Left,
    Right,
    Up,
    Down,
}

impl From<PaneResizeDirection> for session::PaneDirection {
    fn from(direction: PaneResizeDirection) -> Self {
        match direction {
            PaneResizeDirection::Left => Self::Left,
            PaneResizeDirection::Right => Self::Right,
            PaneResizeDirection::Up => Self::Up,
            PaneResizeDirection::Down => Self::Down,
        }
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "ResizePaneRequest")]
pub struct ResizePaneArgs {
    #[arg(help = "Name of a running workspace.")]
    pub name: String,
    #[arg(long, help = "Globally stable pane id returned by `terma panes`.")]
    pub pane: u32,
    #[arg(long, value_enum, help = "Boundary toward which the pane should grow.")]
    pub direction: PaneResizeDirection,
    #[arg(
        long,
        default_value_t = 1,
        help = "Number of terminal cells by which to move the boundary."
    )]
    #[serde(default = "default_resize_cells")]
    #[schemars(default = "default_resize_cells")]
    pub cells: u16,
}

impl ResizePaneArgs {
    pub fn run(self) -> Result<Vec<session::PaneStatus>> {
        session::resize_workspace_pane(&self.name, self.pane, self.direction.into(), self.cells)
    }
}

fn default_resize_cells() -> u16 {
    1
}
