use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rmcp::{ErrorData, model::ErrorCode, schemars};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore, watch};

use crate::session::events::{self, Event, EventKind, Subscription};

pub(super) mod push;

const MAX_SUBSCRIPTIONS: usize = 64;
const MAX_TIMEOUT_MS: u64 = 30_000;

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(super) struct SubscribeRequest {
    pub name: String,
    #[serde(default)]
    #[schemars(
        description = "Exact window name; binds to its stable id and follows renames. Cannot be combined with pane"
    )]
    pub window: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "Global stable pane id; follows moves. Omit both selectors for all panes, including hidden panes"
    )]
    pub pane: Option<u32>,
    #[serde(default)]
    #[schemars(
        description = "Receive semantic provider changes and lifecycle events instead of PTY activity. Requires --host opentui and a semantic.events provider."
    )]
    pub semantic: bool,
    /// With semantic=true, include only these change kinds. An empty list selects all kinds.
    #[serde(default)]
    pub changes: Vec<events::SemanticChange>,
    /// With semantic=true, match one exact node ID. Requires semantic.controls. Excludes baseline.
    #[serde(default)]
    pub control: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(super) struct NextRequest {
    pub subscription: String,
    #[serde(default = "super::default_timeout_ms")]
    #[schemars(
        description = "Maximum wait in milliseconds, at most 30000; omit for the default 5000",
        range(max = 30_000)
    )]
    pub timeout_ms: u64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(super) struct UnsubscribeRequest {
    pub subscription: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(super) struct Subscribed {
    pub subscription: String,
    pub event: Event,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(super) struct NextEvent {
    pub event: Option<Event>,
}

#[derive(Clone)]
pub(super) struct EventSubscriptions {
    registry: Arc<Mutex<Registry>>,
    capacity: Arc<Semaphore>,
}

impl Default for EventSubscriptions {
    fn default() -> Self {
        Self {
            registry: Arc::default(),
            capacity: Arc::new(Semaphore::new(MAX_SUBSCRIPTIONS)),
        }
    }
}

#[derive(Default)]
struct Registry {
    next_id: u64,
    subscriptions: HashMap<String, Arc<Stream>>,
}

struct Stream {
    _permit: OwnedSemaphorePermit,
    subscription: AsyncMutex<Subscription>,
    cancelled: watch::Sender<bool>,
}

impl EventSubscriptions {
    async fn open(
        &self,
        request: SubscribeRequest,
    ) -> Result<(OwnedSemaphorePermit, Subscription, Event), ErrorData> {
        if !request.semantic && (!request.changes.is_empty() || request.control.is_some()) {
            return Err(ErrorData::invalid_params(
                "changes and control require semantic=true",
                None,
            ));
        }
        // Bound pending handshakes as well as live streams. Cancellation releases the permit.
        let permit = self.capacity.clone().try_acquire_owned().map_err(|_| {
            ErrorData::new(
                ErrorCode(-32025),
                format!(
                    "at most {MAX_SUBSCRIPTIONS} event subscriptions are allowed per MCP server"
                ),
                Some(serde_json::json!({"limit": "subscriptions", "max": MAX_SUBSCRIPTIONS})),
            )
        })?;
        let (subscription, event) = if request.semantic {
            let filter = events::SemanticFilter {
                changes: request.changes,
                control: request.control,
            };
            events::subscribe_semantic_filtered(&request.name, request.window, request.pane, filter)
                .await
        } else {
            events::subscribe(&request.name, request.window, request.pane).await
        }
        .map_err(|error| ErrorData::invalid_params(super::format_error(error), None))?;
        Ok((permit, subscription, event))
    }

    pub async fn subscribe(&self, request: SubscribeRequest) -> Result<Subscribed, String> {
        let (permit, subscription, event) = self
            .open(request)
            .await
            .map_err(|e| e.message.into_owned())?;
        let mut registry = self.registry.lock().expect("event registry poisoned");
        registry.next_id += 1;
        let id = format!("events-{}", registry.next_id);
        let (cancelled, _) = watch::channel(false);
        registry.subscriptions.insert(
            id.clone(),
            Arc::new(Stream {
                _permit: permit,
                subscription: AsyncMutex::new(subscription),
                cancelled,
            }),
        );
        Ok(Subscribed {
            subscription: id,
            event,
        })
    }

    pub async fn next(&self, request: NextRequest) -> Result<NextEvent, String> {
        if request.timeout_ms > MAX_TIMEOUT_MS {
            return Err("timeoutMs must not exceed 30000".to_owned());
        }
        let stream = {
            let registry = self.registry.lock().expect("event registry poisoned");
            registry
                .subscriptions
                .get(&request.subscription)
                .cloned()
                .ok_or_else(|| unknown_subscription(&request.subscription))?
        };
        let mut subscription = stream.subscription.try_lock().map_err(|_| {
            "another next_event call is already waiting on this subscription".to_owned()
        })?;
        let mut cancelled = stream.cancelled.subscribe();
        tokio::select! {
            biased;
            _ = cancelled.wait_for(|cancelled| *cancelled) => {
                Err("event subscription was unsubscribed".to_owned())
            }
            result = tokio::time::timeout(
                Duration::from_millis(request.timeout_ms),
                subscription.next_event(),
            ) => {
                match result {
                    Err(_) => Ok(NextEvent { event: None }),
                    Ok(Ok(event)) => {
                        if event.kind == EventKind::Closed {
                            self.remove(&request.subscription);
                        }
                        Ok(NextEvent { event: Some(event) })
                    }
                    Ok(Err(error)) => {
                        self.remove(&request.subscription);
                        Err(super::format_error(error))
                    }
                }
            }
        }
    }

    pub fn unsubscribe(&self, id: &str) -> Result<(), String> {
        if self.remove(id) {
            Ok(())
        } else {
            Err(unknown_subscription(id))
        }
    }

    fn remove(&self, id: &str) -> bool {
        let stream = self
            .registry
            .lock()
            .expect("event registry poisoned")
            .subscriptions
            .remove(id);
        if let Some(stream) = stream {
            stream.cancelled.send_replace(true);
            true
        } else {
            false
        }
    }
}

fn unknown_subscription(id: &str) -> String {
    format!("unknown event subscription: {id}")
}
