use anyhow::{Result, ensure};
use clap::Args;
use rmcp::schemars;
use serde::{Deserialize, Serialize};

use crate::session::events::{self, Event, Subscription};

#[derive(Args, Debug, Deserialize, Serialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct SubscribeRequest {
    #[arg(help = "Name of a running session.")]
    pub name: String,
    #[arg(
        long,
        conflicts_with = "pane",
        value_name = "WINDOW",
        help = "Follow one exact workspace window, including its hidden panes."
    )]
    #[serde(default)]
    #[schemars(
        description = "Exact window name; binds to its stable id and follows renames. Cannot be combined with pane"
    )]
    pub window: Option<String>,
    #[arg(
        long,
        value_name = "ID",
        help = "Follow one stable pane ID across window moves."
    )]
    #[serde(default)]
    #[schemars(
        description = "Global stable pane id; follows moves. Omit both selectors for all panes, including hidden panes"
    )]
    pub pane: Option<u32>,
    #[arg(
        long,
        help = "Report application semantic changes instead of terminal activity."
    )]
    #[serde(default)]
    #[schemars(
        description = "Receive semantic provider changes and lifecycle events instead of PTY activity. Requires --host opentui and a semantic.events provider."
    )]
    pub semantic: bool,
    /// With semantic=true, include only these change kinds. An empty list selects all kinds.
    #[arg(
        long = "change",
        requires = "semantic",
        value_enum,
        value_delimiter = ',',
        help = "Include only these changes. Repeat or separate values with commas."
    )]
    #[serde(default)]
    pub changes: Vec<events::SemanticChange>,
    /// With semantic=true, match one exact node ID. Requires semantic.controls. Excludes baseline.
    #[arg(
        long,
        requires = "semantic",
        value_name = "ID",
        help = "Match only this exact semantic node ID."
    )]
    #[serde(default)]
    pub control: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct NextRequest {
    pub subscription: String,
    #[serde(default = "default_timeout_ms")]
    #[schemars(
        description = "Maximum wait in milliseconds, at most 30000; omit for the default 5000",
        range(max = 30_000)
    )]
    pub timeout_ms: u64,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub(crate) struct UnsubscribeRequest {
    pub subscription: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, ts_rs::TS)]
pub(crate) struct Subscribed {
    pub subscription: String,
    pub event: Event,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, ts_rs::TS)]
pub(crate) struct NextEvent {
    pub event: Option<Event>,
}

fn default_timeout_ms() -> u64 {
    5000
}

impl SubscribeRequest {
    pub async fn open(self) -> Result<(Subscription, Event)> {
        self.select()?.open().await
    }

    pub(crate) fn select(self) -> Result<SelectedSubscription> {
        ensure!(
            self.semantic || (self.changes.is_empty() && self.control.is_none()),
            "changes and control require semantic=true"
        );
        Ok(SelectedSubscription(self))
    }
}

// Selection precedes the MCP capacity reservation; opening retains its cancellation boundary.
pub(crate) struct SelectedSubscription(SubscribeRequest);

impl SelectedSubscription {
    pub(crate) async fn open(self) -> Result<(Subscription, Event)> {
        let request = self.0;
        if request.semantic {
            let filter = events::SemanticFilter {
                changes: request.changes,
                control: request.control,
            };
            events::subscribe_semantic_filtered(&request.name, request.window, request.pane, filter)
                .await
        } else {
            events::subscribe(&request.name, request.window, request.pane).await
        }
    }
}
