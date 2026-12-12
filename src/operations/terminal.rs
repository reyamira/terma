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
    /// Visible text that must appear in the session screen.
    text: String,
    /// Target one workspace pane instead of the active pane.
    #[arg(long)]
    #[serde(default)]
    pane: Option<u32>,
    /// Target one named workspace window's active pane.
    #[arg(long, conflicts_with = "pane")]
    #[serde(default)]
    window: Option<String>,
    /// Maximum time to wait before returning an error.
    #[arg(long = "timeout", default_value_t = default_timeout_ms(), value_name = "MS")]
    #[serde(default = "default_timeout_ms")]
    timeout_ms: u64,
}

impl Wait {
    pub fn run(self) -> Result<()> {
        session::wait_for_in(
            &self.name,
            self.window,
            self.pane,
            self.text,
            Duration::from_millis(self.timeout_ms),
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
    /// Write exact retained ANSI/VT stream bytes instead of readable retained output.
    #[arg(long)]
    #[serde(default)]
    pub ansi: bool,
}

impl Logs {
    pub fn bytes(self) -> Result<Vec<u8>> {
        Self::read(&self.name, self.window, self.ansi)
    }

    fn read(name: &str, window: Option<String>, ansi: bool) -> Result<Vec<u8>> {
        match window {
            Some(window) => session::logs_window(name, window, ansi),
            None => session::logs(name, ansi),
        }
    }

    pub(crate) fn run(self) -> Result<LogOutput> {
        let bytes = Self::read(&self.name, self.window, self.ansi)?;
        if self.ansi {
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
    cell_width: Option<u16>,
    /// New terminal cell height in pixels; defaults to current geometry.
    #[arg(long)]
    #[serde(default)]
    cell_height: Option<u16>,
}

impl Resize {
    pub fn run(&self) -> Result<()> {
        crate::shot::validate_geometry(self.rows, self.cols)?;
        session::resize(
            &self.name,
            self.cols,
            self.rows,
            self.cell_width,
            self.cell_height,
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
            encode_input(self.input)?,
            self.pace_ms,
        ))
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

fn encode_input(input: Vec<Input>) -> Result<Vec<Vec<u8>>> {
    input.into_iter().map(encode_atom).collect()
}

fn encode_atom(input: Input) -> Result<Vec<u8>> {
    Ok(match input {
        Input::Text { text } => text.into_bytes(),
        Input::Key { key } => key_bytes(key).to_vec(),
        Input::Control { letter } if letter.is_ascii_alphabetic() => {
            vec![(letter.to_ascii_uppercase() as u8) - b'@']
        }
        Input::Control { .. } => bail!("control input must be one ASCII letter"),
        Input::Bytes { bytes } => bytes,
    })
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
        let input = encode_input(vec![
            Input::Text {
                text: ":edit src/App.tsx".to_owned(),
            },
            Input::Key { key: Key::Enter },
            Input::Control { letter: 'c' },
        ])
        .unwrap();

        assert_eq!(
            input,
            [b":edit src/App.tsx".to_vec(), b"\r".to_vec(), vec![3]]
        );
    }

    #[test]
    fn screen_and_interact_requests_use_explicit_targets() {
        let screen: ScreenRequest = serde_json::from_value(serde_json::json!({
            "name": "editor"
        }))
        .unwrap();
        let interact: InteractRequest = serde_json::from_value(serde_json::json!({
            "name": "editor",
            "window": "tests",
            "input": []
        }))
        .unwrap();

        assert!(screen.window.is_none());
        assert_eq!(interact.send.window.as_deref(), Some("tests"));
        assert!(session::terminal_target(Some("tests".to_owned()), Some(3)).is_err());
    }
}
