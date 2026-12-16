//! The loopback state repository (CLOUD-3043): bare repositories served over
//! smart HTTP on loopback HTTPS for the compiled binary, as `git http-backend`
//! would, counting every request. Moved here from `receipt_publish.rs` so the
//! receipt conformance suite and the lap scenarios stand up the same host.

use std::path::{Path, PathBuf};

use crate::common::scratch;

/// Run git in `dir` with `input` on stdin, returning stdout.
pub(crate) fn git_with(dir: &Path, args: &[&str], input: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let mut child = Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start git");
    // Taken and dropped, so git reads EOF: both services read the whole request
    // before they answer, so writing it first cannot deadlock.
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = crate::common::finished(child).unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// One pkt-line.
pub(crate) fn pkt(line: &str) -> Vec<u8> {
    format!("{:04x}{line}", line.len() + 4).into_bytes()
}

/// The body a smart-HTTP exchange at `url` with request `input` answers, from
/// the bare repository at `bare` — what `git http-backend` does.
pub(crate) fn answer(bare: &Path, url: &str, input: &[u8]) -> Vec<u8> {
    if let Some((_, service)) = url.split_once("/info/refs?service=") {
        let verb = service.trim_start_matches("git-");
        let mut body = pkt(&format!("# service={service}\n"));
        body.extend_from_slice(b"0000");
        body.extend(git_with(
            bare,
            &[verb, "--stateless-rpc", "--advertise-refs", "."],
            b"",
        ));
        body
    } else {
        let service = url.rsplit('/').next().unwrap();
        let verb = service.trim_start_matches("git-");
        served(bare, &[verb, "--stateless-rpc", "."], input)
    }
}

/// A service's answer as `git http-backend` relays it: its stdout whatever its
/// exit, so a refusal (`ERR upload-pack: not our ref …`, written before it
/// exits non-zero) reaches the client as the client would read it from a
/// real host, rather than as a dropped connection.
fn served(dir: &Path, args: &[&str], input: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let mut child = Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start git");
    child.stdin.take().unwrap().write_all(input).unwrap();
    crate::common::finished(child).unwrap().stdout
}

/// A loopback smart-HTTP host: its base URL, the CA bundle that trusts it, and
/// every request path it answered.
pub(crate) struct Host {
    pub(crate) base: String,
    pub(crate) ca: PathBuf,
    log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Every request path whose effect the host has applied, in order.
    applied: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    arrived: std::sync::Arc<std::sync::Condvar>,
    traffic: std::sync::Arc<std::sync::Mutex<Traffic>>,
    faults: std::sync::Arc<std::sync::Mutex<Vec<(&'static str, Fault)>>>,
}

/// Every request a host was sent, counted: the conformance suite's `rpc`,
/// `bytes_read` (request bodies the host read) and `bytes_written` (response
/// bodies it wrote).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Traffic {
    pub(crate) rpc: u64,
    pub(crate) bytes_read: u64,
    pub(crate) bytes_written: u64,
}

/// What a host does to one request instead of answering it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// Answer 500 and apply nothing.
    Fail,
    /// Read the request, apply nothing, and never answer: the connection stays
    /// open until the host is dropped.
    NeverAnswer,
    /// Apply the request and close the connection with no reply.
    ApplyDropReply,
    /// Answer plainly: a placeholder in the queue, so a later fault lands on
    /// the request it names.
    Answer,
    /// Apply the request and never answer: the push has landed, and the
    /// pusher waits on its reply until the host is dropped (K11).
    ApplyNeverAnswer,
    /// Apply the first half of the request's body and answer what that gives.
    ApplyInPart,
    /// Answer 429 and apply nothing: a rate limit.
    RateLimited,
    /// Answer 401 and apply nothing: an expired credential.
    Expired,
    /// Apply nothing and close the connection with no reply: a reset.
    Reset,
}

impl Fault {
    /// The status line a refusing fault answers with, or `None` for one that
    /// answers otherwise.
    fn refusing(self) -> Option<&'static str> {
        match self {
            Self::Fail => Some("500 Internal Server Error"),
            Self::RateLimited => Some("429 Too Many Requests"),
            Self::Expired => Some("401 Unauthorized"),
            _ => None,
        }
    }
}

/// What the host does with one request, decided with no I/O ([`handle`]): its
/// request body's length, whether its effect is applied, and the reply.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Handled {
    pub(crate) read: usize,
    pub(crate) applied: bool,
    pub(crate) reply: Reply,
}

/// How the host ends a request's connection.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    /// Close it with no reply.
    Drop,
    /// Keep it open, unanswered, until the host is dropped.
    Hold,
    /// Write this head, then this body if any.
    Head(String, Option<Vec<u8>>),
}

impl Traffic {
    /// Count one handled request: the request, the body read, the body written.
    pub(crate) fn record(&mut self, handled: &Handled) {
        self.rpc += 1;
        self.bytes_read += handled.read as u64;
        if let Reply::Head(_, Some(body)) = &handled.reply {
            self.bytes_written += body.len() as u64;
        }
    }
}

/// The first queued fault whose service `target` ends with, taken off the queue:
/// queued faults are applied in order, each to one request.
pub(crate) fn take_fault(queued: &mut Vec<(&'static str, Fault)>, target: &str) -> Option<Fault> {
    let at = queued
        .iter()
        .position(|(service, _)| target.ends_with(*service))?;
    Some(queued.remove(at).1)
}

/// One request's outcome under `fault`. `answer` is the repository's answer to
/// the body as applied, called only where the request is applied.
pub(crate) fn handle(
    target: &str,
    body: Vec<u8>,
    fault: Option<Fault>,
    answer: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
) -> Handled {
    let read = body.len();
    let unapplied = |reply| Handled {
        read,
        applied: false,
        reply,
    };
    match fault {
        Some(Fault::Reset) => return unapplied(Reply::Drop),
        Some(Fault::NeverAnswer) => return unapplied(Reply::Hold),
        _ => {}
    }
    if let Some(status) = fault.and_then(Fault::refusing) {
        return unapplied(Reply::Head(
            format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
            None,
        ));
    }
    let body = if fault == Some(Fault::ApplyInPart) {
        body[..body.len() / 2].to_vec()
    } else {
        body
    };
    let answered = answer(&body);
    let reply = match (fault, answered) {
        (Some(Fault::ApplyDropReply), _) => Reply::Drop,
        (Some(Fault::ApplyNeverAnswer), _) => Reply::Hold,
        // THE SMART CONTENT TYPE, which `git` itself requires before it reads an
        // advertisement as smart HTTP rather than a dumb listing.
        (_, Some(body)) => Reply::Head(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                content_type(target),
                body.len()
            ),
            Some(body),
        ),
        (_, None) => Reply::Head(
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
            None,
        ),
    };
    Handled {
        read,
        applied: true,
        reply,
    }
}

impl Host {
    /// Every request path this host has answered so far.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    /// Block until a request whose target ends with `suffix` has arrived: an
    /// event, never a clock.
    pub(crate) fn await_request(&self, suffix: &str) {
        let mut log = self.log.lock().unwrap();
        while !log.iter().any(|target| target.ends_with(suffix)) {
            log = self.arrived.wait(log).unwrap();
        }
    }

    /// Block until `count` requests whose target ends with `suffix` have been
    /// applied (their effect is in the repository, answered or not): an
    /// event, never a clock.
    pub(crate) fn await_applied(&self, suffix: &str, count: usize) {
        let mut applied = self.applied.lock().unwrap();
        while applied
            .iter()
            .filter(|target| target.ends_with(suffix))
            .count()
            < count
        {
            applied = self.arrived.wait(applied).unwrap();
        }
    }

    /// Block until `count` requests whose target ends with `suffix` have
    /// arrived: an event, never a clock.
    pub(crate) fn await_request_count(&self, suffix: &str, count: usize) {
        let mut log = self.log.lock().unwrap();
        while log.iter().filter(|target| target.ends_with(suffix)).count() < count {
            log = self.arrived.wait(log).unwrap();
        }
    }

    /// The traffic counted so far.
    pub(crate) fn traffic(&self) -> Traffic {
        *self.traffic.lock().unwrap()
    }

    /// Apply `fault` to the next request whose target ends with `service`
    /// (`info/refs?service=git-upload-pack`, `git-receive-pack`, …) instead of
    /// answering it plainly. Queued faults are taken in order.
    pub(crate) fn fault_on(&self, service: &'static str, fault: Fault) {
        self.faults.lock().unwrap().push((service, fault));
    }
}

/// Read one HTTP/1.1 request off `stream`: its target and its body, by
/// `Content-Length` or chunked transfer.
pub(crate) fn read_request(stream: &mut impl std::io::BufRead) -> Option<(String, Vec<u8>)> {
    let mut line = String::new();
    stream.read_line(&mut line).ok()?;
    let target = line.split_whitespace().nth(1)?.to_owned();
    let (mut length, mut chunked) = (0usize, false);
    loop {
        let mut header = String::new();
        if stream.read_line(&mut header).ok()? == 0 || header.trim().is_empty() {
            break;
        }
        let (key, value) = header.split_once(':')?;
        let value = value.trim();
        if key.eq_ignore_ascii_case("content-length") {
            length = value.parse().ok()?;
        } else if key.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.eq_ignore_ascii_case("chunked");
        }
    }
    let mut body = Vec::new();
    if chunked {
        loop {
            let mut size = String::new();
            stream.read_line(&mut size).ok()?;
            let size = usize::from_str_radix(size.trim().split(';').next()?, 16).ok()?;
            let mut chunk = vec![0; size + 2];
            stream.read_exact(&mut chunk).ok()?;
            if size == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..size]);
        }
    } else {
        body.resize(length, 0);
        stream.read_exact(&mut body).ok()?;
    }
    Some((target, body))
}

/// [`read_request`] off an async stream: bytes accumulate until they parse
/// as one whole request (headers and the body they promise), and `None` when
/// the peer closes first. Requests here are small, so re-parsing the prefix
/// on each read costs nothing that matters.
async fn read_request_async(stream: &mut impl compio::io::AsyncRead) -> Option<(String, Vec<u8>)> {
    let mut seen = Vec::new();
    loop {
        let compio::BufResult(read, chunk) = stream.read(Vec::with_capacity(16 * 1024)).await;
        if read.ok()? == 0 {
            return None;
        }
        seen.extend_from_slice(&chunk);
        if let Some(request) = read_request(&mut std::io::Cursor::new(&seen)) {
            return Some(request);
        }
    }
}

/// Serve `repos` (URL path to bare repository) over loopback HTTPS.
pub(crate) fn https_host(case: &str, repos: Vec<(&'static str, PathBuf)>) -> Host {
    use rustls_pki_types::pem::PemObject as _;

    let tls = scratch(&format!("{case}-tls")).join("tls");
    std::fs::create_dir_all(&tls).unwrap();
    crate::common::mint_ca_and_server_certificate(&tls);
    let chain: Vec<rustls_pki_types::CertificateDer<'static>> =
        rustls_pki_types::CertificateDer::pem_file_iter(tls.join("cert.pem"))
            .unwrap()
            .map(Result::unwrap)
            .collect();
    let key = rustls_pki_types::PrivateKeyDer::from_pem_file(tls.join("key.pem")).unwrap();
    let config = std::sync::Arc::new(
        rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(
            rustls_graviola::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap(),
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!(
        "https://127.0.0.1:{}",
        listener.local_addr().unwrap().port()
    );
    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&log);
    let applied = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let done = std::sync::Arc::clone(&applied);
    let arrived = std::sync::Arc::new(std::sync::Condvar::new());
    let signal = std::sync::Arc::clone(&arrived);
    let traffic = std::sync::Arc::new(std::sync::Mutex::new(Traffic::default()));
    let counted = std::sync::Arc::clone(&traffic);
    let faults = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let queued = std::sync::Arc::clone(&faults);
    // A TASK PER CONNECTION on the reactor, as a real store serves: one client
    // that stalls mid-request must not hold every other client's request
    // behind it, which a serial loop did once 32 writers published at once
    // (conformance P4). Socket waits are tasks, never threads (CLOUD-3135);
    // only `handle`, which still runs git, goes to the runtime's blocking pool.
    // Each request is still applied whole before its `applied` event.
    let repos = std::sync::Arc::new(repos);
    listener
        .set_nonblocking(true)
        .expect("a non-blocking listener for the reactor");
    let serving = batten_ambient::reactor::spawn(move || async move {
        let Ok(listener) = compio::net::TcpListener::from_std(listener) else {
            return;
        };
        let acceptor = compio::tls::TlsAcceptor::from(config);
        // A request never answered keeps its connection here, open. The
        // reactor is one thread, so its tasks share it without a lock.
        let unanswered = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        while let Ok((stream, _)) = listener.accept().await {
            let (acceptor, unanswered) = (acceptor.clone(), std::rc::Rc::clone(&unanswered));
            let (seen, signal, queued, counted, done, repos) = (
                std::sync::Arc::clone(&seen),
                std::sync::Arc::clone(&signal),
                std::sync::Arc::clone(&queued),
                std::sync::Arc::clone(&counted),
                std::sync::Arc::clone(&done),
                std::sync::Arc::clone(&repos),
            );
            compio::runtime::spawn(async move {
                use compio::io::{AsyncWrite as _, AsyncWriteExt as _};
                let Ok(mut tls) = acceptor.accept(stream).await else {
                    return;
                };
                let Some((target, body)) = read_request_async(&mut tls).await else {
                    return;
                };
                seen.lock().unwrap().push(target.clone());
                signal.notify_all();
                let fault = take_fault(&mut queued.lock().unwrap(), &target);
                let asked = target.clone();
                let Ok(handled) = compio::runtime::spawn_blocking(move || {
                    let path = asked.trim_start_matches('/');
                    handle(&asked, body, fault, |body| {
                        repos
                            .iter()
                            .find(|(prefix, _)| path.starts_with(&format!("{prefix}/")))
                            .map(|(prefix, bare)| answer(bare, &path[prefix.len()..], body))
                    })
                })
                .await
                else {
                    return;
                };
                counted.lock().unwrap().record(&handled);
                if handled.applied {
                    done.lock().unwrap().push(target.clone());
                    signal.notify_all();
                }
                match handled.reply {
                    Reply::Drop => {}
                    Reply::Hold => unanswered.borrow_mut().push(tls),
                    Reply::Head(head, body) => {
                        let _ = tls.write_all(head.into_bytes()).await;
                        if let Some(body) = body {
                            let _ = tls.write_all(body).await;
                        }
                        // close_notify, then the flush that sends it.
                        let _ = tls.shutdown().await;
                    }
                }
            })
            .detach();
        }
    });
    assert!(serving, "a reactor runs to serve the state host");
    Host {
        base,
        ca: tls.join("ca.pem"),
        log,
        applied,
        arrived,
        traffic,
        faults,
    }
}

/// The smart-HTTP content type of a response to `target`: an advertisement for
/// `info/refs?service=<s>`, a result for a POST to `<s>`.
fn content_type(target: &str) -> String {
    match target.split_once("/info/refs?service=") {
        Some((_, service)) => format!("application/x-{service}-advertisement"),
        None => format!(
            "application/x-{}-result",
            target.rsplit('/').next().unwrap_or_default()
        ),
    }
}
