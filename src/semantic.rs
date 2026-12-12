pub(crate) const SOCKET_ENV: &str = "TERMA_SEMANTIC_SOCKET";

pub(crate) fn empty_semantic_snapshot() -> serde_json::Value {
    serde_json::json!({
        "format": "terma-semantic-snapshot-v1",
        "nodes": []
    })
}

pub(crate) fn deadline_unix_ms(timeout: std::time::Duration) -> anyhow::Result<u64> {
    if timeout.is_zero() {
        anyhow::bail!("semantic timeout must be greater than zero");
    }
    Ok(unix_time_ms()?.saturating_add(timeout.as_millis() as u64))
}

pub(crate) fn remaining(deadline_unix_ms: u64) -> anyhow::Result<std::time::Duration> {
    let timeout_ms = deadline_unix_ms.saturating_sub(unix_time_ms()?);
    if timeout_ms == 0 {
        anyhow::bail!("application semantic timed out before it was handled");
    }
    Ok(std::time::Duration::from_millis(timeout_ms))
}

fn unix_time_ms() -> anyhow::Result<u64> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| anyhow::anyhow!("read system time: {error}"))?
        .as_millis() as u64)
}

#[cfg(unix)]
mod implementation {
    use std::borrow::Cow;
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::io::{ErrorKind, Read, Write};
    use std::os::fd::{FromRawFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result, anyhow, bail};
    use serde::de::DeserializeOwned;
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use crate::session::events::SemanticChange;

    const PROTOCOL_VERSION: u8 = 1;
    const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
    const MAX_SESSION_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
    const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
    const HANDSHAKE_WRITE_TIMEOUT: Duration = Duration::from_secs(2);
    const MAX_READ_BYTES_PER_PUMP: usize = 64 * 1024;
    const MAX_MESSAGES_PER_PUMP: usize = 128;
    const READY: &[u8] = b"{\"type\":\"ready\",\"protocolVersion\":1}\n";
    const WATCH: &[u8] = b"{\"type\":\"semantic.watch\",\"enabled\":true}\n";
    const UNWATCH: &[u8] = b"{\"type\":\"semantic.watch\",\"enabled\":false}\n";
    static NEXT_SOCKET_ID: AtomicU64 = AtomicU64::new(0);

    pub(crate) struct Host {
        listener: UnixListener,
        path: PathBuf,
        pending: Option<PendingConnection>,
        connection: Option<Connection>,
        failure: Option<String>,
        recoverable_failure: bool,
        watch: WatchState,
        changes: Vec<SemanticChange>,
        control_changes: BTreeMap<String, Vec<SemanticChange>>,
    }

    struct PendingConnection {
        stream: UnixStream,
        input: Vec<u8>,
        accepted_at: Instant,
    }

    struct Connection {
        stream: UnixStream,
        input: Vec<u8>,
        input_start: usize,
        scanned: usize,
        input_before_request: bool,
        discard_changes_through: usize,
        application: Application,
        capabilities: BTreeSet<String>,
        next_id: u64,
        pending_id: Option<u64>,
        reply: Option<SnapshotPoll>,
        eof: bool,
        ready: bool,
        watch: WatchState,
        control: Option<ControlWrite>,
    }

    #[derive(Default, PartialEq)]
    struct WatchState {
        enabled: bool,
        controls: Vec<String>,
    }

    struct ControlWrite {
        bytes: Cow<'static, [u8]>,
        written: usize,
        deadline: Instant,
        watch: Option<WatchState>,
    }

    #[derive(Serialize)]
    struct WatchRequest<'a> {
        #[serde(rename = "type")]
        kind: &'static str,
        enabled: bool,
        controls: &'a [String],
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Hello {
        #[serde(rename = "type")]
        kind: String,
        protocol_version: u8,
        application: Application,
        capabilities: Vec<String>,
    }

    #[derive(Deserialize)]
    struct Application {
        name: String,
        version: Option<String>,
    }

    impl Application {
        fn identity(&self) -> String {
            self.version.as_ref().map_or_else(
                || self.name.clone(),
                |version| format!("{} {version}", self.name),
            )
        }
    }

    #[derive(Clone, Copy)]
    enum Operation<'a> {
        Snapshot,
        Action {
            action: crate::session::SemanticAction,
            control: &'a str,
            element: Option<u64>,
            deadline_unix_ms: u64,
        },
    }

    impl Operation<'_> {
        fn name(self) -> &'static str {
            match self {
                Self::Snapshot => "snapshot",
                Self::Action { .. } => "action",
            }
        }

        fn capability(self) -> &'static str {
            match self {
                Self::Snapshot => "semantic.snapshot",
                Self::Action { .. } => "semantic.actions",
            }
        }

        fn uncertain(self, error: anyhow::Error) -> anyhow::Error {
            match self {
                Self::Snapshot => error,
                Self::Action { .. } => {
                    error.context("application semantic action outcome is unknown; do not retry")
                }
            }
        }
    }

    #[derive(Serialize)]
    #[serde(tag = "type")]
    enum ProviderRequest<'a> {
        #[serde(rename = "semantic.snapshot")]
        Snapshot { id: u64 },
        #[serde(rename = "semantic.action", rename_all = "camelCase")]
        Action {
            id: u64,
            action: crate::session::SemanticAction,
            control: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            element: Option<u64>,
            deadline_unix_ms: u64,
        },
    }

    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
    enum SnapshotReply {
        Result {
            id: u64,
            value: Value,
        },
        Error {
            id: u64,
            error: SnapshotError,
        },
        #[serde(rename = "semantic.changed")]
        Changed {
            changes: ChangeList,
            #[serde(default, deserialize_with = "deserialize_control")]
            control: Option<String>,
        },
    }

    fn deserialize_control<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Option<String>, D::Error> {
        let control = String::deserialize(deserializer)?;
        if control.is_empty() || control.len() > 256 {
            return Err(serde::de::Error::custom(
                "semantic control must contain 1 to 256 UTF-8 bytes",
            ));
        }
        Ok(Some(control))
    }

    struct ChangeList {
        values: [SemanticChange; 10],
        len: usize,
    }

    impl<'de> Deserialize<'de> for ChangeList {
        fn deserialize<D: serde::Deserializer<'de>>(
            deserializer: D,
        ) -> std::result::Result<Self, D::Error> {
            struct Visitor;

            impl<'de> serde::de::Visitor<'de> for Visitor {
                type Value = ChangeList;

                fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    formatter.write_str("one to ten semantic change names")
                }

                fn visit_seq<A: serde::de::SeqAccess<'de>>(
                    self,
                    mut sequence: A,
                ) -> std::result::Result<Self::Value, A::Error> {
                    let mut changes = ChangeList {
                        values: [SemanticChange::Baseline; 10],
                        len: 0,
                    };
                    while let Some(change) = sequence.next_element::<SemanticChange>()? {
                        if changes.len == changes.values.len() {
                            return Err(serde::de::Error::custom("too many semantic changes"));
                        }
                        changes.values[changes.len] = change;
                        changes.len += 1;
                    }
                    if changes.len == 0 {
                        return Err(serde::de::Error::custom(
                            "semantic changes must not be empty",
                        ));
                    }
                    Ok(changes)
                }
            }

            deserializer.deserialize_seq(Visitor)
        }
    }

    #[derive(Deserialize)]
    struct SnapshotError {
        code: String,
        message: String,
    }

    enum HandshakeRead {
        Pending,
        Closed,
        Hello(Hello),
    }

    enum SnapshotPoll {
        Pending,
        Result(Value),
        Error { code: String, message: String },
    }

    impl Host {
        pub(crate) fn bind() -> Result<Self> {
            let runtime = crate::runtime::directory()?;
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64;
            for _ in 0..100 {
                let id = NEXT_SOCKET_ID.fetch_add(1, Ordering::Relaxed);
                let path = runtime.join(format!(
                    "semantic-{}-{nonce:x}-{id}.semantic",
                    std::process::id()
                ));
                crate::runtime::ensure_socket_path(&path, "application semantic socket")?;
                let listener = match UnixListener::bind(&path) {
                    Ok(listener) => listener,
                    Err(error) if error.kind() == ErrorKind::AddrInUse => continue,
                    Err(error) => {
                        return Err(error).with_context(|| format!("bind {}", path.display()));
                    }
                };
                if let Err(error) = fs::set_permissions(&path, fs::Permissions::from_mode(0o600)) {
                    let _ = fs::remove_file(&path);
                    return Err(error).with_context(|| format!("secure {}", path.display()));
                }
                if let Err(error) = listener.set_nonblocking(true) {
                    let _ = fs::remove_file(&path);
                    return Err(error).context("set application semantic socket nonblocking");
                }
                return Ok(Self {
                    listener,
                    path,
                    pending: None,
                    connection: None,
                    failure: None,
                    recoverable_failure: false,
                    watch: WatchState::default(),
                    changes: Vec::new(),
                    control_changes: BTreeMap::new(),
                });
            }
            bail!("could not allocate a unique application semantic socket")
        }

        pub(crate) fn path(&self) -> Option<&Path> {
            Some(&self.path)
        }

        pub(crate) fn set_watch(&mut self, enabled: bool, controls: &[&str]) {
            debug_assert!(
                !enabled
                    || (controls.len() <= 64
                        && controls.iter().enumerate().all(|(index, control)| {
                            !control.is_empty()
                                && control.len() <= 256
                                && !controls[..index].contains(control)
                        }))
            );
            let controls = if enabled { controls } else { &[] };
            if self.watch.enabled == enabled
                && self.watch.controls.len() == controls.len()
                && self
                    .watch
                    .controls
                    .iter()
                    .all(|control| controls.contains(&control.as_str()))
            {
                return;
            }
            self.watch.enabled = enabled;
            self.watch.controls.clear();
            self.watch
                .controls
                .extend(controls.iter().map(|id| (*id).to_owned()));
            self.control_changes
                .retain(|control, _| controls.contains(&control.as_str()));
            if !enabled {
                self.changes.clear();
                if let Some(connection) = &mut self.connection {
                    connection.discard_changes_through = connection.input.len();
                }
            }
            self.pump();
        }

        #[cfg(test)]
        fn set_watching(&mut self, enabled: bool) {
            self.set_watch(enabled, &[]);
        }

        pub(crate) fn take_changes(&mut self) -> Vec<SemanticChange> {
            std::mem::take(&mut self.changes)
        }

        pub(crate) fn take_control_changes(&mut self) -> BTreeMap<String, Vec<SemanticChange>> {
            std::mem::take(&mut self.control_changes)
        }

        pub(crate) fn condition_ready(&self) -> Result<bool> {
            if !self.recoverable_failure
                && let Some(failure) = self.failure()
            {
                bail!("application semantic provider is unavailable: {failure}");
            }
            Ok(self.is_ready())
        }

        pub(crate) fn pump(&mut self) {
            if let Some(connection) = &mut self.connection {
                let result = flush_control(connection, &self.watch).and_then(|()| {
                    read_messages(
                        connection,
                        &self.watch,
                        &mut self.changes,
                        &mut self.control_changes,
                        None,
                    )
                });
                match result {
                    Ok(_) if !connection.eof || connection.reply.is_some() => return,
                    Ok(_) => {
                        self.failure =
                            Some("application semantic provider disconnected".to_owned());
                    }
                    Err(error) => {
                        self.changes.clear();
                        self.control_changes.clear();
                        self.failure = Some(format!("{error:#}"));
                    }
                }
                self.connection = None;
                self.recoverable_failure = true;
            }
            for _ in 0..16 {
                match self.listener.accept() {
                    Ok((stream, _)) => {
                        if let Err(error) = stream.set_nonblocking(true) {
                            self.failure = Some(format!(
                                "configure application semantic connection: {error}"
                            ));
                            self.recoverable_failure = false;
                            return;
                        }
                        self.pending = Some(PendingConnection {
                            stream,
                            input: Vec::new(),
                            accepted_at: Instant::now(),
                        });
                    }
                    Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                    Err(error) => {
                        self.failure =
                            Some(format!("accept application semantic connection: {error}"));
                        self.recoverable_failure = false;
                        return;
                    }
                }
            }
            if self.pending.is_none() {
                return;
            }

            let read = read_handshake(self.pending.as_mut().expect("pending connection exists"));
            match read {
                Ok(HandshakeRead::Pending) => {}
                Ok(HandshakeRead::Closed) => {
                    self.pending = None;
                    self.failure = Some(
                        "application disconnected before completing the semantic handshake"
                            .to_owned(),
                    );
                    self.recoverable_failure = false;
                }
                Ok(HandshakeRead::Hello(hello)) => {
                    if let Err(error) = self.finish_handshake(hello) {
                        self.pending = None;
                        self.connection = None;
                        self.failure = Some(format!("{error:#}"));
                        self.recoverable_failure = false;
                    }
                }
                Err(error) => {
                    self.pending = None;
                    self.failure = Some(format!("{error:#}"));
                    self.recoverable_failure = false;
                }
            }
        }

        pub(crate) fn snapshot(
            &mut self,
            timeout: Duration,
            pump_session: impl FnMut() -> Result<bool>,
        ) -> Result<Option<Value>> {
            self.snapshot_with_mode(timeout, pump_session, false)
                .map(|(snapshot, _)| snapshot)
        }

        pub(crate) fn snapshot_probe(
            &mut self,
            timeout: Duration,
            pump_session: impl FnMut() -> Result<bool>,
        ) -> Result<(Option<Value>, bool)> {
            self.snapshot_with_mode(timeout, pump_session, true)
        }

        fn snapshot_with_mode(
            &mut self,
            timeout: Duration,
            mut pump_session: impl FnMut() -> Result<bool>,
            probe: bool,
        ) -> Result<(Option<Value>, bool)> {
            if timeout.is_zero() {
                bail!("semantic snapshot timeout must be greater than zero");
            }
            let deadline = Instant::now() + timeout;
            if probe {
                self.pump();
                if pump_session()? {
                    bail!("semantic condition target has exited");
                }
                if Instant::now() >= deadline {
                    bail!("application semantic snapshot timed out");
                }
                if !self.condition_ready()? {
                    return Ok((None, false));
                }
            } else if !self.wait_for_provider(deadline, &mut pump_session)? {
                return Ok((None, false));
            }
            let events = self
                .connection
                .as_ref()
                .is_some_and(|connection| connection.capabilities.contains("semantic.events"));
            if !self.supports_snapshot() {
                if probe {
                    bail!(
                        "application semantic provider does not support semantic.snapshot; use a provider with semantic snapshot support"
                    );
                }
                return Ok((None, events));
            }
            self.request_value(Operation::Snapshot, deadline, &mut pump_session)
                .map(|snapshot| (Some(snapshot), events))
        }

        pub(crate) fn action(
            &mut self,
            action: crate::session::SemanticAction,
            control: &str,
            element: Option<u64>,
            timeout: Duration,
            mut pump_session: impl FnMut() -> Result<bool>,
        ) -> Result<crate::session::SemanticActionResult> {
            crate::session::validate_semantic_action(control, element, timeout)?;
            let deadline = Instant::now() + timeout;
            let deadline_unix_ms = super::deadline_unix_ms(timeout)?;
            if !self
                .wait_for_provider(deadline, &mut pump_session)
                .context("prepare application semantic action")?
            {
                bail!("application semantic action requires a connected provider");
            }
            self.dispatch_action(
                action,
                control,
                element,
                deadline,
                deadline_unix_ms,
                pump_session,
            )
        }

        pub(crate) fn selector_action(
            &mut self,
            action: crate::session::SemanticAction,
            timeout: Duration,
            mut pump_session: impl FnMut() -> Result<bool>,
            resolve: impl FnOnce(&Value) -> Result<(&str, u64)>,
        ) -> Result<crate::session::SemanticActionResult> {
            let deadline = Instant::now() + timeout;
            let deadline_unix_ms = super::deadline_unix_ms(timeout)?;
            let (snapshot, _) = self.snapshot_probe(timeout, &mut pump_session)?;
            let snapshot = snapshot.context("no connected semantic provider")?;
            let (control, element) = resolve(&snapshot)?;
            crate::session::validate_semantic_identity(control, Some(element))?;
            if pump_session()? {
                bail!("semantic action target has exited");
            }
            // Do not pump the host or wait for a provider here: either can accept
            // a replacement that reuses the snapshot's control and element IDs.
            // start_request checks EOF on the original socket before writing.
            self.dispatch_action(
                action,
                control,
                Some(element),
                deadline,
                deadline_unix_ms,
                pump_session,
            )
        }

        fn dispatch_action(
            &mut self,
            action: crate::session::SemanticAction,
            control: &str,
            element: Option<u64>,
            deadline: Instant,
            deadline_unix_ms: u64,
            mut pump_session: impl FnMut() -> Result<bool>,
        ) -> Result<crate::session::SemanticActionResult> {
            let operation = Operation::Action {
                action,
                control,
                element,
                deadline_unix_ms,
            };
            let value = self.request_value(operation, deadline, &mut pump_session)?;
            let result = (|| {
                let result: crate::session::SemanticActionResult = serde_json::from_value(value)
                    .context("parse application semantic action result")?;
                crate::session::validate_semantic_action_result(&result, action, control, element)?;
                if Instant::now() >= deadline {
                    bail!("application semantic action timed out");
                }
                Ok(result)
            })();
            if let Err(error) = &result {
                self.abort_snapshot(&error.to_string());
            }
            result.map_err(|error| operation.uncertain(error))
        }

        fn wait_for_provider(
            &mut self,
            deadline: Instant,
            pump_session: &mut impl FnMut() -> Result<bool>,
        ) -> Result<bool> {
            self.pump();
            if !self.is_ready() && self.pending.is_none() {
                if !self.recoverable_failure
                    && let Some(failure) = self.failure()
                {
                    bail!("application semantic provider is unavailable: {failure}");
                }
                if self.failure().is_none() {
                    return Ok(false);
                }
            }
            loop {
                self.pump();
                if !self.is_ready()
                    && self.pending.is_none()
                    && !self.recoverable_failure
                    && let Some(failure) = self.failure()
                {
                    bail!("application semantic provider is unavailable: {failure}");
                }
                if pump_session()? {
                    bail!("session ended before its application semantic provider became ready");
                }
                if Instant::now() >= deadline {
                    let detail = self
                        .failure()
                        .map(|failure| format!(": {failure}"))
                        .unwrap_or_default();
                    let message =
                        format!("timed out waiting for application semantic provider{detail}");
                    self.abort_snapshot(&message);
                    bail!(message);
                }
                if self.is_ready() {
                    break;
                }
                sleep_until(deadline, Duration::from_millis(10));
            }

            Ok(true)
        }

        fn request_value(
            &mut self,
            operation: Operation<'_>,
            deadline: Instant,
            pump_session: &mut impl FnMut() -> Result<bool>,
        ) -> Result<Value> {
            let id = self.start_request(operation, deadline)?;
            loop {
                if Instant::now() >= deadline {
                    let message = format!("application semantic {} timed out", operation.name());
                    self.abort_snapshot(&message);
                    return Err(operation.uncertain(anyhow!(message)));
                }
                match self
                    .poll_request(id, deadline)
                    .map_err(|error| operation.uncertain(error))?
                {
                    SnapshotPoll::Pending => {}
                    SnapshotPoll::Result(value) => return Ok(value),
                    SnapshotPoll::Error { code, message } => {
                        bail!(
                            "application semantic {} failed ({code}): {message}",
                            operation.name()
                        );
                    }
                }
                let ended = match pump_session() {
                    Ok(ended) => ended,
                    Err(error) => {
                        self.abort_snapshot(&error.to_string());
                        return Err(operation.uncertain(error));
                    }
                };
                if ended {
                    return match self
                        .poll_request(id, deadline)
                        .map_err(|error| operation.uncertain(error))?
                    {
                        SnapshotPoll::Result(value) => Ok(value),
                        SnapshotPoll::Error { code, message } => {
                            bail!(
                                "application semantic {} failed ({code}): {message}",
                                operation.name()
                            )
                        }
                        SnapshotPoll::Pending => {
                            let message = format!(
                                "session ended while answering application semantic {}",
                                operation.name()
                            );
                            self.abort_snapshot(&message);
                            Err(operation.uncertain(anyhow!(message)))
                        }
                    };
                }
                sleep_until(deadline, Duration::from_millis(10));
            }
        }

        fn is_ready(&self) -> bool {
            self.connection
                .as_ref()
                .is_some_and(|connection| connection.ready)
        }

        fn failure(&self) -> Option<&str> {
            self.failure.as_deref()
        }

        fn supports_snapshot(&self) -> bool {
            self.connection
                .as_ref()
                .is_some_and(|connection| connection.capabilities.contains("semantic.snapshot"))
        }

        #[cfg(test)]
        fn start_snapshot(&mut self, deadline: Instant) -> Result<u64> {
            self.start_request(Operation::Snapshot, deadline)
        }

        fn start_request(&mut self, operation: Operation<'_>, deadline: Instant) -> Result<u64> {
            if Instant::now() >= deadline {
                bail!("application semantic {} timed out", operation.name());
            }
            let connection = self.connection.as_mut().ok_or_else(|| {
                anyhow!(
                    "application semantic provider is not ready{}",
                    self.failure
                        .as_deref()
                        .map(|failure| format!(": {failure}"))
                        .unwrap_or_default()
                )
            })?;
            if !connection.capabilities.contains(operation.capability())
                || !connection.capabilities.contains("semantic.snapshot")
            {
                bail!(
                    "application {} does not support semantic {}",
                    connection.application.identity(),
                    operation.name()
                );
            }
            if connection.pending_id.is_some() {
                bail!("application semantic is already in progress");
            }

            // Consume idle traffic before assigning an id. A partial idle frame cannot
            // become a reply merely because a request starts later.
            let result = (|| {
                loop {
                    if Instant::now() >= deadline {
                        bail!("application semantic {} timed out", operation.name());
                    }
                    flush_control(connection, &self.watch)?;
                    let drained = read_messages(
                        connection,
                        &self.watch,
                        &mut self.changes,
                        &mut self.control_changes,
                        Some(deadline),
                    )?;
                    if connection.eof {
                        bail!("application semantic provider disconnected");
                    }
                    if drained && connection.control.is_none() {
                        break;
                    }
                    sleep_until(deadline, Duration::from_millis(1));
                }
                connection.input_before_request = connection
                    .input
                    .iter()
                    .any(|byte| !byte.is_ascii_whitespace());
                let id = connection.next_id;
                connection.next_id = connection.next_id.wrapping_add(1);
                let request = match operation {
                    Operation::Snapshot => ProviderRequest::Snapshot { id },
                    Operation::Action {
                        action,
                        control,
                        element,
                        deadline_unix_ms,
                    } => {
                        super::remaining(deadline_unix_ms)
                            .context("application semantic action expired before dispatch")?;
                        ProviderRequest::Action {
                            id,
                            action,
                            control,
                            element,
                            deadline_unix_ms,
                        }
                    }
                };
                write_json_line_until(&mut connection.stream, &request, deadline)
                    .map_err(|error| operation.uncertain(error))?;
                connection.pending_id = Some(id);
                Ok(id)
            })();
            if let Err(error) = &result {
                self.changes.clear();
                self.control_changes.clear();
                self.failure = Some(error.to_string());
                self.recoverable_failure = true;
                self.connection = None;
            }
            result
        }

        #[cfg(test)]
        fn poll_snapshot(&mut self, id: u64, deadline: Instant) -> Result<SnapshotPoll> {
            self.poll_request(id, deadline)
        }

        fn poll_request(&mut self, id: u64, deadline: Instant) -> Result<SnapshotPoll> {
            let connection = self
                .connection
                .as_mut()
                .context("application semantic provider disconnected")?;
            let result = poll_snapshot(
                connection,
                id,
                deadline,
                &self.watch,
                &mut self.changes,
                &mut self.control_changes,
            );
            if let Err(error) = &result {
                self.changes.clear();
                self.control_changes.clear();
                self.failure = Some(error.to_string());
                self.recoverable_failure = true;
                self.connection = None;
            }
            result
        }

        fn abort_snapshot(&mut self, message: &str) {
            self.failure = Some(message.to_owned());
            self.recoverable_failure = true;
            self.pending = None;
            self.connection = None;
        }

        fn finish_handshake(&mut self, hello: Hello) -> Result<()> {
            if hello.kind != "hello" {
                bail!("first application semantic message must be a hello");
            }
            if hello.protocol_version != PROTOCOL_VERSION {
                bail!(
                    "unsupported application semantic protocol version {}",
                    hello.protocol_version
                );
            }
            if hello.application.name.is_empty() {
                bail!("application semantic hello requires a nonempty application name");
            }
            if hello.capabilities.iter().any(String::is_empty) {
                bail!("application semantic capabilities must not be empty");
            }
            let capabilities = hello.capabilities.into_iter().collect::<BTreeSet<_>>();
            let pending = self.pending.take().expect("pending connection exists");
            pending
                .stream
                .set_nonblocking(true)
                .context("set application semantic connection nonblocking")?;
            self.connection = Some(Connection {
                stream: pending.stream,
                input: Vec::new(),
                input_start: 0,
                scanned: 0,
                input_before_request: false,
                discard_changes_through: 0,
                application: hello.application,
                capabilities,
                next_id: 1,
                pending_id: None,
                reply: None,
                eof: false,
                ready: false,
                watch: WatchState::default(),
                control: Some(ControlWrite {
                    bytes: Cow::Borrowed(READY),
                    written: 0,
                    deadline: Instant::now() + HANDSHAKE_WRITE_TIMEOUT,
                    watch: None,
                }),
            });
            self.failure = None;
            self.recoverable_failure = false;
            flush_control(
                self.connection.as_mut().expect("connection exists"),
                &self.watch,
            )?;
            Ok(())
        }
    }

    impl Drop for Host {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    fn read_handshake(pending: &mut PendingConnection) -> Result<HandshakeRead> {
        if pending.accepted_at.elapsed() >= HANDSHAKE_TIMEOUT {
            bail!("application semantic handshake timed out");
        }
        let mut chunk = [0_u8; 4096];
        for _ in 0..MAX_READ_BYTES_PER_PUMP / 4096 {
            match pending.stream.read(&mut chunk) {
                Ok(0) => return Ok(HandshakeRead::Closed),
                Ok(length) => {
                    pending.input.extend_from_slice(&chunk[..length]);
                    if pending.input.len() > MAX_MESSAGE_BYTES {
                        bail!("application semantic hello exceeds {MAX_MESSAGE_BYTES} bytes");
                    }
                    if let Some(newline) = pending.input.iter().position(|byte| *byte == b'\n') {
                        if pending.input[newline + 1..]
                            .iter()
                            .any(|byte| !byte.is_ascii_whitespace())
                        {
                            bail!("application sent semantic data before the handshake completed");
                        }
                        let hello = serde_json::from_slice(&pending.input[..newline])
                            .context("parse application semantic hello")?;
                        return Ok(HandshakeRead::Hello(hello));
                    }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    return Ok(HandshakeRead::Pending);
                }
                Err(error) => return Err(error).context("read application semantic hello"),
            }
            if pending.accepted_at.elapsed() >= HANDSHAKE_TIMEOUT {
                bail!("application semantic handshake timed out");
            }
        }
        Ok(HandshakeRead::Pending)
    }

    fn flush_control(connection: &mut Connection, desired: &WatchState) -> Result<()> {
        // Finish partial frames before sending a replacement watch, without blocking.
        for _ in 0..4 {
            if connection.control.is_none() {
                let enhanced = connection.capabilities.contains("semantic.controls");
                if !connection.ready
                    || !connection.capabilities.contains("semantic.events")
                    || (connection.watch.enabled == desired.enabled
                        && (!enhanced || connection.watch.controls == desired.controls))
                {
                    return Ok(());
                }
                let watch = WatchState {
                    enabled: desired.enabled,
                    controls: if enhanced {
                        desired.controls.clone()
                    } else {
                        Vec::new()
                    },
                };
                let bytes = if watch.controls.is_empty() {
                    Cow::Borrowed(if watch.enabled { WATCH } else { UNWATCH })
                } else {
                    let mut bytes = serde_json::to_vec(&WatchRequest {
                        kind: "semantic.watch",
                        enabled: watch.enabled,
                        controls: &watch.controls,
                    })
                    .context("encode application semantic watch")?;
                    bytes.push(b'\n');
                    Cow::Owned(bytes)
                };
                connection.control = Some(ControlWrite {
                    bytes,
                    written: 0,
                    deadline: Instant::now() + HANDSHAKE_WRITE_TIMEOUT,
                    watch: Some(watch),
                });
            }
            let control = connection.control.as_mut().expect("control exists");
            if Instant::now() >= control.deadline {
                bail!("timed out writing application semantic control message");
            }
            match connection.stream.write(&control.bytes[control.written..]) {
                Ok(0) => bail!("application disconnected while writing semantic control message"),
                Ok(length) => control.written += length,
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(error) => {
                    return Err(error).context("write application semantic control message");
                }
            }
            if control.written == control.bytes.len() {
                if let Some(watch) = control.watch.take() {
                    connection.watch = watch;
                } else {
                    connection.ready = true;
                }
                connection.control = None;
            }
        }
        Ok(())
    }

    // Returns true only after reaching WouldBlock or EOF, not after exhausting
    // the per-turn work budget. Retain partial frames and replies across pumps.
    fn read_messages(
        connection: &mut Connection,
        watch: &WatchState,
        changes: &mut Vec<SemanticChange>,
        control_changes: &mut BTreeMap<String, Vec<SemanticChange>>,
        deadline: Option<Instant>,
    ) -> Result<bool> {
        let mut read_bytes = 0;
        let mut messages = 0;
        let mut drained = false;
        let mut chunk = [0_u8; 4096];
        loop {
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                bail!("application semantic request timed out");
            }
            if messages == MAX_MESSAGES_PER_PUMP {
                break;
            }
            if let Some(offset) = connection.input[connection.scanned..]
                .iter()
                .position(|byte| *byte == b'\n')
            {
                let newline = connection.scanned + offset;
                if newline + 1 - connection.input_start > MAX_MESSAGE_BYTES {
                    bail!("application semantic message exceeds {MAX_MESSAGE_BYTES} bytes");
                }
                if connection.input[connection.input_start..newline]
                    .iter()
                    .all(u8::is_ascii_whitespace)
                {
                    connection.input_start = newline + 1;
                    connection.scanned = newline + 1;
                    connection.input_before_request = false;
                    messages += 1;
                    continue;
                }
                let message = serde_json::from_slice::<SnapshotReply>(
                    &connection.input[connection.input_start..newline],
                )
                .context("parse application semantic message")?;
                if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                    bail!("application semantic request timed out");
                }
                match message {
                    SnapshotReply::Changed {
                        changes: incoming,
                        control,
                    } => {
                        if !connection.capabilities.contains("semantic.events") {
                            bail!(
                                "application sent semantic changes without negotiating semantic.events"
                            );
                        }
                        if control.is_some() {
                            if !connection.capabilities.contains("semantic.controls") {
                                bail!(
                                    "application sent control changes without negotiating semantic.controls"
                                );
                            }
                            if incoming.values[..incoming.len].contains(&SemanticChange::Baseline) {
                                bail!("application sent a per-control semantic baseline");
                            }
                        }
                        if watch.enabled
                            && connection.watch.enabled
                            && connection.input_start >= connection.discard_changes_through
                        {
                            let target = match control {
                                Some(control)
                                    if watch.controls.contains(&control)
                                        && connection.watch.controls.contains(&control) =>
                                {
                                    Some(control_changes.entry(control).or_default())
                                }
                                // A replacement watch can leave old private replies in flight.
                                Some(_) => None,
                                None => Some(&mut *changes),
                            };
                            if let Some(target) = target {
                                for &change in &incoming.values[..incoming.len] {
                                    if !target.contains(&change) {
                                        target.push(change);
                                    }
                                }
                            }
                        }
                    }
                    reply => {
                        let id = connection
                            .pending_id
                            .context("application sent an unsolicited semantic response")?;
                        if connection.input_before_request || connection.reply.is_some() {
                            bail!("application sent an unsolicited or duplicate semantic response");
                        }
                        connection.reply = Some(match reply {
                            SnapshotReply::Result {
                                id: response_id,
                                value,
                            } if response_id == id => SnapshotPoll::Result(value),
                            SnapshotReply::Error {
                                id: response_id,
                                error,
                            } if response_id == id => SnapshotPoll::Error {
                                code: error.code,
                                message: error.message,
                            },
                            SnapshotReply::Result {
                                id: response_id, ..
                            }
                            | SnapshotReply::Error {
                                id: response_id, ..
                            } => {
                                bail!(
                                    "application semantic response id {response_id} does not match request id {id}"
                                );
                            }
                            SnapshotReply::Changed { .. } => unreachable!(),
                        });
                    }
                }
                connection.input_before_request = false;
                connection.input_start = newline + 1;
                connection.scanned = newline + 1;
                messages += 1;
                continue;
            }
            connection.scanned = connection.input.len();
            if connection.input.len() - connection.input_start >= MAX_MESSAGE_BYTES {
                bail!("application semantic message exceeds {MAX_MESSAGE_BYTES} bytes");
            }
            if read_bytes >= MAX_READ_BYTES_PER_PUMP || connection.eof {
                drained = connection.eof;
                break;
            }
            let available = chunk.len().min(MAX_READ_BYTES_PER_PUMP - read_bytes);
            match connection.stream.read(&mut chunk[..available]) {
                Ok(0) => {
                    connection.eof = true;
                    if connection.input[connection.input_start..]
                        .iter()
                        .any(|byte| !byte.is_ascii_whitespace())
                    {
                        bail!("application disconnected during a semantic message");
                    }
                    connection.input_start = connection.input.len();
                    connection.scanned = connection.input.len();
                }
                Ok(length) => {
                    connection.input.extend_from_slice(&chunk[..length]);
                    if !watch.enabled {
                        connection.discard_changes_through = connection.input.len();
                    }
                    read_bytes += length;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    drained = true;
                    break;
                }
                Err(error) => return Err(error).context("read application semantic message"),
            }
        }
        if connection.input_start != 0 {
            connection.input.drain(..connection.input_start);
            connection.scanned -= connection.input_start;
            connection.discard_changes_through = connection
                .discard_changes_through
                .saturating_sub(connection.input_start);
            connection.input_start = 0;
        }
        Ok(drained)
    }

    fn poll_snapshot(
        connection: &mut Connection,
        id: u64,
        deadline: Instant,
        watch: &WatchState,
        changes: &mut Vec<SemanticChange>,
        control_changes: &mut BTreeMap<String, Vec<SemanticChange>>,
    ) -> Result<SnapshotPoll> {
        if connection.pending_id != Some(id) {
            bail!("application semantic request {id} is not in progress");
        }
        flush_control(connection, watch)?;
        read_messages(connection, watch, changes, control_changes, Some(deadline))?;
        if let Some(reply) = connection.reply.take() {
            connection.pending_id = None;
            return Ok(reply);
        }
        if connection.eof {
            bail!("application disconnected while answering semantic {id}");
        }
        Ok(SnapshotPoll::Pending)
    }

    #[cfg(test)]
    fn write_json_line(writer: &mut impl Write, message: &impl Serialize) -> Result<()> {
        serde_json::to_writer(&mut *writer, message)
            .context("write application semantic message")?;
        writer
            .write_all(b"\n")
            .context("write application semantic newline")?;
        writer.flush().context("flush application semantic message")
    }

    fn write_json_line_until(
        stream: &mut UnixStream,
        message: &impl Serialize,
        deadline: Instant,
    ) -> Result<()> {
        let mut bytes =
            serde_json::to_vec(message).context("encode application semantic message")?;
        bytes.push(b'\n');
        let mut written = 0;
        while written < bytes.len() {
            if Instant::now() >= deadline {
                bail!("timed out writing application semantic request");
            }
            match stream.write(&bytes[written..]) {
                Ok(0) => bail!("application disconnected while writing semantic request"),
                Ok(length) => written += length,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(
                        deadline
                            .saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(1)),
                    );
                }
                Err(error) => return Err(error).context("write application semantic request"),
            }
        }
        if Instant::now() >= deadline {
            bail!("timed out writing application semantic request");
        }
        Ok(())
    }

    fn sleep_until(deadline: Instant, interval: Duration) {
        thread::sleep(
            deadline
                .saturating_duration_since(Instant::now())
                .min(interval),
        );
    }

    pub(crate) fn request<Request, Response>(
        socket: &Path,
        request: &Request,
        timeout: Duration,
    ) -> Result<Response>
    where
        Request: Serialize,
        Response: DeserializeOwned,
    {
        crate::runtime::ensure_socket_path(socket, "session socket")?;
        let deadline = Instant::now() + timeout;
        let mut stream = connect_until(socket, deadline).with_context(|| {
            format!("connect to session at {}; is it running?", socket.display())
        })?;
        let request = serde_json::to_vec(request).context("encode session semantic request")?;
        write_until(&mut stream, &request, deadline)?;
        stream
            .shutdown(std::net::Shutdown::Write)
            .context("finish session semantic request")?;
        let bytes = read_until_close(&mut stream, deadline)?;
        let response = serde_json::from_slice(&bytes).context("read session semantic response")?;
        if Instant::now() >= deadline {
            bail!("timed out parsing session semantic response");
        }
        Ok(response)
    }

    fn write_until(stream: &mut UnixStream, bytes: &[u8], deadline: Instant) -> Result<()> {
        let mut written = 0;
        while written < bytes.len() {
            if Instant::now() >= deadline {
                bail!("timed out writing session semantic request");
            }
            match stream.write(&bytes[written..]) {
                Ok(0) => bail!("session closed while writing semantic request"),
                Ok(length) => written += length,
                Err(error) if error.kind() == ErrorKind::WouldBlock => sleep_until_io(deadline),
                Err(error) => return Err(error).context("write session semantic request"),
            }
        }
        Ok(())
    }

    fn read_until_close(stream: &mut UnixStream, deadline: Instant) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut chunk = [0_u8; 4096];
        loop {
            if Instant::now() >= deadline {
                bail!("timed out waiting for session semantic response");
            }
            match stream.read(&mut chunk) {
                Ok(0) => return Ok(bytes),
                Ok(length) => {
                    bytes.extend_from_slice(&chunk[..length]);
                    if bytes.len() > MAX_SESSION_RESPONSE_BYTES {
                        bail!("session response exceeds {MAX_SESSION_RESPONSE_BYTES} bytes");
                    }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => sleep_until_io(deadline),
                Err(error) => return Err(error).context("read session semantic response"),
            }
        }
    }

    fn sleep_until_io(deadline: Instant) {
        thread::sleep(
            deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(5)),
        );
    }

    fn connect_until(path: &Path, deadline: Instant) -> Result<UnixStream> {
        let path_bytes = path.as_os_str().as_bytes();
        let mut address = unsafe { std::mem::zeroed::<libc::sockaddr_un>() };
        if path_bytes.len() >= address.sun_path.len() {
            bail!("session socket path is too long: {}", path.display());
        }
        address.sun_family = libc::AF_UNIX as _;
        for (target, source) in address.sun_path.iter_mut().zip(path_bytes) {
            *target = *source as libc::c_char;
        }
        let address_len = (std::mem::offset_of!(libc::sockaddr_un, sun_path) + path_bytes.len() + 1)
            as libc::socklen_t;
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        {
            address.sun_len = address_len as u8;
        }

        let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error()).context("create session semantic socket");
        }
        let mut fd = OwnedFd(fd);
        let flags = unsafe { libc::fcntl(fd.0, libc::F_GETFL) };
        if flags < 0
            || unsafe { libc::fcntl(fd.0, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
            || unsafe { libc::fcntl(fd.0, libc::F_SETFD, libc::FD_CLOEXEC) } < 0
        {
            return Err(std::io::Error::last_os_error())
                .context("configure session semantic socket");
        }
        let connected = unsafe {
            libc::connect(
                fd.0,
                (&raw const address).cast::<libc::sockaddr>(),
                address_len,
            )
        };
        if connected != 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::EINPROGRESS)
                && error.raw_os_error() != Some(libc::EAGAIN)
            {
                return Err(error).context("connect session semantic socket");
            }
            wait_for_connect(fd.0, deadline)?;
        }
        let fd = fd.take();
        Ok(unsafe { UnixStream::from_raw_fd(fd) })
    }

    fn wait_for_connect(fd: RawFd, deadline: Instant) -> Result<()> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("timed out connecting to session");
            }
            let timeout_ms = remaining.as_millis().clamp(1, i32::MAX as u128) as i32;
            let mut poll = libc::pollfd {
                fd,
                events: libc::POLLOUT,
                revents: 0,
            };
            let result = unsafe { libc::poll(&mut poll, 1, timeout_ms) };
            if result == 0 {
                bail!("timed out connecting to session");
            }
            if result < 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() == ErrorKind::Interrupted {
                    continue;
                }
                return Err(error).context("wait for session semantic connection");
            }
            let mut socket_error = 0_i32;
            let mut length = std::mem::size_of::<i32>() as libc::socklen_t;
            if unsafe {
                libc::getsockopt(
                    fd,
                    libc::SOL_SOCKET,
                    libc::SO_ERROR,
                    (&raw mut socket_error).cast(),
                    &mut length,
                )
            } != 0
            {
                return Err(std::io::Error::last_os_error())
                    .context("inspect session semantic connection");
            }
            if socket_error != 0 {
                return Err(std::io::Error::from_raw_os_error(socket_error))
                    .context("connect session semantic socket");
            }
            return Ok(());
        }
    }

    struct OwnedFd(RawFd);

    impl OwnedFd {
        fn take(&mut self) -> RawFd {
            std::mem::replace(&mut self.0, -1)
        }
    }

    impl Drop for OwnedFd {
        fn drop(&mut self) {
            if self.0 >= 0 {
                unsafe {
                    libc::close(self.0);
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use std::io::{BufRead, BufReader};
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};
        use std::thread;
        use std::time::Instant;

        use super::*;

        #[test]
        fn actions_reject_missing_incapable_and_invalid_targets_without_dispatch() {
            use crate::session::SemanticAction::Activate;

            let mut host = Host::bind().unwrap();
            assert!(
                host.action(Activate, "submit", None, Duration::from_secs(1), || Ok(
                    false
                ))
                .unwrap_err()
                .to_string()
                .contains("connected provider")
            );
            for capabilities in [&["semantic.snapshot"][..], &["semantic.actions"][..]] {
                let mut host = Host::bind().unwrap();
                let mut peer = capability_peer(&mut host, capabilities);
                let error = host
                    .action(Activate, "submit", None, Duration::from_secs(1), || {
                        Ok(false)
                    })
                    .unwrap_err();
                assert!(
                    error
                        .to_string()
                        .contains("does not support semantic action")
                );
                peer.get_mut().set_nonblocking(true).unwrap();
                assert_eq!(
                    peer.read_line(&mut String::new()).unwrap_err().kind(),
                    ErrorKind::WouldBlock
                );
            }
            let mut host = Host::bind().unwrap();
            let mut peer = capability_peer(&mut host, &["semantic.snapshot", "semantic.actions"]);
            for (control, element) in [
                ("".to_owned(), None),
                ("é".repeat(129), None),
                ("submit".to_owned(), Some(9_007_199_254_740_992)),
            ] {
                assert!(
                    host.action(Activate, &control, element, Duration::from_secs(1), || Ok(
                        false
                    ))
                    .is_err()
                );
            }
            peer.get_mut().set_nonblocking(true).unwrap();
            assert_eq!(
                peer.read_line(&mut String::new()).unwrap_err().kind(),
                ErrorKind::WouldBlock
            );
        }

        #[test]
        fn action_success_requires_a_strict_matching_safe_result() {
            use crate::session::SemanticAction::Activate;

            let invalid = [
                serde_json::json!({"action":"focus","control":"submit","element":42}),
                serde_json::json!({"action":"activate","control":"Submit","element":42}),
                serde_json::json!({"action":"activate","control":"submit","element":43}),
                serde_json::json!({"action":"activate","control":"submit","element":9_007_199_254_740_992_u64}),
                serde_json::json!({"action":"activate","control":"submit","element":-1}),
                serde_json::json!({"action":"activate","control":"submit","element":42.5}),
                serde_json::json!({"action":"activate","control":"submit"}),
                serde_json::json!({"action":"activate","control":"submit","element":42,"extra":true}),
                Value::Null,
            ];
            for value in invalid {
                let mut host = Host::bind().unwrap();
                let mut peer =
                    capability_peer(&mut host, &["semantic.snapshot", "semantic.actions"]);
                let application = thread::spawn(move || {
                    let request = read_provider_message(&mut peer);
                    assert_eq!(request["type"], "semantic.action");
                    assert_eq!(request["action"], "activate");
                    assert_eq!(request["control"], "submit");
                    assert_eq!(request["element"], 42);
                    assert!(
                        request["deadlineUnixMs"].as_u64().unwrap()
                            > super::super::unix_time_ms().unwrap()
                    );
                    write_json_line(
                        peer.get_mut(),
                        &serde_json::json!({"type":"result","id":request["id"],"value":value}),
                    )
                    .unwrap();
                });
                let error = host
                    .action(Activate, "submit", Some(42), Duration::from_secs(1), || {
                        Ok(false)
                    })
                    .unwrap_err();
                assert!(
                    error
                        .to_string()
                        .contains("semantic action outcome is unknown")
                );
                assert!(!host.is_ready());
                application.join().unwrap();
            }
        }

        #[test]
        fn actions_preserve_partial_watch_frames_and_interleaved_changes() {
            use crate::session::SemanticAction::Focus;

            let mut host = Host::bind().unwrap();
            host.set_watch(true, &["old"]);
            let mut peer = capability_peer(
                &mut host,
                &[
                    "semantic.snapshot",
                    "semantic.actions",
                    "semantic.events",
                    "semantic.controls",
                ],
            );
            read_provider_message(&mut peer);
            let bytes =
                b"{\"type\":\"semantic.watch\",\"enabled\":true,\"controls\":[\"middle\"]}\n";
            let written = bytes.len() / 2;
            let connection = host.connection.as_mut().unwrap();
            connection.stream.write_all(&bytes[..written]).unwrap();
            connection.control = Some(ControlWrite {
                bytes: Cow::Borrowed(bytes),
                written,
                deadline: Instant::now() + Duration::from_secs(1),
                watch: Some(WatchState {
                    enabled: true,
                    controls: vec!["middle".to_owned()],
                }),
            });
            host.watch.controls = vec!["submit".to_owned()];
            let application = thread::spawn(move || {
                assert_eq!(
                    read_provider_message(&mut peer)["controls"],
                    serde_json::json!(["middle"])
                );
                assert_eq!(
                    read_provider_message(&mut peer)["controls"],
                    serde_json::json!(["submit"])
                );
                let request = read_provider_message(&mut peer);
                assert_eq!(request["type"], "semantic.action");
                assert_eq!(request["action"], "focus");
                assert!(request.get("element").is_none());
                peer.get_mut().write_all(
                    format!(
                        "{{\"type\":\"semantic.changed\",\"control\":\"submit\",\"changes\":[\"focused\"]}}\n\
                         {{\"type\":\"result\",\"id\":{},\"value\":{{\"action\":\"focus\",\"control\":\"submit\",\"element\":42}}}}\n\
                         {{\"type\":\"semantic.changed\",\"changes\":[\"updated\"]}}\n",
                        request["id"]
                    ).as_bytes()
                ).unwrap();
            });
            let result = host
                .action(Focus, "submit", None, Duration::from_secs(1), || Ok(false))
                .unwrap();
            assert_eq!(result.action, Focus);
            assert_eq!(result.control, "submit");
            assert_eq!(result.element, 42);
            assert_eq!(host.take_changes(), vec![SemanticChange::Updated]);
            assert_eq!(
                host.take_control_changes(),
                BTreeMap::from([("submit".to_owned(), vec![SemanticChange::Focused])])
            );
            application.join().unwrap();
        }

        #[test]
        fn a_replacement_provider_cannot_receive_an_action_from_an_old_snapshot() {
            use crate::session::SemanticAction::Activate;

            let mut host = Host::bind().unwrap();
            let mut peer = capability_peer(&mut host, &["semantic.snapshot", "semantic.actions"]);
            let path = host.path().unwrap().to_owned();
            let application = thread::spawn(move || {
                let request = read_provider_message(&mut peer);
                assert_eq!(request["type"], "semantic.snapshot");
                write_json_line(
                    peer.get_mut(),
                    &serde_json::json!({
                        "type":"result", "id":request["id"], "value":{"id":"save","element":12}
                    }),
                )
                .unwrap();
                peer
            });
            let mut replacement = UnixStream::connect(path).unwrap();
            write_json_line(
                &mut replacement,
                &serde_json::json!({
                    "type":"hello","protocolVersion":1,"application":{"name":"replacement"},
                    "capabilities":["semantic.snapshot","semantic.actions"]
                }),
            )
            .unwrap();

            let error = host
                .selector_action(
                    Activate,
                    Duration::from_secs(1),
                    || Ok(false),
                    |snapshot| {
                        // Force a disconnect after the response but before dispatch, with
                        // the replacement's handshake already queued on the listener.
                        let peer = application.join().unwrap();
                        peer.get_ref().shutdown(std::net::Shutdown::Write).unwrap();
                        Ok((
                            snapshot["id"].as_str().unwrap(),
                            snapshot["element"].as_u64().unwrap(),
                        ))
                    },
                )
                .unwrap_err();
            assert!(error.to_string().contains("disconnected"), "{error:#}");
            wait_until_ready(&mut host);
            let mut replacement = BufReader::new(replacement);
            assert_eq!(read_provider_message(&mut replacement)["type"], "ready");
            replacement.get_mut().set_nonblocking(true).unwrap();
            assert_eq!(
                replacement
                    .read_line(&mut String::new())
                    .unwrap_err()
                    .kind(),
                ErrorKind::WouldBlock
            );
        }

        #[test]
        fn dispatched_actions_are_not_replayed_after_disconnect_or_timeout() {
            use crate::session::SemanticAction::Activate;

            for disconnect in [false, true] {
                let mut host = Host::bind().unwrap();
                let mut peer =
                    capability_peer(&mut host, &["semantic.snapshot", "semantic.actions"]);
                let path = host.path().unwrap().to_owned();
                let application = thread::spawn(move || {
                    let request = read_provider_message(&mut peer);
                    assert_eq!(request["type"], "semantic.action");
                    if disconnect {
                        peer.get_ref().shutdown(std::net::Shutdown::Write).unwrap();
                    }
                    let mut replacement = UnixStream::connect(path).unwrap();
                    write_json_line(
                        &mut replacement,
                        &serde_json::json!({
                            "type":"hello","protocolVersion":1,"application":{"name":"replacement"},
                            "capabilities":["semantic.snapshot","semantic.actions"]
                        }),
                    )
                    .unwrap();
                    (peer, replacement)
                });
                let error = host
                    .action(Activate, "submit", None, Duration::from_millis(50), || {
                        Ok(false)
                    })
                    .unwrap_err();
                assert!(error.to_string().contains("outcome is unknown"));
                let (mut original, replacement) = application.join().unwrap();
                // Use the peer's bounded read timeout: a concurrent fork can briefly
                // retain the old endpoint until exec, delaying EOF without a replay.
                assert_eq!(original.read_line(&mut String::new()).unwrap(), 0);
                wait_until_ready(&mut host);
                let mut replacement = BufReader::new(replacement);
                assert_eq!(read_provider_message(&mut replacement)["type"], "ready");
                replacement.get_mut().set_nonblocking(true).unwrap();
                assert_eq!(
                    replacement
                        .read_line(&mut String::new())
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
                );
            }
        }

        #[test]
        fn an_expired_action_never_sends_a_request() {
            use crate::session::SemanticAction::Activate;

            let mut host = Host::bind().unwrap();
            let mut peer = capability_peer(&mut host, &["semantic.snapshot", "semantic.actions"]);
            let operation = Operation::Action {
                action: Activate,
                control: "submit",
                element: None,
                deadline_unix_ms: super::super::unix_time_ms().unwrap() - 1,
            };
            assert!(
                host.start_request(operation, Instant::now() + Duration::from_secs(1))
                    .unwrap_err()
                    .to_string()
                    .contains("expired before dispatch")
            );
            assert_eq!(peer.read_line(&mut String::new()).unwrap(), 0);
        }

        #[test]
        fn socket_reads_an_advertised_semantic_snapshot() {
            let mut socket = Host::bind().unwrap();
            let path = socket.path().unwrap().to_owned();
            let metadata = fs::metadata(&path).unwrap();
            assert!(metadata.file_type().is_socket());
            assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
            assert_eq!(
                path.extension().and_then(|value| value.to_str()),
                Some("semantic")
            );

            let application = thread::spawn(move || {
                let mut stream = UnixStream::connect(path).unwrap();
                write_json_line(
                    &mut stream,
                    &serde_json::json!({
                        "type": "hello",
                        "protocolVersion": 1,
                        "application": { "name": "fixture", "version": "1.0.0" },
                        "capabilities": ["semantic.snapshot"]
                    }),
                )
                .unwrap();
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                assert_eq!(
                    serde_json::from_str::<Value>(&line).unwrap(),
                    serde_json::json!({ "type": "ready", "protocolVersion": 1 })
                );
                for sequence in 1..=2 {
                    line.clear();
                    stream.read_line(&mut line).unwrap();
                    let request = serde_json::from_str::<Value>(&line).unwrap();
                    assert_eq!(request["type"], "semantic.snapshot");
                    let response = if sequence == 1 {
                        serde_json::json!({
                            "type": "error",
                            "id": request["id"],
                            "error": { "code": "NOT_READY", "message": "try again" }
                        })
                    } else {
                        serde_json::json!({
                            "type": "result",
                            "id": request["id"],
                            "value": {
                                "format": "terma-semantic-snapshot-v1",
                                "sequence": sequence,
                                "nodes": []
                            }
                        })
                    };
                    write_json_line(stream.get_mut(), &response).unwrap();
                }
            });

            let deadline = Instant::now() + Duration::from_secs(2);
            while !socket.is_ready() {
                socket.pump();
                assert!(
                    Instant::now() < deadline,
                    "semantic provider did not become ready"
                );
                thread::sleep(Duration::from_millis(1));
            }
            let first = socket
                .snapshot(Duration::from_secs(2), || Ok(false))
                .unwrap_err();
            assert!(first.to_string().contains("NOT_READY"));
            let second = socket
                .snapshot(Duration::from_secs(2), || Ok(false))
                .unwrap()
                .unwrap();
            assert_eq!(second["format"], "terma-semantic-snapshot-v1");
            assert_eq!(second["sequence"], 2);
            application.join().unwrap();
            let path = socket.path().unwrap().to_owned();
            drop(socket);
            assert!(!path.exists());
        }

        #[test]
        fn socket_returns_none_without_the_semantic_capability() {
            let mut socket = Host::bind().unwrap();
            let path = socket.path().unwrap().to_owned();
            let application = thread::spawn(move || {
                let mut stream = UnixStream::connect(path).unwrap();
                write_json_line(
                    &mut stream,
                    &serde_json::json!({
                        "type": "hello",
                        "protocolVersion": 1,
                        "application": { "name": "fixture" },
                        "capabilities": []
                    }),
                )
                .unwrap();
                let mut ready = String::new();
                let mut stream = BufReader::new(stream);
                stream.read_line(&mut ready).unwrap();
                thread::sleep(Duration::from_millis(100));
            });
            let deadline = Instant::now() + Duration::from_secs(2);
            while !socket.is_ready() {
                socket.pump();
                assert!(
                    Instant::now() < deadline,
                    "semantic provider did not become ready"
                );
                thread::sleep(Duration::from_millis(1));
            }

            assert!(
                socket
                    .snapshot(Duration::from_secs(1), || Ok(false))
                    .unwrap()
                    .is_none()
            );
            application.join().unwrap();
        }

        #[test]
        fn invalid_provider_handshakes_remain_observable() {
            let mut socket = Host::bind().unwrap();
            let path = socket.path().unwrap().to_owned();
            let application = thread::spawn(move || {
                let mut stream = UnixStream::connect(path).unwrap();
                write_json_line(
                    &mut stream,
                    &serde_json::json!({
                        "type": "hello",
                        "protocolVersion": 2,
                        "application": { "name": "fixture" },
                        "capabilities": ["semantic.snapshot"]
                    }),
                )
                .unwrap();
            });
            application.join().unwrap();

            let error = socket
                .snapshot(Duration::from_secs(1), || Ok(false))
                .unwrap_err();

            assert!(
                error
                    .to_string()
                    .contains("unsupported application semantic protocol")
            );
        }

        #[test]
        fn newer_provider_replaces_an_incomplete_handshake() {
            let mut socket = Host::bind().unwrap();
            let path = socket.path().unwrap().to_owned();
            let _silent = UnixStream::connect(&path).unwrap();
            socket.pump();
            let application = thread::spawn(move || {
                let mut stream = UnixStream::connect(path).unwrap();
                write_json_line(
                    &mut stream,
                    &serde_json::json!({
                        "type": "hello",
                        "protocolVersion": 1,
                        "application": { "name": "fixture" },
                        "capabilities": ["semantic.snapshot"]
                    }),
                )
                .unwrap();
                let mut ready = String::new();
                BufReader::new(stream).read_line(&mut ready).unwrap();
                assert!(ready.contains("\"type\":\"ready\""));
            });
            let deadline = Instant::now() + Duration::from_secs(2);

            while !socket.is_ready() {
                socket.pump();
                assert!(
                    Instant::now() < deadline,
                    "valid semantic provider was blocked by an incomplete handshake"
                );
                thread::sleep(Duration::from_millis(1));
            }

            application.join().unwrap();
        }

        #[test]
        fn provider_can_reconnect_after_a_clean_disconnect() {
            let mut socket = Host::bind().unwrap();
            let path = socket.path().unwrap().to_owned();
            let first = connect_provider(path.clone(), "first");
            wait_until_ready(&mut socket);
            first.join().unwrap();

            let deadline = Instant::now() + Duration::from_secs(2);
            while socket.is_ready() {
                socket.pump();
                assert!(
                    Instant::now() < deadline,
                    "disconnected semantic provider remained ready"
                );
                thread::sleep(Duration::from_millis(1));
            }

            let second = connect_provider(path, "second");
            wait_until_ready(&mut socket);
            assert!(socket.is_ready());
            second.join().unwrap();
        }

        #[test]
        fn snapshot_waits_for_an_established_provider_to_reconnect() {
            let mut socket = Host::bind().unwrap();
            let path = socket.path().unwrap().to_owned();
            let first = connect_provider(path.clone(), "first");
            wait_until_ready(&mut socket);
            first.join().unwrap();
            while socket.is_ready() {
                socket.pump();
                thread::sleep(Duration::from_millis(1));
            }
            let second = thread::spawn(move || {
                thread::sleep(Duration::from_millis(50));
                let mut stream = UnixStream::connect(path).unwrap();
                write_json_line(
                    &mut stream,
                    &serde_json::json!({
                        "type": "hello",
                        "protocolVersion": 1,
                        "application": { "name": "second" },
                        "capabilities": ["semantic.snapshot"]
                    }),
                )
                .unwrap();
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                line.clear();
                stream.read_line(&mut line).unwrap();
                let request = serde_json::from_str::<Value>(&line).unwrap();
                write_json_line(
                    stream.get_mut(),
                    &serde_json::json!({
                        "type": "result",
                        "id": request["id"],
                        "value": { "reconnected": true }
                    }),
                )
                .unwrap();
            });

            let snapshot = socket
                .snapshot(Duration::from_secs(1), || Ok(false))
                .unwrap()
                .unwrap();

            assert_eq!(snapshot["reconnected"], true);
            second.join().unwrap();
        }

        #[test]
        fn named_semantic_request_enforces_one_absolute_response_deadline() {
            let path = std::env::temp_dir().join(format!(
                "terma-semantic-timeout-test-{}.sock",
                std::process::id()
            ));
            let _ = fs::remove_file(&path);
            let listener = UnixListener::bind(&path).unwrap();
            let peer = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                stream.read_to_end(&mut request).unwrap();
                for byte in b"{\"ok\":true}" {
                    if stream.write_all(&[*byte]).is_err() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            });
            let started = Instant::now();

            let result = request::<Value, Value>(
                &path,
                &serde_json::json!({ "semantic": "snapshot" }),
                Duration::from_millis(50),
            );

            assert!(result.unwrap_err().to_string().contains("timed out"));
            assert!(started.elapsed() < Duration::from_millis(200));
            peer.join().unwrap();
            let _ = fs::remove_file(path);
        }

        #[test]
        fn semantic_snapshot_is_none_without_a_connected_provider() {
            let mut host = Host::bind().unwrap();
            let started = Instant::now();

            assert!(
                host.snapshot(Duration::from_secs(1), || Ok(false))
                    .unwrap()
                    .is_none()
            );
            assert!(started.elapsed() < Duration::from_millis(50));
        }

        #[test]
        fn semantic_probe_returns_disconnected_without_waiting_for_reconnect() {
            let mut host = Host::bind().unwrap();
            let peer = capability_peer(&mut host, &["semantic.snapshot", "semantic.events"]);
            // Signal EOF even if another test briefly holds the socket across fork.
            peer.get_ref().shutdown(std::net::Shutdown::Both).unwrap();
            drop(peer);
            let mut pumps = 0;

            let probe = host
                .snapshot_probe(Duration::from_secs(1), || {
                    pumps += 1;
                    Ok(false)
                })
                .unwrap();

            assert_eq!(probe, (None, false));
            assert_eq!(pumps, 1);
            assert!(host.recoverable_failure);
        }

        #[test]
        fn semantic_probe_rejects_incapable_providers_without_dispatch() {
            let mut host = Host::bind().unwrap();
            let mut peer = capability_peer(&mut host, &["semantic.events"]);

            let error = host
                .snapshot_probe(Duration::from_secs(1), || Ok(false))
                .unwrap_err();

            assert!(
                error
                    .to_string()
                    .contains("does not support semantic.snapshot")
            );
            peer.get_mut().set_nonblocking(true).unwrap();
            assert_eq!(
                peer.read_line(&mut String::new()).unwrap_err().kind(),
                ErrorKind::WouldBlock
            );
        }

        #[test]
        fn semantic_probe_keeps_null_results_and_provider_event_capabilities() {
            for events in [false, true] {
                let mut host = Host::bind().unwrap();
                let mut peer = events_peer(&mut host, events);
                let application = thread::spawn(move || {
                    let request = read_provider_message(&mut peer);
                    assert_eq!(request["type"], "semantic.snapshot");
                    write_json_line(
                        peer.get_mut(),
                        &serde_json::json!({
                            "type": "result",
                            "id": request["id"],
                            "value": null
                        }),
                    )
                    .unwrap();
                });

                let probe = host
                    .snapshot_probe(Duration::from_secs(1), || Ok(false))
                    .unwrap();

                assert_eq!(probe, (Some(Value::Null), events));
                application.join().unwrap();
            }
        }

        fn connect_provider(path: PathBuf, name: &'static str) -> thread::JoinHandle<()> {
            thread::spawn(move || {
                let mut stream = UnixStream::connect(path).unwrap();
                write_json_line(
                    &mut stream,
                    &serde_json::json!({
                        "type": "hello",
                        "protocolVersion": 1,
                        "application": { "name": name },
                        "capabilities": ["semantic.snapshot"]
                    }),
                )
                .unwrap();
                let mut ready = String::new();
                BufReader::new(stream).read_line(&mut ready).unwrap();
                assert!(ready.contains("\"type\":\"ready\""));
            })
        }

        #[test]
        fn semantic_watch_transitions_reconnect_and_clear_stale_changes() {
            let mut host = Host::bind().unwrap();
            host.set_watching(true);
            let mut peer = events_peer(&mut host, true);
            expect_watch(&mut peer, true);
            host.set_watching(true);
            peer.get_mut()
                .write_all(b"{\"type\":\"semantic.changed\",\"changes\":[\"baseline\",\"added\"")
                .unwrap();
            host.pump();
            assert!(host.take_changes().is_empty());
            peer.get_mut()
                .write_all(
                    b"]}\n{\"type\":\"semantic.changed\",\"changes\":[\"added\",\"focused\"]}\n",
                )
                .unwrap();
            host.pump();
            assert_eq!(
                host.take_changes(),
                vec![
                    SemanticChange::Baseline,
                    SemanticChange::Added,
                    SemanticChange::Focused
                ]
            );
            assert!(host.take_changes().is_empty());

            write_json_line(
                peer.get_mut(),
                &serde_json::json!({"type":"semantic.changed","changes":["updated"]}),
            )
            .unwrap();
            host.pump();
            host.set_watching(false);
            expect_watch(&mut peer, false);
            assert!(host.take_changes().is_empty());
            peer.get_mut()
                .write_all(b"{\"type\":\"semantic.changed\",\"changes\":[\"removed\"")
                .unwrap();
            host.pump();
            host.set_watching(true);
            expect_watch(&mut peer, true);
            peer.get_mut().write_all(b"]}\n").unwrap();
            host.pump();
            assert!(host.take_changes().is_empty());

            // A concurrent PTY fork can temporarily retain another copy of this socket.
            peer.get_ref().shutdown(std::net::Shutdown::Both).unwrap();
            drop(peer);
            host.pump();
            assert!(!host.is_ready());
            let mut peer = events_peer(&mut host, true);
            expect_watch(&mut peer, true);
            write_json_line(
                peer.get_mut(),
                &serde_json::json!({"type":"semantic.changed","changes":["baseline"]}),
            )
            .unwrap();
            host.pump();
            assert_eq!(host.take_changes(), vec![SemanticChange::Baseline]);
        }

        #[test]
        fn watch_toggles_preserve_a_split_pending_snapshot_reply() {
            let mut host = Host::bind().unwrap();
            host.set_watching(true);
            let mut peer = events_peer(&mut host, true);
            expect_watch(&mut peer, true);
            let deadline = Instant::now() + Duration::from_secs(1);
            let id = host.start_snapshot(deadline).unwrap();
            assert_eq!(read_provider_message(&mut peer)["id"], id);
            peer.get_mut()
                .write_all(
                    format!(
                        "{{\"type\":\"semantic.changed\",\"changes\":[\"added\"]}}\n\
                         {{\"type\":\"result\",\"id\":{id},\"value\":"
                    )
                    .as_bytes(),
                )
                .unwrap();
            host.pump();
            host.set_watching(false);
            expect_watch(&mut peer, false);
            peer.get_mut()
                .write_all(
                    b"{\"ok\":true}}\n{\"type\":\"semantic.changed\",\"changes\":[\"completed\"",
                )
                .unwrap();
            host.pump();
            let SnapshotPoll::Result(value) = host.poll_snapshot(id, deadline).unwrap() else {
                panic!("snapshot reply was lost");
            };
            assert_eq!(value, serde_json::json!({"ok":true}));
            assert!(host.take_changes().is_empty());
            host.set_watching(true);
            expect_watch(&mut peer, true);
            peer.get_mut()
                .write_all(b"]}\n{\"type\":\"semantic.changed\",\"changes\":[\"opened\"]}\n")
                .unwrap();
            host.pump();
            assert_eq!(host.take_changes(), vec![SemanticChange::Opened]);
        }

        #[test]
        fn snapshot_routes_coalesced_changes_before_and_after_its_reply() {
            let mut host = Host::bind().unwrap();
            host.set_watching(true);
            let mut peer = events_peer(&mut host, true);
            expect_watch(&mut peer, true);
            let deadline = Instant::now() + Duration::from_secs(1);
            let id = host.start_snapshot(deadline).unwrap();
            assert_eq!(read_provider_message(&mut peer)["id"], id);
            peer.get_mut()
                .write_all(
                    format!(
                        "{{\"type\":\"semantic.changed\",\"changes\":[\"added\"]}}\n\
                         {{\"type\":\"result\",\"id\":{id},\"value\":{{\"ok\":true}}}}\n\
                         {{\"type\":\"semantic.changed\",\"changes\":[\"focused\",\"added\"]}}\n"
                    )
                    .as_bytes(),
                )
                .unwrap();
            assert!(matches!(
                host.poll_snapshot(id, deadline).unwrap(),
                SnapshotPoll::Result(_)
            ));
            assert_eq!(
                host.take_changes(),
                vec![SemanticChange::Added, SemanticChange::Focused]
            );
        }

        #[test]
        fn semantic_notifications_require_negotiation_and_bounded_change_names() {
            let invalid = [
                serde_json::json!({"type":"semantic.changed","changes":[]}),
                serde_json::json!({"type":"semantic.changed","changes":["Updated"]}),
                serde_json::json!({"type":"semantic.changed","changes":["private label"]}),
                serde_json::json!({"type":"semantic.changed","changes":vec!["added"; 11]}),
                serde_json::json!({"type":"semantic.changed","changes":"added"}),
                serde_json::json!({"type":"semantic.changed","changes":["added"],"id":1}),
                serde_json::json!({"type":"semantic.changed","changes":["added"],"label":"secret"}),
            ];
            for message in invalid {
                let mut host = Host::bind().unwrap();
                host.set_watching(true);
                let mut peer = events_peer(&mut host, true);
                expect_watch(&mut peer, true);
                write_json_line(peer.get_mut(), &message).unwrap();
                host.pump();
                assert!(!host.is_ready(), "accepted {message}");
                assert!(host.take_changes().is_empty());
            }

            let mut host = Host::bind().unwrap();
            host.set_watching(true);
            let mut peer = events_peer(&mut host, false);
            write_json_line(
                peer.get_mut(),
                &serde_json::json!({"type":"semantic.changed","changes":["added"]}),
            )
            .unwrap();
            host.pump();
            assert!(!host.is_ready());
            assert!(host.failure().unwrap().contains("without negotiating"));
            assert!(host.take_changes().is_empty());
        }

        #[test]
        fn semantic_watch_keeps_snapshot_only_providers_compatible() {
            let mut host = Host::bind().unwrap();
            host.set_watching(true);
            let mut peer = events_peer(&mut host, false);
            let deadline = Instant::now() + Duration::from_secs(1);
            let id = host.start_snapshot(deadline).unwrap();
            let request = read_provider_message(&mut peer);
            assert_eq!(request["type"], "semantic.snapshot");
            write_json_line(
                peer.get_mut(),
                &serde_json::json!({"type":"result","id":id,"value":{"legacy":true}}),
            )
            .unwrap();
            let SnapshotPoll::Result(value) = host.poll_snapshot(id, deadline).unwrap() else {
                panic!("legacy snapshot reply was lost");
            };
            assert_eq!(value["legacy"], true);
            host.set_watching(false);
            peer.get_mut().set_nonblocking(true).unwrap();
            assert_eq!(
                peer.read_line(&mut String::new()).unwrap_err().kind(),
                ErrorKind::WouldBlock
            );
        }

        #[test]
        fn idle_and_partial_unsolicited_replies_cannot_answer_a_new_request() {
            for partial in [false, true] {
                let mut host = Host::bind().unwrap();
                let mut peer = events_peer(&mut host, false);
                let bytes = if partial {
                    b"{\"type\":\"result\",\"id\":1,".as_slice()
                } else {
                    b"{\"type\":\"result\",\"id\":1,\"value\":{}}\n".as_slice()
                };
                peer.get_mut().write_all(bytes).unwrap();
                host.pump();
                if partial {
                    let deadline = Instant::now() + Duration::from_secs(1);
                    let id = host.start_snapshot(deadline).unwrap();
                    assert_eq!(read_provider_message(&mut peer)["id"], id);
                    peer.get_mut().write_all(b"\"value\":{}}\n").unwrap();
                    let error = host.poll_snapshot(id, deadline).err().unwrap();
                    assert!(error.to_string().contains("unsolicited"));
                } else {
                    assert!(!host.is_ready());
                    assert!(host.failure().unwrap().contains("unsolicited"));
                }
            }
        }

        #[test]
        fn duplicate_and_wrong_id_replies_are_rejected() {
            for duplicate in [false, true] {
                let mut host = Host::bind().unwrap();
                let mut peer = events_peer(&mut host, false);
                let deadline = Instant::now() + Duration::from_secs(1);
                let id = host.start_snapshot(deadline).unwrap();
                read_provider_message(&mut peer);
                let reply = serde_json::json!({
                    "type":"result","id":if duplicate { id } else { id + 1 },"value":{}
                });
                write_json_line(peer.get_mut(), &reply).unwrap();
                if duplicate {
                    write_json_line(peer.get_mut(), &reply).unwrap();
                }
                let error = host.poll_snapshot(id, deadline).err().unwrap();
                assert!(error.to_string().contains(if duplicate {
                    "duplicate"
                } else {
                    "does not match"
                }));
            }

            let mut host = Host::bind().unwrap();
            let mut peer = events_peer(&mut host, false);
            let deadline = Instant::now() + Duration::from_secs(1);
            let id = host.start_snapshot(deadline).unwrap();
            read_provider_message(&mut peer);
            let reply = serde_json::json!({"type":"result","id":id,"value":{}});
            write_json_line(peer.get_mut(), &reply).unwrap();
            assert!(matches!(
                host.poll_snapshot(id, deadline).unwrap(),
                SnapshotPoll::Result(_)
            ));
            write_json_line(peer.get_mut(), &reply).unwrap();
            assert!(
                host.start_snapshot(deadline)
                    .unwrap_err()
                    .to_string()
                    .contains("unsolicited")
            );
        }

        #[test]
        fn notification_floods_yield_between_bounded_batches() {
            let mut host = Host::bind().unwrap();
            host.set_watching(true);
            let mut peer = events_peer(&mut host, true);
            expect_watch(&mut peer, true);
            let notification = b"{\"type\":\"semantic.changed\",\"changes\":[\"updated\"]}\n";
            peer.get_mut().write_all(&notification.repeat(512)).unwrap();
            let drained = read_messages(
                host.connection.as_mut().unwrap(),
                &host.watch,
                &mut host.changes,
                &mut host.control_changes,
                None,
            )
            .unwrap();
            assert!(!drained, "one daemon turn consumed the entire flood");
            for _ in 0..8 {
                host.pump();
            }
            assert_eq!(host.take_changes(), vec![SemanticChange::Updated]);
            assert!(host.is_ready());
        }

        #[test]
        fn blocked_watch_writes_do_not_block_and_expire_in_isolation() {
            let mut host = Host::bind().unwrap();
            let _peer = events_peer(&mut host, true);
            let connection = host.connection.as_mut().unwrap();
            let filler = [b' '; 1];
            loop {
                match connection.stream.write(&filler) {
                    Ok(_) => {}
                    Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                    Err(error) => panic!("{error}"),
                }
            }
            let started = Instant::now();
            host.set_watching(true);
            assert!(started.elapsed() < Duration::from_millis(100));
            let control = host.connection.as_mut().unwrap().control.as_mut().unwrap();
            control.deadline = Instant::now() - Duration::from_millis(1);
            host.pump();
            assert!(!host.is_ready());
            assert!(host.failure().unwrap().contains("timed out writing"));
            let mut peer = events_peer(&mut host, true);
            expect_watch(&mut peer, true);
        }

        #[test]
        fn idle_split_notifications_do_not_preempt_a_later_snapshot() {
            let mut host = Host::bind().unwrap();
            host.set_watching(true);
            let mut peer = events_peer(&mut host, true);
            expect_watch(&mut peer, true);
            peer.get_mut()
                .write_all(b"{\"type\":\"semantic.changed\",\"changes\":[\"enabled\"")
                .unwrap();
            host.pump();
            let deadline = Instant::now() + Duration::from_secs(1);
            let id = host.start_snapshot(deadline).unwrap();
            assert_eq!(read_provider_message(&mut peer)["id"], id);
            peer.get_mut()
                .write_all(
                    format!("]}}\n{{\"type\":\"result\",\"id\":{id},\"value\":null}}\n \n\t")
                        .as_bytes(),
                )
                .unwrap();
            drop(peer);
            assert!(matches!(
                host.poll_snapshot(id, deadline).unwrap(),
                SnapshotPoll::Result(Value::Null)
            ));
            assert_eq!(host.take_changes(), vec![SemanticChange::Enabled]);
        }

        #[test]
        fn oversized_partial_messages_are_rejected_across_daemon_turns() {
            let mut host = Host::bind().unwrap();
            let peer = events_peer(&mut host, false);
            let application = thread::spawn(move || {
                let mut peer = peer.into_inner();
                let chunk = [b'x'; 4096];
                for _ in 0..=MAX_MESSAGE_BYTES / chunk.len() {
                    if peer.write_all(&chunk).is_err() {
                        break;
                    }
                }
            });
            let deadline = Instant::now() + Duration::from_secs(2);
            while host.is_ready() {
                host.pump();
                assert!(
                    Instant::now() < deadline,
                    "oversized message was not rejected"
                );
                thread::yield_now();
            }
            assert!(host.failure().unwrap().contains("exceeds"));
            application.join().unwrap();
        }

        #[test]
        fn notification_traffic_cannot_extend_a_snapshot_deadline() {
            let mut host = Host::bind().unwrap();
            host.set_watching(true);
            let mut peer = events_peer(&mut host, true);
            expect_watch(&mut peer, true);
            let id = host
                .start_snapshot(Instant::now() + Duration::from_secs(1))
                .unwrap();
            read_provider_message(&mut peer);
            peer.get_mut()
                .write_all(
                    &b"{\"type\":\"semantic.changed\",\"changes\":[\"updated\"]}\n".repeat(256),
                )
                .unwrap();
            let error = host.poll_snapshot(id, Instant::now()).err().unwrap();
            assert!(error.to_string().contains("timed out"));
            assert!(!host.is_ready());
        }

        #[test]
        fn control_watch_replacements_route_exact_private_changes_and_reconnect() {
            let mut host = Host::bind().unwrap();
            host.set_watch(true, &["first"]);
            let mut peer = controls_peer(&mut host);
            assert_eq!(
                read_provider_message(&mut peer),
                serde_json::json!({"type":"semantic.watch","enabled":true,"controls":["first"]})
            );
            peer.get_mut()
                .write_all(
                    b"{\"type\":\"semantic.changed\",\"changes\":[\"baseline\",\"added\"]}\n\
                      {\"type\":\"semantic.changed\",\"control\":\"first\",\"changes\":[\"updated\"]}\n",
                )
                .unwrap();
            host.pump();
            host.set_watch(true, &["second"]);
            assert_eq!(
                read_provider_message(&mut peer),
                serde_json::json!({"type":"semantic.watch","enabled":true,"controls":["second"]})
            );
            assert!(host.take_control_changes().is_empty());
            peer.get_mut()
                .write_all(
                    b"{\"type\":\"semantic.changed\",\"control\":\"first\",\"changes\":[\"removed\"]}\n\
                      {\"type\":\"semantic.changed\",\"control\":\"Second\",\"changes\":[\"added\"]}\n\
                      {\"type\":\"semantic.changed\",\"control\":\"second\",\"changes\":[\"focused\",\"focused\"]}\n",
                )
                .unwrap();
            host.pump();
            assert_eq!(
                host.take_changes(),
                vec![SemanticChange::Baseline, SemanticChange::Added]
            );
            assert_eq!(
                host.take_control_changes(),
                BTreeMap::from([("second".to_owned(), vec![SemanticChange::Focused])])
            );
            host.set_watch(true, &["second"]);
            peer.get_mut().set_nonblocking(true).unwrap();
            assert_eq!(
                peer.read_line(&mut String::new()).unwrap_err().kind(),
                ErrorKind::WouldBlock
            );
            // A concurrent fork can hold a copy of the socket until exec. Signal EOF
            // explicitly so the next host pump sees the disconnect before reconnect.
            peer.get_ref().shutdown(std::net::Shutdown::Both).unwrap();
            drop(peer);
            host.pump();
            let mut peer = controls_peer(&mut host);
            assert_eq!(
                read_provider_message(&mut peer),
                serde_json::json!({"type":"semantic.watch","enabled":true,"controls":["second"]})
            );
            host.set_watch(true, &[]);
            expect_watch(&mut peer, true);
            host.set_watch(false, &[]);
            expect_watch(&mut peer, false);
        }

        #[test]
        fn private_changes_preserve_partial_writes_and_snapshot_interleaving() {
            let mut host = Host::bind().unwrap();
            host.set_watch(true, &["old"]);
            let mut peer = controls_peer(&mut host);
            read_provider_message(&mut peer);
            let bytes =
                b"{\"type\":\"semantic.watch\",\"enabled\":true,\"controls\":[\"middle\"]}\n";
            let written = bytes.len() / 2;
            let connection = host.connection.as_mut().unwrap();
            connection.stream.write_all(&bytes[..written]).unwrap();
            connection.control = Some(ControlWrite {
                bytes: Cow::Borrowed(bytes),
                written,
                deadline: Instant::now() + Duration::from_secs(1),
                watch: Some(WatchState {
                    enabled: true,
                    controls: vec!["middle".to_owned()],
                }),
            });
            host.set_watch(true, &["new"]);
            assert_eq!(
                read_provider_message(&mut peer)["controls"],
                serde_json::json!(["middle"])
            );
            assert_eq!(
                read_provider_message(&mut peer)["controls"],
                serde_json::json!(["new"])
            );
            let deadline = Instant::now() + Duration::from_secs(1);
            let id = host.start_snapshot(deadline).unwrap();
            assert_eq!(read_provider_message(&mut peer)["id"], id);
            peer.get_mut()
                .write_all(
                    format!(
                        "{{\"type\":\"semantic.changed\",\"control\":\"middle\",\"changes\":[\"added\"]}}\n\
                         {{\"type\":\"semantic.changed\",\"control\":\"new\",\"changes\":[\"updated\"]}}\n\
                         {{\"type\":\"result\",\"id\":{id},\"value\":"
                    )
                    .as_bytes(),
                )
                .unwrap();
            host.pump();
            host.set_watch(false, &[]);
            expect_watch(&mut peer, false);
            assert!(host.take_control_changes().is_empty());
            peer.get_mut()
                .write_all(
                    b"{\"ok\":true}}\n{\"type\":\"semantic.changed\",\"control\":\"new\",\"changes\":[\"removed\"",
                )
                .unwrap();
            host.pump();
            let SnapshotPoll::Result(value) = host.poll_snapshot(id, deadline).unwrap() else {
                panic!("private changes lost the snapshot reply");
            };
            assert_eq!(value, serde_json::json!({"ok":true}));
            host.set_watch(true, &["new"]);
            read_provider_message(&mut peer);
            peer.get_mut()
                .write_all(
                    b"]}\n{\"type\":\"semantic.changed\",\"control\":\"new\",\"changes\":[\"focused\"]}\n",
                )
                .unwrap();
            host.pump();
            assert!(host.take_changes().is_empty());
            assert_eq!(
                host.take_control_changes(),
                BTreeMap::from([("new".to_owned(), vec![SemanticChange::Focused])])
            );
        }

        #[test]
        fn private_changes_require_capability_valid_ids_and_no_baseline() {
            let invalid = [
                serde_json::json!({"type":"semantic.changed","control":null,"changes":["added"]}),
                serde_json::json!({"type":"semantic.changed","control":"","changes":["added"]}),
                serde_json::json!({"type":"semantic.changed","control":"é".repeat(129),"changes":["added"]}),
                serde_json::json!({"type":"semantic.changed","control":"node","changes":["baseline"]}),
                serde_json::json!({"type":"semantic.changed","control":"other","changes":["baseline"]}),
                serde_json::json!({"type":"semantic.changed","control":"node","changes":["updated"],"label":"secret"}),
            ];
            for message in invalid {
                let mut host = Host::bind().unwrap();
                host.set_watch(true, &["node"]);
                let mut peer = controls_peer(&mut host);
                read_provider_message(&mut peer);
                write_json_line(
                    peer.get_mut(),
                    &serde_json::json!({"type":"semantic.changed","control":"node","changes":["added"]}),
                )
                .unwrap();
                write_json_line(peer.get_mut(), &message).unwrap();
                host.pump();
                assert!(!host.is_ready(), "accepted {message}");
                assert!(host.take_changes().is_empty());
                assert!(host.take_control_changes().is_empty());
            }

            let mut host = Host::bind().unwrap();
            host.set_watch(true, &["node"]);
            let mut peer = events_peer(&mut host, true);
            expect_watch(&mut peer, true);
            host.set_watch(true, &["other"]);
            peer.get_mut().set_nonblocking(true).unwrap();
            assert_eq!(
                peer.read_line(&mut String::new()).unwrap_err().kind(),
                ErrorKind::WouldBlock
            );
            write_json_line(
                peer.get_mut(),
                &serde_json::json!({"type":"semantic.changed","control":"other","changes":["added"]}),
            )
            .unwrap();
            host.pump();
            assert!(!host.is_ready());
            assert!(host.failure().unwrap().contains("semantic.controls"));
            assert!(host.take_control_changes().is_empty());
        }

        #[test]
        fn watch_interest_supports_maximum_control_count_and_utf8_bytes() {
            let mut controls: Vec<String> = (0..63).map(|index| index.to_string()).collect();
            let valid = "é".repeat(128);
            controls.push(valid.clone());
            let control_refs: Vec<&str> = controls.iter().map(String::as_str).collect();
            let mut host = Host::bind().unwrap();
            host.set_watch(true, &control_refs);
            let mut peer = controls_peer(&mut host);
            assert_eq!(
                read_provider_message(&mut peer)["controls"],
                serde_json::json!(controls)
            );
            write_json_line(
                peer.get_mut(),
                &serde_json::json!({"type":"semantic.changed","control":valid,"changes":["added"]}),
            )
            .unwrap();
            host.pump();
            assert_eq!(
                host.take_control_changes(),
                BTreeMap::from([(valid, vec![SemanticChange::Added])])
            );
        }

        fn controls_peer(host: &mut Host) -> BufReader<UnixStream> {
            capability_peer(
                host,
                &["semantic.snapshot", "semantic.events", "semantic.controls"],
            )
        }

        fn events_peer(host: &mut Host, events: bool) -> BufReader<UnixStream> {
            capability_peer(
                host,
                if events {
                    &["semantic.snapshot", "semantic.events"]
                } else {
                    &["semantic.snapshot"]
                },
            )
        }

        fn capability_peer(host: &mut Host, capabilities: &[&str]) -> BufReader<UnixStream> {
            let mut peer = UnixStream::connect(host.path().unwrap()).unwrap();
            peer.set_read_timeout(Some(Duration::from_millis(500)))
                .unwrap();
            write_json_line(
                &mut peer,
                &serde_json::json!({
                    "type":"hello",
                    "protocolVersion":1,
                    "application":{"name":"events-fixture"},
                    "capabilities":capabilities
                }),
            )
            .unwrap();
            host.pump();
            let mut peer = BufReader::new(peer);
            assert_eq!(
                read_provider_message(&mut peer),
                serde_json::json!({"type":"ready","protocolVersion":1})
            );
            peer
        }

        fn read_provider_message(peer: &mut BufReader<UnixStream>) -> Value {
            let mut line = String::new();
            peer.read_line(&mut line).unwrap();
            serde_json::from_str(&line).unwrap()
        }

        fn expect_watch(peer: &mut BufReader<UnixStream>, enabled: bool) {
            assert_eq!(
                read_provider_message(peer),
                serde_json::json!({"type":"semantic.watch","enabled":enabled})
            );
        }

        fn wait_until_ready(socket: &mut Host) {
            let deadline = Instant::now() + Duration::from_secs(2);
            while !socket.is_ready() {
                socket.pump();
                assert!(
                    Instant::now() < deadline,
                    "semantic provider did not become ready"
                );
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

#[cfg(unix)]
pub(crate) use implementation::{Host, request};

#[cfg(not(unix))]
pub(crate) struct Host;

#[cfg(not(unix))]
impl Host {
    pub(crate) fn bind() -> anyhow::Result<Self> {
        Ok(Self)
    }

    pub(crate) fn path(&self) -> Option<&std::path::Path> {
        None
    }

    pub(crate) fn pump(&mut self) {}

    pub(crate) fn set_watch(&mut self, _: bool, _: &[&str]) {}

    pub(crate) fn take_changes(&mut self) -> Vec<crate::session::events::SemanticChange> {
        Vec::new()
    }

    pub(crate) fn take_control_changes(
        &mut self,
    ) -> std::collections::BTreeMap<String, Vec<crate::session::events::SemanticChange>> {
        std::collections::BTreeMap::new()
    }

    pub(crate) fn condition_ready(&self) -> anyhow::Result<bool> {
        anyhow::bail!("application semantic conditions require Unix sockets")
    }

    pub(crate) fn snapshot(
        &mut self,
        _: std::time::Duration,
        _: impl FnMut() -> anyhow::Result<bool>,
    ) -> anyhow::Result<Option<serde_json::Value>> {
        Ok(None)
    }

    pub(crate) fn snapshot_probe(
        &mut self,
        _: std::time::Duration,
        _: impl FnMut() -> anyhow::Result<bool>,
    ) -> anyhow::Result<(Option<serde_json::Value>, bool)> {
        anyhow::bail!("application semantic conditions require Unix sockets")
    }

    pub(crate) fn selector_action(
        &mut self,
        _: crate::session::SemanticAction,
        _: std::time::Duration,
        _: impl FnMut() -> anyhow::Result<bool>,
        _: impl FnOnce(&serde_json::Value) -> anyhow::Result<(&str, u64)>,
    ) -> anyhow::Result<crate::session::SemanticActionResult> {
        anyhow::bail!("application semantic actions require Unix sockets")
    }

    pub(crate) fn action(
        &mut self,
        _: crate::session::SemanticAction,
        _: &str,
        _: Option<u64>,
        _: std::time::Duration,
        _: impl FnMut() -> anyhow::Result<bool>,
    ) -> anyhow::Result<crate::session::SemanticActionResult> {
        anyhow::bail!("application semantic actions require Unix sockets")
    }
}

#[cfg(not(unix))]
pub(crate) fn request<Request, Response>(
    _: &std::path::Path,
    _: &Request,
    _: std::time::Duration,
) -> anyhow::Result<Response>
where
    Request: serde::Serialize,
    Response: serde::de::DeserializeOwned,
{
    anyhow::bail!("application semantic requests require Unix sockets")
}
