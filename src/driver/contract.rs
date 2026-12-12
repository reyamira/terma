//! The v1 envelope routes by sessionId. Only params belong to the operation.
//! Generate the actual Serde decoder and the driver projection together, without
//! compiling JSON Schema validators on every test process startup.

use operation_contract::{Exposure, Operation, Registry, Surface, output_schema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{CaptureParams, LaunchParams, WaitForExitParams, WaitForIdleParams};
use crate::operations::semantic::{
    AssertSemanticCountParams, AssertSemanticParams, QuerySemanticParams, SemanticActionParams,
    WaitSemanticCountParams, WaitSemanticParams,
};
use crate::operations::terminal::{LogsParams, ResizeParams, SendParams, WaitForTextParams};
use crate::operations::{Spec, spec};
use crate::session::{CaptureReason, ProcessExit, SessionStatus};
use crate::shot::Shot;

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(super) struct Launched<'a> {
    pub session_id: &'a str,
}

#[derive(Serialize, JsonSchema)]
#[serde(tag = "reason", rename_all = "lowercase")]
pub(super) enum ExitResult {
    Exited { exit: ProcessExit },
    Deadline,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Captured {
    pub reason: CaptureReason,
    pub shot: CapturedShot,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct CapturedShot {
    #[serde(flatten)]
    pub shot: Shot,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub svg: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Logs {
    pub ansi: bool,
    pub bytes: Vec<u8>,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Recording {
    pub bytes: Vec<u8>,
}

macro_rules! methods {
    ($($method:literal => $variant:ident $(($params:ty))?: $spec:expr;)+) => {
        #[derive(Deserialize)]
        #[serde(tag = "method", content = "params")]
        pub(super) enum Method {
            $(#[serde(rename = $method)] $variant $(($params))?,)+
        }

        /// Operation Contract metadata for the embedded JSON Lines protocol.
        pub fn operations() -> Value {
            let surface = Surface::Named("driver".into());
            let registry = Registry::new(vec![$({
                let spec = $spec;
                let mut definition = spec.definition(methods!(@input $($params)?));
                definition["takesParams"] = json!(methods!(@takes_params $($params)?));
                Operation::new(spec.name, stringify!($variant), definition, (spec.output)(),
                    vec![Exposure::new(surface.clone(), $method)])
            }),+]).expect("invalid embedded operation contract");
            registry.operations(surface)
        }
    };
    (@input $params:ty) => { schemars::schema_for!($params).to_value() };
    (@input) => { json!({"type": "object", "additionalProperties": false}) };
    (@takes_params $params:ty) => { true };
    (@takes_params) => { false };
}

// Reuse the canonical result unless v1 has its own receipt. Acknowledgements
// are JSON null, not named-session text messages.
fn receipt<T: JsonSchema>(spec: Spec, description: &'static str) -> Spec {
    Spec {
        description,
        output: output_schema::<T>,
        ..spec
    }
}

methods! {
    "launch" => Launch(LaunchParams): receipt::<Launched>(spec::start_session, "Launch an isolated terminal owned by this driver.");
    "status" => Status: receipt::<SessionStatus>(spec::get_session_status, "Inspect this embedded terminal and its process.");
    "send" => Send(SendParams): receipt::<()>(spec::send_input, "Send ordered input atoms to the embedded terminal.");
    "mouse" => Mouse(crate::mouse::Gesture): receipt::<()>(spec::mouse, "Send a mouse gesture in terminal cells.");
    "querySemantic" => QuerySemantic(QuerySemanticParams): spec::query_semantic;
    "semanticAction" => SemanticAction(SemanticActionParams): spec::semantic_action;
    "assertSemantic" => AssertSemantic(AssertSemanticParams): spec::assert_semantic;
    "waitSemantic" => WaitSemantic(WaitSemanticParams): spec::wait_semantic;
    "assertSemanticCount" => AssertSemanticCount(AssertSemanticCountParams): spec::assert_semantic_count;
    "waitSemanticCount" => WaitSemanticCount(WaitSemanticCountParams): spec::wait_semantic_count;
    "waitForText" => WaitForText(WaitForTextParams): receipt::<()>(spec::wait_for_text, "Wait for visible text without sending input.");
    "waitForIdle" => WaitForIdle(WaitForIdleParams): Spec::new::<()>("wait_for_idle", "Wait for a quiet output interval.", true);
    "waitForExit" => WaitForExit(WaitForExitParams): Spec::new::<ExitResult>("wait_for_exit", "Wait for process exit or a deadline.", true);
    "capture" => Capture(CaptureParams): Spec::new::<Captured>("capture", "Capture a settled frame, text, and optional evidence.", true);
    "logs" => Logs(LogsParams): receipt::<Logs>(spec::get_logs, "Read retained output bytes with or without ANSI sequences.");
    "recording" => Recording: Spec::new::<Recording>("recording", "Read the session recording bytes.", true);
    "resize" => Resize(ResizeParams): receipt::<()>(spec::resize_session, "Resize the embedded terminal.");
    "stop" => Stop: receipt::<()>(spec::stop_session, "Stop one embedded terminal and cancel its pending waits.");
    "shutdown" => Shutdown: Spec::new::<()>("shutdown", "Stop all embedded sessions and close the driver.", false);
}
