//! IPv4 HTTPS for the isolated workers. A bind failure must never fall
//! through to the default route, even on a retry.
use super::*;
use http_body_util::{BodyExt, Empty};
use hyper::{body::Bytes, client::conn::http1, Request, Uri};
use hyper_util::rt::TokioIo;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use tokio::net::TcpSocket;

pub const FIRST: u16 = 41000;
pub const PORTS: u16 = 2000;
pub const MAX: usize = 4;
const MAX_PORT_RETRIES: usize = 12;
static NEXT: [AtomicUsize; MAX] = [const { AtomicUsize::new(0) }; MAX];
#[derive(Clone, Copy)]
pub struct Lane {
    slot: usize,
    pub first: u16,
    pub count: u16,
}
impl Lane {
    pub(super) fn last(self) -> Result<u16> {
        let last = self
            .count
            .checked_sub(1)
            .and_then(|n| self.first.checked_add(n))
            .context("неверный диапазон тестовых портов")?;
        ensure!(
            self.first >= FIRST && last < FIRST + PORTS,
            "порт вне тестового диапазона"
        );
        Ok(last)
    }

    fn port(self, offset: usize) -> Option<u16> {
        let n = offset.checked_rem(usize::from(self.count))?;
        self.first.checked_add(u16::try_from(n).ok()?)
    }

    pub fn index(self) -> usize {
        self.slot
    }
    pub fn new(slot: usize, width: usize) -> Result<Self> {
        ensure!(
            (1..=MAX).contains(&width) && slot < width,
            "неверный номер потока"
        );
        let count = PORTS / u16::try_from(width.next_power_of_two())?;
        let first = u16::try_from(slot)?
            .checked_mul(count)
            .and_then(|n| FIRST.checked_add(n))
            .context("неверное начало диапазона тестовых портов")?;
        let lane = Self { slot, first, count };
        lane.last()?;
        Ok(lane)
    }
}
type Sender = http1::SendRequest<Empty<Bytes>>;
pub(super) fn runtime() -> Result<&'static tokio::runtime::Runtime> {
    static RT: LazyLock<std::io::Result<tokio::runtime::Runtime>> = LazyLock::new(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
    });
    RT.as_ref()
        .map_err(|e| anyhow::anyhow!("Не удалось запустить сетевые задачи: {e}"))
}
pub struct Route {
    lane: Lane,
    tls: tokio_native_tls::TlsConnector,
    cf: Mutex<Option<Sender>>,
    exhausted: AtomicBool,
}
impl Route {
    pub fn new(lane: Lane) -> Result<Self> {
        lane.last()?;
        Ok(Self {
            lane,
            tls: native_tls::TlsConnector::new()?.into(),
            cf: Mutex::new(None),
            exhausted: AtomicBool::new(false),
        })
    }
    pub fn valid(&self) -> Result<()> {
        ensure!(
            !self.exhausted.load(Relaxed),
            "нет свободных тестовых портов"
        );
        Ok(())
    }
    // Windows can report WSAEADDRINUSE on connect even after a successful bind.
    // If the local conflict persists, discard the probe without penalizing a profile.
    fn retry_port(&self, error: &std::io::Error, retries: usize) -> bool {
        if error.raw_os_error() != Some(10048) {
            return false;
        }
        if retries < MAX_PORT_RETRIES {
            return true;
        }
        self.exhausted.store(true, Relaxed);
        false
    }

    async fn open_socket(&self, addr: std::net::SocketAddr) -> Result<tokio::net::TcpStream> {
        // Spread successive workers across the same lane. The surrounding request
        // timeout and cancellation token cover all attempts together.
        let seed = (std::process::id() as usize).wrapping_mul(113) / 4;
        let next = NEXT.get(self.lane.slot).context("неверный номер потока")?;
        let mut retries = 0;
        let stream = loop {
            let socket = TcpSocket::new_v4()?;
            let offset = next.fetch_add(1, Relaxed).wrapping_add(seed);
            if !(0..usize::from(self.lane.count)).any(|n| {
                self.lane
                    .port(offset.wrapping_add(n))
                    .is_some_and(|port| socket.bind(([0, 0, 0, 0], port).into()).is_ok())
            }) {
                self.exhausted.store(true, Relaxed);
                bail!("нет портов")
            }
            match socket.connect(addr).await {
                Ok(stream) => break stream,
                Err(e) if self.retry_port(&e, retries) => retries += 1,
                Err(e) => return Err(e.into()),
            }
        };
        stream.set_nodelay(true)?;
        Ok(stream)
    }

    async fn connect(&self, host: &str) -> Result<Sender> {
        let addr = tokio::net::lookup_host((host, 443))
            .await?
            .find(|a| a.is_ipv4())
            .context("нет IPv4")?;
        let stream = self.open_socket(addr).await?;
        let tls = self.tls.connect(host, stream).await?;
        let (sender, connection) = http1::handshake(TokioIo::new(tls)).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok(sender)
    }
    pub fn send(
        &self,
        url: &str,
        head: bool,
        timeout: u64,
        prefix: Option<usize>,
        token: &cancel::Token,
    ) -> Result<reqwest::blocking::Response> {
        let uri = url.parse::<Uri>()?;
        let host = uri.host().context("host")?;
        let keep = host == "speed.cloudflare.com" && prefix.is_none();
        let response = token.run(async {
            tokio::time::timeout(ms(timeout), async {
                let cached = if keep {
                    self.cf
                        .lock()
                        .map_err(|_| anyhow::anyhow!("ошибка кэша соединения"))?
                        .take()
                } else {
                    None
                };
                let mut sender = match cached {
                    Some(s) if !s.is_closed() => s,
                    _ => self.connect(host).await?,
                };
                let req = Request::builder()
                    .method(if head { "HEAD" } else { "GET" })
                    .uri(uri.path_and_query().context("нет пути запроса")?.as_str())
                    .header("host", host)
                    .header("user-agent", "happy-zapret/2")
                    .header("accept", "*/*")
                    .body(Empty::new())?;
                let (parts, mut body) = sender.send_request(req).await?.into_parts();
                let mut bytes = Vec::new();
                while let Some(frame) = body.frame().await {
                    if let Ok(chunk) = frame?.into_data() {
                        // The native probe reads only the signature of images
                        // and the required prefix of a few diagnostic responses.
                        let keep = prefix.map_or(chunk.len(), |limit| {
                            limit.saturating_sub(bytes.len()).min(chunk.len())
                        });
                        ensure!(
                            bytes.len().saturating_add(keep) <= 1024 * 1024,
                            "слишком большой ответ"
                        );
                        bytes.extend_from_slice(chunk.get(..keep).context("неполный ответ")?);
                        if prefix == Some(bytes.len()) {
                            break;
                        }
                    }
                }
                if keep {
                    *self
                        .cf
                        .lock()
                        .map_err(|_| anyhow::anyhow!("ошибка кэша соединения"))? = Some(sender);
                }
                Ok::<_, anyhow::Error>(hyper::Response::from_parts(parts, bytes))
            })
            .await?
        })?;
        Ok(response.into())
    }
}

#[test]
fn local_port_conflicts_are_bounded_and_invalidate_the_probe() -> Result<()> {
    let route = Route::new(Lane::new(1, 2)?)?;
    let conflict = std::io::Error::from_raw_os_error(10048);
    assert!(!route.retry_port(&std::io::Error::from_raw_os_error(10060), 0));
    for i in 0..MAX_PORT_RETRIES {
        assert!(route.retry_port(&conflict, i));
        route.valid()?;
    }
    assert!(!route.retry_port(&conflict, MAX_PORT_RETRIES));
    assert!(route.valid().is_err());
    Ok(())
}

#[test]
fn malformed_ranges_never_select_a_port() -> Result<()> {
    let mut lane = Lane::new(0, 1)?;
    lane.count = 0;
    assert!(lane.port(0).is_none());
    assert!(lane.last().is_err());
    lane.count = 2;
    lane.first = u16::MAX;
    assert!(lane.port(1).is_none());
    assert!(lane.last().is_err());
    assert!(Lane::new(0, 0).is_err());
    assert!(Lane::new(usize::MAX, usize::MAX).is_err());
    Ok(())
}

#[test]
fn port_selection_wraps_inside_each_lane() -> Result<()> {
    for width in 1..=MAX {
        for slot in 0..width {
            let lane = Lane::new(slot, width)?;
            let ports = lane.first..lane.first + lane.count;
            for start in [0, 137, usize::MAX - 4] {
                for n in 0..usize::from(lane.count) {
                    assert!(lane
                        .port(start.wrapping_add(n))
                        .is_some_and(|p| ports.contains(&p)));
                }
            }
            assert_eq!(lane.port(lane.count.into()), Some(lane.first));
        }
    }
    Ok(())
}

#[test]
fn windows_concurrent_sockets_stay_in_their_own_lanes() -> Result<()> {
    use std::net::{Ipv4Addr, TcpListener};
    use std::sync::Barrier;
    for width in [1, 2, 4] {
        let start = Barrier::new(width);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let mut server = Vec::new();
        let mut clients = Vec::new();
        thread::scope(|scope| -> Result<()> {
            let workers = (0..width)
                .map(|i| {
                    let start = &start;
                    scope.spawn(move || -> Result<Vec<u16>> {
                        let lane = Lane::new(i, width)?;
                        let route = Route::new(lane)?;
                        let mut ports = Vec::new();
                        start.wait();
                        for _ in 0..48 {
                            let socket = runtime()?.block_on(async {
                                tokio::time::timeout(ms(3000), route.open_socket(addr)).await
                            })??;
                            let port = socket.local_addr()?.port();
                            ensure!((lane.first..lane.first + lane.count).contains(&port));
                            ports.push(port);
                            // A per-lane marker is checked from the remote side too.
                            let mut native = socket.into_std()?;
                            native.set_nonblocking(false)?;
                            native.write_all(&[i as u8])?;
                        }
                        route.valid()?;
                        Ok(ports)
                    })
                })
                .collect::<Vec<_>>();
            let started = Instant::now();
            while server.len() < 48 * width {
                match listener.accept() {
                    Ok((mut stream, peer)) => {
                        stream.set_nonblocking(false)?;
                        stream.set_read_timeout(Some(ms(2500)))?;
                        let mut b = [0];
                        std::io::Read::read_exact(&mut stream, &mut b)?;
                        let lane = Lane::new(usize::from(b[0]), width)?;
                        ensure!((lane.first..lane.first + lane.count).contains(&peer.port()));
                        server.push(peer.port());
                    }
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && started.elapsed() < ms(8000) =>
                    {
                        thread::sleep(ms(1))
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            for w in workers {
                clients.extend(
                    w.join()
                        .map_err(|_| anyhow::anyhow!("loopback worker failed"))??,
                );
            }
            Ok(())
        })?;
        clients.sort_unstable();
        server.sort_unstable();
        assert_eq!(clients, server);
        println!(
            "TCP x{width}: {} loopback connections verified by both ends",
            server.len()
        );
    }
    Ok(())
}
