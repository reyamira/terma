# Events

Use a text or semantic wait for one expected result. Subscribe when the task needs ongoing activity notifications.
Events carry metadata, not terminal text, typed input, or screen snapshots. Activity alone does not prove an outcome.

## CLI

For an existing session:

```bash
terma events app
```

Wait for the first `ready` event before acting through another command or client.
Output is JSON Lines. The command exits on `closed`; `Ctrl+C` unsubscribes without stopping the session.
For a workspace, use `--pane ID` to follow one discovered pane or `--window NAME` for one window.
Without a target selector, workspace events cover all panes, including hidden panes.

Use `--semantic` for semantic changes instead of PTY activity. This requires a provider advertising `semantic.events`.
Optional `--control ID` and `--change focused,completed` filters need the appropriate provider capabilities.
Read the same target's screen or semantic snapshot to verify the actual state.

## MCP

1. Call `subscribe_events {"name":"app"}` and retain its `subscription` and initial `ready` event.
2. Act through another tool call after readiness.
3. Call `next_event {"subscription":"RETURNED_ID"}` to receive queued events.
4. Call `unsubscribe_events {"subscription":"RETURNED_ID"}` when finished.

Use only one outstanding `next_event` per subscription.
Its default timeout is 5000 milliseconds, with a 30000-millisecond maximum. A null event means timeout, not session closure.
A timeout does not end the subscription. It does not justify repeating the application's previous action.
Subscription IDs belong to one MCP process; closing the connection ends subscriptions, not named sessions.

Native MCP Events clients can use `events/stream`; wait for `notifications/events/active` before acting.
These notifications do not necessarily wake an agent. Use the client's supported blocking mechanism.

## Disconnects

Streams contain new events only, with no replay. After disconnect, resubscribe and refresh session, workspace, and screen state.
Do not infer missed actions from sequence numbers or repeat input to reconstruct activity.
Treat unexpected stream loss as an error; inspect before continuing.

See [canonical subscription examples](https://github.com/reyamira/terma/blob/main/docs/mcp.md#watch-session-activity) for event fields and native transport details.
