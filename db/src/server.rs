//! The HTTP accept loop. `axum::serve` keeps every connection open for as
//! long as the client likes: before v0.1.8 an idle or half-sent
//! connection — even an unauthenticated one from anywhere on the LAN —
//! stayed open forever, and there was no cap on how many could be open.
//! This loop adds, per connection:
//!
//! - a header timeout: a request's headers must arrive in full within it
//!   (counted from accept, or from the first byte of a later request);
//! - an idle timeout: with no request in progress and no bytes either way
//!   for this long, a keep-alive connection is closed;
//! - TCP keepalive (`SO_KEEPALIVE`), so a peer that vanished (phone left the
//!   Wi-Fi) is noticed even on a connection waiting on a long request;
//! - a cap on open connections. At the cap, a connection that never sent the
//!   password makes room (`Registry`); only when there is none is the new
//!   one closed as soon as accepted.
//!
//! A request in progress, including a response still streaming (a
//! longpoll with heartbeat, a continuous feed), is never cut by either
//! timeout; per-request limits are in `crate::limits`.

use axum::body::Body;
use axum::body::Bytes;
use http_body::Frame;
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use std::collections::HashMap;
use std::convert::Infallible;
use std::future::Future;
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tower::Service;

#[derive(Clone, Copy, Debug)]
pub struct ConnectionLimits {
    pub header_timeout: Duration,
    pub idle_timeout: Duration,
    pub max_connections: usize,
}

/// The open connections. Anyone on the network can open one, so a place
/// held without the password is only lent: it goes to a newcomer when the
/// server is at its cap. A connection that has sent the
/// password once is never closed for another.
#[derive(Default)]
pub struct Registry {
    next_id: AtomicU64,
    open: Mutex<HashMap<u64, Arc<Conn>>>,
}

/// One connection, also given to each of its requests as an extension.
pub struct Conn {
    pub peer: IpAddr,
    trusted: AtomicBool,
    /// The device its last request was signed by.
    device: Mutex<Option<String>>,
    close: tokio::sync::Notify,
}

impl Conn {
    pub fn new(peer: IpAddr) -> Self {
        // An IPv4 client on a dual-stack socket is the same device.
        Self { peer: peer.to_canonical(), trusted: AtomicBool::new(false), device: Mutex::default(), close: tokio::sync::Notify::new() }
    }

    /// A request on it carried the password, or a device's signature.
    pub fn trust(&self, device: Option<&str>) {
        self.trusted.store(true, Ordering::Release);
        *self.device.lock().unwrap_or_else(PoisonError::into_inner) = device.map(String::from);
    }

    fn is_device(&self, id: &str) -> bool {
        self.device.lock().unwrap_or_else(PoisonError::into_inner).as_deref() == Some(id)
    }
}

/// The request's target as it arrived: signatures cover it, and layers may
/// rewrite the one in the request (a trailing slash).
#[derive(Clone)]
pub struct Target(pub String);

/// One connection's place, given back on drop.
struct Place {
    registry: Arc<Registry>,
    id: u64,
    conn: Arc<Conn>,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.registry.open.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.id);
    }
}

impl Registry {
    /// A place for a connection from `ip`; None when all are in use by
    /// connections that sent the password.
    fn take(self: &Arc<Self>, ip: IpAddr, max: usize) -> Option<Place> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if open.len() >= max {
            // The oldest from the address holding the most of them, so a flood
            // pushes out its own, not a device that has just connected.
            let mut lent: HashMap<IpAddr, (usize, u64)> = HashMap::new();
            for (id, e) in open.iter().filter(|(_, e)| !e.trusted.load(Ordering::Acquire)) {
                let of = lent.entry(e.peer).or_insert((0, *id));
                *of = (of.0 + 1, of.1.min(*id));
            }
            let (_, id) = lent.into_values().max_by_key(|(n, id)| (*n, std::cmp::Reverse(*id)))?;
            open.remove(&id)?.close.notify_one();
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let conn = Arc::new(Conn::new(ip));
        open.insert(id, conn.clone());
        Some(Place { registry: self.clone(), id, conn })
    }

    pub fn is_connected(&self, device: &str) -> bool {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).values().any(|c| c.is_device(device))
    }

    /// Closes a device's connections, requests in progress included.
    pub fn close_device(&self, device: &str) {
        for conn in self.open.lock().unwrap_or_else(PoisonError::into_inner).values().filter(|c| c.is_device(device)) {
            conn.close.notify_one();
        }
    }
}

/// Activity of one connection, shared by its IO wrapper, its service
/// wrapper and its watcher. Times are milliseconds since `epoch`.
struct ConnState {
    epoch: Instant,
    in_flight: AtomicUsize,
    last_activity: AtomicU64,
    /// When the current request's headers started (0: not waiting for one).
    headers_since: AtomicU64,
}

impl ConnState {
    fn new() -> Self {
        // `headers_since` starts at accept: a new connection must send a
        // request within the header timeout. 1, not 0, since 0 means none.
        Self { epoch: Instant::now(), in_flight: AtomicUsize::new(0), last_activity: AtomicU64::new(1), headers_since: AtomicU64::new(1) }
    }

    fn now(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX - 1) + 1
    }

    fn on_read(&self) {
        let now = self.now();
        self.last_activity.store(now, Ordering::Relaxed);
        if self.in_flight.load(Ordering::Acquire) == 0 {
            let _ = self.headers_since.compare_exchange(0, now, Ordering::AcqRel, Ordering::Relaxed);
        }
    }

    fn on_write(&self) {
        self.last_activity.store(self.now(), Ordering::Relaxed);
    }

    fn request_started(&self) {
        self.in_flight.fetch_add(1, Ordering::AcqRel);
        self.headers_since.store(0, Ordering::Release);
    }

    fn request_finished(&self) {
        self.last_activity.store(self.now(), Ordering::Relaxed);
        self.in_flight.fetch_sub(1, Ordering::AcqRel);
    }

    /// Why this connection should be closed now, if it should.
    fn expired(&self, limits: &ConnectionLimits) -> Option<&'static str> {
        if self.in_flight.load(Ordering::Acquire) > 0 {
            return None;
        }
        let now = self.now();
        let since = |t: u64| Duration::from_millis(now.saturating_sub(t));
        match self.headers_since.load(Ordering::Acquire) {
            0 if since(self.last_activity.load(Ordering::Relaxed)) > limits.idle_timeout => Some("idle"),
            0 => None,
            started if since(started) > limits.header_timeout => Some("headers not received in time"),
            _ => None,
        }
    }
}

/// The socket, recording every byte that moves.
struct TrackedIo {
    inner: TcpStream,
    state: Arc<ConnState>,
}

impl AsyncRead for TrackedIo {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let polled = Pin::new(&mut self.inner).poll_read(cx, buf);
        if matches!(polled, Poll::Ready(Ok(()))) && buf.filled().len() > before {
            self.state.on_read();
        }
        polled
    }
}

impl AsyncWrite for TrackedIo {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        let polled = Pin::new(&mut self.inner).poll_write(cx, data);
        if matches!(polled, Poll::Ready(Ok(n)) if n > 0) {
            self.state.on_write();
        }
        polled
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// Counts a request as in progress until its response body is finished
/// (or dropped): a streaming response is still a request in progress.
struct InFlight(Arc<ConnState>);

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.request_finished();
    }
}

struct TrackedBody {
    inner: Body,
    _in_flight: InFlight,
}

impl http_body::Body for TrackedBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        Pin::new(&mut self.inner).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.inner.size_hint()
    }
}

/// Turns on TCP keepalive: probes after 60 s of silence, so a connection
/// whose peer vanished is dropped by the OS instead of lingering.
fn set_keepalive(stream: &TcpStream) -> io::Result<()> {
    let keepalive = socket2::TcpKeepalive::new().with_time(Duration::from_secs(60));
    #[cfg(any(windows, target_os = "linux", target_os = "macos", target_os = "android"))]
    let keepalive = keepalive.with_interval(Duration::from_secs(10));
    socket2::SockRef::from(stream).set_tcp_keepalive(&keepalive)
}

/// Serves `app` on `listener` until `shutdown` resolves, then lets open
/// connections finish their current request (the caller bounds how long).
pub async fn serve<S>(listener: TcpListener, app: S, registry: Arc<Registry>, limits: ConnectionLimits, shutdown: impl Future<Output = ()>) -> io::Result<()>
where
    S: Service<axum::extract::Request, Response = axum::response::Response, Error = Infallible> + Clone + Send + 'static,
    S::Future: Send,
{
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    tokio::pin!(shutdown);
    loop {
        let (stream, peer) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(e) => {
                    // Per-connection errors (reset before accept, too many
                    // open files): log and keep serving.
                    tracing::warn!("accept failed: {e}");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            },
            () = &mut shutdown => break,
        };
        let Some(place) = registry.take(peer.ip(), limits.max_connections) else {
            tracing::warn!("refused a connection from {peer}: NYXDB_MAX_CONNECTIONS ({}) are open, all authenticated", limits.max_connections);
            drop(stream);
            continue;
        };
        let _ = stream.set_nodelay(true);
        if let Err(e) = set_keepalive(&stream) {
            tracing::warn!("can't enable TCP keepalive for {peer}: {e}");
        }
        let app = app.clone();
        let mut stop = stop_rx.clone();
        tokio::spawn(async move {
            let of = place.conn.clone();
            let state = Arc::new(ConnState::new());
            let io = TokioIo::new(TrackedIo { inner: stream, state: state.clone() });
            let svc_state = state.clone();
            let service = hyper::service::service_fn(move |mut request: hyper::Request<Incoming>| {
                svc_state.request_started();
                let target = Target(request.uri().path_and_query().map_or_else(String::new, ToString::to_string));
                request.extensions_mut().insert(target);
                request.extensions_mut().insert(of.clone());
                let in_flight = InFlight(svc_state.clone());
                let mut app = app.clone();
                async move {
                    let response = app.call(request.map(Body::new)).await?;
                    Ok::<_, Infallible>(response.map(|inner| TrackedBody { inner, _in_flight: in_flight }))
                }
            });
            let conn = hyper::server::conn::http1::Builder::new().keep_alive(true).serve_connection(io, service);
            tokio::pin!(conn);
            let mut tick = tokio::time::interval(Duration::from_millis(500));
            loop {
                tokio::select! {
                    result = conn.as_mut() => {
                        if let Err(e) = result {
                            tracing::debug!("connection from {peer} ended: {e}");
                        }
                        break;
                    }
                    _ = tick.tick() => {
                        if let Some(reason) = state.expired(&limits) {
                            tracing::debug!("closing connection from {peer}: {reason}");
                            break; // dropping `conn` closes the socket
                        }
                    }
                    () = place.conn.close.notified() => {
                        tracing::debug!("closing connection from {peer}: its place was needed, or its device was removed");
                        break;
                    }
                    _ = stop.changed() => conn.as_mut().graceful_shutdown(),
                }
            }
        });
    }
    let _ = stop_tx.send(true);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_without_the_password_makes_room_and_one_with_it_never_does() {
        let registry = Arc::new(Registry::default());
        let ip = |n: u8| IpAddr::from([10, 0, 0, n]);
        let count = |n: u8| registry.open.lock().unwrap().values().filter(|c| c.peer == ip(n)).count();
        let total = || registry.open.lock().unwrap().len();

        let flood: Vec<_> = (0..10).map(|_| registry.take(ip(1), 6).unwrap()).collect();
        assert_eq!(count(1), 6, "one address can fill an empty server");
        let phone = registry.take(ip(2), 6).unwrap();
        phone.conn.trust(None);
        // Just connected, password still on its way: outlives a flood from
        // two addresses that hold more each.
        let pc = registry.take(ip(3), 6).unwrap();
        let more: Vec<_> = (0..50).map(|i| registry.take(ip(if i % 2 == 0 { 1 } else { 4 }), 6).unwrap()).collect();
        assert_eq!((count(2), count(3)), (1, 1));
        assert_eq!(total(), 6);

        for e in registry.open.lock().unwrap().values() {
            e.trust(None);
        }
        assert!(registry.take(ip(5), 6).is_none(), "all authenticated: only now is a newcomer refused");

        drop(flood);
        assert_eq!((count(2), count(3)), (1, 1), "an evicted place given back late frees no one else's");
        drop((phone, pc, more));
        assert_eq!(total(), 0);
    }

    #[tokio::test]
    async fn accepted_sockets_get_tcp_keepalive() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let client = tokio::spawn(async move { TcpStream::connect(addr).await.unwrap() });
        let (stream, _) = listener.accept().await.unwrap();
        assert!(!socket2::SockRef::from(&stream).keepalive().unwrap());
        set_keepalive(&stream).unwrap();
        assert!(socket2::SockRef::from(&stream).keepalive().unwrap(), "SO_KEEPALIVE is set");
        drop(client.await.unwrap());
    }

    #[test]
    fn only_an_idle_connection_with_nothing_in_flight_expires() {
        let limits = ConnectionLimits { header_timeout: Duration::from_millis(50), idle_timeout: Duration::from_millis(100), max_connections: 1 };
        let state = ConnState::new();
        assert_eq!(state.expired(&limits), None);
        std::thread::sleep(Duration::from_millis(70));
        assert_eq!(state.expired(&limits), Some("headers not received in time"), "nothing sent since accept");

        state.request_started();
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(state.expired(&limits), None, "a request in progress is never cut");
        state.request_finished();
        assert_eq!(state.expired(&limits), None);
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(state.expired(&limits), Some("idle"));

        state.on_read(); // the next request's first bytes
        assert_eq!(state.expired(&limits), None);
        std::thread::sleep(Duration::from_millis(70));
        assert_eq!(state.expired(&limits), Some("headers not received in time"));
    }
}
