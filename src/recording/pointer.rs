//! Presentation-only animation on the source recording clock. No synthetic input.

use super::{Entry, POINTER_CLICK_MS, PointerPhase, PointerState};
use crate::render::{self, PointerMode};

const LEAD_MS: f64 = 180.0;
const LINGER_MS: f64 = 700.0;
const TRAVEL_MS: f64 = 220.0;
const FADE_MS: f64 = 120.0;

#[derive(Clone, Copy)]
struct ButtonTransition {
    at_ms: f64,
    pressed: bool,
    from: f64,
}

impl ButtonTransition {
    fn scale(self, at_ms: f64) -> f64 {
        let duration = if self.pressed { 60.0 } else { 120.0 };
        let target = if self.pressed { 0.88 } else { 1.0 };
        mix(self.from, target, ease((at_ms - self.at_ms) / duration))
    }
}

struct Point {
    state: PointerState,
    button: Option<ButtonTransition>,
}

pub(super) struct Track {
    points: Vec<Point>,
    mode: PointerMode,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PointerFrame {
    x: f64,
    y: f64,
    opacity: f64,
    scale: f64,
    click: f64,
    pressed: bool,
}

impl Track {
    pub(super) fn new(entries: &[Entry], mode: PointerMode) -> Self {
        let mut events = entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Pointer {
                    at_ms, x, y, phase, ..
                } => Some((*at_ms, *x, *y, *phase)),
                _ => None,
            })
            .collect::<Vec<_>>();
        // Stable sorting preserves press/release order at identical timestamps.
        events.sort_by_key(|event| event.0);
        let mut points = Vec::with_capacity(events.len());
        let mut previous = None;
        let mut button: Option<ButtonTransition> = None;
        for (at_ms, x, y, phase) in events {
            let state = PointerState::apply(previous, at_ms, x, y, phase);
            if phase != PointerPhase::Move {
                button = Some(ButtonTransition {
                    at_ms: at_ms as f64,
                    pressed: state.pressed,
                    from: button.map_or(1.0, |button| button.scale(at_ms as f64)),
                });
            }
            points.push(Point { state, button });
            previous = Some(state);
        }
        Self { points, mode }
    }

    fn at(&self, at_ms: f64, cutoff: u64) -> Option<PointerFrame> {
        // Never anticipate input after the end of a retained clip.
        let points = &self.points[..self
            .points
            .partition_point(|point| point.state.at_ms <= cutoff)];
        let index = points.partition_point(|point| point.state.at_ms as f64 <= at_ms);
        let previous = index.checked_sub(1).map(|index| &points[index]);
        let next = points.get(index);
        let held = previous.is_some_and(|point| point.state.pressed);
        let persistent = self.mode.persistent();
        let reduced_motion = self.mode.reduced_motion();
        let fade_out = previous.map_or(0.0, |point| {
            1.0 - ease((at_ms - point.state.at_ms as f64 - LINGER_MS + FADE_MS) / FADE_MS)
        });
        let fade_in = next.map_or(0.0, |point| {
            ease((at_ms - point.state.at_ms as f64 + LEAD_MS) / FADE_MS)
        });
        let opacity = if held || (persistent && previous.is_some()) {
            1.0
        } else {
            fade_out.max(fade_in)
        };
        if opacity <= 0.0 {
            return None;
        }

        let destination = if reduced_motion {
            previous
                .filter(|_| persistent || held || fade_out > 0.0)
                .or(next)?
        } else {
            next.filter(|point| at_ms >= point.state.at_ms as f64 - TRAVEL_MS)
                .or(previous)?
        };
        let connected = !reduced_motion
            && previous.is_some_and(|point| {
                persistent
                    || held
                    || destination.state.at_ms.saturating_sub(point.state.at_ms) as f64
                        <= LINGER_MS + LEAD_MS
            });
        let origin = if connected {
            previous.unwrap()
        } else {
            destination
        };
        let start = (origin.state.at_ms as f64).max(destination.state.at_ms as f64 - TRAVEL_MS);
        let amount = if connected && destination.state.at_ms as f64 > start {
            ease((at_ms - start) / (destination.state.at_ms as f64 - start))
        } else {
            1.0
        };
        let click = previous
            .and_then(|point| point.state.click_at_ms)
            .map_or(0.0, |clicked| {
                (1.0 - (at_ms - clicked as f64) / POINTER_CLICK_MS as f64).clamp(0.0, 1.0)
            });
        Some(PointerFrame {
            x: mix(
                f64::from(origin.state.x),
                f64::from(destination.state.x),
                amount,
            ),
            y: mix(
                f64::from(origin.state.y),
                f64::from(destination.state.y),
                amount,
            ),
            opacity,
            scale: if reduced_motion {
                1.0
            } else {
                previous
                    .and_then(|point| point.button)
                    .map_or(1.0, |button| button.scale(at_ms))
            },
            click,
            pressed: held,
        })
    }

    pub(super) fn svg(
        &self,
        at_ms: f64,
        cutoff: u64,
        cols: u16,
        rows: u16,
        options: &render::Options,
    ) -> String {
        let Some(pointer) = self.at(at_ms, cutoff) else {
            return String::new();
        };
        if pointer.x >= f64::from(cols) || pointer.y >= f64::from(rows) {
            return String::new();
        }
        let x = f64::from(options.padding) + (pointer.x + 0.5) * f64::from(options.cell_width);
        let y = f64::from(options.padding) + (pointer.y + 0.5) * f64::from(options.cell_height);
        let unit = f64::from(options.cell_width.min(options.cell_height).max(6.0)) / 14.0;
        let scale = unit * pointer.scale;
        let ring = if pointer.click > 0.0 {
            let radius = if self.mode.reduced_motion() {
                8.0 * unit
            } else {
                ((1.0 - pointer.click) * 8.0 + 4.0) * unit
            };
            format!(
                r##"<circle data-terma-pointer-click="true" r="{radius:.3}" fill="none" stroke="#67e8f9" stroke-width="{}" opacity="{:.4}"/>"##,
                if pointer.pressed { 2.5 } else { 2.0 },
                pointer.click * 0.8,
            )
        } else {
            String::new()
        };
        // Clip to the live terminal, not the maximum canvas, padding, or captions.
        // Press scaling is anchored at the tip and never moves the target cell.
        format!(
            r##"<defs><clipPath id="terma-pointer-clip"><rect x="{padding}" y="{padding}" width="{width}" height="{height}"/></clipPath></defs><g clip-path="url(#terma-pointer-clip)"><g data-terma-pointer="true" transform="translate({x:.3} {y:.3})" opacity="{opacity:.4}">{ring}<g transform="scale({scale:.4})"><path d="M0 0 L0 14 L4 10 L7 16 L10 14 L7 8 L13 8 Z" fill="#111827" stroke="#111827" stroke-width="4" stroke-linejoin="round"/><path d="M0 0 L0 14 L4 10 L7 16 L10 14 L7 8 L13 8 Z" fill="#f9fafb" stroke="#f9fafb" stroke-width="1.4" stroke-linejoin="round"/></g></g></g>"##,
            padding = options.padding,
            width = f32::from(cols) * options.cell_width,
            height = f32::from(rows) * options.cell_height,
            opacity = pointer.opacity,
        )
    }
}

fn ease(value: f64) -> f64 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(from: f64, to: f64, amount: f64) -> f64 {
    from + (to - from) * amount
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::PointerButton;

    fn track(events: &[(u64, PointerPhase, u16)], mode: PointerMode) -> Track {
        Track::new(
            &events
                .iter()
                .map(|&(at_ms, phase, x)| Entry::Pointer {
                    at_ms,
                    x,
                    y: 2,
                    phase,
                    button: PointerButton::Primary,
                })
                .collect::<Vec<_>>(),
            mode,
        )
    }

    #[test]
    fn travel_arrives_at_input_time_and_does_not_cross_cuts_or_hidden_gaps() {
        let track = track(
            &[
                (1000, PointerPhase::Move, 10),
                (1500, PointerPhase::Press, 30),
                (1510, PointerPhase::Release, 30),
                (5000, PointerPhase::Move, 80),
            ],
            PointerMode::Fading,
        );
        assert_eq!(track.at(1390.0, u64::MAX).unwrap().x, 20.0);
        assert_eq!(track.at(1500.0, u64::MAX).unwrap().x, 30.0);
        assert_eq!(track.at(1390.0, 1400).unwrap().x, 10.0);
        assert!(track.at(3000.0, u64::MAX).is_none());
        assert_eq!(track.at(4900.0, u64::MAX).unwrap().x, 80.0);
    }

    #[test]
    fn holds_keep_drag_visible_and_fast_release_preserves_click_evidence() {
        let track = track(
            &[
                (1000, PointerPhase::Press, 10),
                (1030, PointerPhase::Release, 10),
                (2000, PointerPhase::Press, 10),
                (5000, PointerPhase::Move, 20),
                (6000, PointerPhase::Release, 20),
            ],
            PointerMode::Fading,
        );
        let before = track.at(1029.999, u64::MAX).unwrap().scale;
        let after = track.at(1030.0, u64::MAX).unwrap().scale;
        assert!((before - after).abs() < 0.0001);
        assert!(track.at(1050.0, u64::MAX).unwrap().click > 0.0);
        assert_eq!(track.at(4000.0, u64::MAX).unwrap().opacity, 1.0);
        assert_eq!(track.at(5900.0, u64::MAX).unwrap().scale, 0.88);
        assert!(track.at(6700.0, u64::MAX).is_none());

        let instant = self::track(
            &[(0, PointerPhase::Press, 2), (0, PointerPhase::Release, 2)],
            PointerMode::Fading,
        );
        let pointer = instant.at(50.0, u64::MAX).unwrap();
        assert!(!pointer.pressed);
        assert!(pointer.click > 0.0);
        assert!(
            instant
                .svg(50.0, u64::MAX, 20, 10, &render::Options::default())
                .contains("data-terma-pointer-click")
        );
    }

    #[test]
    fn persistent_modes_retain_position_but_not_press_or_click_feedback() {
        for mode in [
            PointerMode::Persistent,
            PointerMode::PersistentReducedMotion,
        ] {
            let track = track(
                &[
                    (1000, PointerPhase::Press, 10),
                    (1010, PointerPhase::Release, 10),
                    (5000, PointerPhase::Move, 30),
                ],
                mode,
            );
            let idle = track.at(4000.0, u64::MAX).unwrap();
            assert_eq!(
                (idle.x, idle.opacity, idle.scale, idle.click),
                (10.0, 1.0, 1.0, 0.0)
            );
            assert!(!idle.pressed);
            let traveling = track.at(4890.0, u64::MAX).unwrap();
            assert_eq!(traveling.x, if mode.reduced_motion() { 10.0 } else { 20.0 });
            assert_eq!(track.at(60000.0, u64::MAX).unwrap().x, 30.0);
        }
    }

    #[test]
    fn reduced_motion_keeps_fades_without_travel_or_compression() {
        let track = track(
            &[
                (1000, PointerPhase::Press, 10),
                (1010, PointerPhase::Release, 10),
                (1500, PointerPhase::Press, 30),
            ],
            PointerMode::ReducedMotion,
        );
        assert!(track.at(800.0, u64::MAX).is_none());
        assert!(track.at(880.0, u64::MAX).unwrap().opacity < 1.0);
        assert_eq!(track.at(1390.0, u64::MAX).unwrap().x, 10.0);
        assert_eq!(track.at(1550.0, u64::MAX).unwrap().scale, 1.0);
        assert!(
            track
                .svg(1550.0, u64::MAX, 20, 10, &render::Options::default())
                .is_empty()
        );
        let svg = track.svg(1550.0, u64::MAX, 40, 10, &render::Options::default());
        assert!(svg.contains("terma-pointer-clip"));
        assert!(svg.contains("width=\"360\" height=\"180\""));
        assert!(!svg.contains("NaN"));
    }

    #[test]
    fn repeated_presses_retarget_scale_without_snapping_or_accumulating() {
        let track = track(
            &[
                (1000, PointerPhase::Press, 10),
                (1030, PointerPhase::Release, 10),
                (1080, PointerPhase::Press, 10),
                (1100, PointerPhase::Move, 15),
                (1150, PointerPhase::Release, 15),
            ],
            PointerMode::Fading,
        );
        assert!(
            (track.at(1079.999, u64::MAX).unwrap().scale
                - track.at(1080.0, u64::MAX).unwrap().scale)
                .abs()
                < 0.0001
        );
        assert_eq!(track.at(1270.0, u64::MAX).unwrap().scale, 1.0);
        for ms in 900..1800 {
            if let Some(frame) = track.at(f64::from(ms), u64::MAX) {
                assert!(frame.x.is_finite() && frame.y.is_finite());
                assert!((0.88..=1.0).contains(&frame.scale));
                assert!((0.0..=1.0).contains(&frame.opacity));
            }
        }
    }

    #[test]
    fn empty_tracks_and_older_out_of_order_events_are_safe() {
        let empty = Track::new(&[], PointerMode::Fading);
        assert!(empty.at(1000.0, u64::MAX).is_none());
        let track = track(
            &[
                (1100, PointerPhase::Release, 10),
                (1000, PointerPhase::Press, 10),
            ],
            PointerMode::Persistent,
        );
        assert!(track.at(1050.0, u64::MAX).unwrap().pressed);
        assert!(!track.at(1200.0, u64::MAX).unwrap().pressed);
    }
}
