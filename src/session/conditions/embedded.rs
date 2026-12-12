use super::{Condition, Observation, QueryMatch, SemanticQuery, SemanticState, observe};
use crate::session::Session;
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::fmt;
use std::time::{Duration, Instant};

/// A failed condition against a valid provider snapshot, not a transport or guard failure.
#[derive(Debug)]
pub(crate) struct SemanticMismatch(String);

impl fmt::Display for SemanticMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SemanticMismatch {}

pub(crate) fn assert_embedded(
    session: &mut Session,
    query: &SemanticQuery,
    state: SemanticState,
    element: Option<u64>,
    timeout: Duration,
) -> Result<QueryMatch> {
    let condition = Condition {
        query,
        state,
        element,
    };
    condition.validate(timeout)?;
    let deadline = Instant::now() + timeout;
    let probe = session.semantic_probe(0, timeout)?;
    ensure!(
        Instant::now() < deadline,
        "semantic assertion deadline expired"
    );
    let reading = observe(probe.snapshot.as_ref(), query)?;
    let observed = reading.observed;
    if let (Some(expected), Observation::Absent) = (element, observed) {
        bail!("expected element {expected} for {query}; observed absent");
    }
    if let Some(matched) = condition.check(0, reading)? {
        return Ok(matched);
    }
    let message =
        format!("semantic assertion failed in pane 0: expected {condition}; observed {observed}");
    if matches!(observed, Observation::NoProvider) {
        bail!(message);
    }
    Err(SemanticMismatch(message).into())
}

type Reply = Box<dyn FnOnce(Result<QueryMatch>) + Send>;

struct Pending {
    query: SemanticQuery,
    state: SemanticState,
    element: Option<u64>,
    deadline: Instant,
    last: Observation,
    reply: Reply,
}

impl Pending {
    fn condition(&self) -> Condition<'_> {
        Condition {
            query: &self.query,
            state: self.state,
            element: self.element,
        }
    }

    fn timeout(&self) -> anyhow::Error {
        anyhow!(
            "timed out waiting for {}; last observed {}",
            self.condition(),
            self.last
        )
    }
}

/// One broad provider watch and one snapshot per wakeup for all embedded waits.
/// Only control identities and compact observations survive between wakeups.
#[derive(Default)]
pub(crate) struct EmbeddedWaits {
    pending: Vec<Pending>,
    watching: bool,
    provider_ready: bool,
}

impl EmbeddedWaits {
    pub(crate) fn start(
        &mut self,
        session: &mut Session,
        query: SemanticQuery,
        state: SemanticState,
        element: Option<u64>,
        timeout: Duration,
        reply: impl FnOnce(Result<QueryMatch>) + Send + 'static,
    ) {
        let condition = Condition {
            query: &query,
            state,
            element,
        };
        let deadline = Instant::now() + timeout.min(Duration::from_secs(30));
        let initial = (|| {
            condition.validate(timeout)?;
            let probe = session.semantic_probe(0, timeout)?;
            ensure!(
                Instant::now() < deadline,
                "semantic observation deadline expired"
            );
            let reading = observe(probe.snapshot.as_ref(), &query)?;
            let observed = reading.observed;
            if let Some(matched) = condition.check(0, reading)? {
                return Ok((Some(matched), observed));
            }
            ensure!(
                probe.snapshot.is_none() || probe.events,
                "expected {condition}; observed {observed}; provider lacks semantic.events for further changes"
            );
            Ok((None, observed))
        })();
        let observed = match initial {
            Ok((Some(matched), _)) => {
                reply(Ok(matched));
                return;
            }
            Err(error) => {
                reply(Err(error));
                return;
            }
            Ok((None, observed)) => observed,
        };
        self.pending.push(Pending {
            query,
            state,
            element,
            deadline,
            last: observed,
            reply: Box::new(reply),
        });
        if !self.watching {
            if let Some(host) = &mut session.semantic {
                host.set_watch(true, &[]);
            }
            self.watching = true;
        }
        // Recheck after registration, even when another wait already owns the watch.
        self.observe(session);
        self.update_watch(session);
    }

    pub(crate) fn pump(&mut self, session: &mut Session) {
        if self.pending.is_empty() {
            self.update_watch(session);
            return;
        }
        let status = (|| {
            ensure!(
                !session.stopped && !session.has_exited()?,
                "semantic condition target pane 0 has exited"
            );
            let host = session.semantic.as_mut().context(
                "semantic conditions require an application semantic host; start with --host opentui",
            )?;
            let ready = host.condition_ready()?;
            let broad = !host.take_changes().is_empty();
            let targeted = !host.take_control_changes().is_empty();
            let changed = broad || targeted;
            Ok((ready, changed))
        })();
        match status {
            Err(error) => self.fail_all(&format!("{error:#}")),
            Ok((ready, changed)) => {
                let opened = ready && !self.provider_ready;
                self.provider_ready = ready;
                self.expire();
                if !self.pending.is_empty() && (opened || changed) {
                    self.observe(session);
                }
            }
        }
        self.update_watch(session);
    }

    fn observe(&mut self, session: &mut Session) {
        self.expire();
        let Some(deadline) = self.pending.iter().map(|wait| wait.deadline).min() else {
            return;
        };
        let timeout = deadline.saturating_duration_since(Instant::now());
        let probe = match session.semantic_probe(0, timeout) {
            Ok(probe) => probe,
            Err(_) if Instant::now() >= deadline => {
                // This read used the earliest deadline. A timed-out read can close the
                // provider socket; other waits can still observe its next handshake.
                self.expire();
                self.provider_ready = false;
                return;
            }
            Err(error) => {
                self.fail_all(&format!("{error:#}"));
                return;
            }
        };
        self.provider_ready = probe.snapshot.is_some();
        let mut index = 0;
        while index < self.pending.len() {
            let wait = &mut self.pending[index];
            let result = (|| {
                if Instant::now() >= wait.deadline {
                    return Err(wait.timeout());
                }
                let reading = observe(probe.snapshot.as_ref(), &wait.query)?;
                wait.last = reading.observed;
                let observed = wait.last;
                let matched = wait.condition().check(0, reading)?;
                if matched.is_none() {
                    ensure!(
                        probe.snapshot.is_none() || probe.events,
                        "expected {}; observed {observed}; provider lacks semantic.events for further changes",
                        wait.condition()
                    );
                }
                Ok(matched)
            })();
            match result {
                Ok(None) => index += 1,
                Ok(Some(matched)) => {
                    let wait = self.pending.swap_remove(index);
                    (wait.reply)(Ok(matched));
                }
                Err(error) => {
                    let wait = self.pending.swap_remove(index);
                    (wait.reply)(Err(error));
                }
            }
        }
    }

    fn expire(&mut self) {
        let now = Instant::now();
        let mut index = 0;
        while index < self.pending.len() {
            if now >= self.pending[index].deadline {
                let wait = self.pending.swap_remove(index);
                let error = wait.timeout();
                (wait.reply)(Err(error));
            } else {
                index += 1;
            }
        }
    }

    fn update_watch(&mut self, session: &mut Session) {
        if self.pending.is_empty() && self.watching {
            if let Some(host) = &mut session.semantic {
                host.set_watch(false, &[]);
            }
            self.watching = false;
            self.provider_ready = false;
        }
    }

    pub(crate) fn fail_all(&mut self, reason: &str) {
        for wait in self.pending.drain(..) {
            (wait.reply)(Err(anyhow!("{reason}")));
        }
    }
}
