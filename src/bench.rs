use super::*;
use reqwest::Client;
use std::sync::atomic::{AtomicUsize, Ordering};
// A request includes connect, TLS and the validated response (or its required prefix).
// Keep diagnostics, downloads and process-start deadlines independent.
pub const PROBE_LIMIT: i32 = 2500;
pub const PROBE_MS: u64 = PROBE_LIMIT as u64;
fn elapsed_ms(start: Instant) -> Result<i32> {
    let elapsed = start.elapsed().as_millis();
    ensure!(elapsed <= PROBE_MS as u128, "истёк лимит проверки");
    Ok(i32::try_from(elapsed)?)
}
enum Probe<'a> {
    Direct(&'a Client, &'a cancel::Token<'a>),
    Isolated(&'a route::Route, &'a cancel::Token<'a>),
}
impl Probe<'_> {
    fn send(
        &self,
        url: &str,
        head: bool,
        prefix: Option<usize>,
    ) -> Result<reqwest::blocking::Response> {
        let (client, token) = match *self {
            Self::Isolated(route, token) => {
                token.check()?;
                return route.send(url, head, PROBE_MS, prefix, token);
            }
            Self::Direct(client, token) => (client, token),
        };
        let request = if head {
            client.head(url)
        } else {
            client.get(url)
        };
        token.run(async {
            let mut r = request.timeout(ms(PROBE_MS)).send().await?;
            let mut body = Vec::new();
            while let Some(part) = r.chunk().await? {
                if let Some(limit) = prefix {
                    let n = part.len().min(limit.saturating_sub(body.len()));
                    body.extend_from_slice(part.get(..n).context("неполный ответ")?);
                    if body.len() == limit {
                        break;
                    }
                } else {
                    ensure!(
                        body.len().saturating_add(part.len()) <= 1024 * 1024,
                        "слишком большой ответ"
                    );
                    body.extend_from_slice(&part);
                }
            }
            // The common validator reads only buffered bytes, never a live socket.
            let mut response = hyper::Response::builder().status(r.status()).body(body)?;
            *response.headers_mut() = std::mem::take(r.headers_mut());
            Ok(response.into())
        })
    }
}

use std::io::Read;
pub type Series = [Vec<i32>; 12];
mod stats;
pub use stats::{LaneStats, ProfileStats};

pub fn med(v: &[i32]) -> i32 {
    LaneStats::new(v).median
}
#[cfg(test)]
pub fn delta(v: &[i32], jitter: bool) -> i32 {
    LaneStats::new(v).variation(jitter)
}
#[cfg(test)]
pub fn p95(v: &[i32]) -> i32 {
    LaneStats::new(v).p95
}
pub fn grade(s: &Series) -> &'static str {
    ProfileStats::new(s).grade()
}
#[cfg(test)]
pub fn score(s: &Series) -> i32 {
    ProfileStats::new(s).score
}
#[cfg(test)]
pub fn quality(s: &Series) -> i32 {
    ProfileStats::new(s).quality()
}
pub fn row(alt: &str, s: &Series) -> String {
    use std::fmt::Write;
    let mut out = format!("{}|{}", short(alt), s[0].len());
    for lane in s {
        out.push('|');
        for (i, value) in lane.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            // Formatting integers directly into a String is infallible.
            let _ = write!(out, "{value}");
        }
    }
    out
}
pub fn parse(line: &str) -> Series {
    let mut it = line.split('|').skip(1);
    let Some(n @ 1..=20) = it.next().and_then(|v| v.parse::<usize>().ok()) else {
        return Series::default();
    };
    let mut out = Series::default();
    for (i, dst) in out.iter_mut().enumerate() {
        let text = it.next().unwrap_or_default();
        if !text.is_empty() {
            for field in text.split(',') {
                let Ok(value @ -1..=60000) = field.parse::<i32>() else {
                    return Series::default();
                };
                if dst.len() == n {
                    return Series::default();
                }
                dst.push(value);
            }
        }
        if i < 3 && dst.len() != n {
            return Series::default();
        }
    }
    if it.next().is_some() {
        return Series::default();
    }
    out
}
fn client() -> Result<Client> {
    Ok(Client::builder()
        .no_proxy()
        .user_agent("happy-zapret/2")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(ms(PROBE_MS))
        .build()?)
}
fn probe(url: &str, status: u16, marker: &str) -> i32 {
    (|| -> Result<i32> {
        let cl = client()?;
        Ok(request(
            &Probe::Direct(&cl, &cancel::USER),
            url,
            status,
            marker,
        ))
    })()
    .unwrap_or(-1)
}
fn valid_discord_gateway(data: &[u8]) -> bool {
    let Ok(body) = serde_json::from_slice::<serde_json::Value>(data) else {
        return false;
    };
    matches!(
        body.get("url").and_then(serde_json::Value::as_str),
        Some("wss://gateway.discord.gg" | "wss://gateway.discord.gg/")
    )
}

#[test]
fn gateway_requires_an_exact_json_url() {
    for body in [
        r#"{"url":"wss://gateway.discord.gg"}"#,
        r#"{"url":"wss://gateway.discord.gg/","extra":1}"#,
    ] {
        assert!(valid_discord_gateway(body.as_bytes()));
    }
    for body in [
        r#"{"error":"wss://gateway.discord.gg"}"#,
        r#"{"url":"wss://gateway.discord.gg.example"}"#,
        r#"{"url":"wss://gateway.discord.gg"} extra"#,
        "<html>wss://gateway.discord.gg</html>",
    ] {
        assert!(!valid_discord_gateway(body.as_bytes()));
    }
}

fn request(cl: &Probe, url: &str, status: u16, marker: &str) -> i32 {
    (|| -> Result<i32> {
        let t = Instant::now();
        let mut r = cl.send(url, false, (marker == "jpeg").then_some(2))?;
        ensure!(r.status() == status);
        if marker == "jpeg" {
            let mut b = [0; 2];
            r.read_exact(&mut b)?;
            ensure!(b == [255, 216])
        } else if marker == "wss://gateway.discord.gg" {
            ensure!(valid_discord_gateway(&r.bytes()?));
        } else if !marker.is_empty() {
            ensure!(r.text()?.contains(marker))
        }
        elapsed_ms(t)
    })()
    .unwrap_or(-1)
}
pub fn online() -> bool {
    probe(
        "https://www.msftconnecttest.com/connecttest.txt",
        200,
        "Microsoft Connect Test",
    ) >= 0
        || probe("https://www.google.com/generate_204", 204, "") >= 0
}
fn cloud(cl: &Probe) -> i32 {
    (|| -> Result<i32> {
        let t = Instant::now();
        let r = cl.send(
            &format!(
                "https://speed.cloudflare.com/__down?bytes=0&test={}",
                stamp()
            ),
            false,
            None,
        )?;
        ensure!(r.status() == 200 && r.headers().contains_key("cf-ray") && r.bytes()?.is_empty());
        Ok(elapsed_ms(t)?.max(1))
    })()
    .unwrap_or(-1)
}
pub const NAMES: [&str; 12] = [
    "YouTube",
    "Discord API",
    "Cloudflare",
    "Googlevideo",
    "Discord CDN",
    "Discord Gateway",
    "Discord Updates",
    "youtu.be",
    "Google",
    "Gstatic",
    "Cloudflare Web",
    "Cloudflare CDN",
];
const EXTRA: [&str; 9] = [
    "https://redirector.googlevideo.com/report_mapping",
    "https://cdn.discordapp.com/embed/avatars/0.png",
    "https://gateway.discord.gg/",
    "https://updates.discord.com/",
    "https://youtu.be/",
    "https://www.google.com/generate_204",
    "https://www.gstatic.com/generate_204",
    "https://www.cloudflare.com/cdn-cgi/trace",
    "https://cdnjs.cloudflare.com/",
];
pub fn stability(s: &Series) -> String {
    let all = s.iter().map(Vec::len).sum::<usize>();
    if all == 0 {
        return "—".into();
    }
    let good = s.iter().flatten().filter(|n| **n >= 0).count();
    format!("{:.1}%", good as f64 * 100. / all as f64)
}
fn extra(cl: &Probe, i: usize) -> i32 {
    (|| -> Result<i32> {
        let t = Instant::now();
        let prefix = match i {
            0 => Some(16),
            1 => Some(8),
            7 => Some(3),
            _ => None,
        };
        let mut r = cl.send(
            EXTRA.get(i).context("нет адреса проверки")?,
            prefix.is_none(),
            prefix,
        )?;
        let code = r.status().as_u16();
        match i {
            0 => {
                ensure!(
                    code == 200
                        && r.headers()
                            .get("content-type")
                            .and_then(|v| v.to_str().ok())
                            .and_then(|v| v.split(';').next())
                            .is_some_and(|v| v.trim().eq_ignore_ascii_case("text/plain"))
                );
                r.read_exact(&mut [0; 16])?
            }
            1 => {
                let mut b = [0; 8];
                r.read_exact(&mut b)?;
                ensure!(code == 200 && b == *b"\x89PNG\r\n\x1a\n")
            }
            2 => ensure!((200..300).contains(&code) || code == 404),
            3 => ensure!((200..400).contains(&code) || code == 404),
            7 => {
                let mut b = [0; 3];
                r.read_exact(&mut b)?;
                ensure!(code == 200 && &b == b"fl=")
            }
            5 | 6 => ensure!(code == 204),
            _ => ensure!((200..400).contains(&code)),
        }
        elapsed_ms(t)
    })()
    .unwrap_or(-1)
}
fn endpoint(cl: &Probe, i: usize) -> i32 {
    match i {
        0 => request(cl, "https://www.youtube.com/generate_204", 204, ""),
        1 => request(
            cl,
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/default.jpg",
            200,
            "jpeg",
        ),
        2 => request(
            cl,
            "https://discord.com/api/v10/gateway",
            200,
            "wss://gateway.discord.gg",
        ),
        _ => unreachable!(),
    }
}

// Use a local cancellation scope for sibling requests. A worker panic or
// failure to create a thread is an infrastructure error, not a bad reading.
fn spawn_probe<'scope, 'env: 'scope, T: Send + 'scope>(
    scope: &'scope thread::Scope<'scope, 'env>,
    token: &'scope cancel::Token,
    probe: impl FnOnce() -> T + Send + 'scope,
) -> Result<thread::ScopedJoinHandle<'scope, Result<T>>> {
    let task = thread::Builder::new().spawn_scoped(scope, move || {
        cancel::worker(|| Ok(probe())).inspect_err(|_| {
            token.stop();
        })
    });
    Ok(task.inspect_err(|_| {
        token.stop();
    })?)
}

fn join_probe<T>(task: thread::ScopedJoinHandle<'_, Result<T>>) -> Result<T> {
    task.join()
        .map_err(|_| anyhow::anyhow!("ошибка потока диагностики"))?
}

// Seven wire endpoints form six displayed services. A repeat reuses the
// healthy readings from this tick and only contacts failing services.
fn retry_mask(mask: u8) -> impl Iterator<Item = usize> {
    (0..7usize).filter(move |&i| mask & (1 << i.saturating_sub(1)) != 0)
}
fn retry_selected(
    first: &Series,
    mask: u8,
    probe: impl Fn(usize, &cancel::Token) -> i32 + Sync,
) -> Result<Series> {
    ensure!(
        first[..6].iter().all(|v| v.len() == 1),
        "неполный замер мониторинга"
    );
    let mut result = first.clone();
    let token = &cancel::USER.child();
    thread::scope(|scope| -> Result<()> {
        let probe = &probe;
        let mut handles = Vec::with_capacity(7);
        for i in retry_mask(mask) {
            handles.push((i, spawn_probe(scope, token, move || probe(i, token))?));
        }
        for (i, h) in handles {
            let v = join_probe(h)?;
            let slot = result
                .get_mut(i.saturating_sub(1))
                .and_then(|values| values.first_mut())
                .context("нет результата сервиса")?;
            *slot = if i == 1 {
                if *slot < 0 || v < 0 {
                    -1
                } else {
                    (*slot).max(v)
                }
            } else {
                v
            };
        }
        Ok(())
    })?;
    cancelled()?;
    Ok(result)
}
pub(super) fn retry_faults(first: &Series, mask: u8) -> Result<Series> {
    cancelled()?;
    let cl = client()?;
    retry_selected(first, mask, |i, token| {
        let probe = Probe::Direct(&cl, token);
        match i {
            0..=2 => endpoint(&probe, i),
            3 if cloud(&probe) < 0 => -1,
            3 => cloud(&probe),
            _ => extra(&probe, i.saturating_sub(4)),
        }
    })
}

#[derive(Clone, Copy)]
pub(super) enum ProbePlan {
    // Diagnostic readings and the current profile need every sample, even after errors.
    Reading(usize),
    // A failed candidate cannot win. Stop only at a complete round boundary.
    Candidate(usize),
}
impl ProbePlan {
    fn layout(self) -> (usize, usize, bool) {
        let n = match self {
            Self::Reading(n) | Self::Candidate(n) => n,
        };
        // Include Googlevideo, Discord CDN and Gateway on both paths. Only the
        // full final needs the six secondary diagnostic endpoints.
        (
            n,
            if n == 10 { EXTRA.len() } else { 3 },
            matches!(self, Self::Candidate(_)),
        )
    }
}
pub fn measure(name: &str, n: usize, base: i32, step: i32) -> Result<Series> {
    routed_with(name, ProbePlan::Reading(n), base, step, None, &cancel::USER)
}

fn sample_lane(
    n: usize,
    lane: usize,
    cut: bool,
    (limit, token): (&AtomicUsize, &cancel::Token),
    tx: std::sync::mpsc::Sender<(usize, i32)>,
    pause: Duration,
    mut probe: impl FnMut() -> i32,
) {
    for j in 0..n {
        if token.check().is_err() || j >= limit.load(Ordering::Acquire) {
            break;
        }
        let value = probe();
        if token.check().is_err() {
            break;
        }
        let done = j.saturating_add(1);
        if cut && value < 0 {
            // A faster lane may already be ahead. Keep the failing sample
            // and at least two rounds, then discard unpaired values.
            limit.fetch_min(done.max(2), Ordering::AcqRel);
        }
        if tx.send((lane, value)).is_err() || done >= limit.load(Ordering::Acquire) {
            break;
        }
        if done < n && token.wait(pause).is_err() {
            break;
        }
    }
}

pub(super) fn routed_with(
    name: &str,
    plan: ProbePlan,
    base: i32,
    step: i32,
    route: Option<&route::Route>,
    token: &cancel::Token,
) -> Result<Series> {
    token.check()?;
    let token = &token.child();
    let (n, count, cut) = plan.layout();
    ensure!((1..=20).contains(&n), "неверное число серий");
    let mut s: Series = std::array::from_fn(|i| Vec::with_capacity(if i < 3 { n } else { 0 }));
    // Isolated probes already own their transport and connection pool.
    let (fresh, pooled);
    let (cold, cf) = if let Some(route) = route {
        (Probe::Isolated(route, token), Probe::Isolated(route, token))
    } else {
        fresh = Client::builder()
            .no_proxy()
            .user_agent("happy-zapret/2")
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(0)
            .timeout(ms(PROBE_MS))
            .build()?;
        pooled = client()?;
        (Probe::Direct(&fresh, token), Probe::Direct(&pooled, token))
    };
    if base >= 0 {
        report(base, &format!("{} · проверка сервисов", short(name)), "");
    }
    let limit = AtomicUsize::new(n);
    thread::scope(|scope| -> Result<()> {
        let mut extras = Vec::with_capacity(count);
        for i in 0..count {
            let c = &cold;
            let limit = &limit;
            extras.push(spawn_probe(scope, token, move || {
                let v = extra(c, i);
                if cut && i < 3 && v < 0 {
                    limit.fetch_min(2, Ordering::AcqRel);
                }
                v
            })?);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let mut tasks = Vec::with_capacity(4);
        for lane in 0..4 {
            let limit = &limit;
            let tx = tx.clone();
            let cl = &cold;
            let cf = &cf;
            tasks.push(spawn_probe(scope, token, move || {
                // Warm the reusable Cloudflare connection once. A failed
                // warm-up counts as a failure, never an invisible free retry.
                let mut failed_warmup = lane == 3 && cloud(cf) < 0;
                sample_lane(
                    n,
                    lane,
                    cut,
                    (limit, token),
                    tx,
                    ms(if lane == 3 { 125 } else { 25 }),
                    || match lane {
                        0..=2 => endpoint(cl, lane),
                        _ if std::mem::take(&mut failed_warmup) => -1,
                        _ => cloud(cf),
                    },
                );
            })?);
        }
        drop(tx);
        let mut lanes: [Vec<i32>; 4] = std::array::from_fn(|_| Vec::with_capacity(n));
        for (i, value) in rx {
            lanes
                .get_mut(i)
                .context("неизвестный канал проверки")?
                .push(value.max(-1));
            let j = s[0].len();
            if let [Some(a), Some(b), Some(discord), Some(cloudflare)] =
                lanes.each_ref().map(|lane| lane.get(j).copied())
            {
                s[0].push(if a < 0 || b < 0 { -1 } else { a.max(b) });
                s[1].push(discord);
                s[2].push(cloudflare);
                if base < 0 {
                    continue;
                }
                report(
                    base.saturating_add(i32::try_from(j)?.saturating_mul(step) / i32::try_from(n)?),
                    &format!(
                        "{} · {} · {} из {}",
                        short(name),
                        if n == 10 {
                            "Финал"
                        } else {
                            "Проверка"
                        },
                        j.saturating_add(1),
                        n
                    ),
                    &row(name, &s),
                );
            }
        }
        for task in tasks {
            join_probe(task)?;
        }
        for (values, t) in s[3..].iter_mut().zip(extras) {
            values.push(join_probe(t)?.max(-1))
        }
        token.check()?;
        // An auxiliary request can fail after several complete rounds.
        // Preserve observed data; only failed candidates may be shorter.
        ensure!(
            s[0].len() == n
                || (cut
                    && s[0].len() >= limit.load(Ordering::Acquire)
                    && !ProfileStats::new(&s).critical_ok()),
            "Неполный замер"
        );
        Ok(())
    })?;
    token.check()?;
    if base >= 0 {
        let [yt, discord, cf] = ProfileStats::new(&s).lanes;
        report(
            base.saturating_add(step),
            &format!(
                "{} · YouTube {} мс · Discord {} мс · Cloudflare {} мс · джиттер {} мс · успех {}",
                short(name),
                yt.median,
                discord.median,
                cf.median,
                cf.jitter,
                stability(&s)
            ),
            &row(name, &s),
        );
    }
    if let Some(r) = route {
        r.valid()?;
    }
    Ok(s)
}
#[cfg(test)]
fn accept_local(listener: &std::net::TcpListener) -> Result<std::net::TcpStream> {
    listener.set_nonblocking(true)?;
    let start = Instant::now();
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && start.elapsed() < ms(2500) => {
                thread::sleep(ms(5))
            }
            Err(e) => return Err(e.into()),
        }
    };
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(ms(2500)))?;
    ensure!(stream.read(&mut [0; 1024])? > 0);
    Ok(stream)
}
#[test]
fn loopback_preserves_status_headers_and_prefix_validation() -> Result<()> {
    use std::net::TcpListener;
    let cl = client()?;
    let http = Probe::Direct(&cl, &cancel::USER);
    for (data, prefix, status) in [
        (
            &b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nX-Check: ok\r\n\r\nbody"[..],
            None,
            200,
        ),
        (
            &b"HTTP/1.1 200 OK\r\nContent-Length: 50000\r\nX-Check: ok\r\n\r\n\xff\xd8"[..],
            Some(2),
            200,
        ),
        (
            &b"HTTP/1.1 302 Found\r\nLocation: /other\r\nContent-Length: 0\r\nX-Check: ok\r\n\r\n"
                [..],
            None,
            302,
        ),
    ] {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let url = format!("http://{}/", listener.local_addr()?);
        thread::scope(|scope| -> Result<()> {
            let server = scope.spawn(|| -> Result<()> {
                let mut stream = accept_local(&listener)?;

                stream.write_all(data)?;
                Ok(())
            });
            let response = http.send(&url, false, prefix)?;
            assert_eq!(response.status().as_u16(), status);
            assert_eq!(response.headers()["x-check"], "ok");
            let expected = if prefix.is_some() {
                &b"\xff\xd8"[..]
            } else if status == 302 {
                &b""[..]
            } else {
                &b"body"[..]
            };
            assert_eq!(response.bytes()?.as_ref(), expected);
            server.join().unwrap()
        })?;
    }
    Ok(())
}
#[test]
fn cancelling_an_incomplete_http_body_does_not_wait_for_socket_timeout() -> Result<()> {
    use std::net::TcpListener;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}/", listener.local_addr()?);
    let token = cancel::USER.child();
    let cl = client()?;
    thread::scope(|scope| -> Result<()> {
        let task = scope.spawn(|| Probe::Direct(&cl, &token).send(&url, false, None));
        let mut connection = accept_local(&listener)?;

        connection.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 32\r\n\r\npartial")?;
        thread::sleep(ms(50));
        let stop = Instant::now();
        token.stop();
        assert!(task.join().unwrap().unwrap_err().is::<cancel::Cancelled>());
        assert!(stop.elapsed() < ms(1000));
        Ok(())
    })
}
#[test]
fn history_row_keeps_empty_columns_and_failed_readings() {
    let text = "ALT11|2|17,12|-1,333|20,31|3|||7||4|||-1";
    let samples = parse(text);
    assert_eq!(samples[11], [-1]);
    assert_eq!(row("general (ALT11)", &samples), text);
    assert_eq!(row("general", &Series::default()), "GENERAL|0||||||||||||");
}
#[test]
fn tails() {
    let mut s = parse("ALT|10|1,1,1,1,1,1,1,1,1,401|1,1,1,1,1,1,1,1,1,1|2,2,2,2,2,2,2,2,2,2");
    assert_eq!(p95(&s[0]), 401);
    assert_eq!(score(&s), 106);
    s[3].push(-1);
    assert_eq!(score(&s), 1306);
    assert_eq!(stability(&s), "96.8%");
    assert_eq!(s, parse(&row("ALT", &s)));
}
#[test]
#[ignore]
fn speed_lab() -> Result<()> {
    let p = Profile::load()?;
    let pid = active(&p.root)?.context("Missing profile")?;
    ensure!(title(pid).ends_with(&p.alt));
    let n = env::var("HZ_N")?.parse::<usize>()?;
    let t = Instant::now();
    let s = measure(&p.alt, n, 4, 42)?;
    let elapsed = t.elapsed().as_millis();
    ensure!(active(&p.root)? == Some(pid));
    println!(
        "HZ|{}|{}|{}|{}|{}",
        VERSION,
        pid,
        elapsed,
        row(&p.alt, &s),
        score(&s)
    );
    Ok(())
}
#[test]
fn ranking() {
    assert_eq!(
        grade(&parse("ALT|3|599,599,599|600,600,600|100,100,100")),
        "Медленный HTTPS"
    );
    assert_eq!(
        grade(&parse("ALT|3|599,599,599|599,599,599|100,100,100")),
        "Нормально"
    );
    assert_eq!(score(&parse("ALT|3|142,131,89|203,137,151|71,68,70")), 443);
    let mut s = parse("ALT|3|150,160,170|100,100,100|48,50,52");
    assert_eq!(score(&s), 368);
    assert_eq!(s, parse(&row("ALT", &s)));
    s[2][1] = -1;
    assert!(score(&s) > 2000);
    s[1][1] = -1;
    assert_eq!(score(&s), -1);
}

#[test]
fn rating_scale() {
    let mut a = Series::default();
    assert_eq!(quality(&a), -1);
    for v in &mut a[..3] {
        *v = vec![0; 3];
    }
    assert_eq!(quality(&a), 100);
    a[1] = vec![500; 3];
    let good = quality(&a);
    a[2] = vec![500; 3];
    assert!(quality(&a) < good);
    a[0][0] = -1;
    assert_eq!(quality(&a), 0);
}
#[test]
fn candidate_cuts_only_at_complete_rounds_and_readings_never_cut() {
    for n in [2, 3, 5, 10] {
        for lane in 0..4 {
            for fail in 0..n {
                for cut in [false, true] {
                    let limit = AtomicUsize::new(n);
                    let (tx, rx) = std::sync::mpsc::channel();
                    let mut j = 0;
                    sample_lane(
                        n,
                        lane,
                        cut,
                        (&limit, &cancel::USER),
                        tx,
                        Duration::ZERO,
                        || {
                            let value = if j == fail { -1 } else { 30 };
                            j += 1;
                            value
                        },
                    );
                    let done = if cut { (fail + 1).max(2) } else { n };
                    assert_eq!(rx.iter().count(), done);
                    assert_eq!(limit.into_inner(), done);
                }
            }
        }
    }
}
#[test]
fn early_stop_keeps_two_complete_rounds() {
    let limit = AtomicUsize::new(3);
    let (tx, rx) = std::sync::mpsc::channel();
    for lane in 0..4 {
        sample_lane(
            3,
            lane,
            true,
            (&limit, &cancel::USER),
            tx.clone(),
            Duration::ZERO,
            || if lane == 1 { -1 } else { 120 },
        );
    }
    drop(tx);
    let mut counts = [0; 4];
    for (lane, _) in rx {
        counts[lane] += 1;
    }
    assert_eq!(counts, [3, 2, 2, 2]);
}
#[test]
fn pool_eligibility() {
    let mut s = parse("ALT|3|100,110,120|100,111,113|80,90,90|-1");
    assert!(score(&s) >= 0);
    s[1][1] = -1;
    assert!(score(&s) < 0);
}

#[test]
fn response_above_the_old_limit_still_completes() -> Result<()> {
    let cl = client()?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}/", listener.local_addr()?);
    thread::scope(|scope| -> Result<()> {
        let probe = scope.spawn(|| request(&Probe::Direct(&cl, &cancel::USER), &url, 200, "test"));
        let mut stream = accept_local(&listener)?;
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nte")?;
        thread::sleep(ms(1800));
        stream.write_all(b"st")?;
        let elapsed = probe.join().unwrap();
        println!("delayed response: {elapsed}ms");
        assert!((1750..=PROBE_MS as i32).contains(&elapsed));
        Ok(())
    })
}

#[test]
fn timeout_includes_a_stalled_body() -> Result<()> {
    let cl = client()?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("http://{}/", listener.local_addr()?);
    thread::scope(|scope| -> Result<()> {
        let t = Instant::now();
        let probe = scope.spawn(|| request(&Probe::Direct(&cl, &cancel::USER), &url, 200, "test"));
        let mut stream = accept_local(&listener)?;
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nte")?;
        assert_eq!(probe.join().unwrap(), -1);
        let elapsed = t.elapsed().as_millis();
        println!("stalled body: {elapsed}ms");
        let budget = u128::from(PROBE_MS);
        assert!((budget - 100..budget + 600).contains(&elapsed));
        Ok(())
    })
}

#[test]
fn request_counts_and_limits() {
    fn count(plan: ProbePlan) -> usize {
        let (n, extras, _) = plan.layout();
        4 * n + 1 + extras
    }
    use ProbePlan::*;
    let trigger = count(Reading(1)) + retry_mask(2).count();
    let search =
        trigger + count(Reading(3)) + count(Candidate(3)) + count(Reading(2)) + count(Candidate(2));
    let accept = count(Reading(5)) * 2 + count(Candidate(5));
    let quick = count(Reading(3)) + count(Candidate(3)) + count(Reading(5));
    assert_eq!(quick, 56);
    assert_eq!(PROBE_MS, 2500);
    assert_eq!(count(Candidate(3)), 16);
    assert_eq!(count(Candidate(10)), 50);
    assert_eq!(search, 65);
    assert_eq!(accept, 72);
    println!("budget ms={PROBE_MS}, pulse={}, first match (single lane)={search}, manual accept={accept}",count(Reading(1)));
}
#[test]
#[ignore = "read only HTTPS on the existing connection"]
fn live_current_test() -> Result<()> {
    for n in [1, 3, 5] {
        let start = Instant::now();
        let data = measure("current", n, -1, 0)?;
        println!(
            "LIVE|{}|{}|{}",
            VERSION,
            start.elapsed().as_millis(),
            row("current", &data)
        );
    }
    Ok(())
}

#[test]
fn retry_contacts_only_affected_services_in_every_combination() -> Result<()> {
    for mask in 0..64 {
        let first = parse("A|1|100|100|100|100|100|100");
        let calls = [const { AtomicUsize::new(0) }; 7];
        let result = retry_selected(&first, mask, |i, _| {
            calls[i].fetch_add(1, Ordering::Relaxed);
            200 + i as i32
        })?;
        for i in 0..7 {
            let bit = [0, 0, 1, 2, 3, 4, 5][i];
            assert_eq!(
                calls[i].load(Ordering::Relaxed),
                usize::from(mask & (1 << bit) != 0)
            );
        }
        for (i, values) in result.iter().enumerate().take(6) {
            assert_eq!(
                values[0],
                if mask & (1 << i) == 0 {
                    100
                } else {
                    201 + i as i32
                }
            );
        }
    }
    for i in [0, 1] {
        let first = parse("A|1|-1|110|70|110|120|110");
        assert_eq!(
            retry_selected(&first, 1, |j, _| if j == i { -1 } else { 20 })?[0],
            [-1]
        );
    }
    Ok(())
}

#[test]
fn retry_worker_panics_are_never_counted_as_endpoint_failures() -> Result<()> {
    let first = parse("ALT|1|10|10|10|10|10|10");
    let gate = std::sync::Barrier::new(3);
    let stopped = std::sync::atomic::AtomicBool::new(false);
    let error = retry_selected(&first, 3, |i, token| {
        gate.wait();
        if i != 0 {
            panic!("simulated worker failure");
        }
        stopped.store(token.wait(ms(3000)).is_err(), Ordering::Release);
        -1
    })
    .unwrap_err();
    assert!(error.to_string().contains("ошибка потока проверки"));
    assert!(stopped.into_inner());
    cancel::USER.check()
}

#[cfg(test)]
pub(super) fn failed_reading(lane: usize) -> Series {
    let (n, _, cut) = ProbePlan::Reading(3).layout();
    let limit = AtomicUsize::new(n);
    let (tx, rx) = std::sync::mpsc::channel();
    sample_lane(
        n,
        lane,
        cut,
        (&limit, &cancel::USER),
        tx,
        Duration::ZERO,
        || -1,
    );
    let mut reading = parse("A|3|120,120,120|100,100,100|60,60,60|130|150|190");
    let failures: Vec<_> = rx.iter().map(|(_, v)| v).collect();
    for series in &mut reading[..3] {
        series.truncate(failures.len());
    }
    reading[usize::from(lane == 2)] = failures;
    reading
}
