//! The conformance suite for shard SDKs: a scripted bus that starts the shard
//! under test once per case and checks what it does on the wire.
//!
//! ```sh
//! cargo run --example conformance -- <program> [args...]
//! ```
//!
//! The program must behave as `conformance/README.md` describes. The suite
//! follows `docs/protocol.md` and runs on Linux, macOS and Windows.

use std::process::{ExitCode, ExitStatus, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use brok_sdk::codec::MAX_FRAME_BYTES;
use brok_sdk::env;
use brok_sdk::event::Event;
use brok_sdk::frame::ClientFrame;
use brok_sdk::transport::{BoxedStream, Endpoint, Listener};
use brok_sdk::{PROTOCOL_VERSION, Topic};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};
use uuid::Uuid;

/// Starting a runtime such as the JVM on a busy CI machine takes a while.
const START: Duration = Duration::from_secs(60);
const ANSWER: Duration = Duration::from_secs(20);
/// What `brok run` gives a shard to exit before killing it.
const EXIT: Duration = Duration::from_secs(3);

type Check<T = ()> = Result<T, String>;

fn ensure(condition: bool, message: impl FnOnce() -> String) -> Check {
    if condition { Ok(()) } else { Err(message()) }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// The shard under test and the bus side of its connection.
struct Session {
    /// `None` once the case closed the connection.
    stream: Option<BoxedStream>,
    child: Child,
    output: [JoinHandle<Vec<u8>>; 2],
    token: String,
    workspace: tempfile::TempDir,
}

fn collect(mut from: impl AsyncRead + Send + Unpin + 'static) -> JoinHandle<Vec<u8>> {
    tokio::spawn(async move {
        let mut all = Vec::new();
        let _ = from.read_to_end(&mut all).await;
        all
    })
}

impl Session {
    /// Starts the program as `brok run` would and accepts its connection.
    async fn start(program: &[String]) -> Check<Self> {
        let workspace = tempfile::tempdir().map_err(text)?;
        let endpoint = if cfg!(windows) {
            Endpoint::new(format!(r"\\.\pipe\brok-conformance-{}", Uuid::new_v4().simple()))
        } else {
            Endpoint::new(workspace.path().join("bus.sock").to_string_lossy())
        };
        let mut listener = Listener::bind(&endpoint).map_err(text)?;
        let token = Uuid::new_v4().simple().to_string();
        let mut child = Command::new(&program[0])
            .args(&program[1..])
            .env(env::ENDPOINT, endpoint.as_str())
            .env(env::TOKEN, &token)
            .env(env::SHARD_NAME, "conformance")
            .env(env::WORKSPACE, workspace.path())
            .env(env::FS_READ, ".")
            .env(env::FS_WRITE, "")
            .env(env::NETWORK, "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("cannot start `{}`: {e}", program[0]))?;
        let output = [
            collect(child.stdout.take().expect("stdout is piped")),
            collect(child.stderr.take().expect("stderr is piped")),
        ];
        let stream = tokio::select! {
            accepted = timeout(START, listener.accept()) => {
                accepted.map_err(|_| "the shard did not connect".to_owned())?.map_err(text)?
            }
            status = child.wait() => {
                let mut said = String::new();
                for stream in output {
                    said.push_str(&String::from_utf8_lossy(&stream.await.unwrap_or_default()));
                }
                return Err(format!("the shard exited before connecting ({status:?}): {said}"));
            }
        };
        Ok(Self { stream: Some(stream), child, output, token, workspace })
    }

    fn stream(&mut self) -> &mut BoxedStream {
        self.stream.as_mut().expect("the connection is open")
    }

    /// The next frame of the shard, decoded as the bus decodes it.
    async fn receive(&mut self) -> Check<ClientFrame> {
        let stream = self.stream();
        let body = timeout(ANSWER, async {
            let length = stream.read_u32().await? as usize;
            if length > MAX_FRAME_BYTES {
                return Err(std::io::Error::other(format!("a frame of {length} bytes")));
            }
            let mut body = vec![0; length];
            stream.read_exact(&mut body).await?;
            Ok(body)
        })
        .await
        .map_err(|_| "no frame from the shard in time".to_owned())?
        .map_err(|e| format!("reading from the shard: {e}"))?;
        serde_json::from_slice(&body).map_err(|e| format!("invalid frame ({e}): {}", String::from_utf8_lossy(&body)))
    }

    /// The next frame, which must publish an event.
    async fn published(&mut self) -> Check<Event> {
        match self.receive().await? {
            ClientFrame::Publish { event } => Ok(event),
            other => Err(format!("expected a publish, got {other:?}")),
        }
    }

    /// The reply to `request` on `topic`.
    async fn reply(&mut self, request: Uuid, topic: &str) -> Check<Event> {
        let event = self.published().await?;
        check_reply(&event, request, topic)?;
        Ok(event)
    }

    async fn write(&mut self, bytes: &[u8]) -> Check {
        let stream = self.stream();
        timeout(ANSWER, async {
            stream.write_all(bytes).await?;
            stream.flush().await
        })
        .await
        .map_err(|_| "the shard stopped reading".to_owned())?
        .map_err(|e| format!("writing to the shard: {e}"))
    }

    async fn send(&mut self, frame: Value) -> Check {
        self.write(&encode(&frame)).await
    }

    /// A `welcome` frame, with `extra` fields added.
    fn welcome(&self, extra: Value) -> Value {
        let mut welcome = json!({
            "type": "welcome",
            "protocol": PROTOCOL_VERSION,
            "session_id": Uuid::new_v4(),
            "identity": "conformance",
            "context": {
                "workspace_root": self.workspace.path(),
                "settings": { "greeting": "olá" },
                "llm": null,
            },
        });
        if let Value::Object(extra) = extra {
            welcome.as_object_mut().expect("an object").extend(extra);
        }
        welcome
    }

    /// Checks the hello.
    async fn hello(&mut self) -> Check {
        let ClientFrame::Hello(hello) = self.receive().await? else {
            return Err("the first frame must be a hello".to_owned());
        };
        ensure(hello.protocol == PROTOCOL_VERSION, || format!("protocol {} in the hello", hello.protocol))?;
        ensure(hello.token == self.token, || "the hello must carry BROK_TOKEN".to_owned())?;
        ensure(hello.name == "conformance", || "the hello must be named BROK_SHARD_NAME".to_owned())?;
        ensure(!hello.version.is_empty(), || "the hello has an empty version".to_owned())
    }

    /// The whole handshake, up to the subscription.
    async fn join(&mut self, extra: Value) -> Check {
        self.hello().await?;
        self.welcome_and_subscription(extra).await
    }

    async fn welcome_and_subscription(&mut self, extra: Value) -> Check {
        let welcome = self.welcome(extra);
        self.send(welcome).await?;
        match self.receive().await? {
            ClientFrame::Subscribe { patterns } if patterns.iter().any(|p| p.as_str() == "conformance:*") => Ok(()),
            other => Err(format!("expected a subscription to `conformance:*`, got {other:?}")),
        }
    }

    /// Sends an echo request and checks the answer.
    async fn echo(&mut self, payload: Value) -> Check<Event> {
        let request = event("conformance:echo", payload.clone());
        self.send(deliver(&request)).await?;
        let reply = self.reply(request.id, "conformance:echo.result").await?;
        ensure(reply.payload == payload, || "the echoed payload differs from the one sent".to_owned())?;
        Ok(reply)
    }

    /// Waits for the process to end.
    async fn exited(&mut self, within: Duration) -> Check<ExitStatus> {
        timeout(within, self.child.wait())
            .await
            .map_err(|_| format!("the shard was still running after {within:?}"))?
            .map_err(text)
    }

    /// Stops the shard and returns what it printed.
    async fn finish(mut self) -> (String, String) {
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
        let mut said = String::new();
        for stream in self.output {
            // A grandchild may keep the pipe open: do not wait for it.
            if let Ok(Ok(bytes)) = timeout(EXIT, stream).await {
                said.push_str(&String::from_utf8_lossy(&bytes));
            }
        }
        (said, self.token)
    }
}

fn encode(frame: &Value) -> Vec<u8> {
    let body = frame.to_string().into_bytes();
    let length = u32::try_from(body.len()).expect("test frames are small");
    [length.to_be_bytes().as_slice(), &body].concat()
}

fn event(topic: &str, payload: Value) -> Event {
    Event::new(Topic::new(topic).expect("test topics are valid"), payload)
}

/// An `event` frame as the bus sends it.
fn deliver(event: &Event) -> Value {
    let mut event = serde_json::to_value(event).expect("events serialize");
    event["source"] = json!("operator");
    json!({ "type": "event", "event": event })
}

fn check_reply(event: &Event, request: Uuid, topic: &str) -> Check {
    ensure(event.topic.as_str() == topic, || format!("expected `{topic}`, got `{}`", event.topic))?;
    ensure(event.correlation_id == Some(request), || format!("`{topic}` must carry the request id as correlation_id"))?;
    ensure(event.id != request, || "a reply needs its own id".to_owned())?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(text)?.as_millis();
    ensure(now.abs_diff(u128::from(event.timestamp_ms)) < 5 * 60 * 1000, || {
        format!("timestamp_ms {} is not the current time", event.timestamp_ms)
    })
}

async fn handshake(s: &mut Session) -> Check {
    s.hello().await?;
    let mut early = [0; 1];
    ensure(timeout(Duration::from_millis(300), s.stream().read(&mut early)).await.is_err(), || {
        "nothing may be sent before the welcome".to_owned()
    })?;
    s.welcome_and_subscription(Value::Null).await
}

async fn refused_handshake(s: &mut Session) -> Check {
    s.hello().await?;
    s.send(json!({ "type": "error", "code": "unauthorized", "message": "invalid session token" })).await?;
    sleep(Duration::from_millis(200)).await;
    s.stream = None;
    let status = s.exited(ANSWER).await?;
    ensure(!status.success(), || "a refused shard must exit with an error".to_owned())
}

async fn context(s: &mut Session) -> Check {
    s.join(Value::Null).await?;
    let request = event("conformance:context", json!({}));
    s.send(deliver(&request)).await?;
    let reply = s.reply(request.id, "conformance:context.result").await?;
    let expected = json!({
        "identity": "conformance",
        "workspace_root": s.workspace.path(),
        "settings": { "greeting": "olá" },
    });
    ensure(reply.payload == expected, || format!("expected {expected}, got {}", reply.payload))
}

async fn echo(s: &mut Session) -> Check {
    s.join(Value::Null).await?;
    let payload = json!({
        "text": "quotes \" backslash \\ slash / newline \n tab \t control \u{1} é 中 𝄞",
        "numbers": [0, -1, 1.5, 9_007_199_254_740_991_i64],
        "flags": [true, false, null],
        "nested": { "empty_object": {}, "empty_list": [], "empty_text": "" },
    });
    let first = s.echo(payload).await?;
    let second = s.echo(json!({})).await?;
    ensure(first.id != second.id, || "every event needs a new id".to_owned())
}

async fn framing(s: &mut Session) -> Check {
    s.join(Value::Null).await?;
    // Two frames in one write.
    let first = event("conformance:echo", json!({ "n": 1 }));
    let second = event("conformance:echo", json!({ "n": 2 }));
    let both = [encode(&deliver(&first)), encode(&deliver(&second))].concat();
    s.write(&both).await?;
    s.reply(first.id, "conformance:echo.result").await?;
    s.reply(second.id, "conformance:echo.result").await?;
    // One frame in pieces, the length prefix split too.
    let third = event("conformance:echo", json!({ "n": 3 }));
    for piece in encode(&deliver(&third)).chunks(3) {
        s.write(piece).await?;
        sleep(Duration::from_millis(2)).await;
    }
    s.reply(third.id, "conformance:echo.result").await?;
    Ok(())
}

async fn large_frame(s: &mut Session) -> Check {
    s.join(Value::Null).await?;
    s.echo(json!({ "text": "x".repeat(4 * 1024 * 1024) })).await?;
    Ok(())
}

async fn tolerance(s: &mut Session) -> Check {
    s.join(json!({ "added_later": { "a": 1 } })).await?;
    s.send(json!({ "type": "error", "code": "forbidden", "message": "no", "correlation_id": Uuid::new_v4() })).await?;
    s.send(deliver(&event("conformance:unknown", json!([1, 2])))).await?;
    // No payload, no source, and fields this version does not know.
    s.send(json!({
        "type": "event",
        "added_later": true,
        "event": { "id": Uuid::new_v4(), "topic": "conformance:unknown", "timestamp_ms": 1, "added_later": 1 },
    }))
    .await?;
    s.echo(json!({ "still": "here" })).await?;
    Ok(())
}

async fn request_and_reply(s: &mut Session) -> Check {
    s.join(Value::Null).await?;
    let request = event("conformance:search", json!({ "query": "retry policy" }));
    s.send(deliver(&request)).await?;
    let search = s.published().await?;
    ensure(search.topic.as_str() == "index:search", || format!("expected `index:search`, got `{}`", search.topic))?;
    ensure(search.payload == json!({ "query": "retry policy", "limit": 3 }), || {
        format!("unexpected search payload {}", search.payload)
    })?;

    // Other events keep arriving while the shard waits.
    let echo = event("conformance:echo", json!({ "during": "search" }));
    s.send(deliver(&echo)).await?;
    let hits = |path: &str| json!({ "hits": [{ "path": path }] });
    let stray = event("index:search.result", hits("wrong.rs")).in_reply_to(&event("index:search", json!({})));
    s.send(deliver(&stray)).await?;
    let answer = event("index:search.result", hits("src/retry.rs")).in_reply_to(&search);
    s.send(deliver(&answer)).await?;

    let mut replies = [s.published().await?, s.published().await?];
    replies.sort_by(|a, b| a.topic.cmp(&b.topic));
    let [echoed, found] = replies;
    check_reply(&echoed, echo.id, "conformance:echo.result")?;
    check_reply(&found, request.id, "conformance:search.result")?;
    ensure(found.payload == json!({ "paths": ["src/retry.rs"] }), || format!("unexpected result {}", found.payload))
}

async fn shutdown(s: &mut Session) -> Check {
    s.join(Value::Null).await?;
    s.send(deliver(&event("system:shutdown", json!({ "reason": "test" })))).await?;
    let status = s.exited(EXIT).await?;
    ensure(status.success(), || format!("shutdown must end with exit code 0, got {status}"))
}

async fn closed_connection(s: &mut Session) -> Check {
    s.join(Value::Null).await?;
    // Proves the shard is in its loop before the bus goes away.
    s.echo(json!({})).await?;
    s.stream = None;
    let status = s.exited(EXIT).await?;
    ensure(status.success(), || format!("a closed connection must end with exit code 0, got {status}"))
}

async fn oversized_frame(s: &mut Session) -> Check {
    s.join(Value::Null).await?;
    let length = u32::try_from(MAX_FRAME_BYTES + 1).expect("fits");
    s.write(&length.to_be_bytes()).await?;
    s.exited(EXIT).await?;
    Ok(())
}

macro_rules! cases {
    ($program:expr, $failed:ident, $($case:ident),* $(,)?) => {$({
        let name = stringify!($case);
        let (result, said, token) = match Session::start($program).await {
            Ok(mut session) => {
                let result = $case(&mut session).await;
                let (said, token) = session.finish().await;
                (result, said, token)
            }
            Err(error) => (Err(error), String::new(), String::new()),
        };
        let result = result.and_then(|()| {
            ensure(token.is_empty() || !said.contains(&token), || "the shard printed its token".to_owned())
        });
        match result {
            Ok(()) => println!("ok   {name}"),
            Err(error) => {
                $failed += 1;
                println!("FAIL {name}: {error}");
                if !said.is_empty() {
                    let said = if token.is_empty() { said } else { said.replace(&token, "<token>") };
                    println!("--- output of the shard:\n{said}---");
                }
            }
        }
    })*};
}

#[tokio::main]
async fn main() -> ExitCode {
    let program: Vec<String> = std::env::args().skip(1).collect();
    if program.is_empty() {
        eprintln!("usage: cargo run --example conformance -- <program> [args...]");
        return ExitCode::from(2);
    }
    let started = Instant::now();
    let mut failed = 0;
    cases!(
        &program,
        failed,
        handshake,
        refused_handshake,
        context,
        echo,
        framing,
        large_frame,
        tolerance,
        request_and_reply,
        shutdown,
        closed_connection,
        oversized_frame,
    );
    println!("{failed} failed, {:.1}s", started.elapsed().as_secs_f32());
    if failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
