use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(super) struct VideoRequest {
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

pub(super) fn export(
    request: VideoRequest,
    cancelled: impl Fn() -> bool,
) -> Result<Option<CallToolResult>> {
    if cancelled() {
        return Ok(None);
    }
    if !request.pixel_ratio.is_finite() || request.pixel_ratio <= 0.0 {
        bail!("pixelRatio must be finite and greater than zero");
    }
    if request.fps.is_some_and(|fps| !(1..=1000).contains(&fps)) {
        bail!("fps must be between 1 and 1000");
    }
    let input = local_file(&request.input, "input recording")?;
    let edit = request
        .edit
        .as_deref()
        .map(|path| local_file(path, "edit plan"))
        .transpose()?;
    let output = output_path(&request.path)?;
    let executable =
        std::env::current_exe().context("locate the Terma executable for video export")?;
    let scratch = Scratch::new(
        output
            .parent()
            .context("video output needs a parent directory")?,
    )?;
    let result = export_staged(
        &request,
        &input,
        edit.as_deref(),
        &output,
        &executable,
        &scratch,
        &cancelled,
    );
    scratch.remove()?;
    result
}

fn local_file(path: &Path, label: &str) -> Result<PathBuf> {
    let path = fs::canonicalize(path).with_context(|| format!("find local {label}"))?;
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Opening a FIFO must not block cancellation or the worker.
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
    Ok(path)
}

fn output_path(path: &Path) -> Result<PathBuf> {
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
    {
        bail!("path must name a new .mp4 file");
    }
    let filename = path.file_name().context("path must name a new .mp4 file")?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).context("create the video output directory")?;
    let path = fs::canonicalize(parent)
        .context("resolve the video output directory")?
        .join(filename);
    match fs::symlink_metadata(&path) {
        Ok(_) => bail!("video output already exists; choose a new .mp4 path"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(path),
        Err(error) => Err(error).context("inspect the video output path"),
    }
}

fn export_staged(
    request: &VideoRequest,
    input: &Path,
    edit: Option<&Path>,
    output: &Path,
    executable: &Path,
    scratch: &Scratch,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<CallToolResult>> {
    if cancelled() {
        return Ok(None);
    }
    let staging = scratch.path.join("video.mp4");
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    drop(
        options
            .open(&staging)
            .context("create private video staging file")?,
    );

    let mut command = Command::new(executable);
    command
        .arg("video")
        .arg("--out")
        .arg(&staging)
        .arg("--pixel-ratio")
        .arg(request.pixel_ratio.to_string())
        .arg("--tail-ms")
        .arg(request.tail_ms.to_string())
        .env("TMPDIR", &scratch.path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        // CLI errors can contain recording text. Do not retain or return them.
        .stderr(Stdio::null());
    if let Some(edit) = edit {
        command.arg("--edit").arg(edit);
    }
    if let Some(fps) = request.fps {
        command.arg("--fps").arg(fps.to_string());
    }
    if request.footer {
        command.arg("--footer");
    }
    if request.pointer {
        command.arg("--pointer");
    }
    command.arg("--").arg(input);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    bail!("video export requires Unix process-group control");

    let mut process = ExportProcess {
        child: command.spawn().context("start the Terma video exporter")?,
        reaped: false,
    };
    loop {
        if cancelled() {
            process.stop()?;
            return Ok(None);
        }
        if process.finished()? {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    let status = process.stop()?;
    if cancelled() {
        return Ok(None);
    }
    require_success(status)?;
    let video = File::open(&staging).context("open the completed video")?;
    let metadata = video.metadata().context("inspect the completed video")?;
    if !metadata.is_file() || metadata.len() == 0 {
        bail!("video exporter produced no MP4 data; check the recording and ffmpeg installation");
    }
    video.sync_all().context("flush the completed video")?;
    drop(video);
    if cancelled() {
        return Ok(None);
    }
    // A same-filesystem hard link publishes only the finished file, never replacing a destination.
    fs::hard_link(&staging, output).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            anyhow::anyhow!("video output already exists; choose a new .mp4 path")
        } else {
            anyhow::Error::new(error).context(
                "publish video without overwriting; the output filesystem must support hard links",
            )
        }
    })?;
    let path = output.to_string_lossy();
    let mut result = CallToolResult::structured(serde_json::json!({ "path": path }));
    result.content = vec![ContentBlock::text(format!("Exported video to {path}"))];
    Ok(Some(result))
}

fn require_success(status: ExitStatus) -> Result<()> {
    if !status.success() {
        bail!(
            "video export failed ({status}); check the recording, edit plan, and ffmpeg installation; run `terma video` locally for diagnostics"
        );
    }
    Ok(())
}

struct Scratch {
    path: PathBuf,
    removed: bool,
}

impl Scratch {
    fn new(parent: &Path) -> Result<Self> {
        let path = parent.join(format!(".terma-video-{}", uuid::Uuid::new_v4()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&path)
            .context("create private video temporary directory")?;
        Ok(Self {
            path,
            removed: false,
        })
    }

    fn remove(mut self) -> Result<()> {
        fs::remove_dir_all(&self.path).context("remove private video temporary files")?;
        self.removed = true;
        Ok(())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !self.removed {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

struct ExportProcess {
    child: Child,
    reaped: bool,
}

impl ExportProcess {
    fn finished(&mut self) -> Result<bool> {
        #[cfg(unix)]
        {
            // Keep the CLI waitable until its group is stopped, preventing pid reuse.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            if unsafe {
                libc::waitid(
                    libc::P_PID,
                    self.child.id(),
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            } != 0
            {
                let error = std::io::Error::last_os_error();
                if error.kind() == std::io::ErrorKind::Interrupted {
                    return Ok(false);
                }
                return Err(error).context("inspect the video exporter");
            }
            Ok(unsafe { info.si_pid() } != 0)
        }
        #[cfg(not(unix))]
        bail!("video export requires Unix process-group control")
    }

    fn stop(&mut self) -> Result<ExitStatus> {
        #[cfg(unix)]
        {
            // ffmpeg inherits this private group. Kill the tree before reaping its CLI parent.
            let group = self.child.id() as libc::pid_t;
            if unsafe { libc::killpg(group, libc::SIGKILL) } != 0 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    return Err(error).context("stop the video exporter process group");
                }
            }
        }
        let status = self.child.wait().context("reap the video exporter")?;
        self.reaped = true;
        Ok(status)
    }
}

impl Drop for ExportProcess {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.stop();
        }
    }
}
