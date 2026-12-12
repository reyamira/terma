use rmcp::{
    handler::server::wrapper::{Json, Parameters},
    schemars, tool, tool_router,
};
use serde::Serialize;

use super::{Terma, blocking, format_error};
use crate::lifecycle::{path_string, state};
use crate::operations::workspace::{
    ContextRequest, LayoutRequest, MovePaneArgs, MoveWindowArgs, NewWindowArgs, PaneActionArgs,
    RenameWindowArgs, ResizePaneArgs, TabPositionArgs, WindowActionArgs, WindowScopeRequest,
    WindowsRequest,
};
use crate::session;

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct PaneSummary {
    id: u32,
    active: bool,
    visible: bool,
    state: String,
    x: u16,
    y: u16,
    cols: u16,
    rows: u16,
    title: String,
    command: Vec<String>,
    cwd: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct PaneList {
    panes: Vec<PaneSummary>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct WindowSummary {
    index: usize,
    name: String,
    active: bool,
    pane_count: usize,
    active_pane: Option<u32>,
    zoomed_pane: Option<u32>,
    activity: bool,
    activity_kinds: Vec<String>,
    cols: u16,
    rows: u16,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct WindowList {
    windows: Vec<WindowSummary>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct WorkspaceContext {
    session: String,
    workspace: String,
    window_id: u32,
    window: String,
    window_index: usize,
    pane: u32,
    window_active: bool,
    pane_active: bool,
    tab_position: String,
}

#[tool_router(router = workspace_router, vis = "pub(super)")]
impl Terma {
    #[tool(description = "List stable panes in a named Terma workspace")]
    async fn list_panes(
        &self,
        Parameters(request): Parameters<WindowScopeRequest>,
    ) -> Result<Json<PaneList>, String> {
        blocking(move || request.run().map(pane_list).map(Json).map_err(format_error)).await
    }

    #[tool(description = "List stable named windows in a Terma workspace")]
    async fn list_windows(
        &self,
        Parameters(request): Parameters<WindowsRequest>,
    ) -> Result<Json<WindowList>, String> {
        blocking(move || {
            request
                .run()
                .map(window_list)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }

    #[tool(
        description = "Resolve a workspace pane to its authoritative current workspace, window, pane, and tab placement"
    )]
    async fn get_workspace_context(
        &self,
        Parameters(request): Parameters<ContextRequest>,
    ) -> Result<Json<WorkspaceContext>, String> {
        blocking(move || {
            request
                .run()
                .map(workspace_context)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }

    #[tool(description = "Move a live workspace tab strip to the top or bottom")]
    async fn set_workspace_tab_position(
        &self,
        Parameters(request): Parameters<TabPositionArgs>,
    ) -> Result<Json<WindowList>, String> {
        blocking(move || {
            request
                .run()
                .map(window_list)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }

    #[tool(description = "Reorder one workspace window by final zero-based tab index")]
    async fn move_workspace_window(
        &self,
        Parameters(request): Parameters<MoveWindowArgs>,
    ) -> Result<Json<WindowList>, String> {
        blocking(move || {
            request
                .run()
                .map(window_list)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }

    #[tool(description = "Create and select a workspace window with one shell or command pane")]
    async fn create_workspace_window(
        &self,
        Parameters(request): Parameters<NewWindowArgs>,
    ) -> Result<Json<WindowList>, String> {
        blocking(move || {
            request
                .run()
                .map(window_list)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }

    #[tool(description = "Select one named workspace window for the attached terminal")]
    async fn select_workspace_window(
        &self,
        Parameters(request): Parameters<WindowActionArgs>,
    ) -> Result<Json<WindowList>, String> {
        blocking(move || {
            request
                .select()
                .map(window_list)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }

    #[tool(description = "Rename one stable workspace window without changing its panes")]
    async fn rename_workspace_window(
        &self,
        Parameters(request): Parameters<RenameWindowArgs>,
    ) -> Result<Json<WindowList>, String> {
        blocking(move || {
            request
                .run()
                .map(window_list)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }

    #[tool(
        description = "Terminate one named workspace window and all its panes. Closing the final window ends the workspace"
    )]
    async fn close_workspace_window(
        &self,
        Parameters(request): Parameters<WindowActionArgs>,
    ) -> Result<Json<WindowList>, String> {
        blocking(move || {
            request
                .close()
                .map(window_list)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }

    #[tool(
        description = "Move one running pane into another named window without restarting its process"
    )]
    async fn move_workspace_pane(
        &self,
        Parameters(request): Parameters<MovePaneArgs>,
    ) -> Result<Json<WindowList>, String> {
        blocking(move || {
            request
                .run()
                .map(window_list)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }

    #[tool(description = "Grow one workspace pane toward a neighboring boundary")]
    async fn resize_workspace_pane(
        &self,
        Parameters(request): Parameters<ResizePaneArgs>,
    ) -> Result<Json<PaneList>, String> {
        blocking(move || request.run().map(pane_list).map(Json).map_err(format_error)).await
    }

    #[tool(description = "Toggle one workspace pane between split and full-window presentation")]
    async fn toggle_workspace_zoom(
        &self,
        Parameters(request): Parameters<PaneActionArgs>,
    ) -> Result<Json<PaneList>, String> {
        blocking(move || {
            request
                .zoom()
                .map(pane_list)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }

    #[tool(
        description = "Set a named workspace to a 1x1, 2x1, 1x2, or 2x2 grid. Missing cells open shells; surplus panes must be closed explicitly"
    )]
    async fn set_workspace_layout(
        &self,
        Parameters(request): Parameters<LayoutRequest>,
    ) -> Result<Json<PaneList>, String> {
        blocking(move || request.run().map(pane_list).map(Json).map_err(format_error)).await
    }

    #[tool(description = "Intentionally move human focus to one stable workspace pane id")]
    async fn focus_workspace_pane(
        &self,
        Parameters(request): Parameters<PaneActionArgs>,
    ) -> Result<Json<PaneList>, String> {
        blocking(move || {
            request
                .focus()
                .map(pane_list)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }

    #[tool(
        description = "Terminate exactly one stable workspace pane id. Closing the final pane ends the workspace"
    )]
    async fn close_workspace_pane(
        &self,
        Parameters(request): Parameters<PaneActionArgs>,
    ) -> Result<Json<PaneList>, String> {
        blocking(move || {
            request
                .close()
                .map(pane_list)
                .map(Json)
                .map_err(format_error)
        })
        .await
    }
}

fn pane_list(panes: Vec<session::PaneStatus>) -> PaneList {
    PaneList {
        panes: panes
            .into_iter()
            .map(|pane| PaneSummary {
                id: pane.id,
                active: pane.active,
                visible: pane.visible,
                state: state(pane.state).to_owned(),
                x: pane.x,
                y: pane.y,
                cols: pane.cols,
                rows: pane.rows,
                title: pane.title,
                command: pane.command,
                cwd: path_string(&pane.cwd),
            })
            .collect(),
    }
}

fn window_list(windows: Vec<session::WindowStatus>) -> WindowList {
    WindowList {
        windows: windows
            .into_iter()
            .map(|window| WindowSummary {
                index: window.index,
                name: window.name,
                active: window.active,
                pane_count: window.pane_count,
                active_pane: window.active_pane,
                zoomed_pane: window.zoomed_pane,
                activity: window.activity,
                activity_kinds: window
                    .activity_kinds
                    .into_iter()
                    .map(|kind| kind.as_str().to_owned())
                    .collect(),
                cols: window.cols,
                rows: window.rows,
            })
            .collect(),
    }
}

fn workspace_context(context: session::WorkspaceContext) -> WorkspaceContext {
    WorkspaceContext {
        session: context.session,
        workspace: context.workspace,
        window_id: context.window_id,
        window: context.window,
        window_index: context.window_index,
        pane: context.pane,
        window_active: context.window_active,
        pane_active: context.pane_active,
        tab_position: context.tab_position.as_str().to_owned(),
    }
}
