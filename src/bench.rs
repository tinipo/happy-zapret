use super::*;
use reqwest::Client;
use std::sync::atomic::{AtomicBool, Ordering};
struct Probe<'a>(&'a Client, Option<&'a route::Route>, &'a cancel::Token);
impl Probe<'_> {
    fn send(
        &self,
        url: &str,
        head: bool,
        timeout: u64,
        prefix: Option<usize>,
    ) -> Result<reqwest::blocking::Response> {
        self.2.check()?;
        if let Some(r) = self.1 {
            return r.send(url, head, timeout, prefix, self.2);
        }
        let request = if head {
            self.0.head(url)
        } else {
            self.0.get(url)
        };
        self.2.run(async {
            let mut r = request.timeout(ms(timeout)).send().await?;
            let mut body = Vec::new();
            while let Some(part) = r.chunk().await? {
                if let Some(limit) = prefix {
                    body.extend_from_slice(&part[..part.len().min(limit - body.len())]);
                    if body.len() == limit {
                        break;
                    }
                } else {
                    ensure!(
                        body.len() + part.len() <= 1024 * 1024,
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
pub fn med(v: &[i32]) -> i32 {
    let mut a: Vec<_> = v.iter().copied().filter(|n| *n >= 0).collect();
    a.sort();
    let n = a.len();
    if n == 0 {
        -1
    } else {
        (a[n / 2] + a[(n - 1) / 2]) / 2
    }
}
pub fn delta(v: &[i32], j: bool) -> i32 {
    let mut d = Vec::new();
    for (i, &n) in v.iter().enumerate() {
        if n >= 0 {
            for &m in &v[i + 1..] {
                if m >= 0 {
                    d.push((m - n).abs())
                }
                if j {
                    break;
                }
            }
        }
    }
    if d.is_empty() {
        -1
    } else if j {
        (d.iter().sum::<i32>() as f64 / d.len() as f64).round_ties_even() as i32
    } else {
        *d.iter().max().unwrap()
    }
}
fn primary(s: &Series) -> i32 {
    let (a, b, c) = (&s[0], &s[1], &s[2]);
    if a.is_empty()
        || b.len() != a.len()
        || c.len() != a.len()
        || a.contains(&-1)
        || b.contains(&-1)
    {
        return -1;
    }
    let bad = c.iter().filter(|&&n| n < 0).count();
    med(a)
        + med(b)
        + if bad == c.len() {
            12000
        } else {
            2 * med(c) + 3 * delta(c, true).max(0) + 6000 * bad as i32 / c.len() as i32
        }
}
pub fn grade(s: &Series) -> &'static str {
    let (a, b, c) = (&s[0], &s[1], &s[2]);
    let m = med(a).max(med(b));
    if a.is_empty() {
        "Ожидание"
    } else if score(s) < 0 {
        "Есть сбои"
    } else if s[3..].iter().any(|v| v.contains(&-1)) {
        "Сбои сервисов"
    } else if c.contains(&-1) {
        "Сбои Cloudflare"
    } else if delta(c, true) > 40 {
        "Cloudflare · высокий джиттер"
    } else if med(c) > 200 {
        "Cloudflare · высокая задержка"
    } else if m >= 600 {
        "Медленный HTTPS"
    } else if delta(a, false).max(delta(b, false)) > 500 {
        "Большой разброс"
    } else if m <= 400 {
        "Быстро"
    } else {
        "Нормально"
    }
}
pub fn row(alt: &str, s: &Series) -> String {
    format!(
        "{}|{}|{}",
        short(alt),
        s[0].len(),
        s.iter()
            .map(|v| v.iter().map(i32::to_string).collect::<Vec<_>>().join(","))
            .collect::<Vec<_>>()
            .join("|")
    )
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
    out
}
fn client() -> Result<Client> {
    Ok(Client::builder()
        .no_proxy()
        .user_agent("happy-zapret/2")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(ms(5500))
        .build()?)
}
fn probe(url: &str, status: u16, marker: &str) -> i32 {
    (|| -> Result<i32> {
        let cl = client()?;
        Ok(request(
            &Probe(&cl, None, &cancel::USER),
            url,
            status,
            marker,
            5500,
        ))
    })()
    .unwrap_or(-1)
}
fn request(cl: &Probe, url: &str, status: u16, marker: &str, timeout: u64) -> i32 {
    (|| -> Result<i32> {
        let t = Instant::now();
        let mut r = cl.send(url, false, timeout, (marker == "jpeg").then_some(2))?;
        ensure!(r.status() == status);
        if marker == "jpeg" {
            let mut b = [0; 2];
            r.read_exact(&mut b)?;
            ensure!(b == [255, 216])
        } else if !marker.is_empty() {
            ensure!(r.text()?.contains(marker))
        }
        Ok(t.elapsed().as_millis() as i32)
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
            3000,
            None,
        )?;
        let n = t.elapsed().as_millis();
        ensure!(r.status() == 200 && r.headers().contains_key("cf-ray") && r.bytes()?.is_empty());
        Ok(n.max(1) as i32)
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
pub fn p95(a: &[i32]) -> i32 {
    let mut v: Vec<_> = a.iter().copied().filter(|x| *x >= 0).collect();
    v.sort_unstable();
    if v.is_empty() {
        -1
    } else {
        v[(v.len() * 95).div_ceil(100) - 1]
    }
}
pub fn stability(s: &Series) -> String {
    let all = s.iter().map(Vec::len).sum::<usize>();
    if all == 0 {
        return "—".into();
    }
    let good = s.iter().flatten().filter(|n| **n >= 0).count();
    format!("{:.1}%", good as f64 * 100. / all as f64)
}
pub fn score(s: &Series) -> i32 {
    let base = primary(s);
    if base < 0 {
        return -1;
    }
    let mut penalty = 0;
    for (i, v) in s.iter().enumerate().skip(3) {
        if v.contains(&-1) {
            penalty += if i <= 4 { 1200 } else { 250 }
        }
    }
    // Identical samples are graded identically at every stage. Cloudflare
    // jitter already accounts for spikes, so only charge its excess tail once.
    let tail = |i: usize| (p95(&s[i]) - med(&s[i])).max(0);
    penalty += (tail(0) + tail(1) + (tail(2) - 12 * delta(&s[2], true).max(0)).max(0)) / 4;

    base + penalty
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
        let mut r = cl.send(EXTRA[i], prefix.is_none(), 3000, prefix)?;
        let code = r.status().as_u16();
        match i {
            0 => {
                ensure!(
                    code == 200
                        && r.headers()
                            .get("content-type")
                            .is_some_and(|v| v.as_bytes().starts_with(b"text/plain"))
                );
                r.read_exact(&mut [0; 16])?
            }
            1 => {
                let mut b = [0; 8];
                r.read_exact(&mut b)?;
                ensure!(code == 200 && b == *b"\x89PNG\r\n\x1a\n")
            }
            2 | 3 => ensure!((200..400).contains(&code) || code == 404),
            7 => {
                let mut b = [0; 512];
                r.read_exact(&mut b[..3])?;
                ensure!(code == 200 && &b[..3] == b"fl=")
            }
            5 | 6 => ensure!(code == 204),
            _ => ensure!((200..400).contains(&code)),
        }
        Ok(t.elapsed().as_millis() as i32)
    })()
    .unwrap_or(-1)
}
pub fn measure(name: &str, n: usize, base: i32, step: i32) -> Result<Series> {
    measure_with_retry(name, n, base, step, 5500)
}

// Never shorten the first attempt or any sample that could still qualify.
pub fn retry_budget(history: &[i32]) -> u64 {
    if history.len() < 3 {
        5500
    } else {
        (med(history) as u64 * 4).clamp(2500, 5500)
    }
}
// Only the mandatory YouTube endpoints and Discord can reject a profile.
// Each lane owns its own failure history. Never wait for another lane to vote:
// even on cancellation, the receiver can drain the channel and exit.
fn sample_lane(
    n: usize,
    lane: usize,
    retry: u64,
    (early, token): (&AtomicBool, &cancel::Token),
    tx: std::sync::mpsc::Sender<(usize, i32)>,
    online: impl Fn() -> bool,
    mut probe: impl FnMut(u64) -> i32,
) {
    let mandatory_scan = n == 3 && lane < 3;
    let mut first_failed = false;
    for j in 0..n {
        if token.check().is_err() || (j == 2 && early.load(Ordering::Relaxed)) {
            break;
        }
        let retrying = mandatory_scan && j == 1 && first_failed;
        let value = probe(if retrying { retry } else { 5500 });
        if token.check().is_err() {
            break;
        }
        if j == 0 {
            first_failed = value < 0;
        }
        let reject = retrying && value < 0 && online();
        if reject {
            early.store(true, Ordering::Relaxed);
        }
        if tx.send((lane, value)).is_err() || reject {
            break;
        }
        if j + 1 < n && token.wait(ms(if lane == 3 { 125 } else { 25 })).is_err() {
            break;
        }
    }
}

pub fn measure_with_retry(
    name: &str,
    n: usize,
    base: i32,
    step: i32,
    retry: u64,
) -> Result<Series> {
    routed(name, n, base, step, retry, None)
}
pub fn routed(
    name: &str,
    n: usize,
    base: i32,
    step: i32,
    retry: u64,
    route: Option<&route::Route>,
) -> Result<Series> {
    routed_with(name, n, base, step, retry, route, &cancel::USER)
}
pub(super) fn routed_with(
    name: &str,
    n: usize,
    base: i32,
    step: i32,
    retry: u64,
    route: Option<&route::Route>,
    token: &cancel::Token,
) -> Result<Series> {
    token.check()?;
    let report = |p: i32, m: &str, r: &str| {
        if base >= 0 {
            super::report(p, m, r)
        }
    };
    let mut s = Series::default();
    let cold = Client::builder()
        .no_proxy()
        .user_agent("happy-zapret/2")
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(0)
        .timeout(ms(5500))
        .build()?;
    let cf = client()?;
    let cold = Probe(&cold, route, token);
    let cf = Probe(&cf, route, token);
    report(base, &format!("{} · проверка сервисов", short(name)), "");
    let count = match n {
        1 => 0,
        5 => 2,
        _ => EXTRA.len(),
    };
    // Fast lanes may already have a third sample. Only complete rounds are recorded.
    let early = AtomicBool::new(false);
    thread::scope(|scope| -> Result<()> {
        let mut extras = vec![];
        for i in 0..count {
            let c = &cold;
            extras.push(scope.spawn(move || extra(c, i)))
        }
        let (tx, rx) = std::sync::mpsc::channel();
        for lane in 0..4 {
            let early = &early;
            let tx = tx.clone();
            let cl = &cold;
            let cf = &cf;
            scope.spawn(move || {
                if lane == 3 {
                    cloud(cf);
                }
                sample_lane(
                    n,
                    lane,
                    retry,
                    (early, token),
                    tx,
                    || token.check().is_ok() && network_available(),
                    |timeout| match lane {
                        0 => request(cl, "https://www.youtube.com/generate_204", 204, "", timeout),
                        1 => request(
                            cl,
                            "https://i.ytimg.com/vi/dQw4w9WgXcQ/default.jpg",
                            200,
                            "jpeg",
                            timeout,
                        ),
                        2 => request(
                            cl,
                            "https://discord.com/api/v10/gateway",
                            200,
                            "wss://gateway.discord.gg",
                            timeout,
                        ),
                        _ => cloud(cf),
                    },
                );
            });
        }
        drop(tx);
        let mut lanes: [Vec<i32>; 4] = Default::default();
        for (i, value) in rx {
            lanes[i].push(value.max(-1));
            let j = s[0].len();
            if lanes.iter().all(|v| v.len() > j) {
                let (a, b) = (lanes[0][j], lanes[1][j]);
                s[0].push(if a < 0 || b < 0 { -1 } else { a.max(b) });
                s[1].push(lanes[2][j]);
                s[2].push(lanes[3][j]);
                report(
                    base + j as i32 * step / n as i32,
                    &format!(
                        "{} · {} · {} из {}",
                        short(name),
                        if n == 10 {
                            "Финал"
                        } else {
                            "Проверка"
                        },
                        j + 1,
                        if early.load(Ordering::Relaxed) { 2 } else { n }
                    ),
                    &row(name, &s),
                );
            }
        }
        token.check()?;
        ensure!(
            s[0].len() == if early.load(Ordering::Relaxed) { 2 } else { n },
            "Неполный замер"
        );
        for (i, t) in extras.into_iter().enumerate() {
            let v = t.join().unwrap_or(-1);
            s[i + 3].push(v.max(-1))
        }
        Ok(())
    })?;
    token.check()?;
    report(
        base + step,
        &format!(
            "{} · YouTube {} мс · Discord {} мс · Cloudflare {} мс · джиттер {} мс · успех {}",
            short(name),
            med(&s[0]),
            med(&s[1]),
            med(&s[2]),
            delta(&s[2], true),
            stability(&s)
        ),
        &row(name, &s),
    );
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
    let http = Probe(&cl, None, &cancel::USER);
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
            let response = http.send(&url, false, 3000, prefix)?;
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
        let task = scope.spawn(|| Probe(&cl, None, &token).send(&url, false, 5500, None));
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

/// Map the existing cost monotonically to points, keeping selection and tie-breaking unchanged.
pub fn quality(s: &Series) -> i32 {
    let cost = score(s);
    if s[0].is_empty() {
        -1
    } else if cost < 0 {
        0
    } else {
        (500000.0 / (5000.0 + cost as f64)).round() as i32
    }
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
fn adaptive_limits() {
    assert_eq!(retry_budget(&[1, 2]), 5500);
    assert_eq!(retry_budget(&[500, 600, 700]), 2500);
    assert_eq!(retry_budget(&[1000, 800, 4000]), 4000);
    assert_eq!(retry_budget(&[2000, 3000, 4000]), 5500);
}

#[test]
fn mandatory_lane_rejection() {
    let run = |n, lane, retry, online, values: &[i32]| {
        let early = AtomicBool::new(false);
        let (tx, rx) = std::sync::mpsc::channel();
        let mut timeouts = vec![];
        sample_lane(
            n,
            lane,
            retry,
            (&early, &cancel::USER),
            tx,
            || online,
            |timeout| {
                let value = values[timeouts.len()];
                timeouts.push(timeout);
                value
            },
        );
        assert_eq!(rx.iter().count(), timeouts.len());
        assert_eq!(early.load(Ordering::Relaxed), timeouts.len() < n);
        timeouts
    };
    for lane in 0..3 {
        for retry in [2500, 5500] {
            assert_eq!(run(3, lane, retry, true, &[-1, -1]), [5500, retry]);
        }
    }
    assert_eq!(run(3, 0, 2500, true, &[-1, 120, 110]), [5500, 2500, 5500]);
    assert_eq!(run(3, 1, 2500, true, &[120, -1, 110]), [5500; 3]);
    assert_eq!(run(3, 2, 2500, false, &[-1; 3]), [5500, 2500, 5500]);
    assert_eq!(run(3, 3, 2500, true, &[-1; 3]), [5500; 3]);
    for n in [1, 5, 10] {
        assert_eq!(run(n, 2, 2500, true, &[-1; 10]), vec![5500; n]);
    }
}

#[test]
fn early_stop_keeps_two_complete_rounds() {
    let early = AtomicBool::new(false);
    let (tx, rx) = std::sync::mpsc::channel();
    // A fast endpoint completes three probes before another fails twice.
    for lane in 0..4 {
        sample_lane(
            3,
            lane,
            2500,
            (&early, &cancel::USER),
            tx.clone(),
            || true,
            |_| {
                if lane == 1 {
                    -1
                } else {
                    120
                }
            },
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
