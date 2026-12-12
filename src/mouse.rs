//! Build complete cell gestures before the target terminal negotiates their encoding.

use std::time::Duration;

use anyhow::{Result, ensure};
use rmcp::schemars;
use serde::{Deserialize, Serialize};

use crate::recording::{PointerButton, PointerPhase};
use crate::session::MouseInput;

pub const DEFAULT_STEPS: u16 = 10;
pub const DEFAULT_PACE_MS: u64 = 8;
pub const MAX_STEPS: u16 = 1000;

fn default_steps() -> u16 {
    DEFAULT_STEPS
}

fn default_pace_ms() -> u64 {
    DEFAULT_PACE_MS
}

/// One operation in zero-based application cells, relative to the target pane.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Gesture {
    /// Press and release a button at one cell. Requires mouse reporting.
    Click {
        x: u16,
        y: u16,
        #[serde(default)]
        button: PointerButton,
    },
    /// Hover at one cell without pressing a button. Requires any-event tracking (1003).
    Move { x: u16, y: u16 },
    /// Drag the primary button. Requires button-event (1002) or any-event (1003) tracking.
    Drag {
        from_x: u16,
        from_y: u16,
        to_x: u16,
        to_y: u16,
        /// Motion events including the destination.
        #[serde(default = "default_steps")]
        #[schemars(range(min = 1, max = MAX_STEPS))]
        steps: u16,
        /// Delay between events. Total delay across steps + 1 intervals cannot exceed 30000 ms.
        #[serde(default = "default_pace_ms")]
        pace_ms: u64,
    },
}

impl Gesture {
    pub(crate) fn into_input(self) -> Result<(Vec<MouseInput>, Duration)> {
        Ok(match self {
            Self::Click { x, y, button } => (click(x, y, button), Duration::ZERO),
            Self::Move { x, y } => (motion(None, (x, y), 1).collect(), Duration::ZERO),
            Self::Drag {
                from_x,
                from_y,
                to_x,
                to_y,
                steps,
                pace_ms,
            } => {
                ensure!(
                    (1..=MAX_STEPS).contains(&steps),
                    "drag steps must be between 1 and {MAX_STEPS}"
                );
                // One request holds the session worker for the entire drag, including release.
                ensure!(
                    pace_ms <= 30_000 / (u64::from(steps) + 1),
                    "drag delay (steps + 1) * paceMs must not exceed 30000 ms"
                );
                (
                    drag((from_x, from_y), (to_x, to_y), steps),
                    Duration::from_millis(pace_ms),
                )
            }
        })
    }
}

pub fn click(x: u16, y: u16, button: PointerButton) -> Vec<MouseInput> {
    vec![
        MouseInput {
            x,
            y,
            phase: PointerPhase::Press,
            button,
        },
        MouseInput {
            x,
            y,
            phase: PointerPhase::Release,
            button,
        },
    ]
}

pub fn drag(from: (u16, u16), to: (u16, u16), steps: u16) -> Vec<MouseInput> {
    let mut input = Vec::with_capacity(usize::from(steps) + 2);
    let button = PointerButton::Primary;
    input.push(MouseInput {
        x: from.0,
        y: from.1,
        phase: PointerPhase::Press,
        button,
    });
    input.extend(motion(Some(from), to, steps));
    input.push(MouseInput {
        x: to.0,
        y: to.1,
        phase: PointerPhase::Release,
        button,
    });
    input
}

pub fn motion(
    from: Option<(u16, u16)>,
    to: (u16, u16),
    steps: u16,
) -> impl Iterator<Item = MouseInput> {
    let (from, steps) = from.map_or((to, 1), |from| (from, steps));
    (1..=steps).map(move |step| MouseInput {
        x: interpolate(from.0, to.0, step, steps),
        y: interpolate(from.1, to.1, step, steps),
        phase: PointerPhase::Move,
        button: PointerButton::Primary,
    })
}

fn interpolate(from: u16, to: u16, step: u16, steps: u16) -> u16 {
    let from = i64::from(from);
    let distance = i64::from(to) - from;
    (from + distance * i64::from(step) / i64::from(steps)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_limits_include_release_and_reject_overflow_before_dispatch() {
        let plan = |steps, pace_ms| {
            Gesture::Drag {
                from_x: 3,
                from_y: 0,
                to_x: 1,
                to_y: 2,
                steps,
                pace_ms,
            }
            .into_input()
        };
        assert!(plan(0, 0).is_err());
        assert!(plan(1001, 0).is_err());
        assert!(plan(1000, u64::MAX).is_err());
        assert!(plan(2, 10_001).is_err());
        let (events, pace) = plan(2, 10_000).unwrap();
        assert_eq!(pace, Duration::from_secs(10));
        assert_eq!(
            events
                .iter()
                .map(|e| (e.x, e.y, e.phase))
                .collect::<Vec<_>>(),
            [
                (3, 0, PointerPhase::Press),
                (2, 1, PointerPhase::Move),
                (1, 2, PointerPhase::Move),
                (1, 2, PointerPhase::Release),
            ]
        );
    }
}
