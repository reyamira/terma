//! SEP-2663 task state lives with the export, not the stdio connection.

use std::fs::{self, File, TryLockError};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use rmcp::{
    ErrorData,
    model::{
        CallToolResponse, CallToolResult, ContentBlock, CreateTaskResult, DetailedTask,
        ProtocolVersion, Task, TaskPayload, TaskStatus,
    },
    task_manager::current_timestamp,
};
use uuid::Uuid;

use super::{Context, blocking, format_error, video};
use crate::operations::recording::VideoRequest;

const TTL: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_EXPORTS: usize = 4;

fn modern(context: &Context) -> bool {
    context
        .protocol_version()
        .is_some_and(|v| v >= ProtocolVersion::V_2026_07_28)
}

pub(super) async fn export(
    request: VideoRequest,
    context: Context,
) -> Result<CallToolResponse, String> {
    let deferred = modern(&context)
        && context
            .client_capabilities()
            .is_some_and(|c| c.supports_tasks());
    blocking(move || {
        if deferred {
            let task = launch(request).map_err(format_error)?;
            return Ok(CallToolResponse::Task(CreateTaskResult::new(task)));
        }
        let _slot = reserve(&root().map_err(format_error)?).map_err(format_error)?;
        video::export(request, || context.ct.is_cancelled())
            .map_err(format_error)?
            .map(CallToolResponse::Complete)
            .ok_or_else(|| "video export cancelled".into())
    })
    .await
}

fn root() -> Result<PathBuf> {
    let path = crate::runtime::directory()?.join("video-tasks");
    fs::create_dir_all(&path)?;
    Ok(path)
}

// Bound ffmpeg concurrency across independent MCP processes, including legacy callers.
fn reserve(root: &Path) -> Result<File> {
    for slot in 0..MAX_EXPORTS {
        let file = File::options()
            .create(true)
            .append(true)
            .open(root.join(format!("slot-{slot}")))?;
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => continue,
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
    }
    bail!("all {MAX_EXPORTS} video exports are busy; retry after one finishes")
}

fn launch(request: VideoRequest) -> Result<Task> {
    let mut worker = Command::new(std::env::current_exe()?)
        .arg("__video-task")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("start Terma video worker")?;
    let input = worker.stdin.take().unwrap();
    let mut output = BufReader::new(worker.stdout.take().unwrap());
    // Neither the worker nor this reaper holds the client's stdio pipes open.
    std::thread::spawn(move || {
        let _ = worker.wait();
    });
    serde_json::to_writer(input, &request)?;
    let mut line = String::new();
    output.read_line(&mut line)?;
    let ack: Result<Task, String> =
        serde_json::from_str(&line).context("video worker exited before accepting the export")?;
    ack.map_err(anyhow::Error::msg)
}

struct Job {
    dir: PathBuf,
    // Held until the terminal state is visible. An unlocked working task lost its worker.
    _lease: File,
    _slot: File,
}

impl Job {
    fn create() -> Result<(Self, Task)> {
        let root = root()?;
        let slot = reserve(&root)?;
        for entry in fs::read_dir(&root)? {
            let entry = entry?;
            if entry.file_type()?.is_dir()
                && Uuid::try_parse_ascii(entry.file_name().as_encoded_bytes()).is_ok()
            {
                reap_expired(&entry.path())?;
            }
        }
        let id = Uuid::new_v4().to_string();
        let dir = root.join(&id);
        fs::create_dir(&dir)?;
        let lease = File::create_new(dir.join("owner"))?;
        lease.lock()?;
        let now = current_timestamp();
        let task = Task::new(id, TaskStatus::Working, &now, &now)
            .with_ttl_ms(TTL.as_millis() as u64)
            .with_poll_interval_ms(500)
            .with_status_message("Preparing video export");
        save(&dir, &DetailedTask::new(task.clone(), TaskPayload::Working))?;
        Ok((
            Self {
                dir,
                _lease: lease,
                _slot: slot,
            },
            task,
        ))
    }

    fn run(self, mut task: Task, request: VideoRequest) -> Result<()> {
        task.last_updated_at = current_timestamp();
        task.status_message = Some("Rendering and encoding MP4".into());
        save(
            &self.dir,
            &DetailedTask::new(task.clone(), TaskPayload::Working),
        )?;
        let cancel = self.dir.join("cancel");
        let (result, message) = match video::export(request, || cancel.exists()) {
            Ok(None) => {
                finish(
                    &self.dir,
                    task,
                    TaskPayload::Cancelled,
                    "Video export cancelled",
                )?;
                return Ok(());
            }
            Ok(Some(result)) => (result, "Video exported"),
            // An execution error is a tool result with isError, not a JSON-RPC failure.
            Err(error) => (
                CallToolResult::error(vec![ContentBlock::text(format_error(error))]),
                "Video export failed",
            ),
        };
        let serde_json::Value::Object(result) = serde_json::to_value(result)? else {
            unreachable!()
        };
        finish(&self.dir, task, TaskPayload::Completed { result }, message)?;
        Ok(())
    }
}

/// Private CLI entry point. Only acknowledge the handle once another server can read it.
#[doc(hidden)]
pub fn run_video_task() -> Result<()> {
    #[cfg(unix)]
    if unsafe { libc::setsid() } < 0 {
        return Err(io::Error::last_os_error().into());
    }
    let request = serde_json::from_reader(io::stdin().lock())?;
    let created = Job::create();
    let ack = created
        .as_ref()
        .map(|(_, task)| task)
        .map_err(|e| format!("{e:#}"));
    let mut output = io::stdout().lock();
    serde_json::to_writer(&mut output, &ack)?;
    writeln!(output)?;
    output.flush()?;
    drop(output);
    let (job, task) = created?;
    job.run(task, request)
}

fn save(dir: &Path, state: &DetailedTask) -> Result<()> {
    let temp = dir.join("pending");
    fs::write(&temp, serde_json::to_vec(state)?)?;
    fs::rename(temp, dir.join("state"))?;
    Ok(())
}

fn finish(dir: &Path, mut task: Task, payload: TaskPayload, message: &str) -> Result<DetailedTask> {
    task.last_updated_at = current_timestamp();
    task.poll_interval_ms = None;
    task.status_message = Some(message.into());
    let state = DetailedTask::new(task, payload);
    save(dir, &state)?;
    Ok(state)
}

fn reap_expired(dir: &Path) -> io::Result<bool> {
    let lease = match File::open(dir.join("owner")) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(e),
    };
    if lease
        .metadata()?
        .modified()?
        .elapsed()
        .is_ok_and(|age| age >= TTL)
        && lease.try_lock().is_ok()
    {
        fs::remove_dir_all(dir)?;
        return Ok(true);
    }
    Ok(false)
}

fn load(dir: &Path, cancel: bool) -> Result<Option<DetailedTask>> {
    if reap_expired(dir)? {
        return Ok(None);
    }
    let read =
        || -> Result<DetailedTask> { Ok(serde_json::from_slice(&fs::read(dir.join("state"))?)?) };
    let state = read()?;
    if state.status().is_terminal() {
        return Ok(Some(state));
    }
    let owner = File::open(dir.join("owner"))?;
    match owner.try_lock() {
        Ok(()) => {
            // The worker may have published its result between the first read and the lock.
            let state = read()?;
            if state.status().is_terminal() {
                return Ok(Some(state));
            }
            let message = "Video export worker exited without a result";
            let error = ErrorData::internal_error(message, None);
            let serde_json::Value::Object(error) = serde_json::to_value(error)? else {
                unreachable!()
            };
            Ok(Some(finish(
                dir,
                state.task,
                TaskPayload::Failed { error },
                message,
            )?))
        }
        Err(TryLockError::WouldBlock) => {
            if cancel {
                File::create(dir.join("cancel"))?;
            }
            Ok(Some(state))
        }
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

pub(super) async fn lookup(
    context: Context,
    id: String,
    cancel: bool,
) -> Result<DetailedTask, ErrorData> {
    if !modern(&context) {
        return Err(ErrorData::new(
            rmcp::model::ErrorCode::METHOD_NOT_FOUND,
            "Tasks require MCP 2026-07-28",
            None,
        ));
    }
    let unknown = || ErrorData::invalid_params("unknown or expired taskId", None);
    let id = Uuid::parse_str(&id).map_err(|_| unknown())?;
    blocking(move || {
        root()
            .and_then(|root| load(&root.join(id.to_string()), cancel))
            .map_err(format_error)
    })
    .await
    .map_err(|e| ErrorData::internal_error(e, None))?
    .ok_or_else(unknown)
}
