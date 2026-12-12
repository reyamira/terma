use rmcp::{RoleServer, model::CallToolResponse, service::RequestContext};

use super::{Terma, blocking, format_error, tasks};
use crate::operations::recording::{
    MarkRequest, MarkerList, MarkersRequest, SaveScreenRequest, ScreenArtifact, VideoRequest,
};

impl Terma {
    pub(super) async fn save_screen(
        &self,
        request: SaveScreenRequest,
    ) -> Result<ScreenArtifact, String> {
        blocking(move || request.run().map_err(format_error)).await
    }

    pub(super) async fn export_video(
        &self,
        request: VideoRequest,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, String> {
        tasks::export(request, context).await
    }

    pub(super) async fn mark_recording(&self, request: MarkRequest) -> Result<String, String> {
        blocking(move || {
            let receipt = format!("added marker {} to {}", request.marker, request.name);
            request.run().map_err(format_error)?;
            Ok(receipt)
        })
        .await
    }

    pub(super) async fn list_markers(&self, request: MarkersRequest) -> Result<MarkerList, String> {
        blocking(move || request.run_local().map_err(format_error)).await
    }
}
