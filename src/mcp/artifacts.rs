use rmcp::{
    RoleServer,
    handler::server::wrapper::{Json, Parameters},
    model::CallToolResponse,
    service::RequestContext,
    tool, tool_router,
};

use super::{Terma, blocking, format_error, tasks};
use crate::operations::recording::{
    MarkRequest, MarkerList, MarkersRequest, SaveScreenRequest, ScreenArtifact, VideoRequest,
};

#[tool_router(router = artifacts_router, vis = "pub(super)")]
impl Terma {
    #[tool(
        description = "Save a PNG screenshot of a composed workspace, named window, or stable pane"
    )]
    async fn save_screen(
        &self,
        Parameters(request): Parameters<SaveScreenRequest>,
    ) -> Result<Json<ScreenArtifact>, String> {
        blocking(move || request.run().map_err(format_error))
            .await
            .map(Json)
    }

    #[tool(
        description = "Export a local Terma recording to a new MP4 file with ffmpeg. Returns a task for MCP Tasks clients; otherwise waits and returns the output path. Never overwrites a file."
    )]
    async fn export_video(
        &self,
        Parameters(request): Parameters<VideoRequest>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, String> {
        tasks::export(request, context).await
    }

    #[tool(description = "Add a unique named marker to the active recording of a named session")]
    async fn mark_recording(
        &self,
        Parameters(request): Parameters<MarkRequest>,
    ) -> Result<String, String> {
        blocking(move || {
            let receipt = format!("added marker {} to {}", request.marker, request.name);
            request.run().map_err(format_error)?;
            Ok(receipt)
        })
        .await
    }

    #[tool(
        description = "List named markers and their times from a local regular Terma recording file"
    )]
    async fn list_markers(
        &self,
        Parameters(request): Parameters<MarkersRequest>,
    ) -> Result<Json<MarkerList>, String> {
        blocking(move || request.run_local().map_err(format_error))
            .await
            .map(Json)
    }
}
