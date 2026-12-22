use super::*;
use reqwest::blocking::Client;
use std::io::Read;
pub type Series = [Vec<i32>; 3];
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
pub fn score([a, b, c]: &Series) -> i32 {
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
    let [a, b, c] = s;
    let m = med(a).max(med(b));
    if a.is_empty() {
        "Ожидание"
    } else if score(s) < 0 {
        "Есть сбои"
    } else if c.contains(&-1) {
        "Сбои Cloudflare"
    } else if delta(c, true) > 40 {
        "Cloudflare · высокий джиттер"
    } else if med(c) > 200 {
        "Cloudflare · высокая задержка"
    } else if m > 1200 {
        "Медленно"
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
    let mut it = line.split('|').skip(2);
    std::array::from_fn(|_| {
        it.next()
            .unwrap_or("")
            .split(',')
            .take(5)
            .filter_map(|x| x.parse().ok())
            .filter(|x| (-1..=60000).contains(x))
            .collect()
    })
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
        let t = Instant::now();
        let mut r = cl.get(url).send()?;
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
fn cloud(cl: &Client) -> i32 {
    (|| -> Result<i32> {
        let t = Instant::now();
        let r = cl
            .get(format!(
                "https://speed.cloudflare.com/__down?bytes=0&test={}",
                stamp()
            ))
            .timeout(ms(3000))
            .send()?;
        let n = t.elapsed().as_millis();
        ensure!(r.status() == 200 && r.headers().contains_key("cf-ray") && r.bytes()?.is_empty());
        Ok(n.max(1) as i32)
    })()
    .unwrap_or(-1)
}
pub fn measure(name: &str, n: usize, base: i32, step: i32) -> Result<Series> {
    let mut s = Series::default();
    let cl = client()?;
    report(
        base,
        &format!("{} / Соединение с Cloudflare", short(name)),
        "",
    );
    cloud(&cl);
    for i in 0..n {
        cancelled()?;
        report(
            base + i as i32 * step / n as i32,
            &format!(
                "{} / YouTube + Discord + Cloudflare   {} из {n}",
                short(name),
                i + 1
            ),
            &row(name, &s),
        );
        thread::scope(|scope| {
            let cf = scope.spawn(|| cloud(&cl));
            let pic = scope.spawn(|| {
                probe(
                    "https://i.ytimg.com/vi/dQw4w9WgXcQ/default.jpg",
                    200,
                    "jpeg",
                )
            });
            let dc = scope.spawn(|| {
                probe(
                    "https://discord.com/api/v10/gateway",
                    200,
                    "wss://gateway.discord.gg",
                )
            });
            let y = probe("https://www.youtube.com/generate_204", 204, "");
            let p = pic.join().unwrap();
            s[0].push(if p < 0 || y < 0 { -1 } else { p.max(y) });
            s[1].push(dc.join().unwrap());
            s[2].push(cf.join().unwrap());
        });
        thread::sleep(ms(140));
    }
    cancelled()?;
    report(
        base + step,
        &format!(
            "{} · YouTube {} мс · Discord {} мс · Cloudflare {} мс · джиттер {} мс",
            short(name),
            med(&s[0]),
            med(&s[1]),
            med(&s[2]),
            delta(&s[2], true)
        ),
        &row(name, &s),
    );
    Ok(s)
}
#[test]
fn ranking() {
    assert_eq!(score(&parse("ALT|3|142,131,89|203,137,151|71,68,70")), 428);
    let mut s = [vec![150, 160, 170], vec![100; 3], vec![48, 50, 52]];
    assert_eq!(score(&s), 366);
    assert_eq!(s, parse(&row("ALT", &s)));
    s[2][1] = -1;
    assert!(score(&s) > 2000);
    s[1][1] = -1;
    assert_eq!(score(&s), -1);
}
