//! The loopback state repository (CLOUD-3043): bare repositories served over
//! smart HTTP on loopback HTTPS for the compiled binary, as `git http-backend`
//! would, counting every request. Moved here from `receipt_publish.rs` so the
//! receipt conformance suite and the lap scenarios stand up the same host.

use std::path::PathBuf;

use crate::common::scratch;

pub(crate) use crate::common::smart_http::answer;

/// A loopback smart-HTTP host: its base URL, the CA bundle that trusts it, and
/// every request path it answered. A clone is the same host.
#[derive(Clone)]
pub(crate) struct Host {
    pub(crate) base: String,
    pub(crate) ca: PathBuf,
    log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Every request path whose effect the host has applied, in order.
    applied: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    arrived: std::sync::Arc<std::sync::Condvar>,
    traffic: std::sync::Arc<std::sync::Mutex<Traffic>>,
    faults: std::sync::Arc<std::sync::Mutex<Vec<(&'static str, Fault)>>>,
    /// The forge a run against this host reads (AU27): the in-memory host's
    /// answerer rides it, never a process-wide slot; a TLS host's is live.
    forge: batten::rest::RunForge,
    /// Where a run against this host stops: at its held reply, or where
    /// [`Host::armed`] says.
    stops: batten_ambient::stops::Stops,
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
    /// The forge a run against this host is handed: an in-memory host answers
    /// only the runs it is handed to.
    pub(crate) const fn forge(&self) -> &batten::rest::RunForge {
        &self.forge
    }

    /// This host, for one run that stops as `stops` says.
    pub(crate) fn armed(&self, stops: batten_ambient::stops::Stops) -> Self {
        Self {
            stops,
            ..self.clone()
        }
    }

    /// Where a run against this host stops.
    pub(crate) const fn stops(&self) -> &batten_ambient::stops::Stops {
        &self.stops
    }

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
    let tls = scratch(&format!("{case}-tls")).join("tls");
    std::fs::create_dir_all(&tls).unwrap();
    crate::common::mint_ca_and_server_certificate(&tls);
    let config = crate::common::tls_server_config(&tls);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!(
        "https://127.0.0.1:{}",
        listener.local_addr().unwrap().port()
    );
    let host = Host {
        base,
        ca: tls.join("ca.pem"),
        log: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        applied: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        arrived: std::sync::Arc::new(std::sync::Condvar::new()),
        traffic: std::sync::Arc::new(std::sync::Mutex::new(Traffic::default())),
        faults: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        forge: batten::rest::RunForge::live(),
        stops: batten_ambient::stops::Stops::none(),
    };
    serve(listener, config, repos, &host);
    host
}

/// [`https_host`] IN MEMORY (CLOUD-3135, the testing trophy): the same
/// repositories, request log, faults and traffic, answered by the stand-in
/// its run's forge carries through the same [`handle`], with no socket, no
/// TLS and no certificate minted. For every case whose subject is what the
/// store holds, never the transport that reached it.
///
/// A held reply ([`Fault::NeverAnswer`], [`Fault::ApplyNeverAnswer`]) is a
/// connection left open, which only a real socket has: a case holding one
/// keeps [`https_host`], its transport being the subject.
/// `run` with a host's held reply as its stop: `Err` when the run stopped, its
/// own push or its drainer's, as the spawned run was killed while it waited.
pub(crate) fn held<T>(run: impl FnOnce() -> T) -> std::thread::Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
}

pub(crate) fn memory_host(case: &str, repos: Vec<(&'static str, PathBuf)>) -> Host {
    // LOWERCASE, AS A PARSED URL'S HOST IS (17 Dec): X1's `x1w-W1` host was
    // asked for as `x1w-w1`, declined, and its drainer dialled the network.
    let base = format!("https://{}.store.invalid", case.to_lowercase());
    let mut host = Host {
        base: base.clone(),
        // NO CERTIFICATE IS READ: nothing dials, so the bundle is never opened.
        ca: scratch(&format!("{case}-tls")).join("unused-ca.pem"),
        log: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        applied: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        arrived: std::sync::Arc::new(std::sync::Condvar::new()),
        traffic: std::sync::Arc::new(std::sync::Mutex::new(Traffic::default())),
        faults: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        forge: batten::rest::RunForge::live(),
        stops: batten_ambient::stops::Stops::raised_by_a_fake(),
    };
    let stops = host.stops.clone();
    let (seen, done, signal, counted, queued) = (
        std::sync::Arc::clone(&host.log),
        std::sync::Arc::clone(&host.applied),
        std::sync::Arc::clone(&host.arrived),
        std::sync::Arc::clone(&host.traffic),
        std::sync::Arc::clone(&host.faults),
    );
    // THE RUN'S, NEVER THE PROCESS'S (AU27): a run handed this host's forge
    // carries the answerer to every thread it starts, its receipt drainer
    // included (`receipts::serve`), so two hosts in one process each answer
    // only their own runs. Any other host is DECLINED, so a download the case
    // needs (a tool's release) still goes out.
    let answering = batten::fetch::Answering::by(Box::new(move |calls| {
        calls
            .iter()
            .map(|call| {
                let Some(target) = call.url.strip_prefix(&base) else {
                    return Err(anyhow::Error::new(batten::fetch::Declined));
                };
                let target = target.to_owned();
                seen.lock().unwrap().push(target.clone());
                signal.notify_all();
                let fault = take_fault(&mut queued.lock().unwrap(), &target);
                let path = target.trim_start_matches('/');
                let handled = handle(
                    &target,
                    call.body.map_or_else(Vec::new, <[u8]>::to_vec),
                    fault,
                    |body| {
                        repos
                            .iter()
                            .find(|(prefix, _)| path.starts_with(&format!("{prefix}/")))
                            .map(|(prefix, bare)| answer(bare, &path[prefix.len()..], body))
                    },
                );
                counted.lock().unwrap().record(&handled);
                if handled.applied {
                    done.lock().unwrap().push(target.clone());
                    signal.notify_all();
                }
                match handled.reply {
                    Reply::Head(head, body) => Ok(response_of(&head, body.unwrap_or_default())),
                    Reply::Drop => Err(anyhow::anyhow!("connection closed with no reply")),
                    // A HELD REPLY IS THE CALLER STOPPED WHILE IT WAITS
                    // (CLOUD-2904, the trophy): a spawned lap held on a reply
                    // that never comes was then killed there, which leaves
                    // the request applied or not, as the fault said, and the
                    // caller gone. In process that is the armed stop's unwind,
                    // caught by the case and re-raised off a worker
                    // (`Stops::reraise`); no socket, no kill.
                    Reply::Hold => stops.raise(&format!("held reply on {target}")),
                }
            })
            .collect()
    }));
    host.forge = batten::rest::RunForge::live().with_answering(answering);
    host
}

/// A [`batten::fetch::Response`] from a reply's head and body: its status
/// line's code and its headers, names lowercased as the client keeps them.
fn response_of(head: &str, body: Vec<u8>) -> batten::fetch::Response {
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or(500);
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    batten::fetch::Response {
        status,
        body,
        headers,
    }
}

/// Serve `repos` on `listener` from the reactor, recording into `host`.
///
/// A TASK PER CONNECTION, as a real store serves: one client that stalls
/// mid-request must not hold every other client's request behind it, which a
/// serial loop did once 32 writers published at once (conformance P4). Socket
/// waits are tasks, never threads (CLOUD-3135); only `handle`, which reads and
/// writes the repository, goes to the runtime's blocking pool. Each request is still applied
/// whole before its `applied` event.
fn serve(
    listener: std::net::TcpListener,
    config: std::sync::Arc<rustls::ServerConfig>,
    repos: Vec<(&'static str, PathBuf)>,
    host: &Host,
) {
    let (seen, done, signal, counted, queued) = (
        std::sync::Arc::clone(&host.log),
        std::sync::Arc::clone(&host.applied),
        std::sync::Arc::clone(&host.arrived),
        std::sync::Arc::clone(&host.traffic),
        std::sync::Arc::clone(&host.faults),
    );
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
