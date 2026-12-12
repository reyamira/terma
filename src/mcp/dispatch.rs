//! Execute the generated request. A new operation must have a handler before
//! this exhaustive match can compile. Only the adapter owns connection state.

use rmcp::model::{CallToolResponse, CallToolResult, ContentBlock};
use serde_json::Value;

use super::{Context, Terma, blocking, format_error};
use crate::lifecycle::Target;
use crate::operations::{
    Failure, NamedSessionsContract, NamedSessionsRequest as Request,
    NamedSessionsResponse as Response,
    workspace::{pane_list, window_list, workspace_context},
};

async fn local<T: Send + 'static>(
    run: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    blocking(move || run().map_err(format_error)).await
}

impl Terma {
    pub(super) async fn dispatch(
        &self,
        request: Request,
        context: Context,
    ) -> Result<CallToolResponse, String> {
        // Use matching request and response variants so each handler is checked
        // against its declared result type. Only video can return a task envelope.
        macro_rules! respond {
            ($($variant:ident($input:ident) => $result:expr,)+) => {
                match request {
                    $(Request::$variant { request: $input } => Response::$variant($result.map_err(Failure)),)+
                    Request::ExportVideo { request } => return self.export_video(request, context).await,
                }
            };
        }
        let response = respond! {
            StartSession(r) => local(move || Target { name: r.run()? }.details()).await,
            RestartSession(r) => local(move || Target { name: r.run()? }.details()).await,
            GetSessionStatus(r) => local(move || r.details()).await,
            ListSessions(r) => local(move || r.summary()).await,
            StopSession(r) => local(move || {
                r.stop()?;
                Ok(format!("stopped {}", r.name))
            }).await,
            GetScreen(r) => local(move || r.run()).await,
            SendInput(r) => local(move || r.run()).await,
            Interact(r) => local(move || r.run()).await,
            WaitForText(r) => local(move || {
                r.run()?;
                Ok("matched visible text".to_owned())
            }).await,
            GetLogs(r) => local(move || r.run()).await,
            ResizeSession(r) => local(move || {
                r.run()?;
                Ok(format!("resized {} to {}x{}", r.name, r.params.cols, r.params.rows))
            }).await,
            Mouse(r) => local(move || r.run()).await,

            ListPanes(r) => local(move || r.run().map(pane_list)).await,
            ListWindows(r) => local(move || r.run().map(window_list)).await,
            GetWorkspaceContext(r) => local(move || r.run().map(workspace_context)).await,
            SetWorkspaceTabPosition(r) => local(move || r.run().map(window_list)).await,
            MoveWorkspaceWindow(r) => local(move || r.run().map(window_list)).await,
            CreateWorkspaceWindow(r) => local(move || r.run().map(window_list)).await,
            SelectWorkspaceWindow(r) => local(move || r.select().map(window_list)).await,
            RenameWorkspaceWindow(r) => local(move || r.run().map(window_list)).await,
            CloseWorkspaceWindow(r) => local(move || r.close().map(window_list)).await,
            MoveWorkspacePane(r) => local(move || r.run().map(window_list)).await,
            ResizeWorkspacePane(r) => local(move || r.run().map(pane_list)).await,
            ToggleWorkspaceZoom(r) => local(move || r.zoom().map(pane_list)).await,
            SetWorkspaceLayout(r) => local(move || r.run().map(pane_list)).await,
            FocusWorkspacePane(r) => local(move || r.focus().map(pane_list)).await,
            CloseWorkspacePane(r) => local(move || r.close().map(pane_list)).await,

            SubscribeEvents(r) => self.subscribe_events(r, context).await,
            NextEvent(r) => self.next_event(r, context).await,
            UnsubscribeEvents(r) => self.unsubscribe_events(r).await,
            SaveScreen(r) => self.save_screen(r).await,
            MarkRecording(r) => self.mark_recording(r).await,
            ListMarkers(r) => self.list_markers(r).await,
            GetSemanticSnapshot(r) => self.get_semantic_snapshot(r).await,
            SemanticAction(r) => self.semantic_action(r).await,
            QuerySemantic(r) => self.query_semantic(r).await,
            WaitSemantic(r) => self.wait_semantic(r, context).await,
            AssertSemantic(r) => self.assert_semantic(r).await,
            WaitSemanticCount(r) => self.wait_semantic_count(r, context).await,
            AssertSemanticCount(r) => self.assert_semantic_count(r).await,
        };
        let value = NamedSessionsContract::into_result(response).map_err(|failure| failure.0)?;
        Ok(match value.0 {
            Value::String(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
            structured => CallToolResult::structured(structured),
        }
        .into())
    }
}
