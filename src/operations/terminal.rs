use std::time::Duration;

use anyhow::{Result, bail};
use base64::Engine;
use clap::Args;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{lifecycle::state, session};

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Wait {
    /// Name of a running session.
    pub(crate) name: String,
    /// Target one workspace pane instead of the active pane.
    #[arg(long)]
    #[serde(default)]
    pane: Option<u32>,
    /// Target one named workspace window's active pane.
    #[arg(long, conflicts_with = "pane")]
    #[serde(default)]
    window: Option<String>,
    #[command(flatten)]
    #[serde(flatten)]
    pub(crate) params: WaitForTextParams,
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WaitForTextParams {
    /// Visible text that must appear in the session screen.
    pub(crate) text: String,
    /// Maximum time to wait before returning an error.
    #[arg(long = "timeout", default_value_t = default_timeout_ms(), value_name = "MS")]
    #[serde(default = "default_timeout_ms")]
    pub(crate) timeout_ms: u64,
}

impl Wait {
    pub fn run(self) -> Result<()> {
        session::wait_for_in(
            &self.name,
            self.window,
            self.pane,
            self.params.text,
            Duration::from_millis(self.params.timeout_ms),
        )
    }
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Logs {
    /// Name of a running or inspectable exited session.
    name: String,
    /// Read the active pane logs from one named workspace window.
    #[arg(long)]
    #[serde(default)]
    window: Option<String>,
    #[command(flatten)]
    #[serde(flatten)]
    pub params: LogsParams,
}

#[derive(Args, Debug, Default, Serialize, Deserialize, JsonSchema, TS)]
pub struct LogsParams {
    /// Write exact retained ANSI/VT stream bytes instead of readable retained output.
    #[arg(long)]
    #[serde(default)]
    pub ansi: bool,
}

impl Logs {
    pub fn bytes(self) -> Result<Vec<u8>> {
        Self::read(&self.name, self.window, self.params.ansi)
    }

    fn read(name: &str, window: Option<String>, ansi: bool) -> Result<Vec<u8>> {
        match window {
            Some(window) => session::logs_window(name, window, ansi),
            None => session::logs(name, ansi),
        }
    }

    pub(crate) fn run(self) -> Result<LogOutput> {
        let bytes = Self::read(&self.name, self.window, self.params.ansi)?;
        if self.params.ansi {
            Ok(LogOutput::Ansi {
                name: self.name,
                ansi_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
            })
        } else {
            Ok(LogOutput::Text {
                name: self.name,
                text: String::from_utf8(bytes)?,
            })
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(untagged)]
#[schemars(extend("type" = "object"))]
pub(crate) enum LogOutput {
    Text {
        name: String,
        text: String,
    },
    Ansi {
        name: String,
        #[serde(rename = "ansiBase64")]
        ansi_base64: String,
    },
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct Resize {
    /// Name of a running session.
    pub(crate) name: String,
    #[command(flatten)]
    #[serde(flatten)]
    pub(crate) params: ResizeParams,
}

#[derive(Args, Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResizeParams {
    /// New terminal width in cells.
    #[arg(long)]
    #[schemars(range(min = 1))]
    pub(crate) cols: u16,
    /// New terminal height in cells.
    #[arg(long)]
    #[schemars(range(min = 1))]
    pub(crate) rows: u16,
    /// New terminal cell width in pixels; defaults to current geometry.
    #[arg(long)]
    #[serde(default)]
    pub(crate) cell_width: Option<u16>,
    /// New terminal cell height in pixels; defaults to current geometry.
    #[arg(long)]
    #[serde(default)]
    pub(crate) cell_height: Option<u16>,
}

impl Resize {
    pub fn run(&self) -> Result<()> {
        crate::shot::validate_geometry(self.params.rows, self.params.cols)?;
        session::resize(
            &self.name,
            self.params.cols,
            self.params.rows,
            self.params.cell_width,
            self.params.cell_height,
        )
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScreenRequest {
    pub name: String,
    #[serde(default)]
    #[schemars(
        description = "Optional stable workspace window name; cannot be combined with pane"
    )]
    pub window: Option<String>,
    #[serde(default)]
    #[schemars(description = "Optional workspace pane id; omit for the composed workspace")]
    pub pane: Option<u32>,
}

impl ScreenRequest {
    pub fn run(self) -> Result<Screen> {
        let target = session::terminal_target(self.window, self.pane)?;
        capture_target(self.name, target)
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct Screen {
    pub name: String,
    pub text: String,
    pub state: String,
    pub cols: u16,
    pub rows: u16,
}

fn capture_target(name: String, target: session::TerminalTarget) -> Result<Screen> {
    let (shot, status) =
        session::show_target_with_status(&name, target, Duration::ZERO, Duration::ZERO)?;
    Ok(Screen {
        name,
        text: shot.frame.text(),
        state: state(status.state).to_owned(),
        cols: shot.frame.cols,
        rows: shot.frame.rows,
    })
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct SendRequest {
    pub(crate) name: String,
    #[serde(default)]
    #[schemars(
        description = "Optional stable workspace window name; cannot be combined with pane"
    )]
    window: Option<String>,
    #[serde(default)]
    #[schemars(description = "Optional workspace pane id; omit for the active pane")]
    pane: Option<u32>,
    #[schemars(description = "Ordered typed terminal input")]
    input: Vec<Input>,
    #[serde(default)]
    pace_ms: u64,
}

impl SendRequest {
    pub fn run(self) -> Result<String> {
        let name = self.into_encoded()?.send()?;
        Ok(format!("sent input to {name}"))
    }

    fn into_encoded(self) -> Result<EncodedInput> {
        Ok(EncodedInput::from_bytes(
            self.name,
            self.window,
            self.pane,
            encode_input(self.input.into_iter().map(Ok), false)?,
            self.pace_ms,
        ))
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SendParams {
    input: Vec<InputAtom>,
    #[serde(default)]
    pace_ms: u64,
}

impl SendParams {
    pub(crate) fn into_input(self) -> Result<(Vec<Vec<u8>>, Duration)> {
        let input = encode_input(
            self.input.into_iter().map(Input::try_from),
            self.pace_ms > 0,
        )?;
        Ok((input, Duration::from_millis(self.pace_ms)))
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
enum InputAtom {
    Text { value: String },
    Key { value: Key },
    Control { value: String },
    Bytes { value: Vec<u8> },
}

impl TryFrom<InputAtom> for Input {
    type Error = anyhow::Error;

    fn try_from(atom: InputAtom) -> Result<Self> {
        Ok(match atom {
            InputAtom::Text { value } => Self::Text { text: value },
            InputAtom::Key { value } => Self::Key { key: value },
            InputAtom::Control { value } => {
                if value.len() != 1 || !value.as_bytes()[0].is_ascii_alphabetic() {
                    bail!("control input value must be one ASCII letter");
                }
                Self::Control {
                    letter: char::from(value.as_bytes()[0]),
                }
            }
            InputAtom::Bytes { value } => Self::Bytes { bytes: value },
        })
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct InteractRequest {
    #[serde(flatten)]
    send: SendRequest,
    #[serde(default)]
    #[schemars(description = "Optional visible text to await after sending input")]
    wait_for: Option<String>,
    #[serde(default = "default_timeout_ms")]
    #[schemars(
        description = "Maximum wait for waitFor text. Defaults to 5000; omit unless intentionally overriding, and never send an explicit 5000"
    )]
    timeout_ms: u64,
}

impl InteractRequest {
    pub(crate) fn run(self) -> Result<Screen> {
        self.send
            .into_encoded()?
            .interact(self.wait_for, self.timeout_ms)
    }
}

/// Input already encoded by the CLI; do not interpret it as typed MCP atoms.
#[derive(Debug)]
pub struct EncodedInput {
    name: String,
    window: Option<String>,
    pane: Option<u32>,
    input: Vec<Vec<u8>>,
    pace_ms: u64,
}

impl EncodedInput {
    pub fn from_bytes(
        name: String,
        window: Option<String>,
        pane: Option<u32>,
        input: Vec<Vec<u8>>,
        pace_ms: u64,
    ) -> Self {
        Self {
            name,
            window,
            pane,
            input,
            pace_ms,
        }
    }

    pub fn run(self) -> Result<()> {
        self.send().map(|_| ())
    }

    fn send(self) -> Result<String> {
        let target = session::terminal_target(self.window, self.pane)?;
        session::send_to_target(
            &self.name,
            target,
            self.input,
            Duration::from_millis(self.pace_ms),
        )?;
        Ok(self.name)
    }

    pub fn interact(self, wait_for: Option<String>, timeout_ms: u64) -> Result<Screen> {
        let target = session::terminal_target(self.window, self.pane)?;
        if !self.input.is_empty() {
            session::send_to_target(
                &self.name,
                target.clone(),
                self.input,
                Duration::from_millis(self.pace_ms),
            )?;
        }
        if let Some(text) = wait_for {
            session::wait_for_target(
                &self.name,
                target.clone(),
                text,
                Duration::from_millis(timeout_ms),
            )?;
        }
        capture_target(self.name, target)
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Input {
    Text { text: String },
    Key { key: Key },
    Control { letter: char },
    Bytes { bytes: Vec<u8> },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
enum Key {
    Enter,
    Escape,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Tab,
    ShiftTab,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
}

fn encode_input(
    input: impl IntoIterator<Item = Result<Input>>,
    paced: bool,
) -> Result<Vec<Vec<u8>>> {
    let input = input.into_iter();
    let mut output = Vec::with_capacity(input.size_hint().0);
    for atom in input {
        match atom? {
            Input::Text { text } if paced => {
                output.extend(text.chars().map(|letter| {
                    let mut bytes = [0; 4];
                    letter.encode_utf8(&mut bytes).as_bytes().to_vec()
                }));
            }
            Input::Text { text } => output.push(text.into_bytes()),
            Input::Key { key } => output.push(key_bytes(key).to_vec()),
            Input::Control { letter } if letter.is_ascii_alphabetic() => {
                output.push(vec![(letter.to_ascii_uppercase() as u8) - b'@']);
            }
            Input::Control { .. } => bail!("control input must be one ASCII letter"),
            Input::Bytes { bytes } => output.push(bytes),
        }
    }
    Ok(output)
}

fn key_bytes(key: Key) -> &'static [u8] {
    match key {
        Key::Enter => b"\r",
        Key::Escape => b"\x1b",
        Key::ArrowUp => b"\x1b[A",
        Key::ArrowDown => b"\x1b[B",
        Key::ArrowLeft => b"\x1b[D",
        Key::ArrowRight => b"\x1b[C",
        Key::Tab => b"\t",
        Key::ShiftTab => b"\x1b[Z",
        Key::Backspace => b"\x7f",
        Key::Delete => b"\x1b[3~",
        Key::Home => b"\x1b[H",
        Key::End => b"\x1b[F",
        Key::PageUp => b"\x1b[5~",
        Key::PageDown => b"\x1b[6~",
    }
}

pub const fn default_timeout_ms() -> u64 {
    5_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_typed_input_without_shell_escaping() {
        let input = encode_input(
            [
                Input::Text {
                    text: ":edit src/App.tsx".to_owned(),
                },
                Input::Key { key: Key::Enter },
                Input::Control { letter: 'c' },
            ]
            .into_iter()
            .map(Ok),
            false,
        )
        .unwrap();

        assert_eq!(
            input,
            [b":edit src/App.tsx".to_vec(), b"\r".to_vec(), vec![3]]
        );
    }

    #[test]
    fn driver_pacing_splits_unicode_text_but_not_keys_or_bytes() {
        let params = SendParams {
            input: vec![
                InputAtom::Text {
                    value: "aé\u{10400}".to_owned(),
                },
                InputAtom::Key {
                    value: Key::ArrowUp,
                },
                InputAtom::Bytes {
                    value: vec![0, 255],
                },
            ],
            pace_ms: 10,
        };
        let (input, pace) = params.into_input().unwrap();

        assert_eq!(
            input,
            [
                b"a".to_vec(),
                "é".as_bytes().to_vec(),
                "\u{10400}".as_bytes().to_vec(),
                b"\x1b[A".to_vec(),
                vec![0, 255],
            ]
        );
        assert_eq!(pace, Duration::from_millis(10));
    }

    #[test]
    fn driver_control_input_requires_one_ascii_letter() {
        let control = |value: &str| SendParams {
            input: vec![InputAtom::Control {
                value: value.to_owned(),
            }],
            pace_ms: 0,
        };
        assert_eq!(control("C").into_input().unwrap().0, [vec![3]]);
        for value in ["", "meta", "1", "é", "@", "\n"] {
            assert_eq!(
                control(value).into_input().unwrap_err().to_string(),
                "control input value must be one ASCII letter"
            );
        }
    }
}
