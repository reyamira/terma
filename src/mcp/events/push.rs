//! MCP Events (beta), push delivery over stdio. The request owns the daemon socket.

use std::time::Duration;

use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CustomNotification, CustomRequest, CustomResult, DiscoverResult, ErrorCode,
        ProtocolVersion, ServerNotification,
    },
    schemars,
    service::RequestContext,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Event, EventKind, EventSubscriptions, SubscribeRequest};
use crate::mcp::Terma;

const EXTENSION: &str = "io.modelcontextprotocol/events";
const EVENT_NAME: &str = "terma.session";

type Context = RequestContext<RoleServer>;

#[rmcp::tool_handler(name = "terma")]
impl ServerHandler for Terma {
    async fn discover(&self, _: Context) -> Result<DiscoverResult, ErrorData> {
        // Advertise Events only in modern discovery, never in a legacy initialize response.
        let mut info = self.get_info();
        info.capabilities
            .extensions
            .get_or_insert_default()
            .insert(EXTENSION.into(), Default::default());
        Ok(DiscoverResult::from_server_info(
            self.supported_protocol_versions().into_owned(),
            info,
        ))
    }

    async fn on_custom_request(
        &self,
        request: CustomRequest,
        context: Context,
    ) -> Result<CustomResult, ErrorData> {
        // The extension makes the client capabilities entry optional. The request itself opts in.
        if context
            .protocol_version()
            .is_none_or(|v| v < ProtocolVersion::V_2026_07_28)
        {
            return Err(ErrorData::new(
                ErrorCode::METHOD_NOT_FOUND,
                request.method,
                None,
            ));
        }
        match request.method.as_str() {
            "events/list" => list(request.params),
            "events/stream" => {
                let params = request.params.unwrap_or_default();
                check_name(&params)?;
                let stream = serde_json::from_value(params)
                    .map_err(|e| ErrorData::invalid_params(e.to_string(), None))?;
                // Cancellation drops pending handshakes, blocked writes and the permit alike.
                tokio::select! {
                    biased;
                    _ = context.ct.cancelled() => {},
                    result = self.events.push(stream, &context) => result?,
                }
                Ok(CustomResult(
                    json!({"resultType":"complete", "_meta": correlation(&context)}),
                ))
            }
            "events/poll" | "events/subscribe" | "events/unsubscribe" => {
                check_name(&request.params.unwrap_or_default())?;
                let mode = if request.method == "events/poll" {
                    "poll"
                } else {
                    "webhook"
                };
                Err(unsupported("deliveryMode", mode))
            }
            _ => Err(ErrorData::new(
                ErrorCode::METHOD_NOT_FOUND,
                request.method,
                None,
            )),
        }
    }
}

fn list(params: Option<Value>) -> Result<CustomResult, ErrorData> {
    if params.as_ref().is_some_and(|p| !p["cursor"].is_null()) {
        return Err(ErrorData::invalid_params(
            "events/list has no further pages",
            None,
        ));
    }
    Ok(CustomResult(json!({
        "resultType": "complete",
        "events": [{
            "name": EVENT_NAME,
            "description": "Live session or workspace activity. Set semantic for UI changes instead of PTY activity. No screen contents or replay.",
            "delivery": ["push"],
            "inputSchema": schemars::schema_for!(SubscribeRequest),
            "payloadSchema": schemars::schema_for!(Event),
        }]
    })))
}

fn check_name(params: &Value) -> Result<(), ErrorData> {
    match params["name"].as_str() {
        Some(EVENT_NAME) => Ok(()),
        Some(_) => Err(ErrorData::new(
            ErrorCode(-32023),
            "Unknown event type",
            Some(json!({"kind":"event"})),
        )),
        None => Err(ErrorData::invalid_params(
            "Expected an event type name",
            None,
        )),
    }
}

fn unsupported(feature: &str, value: &str) -> ErrorData {
    ErrorData::new(
        ErrorCode(-32026),
        "terma.session supports live push only",
        Some(json!({"feature":feature,"value":value})),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StreamParams {
    arguments: SubscribeRequest,
    cursor: Option<String>,
    #[serde(default, rename = "maxAgeMs")]
    _max_age_ms: u64, // Validated but ignored for a live-only source.
    #[serde(default = "default_heartbeat")]
    heartbeat_ms: u64,
}

fn default_heartbeat() -> u64 {
    30_000
}

impl EventSubscriptions {
    async fn push(&self, params: StreamParams, context: &Context) -> Result<(), ErrorData> {
        if params.cursor.is_some() {
            return Err(unsupported("cursor", "replay"));
        }
        if params.heartbeat_ms == 0 {
            return Err(ErrorData::invalid_params(
                "heartbeatMs must be positive",
                None,
            ));
        }
        let heartbeat = Duration::from_millis(params.heartbeat_ms.clamp(1_000, 60_000));
        let (_permit, mut stream, _ready) = self.open(params.arguments).await?;
        notify(
            context,
            "notifications/events/active",
            json!({
                "cursor": null, "truncated": false, "heartbeatMs": heartbeat.as_millis(),
            }),
        )
        .await?;

        // Sequences are stable within a daemon subscription but restart at one on reconnect.
        let stream_id = Uuid::new_v4();
        let termination = loop {
            match tokio::time::timeout(heartbeat, stream.next_event()).await {
                Err(_) => {
                    notify(
                        context,
                        "notifications/events/heartbeat",
                        json!({"cursor": null}),
                    )
                    .await?
                }
                Ok(Ok(event)) => {
                    notify(
                        context,
                        "notifications/events/event",
                        json!({
                            "eventId": format!("{stream_id}:{}", event.seq),
                            "name": EVENT_NAME,
                            "timestamp": jiff::Timestamp::now().to_string(),
                            "cursor": null,
                            "data": event,
                        }),
                    )
                    .await?;
                    if event.kind == EventKind::Closed {
                        break ErrorData::new(
                            ErrorCode(-32023),
                            "Subscription target closed",
                            Some(json!({"kind": "subscription", "reason": "target_closed"})),
                        );
                    }
                }
                Ok(Err(_)) => {
                    break ErrorData::internal_error(
                        "Session stream lost; resubscribe and refresh state",
                        None,
                    );
                }
            }
        };
        // Clients need an explicit end signal even if they ignore the final RPC result.
        notify(
            context,
            "notifications/events/terminated",
            json!({"error": termination}),
        )
        .await
    }
}

fn correlation(context: &Context) -> Value {
    json!({"io.modelcontextprotocol/subscriptionId": context.id})
}

async fn notify(context: &Context, method: &str, mut params: Value) -> Result<(), ErrorData> {
    params["_meta"] = correlation(context);
    let notification = CustomNotification::new(method, Some(params));
    context
        .peer
        .send_notification(ServerNotification::CustomNotification(notification))
        .await
        .map_err(|e| ErrorData::internal_error(e.to_string(), None))
}
