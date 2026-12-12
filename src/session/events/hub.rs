//! Daemon-side subscriptions. Observe only cheap pane metadata on the terminal owner thread.

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use super::{Event, EventKind, SemanticChange, SemanticFilter};
use crate::session::{Session, TabPosition, TerminalTarget, terminal_target};
use crate::workspace::{PaneId, WindowId};

const MAX_SUBSCRIBERS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Layout {
    pub id: WindowId,
    pub index: usize,
    pub selected: bool,
    pub active: Option<PaneId>,
    pub zoomed: Option<PaneId>,
    pub generation: u64,
    pub tabs: TabPosition,
}

#[derive(Clone, Copy)]
pub(crate) struct Window<'a> {
    pub name: &'a str,
    pub layout: Layout,
}

pub(crate) trait Source {
    fn visit(&mut self, visit: impl FnMut(PaneId, &mut Session, Option<Window<'_>>));
}

impl Source for Session {
    fn visit(&mut self, mut visit: impl FnMut(PaneId, &mut Session, Option<Window<'_>>)) {
        visit(0, self, None);
    }
}

struct Pane {
    window: Option<String>,
    layout: Option<Layout>,
    size: (u16, u16, u16, u16),
    output: Option<Instant>,
    bells: u64,
    semantic_host: bool,
    exited: bool,
    seen: bool,
}

impl Pane {
    fn window_id(&self) -> Option<WindowId> {
        self.layout.map(|layout| layout.id)
    }
}

#[derive(Clone, Copy)]
enum Scope {
    All,
    Window(WindowId),
    Pane(PaneId),
}

impl Scope {
    fn matches(self, id: PaneId, pane: &Pane) -> bool {
        match self {
            Self::All => true,
            Self::Window(window) => pane.window_id() == Some(window),
            Self::Pane(target) => target == id,
        }
    }
}

struct Subscriber {
    stream: UnixStream,
    scope: Scope,
    semantic: Option<SemanticFilter>,
    seq: u64,
}

impl Subscriber {
    fn send(&mut self, event: &mut Event, buffer: &mut Vec<u8>) -> bool {
        event.seq = self.seq;
        self.seq += 1;
        buffer.clear();
        if serde_json::to_writer(&mut *buffer, event).is_err() {
            return false;
        }
        buffer.push(b'\n');
        // Never wait on a consumer. A partial line followed by EOF is a visible stream failure.
        self.stream.write_all(buffer).is_ok()
    }
}

impl Event {
    fn boundary(kind: EventKind) -> Self {
        Self {
            seq: 0,
            kind,
            pane: None,
            window: None,
            cols: None,
            rows: None,
            changes: Vec::new(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Hub {
    panes: BTreeMap<PaneId, Pane>,
    subscribers: Vec<Subscriber>,
    buffer: Vec<u8>,
    last_probe: Option<Instant>,
    watching: bool,
}

impl Hub {
    pub(crate) fn has_subscribers(&self) -> bool {
        // A final pass must switch off providers if a nonblocking event write failed.
        !self.subscribers.is_empty() || self.watching
    }

    pub(crate) fn subscribe(
        &mut self,
        stream: &UnixStream,
        source: &mut impl Source,
        window: Option<String>,
        pane: Option<u32>,
        semantic: Option<SemanticFilter>,
    ) -> Result<()> {
        if let Some(filter) = &semantic {
            filter.validate()?;
        }
        let target = terminal_target(window, pane)?;
        if self.subscribers.len() == MAX_SUBSCRIBERS {
            self.probe();
            ensure!(
                self.subscribers.len() < MAX_SUBSCRIBERS,
                "session has reached its limit of {MAX_SUBSCRIBERS} event subscriptions"
            );
        }
        // Establish a baseline before acknowledging the first listener. Existing listeners
        // already have a current baseline from the daemon tick before request dispatch.
        if self.subscribers.is_empty() {
            self.panes.clear();
            self.observe(source);
        }
        let scope = match target {
            TerminalTarget::Selected => Scope::All,
            TerminalTarget::Window(name) => Scope::Window(
                self.panes
                    .values()
                    .find(|p| p.window.as_ref() == Some(&name))
                    .and_then(Pane::window_id)
                    .with_context(|| format!("workspace has no window {name:?}"))?,
            ),
            TerminalTarget::Pane(id) => {
                ensure!(self.panes.contains_key(&id), "session has no pane {id}");
                Scope::Pane(id)
            }
        };
        if semantic.is_some() {
            ensure!(
                self.panes
                    .iter()
                    .any(|(&id, pane)| pane.semantic_host && scope.matches(id, pane)),
                "semantic events require a session or workspace launched with --host opentui"
            );
        }
        let stream = stream.try_clone()?;
        stream.set_nonblocking(true)?;
        let mut client = Subscriber {
            stream,
            scope,
            semantic,
            seq: 0,
        };
        if client.send(&mut Event::boundary(EventKind::Ready), &mut self.buffer) {
            self.subscribers.push(client);
        }
        Ok(())
    }

    // Control requests half-close their write side. A blank transport line probes for
    // disconnected readers even during long idle periods, without publishing an event.
    fn probe(&mut self) {
        self.subscribers
            .retain_mut(|s| s.stream.write_all(b"\n").is_ok());
        self.last_probe = Some(Instant::now());
    }

    pub(crate) fn publish(&mut self, source: &mut impl Source) {
        if !self.has_subscribers() {
            return;
        }
        if self
            .last_probe
            .is_none_or(|time| time.elapsed() >= Duration::from_secs(1))
        {
            self.probe();
        }
        self.observe(source);
        self.subscribers.retain_mut(|client| {
            let live = match client.scope {
                Scope::All => true,
                Scope::Pane(id) => self.panes.contains_key(&id),
                Scope::Window(id) => self.panes.values().any(|p| p.window_id() == Some(id)),
            };
            if !live {
                client.send(&mut Event::boundary(EventKind::Closed), &mut self.buffer);
            }
            live
        });
    }

    fn observe(&mut self, source: &mut impl Source) {
        self.watching = false;
        let clients = &mut self.subscribers;
        let buffer = &mut self.buffer;
        source.visit(|id, session, window| {
            let layout = window.map(|w| w.layout);
            let name = window.map(|w| w.name);
            let size = (session.cols, session.rows, session.cell_width, session.cell_height);
            let output = session.last_output;
            let bells = session.terminal.bell_count();
            let exited = session.exit_observed();
            let pane = self.panes.entry(id).or_insert_with(|| {
                let pane = Pane {
                    window: name.map(str::to_owned), layout, size, output, bells,
                    semantic_host: session.launch.opentui_host, exited: false, seen: false,
                };
                notify(clients, buffer, id, &pane, EventKind::Layout);
                pane
            });
            pane.seen = true;
            if pane.layout != layout || pane.window.as_deref() != name {
                if pane.window_id() != layout.map(|l| l.id) {
                    // The old window's listeners need to forget this pane. Pane subscribers
                    // follow its stable ID and receive only the new location.
                    deliver(clients, buffer, id, pane, EventKind::Removed, Vec::new(), |scope| {
                        matches!(scope, Scope::Window(old) if Some(old) == pane.window_id())
                    });
                }
                pane.layout = layout;
                if pane.window.as_deref() != name {
                    pane.window = name.map(str::to_owned);
                }
                notify(clients, buffer, id, pane, EventKind::Layout);
            }
            if pane.size != size {
                pane.size = size;
                notify(clients, buffer, id, pane, EventKind::Resize);
            }
            if pane.output != output {
                pane.output = output;
                notify(clients, buffer, id, pane, EventKind::Output);
            }
            if pane.bells != bells {
                pane.bells = bells;
                notify(clients, buffer, id, pane, EventKind::Bell);
            }
            if let Some(host) = &mut session.semantic {
                let (interested, controls) = semantic_interest(clients, id, pane);
                self.watching |= interested;
                host.set_watch(interested, &controls);
                if interested {
                    // Drain global changes even when only controls have listeners, so a later
                    // broad subscription cannot receive changes from before its ready boundary.
                    let changes = host.take_changes();
                    deliver_semantic(clients, buffer, id, pane, None, &changes);
                    for (control, changes) in host.take_control_changes() {
                        deliver_semantic(clients, buffer, id, pane, Some(&control), &changes);
                    }
                }
            }
            if !pane.exited && exited {
                pane.exited = true;
                notify(clients, buffer, id, pane, EventKind::Exit);
            }
        });
        self.panes.retain(|&id, pane| {
            if std::mem::take(&mut pane.seen) {
                true
            } else {
                notify(clients, buffer, id, pane, EventKind::Removed);
                false
            }
        });
    }

    pub(crate) fn close(&mut self) {
        for mut client in self.subscribers.drain(..) {
            client.send(&mut Event::boundary(EventKind::Closed), &mut self.buffer);
        }
        self.panes.clear();
        self.watching = false;
    }
}

fn semantic_interest<'a>(
    clients: &'a [Subscriber],
    id: PaneId,
    pane: &Pane,
) -> (bool, Vec<&'a str>) {
    let mut interested = false;
    let mut controls = Vec::new();
    for client in clients {
        if client.scope.matches(id, pane)
            && let Some(filter) = &client.semantic
        {
            interested = true;
            if let Some(control) = &filter.control {
                controls.push(control.as_str());
            }
        }
    }
    controls.sort_unstable();
    controls.dedup();
    (interested, controls)
}

fn deliver_semantic(
    clients: &mut Vec<Subscriber>,
    buffer: &mut Vec<u8>,
    id: PaneId,
    pane: &Pane,
    control: Option<&str>,
    changes: &[SemanticChange],
) {
    if changes.is_empty() {
        return;
    }
    let mut event = None;
    clients.retain_mut(|client| {
        let Some(filter) = &client.semantic else {
            return true;
        };
        if !client.scope.matches(id, pane) || filter.control.as_deref() != control {
            return true;
        }
        let mut projected = changes
            .iter()
            .copied()
            .filter(|change| filter.changes.is_empty() || filter.changes.contains(change))
            .peekable();
        if projected.peek().is_none() {
            return true;
        }
        let event = event.get_or_insert_with(|| Event {
            seq: 0,
            kind: EventKind::Semantic,
            pane: Some(id),
            window: pane.window.clone(),
            cols: Some(pane.size.0),
            rows: Some(pane.size.1),
            changes: Vec::with_capacity(changes.len()),
        });
        event.changes.clear();
        event.changes.extend(projected);
        client.send(event, buffer)
    });
}

fn notify(
    clients: &mut Vec<Subscriber>,
    buffer: &mut Vec<u8>,
    id: PaneId,
    pane: &Pane,
    kind: EventKind,
) {
    deliver(clients, buffer, id, pane, kind, Vec::new(), |scope| {
        scope.matches(id, pane)
    });
}

fn deliver(
    clients: &mut Vec<Subscriber>,
    buffer: &mut Vec<u8>,
    id: PaneId,
    pane: &Pane,
    kind: EventKind,
    changes: Vec<SemanticChange>,
    matches: impl Fn(Scope) -> bool,
) {
    let mut event = None;
    let mut changes = changes;
    clients.retain_mut(|client| {
        let subscribed = match kind {
            EventKind::Semantic => unreachable!("semantic events require selector projection"),
            EventKind::Exit | EventKind::Removed => true,
            _ => client.semantic.is_none(),
        };
        !subscribed
            || !matches(client.scope)
            || client.send(
                event.get_or_insert_with(|| Event {
                    seq: 0,
                    kind,
                    pane: Some(id),
                    window: pane.window.clone(),
                    cols: Some(pane.size.0),
                    rows: Some(pane.size.1),
                    changes: std::mem::take(&mut changes),
                }),
                buffer,
            )
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{ErrorKind, Read};
    use std::net::Shutdown;

    fn socket_pair() -> (UnixStream, UnixStream) {
        let (stream, reader) = UnixStream::pair().unwrap();
        reader
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        (stream, reader)
    }

    fn shutdown_clients(clients: &[Subscriber]) {
        // PTY tests can fork with these descriptors before the child reaches exec.
        for client in clients {
            client.stream.shutdown(Shutdown::Write).unwrap();
        }
    }

    #[test]
    fn semantic_and_activity_listeners_share_lifecycle_but_not_payloads() {
        let (activity, plain_reader) = socket_pair();
        let (semantic, ui_reader) = socket_pair();
        let mut clients = vec![
            Subscriber {
                stream: activity,
                scope: Scope::All,
                semantic: None,
                seq: 1,
            },
            Subscriber {
                stream: semantic,
                scope: Scope::Pane(3),
                semantic: Some(SemanticFilter::default()),
                seq: 1,
            },
        ];
        let pane = Pane {
            window: None,
            layout: None,
            size: (80, 24, 9, 18),
            output: None,
            bells: 0,
            semantic_host: true,
            exited: false,
            seen: true,
        };
        let mut buffer = Vec::new();
        notify(&mut clients, &mut buffer, 3, &pane, EventKind::Output);
        deliver_semantic(
            &mut clients,
            &mut buffer,
            3,
            &pane,
            None,
            &[SemanticChange::Opened],
        );
        notify(&mut clients, &mut buffer, 3, &pane, EventKind::Exit);
        shutdown_clients(&clients);
        drop(clients);

        for (reader, kind) in [
            (plain_reader, EventKind::Output),
            (ui_reader, EventKind::Semantic),
        ] {
            let mut events = serde_json::Deserializer::from_reader(reader).into_iter::<Event>();
            let first = events.next().unwrap().unwrap();
            assert_eq!((first.seq, first.kind), (1, kind));
            if kind == EventKind::Semantic {
                assert_eq!(first.changes, [SemanticChange::Opened]);
            } else {
                assert!(first.changes.is_empty());
            }
            let last = events.next().unwrap().unwrap();
            assert_eq!((last.seq, last.kind), (2, EventKind::Exit));
            assert!(events.next().is_none());
        }
    }

    #[test]
    fn a_full_subscriber_cannot_stall_or_discard_another_subscribers_events() {
        let (mut blocked, _idle) = socket_pair();
        blocked.set_nonblocking(true).unwrap();
        let error = loop {
            if let Err(error) = blocked.write(&[0; 4096]) {
                break error;
            }
        };
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        let (open, mut reader) = socket_pair();
        let mut clients = [blocked, open]
            .map(|stream| Subscriber {
                stream,
                scope: Scope::All,
                semantic: None,
                seq: 1,
            })
            .into_iter()
            .collect();
        let pane = Pane {
            window: None,
            layout: None,
            size: (80, 24, 9, 18),
            output: None,
            bells: 1,
            semantic_host: false,
            exited: false,
            seen: true,
        };
        notify(&mut clients, &mut Vec::new(), 0, &pane, EventKind::Bell);
        assert_eq!(clients.len(), 1);
        shutdown_clients(&clients);
        drop(clients);
        let mut line = String::new();
        reader.read_to_string(&mut line).unwrap();
        let event: Event = serde_json::from_str(&line).unwrap();
        assert_eq!(
            (event.kind, event.seq, event.pane),
            (EventKind::Bell, 1, Some(0))
        );
    }

    fn semantic_pane() -> Pane {
        Pane {
            window: None,
            layout: None,
            size: (80, 24, 9, 18),
            output: None,
            bells: 0,
            semantic_host: true,
            exited: false,
            seen: true,
        }
    }

    fn semantic_listener(
        scope: Scope,
        changes: Vec<SemanticChange>,
        control: Option<&str>,
    ) -> (Subscriber, UnixStream) {
        let (stream, reader) = socket_pair();
        (
            Subscriber {
                stream,
                scope,
                semantic: Some(SemanticFilter {
                    changes,
                    control: control.map(str::to_owned),
                }),
                seq: 1,
            },
            reader,
        )
    }

    #[test]
    fn semantic_filters_project_changes_without_control_or_sequence_leaks() {
        let specifications = [
            (Scope::All, Vec::new(), None),
            (Scope::All, vec![SemanticChange::Updated], None),
            (Scope::Pane(3), vec![SemanticChange::Updated], Some("Save")),
            (Scope::Pane(3), Vec::new(), Some("save")),
            (Scope::Pane(4), Vec::new(), Some("Save")),
        ];
        let (mut clients, readers): (Vec<_>, Vec<_>) = specifications
            .into_iter()
            .map(|(scope, changes, control)| semantic_listener(scope, changes, control))
            .unzip();
        let pane = semantic_pane();
        let mut buffer = Vec::new();
        for (control, changes) in [
            (
                None,
                vec![SemanticChange::Baseline, SemanticChange::Updated],
            ),
            (
                Some("Save"),
                vec![SemanticChange::Added, SemanticChange::Focused],
            ),
            (
                Some("Save"),
                vec![SemanticChange::Updated, SemanticChange::Completed],
            ),
            (Some("save"), vec![SemanticChange::Removed]),
            (Some(" Save "), vec![SemanticChange::Updated]),
        ] {
            deliver_semantic(&mut clients, &mut buffer, 3, &pane, control, &changes);
        }
        notify(&mut clients, &mut buffer, 3, &pane, EventKind::Exit);
        notify(&mut clients, &mut buffer, 4, &pane, EventKind::Removed);
        shutdown_clients(&clients);
        drop(clients);

        let expected = [
            vec![SemanticChange::Baseline, SemanticChange::Updated],
            vec![SemanticChange::Updated],
            vec![SemanticChange::Updated],
            vec![SemanticChange::Removed],
            Vec::new(),
        ];
        for (index, (mut reader, changes)) in readers.into_iter().zip(expected).enumerate() {
            let mut bytes = String::new();
            reader.read_to_string(&mut bytes).unwrap();
            assert!(!bytes.contains("\"control\""));
            assert!(!bytes.contains("Save"));
            let events: Vec<Event> = serde_json::Deserializer::from_str(&bytes)
                .into_iter::<Event>()
                .map(|event| event.unwrap())
                .collect();
            for (offset, event) in events.iter().enumerate() {
                assert_eq!(event.seq, offset as u64 + 1);
            }
            if index < 4 {
                assert_eq!(events[0].kind, EventKind::Semantic);
                assert_eq!(events[0].changes, changes);
                assert_eq!(events[1].kind, EventKind::Exit);
                assert!(events[1].changes.is_empty());
                assert_eq!(events.len(), if index < 2 { 3 } else { 2 });
            } else {
                assert_eq!(events.len(), 1);
                assert_eq!(events[0].kind, EventKind::Removed);
                assert!(events[0].changes.is_empty());
            }
        }
    }

    #[test]
    fn watch_controls_are_unique_and_follow_subscriber_scope() {
        let (clients, _readers): (Vec<_>, Vec<_>) = [
            (Scope::All, Some("save")),
            (Scope::Pane(3), Some("save")),
            (Scope::Pane(3), Some("Save")),
            (Scope::Pane(4), Some("hidden")),
            (Scope::All, None),
        ]
        .into_iter()
        .map(|(scope, control)| semantic_listener(scope, Vec::new(), control))
        .unzip();
        let pane = semantic_pane();
        assert_eq!(
            semantic_interest(&clients, 3, &pane),
            (true, vec!["Save", "save"])
        );
        assert_eq!(
            semantic_interest(&clients, 4, &pane),
            (true, vec!["hidden", "save"])
        );
        assert_eq!(
            semantic_interest(&clients[1..3], 4, &pane),
            (false, Vec::new())
        );
        assert_eq!(
            semantic_interest(&clients[4..], 3, &pane),
            (true, Vec::new())
        );
    }

    #[test]
    fn removed_targets_close_scoped_streams_but_keep_broad_subscriptions() {
        struct NoVisits;
        impl Source for NoVisits {
            fn visit(&mut self, _: impl FnMut(PaneId, &mut Session, Option<Window<'_>>)) {}
        }
        let (clients, readers): (Vec<_>, Vec<_>) = [Scope::Pane(3), Scope::Window(7), Scope::All]
            .into_iter()
            .map(|scope| semantic_listener(scope, Vec::new(), None))
            .unzip();
        let writers = clients
            .iter()
            .map(|client| client.stream.try_clone().unwrap())
            .collect::<Vec<_>>();
        let mut pane = semantic_pane();
        pane.window = Some("renamed".into());
        pane.layout = Some(Layout {
            id: 7,
            index: 0,
            selected: true,
            active: Some(3),
            zoomed: None,
            generation: 0,
            tabs: TabPosition::Top,
        });
        pane.seen = false;
        let mut hub = Hub {
            panes: BTreeMap::from([(3, pane)]),
            subscribers: clients,
            last_probe: Some(Instant::now()),
            ..Hub::default()
        };
        hub.publish(&mut NoVisits);
        assert_eq!(hub.subscribers.len(), 1);
        assert!(matches!(hub.subscribers[0].scope, Scope::All));
        for stream in writers {
            stream.shutdown(Shutdown::Write).unwrap();
        }
        drop(hub);

        for (index, reader) in readers.into_iter().enumerate() {
            let events: Vec<Event> = serde_json::Deserializer::from_reader(reader)
                .into_iter::<Event>()
                .map(|event| event.unwrap())
                .collect();
            assert_eq!(events[0].kind, EventKind::Removed);
            assert_eq!(events[0].pane, Some(3));
            assert_eq!(events[0].window.as_deref(), Some("renamed"));
            assert_eq!(events[0].seq, 1);
            if index < 2 {
                assert_eq!(events.len(), 2);
                assert_eq!((events[1].seq, events[1].kind), (2, EventKind::Closed));
                assert_eq!(events[1].pane, None);
            } else {
                assert_eq!(events.len(), 1);
            }
        }
    }

    #[test]
    fn filtered_subscriptions_start_at_ready_without_replaying_changes() {
        struct NoVisits;
        impl Source for NoVisits {
            fn visit(&mut self, _: impl FnMut(PaneId, &mut Session, Option<Window<'_>>)) {}
        }
        let (existing, _reader) = semantic_listener(Scope::All, Vec::new(), None);
        let mut hub = Hub {
            panes: BTreeMap::from([(3, semantic_pane())]),
            subscribers: vec![existing],
            ..Hub::default()
        };
        let pane = semantic_pane();
        deliver_semantic(
            &mut hub.subscribers,
            &mut hub.buffer,
            3,
            &pane,
            None,
            &[SemanticChange::Updated],
        );
        let (stream, reader) = socket_pair();
        hub.subscribe(
            &stream,
            &mut NoVisits,
            None,
            Some(3),
            Some(SemanticFilter {
                changes: vec![SemanticChange::Updated],
                control: None,
            }),
        )
        .unwrap();
        deliver_semantic(
            &mut hub.subscribers,
            &mut hub.buffer,
            3,
            &pane,
            None,
            &[SemanticChange::Opened],
        );
        deliver_semantic(
            &mut hub.subscribers,
            &mut hub.buffer,
            3,
            &pane,
            None,
            &[SemanticChange::Updated, SemanticChange::Removed],
        );
        hub.close();
        stream.shutdown(Shutdown::Write).unwrap();
        let events: Vec<Event> = serde_json::Deserializer::from_reader(reader)
            .into_iter::<Event>()
            .map(|event| event.unwrap())
            .collect();
        assert_eq!(
            events
                .iter()
                .map(|event| (event.seq, event.kind))
                .collect::<Vec<_>>(),
            [
                (0, EventKind::Ready),
                (1, EventKind::Semantic),
                (2, EventKind::Closed)
            ]
        );
        assert_eq!(events[1].changes, [SemanticChange::Updated]);
    }
}
