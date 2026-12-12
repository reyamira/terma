use super::{Last, SemanticQuery, WaitCondition, WaitFor, WaitReceipt};
use crate::session::Session;
use anyhow::{Context, Result, anyhow, ensure};
use std::time::{Duration, Instant};

pub(crate) fn assert_embedded(
    session: &mut Session,
    query: &SemanticQuery,
    expected: WaitFor,
    timeout: Duration,
) -> Result<WaitReceipt> {
    WaitCondition { query, expected }.assert_with(timeout, || session.semantic_probe(0, timeout))
}

type Reply = Box<dyn FnOnce(Result<WaitReceipt>) + Send>;

struct Pending {
    query: SemanticQuery,
    expected: WaitFor,
    deadline: Instant,
    last: Last,
    reply: Reply,
}

impl Pending {
    fn condition(&self) -> WaitCondition<'_> {
        WaitCondition {
            query: &self.query,
            expected: self.expected,
        }
    }

    fn timeout(&self) -> anyhow::Error {
        self.condition().timeout(0, self.last)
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
        expected: WaitFor,
        timeout: Duration,
        reply: impl FnOnce(Result<WaitReceipt>) + Send + 'static,
    ) {
        let condition = WaitCondition {
            query: &query,
            expected,
        };
        let deadline = Instant::now() + timeout.min(Duration::from_secs(30));
        let initial = (|| {
            condition.validate(timeout)?;
            let probe = session.semantic_probe(0, timeout)?;
            let result = condition.evaluate(&probe)?;
            ensure!(
                Instant::now() < deadline,
                "semantic observation deadline expired"
            );
            Ok(result)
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
            expected,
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
                let (matched, observed) = wait.condition().evaluate(&probe)?;
                wait.last = observed;
                if Instant::now() >= wait.deadline {
                    return Err(wait.timeout());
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::conditions::selector::MatchTrace;
    use std::sync::mpsc::{TryRecvError, channel};

    #[test]
    fn expiry_keeps_other_waits_and_failure_replies_to_each_wait_once() {
        let (send, replies) = channel();
        let now = Instant::now();
        let mut waits = EmbeddedWaits::default();
        for (index, deadline) in [(0, now), (1, now + Duration::from_secs(30))] {
            let send = send.clone();
            waits.pending.push(Pending {
                query: SemanticQuery::Control("private-control".into()),
                expected: WaitFor::Count(0),
                deadline,
                last: Last::Count(2, MatchTrace::default()),
                reply: Box::new(move |result| {
                    send.send((index, result.err().unwrap().to_string()))
                        .unwrap();
                }),
            });
        }
        drop(send);

        waits.expire();
        let (index, error) = replies.try_recv().unwrap();
        assert_eq!(index, 0);
        assert!(error.contains("timed out waiting"));
        assert!(error.contains("last observed count 2"));
        assert!(!error.contains("private-control"));
        assert!(matches!(replies.try_recv(), Err(TryRecvError::Empty)));

        waits.fail_all("provider failed");
        waits.expire();
        waits.fail_all("another failure");
        assert_eq!(
            replies.try_recv().unwrap(),
            (1, "provider failed".to_owned())
        );
        assert!(matches!(
            replies.try_recv(),
            Err(TryRecvError::Disconnected)
        ));
    }
}
