use anyhow::{Result, bail};
use libghostty_vt::{
    key::Mods,
    mouse::{Action, Button, Encoder, EncoderSize, Event, Position},
};

use super::TerminalCore;
use crate::recording::{PointerButton, PointerPhase};
use crate::session::MouseInput;

/// One snapshot of a pane's negotiated protocol and geometry per input batch.
pub(crate) struct MouseEncoder {
    encoder: Encoder<'static>,
    event: Event<'static>,
    width: f32,
    height: f32,
}

// The longest report is SGR pixels: a button code and two decimal u32 coordinates.
#[derive(Default)]
pub(crate) struct Report {
    data: [u8; 32],
    len: usize,
}

impl Report {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }
}

impl TerminalCore {
    pub(crate) fn mouse_encoder(
        &self,
        cols: u16,
        rows: u16,
        cell_width: u16,
        cell_height: u16,
    ) -> Result<MouseEncoder> {
        let width = u32::from(cell_width.max(1));
        let height = u32::from(cell_height.max(1));
        let mut encoder = Encoder::new()?;
        encoder
            .set_options_from_terminal(&self.terminal)
            // Tape steps deliberately include repeated cells and their original timing.
            .set_track_last_cell(false)
            .set_size(EncoderSize {
                screen_width: u32::from(cols) * width,
                screen_height: u32::from(rows) * height,
                cell_width: width,
                cell_height: height,
                padding_top: 0,
                padding_bottom: 0,
                padding_left: 0,
                padding_right: 0,
            });
        Ok(MouseEncoder {
            encoder,
            event: Event::new()?,
            width: width as f32,
            height: height as f32,
        })
    }
}

impl MouseEncoder {
    fn encode(
        &mut self,
        x: u16,
        y: u16,
        action: Action,
        button: Option<Button>,
        mods: Mods,
    ) -> Result<Report> {
        self.event
            .set_position(Position {
                x: (f32::from(x) + 0.5) * self.width,
                y: (f32::from(y) + 0.5) * self.height,
            })
            .set_action(action)
            .set_button(button)
            .set_mods(mods);
        self.encoder
            .set_any_button_pressed(button.is_some() && action != Action::Release);
        let mut report = Report::default();
        report.len = self.encoder.encode(&self.event, &mut report.data)?;
        Ok(report)
    }

    /// Preflight the entire gesture. A refused motion must not leave a pressed button in the PTY.
    pub(crate) fn gesture(&mut self, input: &[MouseInput]) -> Result<Vec<Report>> {
        let mut held = None;
        let mut reports = Vec::with_capacity(input.len());
        for step in input {
            let button = match step.button {
                PointerButton::Primary => Button::Left,
                PointerButton::Secondary => Button::Right,
            };
            let (action, button) = match step.phase {
                PointerPhase::Press => {
                    held = Some(button);
                    (Action::Press, held)
                }
                PointerPhase::Move => (Action::Motion, held),
                PointerPhase::Release => (Action::Release, held.take()),
            };
            let report = self.encode(step.x, step.y, action, button, Mods::empty())?;
            // X10 press-only tracking intentionally omits the corresponding release.
            if report.bytes().is_empty() && action != Action::Release {
                bail!(
                    "application mouse reporting does not support this action or coordinate; enable tracking for clicks, DECSET 1002 for drags or 1003 for hover"
                );
            }
            reports.push(report);
        }
        Ok(reports)
    }

    /// Decode the attached terminal's SGR button field, then encode for the target pane.
    pub(crate) fn attached(&mut self, code: u8, release: bool, x: u16, y: u16) -> Result<Report> {
        let button = match code & 0xc3 {
            0 => Some(Button::Left),
            1 => Some(Button::Middle),
            2 => Some(Button::Right),
            3 => None,
            64 => Some(Button::Four),
            65 => Some(Button::Five),
            66 => Some(Button::Six),
            67 => Some(Button::Seven),
            128 => Some(Button::Eight),
            129 => Some(Button::Nine),
            _ => return Ok(Report::default()),
        };
        let mut mods = Mods::empty();
        mods.set(Mods::SHIFT, code & 4 != 0);
        mods.set(Mods::ALT, code & 8 != 0);
        mods.set(Mods::CTRL, code & 16 != 0);
        let action = if release {
            Action::Release
        } else if code & 32 != 0 {
            Action::Motion
        } else {
            Action::Press
        };
        self.encode(x, y, action, button, mods)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_uses_pane_modes_for_wheel_modifiers_motion_and_pixels() {
        let mut terminal = TerminalCore::new(10, 40, 0).unwrap();
        let mut mouse = terminal.mouse_encoder(40, 10, 10, 20).unwrap();
        assert!(mouse.attached(0, false, 2, 3).unwrap().bytes().is_empty());
        terminal.apply_output(b"\x1b[?1000h");
        let mut mouse = terminal.mouse_encoder(40, 10, 10, 20).unwrap();
        assert_eq!(
            mouse.attached(0, false, 2, 3).unwrap().bytes(),
            b"\x1b[M #$"
        );
        assert!(mouse.attached(35, false, 2, 3).unwrap().bytes().is_empty());
        terminal.apply_output(b"\x1b[?1003h\x1b[?1006h");
        let mut mouse = terminal.mouse_encoder(40, 10, 10, 20).unwrap();
        assert_eq!(
            mouse.attached(64, false, 2, 3).unwrap().bytes(),
            b"\x1b[<64;3;4M"
        );
        assert_eq!(
            mouse.attached(30, true, 2, 3).unwrap().bytes(),
            b"\x1b[<30;3;4m"
        );
        terminal.apply_output(b"\x1b[?1016h");
        let mut mouse = terminal.mouse_encoder(40, 10, 10, 20).unwrap();
        assert_eq!(
            mouse.attached(35, false, 2, 3).unwrap().bytes(),
            b"\x1b[<35;25;70M"
        );
    }
}
