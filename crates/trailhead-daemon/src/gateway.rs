//! `trailhead-daemon gateway`: the egress half of the Docker sandboxes' gateway
//! (`docs/factory/sandbox.md#the-gateway-credentials-and-egress-for-docker-sandboxes`).
//!
//! An HTTP forward proxy that tells sandboxes apart by the local address a request arrived on, and a control
//! socket that registers them and sets their allowlists. The request head is parsed by hand and the rest of each
//! connection is copied as bytes, so there's no HTTP dependency: a plain request is forwarded with
//! `Connection: close`, one request per connection, which keeps bodies and streamed responses untouched.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UnixListener, UnixStream};
use tokio::sync::oneshot;
use trailhead_factory::{
    Egress, GatewayConnection, GatewayConnectionInfo, GatewayRequest, GatewayResponse, GatewaySandbox, GatewayState,
    Labels,
};

mod api;
mod policy;

/// The longest request head the proxy reads.
const MAX_HEAD: usize = 64 * 1024;
/// How long, and how much, to drain from a client after a plain response before closing.
const LINGER: std::time::Duration = std::time::Duration::from_secs(1);
const LINGER_BYTES: usize = 1024 * 1024;

/// How long a client has to send a whole request head. Only the request side is bounded: responses stream with no
/// total timeout.
const HEAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// How long a request body may sit idle between reads.
const BODY_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Whether `domains` allow `host`: exact names and `*.` wildcards (subdomains only), trailing dots stripped from
/// both sides, case ignored. An empty list allows nothing.
pub fn allows(domains: &[String], host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    domains.iter().any(|d| {
        let d = d.trim_end_matches('.').to_ascii_lowercase();
        match d.strip_prefix("*.") {
            Some(suffix) => {
                !suffix.is_empty() && host.len() > suffix.len() + 1 && host.ends_with(&format!(".{suffix}"))
            }
            None => d == host,
        }
    })
}

struct Tunnel {
    id: u64,
    host: String,
    /// Dropping this tells the tunnel to stop.
    _kill: oneshot::Sender<()>,
    /// Resolves (as an error) once the tunnel has dropped its sockets.
    closed: oneshot::Receiver<()>,
}

struct Sandbox {
    address: IpAddr,
    labels: Labels,
    egress: Egress,
    refused: BTreeMap<String, u64>,
    tunnels: Vec<Tunnel>,
}

#[derive(Default)]
struct Inner {
    sandboxes: BTreeMap<String, Sandbox>,
    unregistered: BTreeMap<String, BTreeMap<String, u64>>,
    next_tunnel: u64,
    /// By provider and id. Held in memory only; `Debug` redacts the credentials.
    connections: BTreeMap<(String, String), GatewayConnection>,
}

/// What the tunnel task holds while it's open.
struct Lease {
    gateway: Arc<Gateway>,
    sandbox: String,
    id: u64,
    kill: oneshot::Receiver<()>,
    _done: oneshot::Sender<()>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut inner = self.gateway.inner();
        if let Some(sb) = inner.sandboxes.get_mut(&self.sandbox) {
            sb.tunnels.retain(|t| t.id != self.id);
        }
    }
}

enum Verdict {
    Allowed(Lease),
    Refused,
}

pub struct Gateway {
    inner: Mutex<Inner>,
    /// For forwarding to connections' upstreams: no proxy, no redirects, and no total timeout, so streams run
    /// as long as the upstream keeps them.
    http: reqwest::Client,
}

impl Default for Gateway {
    fn default() -> Self {
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()
            .expect("an HTTP client with these options builds");
        Gateway { inner: Mutex::default(), http }
    }
}

impl Gateway {
    pub fn new() -> Arc<Gateway> {
        Arc::new(Gateway::default())
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Decides a request from `local` for `host` and, if it's allowed, records the tunnel in the same step so a
    /// concurrent `set_egress` can't miss it.
    fn admit(self: &Arc<Self>, local: IpAddr, host: &str) -> Verdict {
        let mut inner = self.inner();
        let Some((name, sb)) = inner.sandboxes.iter_mut().find(|(_, s)| s.address == local) else {
            let host = host.trim_end_matches('.').to_ascii_lowercase();
            let seen = inner.unregistered.entry(local.to_string()).or_default().entry(host.clone()).or_insert(0);
            *seen += 1;
            if *seen == 1 {
                tracing::warn!(%local, host, "refused a request from a network with no registered sandbox; further refusals of this host are counted, not logged");
            }
            return Verdict::Refused;
        };
        if !allows(&sb.egress.domains, host) {
            let n = sb.refused.entry(host.trim_end_matches('.').to_ascii_lowercase()).or_insert(0);
            *n += 1;
            if *n == 1 {
                tracing::warn!(sandbox = %name, host, "refused; further refusals of this host are counted, not logged");
            }
            return Verdict::Refused;
        }
        let name = name.clone();
        let (kill_tx, kill) = oneshot::channel();
        let (done_tx, closed) = oneshot::channel();
        let id = inner.next_tunnel;
        inner.next_tunnel += 1;
        let sb = inner.sandboxes.get_mut(&name).expect("just found");
        sb.tunnels.push(Tunnel { id, host: host.trim_end_matches('.').to_ascii_lowercase(), _kill: kill_tx, closed });
        Verdict::Allowed(Lease { gateway: self.clone(), sandbox: name, id, kill, _done: done_tx })
    }

    /// Applies one control message.
    pub async fn handle(&self, req: GatewayRequest) -> GatewayResponse {
        match req {
            GatewayRequest::Register { name, address, labels } => {
                let mut inner = self.inner();
                if let Some((other, _)) = inner.sandboxes.iter().find(|(n, s)| s.address == address && **n != name) {
                    return GatewayResponse::Error { message: format!("{address} is already {other}'s network") };
                }
                match inner.sandboxes.get_mut(&name) {
                    Some(sb) => {
                        sb.address = address;
                        sb.labels = labels;
                    }
                    None => {
                        inner.sandboxes.insert(
                            name,
                            Sandbox {
                                address,
                                labels,
                                egress: Egress::none(),
                                refused: BTreeMap::new(),
                                tunnels: Vec::new(),
                            },
                        );
                    }
                }
                GatewayResponse::Ok
            }
            GatewayRequest::Unregister { name } => {
                let removed = self.inner().sandboxes.remove(&name);
                match removed {
                    Some(sb) => {
                        wait_closed(sb.tunnels).await;
                        GatewayResponse::Ok
                    }
                    None => GatewayResponse::Ok,
                }
            }
            GatewayRequest::SetEgress { name, egress } => {
                let doomed = {
                    let mut inner = self.inner();
                    let Some(sb) = inner.sandboxes.get_mut(&name) else {
                        return GatewayResponse::Error { message: format!("no sandbox named {name}") };
                    };
                    sb.egress = egress;
                    let (keep, doomed): (Vec<_>, Vec<_>) =
                        std::mem::take(&mut sb.tunnels).into_iter().partition(|t| allows(&sb.egress.domains, &t.host));
                    sb.tunnels = keep;
                    doomed
                };
                wait_closed(doomed).await;
                GatewayResponse::Ok
            }
            GatewayRequest::SetConnection(conn) => {
                let key = (conn.provider.clone(), conn.id.clone());
                let clean = |s: &str| !s.is_empty() && !s.contains(['/', '?', '#', ' ']);
                if !clean(&conn.provider) || !clean(&conn.id) {
                    return GatewayResponse::Error { message: "provider and id must be plain path segments".into() };
                }
                if !(conn.upstream.starts_with("https://") || conn.upstream.starts_with("http://")) {
                    return GatewayResponse::Error { message: "upstream must be an http(s) URL".into() };
                }
                self.inner().connections.insert(key, conn);
                GatewayResponse::Ok
            }
            GatewayRequest::RemoveConnection { provider, id } => {
                self.inner().connections.remove(&(provider, id));
                GatewayResponse::Ok
            }
            GatewayRequest::State => GatewayResponse::State(self.state()),
        }
    }

    pub fn state(&self) -> GatewayState {
        let inner = self.inner();
        GatewayState {
            sandboxes: inner
                .sandboxes
                .iter()
                .map(|(name, s)| GatewaySandbox {
                    name: name.clone(),
                    address: s.address,
                    labels: s.labels.clone(),
                    egress: s.egress.clone(),
                    refused: s.refused.clone(),
                    open_tunnels: s.tunnels.len(),
                })
                .collect(),
            unregistered_refusals: inner.unregistered.clone(),
            connections: inner
                .connections
                .values()
                .map(|c| GatewayConnectionInfo {
                    provider: c.provider.clone(),
                    id: c.id.clone(),
                    upstream: c.upstream.clone(),
                })
                .collect(),
        }
    }

    /// Serves the proxy on `listener` until the task is dropped.
    pub async fn serve_proxy(self: Arc<Self>, listener: TcpListener) {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let gw = self.clone();
                    tokio::spawn(async move {
                        if let Err(e) = gw.proxy(stream).await {
                            tracing::debug!(error = %e, "proxy connection ended");
                        }
                    });
                }
                Err(e) => {
                    tracing::warn!(error = %e, "proxy accept failed");
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        }
    }

    /// Serves the control protocol on `listener` until the task is dropped.
    pub async fn serve_control(self: Arc<Self>, listener: UnixListener) {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let gw = self.clone();
                    tokio::spawn(async move {
                        if let Err(e) = gw.control(stream).await {
                            tracing::debug!(error = %e, "control connection ended");
                        }
                    });
                }
                Err(e) => {
                    tracing::warn!(error = %e, "control accept failed");
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        }
    }

    async fn control(&self, stream: UnixStream) -> std::io::Result<()> {
        let (read, mut write) = stream.into_split();
        let mut lines = BufReader::new(read).lines();
        while let Some(line) = lines.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }
            let resp = match parse_request(&line) {
                Ok(req) => self.handle(req).await,
                Err(message) => GatewayResponse::Error { message: message.into() },
            };
            let mut out = serde_json::to_vec(&resp).map_err(std::io::Error::other)?;
            out.push(b'\n');
            write.write_all(&out).await?;
        }
        Ok(())
    }

    async fn proxy(self: Arc<Self>, mut client: TcpStream) -> std::io::Result<()> {
        let local = client.local_addr()?.ip();
        let head = tokio::time::timeout(HEAD_TIMEOUT, read_head(&mut client)).await;
        let (head, rest) = match head {
            Ok(read) => match read? {
                Some(h) => h,
                None => return Ok(()),
            },
            Err(_) => return respond(&mut client, 408, "timed out reading the request head").await,
        };
        if api::is_api_request(&head) {
            return self.api(&mut client, &head, rest).await;
        }
        let req = match parse_head(&head) {
            Ok(r) => r,
            Err(why) => return respond(&mut client, 400, why).await,
        };
        match req {
            Request::Connect { host, port } => {
                let mut lease = match self.admit(local, &host) {
                    Verdict::Allowed(l) => l,
                    Verdict::Refused => return respond(&mut client, 403, "refused by the gateway").await,
                };
                let mut upstream = match connect(&host, port, &mut lease).await {
                    Some(Ok(s)) => s,
                    Some(Err(_)) => return respond(&mut client, 502, "couldn't reach the host").await,
                    None => return Ok(()),
                };
                client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await?;
                if !rest.is_empty() {
                    upstream.write_all(&rest).await?;
                }
                pipe(lease, client, upstream).await
            }
            Request::Plain { host, port, head, body } => {
                let mut lease = match self.admit(local, &host) {
                    Verdict::Allowed(l) => l,
                    Verdict::Refused => return respond(&mut client, 403, "refused by the gateway").await,
                };
                let mut upstream = match connect(&host, port, &mut lease).await {
                    Some(Ok(s)) => s,
                    Some(Err(_)) => return respond(&mut client, 502, "couldn't reach the host").await,
                    None => return Ok(()),
                };
                upstream.write_all(&head).await?;
                pipe_plain(lease, client, upstream, body, rest).await
            }
        }
    }
}

/// Waits until each tunnel has let go of its sockets.
async fn wait_closed(tunnels: Vec<Tunnel>) {
    for t in tunnels {
        drop(t._kill);
        let _ = t.closed.await;
    }
}

/// Connects to `host:port`, or gives up (`None`) if the tunnel is told to stop first.
async fn connect(host: &str, port: u16, lease: &mut Lease) -> Option<std::io::Result<TcpStream>> {
    tokio::select! {
        r = TcpStream::connect((host, port)) => Some(r),
        _ = &mut lease.kill => None,
    }
}

/// Copies both ways until either side closes or the tunnel is told to stop.
async fn pipe(mut lease: Lease, mut client: TcpStream, mut upstream: TcpStream) -> std::io::Result<()> {
    tokio::select! {
        r = tokio::io::copy_bidirectional(&mut client, &mut upstream) => r.map(|_| ()),
        _ = &mut lease.kill => Ok(()),
    }
}

/// Forwards one plain request and its response. The client was admitted on this request's host
/// only, so past the end of its body nothing more is sent upstream (a pipelined request could
/// name any other virtual host there); the upstream's write side is half-closed instead.
async fn pipe_plain(
    mut lease: Lease,
    client: TcpStream,
    upstream: TcpStream,
    mut body: Body,
    mut rest: Vec<u8>,
) -> std::io::Result<()> {
    let (mut client_r, mut client_w) = client.into_split();
    let (mut upstream_r, mut upstream_w) = upstream.into_split();
    let upload = async {
        let mut chunk = [0u8; 8192];
        loop {
            let n = body.feed(&rest).map_err(|why| std::io::Error::new(std::io::ErrorKind::InvalidData, why))?;
            if n > 0 {
                upstream_w.write_all(&rest[..n]).await?;
            }
            if body.done() {
                break;
            }
            let got = tokio::time::timeout(BODY_IDLE_TIMEOUT, client_r.read(&mut chunk))
                .await
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "request body idle too long"))??;
            if got == 0 {
                break;
            }
            rest.clear();
            rest.extend_from_slice(&chunk[..got]);
        }
        upstream_w.shutdown().await
    };
    let download = async {
        tokio::io::copy(&mut upstream_r, &mut client_w).await?;
        client_w.shutdown().await
    };
    let done = tokio::select! {
        r = async { tokio::try_join!(upload, download).map(|_| ()) } => r,
        _ = &mut lease.kill => return Ok(()),
    };
    if done.is_ok() {
        tokio::select! {
            _ = linger(&mut client_r) => {}
            _ = &mut lease.kill => {}
        }
    }
    done
}

/// Reads and discards what the client still sends (a pipelined request, say) for a moment, so
/// closing the socket doesn't leave unread bytes behind and reset the connection before the
/// client has read the response. Stops at EOF, after `LINGER_BYTES`, or at `LINGER`.
async fn linger<R: AsyncRead + Unpin>(client: &mut R) {
    let drain = async {
        let mut chunk = [0u8; 8192];
        let mut total = 0;
        while total < LINGER_BYTES {
            match client.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => total += n,
            }
        }
    };
    let _ = tokio::time::timeout(LINGER, drain).await;
}

async fn respond(client: &mut TcpStream, status: u16, why: &str) -> std::io::Result<()> {
    respond_with(client, status, "text/plain", why).await
}

async fn respond_with(client: &mut TcpStream, status: u16, content_type: &str, body: &str) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Payload Too Large",
        _ => "Bad Gateway",
    };
    let msg = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    client.write_all(msg.as_bytes()).await?;
    client.shutdown().await
}

/// Reads up to the end of the request head; returns it and any bytes read past it.
async fn read_head<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<Option<(Vec<u8>, Vec<u8>)>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = r.read(&mut chunk).await?;
        if n == 0 {
            return Ok(None);
        }
        // The terminator can straddle reads, so look from just before the new bytes.
        let from = buf.len().saturating_sub(3);
        buf.extend_from_slice(&chunk[..n]);
        if let Some(at) = buf[from..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = from + at + 4;
            let rest = buf.split_off(end);
            return Ok(Some((buf, rest)));
        }
        if buf.len() > MAX_HEAD {
            return Ok(None);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Request {
    Connect {
        host: String,
        port: u16,
    },
    /// A plain request already rewritten to origin form, ready to send upstream.
    Plain {
        host: String,
        port: u16,
        head: Vec<u8>,
        body: Body,
    },
}

/// How the body of a plain request is framed, so we know where the request ends.
#[derive(Debug, PartialEq, Eq)]
enum Body {
    Length(u64),
    Chunked(Chunked),
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Chunked {
    Size { n: u64, digits: bool, ext: bool },
    SizeLf(u64),
    Data(u64),
    DataCr,
    DataLf,
    Trailer { len: usize },
    TrailerLf { len: usize },
    Done,
}

impl Body {
    fn done(&self) -> bool {
        matches!(self, Body::Length(0) | Body::Chunked(Chunked::Done))
    }

    /// Returns how many leading bytes of `buf` belong to the body (all of them unless it ends inside).
    fn feed(&mut self, buf: &[u8]) -> Result<usize, &'static str> {
        match self {
            Body::Length(left) => {
                let n = (*left).min(buf.len() as u64);
                *left -= n;
                Ok(n as usize)
            }
            Body::Chunked(st) => {
                let mut i = 0;
                while i < buf.len() && *st != Chunked::Done {
                    let b = buf[i];
                    *st = match *st {
                        Chunked::Size { n, digits, ext } => match b {
                            b'\r' if digits => Chunked::SizeLf(n),
                            b';' if digits => Chunked::Size { n, digits, ext: true },
                            _ if ext => Chunked::Size { n, digits, ext },
                            _ => {
                                let d = (b as char).to_digit(16).ok_or("bad chunk size")?;
                                let n = n.checked_mul(16).ok_or("bad chunk size")? + u64::from(d);
                                Chunked::Size { n, digits: true, ext }
                            }
                        },
                        Chunked::SizeLf(0) if b == b'\n' => Chunked::Trailer { len: 0 },
                        Chunked::SizeLf(n) if b == b'\n' => Chunked::Data(n),
                        Chunked::Data(n) => {
                            // Take as much of the chunk as this buffer holds in one go.
                            let take = n.min((buf.len() - i) as u64);
                            i += take as usize - 1;
                            if n == take { Chunked::DataCr } else { Chunked::Data(n - take) }
                        }
                        Chunked::DataCr if b == b'\r' => Chunked::DataLf,
                        Chunked::DataLf if b == b'\n' => Chunked::Size { n: 0, digits: false, ext: false },
                        Chunked::Trailer { len } if b == b'\r' => Chunked::TrailerLf { len },
                        Chunked::Trailer { len } => Chunked::Trailer { len: len + 1 },
                        Chunked::TrailerLf { len: 0 } if b == b'\n' => Chunked::Done,
                        Chunked::TrailerLf { .. } if b == b'\n' => Chunked::Trailer { len: 0 },
                        _ => return Err("bad chunked body"),
                    };
                    i += 1;
                }
                Ok(i)
            }
        }
    }
}

/// Splits `host[:port]`, with `[v6]` brackets removed.
fn split_authority(a: &str, default_port: Option<u16>) -> Result<(String, u16), &'static str> {
    let (host, port) = if let Some(rest) = a.strip_prefix('[') {
        let (h, after) = rest.split_once(']').ok_or("bad host")?;
        (h, after.strip_prefix(':'))
    } else {
        match a.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (a, None),
        }
    };
    let port = match port {
        Some(p) => p.parse().map_err(|_| "bad port")?,
        None => default_port.ok_or("missing port")?,
    };
    if host.is_empty() {
        return Err("missing host");
    }
    Ok((host.to_string(), port))
}

/// Whether RFC 9110 §5.6.2 allows the byte in a token, such as a header's name.
fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

fn parse_head(head: &[u8]) -> Result<Request, &'static str> {
    let text = std::str::from_utf8(head).map_err(|_| "request head isn't UTF-8")?;
    // RFC 9112 §2.2 lets a recipient end a line at a bare LF, so one passed on could be read as another header.
    if text.split("\r\n").any(|l| l.contains(|c: char| c.is_ascii_control() && c != '\t')) {
        return Err("control character in the request head");
    }
    let mut lines = text.split("\r\n");
    let line = lines.next().ok_or("empty request")?;
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err("bad request line");
    };
    if !version.starts_with("HTTP/1.") {
        return Err("unsupported HTTP version");
    }
    if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = split_authority(target, None)?;
        return Ok(Request::Connect { host, port });
    }
    let rest = target
        .strip_prefix("http://")
        .or_else(|| target.get(..7).filter(|p| p.eq_ignore_ascii_case("http://")).map(|_| &target[7..]));
    let Some(rest) = rest else {
        return Err("this is a proxy: send an absolute-form request or CONNECT");
    };
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) if rest.as_bytes()[i] == b'/' => (&rest[..i], rest[i..].to_string()),
        Some(i) => (&rest[..i], format!("/{}", &rest[i..])),
        None => (rest, "/".to_string()),
    };
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let (host, port) = split_authority(authority, Some(80))?;
    let mut body = None;
    let mut out = format!("{method} {path} {version}\r\nHost: {authority}\r\nConnection: close\r\n");
    for l in lines {
        if l.is_empty() {
            break;
        }
        let (name, value) = l.split_once(':').ok_or("bad header")?;
        // Whitespace before the colon (or a line starting with it, an obsolete fold) included (RFC 9112 §5.1), so the
        // upstream can't read a line differently from the gateway.
        if name.is_empty() || !name.bytes().all(is_tchar) {
            return Err("header name isn't a token");
        }
        let name = name.to_ascii_lowercase();
        if name == "content-length" || name == "transfer-encoding" {
            let value = value.trim();
            let framing = if name == "content-length" {
                Body::Length(value.parse().map_err(|_| "bad content-length")?)
            } else if value.eq_ignore_ascii_case("chunked") {
                Body::Chunked(Chunked::Size { n: 0, digits: false, ext: false })
            } else {
                return Err("unsupported transfer-encoding");
            };
            if body.replace(framing).is_some() {
                return Err("conflicting body framing");
            }
            // Dropped: the canonical line written below is what the upstream frames the body by.
            continue;
        }
        if name.starts_with("proxy-") || matches!(name.as_str(), "host" | "connection" | "keep-alive") {
            continue;
        }
        out.push_str(l);
        out.push_str("\r\n");
    }
    match &body {
        Some(Body::Length(n)) => out.push_str(&format!("Content-Length: {n}\r\n")),
        Some(Body::Chunked(_)) => out.push_str("Transfer-Encoding: chunked\r\n"),
        None => {}
    }
    out.push_str("\r\n");
    Ok(Request::Plain { host, port, head: out.into_bytes(), body: body.unwrap_or(Body::Length(0)) })
}

/// Binds the control socket so only its owner can ever reach it: binds inside a fresh 0700
/// directory next to `socket`, chmods it to 0600, then renames it into place (replacing a stale one).
fn bind_private(socket: &Path) -> std::io::Result<UnixListener> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let parent = match socket.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let dir = parent.join(format!(".gateway-bind-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let result = (|| {
        let tmp = dir.join("s");
        let listener = UnixListener::bind(&tmp)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        std::fs::rename(&tmp, socket)?;
        Ok(listener)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Runs the gateway: the proxy on `listen`, the control socket at `socket`.
pub async fn run(listen: SocketAddr, socket: &Path) -> std::io::Result<()> {
    let proxy = TcpListener::bind(listen).await?;
    let control = bind_private(socket)?;
    tracing::info!(%listen, socket = %socket.display(), "trailhead-daemon gateway listening");
    let gw = Gateway::new();
    let p = tokio::spawn(gw.clone().serve_proxy(proxy));
    let c = tokio::spawn(gw.serve_control(control));
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = p => {}
        _ = c => {}
    }
    Ok(())
}

/// Parses a control-socket request. The error is generic on purpose: serde's can quote the
/// input, and the input may hold a credential.
pub fn parse_request(line: &str) -> Result<GatewayRequest, &'static str> {
    serde_json::from_str(line).map_err(|_| "bad request")
}

/// `gateway-ctl`: sends one request to the control socket and returns the response.
pub async fn ctl(socket: &Path, req: &GatewayRequest) -> std::io::Result<GatewayResponse> {
    let stream = UnixStream::connect(socket).await?;
    let (read, mut write) = stream.into_split();
    let mut line = serde_json::to_vec(req).map_err(std::io::Error::other)?;
    line.push(b'\n');
    write.write_all(&line).await?;
    let mut lines = BufReader::new(read).lines();
    let resp = lines
        .next_line()
        .await?
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the gateway closed the socket"))?;
    // Not serde's error: it can quote the input, which could carry a secret if a response ever did.
    serde_json::from_str(&resp)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "bad response from the gateway"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn ctl_does_not_echo_an_unparsable_response() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("gw.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, mut write) = stream.into_split();
            BufReader::new(read).lines().next_line().await.unwrap();
            write.write_all(b"{\"secret\":\"hunter2\"}\n").await.unwrap();
        });
        let req = GatewayRequest::Unregister { name: "a".into() };
        let err = ctl(&socket, &req).await.unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        assert!(!err.to_string().contains("hunter2"), "{err}");
    }

    #[tokio::test]
    async fn control_socket_is_bound_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("gw.sock");
        std::fs::write(&socket, b"stale").unwrap();
        let _l = bind_private(&socket).unwrap();
        let mode = std::fs::metadata(&socket).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    fn list(d: &[&str]) -> Vec<String> {
        d.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn matching() {
        let d = list(&["dns.iroh.link", "*.relay.n0.iroh.link", "Example.COM."]);
        assert!(allows(&d, "dns.iroh.link"));
        assert!(allows(&d, "dns.iroh.link."));
        assert!(allows(&d, "usw1-1.relay.n0.iroh.link."));
        assert!(allows(&d, "a.b.relay.n0.iroh.link"));
        assert!(allows(&d, "example.com"));
        assert!(!allows(&d, "relay.n0.iroh.link"));
        assert!(!allows(&d, "evilrelay.n0.iroh.link"));
        assert!(!allows(&d, "iroh.link"));
        assert!(!allows(&d, ""));
        assert!(!allows(&[], "example.com"));
        assert!(!allows(&list(&["*"]), "example.com"));
    }

    #[test]
    fn parses_heads() {
        assert_eq!(
            parse_head(b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n"),
            Ok(Request::Connect { host: "example.com".into(), port: 443 })
        );
        assert_eq!(
            parse_head(b"CONNECT [::1]:8443 HTTP/1.1\r\n\r\n"),
            Ok(Request::Connect { host: "::1".into(), port: 8443 })
        );
        let Ok(Request::Plain { host, port, head, .. }) = parse_head(
            b"GET http://example.com:8080/a?b=1 HTTP/1.1\r\nProxy-Authorization: x\r\nProxy-Connection: keep-alive\r\nAccept: */*\r\nConnection: keep-alive\r\n\r\n",
        ) else {
            panic!("didn't parse");
        };
        assert_eq!((host.as_str(), port), ("example.com", 8080));
        assert_eq!(
            String::from_utf8(head).unwrap(),
            "GET /a?b=1 HTTP/1.1\r\nHost: example.com:8080\r\nConnection: close\r\nAccept: */*\r\n\r\n"
        );
        let Ok(Request::Plain { head, port, .. }) = parse_head(b"GET http://example.com?q=1 HTTP/1.1\r\n\r\n") else {
            panic!()
        };
        assert_eq!(port, 80);
        assert!(String::from_utf8(head).unwrap().starts_with("GET /?q=1 HTTP/1.1\r\n"));
        // Framing is rewritten from the parsed body, never forwarded as the client wrote it.
        for (raw, framing) in
            [("Content-Length: +5", "Content-Length: 5"), ("transfer-encoding: CHUNKED", "Transfer-Encoding: chunked")]
        {
            let req = format!("POST http://a/ HTTP/1.1\r\nX: y\r\n{raw}\r\n\r\n");
            let Ok(Request::Plain { head, .. }) = parse_head(req.as_bytes()) else { panic!("{raw}") };
            assert_eq!(
                String::from_utf8(head).unwrap(),
                format!("POST / HTTP/1.1\r\nHost: a\r\nConnection: close\r\nX: y\r\n{framing}\r\n\r\n")
            );
        }
        assert!(parse_head(b"GET /relative HTTP/1.1\r\n\r\n").is_err());
        assert!(parse_head(b"nonsense\r\n\r\n").is_err());
        for bad in [
            "GET http://a/ HTTP/1.1\r\nX: a\nContent-Length: 5\r\n\r\n",
            "GET http://a/ HTTP/1.1\r\nX: a\rContent-Length: 5\r\n\r\n",
            "GET http://a/\nX: HTTP/1.1\r\n\r\n",
            "CONNECT a:443\n HTTP/1.1\r\n\r\n",
            "GET http://a/ HTTP/1.1\r\nX: a\0b\r\n\r\n",
            "GET http://a/ HTTP/1.1\r\nX\u{b}: a\r\n\r\n",
            "GET http://a/ HTTP/1.1\r\nX(y): a\r\n\r\n",
            "GET http://a/ HTTP/1.1\r\nX\u{e9}: a\r\n\r\n",
        ] {
            assert!(parse_head(bad.as_bytes()).is_err(), "{bad:?}");
        }
        assert!(parse_head(b"GET http://a/ HTTP/1.1\r\nX-Odd!#$%&'*+-.^_`|~1: a\tb\r\n\r\n").is_ok());
        for bad in ["X-Foo : bar", "X-Foo\t: bar", " X-Foo: bar", "Content-Length : 1", "Host : a"] {
            let req = format!("GET http://a/ HTTP/1.1\r\n{bad}\r\n\r\n");
            assert!(parse_head(req.as_bytes()).is_err(), "{bad}");
        }
    }

    /// A gateway on 127.0.0.1 with one sandbox registered on that address and the given allowlist.
    async fn setup(domains: &[&str]) -> (Arc<Gateway>, SocketAddr) {
        let gw = Gateway::new();
        let listener = TcpListener::bind("0.0.0.0:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(gw.clone().serve_proxy(listener));
        let r = gw
            .handle(GatewayRequest::Register {
                name: "a".into(),
                address: "127.0.0.1".parse().unwrap(),
                labels: Labels::new(),
            })
            .await;
        assert_eq!(r, GatewayResponse::Ok);
        let r =
            gw.handle(GatewayRequest::SetEgress { name: "a".into(), egress: Egress { domains: list(domains) } }).await;
        assert_eq!(r, GatewayResponse::Ok);
        (gw, SocketAddr::from(([127, 0, 0, 1], port)))
    }

    /// An origin that echoes every byte it's sent, and for a plain request, the head it received.
    async fn origin() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    loop {
                        match s.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                if buf.starts_with(b"GET ") {
                                    let body = String::from_utf8_lossy(&buf[..n]).into_owned();
                                    let resp =
                                        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                                    let _ = s.write_all(resp.as_bytes()).await;
                                    break;
                                }
                                if s.write_all(&buf[..n]).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                });
            }
        });
        port
    }

    async fn connect_via(proxy: SocketAddr, target: &str) -> (TcpStream, String) {
        let mut s = TcpStream::connect(proxy).await.unwrap();
        s.write_all(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").as_bytes()).await.unwrap();
        let (head, _) = read_head(&mut s).await.unwrap().unwrap();
        let status = String::from_utf8(head).unwrap().lines().next().unwrap().to_string();
        (s, status)
    }

    #[tokio::test]
    async fn connect_tunnels_to_an_allowed_host() {
        let port = origin().await;
        let (_gw, proxy) = setup(&["127.0.0.1"]).await;
        let (mut s, status) = connect_via(proxy, &format!("127.0.0.1:{port}")).await;
        assert!(status.contains("200"), "{status}");
        s.write_all(b"ping").await.unwrap();
        let mut got = [0u8; 4];
        s.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, b"ping");
    }

    #[tokio::test]
    async fn plain_requests_are_rewritten_and_forwarded() {
        let port = origin().await;
        let (_gw, proxy) = setup(&["127.0.0.1"]).await;
        let mut s = TcpStream::connect(proxy).await.unwrap();
        s.write_all(
            format!("GET http://127.0.0.1:{port}/x?y=1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nProxy-Authorization: secret\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        assert!(out.starts_with("HTTP/1.1 200"), "{out}");
        assert!(out.contains("GET /x?y=1 HTTP/1.1"), "{out}");
        assert!(!out.to_ascii_lowercase().contains("proxy-authorization"), "{out}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_plain_request_body_that_stalls_is_dropped() {
        let port = origin().await;
        let (gw, proxy) = setup(&["127.0.0.1"]).await;
        let mut s = TcpStream::connect(proxy).await.unwrap();
        s.write_all(format!("POST http://127.0.0.1:{port}/ HTTP/1.1\r\nContent-Length: 10\r\n\r\nabc").as_bytes())
            .await
            .unwrap();
        // The client goes quiet with the body unfinished; the proxy closes on it instead of waiting for the lease.
        let mut out = Vec::new();
        tokio::time::timeout(BODY_IDLE_TIMEOUT * 2, s.read_to_end(&mut out)).await.unwrap().ok();
        assert_eq!(gw.state().sandboxes[0].open_tunnels, 0);
    }

    #[test]
    fn body_framing_finds_the_end_of_the_request() {
        let mut b = Body::Length(3);
        assert_eq!(b.feed(b"abcGET /"), Ok(3));
        assert!(b.done());

        let msg = b"4;x=1\r\nwiki\r\n5\r\npedia\r\n0\r\nT: v\r\n\r\n";
        let mut b = Body::Chunked(Chunked::Size { n: 0, digits: false, ext: false });
        let mut both = msg.to_vec();
        both.extend_from_slice(b"GET /next");
        assert_eq!(b.feed(&both), Ok(msg.len()));
        assert!(b.done());

        // Fed a byte at a time, it ends in the same place.
        let mut b = Body::Chunked(Chunked::Size { n: 0, digits: false, ext: false });
        let fed: usize = both.chunks(1).map(|c| b.feed(c).unwrap()).sum();
        assert_eq!(fed, msg.len());

        let mut b = Body::Chunked(Chunked::Size { n: 0, digits: false, ext: false });
        assert!(b.feed(b"zz\r\n").is_err());

        assert!(
            parse_head(b"POST http://a/ HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n").is_err()
        );
    }
    #[tokio::test]
    async fn linger_drains_what_the_client_still_sends() {
        let mut client = std::io::Cursor::new(vec![7u8; 20_000]);
        linger(&mut client).await;
        assert_eq!(client.position(), 20_000);
    }

    #[tokio::test]
    async fn a_pipelined_second_request_never_reaches_the_upstream() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 1024];
            // Reply once the first request's body is in, then read until the gateway half-closes.
            while !got.ends_with(b"hello") {
                let n = s.read(&mut buf).await.unwrap();
                assert!(n > 0);
                got.extend_from_slice(&buf[..n]);
            }
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").await.unwrap();
            loop {
                match s.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => got.extend_from_slice(&buf[..n]),
                }
            }
            got
        });
        let (_gw, proxy) = setup(&["127.0.0.1"]).await;
        let mut s = TcpStream::connect(proxy).await.unwrap();
        s.write_all(
            format!(
                "POST http://127.0.0.1:{port}/a HTTP/1.1\r\nContent-Length: 5\r\n\r\nhelloGET http://127.0.0.1:{port}/b HTTP/1.1\r\nHost: other.example\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        assert!(out.starts_with("HTTP/1.1 200"), "{out}");
        let got = String::from_utf8(seen.await.unwrap()).unwrap();
        assert!(got.starts_with("POST /a HTTP/1.1"), "{got}");
        assert!(got.ends_with("hello"), "{got}");
        assert!(!got.contains("other.example"), "{got}");
    }

    #[tokio::test]
    async fn refuses_hosts_off_the_list_and_unregistered_networks() {
        let port = origin().await;
        let (gw, proxy) = setup(&["example.com"]).await;
        let (_s, status) = connect_via(proxy, &format!("127.0.0.1:{port}")).await;
        assert!(status.contains("403"), "{status}");
        let mut s = TcpStream::connect(proxy).await.unwrap();
        s.write_all(format!("GET http://127.0.0.1:{port}/ HTTP/1.1\r\n\r\n").as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        assert!(out.starts_with("HTTP/1.1 403"), "{out}");

        // Moving the sandbox to another address makes this one an unregistered network.
        gw.handle(GatewayRequest::Register {
            name: "a".into(),
            address: "10.9.9.9".parse().unwrap(),
            labels: Labels::new(),
        })
        .await;
        let (_s, status) = connect_via(proxy, "example.com:443").await;
        assert!(status.contains("403"), "{status}");
        let state = gw.state();
        assert_eq!(state.unregistered_refusals["127.0.0.1"]["example.com"], 1);
        assert_eq!(state.sandboxes[0].refused["127.0.0.1"], 2);
    }

    #[tokio::test]
    async fn counts_unregistered_refusals_per_host() {
        let (gw, proxy) = setup(&["example.com"]).await;
        gw.handle(GatewayRequest::Register {
            name: "a".into(),
            address: "10.9.9.9".parse().unwrap(),
            labels: Labels::new(),
        })
        .await;
        for host in ["example.com:443", "other.example:443", "example.com:443"] {
            let (_s, status) = connect_via(proxy, host).await;
            assert!(status.contains("403"), "{status}");
        }
        let state = gw.state();
        let hosts = &state.unregistered_refusals["127.0.0.1"];
        assert_eq!(hosts.len(), 2, "{hosts:?}");
        assert_eq!(hosts["example.com"], 2);
        assert_eq!(hosts["other.example"], 1);
    }

    #[tokio::test]
    async fn narrowing_closes_tunnels_before_returning() {
        let port = origin().await;
        let (gw, proxy) = setup(&["127.0.0.1", "example.com"]).await;
        let (mut s, status) = connect_via(proxy, &format!("127.0.0.1:{port}")).await;
        assert!(status.contains("200"));
        assert_eq!(gw.state().sandboxes[0].open_tunnels, 1);

        // Still allowed: the tunnel survives.
        gw.handle(GatewayRequest::SetEgress { name: "a".into(), egress: Egress { domains: list(&["127.0.0.1"]) } })
            .await;
        s.write_all(b"hi").await.unwrap();
        let mut got = [0u8; 2];
        s.read_exact(&mut got).await.unwrap();

        gw.handle(GatewayRequest::SetEgress { name: "a".into(), egress: Egress { domains: list(&["example.com"]) } })
            .await;
        assert_eq!(gw.state().sandboxes[0].open_tunnels, 0);
        let mut rest = Vec::new();
        assert_eq!(s.read_to_end(&mut rest).await.unwrap(), 0);
        // And new requests are refused at once.
        let (_s, status) = connect_via(proxy, &format!("127.0.0.1:{port}")).await;
        assert!(status.contains("403"), "{status}");
    }

    #[tokio::test]
    async fn narrowing_does_not_wait_out_a_lingering_plain_request() {
        let port = origin().await;
        let (gw, proxy) = setup(&["127.0.0.1", "example.com"]).await;
        let mut s = TcpStream::connect(proxy).await.unwrap();
        s.write_all(format!("GET http://127.0.0.1:{port}/ HTTP/1.1\r\n\r\n").as_bytes()).await.unwrap();
        // The gateway half-closes after the response; this client keeps its own side open.
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        assert!(out.starts_with("HTTP/1.1 200"), "{out}");
        assert_eq!(gw.state().sandboxes[0].open_tunnels, 1);

        let started = std::time::Instant::now();
        gw.handle(GatewayRequest::SetEgress { name: "a".into(), egress: Egress { domains: list(&["example.com"]) } })
            .await;
        assert!(started.elapsed() < LINGER / 2, "{:?}", started.elapsed());
        assert_eq!(gw.state().sandboxes[0].open_tunnels, 0);
        drop(s);
    }

    #[tokio::test]
    async fn logs_a_refusal_once_per_host() {
        let (gw, _proxy) = setup(&[]).await;
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        for _ in 0..3 {
            assert!(matches!(gw.admit(local, "dns.google."), Verdict::Refused));
        }
        assert!(matches!(gw.admit(local, "one.one.one.one"), Verdict::Refused));
        let refused = &gw.state().sandboxes[0].refused;
        assert_eq!(refused["dns.google"], 3);
        assert_eq!(refused["one.one.one.one"], 1);
    }

    #[tokio::test]
    async fn control_socket_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("gw.sock");
        let gw = Gateway::new();
        tokio::spawn(gw.clone().serve_control(UnixListener::bind(&socket).unwrap()));
        let labels: Labels = [("role".to_string(), "worker".to_string())].into();
        let register = GatewayRequest::Register {
            name: "sb".into(),
            address: "172.20.0.2".parse().unwrap(),
            labels: labels.clone(),
        };
        assert_eq!(ctl(&socket, &register).await.unwrap(), GatewayResponse::Ok);
        let egress = Egress { domains: list(&["github.com"]) };
        let set = GatewayRequest::SetEgress { name: "sb".into(), egress: egress.clone() };
        assert_eq!(ctl(&socket, &set).await.unwrap(), GatewayResponse::Ok);
        let GatewayResponse::State(state) = ctl(&socket, &GatewayRequest::State).await.unwrap() else { panic!() };
        assert_eq!(state.sandboxes.len(), 1);
        assert_eq!(state.sandboxes[0].labels, labels);
        assert_eq!(state.sandboxes[0].egress, egress);
        let missing = GatewayRequest::SetEgress { name: "nope".into(), egress };
        assert!(matches!(ctl(&socket, &missing).await.unwrap(), GatewayResponse::Error { .. }));
        let clash = GatewayRequest::Register {
            name: "other".into(),
            address: "172.20.0.2".parse().unwrap(),
            labels: Labels::new(),
        };
        assert!(matches!(ctl(&socket, &clash).await.unwrap(), GatewayResponse::Error { .. }));
        assert_eq!(ctl(&socket, &GatewayRequest::Unregister { name: "sb".into() }).await.unwrap(), GatewayResponse::Ok);
        let GatewayResponse::State(state) = ctl(&socket, &GatewayRequest::State).await.unwrap() else { panic!() };
        assert!(state.sandboxes.is_empty());
    }

    #[test]
    fn parse_request_errors_do_not_echo_input() {
        let secret = "sk-ant-hunter2-credential";
        let lines = [
            format!(r#"{{"type":"{secret}"}}"#),
            format!(r#"{{"type":"register","name":{{"{secret}":1}}}}"#),
            format!(
                r#"{{"type":"set_connection","provider":"github","id":"a","upstream":"u","auth":"{secret}","credential":["{secret}"]}}"#
            ),
        ];
        for line in lines {
            assert_eq!(parse_request(&line), Err("bad request"), "{line}");
        }
    }

    #[tokio::test]
    async fn control_parse_errors_do_not_echo_input() {
        use tokio::io::AsyncReadExt;
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("gw.sock");
        tokio::spawn(Gateway::new().serve_control(UnixListener::bind(&socket).unwrap()));
        let secret = "sk-ant-hunter2-credential";
        // An unknown variant, an unknown field, and a wrong-typed credential, each carrying the secret.
        let lines = [
            format!(r#"{{"type":"{secret}"}}"#),
            format!(r#"{{"type":"set_connection","provider":"github","id":"a","upstream":"u","{secret}":1}}"#),
            format!(
                r#"{{"type":"set_connection","provider":"github","id":"a","upstream":"u","auth":"{secret}","credential":["{secret}"]}}"#
            ),
        ];
        for line in lines {
            let mut stream = UnixStream::connect(&socket).await.unwrap();
            stream.write_all(format!("{line}\n").as_bytes()).await.unwrap();
            stream.shutdown().await.unwrap();
            let mut out = String::new();
            stream.read_to_string(&mut out).await.unwrap();
            assert!(out.contains("bad request"), "{out}");
            assert!(!out.contains(secret), "{out}");
        }
    }
}
