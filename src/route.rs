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
    fn port(self, offset: usize) -> u16 {
        self.first + (offset % usize::from(self.count)) as u16
    }

    pub fn index(self) -> usize {
        self.slot
    }
    pub fn new(slot: usize, width: usize) -> Result<Self> {
        ensure!(
            (1..=MAX).contains(&width) && slot < width,
            "неверный номер потока"
        );
        let count = PORTS / width.next_power_of_two() as u16;
        Ok(Self {
            slot,
            first: FIRST + slot as u16 * count,
            count,
        })
    }
}
type Sender = http1::SendRequest<Empty<Bytes>>;
pub(super) static RT: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
});
pub struct Route {
    lane: Lane,
    tls: tokio_native_tls::TlsConnector,
    cf: Mutex<Option<Sender>>,
    exhausted: AtomicBool,
}
impl Route {
    pub fn new(lane: Lane) -> Result<Self> {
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

    async fn connect(&self, host: &str) -> Result<Sender> {
        let addr = tokio::net::lookup_host((host, 443))
            .await?
            .find(|a| a.is_ipv4())
            .context("нет IPv4")?;
        // Spread successive workers across the same lane. The surrounding request
        // timeout and cancellation token cover all attempts together.
        let seed = (std::process::id() as usize).wrapping_mul(113) / 4;
        let mut retries = 0;
        let stream = loop {
            let socket = TcpSocket::new_v4()?;
            let offset = NEXT[self.lane.slot].fetch_add(1, Relaxed).wrapping_add(seed);
            if !(0..usize::from(self.lane.count)).any(|n| {
                let port = self.lane.port(offset.wrapping_add(n));
                socket.bind(([0, 0, 0, 0], port).into()).is_ok()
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
                    self.cf.lock().unwrap().take()
                } else {
                    None
                };
                let mut sender = match cached {
                    Some(s) if !s.is_closed() => s,
                    _ => self.connect(host).await?,
                };
                let req = Request::builder()
                    .method(if head { "HEAD" } else { "GET" })
                    .uri(uri.path_and_query().unwrap().as_str())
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
                        if let Some(limit) = prefix {
                            let n = chunk.len().min(limit - bytes.len());
                            bytes.extend_from_slice(&chunk[..n]);
                            if bytes.len() == limit {
                                break;
                            }
                        } else {
                            bytes.extend_from_slice(&chunk);
                        }
                        ensure!(bytes.len() <= 1024 * 1024);
                    }
                }
                if keep {
                    *self.cf.lock().unwrap() = Some(sender);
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
fn port_selection_wraps_inside_each_lane() -> Result<()> {
    for width in [1, 2, 4] {
        for slot in 0..width {
            let lane = Lane::new(slot, width)?;
            let ports = lane.first..lane.first + lane.count;
            for start in [0, 137, usize::MAX - 4] {
                for n in 0..usize::from(lane.count) {
                    assert!(ports.contains(&lane.port(start.wrapping_add(n))));
                }
            }
            assert_eq!(lane.port(lane.count.into()), lane.first);
        }
    }
    Ok(())
}
