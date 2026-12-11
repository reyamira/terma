//! Daemon-side subscriptions. Observe only cheap pane metadata on the terminal owner thread.

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use super::{Event, EventKind, SemanticChange};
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
    semantic: bool,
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
        semantic: bool,
    ) -> Result<()> {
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
        if semantic {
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
                let interested = clients.iter().any(|s| s.semantic && s.scope.matches(id, pane));
                self.watching |= interested;
                host.set_watching(interested);
                if interested {
                    let changes = host.take_changes();
                    if !changes.is_empty() {
                        deliver(clients, buffer, id, pane, EventKind::Semantic, changes, |scope| scope.matches(id, pane));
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
            EventKind::Semantic => client.semantic,
            EventKind::Exit | EventKind::Removed => true,
            _ => !client.semantic,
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

    #[test]
    fn semantic_and_activity_listeners_share_lifecycle_but_not_payloads() {
        let (activity, plain_reader) = UnixStream::pair().unwrap();
        let (semantic, ui_reader) = UnixStream::pair().unwrap();
        let mut clients = vec![
            Subscriber {
                stream: activity,
                scope: Scope::All,
                semantic: false,
                seq: 1,
            },
            Subscriber {
                stream: semantic,
                scope: Scope::Pane(3),
                semantic: true,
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
        deliver(
            &mut clients,
            &mut buffer,
            3,
            &pane,
            EventKind::Semantic,
            vec![SemanticChange::Opened],
            |scope| scope.matches(3, &pane),
        );
        notify(&mut clients, &mut buffer, 3, &pane, EventKind::Exit);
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
        let (mut blocked, _idle) = UnixStream::pair().unwrap();
        blocked.set_nonblocking(true).unwrap();
        let error = loop {
            if let Err(error) = blocked.write(&[0; 4096]) {
                break error;
            }
        };
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        let (open, mut reader) = UnixStream::pair().unwrap();
        let mut clients = [blocked, open]
            .map(|stream| Subscriber {
                stream,
                scope: Scope::All,
                semantic: false,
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
        drop(clients);
        let mut line = String::new();
        reader.read_to_string(&mut line).unwrap();
        let event: Event = serde_json::from_str(&line).unwrap();
        assert_eq!(
            (event.kind, event.seq, event.pane),
            (EventKind::Bell, 1, Some(0))
        );
    }
}
