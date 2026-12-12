#![cfg(unix)]

use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixListener;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, ExitStatus, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct NamedSession {
    binary: &'static str,
    runtime: PathBuf,
    name: &'static str,
}

impl NamedSession {
    fn new(label: &str, name: &'static str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // A platform's TMPDIR can already consume most of a Unix socket address.
        let runtime = PathBuf::from(format!("/tmp/terma-{label}-{}-{nonce}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&runtime).unwrap();
        Self {
            binary: env!("CARGO_BIN_EXE_terma"),
            runtime: runtime.canonicalize().unwrap(),
            name,
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(self.binary);
        command.env("TERMA_RUNTIME_DIR", &self.runtime);
        command
    }

    fn output(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }
}

impl Drop for NamedSession {
    fn drop(&mut self) {
        if let Ok(child) = self
            .command()
            .args(["stop", self.name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            let _ = BoundedChild(child).wait_until(Instant::now() + Duration::from_secs(2));
        }
        let _ = fs::remove_dir_all(&self.runtime);
    }
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

struct BoundedChild(Child);

impl BoundedChild {
    fn wait_until(&mut self, deadline: Instant) -> io::Result<Option<ExitStatus>> {
        let pid = self.0.id();
        let (finished, completion) = std::sync::mpsc::sync_channel(1);
        thread::spawn(move || {
            let result = loop {
                let mut status = std::mem::MaybeUninit::<libc::siginfo_t>::uninit();
                // Leave reaping to Child so its cached exit status stays authoritative.
                let result = unsafe {
                    libc::waitid(
                        libc::P_PID,
                        pid as libc::id_t,
                        status.as_mut_ptr(),
                        libc::WEXITED | libc::WNOWAIT,
                    )
                };
                if result == 0 {
                    break Ok(());
                }
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    break Err(error);
                }
            };
            let _ = finished.send(result);
        });
        match completion.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(result) => {
                result?;
                self.0.wait().map(Some)
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(error) => Err(io::Error::other(error)),
        }
    }
}

impl Drop for BoundedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn next_json_line(output: &mut BufReader<ChildStdout>, deadline: Instant) -> serde_json::Value {
    let mut line = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "event stream exceeded its deadline");
        if output.buffer().is_empty() {
            let mut descriptor = libc::pollfd {
                fd: output.get_ref().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let timeout = (remaining.as_millis() + 1).min(i32::MAX as u128) as i32;
            let ready = unsafe { libc::poll(&mut descriptor, 1, timeout) };
            if ready < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            assert!(
                ready > 0,
                "event stream did not produce a complete JSON line"
            );
        }
        let chunk = output.fill_buf().unwrap();
        assert!(
            !chunk.is_empty(),
            "event stream ended before a complete JSON line"
        );
        let len = chunk
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(chunk.len(), |n| n + 1);
        line.extend_from_slice(&chunk[..len]);
        output.consume(len);
        assert!(line.len() < 1024 * 1024, "unexpectedly large JSON message");
        if line.ends_with(b"\n") {
            break;
        }
    }
    serde_json::from_slice(&line).expect("event must be JSON")
}

struct McpClient {
    server: BoundedChild,
    output: BufReader<ChildStdout>,
    deadline: Instant,
    id: u64,
    name: &'static str,
}

impl McpClient {
    fn new(session: &NamedSession, deadline: Instant) -> Self {
        let mut server = BoundedChild(
            session
                .command()
                .arg("mcp")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let output = BufReader::new(server.0.stdout.take().unwrap());
        Self {
            server,
            output,
            deadline,
            id: 0,
            name: session.name,
        }
    }

    fn request(&mut self, method: &str, mut params: serde_json::Value) -> serde_json::Value {
        self.id += 1;
        params["_meta"]["io.modelcontextprotocol/protocolVersion"] = "2026-07-28".into();
        let capabilities = &mut params["_meta"]["io.modelcontextprotocol/clientCapabilities"];
        if capabilities.is_null() {
            *capabilities = serde_json::json!({});
        }
        writeln!(
            self.server.0.stdin.as_mut().unwrap(),
            "{}",
            serde_json::json!({"jsonrpc":"2.0", "id":self.id, "method":method, "params":params})
        )
        .unwrap();
        let response = next_json_line(&mut self.output, self.deadline);
        assert_eq!(response["id"], self.id, "{response}");
        response
    }

    fn tool(&mut self, name: &str, arguments: serde_json::Value) -> serde_json::Value {
        self.request(
            "tools/call",
            serde_json::json!({"name": name, "arguments": arguments}),
        )
    }

    fn call(&mut self, name: &str, arguments: serde_json::Value) -> serde_json::Value {
        let mut response = self.tool(name, arguments);
        assert!(response["result"].is_object(), "{response}");
        assert_ne!(response["result"]["isError"], true, "{response}");
        response["result"].take()
    }

    fn screen(&mut self) -> serde_json::Value {
        self.call("get_screen", serde_json::json!({"name": self.name}))["structuredContent"].take()
    }

    fn close(mut self) {
        drop(self.server.0.stdin.take());
        assert!(
            self.server
                .wait_until(self.deadline)
                .unwrap()
                .expect("MCP server did not exit after stdin closed")
                .success()
        );
    }
}

fn mcp_request(
    session: &NamedSession,
    method: &str,
    params: serde_json::Value,
    deadline: Instant,
) -> serde_json::Value {
    let mut client = McpClient::new(session, deadline);
    let response = client.request(method, params);
    client.close();
    response
}

fn assert_session_event(event: &serde_json::Value, sequence: &mut u64) {
    assert_eq!(event["seq"].as_u64(), Some(*sequence), "{event}");
    *sequence += 1;
    for key in event.as_object().expect("event must be an object").keys() {
        assert!(
            matches!(
                key.as_str(),
                "seq" | "kind" | "pane" | "window" | "cols" | "rows"
            ),
            "unexpected event data: {event}"
        );
    }
}

fn next_session_event(
    output: &mut BufReader<ChildStdout>,
    deadline: Instant,
    sequence: &mut u64,
) -> serde_json::Value {
    let event = next_json_line(output, deadline);
    assert_session_event(&event, sequence);
    event
}

fn start_event_session(session: &NamedSession, deadline: Instant) -> impl Fn(&[&str]) + '_ {
    let control = move |args: &[&str]| {
        let mut child = BoundedChild(
            session
                .command()
                .args(args)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        assert!(
            child
                .wait_until(deadline)
                .expect("wait for control")
                .expect("control command exceeded its deadline")
                .success(),
            "control failed: {args:?}"
        );
    };
    control(&[
        "start",
        session.name,
        "--",
        "/bin/sh",
        "-c",
        "stty -echo; printf READY; while IFS= read -r line; do printf 'OUTPUT:%s\\007\\n' \"$line\"; done",
    ]);
    control(&["wait", session.name, "READY", "--timeout", "1500"]);
    control
}

#[test]
fn events_deliver_live_activity_without_blocking_controls_and_close_cleanly() {
    let session = NamedSession::new("events", "events-test");
    let deadline = Instant::now() + Duration::from_secs(5);
    let control = start_event_session(&session, deadline);

    let subscribe = |selector: &[&str]| {
        let mut child = BoundedChild(
            session
                .command()
                .args(["events", session.name])
                .args(selector)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let output = BufReader::new(child.0.stdout.take().unwrap());
        (child, output)
    };
    let (mut subscriber, mut output) = subscribe(&["--pane", "0"]);
    let mut sequence = 0;
    assert_eq!(
        next_session_event(&mut output, deadline, &mut sequence)["kind"],
        "ready"
    );

    control(&["status", session.name, "--json"]);
    control(&["resize", session.name, "--cols", "82", "--rows", "25"]);
    control(&["send", session.name, "text:live-event", "enter"]);
    let (mut saw_output, mut saw_bell, mut saw_resize) = (false, false, false);
    while !(saw_output && saw_bell && saw_resize) {
        let event = next_session_event(&mut output, deadline, &mut sequence);
        match event["kind"].as_str().unwrap() {
            "output" => {
                assert_eq!(event["pane"], 0);
                saw_output = true;
            }
            "bell" => {
                assert_eq!(event["pane"], 0);
                saw_bell = true;
            }
            "resize" => {
                assert_eq!(event["cols"], 82);
                assert_eq!(event["rows"], 25);
                saw_resize = true;
            }
            kind => panic!("unexpected live event: {kind}"),
        }
    }

    let (mut broken_subscriber, mut broken_output) = subscribe(&[]);
    let mut broken_sequence = 0;
    assert_eq!(
        next_session_event(&mut broken_output, deadline, &mut broken_sequence)["kind"],
        "ready"
    );
    drop(broken_output);
    control(&["resize", session.name, "--cols", "83", "--rows", "26"]);
    assert!(
        broken_subscriber
            .wait_until(deadline)
            .unwrap()
            .expect("broken-pipe subscriber did not exit")
            .success()
    );

    control(&["stop", session.name]);
    loop {
        let event = next_session_event(&mut output, deadline, &mut sequence);
        if event["kind"] == "closed" {
            break;
        }
    }
    assert!(
        subscriber
            .wait_until(deadline)
            .unwrap()
            .expect("closed subscriber did not exit")
            .success()
    );
}

#[test]
fn mcp_rejects_duplicate_start_without_replacing_the_cli_session() {
    use serde_json::json;

    let session = NamedSession::new("mcp-conflict", "mcp-conflict-test");
    let deadline = Instant::now() + Duration::from_secs(5);
    let control = start_event_session(&session, deadline);
    let response = mcp_request(
        &session,
        "tools/call",
        json!({"name":"start_session", "arguments":{
            "name":session.name, "command":["/bin/sh", "-c", "exit 0"]
        }}),
        deadline,
    );
    assert_eq!(response["result"]["isError"], true, "{response}");
    control(&["send", session.name, "text:still-running", "enter"]);
    control(&[
        "wait",
        session.name,
        "OUTPUT:still-running",
        "--timeout",
        "1500",
    ]);
}

#[test]
fn mcp_launches_persistent_cli_sessions_and_restarts_without_losing_settings() {
    use serde_json::{Value, json};

    let session = NamedSession::new("mcp-launch", "mcp-launch-test");
    let deadline = Instant::now() + Duration::from_secs(10);
    let discovery = mcp_request(&session, "tools/list", json!({}), deadline);
    let tools = discovery["result"]["tools"].as_array().unwrap();
    let tool = |name| tools.iter().find(|tool| tool["name"] == name).unwrap();
    for name in ["start_session", "restart_session"] {
        assert_eq!(
            tool(name)["inputSchema"]["properties"]["command"]["type"],
            "array"
        );
        assert_eq!(
            tool(name)["outputSchema"],
            tool("get_session_status")["outputSchema"]
        );
    }
    let required = tool("start_session")["inputSchema"]["required"]
        .as_array()
        .unwrap();
    assert!(required.contains(&json!("name")));
    assert!(required.contains(&json!("command")));
    assert!(
        !tool("restart_session")["inputSchema"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("command"))
    );

    let call = |name: &str, arguments: Value| {
        let response = mcp_request(
            &session,
            "tools/call",
            json!({"name": name, "arguments": arguments}),
            deadline,
        );
        assert!(response["result"].is_object(), "{response}");
        assert_ne!(response["result"]["isError"], true, "{response}");
        let details = response["result"]["structuredContent"].clone();
        assert!(details.is_object(), "{response}");
        details
    };
    let status = || {
        let output = session.output(&["status", session.name, "--json"]);
        assert_success(&output);
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let wait = |text: &str| {
        assert_success(&session.output(&["wait", session.name, text, "--timeout", "1500"]));
    };
    let command = json!([
        "/bin/sh",
        "-c",
        "count=0; stty -echo; printf READY; while IFS= read -r line; do count=$((count + 1)); printf 'OUTPUT:%s:%s\\n' \"$count\" \"$line\"; done"
    ]);
    let recording = session.runtime.join("launch.terma");
    let launched = call(
        "start_session",
        json!({
            "name": session.name, "command": command, "cwd": session.runtime,
            "cols": 93, "rows": 31, "cellWidth": 8, "cellHeight": 16,
            "maxBytes": 8192, "host": "opentui", "color": "always",
            "record": recording, "recordPointer": true
        }),
    );
    assert_eq!(launched["name"], session.name);
    assert_eq!(launched["state"], "running");
    assert_eq!(launched["command"], command);
    assert_eq!(launched["cwd"], json!(session.runtime));
    assert_eq!(launched["cols"], 93);
    assert_eq!(launched["rows"], 31);
    assert_eq!(launched["cellWidth"], 8);
    assert_eq!(launched["cellHeight"], 16);
    assert_eq!(launched["recording"], true);
    assert_eq!(launched["recordingPath"], json!(recording));
    // Every request closes its server, so CLI input also proves disconnect persistence.
    wait("READY");
    assert_success(&session.output(&["send", session.name, "text:from-cli", "enter"]));
    wait("OUTPUT:1:from-cli");
    let original = status()["launch"].clone();
    assert_eq!(original["max_bytes"], 8192);
    assert_eq!(original["opentui_host"], true);
    assert_eq!(original["color"], "always");
    assert_eq!(original["pointer_recording"], true);
    let observed = mcp_request(
        &session,
        "tools/call",
        json!({"name": "get_session_status", "arguments": {"name": session.name}}),
        deadline,
    );
    assert_eq!(
        observed["result"]["structuredContent"]["command"], command,
        "{observed}"
    );

    for invalid in [
        json!({"name": session.name, "cols": 0}),
        json!({"name": session.name, "command": []}),
        json!({"name": session.name, "cwd": session.runtime.join("no-such-dir")}),
        json!({"name": session.name, "command": [session.runtime.join("missing-command")]}),
    ] {
        let response = mcp_request(
            &session,
            "tools/call",
            json!({"name": "restart_session", "arguments": invalid}),
            deadline,
        );
        assert!(
            response["error"].is_object() || response["result"]["isError"] == true,
            "{response}"
        );
        let current = status();
        assert_eq!(current["state"], "running");
        assert_eq!(current["launch"], original);
    }
    assert_success(&session.output(&["send", session.name, "text:after-invalid", "enter"]));
    wait("OUTPUT:2:after-invalid");

    let reused = call("restart_session", json!({"name": session.name}));
    assert_eq!(reused["command"], command);
    wait("READY");
    assert_eq!(status()["launch"], original);
    // The CLI must reuse settings from an MCP-created session too.
    assert_success(&session.output(&["restart", session.name]));
    wait("READY");
    assert_eq!(status()["launch"], original);

    let replacement = json!([
        "/bin/sh",
        "-c",
        "stty -echo; printf REPLACED; while IFS= read -r line; do [ \"$line\" = EXIT ] && exit 0; done"
    ]);
    let restarted = call(
        "restart_session",
        json!({"name": session.name, "command": replacement, "cols": 101}),
    );
    assert_eq!(restarted["command"], replacement);
    assert_eq!(restarted["cols"], 101);
    wait("REPLACED");
    let mut expected = original;
    expected["command"] = replacement;
    expected["cols"] = json!(101);
    assert_eq!(status()["launch"], expected);

    assert_success(&session.output(&["send", session.name, "text:EXIT", "enter"]));
    loop {
        if call("get_session_status", json!({"name": session.name}))["state"] == "exited" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "session did not exit after input"
        );
    }
    let running = call("list_sessions", json!({}));
    assert!(running["sessions"].as_array().unwrap().is_empty());
    let all = call("list_sessions", json!({"all": true}));
    let retained = all["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == session.name)
        .unwrap();
    assert_eq!(retained["state"], "exited");
    assert_eq!(retained["command"], expected["command"]);
    let stop = mcp_request(
        &session,
        "tools/call",
        json!({"name":"stop_session", "arguments":{"name":session.name}}),
        deadline,
    );
    assert_eq!(stop["result"]["isError"], false, "{stop}");
    assert!(!session.output(&["status", session.name]).status.success());
}

#[test]
fn cli_and_mcp_share_recording_markers() {
    use serde_json::json;

    let session = NamedSession::new("mcp-markers", "marker-test");
    let recording = session.runtime.join("demo.terma");
    let path = recording.to_str().unwrap();
    assert_success(&session.output(&["start", session.name, "--record", path, "--", "cat"]));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut client = McpClient::new(&session, deadline);
    assert_success(&session.output(&["mark", session.name, "before"]));
    let duplicate = client.tool(
        "mark_recording",
        json!({"name":session.name,"marker":"before"}),
    );
    assert_eq!(duplicate["result"]["isError"], true, "{duplicate}");
    client.call(
        "mark_recording",
        json!({"name":session.name,"marker":"after"}),
    );
    let duplicate = session.output(&["mark", session.name, "after"]);
    assert!(!duplicate.status.success());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("duplicate marker"));
    assert_success(&session.output(&["stop", session.name]));
    let cli = session.output(&["markers", path, "--json"]);
    assert_success(&cli);
    let cli: serde_json::Value = serde_json::from_slice(&cli.stdout).unwrap();
    let listed = client.call("list_markers", json!({"input":path}));
    client.close();
    let markers = listed["structuredContent"]["markers"].as_array().unwrap();
    assert_eq!(markers.len(), 2);
    assert_eq!(cli.as_array().unwrap().len(), markers.len());
    assert_eq!(markers[0]["name"], "before");
    assert_eq!(markers[1]["name"], "after");
    assert!(markers[1]["atMs"].is_u64());
    for (index, marker) in cli.as_array().unwrap().iter().enumerate() {
        assert_eq!(markers[index]["atMs"], marker["at_ms"]);
        assert_eq!(markers[index]["name"], marker["name"]);
    }
}

#[test]
fn cli_and_mcp_terminal_operations_share_state_without_partial_invalid_actions() {
    use base64::Engine;
    use serde_json::{Value, json};

    let session = NamedSession::new("ops", "terminal");
    let deadline = Instant::now() + Duration::from_secs(8);
    assert_success(&session.output(&[
        "start",
        session.name,
        "--cols",
        "80",
        "--rows",
        "12",
        "--cell-width",
        "8",
        "--cell-height",
        "16",
        "--",
        "/bin/sh",
        "-c",
        r#"stty -echo
           printf '\033[31mRETAINED\033[0m\n\033[?1049h\033[2J\033[HREADY\n'
           count=0
           while IFS= read -r line; do
               if [ "$line" = normal ]; then
                   printf '\033[?1049l'
                   for n in 1 2 3 4 5 6 7 8 9 10 11 12; do printf 'line %s\n' "$n"; done
                   printf 'BACK ON NORMAL SCREEN\n'
                   continue
               fi
               count=$((count + 1))
               printf 'OUTPUT:%s:%s\n' "$count" "$line"
           done"#,
    ]));
    assert_success(&session.output(&["wait", session.name, "READY", "--timeout", "1500"]));

    let mut client = McpClient::new(&session, deadline);
    let text = |result: &Value| result["content"][0]["text"].as_str().unwrap().to_owned();
    let initial = client.screen();
    assert_eq!(initial["name"], session.name);
    assert_eq!(initial["state"], "running");
    assert_eq!(initial["cols"], 80);
    assert_eq!(initial["rows"], 12);
    assert!(initial["text"].as_str().unwrap().contains("READY"));
    assert!(!initial["text"].as_str().unwrap().contains("RETAINED"));

    // No-wait input returns the current visible screen, not an input receipt.
    let immediate = session.output(&["interact", session.name, "text:cli", "--pace-ms", "1"]);
    assert_success(&immediate);
    assert!(String::from_utf8_lossy(&immediate.stdout).contains("READY"));
    let completed = session.output(&[
        "interact",
        session.name,
        "enter",
        "--wait-for",
        "OUTPUT:1:cli",
        "--timeout",
        "1500",
    ]);
    assert_success(&completed);
    assert_eq!(
        String::from_utf8_lossy(&completed.stdout).trim_end(),
        client.screen()["text"].as_str().unwrap().trim_end()
    );
    let wait_only = session.output(&["interact", session.name, "--wait-for", "OUTPUT:1:cli"]);
    assert_success(&wait_only);
    assert_eq!(wait_only.stdout, completed.stdout);

    let mut stdin = session
        .command()
        .args([
            "interact",
            session.name,
            "--stdin",
            "--wait-for",
            "OUTPUT:2:stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    stdin.stdin.take().unwrap().write_all(b"stdin\n").unwrap();
    let stdin = stdin.wait_with_output().unwrap();
    assert_success(&stdin);
    assert!(String::from_utf8_lossy(&stdin.stdout).contains("OUTPUT:2:stdin"));

    let interacted = client.call(
        "interact",
        json!({
            "name": session.name,
            "input": [{"type": "text", "text": "typed"}, {"type": "bytes", "bytes": [13]}],
            "paceMs": 1, "waitFor": "OUTPUT:3:typed"
        }),
    )["structuredContent"]
        .take();
    assert_eq!(interacted, client.screen());
    for arguments in [
        json!({"name": session.name, "input": []}),
        json!({"name": session.name, "input": [], "waitFor": "OUTPUT:3:typed"}),
    ] {
        assert_eq!(
            client.call("interact", arguments)["structuredContent"],
            interacted
        );
    }
    let sent = client.call(
        "send_input",
        json!({
            "name": session.name,
            "input": [{"type": "text", "text": "sent"}, {"type": "key", "key": "enter"}]
        }),
    );
    assert_eq!(text(&sent), format!("sent input to {}", session.name));
    let waited = client.call(
        "wait_for_text",
        json!({"name": session.name, "text": "OUTPUT:4:sent"}),
    );
    assert_eq!(waited["content"][0]["type"], "text");
    assert!(!text(&waited).is_empty());
    assert!(waited.get("structuredContent").is_none());
    let before = client.screen();
    let missed = client.tool(
        "wait_for_text",
        json!({
            "name": session.name, "text": "never-emitted", "timeoutMs": 0
        }),
    );
    assert_eq!(missed["result"]["isError"], true, "{missed}");
    assert_eq!(client.screen(), before);

    // Ghostty formats the active buffer. Compare both transports on the alternate
    // screen, then switch back before checking the normal screen's scrollback.
    let alternate = client.call("get_logs", json!({"name": session.name}));
    let cli_alt = session.output(&["logs", session.name]);
    assert_success(&cli_alt);
    assert_eq!(
        alternate["structuredContent"]["text"]
            .as_str()
            .unwrap()
            .trim_end(),
        String::from_utf8_lossy(&cli_alt.stdout).trim_end()
    );
    let normal = session.output(&[
        "interact",
        session.name,
        "text:normal",
        "enter",
        "--wait-for",
        "BACK ON NORMAL SCREEN",
    ]);
    assert_success(&normal);
    assert!(!String::from_utf8_lossy(&normal.stdout).contains("RETAINED"));
    let readable =
        client.call("get_logs", json!({"name": session.name}))["structuredContent"].take();
    assert_eq!(readable["name"], session.name);
    let retained = readable["text"].as_str().unwrap();
    assert!(retained.contains("RETAINED"));
    assert!(
        !retained.contains("OUTPUT:4:sent"),
        "normal scrollback must not contain alternate-screen output"
    );
    assert!(readable.get("ansiBase64").is_none());
    let cli_logs = session.output(&["logs", session.name]);
    assert_success(&cli_logs);
    let mut expected = retained.as_bytes().to_vec();
    if !expected.ends_with(b"\n") {
        expected.push(b'\n');
    }
    assert_eq!(cli_logs.stdout, expected);
    let raw =
        client.call("get_logs", json!({"name": session.name, "ansi": true}))["structuredContent"]
            .take();
    assert_eq!(raw["name"], session.name);
    assert!(raw.get("text").is_none());
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(raw["ansiBase64"].as_str().unwrap())
        .unwrap();
    let cli_raw = session.output(&["logs", session.name, "--ansi"]);
    assert_success(&cli_raw);
    assert_eq!(decoded, cli_raw.stdout);
    assert!(decoded.windows(5).any(|bytes| bytes == b"\x1b[31m"));

    for (arguments, width, height) in [
        (
            json!({"name": session.name, "cols": 74, "rows": 14, "cellWidth": 9, "cellHeight": 18}),
            9,
            18,
        ),
        (json!({"name": session.name, "cols": 72, "rows": 13}), 9, 18),
    ] {
        let cols = arguments["cols"].clone();
        let rows = arguments["rows"].clone();
        let resized = client.call("resize_session", arguments);
        assert_eq!(
            text(&resized),
            format!("resized {} to {cols}x{rows}", session.name)
        );
        let status =
            client.call("get_session_status", json!({"name": session.name}))["structuredContent"]
                .take();
        assert_eq!(status["cols"], cols);
        assert_eq!(status["rows"], rows);
        assert_eq!(status["cellWidth"], width);
        assert_eq!(status["cellHeight"], height);
        let screen = client.screen();
        assert_eq!(screen["cols"], cols);
        assert_eq!(screen["rows"], rows);
    }

    let before = client.screen();
    let raw_before = session.output(&["logs", session.name, "--ansi"]);
    assert_success(&raw_before);
    for args in [
        vec!["interact", session.name],
        vec!["interact", session.name, "text:forbidden", "--timeout", "0"],
        vec!["interact", session.name, "text:forbidden", "not-a-key"],
        vec![
            "interact",
            session.name,
            "text:forbidden",
            "--window",
            "main",
            "--pane",
            "1",
        ],
        vec!["interact", session.name, "text:forbidden", "--stdin"],
        vec!["interact", session.name, "--stdin", "--pace-ms", "1"],
    ] {
        let output = session.output(&args);
        assert!(!output.status.success(), "{args:?}");
    }
    for (name, arguments) in [
        (
            "interact",
            json!({"name": session.name, "window": "main", "pane": 1, "input": [{"type": "text", "text": "forbidden"}]}),
        ),
        (
            "interact",
            json!({"name": session.name, "input": [{"type": "text", "text": "forbidden"}, {"type": "control", "letter": "1"}]}),
        ),
        (
            "send_input",
            json!({"name": session.name, "input": [{"type": "text", "text": "forbidden"}, {"type": "control", "letter": "1"}]}),
        ),
        (
            "wait_for_text",
            json!({"name": session.name, "text": "READY", "window": "main", "pane": 1}),
        ),
        (
            "get_screen",
            json!({"name": session.name, "window": "main", "pane": 1}),
        ),
        ("get_logs", json!({"name": session.name, "ansi": "yes"})),
        (
            "resize_session",
            json!({"name": session.name, "cols": 0, "rows": 13}),
        ),
    ] {
        let response = client.tool(name, arguments);
        assert!(
            response["error"].is_object() || response["result"]["isError"] == true,
            "{response}"
        );
    }
    assert_eq!(client.screen(), before);
    let raw_after = session.output(&["logs", session.name, "--ansi"]);
    assert_success(&raw_after);
    assert_eq!(raw_after.stdout, raw_before.stdout);
    // The next line also detects input hidden by disabled terminal echo.
    let after = session.output(&[
        "interact",
        session.name,
        "text:after-invalid",
        "enter",
        "--wait-for",
        "OUTPUT:5:after-invalid",
        "--timeout",
        "1500",
    ]);
    assert_success(&after);
    assert!(String::from_utf8_lossy(&after.stdout).contains("OUTPUT:5:after-invalid"));
    let status =
        client.call("get_session_status", json!({"name": session.name}))["structuredContent"]
            .take();
    assert_eq!(status["cols"], 72);
    assert_eq!(status["rows"], 13);
    assert_eq!(status["cellWidth"], 9);
    assert_eq!(status["cellHeight"], 18);
    client.close();
}

#[test]
fn mcp_export_result_survives_reconnect_and_late_cancellation() {
    use serde_json::{Value, json};

    let session = NamedSession::new("mcp-export", "mcp-export-test");
    let deadline = Instant::now() + Duration::from_secs(5);
    // Use a fresh stdio connection for every request. A missing recording exercises
    // tool failure without depending on a system encoder or a rendering race.
    let request = |method: &str, mut params: Value| {
        params["_meta"]["io.modelcontextprotocol/clientCapabilities"] =
            json!({"extensions": {"io.modelcontextprotocol/tasks": {}}});
        mcp_request(&session, method, params, deadline)
    };

    let created = request(
        "tools/call",
        json!({
            "name":"export_video", "arguments":{
                "input":session.runtime.join("missing.terma"), "path":session.runtime.join("output.mp4")
            }
        }),
    );
    assert_eq!(created["result"]["resultType"], "task", "{created}");
    let id = json!({"taskId": created["result"]["taskId"]});
    let result = loop {
        let response = request("tasks/get", id.clone());
        assert!(response["result"].is_object(), "{response}");
        if response["result"]["status"] != "working" {
            break response["result"].clone();
        }
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(result["status"], "completed", "{result}");
    assert_eq!(result["result"]["isError"], true);
    assert_eq!(result["result"]["resultType"], "complete");
    assert_eq!(
        request("tasks/cancel", id.clone())["result"]["resultType"],
        "complete"
    );
    assert_eq!(request("tasks/get", id)["result"], result);
    assert_eq!(
        request("tasks/get", json!({"taskId":"../other"}))["error"]["code"],
        -32602
    );
}

#[test]
fn mcp_stdin_eof_releases_a_live_stream_without_waiting_for_the_response_drain() {
    use serde_json::json;

    let session = NamedSession::new("mcp-eof", "mcp-eof-test");
    let deadline = Instant::now() + Duration::from_secs(5);
    let _control = start_event_session(&session, deadline);
    let mut server = BoundedChild(
        session
            .command()
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut input = server.0.stdin.take().unwrap();
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "events/stream",
        "params": {
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {}
            },
            "name": "terma.session", "arguments": {"name": session.name}
        }
    });
    writeln!(input, "{request}").unwrap();
    let mut output = BufReader::new(server.0.stdout.take().unwrap());
    let active = next_json_line(&mut output, deadline);
    assert_eq!(active["method"], "notifications/events/active", "{active}");
    drop(input);
    assert!(
        server
            .wait_until(Instant::now() + Duration::from_secs(2))
            .unwrap()
            .expect("idle stream kept the disconnected MCP server alive")
            .success()
    );
}

#[test]
fn mcp_push_delivers_private_pty_activity_while_tools_run_and_closes_cleanly() {
    use serde_json::json;

    let session = NamedSession::new("mcp-push", "mcp-push-test");
    let deadline = Instant::now() + Duration::from_secs(5);
    let _control = start_event_session(&session, deadline);

    let mut server = BoundedChild(
        session
            .command()
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut input = server.0.stdin.take().unwrap();
    let mut output = BufReader::new(server.0.stdout.take().unwrap());
    let mut request = |id: &str, method: &str, mut params: serde_json::Value| {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {
                "extensions": {"io.modelcontextprotocol/events": {}}
            }
        });
        writeln!(
            input,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .unwrap();
        input.flush().unwrap();
    };
    let check_result = |message: &serde_json::Value| {
        assert!(message["result"].is_object(), "{message}");
        assert_ne!(message["result"]["isError"], true, "{message}");
    };

    request("discover", "server/discover", json!({}));
    let discovered = next_json_line(&mut output, deadline);
    assert_eq!(discovered["id"], "discover");
    check_result(&discovered);
    assert!(
        discovered["result"]["capabilities"]["extensions"]["io.modelcontextprotocol/events"]
            .is_object()
    );
    request(
        "push",
        "events/stream",
        json!({"name": "terma.session", "arguments": {"name": session.name}, "cursor": null}),
    );
    let active = next_json_line(&mut output, deadline);
    assert_eq!(active["method"], "notifications/events/active");
    assert_eq!(
        active["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
        "push"
    );

    let mut sequence = 1;
    let mut check_event = |message: &serde_json::Value| {
        assert_eq!(message["method"], "notifications/events/event", "{message}");
        assert!(!message.to_string().contains("secret-output"));
        let params = &message["params"];
        assert_eq!(
            params["_meta"]["io.modelcontextprotocol/subscriptionId"],
            "push"
        );
        assert_eq!(params["name"], "terma.session");
        assert_session_event(&params["data"], &mut sequence);
    };
    request(
        "input",
        "tools/call",
        json!({
            "name": "send_input",
            "arguments": {"name": session.name, "input": [
                {"type": "text", "text": "secret-output"},
                {"type": "key", "key": "enter"}
            ]}
        }),
    );
    let (mut sent, mut saw_output, mut saw_bell) = (false, false, false);
    while !(sent && saw_output && saw_bell) {
        let message = next_json_line(&mut output, deadline);
        if message["id"] == "input" {
            check_result(&message);
            sent = true;
        } else {
            check_event(&message);
            let event = &message["params"]["data"];
            assert_eq!(event["pane"], 0);
            match event["kind"].as_str().unwrap() {
                "output" => saw_output = true,
                "bell" => saw_bell = true,
                kind => panic!("unexpected PTY event: {kind}"),
            }
        }
    }

    request(
        "stop",
        "tools/call",
        json!({"name": "stop_session", "arguments": {"name": session.name}}),
    );
    let (mut stopped, mut closed, mut complete) = (false, false, false);
    let mut terminated = false;
    while !(stopped && complete) {
        let message = next_json_line(&mut output, deadline);
        match message["id"].as_str() {
            Some("stop") => {
                check_result(&message);
                stopped = true;
            }
            Some("push") => {
                assert!(
                    terminated,
                    "stream completed without a termination notification"
                );
                assert_eq!(message["result"]["resultType"], "complete");
                assert_eq!(
                    message["result"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
                    "push"
                );
                complete = true;
            }
            None if message["method"] == "notifications/events/terminated" => {
                assert!(
                    closed && !terminated,
                    "expected one termination after closed"
                );
                let params = &message["params"];
                assert_eq!(
                    params["_meta"]["io.modelcontextprotocol/subscriptionId"],
                    "push"
                );
                assert_eq!(params["error"]["code"], -32023);
                assert_eq!(params["error"]["data"]["reason"], "target_closed");
                terminated = true;
            }
            _ => {
                check_event(&message);
                match message["params"]["data"]["kind"].as_str().unwrap() {
                    "closed" => closed = true,
                    "output" | "bell" | "exit" => {}
                    kind => panic!("unexpected closing event: {kind}"),
                }
            }
        }
    }
    drop(input);
    assert!(
        server
            .wait_until(deadline)
            .unwrap()
            .expect("MCP server did not exit after stdin closed")
            .success()
    );
}

fn parsed_hex(output: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(output)
        .split_ascii_whitespace()
        .filter(|token| token.len() == 2 && token.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(|token| u8::from_str_radix(token, 16).unwrap())
        .collect()
}

fn observed_bytes(session: &NamedSession) -> Vec<u8> {
    assert_success(&session.output(&["wait", session.name, "DONE", "--timeout", "2000"]));
    let output = session.output(&["logs", session.name, "--ansi"]);
    assert_success(&output);
    parsed_hex(&output.stdout)
}

#[test]
fn named_session_survives_launcher_process_group_hangup() {
    let session = NamedSession::new("daemon-detach", "detach-test");
    let mut launcher = Command::new("/bin/sh");
    launcher
        .arg("-c")
        .arg(r#""$1" start "$2" -- /bin/sh -c 'printf READY; sleep 30' >/dev/null && echo true && exec sleep 30"#)
        .arg("terma-launcher")
        .arg(session.binary)
        .arg(session.name)
        .env("TERMA_RUNTIME_DIR", &session.runtime)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    unsafe {
        launcher.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut launcher = BoundedChild(launcher.spawn().unwrap());
    let process_group = launcher.0.id() as libc::pid_t;
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut output = BufReader::new(launcher.0.stdout.take().unwrap());
    assert_eq!(next_json_line(&mut output, deadline), true);
    assert_eq!(unsafe { libc::killpg(process_group, libc::SIGHUP) }, 0);

    let status = launcher
        .wait_until(deadline)
        .unwrap()
        .expect("launcher did not exit on hangup");
    assert_eq!(status.signal(), Some(libc::SIGHUP));

    let output = session.output(&["status", session.name, "--json"]);
    assert_success(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("\"state\": \"running\""));
}

#[test]
fn click_and_drag_send_exact_sgr_mouse_events() {
    let session = NamedSession::new("mouse-input", "mouse-test");
    let output = session.output(&[
        "start",
        session.name,
        "--",
        "/bin/sh",
        "-c",
        "stty raw -echo; printf '\\033[?1002h\\033[?1006hREADY\\r\\n'; od -An -tx1 -v -N 58 && printf DONE; exec cat >/dev/null",
    ]);
    assert_success(&output);
    assert_success(&session.output(&["wait", session.name, "READY"]));
    assert_success(&session.output(&["click", session.name, "12", "4"]));
    assert_success(&session.output(&[
        "drag",
        session.name,
        "0",
        "0",
        "2",
        "0",
        "--steps",
        "2",
        "--pace-ms",
        "0",
    ]));

    assert_eq!(
        observed_bytes(&session),
        [
            b"\x1b[<0;13;5M".as_slice(),
            b"\x1b[<0;13;5m".as_slice(),
            b"\x1b[<0;1;1M".as_slice(),
            b"\x1b[<32;2;1M".as_slice(),
            b"\x1b[<32;3;1M".as_slice(),
            b"\x1b[<0;3;1m".as_slice(),
        ]
        .concat()
    );
}

#[test]
fn unsupported_drag_does_not_send_a_partial_press_and_legacy_click_uses_x10_bytes() {
    let session = NamedSession::new("legacy-mouse", "legacy-mouse-test");
    assert_success(&session.output(&[
        "start",
        session.name,
        "--",
        "/bin/sh",
        "-c",
        "stty raw -echo; printf '\\033[?1000hREADY\\r\\n'; od -An -tx1 -v -N 12 && printf DONE; exec cat >/dev/null",
    ]));
    assert_success(&session.output(&["wait", session.name, "READY"]));
    let result = session.output(&["drag", session.name, "0", "0", "2", "0"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("mouse reporting"));
    assert_success(&session.output(&["click", session.name, "2", "3"]));
    assert_eq!(observed_bytes(&session), b"\x1b[M #$\x1b[M##$");
}

#[test]
fn live_mouse_rejects_coordinates_outside_the_actual_viewport_before_recording() {
    let session = NamedSession::new("mouse-bounds", "mouse-bounds-test");
    let recording = session.runtime.join("mouse-bounds.terma");
    let output = session.output(&[
        "start",
        session.name,
        "--cols",
        "2",
        "--rows",
        "1",
        "--record",
        recording.to_str().unwrap(),
        "--record-pointer",
        "--",
        "/bin/sh",
        "-c",
        "stty raw -echo; printf OK; exec cat >/dev/null",
    ]);
    assert_success(&output);
    assert_success(&session.output(&["wait", session.name, "OK", "--timeout", "2000"]));

    for args in [
        vec!["click", session.name, "2", "0"],
        vec!["drag", session.name, "0", "0", "2", "0", "--pace-ms", "0"],
    ] {
        let output = session.output(&args);
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("outside target viewport 2x1"),
            "{args:?}: {stderr}"
        );
    }

    assert_success(&session.output(&["stop", session.name]));
    let entries = fs::read_to_string(recording).unwrap();
    assert!(!entries.contains("\"type\":\"pointer\""), "{entries}");
    assert!(!entries.contains("\"origin\":\"client\""), "{entries}");
}

#[test]
fn live_send_accepts_shift_enter_modifier_chord() {
    let session = NamedSession::new("modifier-input", "modifier-input-test");
    assert_success(&session.output(&[
        "start",
        session.name,
        "--",
        "/bin/sh",
        "-c",
        "stty raw -echo; printf 'READY\\r\\n'; od -An -tx1 -v -N 7 && printf DONE; exec cat >/dev/null",
    ]));
    assert_success(&session.output(&["wait", session.name, "READY"]));
    assert_success(&session.output(&["send", session.name, "shift+enter"]));

    assert_eq!(observed_bytes(&session), b"\x1b[13;2u");
}

#[test]
fn pointer_enabled_session_records_structured_events_and_renders_live_and_replay() {
    let session = NamedSession::new("pointer-recording", "pointer-recording-test");
    let recording = session.runtime.join("pointer.terma");
    let before = session.runtime.join("before.svg");
    let live = session.runtime.join("live.svg");
    let replay = session.runtime.join("replay.svg");
    let replay_faded = session.runtime.join("replay-faded.svg");
    let replay_persistent = session.runtime.join("replay-persistent.svg");
    let output = session.output(&[
        "start",
        session.name,
        "--record",
        recording.to_str().unwrap(),
        "--record-pointer",
        "--",
        "/bin/sh",
        "-c",
        "stty raw -echo; printf '\\033[?1002h\\033[?1006hREADY'; cat >/dev/null",
    ]);
    assert_success(&output);
    assert_success(&session.output(&["wait", session.name, "READY"]));
    assert_success(&session.output(&[
        "save",
        session.name,
        "--format",
        "svg",
        "--pointer=persistent",
        "--out",
        before.to_str().unwrap(),
    ]));
    assert!(
        !fs::read_to_string(before)
            .unwrap()
            .contains("data-terma-pointer=\"true\"")
    );
    assert_success(&session.output(&["click", session.name, "12", "4"]));
    assert_success(&session.output(&[
        "drag",
        session.name,
        "0",
        "0",
        "2",
        "0",
        "--steps",
        "2",
        "--pace-ms",
        "0",
    ]));
    assert_success(&session.output(&[
        "save",
        session.name,
        "--format",
        "svg",
        "--pointer=persistent",
        "--out",
        live.to_str().unwrap(),
    ]));
    assert_success(&session.output(&["stop", session.name]));
    assert_success(&session.output(&[
        "save",
        "--recording",
        recording.to_str().unwrap(),
        "--format",
        "svg",
        "--pointer",
        "--out",
        replay.to_str().unwrap(),
    ]));
    let entries: Vec<serde_json::Value> = fs::read_to_string(&recording)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let idle = (entries.last().unwrap()["at_ms"].as_u64().unwrap() + 60_000).to_string();
    assert_success(&session.output(&[
        "save",
        "--recording",
        recording.to_str().unwrap(),
        "--at-ms",
        &idle,
        "--format",
        "svg",
        "--pointer",
        "--out",
        replay_faded.to_str().unwrap(),
    ]));
    assert_success(&session.output(&[
        "save",
        "--recording",
        recording.to_str().unwrap(),
        "--at-ms",
        &idle,
        "--format",
        "svg",
        "--pointer=persistent",
        "--out",
        replay_persistent.to_str().unwrap(),
    ]));

    assert_eq!(entries[0]["version"], 2);
    let phases = entries
        .iter()
        .filter(|entry| entry["type"] == "pointer")
        .map(|entry| entry["phase"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        phases,
        ["press", "release", "press", "move", "move", "release"]
    );
    for path in [live, replay] {
        let svg = fs::read_to_string(path).unwrap();
        assert!(svg.contains("data-terma-pointer=\"true\""), "{svg}");
    }
    let faded = fs::read_to_string(replay_faded).unwrap();
    assert!(!faded.contains("data-terma-pointer=\"true\""), "{faded}");
    let persistent = fs::read_to_string(replay_persistent).unwrap();
    assert!(
        persistent.contains("data-terma-pointer=\"true\""),
        "{persistent}"
    );
    assert!(
        !persistent.contains("data-terma-pointer-click=\"true\""),
        "{persistent}"
    );
}

#[test]
fn tape_play_runs_state_aware_demo_and_records_exact_input() {
    let session = NamedSession::new("tape-play", "tape-play-test");
    let tape = session.runtime.join("demo.tape");
    let recording = session.runtime.join("demo.terma");
    // The action unblocks the fixture only after the tape sends all input.
    fs::write(
        &tape,
        r#"# comments and quoted # text are both supported
Session tape-play-test
Viewport 72 12
Cell 8 16
MaxBytes 1048576
Cwd "."
Env DEMO_ENV "quoted # value"
Record "demo.terma"
Pointer on
Color never
Setup "mkfifo" "action-ready"
Launch "/bin/sh" "-c" "stty raw -echo; printf '\\033[?1003h\\033[?1006hREADY:%s\\r\\n' \"$DEMO_ENV\"; read -r signal < action-ready && printf '\\r\\n%s\\r\\n' \"$signal\"; exec cat >/dev/null"
Wait "READY:quoted # value" Timeout 2s
Type "hello" Pace 1ms
Key enter shift+enter
Move 5 2 Steps 4 Pace 0ms
Move 9 2 Steps 2 Pace 0ms
Click 12 4
RightClick 10 4
Move 14 4 Steps 2 Pace 0ms
Drag 0 0 2 0 Steps 2 Pace 0ms
Move 4 0 Steps 2 Pace 0ms
Action "/bin/sh" "-c" "echo FIXTURE > action-ready" Timeout 2s
Wait FIXTURE Timeout 2s
Mark complete
Sleep 10ms
Stop
"#,
    )
    .unwrap();

    let output = session.output(&["play", tape.to_str().unwrap()]);
    assert_success(&output);
    let receipt = String::from_utf8_lossy(&output.stdout);
    assert!(
        receipt.contains(&format!("played {}", tape.display())),
        "{receipt}"
    );
    assert!(
        receipt.contains(&format!("recording {}", recording.display())),
        "{receipt}"
    );
    assert!(recording.exists());
    assert!(!session.output(&["status", session.name]).status.success());

    let entries: Vec<serde_json::Value> = fs::read_to_string(&recording)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(entries[0]["type"], "header");
    assert_eq!(entries[0]["version"], 2);
    assert_eq!(entries[0]["cols"], 72);
    assert_eq!(entries[0]["rows"], 12);
    assert!(
        entries
            .iter()
            .any(|entry| { entry["type"] == "marker" && entry["name"] == "complete" })
    );
    let pointer_events = entries
        .iter()
        .filter(|entry| entry["type"] == "pointer")
        .map(|entry| {
            (
                entry["x"].as_u64().unwrap(),
                entry["y"].as_u64().unwrap(),
                entry["phase"].as_str().unwrap(),
                entry["button"].as_str(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        pointer_events,
        [
            (5, 2, "move", None),
            (7, 2, "move", None),
            (9, 2, "move", None),
            (12, 4, "press", None),
            (12, 4, "release", None),
            (10, 4, "press", Some("secondary")),
            (10, 4, "release", Some("secondary")),
            (12, 4, "move", None),
            (14, 4, "move", None),
            (0, 0, "press", None),
            (1, 0, "move", None),
            (2, 0, "move", None),
            (2, 0, "release", None),
            (3, 0, "move", None),
            (4, 0, "move", None),
        ]
    );
    let client_input: Vec<u8> = entries
        .iter()
        .filter(|entry| entry["type"] == "input" && entry["origin"] == "client")
        .flat_map(|entry| {
            entry["bytes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|byte| byte.as_u64().unwrap() as u8)
        })
        .collect();
    assert_eq!(
        client_input,
        [
            b"hello\r\x1b[13;2u".as_slice(),
            b"\x1b[<35;6;3M".as_slice(),
            b"\x1b[<35;8;3M".as_slice(),
            b"\x1b[<35;10;3M".as_slice(),
            b"\x1b[<0;13;5M".as_slice(),
            b"\x1b[<0;13;5m".as_slice(),
            b"\x1b[<2;11;5M".as_slice(),
            b"\x1b[<2;11;5m".as_slice(),
            b"\x1b[<35;13;5M".as_slice(),
            b"\x1b[<35;15;5M".as_slice(),
            b"\x1b[<0;1;1M".as_slice(),
            b"\x1b[<32;2;1M".as_slice(),
            b"\x1b[<32;3;1M".as_slice(),
            b"\x1b[<0;3;1m".as_slice(),
            b"\x1b[<35;4;1M".as_slice(),
            b"\x1b[<35;5;1M".as_slice(),
        ]
        .concat()
    );
}

#[test]
fn tape_move_sends_exact_unpressed_motion_without_pointer_recording() {
    let session = NamedSession::new("tape-move", "tape-move-test");
    let tape = session.runtime.join("move.tape");
    let observed = session.runtime.join("observed.hex");
    let recording = session.runtime.join("move.terma");
    let expected = [
        b"\x1b[<35;2;2M".as_slice(),
        b"\x1b[<35;4;2M".as_slice(),
        b"\x1b[<35;6;2M".as_slice(),
        b"\x1b[<2;7;2M".as_slice(),
        b"\x1b[<2;7;2m".as_slice(),
        b"\x1b[<0;3;4M".as_slice(),
        b"\x1b[<0;3;4m".as_slice(),
        b"\x1b[<35;4;4M".as_slice(),
        b"\x1b[<35;5;4M".as_slice(),
        b"\x1b[<0;1;1M".as_slice(),
        b"\x1b[<32;2;1M".as_slice(),
        b"\x1b[<32;3;1M".as_slice(),
        b"\x1b[<0;3;1m".as_slice(),
        b"\x1b[<35;4;1M".as_slice(),
        b"\x1b[<35;5;1M".as_slice(),
    ]
    .concat();
    let source = format!(
        r#"Session tape-move-test
Viewport 80 24
Cwd "."
Record "move.terma"
Launch "/bin/sh" "-c" "stty raw -echo; printf '\\033[?1003h\\033[?1006hREADY'; od -An -tx1 -v -N {} > observed.hex; printf DONE; sleep 30"
Wait READY Timeout 2s
Move 1 1 Steps 9 Pace 0ms
Move 5 1 Steps 2 Pace 0ms
RightClick 6 1
Click 2 3
Move 4 3 Steps 2 Pace 0ms
Drag 0 0 2 0 Steps 2 Pace 0ms
Move 4 0 Steps 2 Pace 0ms
Wait DONE Timeout 2s
Stop
"#,
        expected.len()
    );
    fs::write(&tape, source).unwrap();

    assert_success(&session.output(&["play", tape.to_str().unwrap()]));
    assert_eq!(parsed_hex(&fs::read(observed).unwrap()), expected);
    let entries = fs::read_to_string(recording).unwrap();
    assert!(entries.lines().next().unwrap().contains("\"version\":1"));
    assert!(!entries.contains("\"type\":\"pointer\""));
}

#[test]
fn tape_wait_line_match_disambiguates_substrings_and_json_receipt_is_stable() {
    let line = NamedSession::new("tape-wait-line", "tape-wait-line-test");
    let line_tape = line.runtime.join("line.tape");
    fs::write(
        &line_tape,
        r#"Session tape-wait-line-test
Viewport 80 8
Launch "/bin/sh" "-c" "printf 'history entry 10\r\n'; sleep 30"
Wait "history entry 1" Timeout 2s
Wait "history entry 1" Match line Timeout 30ms
Stop
"#,
    )
    .unwrap();
    let output = line.output(&["play", line_tape.to_str().unwrap()]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("timed out waiting for a visible line exactly matching"),
        "{stderr}"
    );

    let exact = NamedSession::new("tape-wait-exact", "tape-wait-exact-test");
    let exact_tape = exact.runtime.join("exact.tape");
    fs::write(
        &exact_tape,
        r#"Session tape-wait-exact-test
Viewport 80 8
Launch "/bin/sh" "-c" "printf 'history entry 10\r\nhistory entry 1\r\n'; sleep 30"
Wait "history entry 1" Match line Timeout 2s
Stop
"#,
    )
    .unwrap();
    let output = exact.output(&["play", exact_tape.to_str().unwrap(), "--json"]);
    assert_success(&output);
    let receipt: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(receipt["status"], "ok");
    assert_eq!(receipt["session"], "tape-wait-exact-test");
    assert_eq!(receipt["tape"], exact_tape.to_str().unwrap());
    assert!(receipt["recording"].is_null());
}

#[test]
fn tape_json_rejects_non_utf8_receipt_paths_before_lifecycle_side_effects() {
    let session = NamedSession::new("tape-json-path", "tape-json-path-test");
    let directory = session
        .runtime
        .join(OsString::from_vec(b"non-utf8-\xff".to_vec()));
    fs::create_dir(&directory).unwrap();
    let tape = directory.join("demo.tape");
    let setup_marker = directory.join("setup-ran");
    fs::write(
        &tape,
        r#"Session tape-json-path-test
Viewport 80 24
Cwd "."
Setup "/usr/bin/touch" "setup-ran"
Launch "/bin/sh" "-c" "printf READY; sleep 30"
Stop
"#,
    )
    .unwrap();

    let output = session
        .command()
        .arg("play")
        .arg(&tape)
        .arg("--json")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_ne!(output.status.code(), Some(101), "process panicked");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("play --json requires a UTF-8 tape path before lifecycle side effects"),
        "{stderr}"
    );
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert!(!setup_marker.exists());
    assert!(!session.output(&["status", session.name]).status.success());
}

#[test]
fn tape_play_validates_before_launch_or_action_side_effects() {
    let session = NamedSession::new("tape-validate", "tape-validate-test");
    let tape = session.runtime.join("invalid.tape");
    fs::write(
        &tape,
        r#"Session tape-validate-test
Viewport 2 1
Cwd "."
Setup "/usr/bin/touch" "setup-ran"
Cleanup "/usr/bin/touch" "cleanup-ran"
Launch "/usr/bin/touch" "launched"
Action "/usr/bin/touch" "acted"
Click 65534 0
Stop
"#,
    )
    .unwrap();

    let output = session.output(&["play", tape.to_str().unwrap()]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("invalid.tape:8: Click coordinate (65534, 0) is outside Viewport 2x1")
    );
    assert!(!session.runtime.join("setup-ran").exists());
    assert!(!session.runtime.join("cleanup-ran").exists());
    assert!(!session.runtime.join("launched").exists());
    assert!(!session.runtime.join("acted").exists());
}

#[test]
fn tape_setup_and_cleanup_make_repeat_runs_begin_clean() {
    let session = NamedSession::new("tape-repeat", "tape-repeat-test");
    let tape = session.runtime.join("repeat.tape");
    let fixture = session.runtime.join("repeat.fixture");
    fs::write(
        &tape,
        r#"Session tape-repeat-test
Viewport 80 24
Cwd "."
Setup "test" "!" "-e" "repeat.fixture"
Setup "touch" "repeat.fixture"
Cleanup "rm" "-f" "repeat.fixture"
Launch "/bin/sh" "-c" "test -e repeat.fixture && printf READY; sleep 30"
Wait READY Timeout 2s
Stop
"#,
    )
    .unwrap();

    for _ in 0..2 {
        let output = session.output(&["play", tape.to_str().unwrap(), "--quiet"]);
        assert_success(&output);
        assert!(output.stdout.is_empty());
        assert!(!fixture.exists(), "cleanup must restore the fixture");
    }
}

#[test]
fn tape_failure_stops_session_then_cleans_up_without_masking_primary_error() {
    let session = NamedSession::new("tape-cleanup", "tape-cleanup-test");
    let tape = session.runtime.join("cleanup.tape");
    let fixture = session.runtime.join("failure.fixture");
    fs::write(
        &tape,
        r#"Session tape-cleanup-test
Viewport 80 24
Cwd "."
Setup "touch" "failure.fixture"
Cleanup "/bin/sh" "-c" "alive=0; kill -0 \"$(cat app.pid)\" 2>/dev/null && alive=1; rm -f failure.fixture app.pid; if [ \"$alive\" -eq 1 ]; then echo session-alive >&2; exit 8; fi; echo cleanup-deliberate >&2; exit 7"
Launch "/bin/sh" "-c" "echo $$ > app.pid; printf ACTUAL; sleep 30"
Wait ACTUAL Timeout 2s
Wait MISSING Timeout 20ms
Stop
"#,
    )
    .unwrap();

    let output = session.output(&["play", tape.to_str().unwrap()]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let (primary, additional) = stderr
        .split_once("additional lifecycle failures")
        .unwrap_or_else(|| panic!("missing cleanup failure: {stderr}"));
    assert!(primary.contains("cleanup.tape:8: Wait failed"), "{stderr}");
    assert!(primary.contains("last visible screen"), "{stderr}");
    assert!(primary.contains("ACTUAL"), "{stderr}");
    assert!(
        additional.contains("cleanup.tape:5: Cleanup failed"),
        "{stderr}"
    );
    assert!(stderr.contains("cleanup-deliberate"), "{stderr}");
    assert!(!stderr.contains("stderr:\nsession-alive"), "{stderr}");
    assert!(!fixture.exists(), "cleanup must restore the fixture");
    assert!(!session.output(&["status", session.name]).status.success());
}

#[test]
fn tape_action_timeout_kills_process_group_and_bounds_noisy_diagnostics() {
    let session = NamedSession::new("tape-action-timeout", "tape-action-timeout-test");
    let tape = session.runtime.join("action-timeout.tape");
    fs::write(
        &tape,
        r#"Session tape-action-timeout-test
Viewport 80 24
Cwd "."
Launch "/bin/sh" "-c" "printf READY; sleep 30"
Wait READY Timeout 2s
Action "/bin/sh" "-c" "sleep 30 & printf 'child=%s\\n' \"$!\" >&2; exec yes noisy" Timeout 250ms
Stop
"#,
    )
    .unwrap();

    let output = session.output(&["play", tape.to_str().unwrap()]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Action failed"), "{stderr}");
    assert!(stderr.contains("timed out after 250ms"), "{stderr}");
    assert!(stderr.contains("<truncated>"), "{stderr}");
    assert!(
        stderr.len() < 10_000,
        "diagnostic was not bounded: {}",
        stderr.len()
    );
    // The sleeping descendant inherits both pipes. A zombie releases them
    // immediately, even when the system's init process has not reaped it yet.
    assert!(
        stderr.lines().any(|line| line
            .trim()
            .strip_prefix("child=")
            .is_some_and(|pid| pid.parse::<u32>().is_ok())),
        "{stderr}"
    );
    assert!(!stderr.contains("remained open after"), "{stderr}");
    assert!(!session.output(&["status", session.name]).status.success());
}

#[test]
fn tape_action_bounds_drain_when_escaped_descendant_retains_output_pipes() {
    let session = NamedSession::new("tape-action-drain", "tape-action-drain-test");
    // Popen waits for exec in the new session. The child holds both output
    // pipes until dropping the listener closes its stdin, even on test failure.
    let _hold = UnixListener::bind(session.runtime.join("hold.sock")).unwrap();
    let cleanup_marker = session.runtime.join("cleanup-ran");
    fs::write(
        session.runtime.join("escape-action.py"),
        r#"import socket, subprocess
with socket.socket(socket.AF_UNIX) as hold:
    hold.connect("hold.sock")
    subprocess.Popen(["cat"], stdin=hold, start_new_session=True)
"#,
    )
    .unwrap();
    let tape = session.runtime.join("action-drain.tape");
    fs::write(
        &tape,
        r#"Session tape-action-drain-test
Viewport 80 24
Cwd "."
Cleanup "touch" "cleanup-ran"
Launch "/bin/sh" "-c" "printf READY; sleep 30"
Wait READY Timeout 2s
Action "python3" "-I" "-S" "escape-action.py" Timeout 2s
Stop
"#,
    )
    .unwrap();

    let mut playback = BoundedChild(
        session
            .command()
            .arg("play")
            .arg(&tape)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let status = playback
        .wait_until(Instant::now() + Duration::from_secs(3))
        .unwrap()
        .expect("playback did not bound Action output drain within 3 seconds");
    let mut stderr = String::new();
    playback
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert!(!status.success(), "{stderr}");
    assert!(stderr.contains("Action failed"), "{stderr}");
    assert!(
        stderr.contains("left output pipes open after 250ms"),
        "{stderr}"
    );
    assert!(
        stderr.contains("detached descendants may still be running"),
        "{stderr}"
    );
    assert!(cleanup_marker.exists(), "cleanup did not proceed");
    assert!(!session.output(&["status", session.name]).status.success());
}
