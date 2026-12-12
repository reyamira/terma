use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Args;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{recording, render, session};

#[derive(Args, Debug, Deserialize, Serialize, JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct MarkRequest {
    /// Name of a running session started with --record.
    pub name: String,
    /// Unique marker name referenced by video edit plans.
    pub marker: String,
}

impl MarkRequest {
    pub fn run(self) -> Result<()> {
        session::mark(&self.name, self.marker)
    }
}

#[derive(Args, Debug, Deserialize, Serialize, JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct MarkersRequest {
    /// Recording created by `terma start --record`.
    pub input: PathBuf,
}

impl MarkersRequest {
    /// Preserve the local CLI's file handling and snake_case JSON marker entries.
    pub fn run(self) -> Result<Vec<recording::Marker>> {
        Ok(recording::markers(&recording::read(&self.input)?))
    }

    pub(crate) fn run_local(self) -> Result<MarkerList> {
        let (_, file) = local_file(&self.input, "input recording")?;
        let recording = recording::read_file(file)?;
        Ok(MarkerList {
            markers: recording::markers(&recording)
                .into_iter()
                .map(|marker| Marker {
                    at_ms: marker.at_ms,
                    name: marker.name,
                })
                .collect(),
        })
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Marker {
    at_ms: u64,
    name: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema, ts_rs::TS)]
pub(crate) struct MarkerList {
    markers: Vec<Marker>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SaveScreenRequest {
    pub name: String,
    #[serde(default)]
    #[schemars(
        description = "Optional stable workspace window name; cannot be combined with pane"
    )]
    pub window: Option<String>,
    #[serde(default)]
    #[schemars(description = "Optional workspace pane id; omit for the composed workspace")]
    pub pane: Option<u32>,
    #[schemars(description = "PNG output path; parent directories are created")]
    pub path: PathBuf,
    #[serde(default = "default_pixel_ratio")]
    #[schemars(default = "default_pixel_ratio")]
    pub pixel_ratio: f32,
}

impl SaveScreenRequest {
    pub(crate) fn run(self) -> Result<ScreenArtifact> {
        if !self.pixel_ratio.is_finite() || self.pixel_ratio <= 0.0 {
            bail!("pixelRatio must be greater than zero");
        }
        let target = session::terminal_target(self.window, self.pane)?;
        let shot = session::show_target(&self.name, target, Duration::ZERO, Duration::ZERO)?;
        let path = self.path;
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let svg = render::svg(&shot.frame, &render::Options::default());
        render::png(&svg, &path, self.pixel_ratio)?;
        Ok(ScreenArtifact {
            name: self.name,
            path: path.to_string_lossy().into_owned(),
            cols: shot.frame.cols,
            rows: shot.frame.rows,
        })
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScreenArtifact {
    name: String,
    path: String,
    cols: u16,
    rows: u16,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema, ts_rs::TS)]
pub(crate) struct VideoArtifact {
    pub path: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VideoRequest {
    pub input: PathBuf,
    pub path: PathBuf,
    pub edit: Option<PathBuf>,
    pub fps: Option<u32>,
    #[serde(default = "default_pixel_ratio")]
    #[schemars(default = "default_pixel_ratio")]
    pub pixel_ratio: f32,
    #[serde(default = "default_tail_ms")]
    #[schemars(default = "default_tail_ms")]
    pub tail_ms: u64,
    #[serde(default)]
    pub footer: bool,
    #[serde(default)]
    pub pointer: bool,
}

fn default_pixel_ratio() -> f32 {
    2.0
}

fn default_tail_ms() -> u64 {
    1000
}

pub(crate) fn local_file(path: &Path, label: &str) -> Result<(PathBuf, File)> {
    let path = fs::canonicalize(path).with_context(|| format!("find local {label}"))?;
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Inspect an opened FIFO without blocking the worker or cancellation.
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options
        .open(&path)
        .with_context(|| format!("open local {label}"))?;
    if !file
        .metadata()
        .with_context(|| format!("inspect local {label}"))?
        .is_file()
    {
        bail!("{label} must be a local regular file");
    }
    Ok((path, file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_rejects_invalid_scales_before_contacting_a_session() {
        for pixel_ratio in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let request = SaveScreenRequest {
                name: "unused-session".into(),
                window: None,
                pane: None,
                path: PathBuf::from("unused.png"),
                pixel_ratio,
            };
            assert_eq!(
                request.run().unwrap_err().to_string(),
                "pixelRatio must be greater than zero"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn marker_listing_rejects_nonregular_inputs_before_parsing() {
        let request = MarkersRequest {
            input: std::env::temp_dir(),
        };
        assert_eq!(
            request.run_local().unwrap_err().to_string(),
            "input recording must be a local regular file"
        );
    }
}
