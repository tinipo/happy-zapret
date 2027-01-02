use super::*;
pub const HOSTS: [(&str, &str); 6] = [
    ("YouTube", "https://www.youtube.com/generate_204"),
    ("Discord", "https://discord.com/api/v10/gateway"),
    ("Googlevideo", "https://redirector.googlevideo.com/"),
    (
        "Discord CDN",
        "https://cdn.discordapp.com/embed/avatars/0.png",
    ),
    ("Cloudflare", "https://www.cloudflare.com/"),
    ("Cloudflare CDN", "https://cdnjs.cloudflare.com/"),
];
pub const IP: [&str; 4] = ["1.1.1.1", "1.0.0.1", "8.8.8.8", "8.8.4.4"];
#[derive(Default)]
pub struct Diagnostics {
    pub tls: Vec<[String; 2]>,
    pub transfer: String,
    pub ping: Vec<String>,
}
fn tls(url: &str, version: &str) -> String {
    let Ok(out) = hidden(sys("curl.exe"))
        .args([
            "-q",
            "--noproxy",
            "*",
            "-sS",
            "-I",
            "--max-time",
            "5",
            "-o",
            "NUL",
            "-w",
            "%{http_code} %{time_appconnect} %{time_total}",
            &format!("--tlsv{version}"),
            "--tls-max",
            version,
            url,
        ])
        .output()
    else {
        return "нет curl".into();
    };
    if !out.status.success() {
        return match out.status.code() {
            Some(28) => "тайм-аут",
            Some(4 | 35) => "недоступно",
            _ => "ошибка",
        }
        .into();
    }
    tls_times(&String::from_utf8_lossy(&out.stdout))
}
fn tls_times(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let code = fields.next().unwrap_or("—");
    let mut next = || {
        let seconds = fields
            .next()?
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite() && *x >= 0.)?;
        let elapsed = Duration::try_from_secs_f64(seconds).ok()?;
        elapsed
            .checked_add(Duration::from_micros(500))
            .map(|d| d.as_millis())
    };
    match (next(), next()) {
        (Some(tls), Some(total)) => format!("{code} · {tls} / {total} мс"),
        _ => "Нет данных".into(),
    }
}
#[test]
fn diagnostic_units() {
    assert_eq!(tls_times("204 0.4551 0.6160"), "204 · 455 / 616 мс");
    assert_eq!(tls_times("200"), "Нет данных");
    assert_eq!(tls_times("200 0.0005 0.0015"), "200 · 1 / 2 мс");
    assert_eq!(tls_times("200 1e99 1"), "Нет данных");
}
fn transfer() -> Result<String> {
    let c = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(ms(8000))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let t = Instant::now();
    let r = c
        .get(format!(
            "https://speed.cloudflare.com/__down?bytes=65536&test={}",
            stamp()
        ))
        .send()?;
    ensure!(r.status() == 200 && r.headers().contains_key("cf-ray"));
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(r, 65537), &mut data)?;
    ensure!(data.len() == 65536);
    Ok(format!("64 КиБ · {} мс", t.elapsed().as_millis()))
}
fn ping(ip: &str) -> String {
    let Ok(out) = hidden(sys("ping.exe"))
        .args(["-4", "-n", "1", "-w", "1200", ip])
        .output()
    else {
        return "—".into();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let Some(line) = text.lines().find(|l| l.contains("TTL=")) else {
        return "—".into();
    };
    let left = line.split("TTL=").next().unwrap_or_default();
    let delay = left
        .rsplit(['=', '<'])
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>();
    if delay.is_empty() {
        "ответ".into()
    } else {
        format!("{delay} мс")
    }
}
pub fn run() -> Diagnostics {
    let transfer = thread::spawn(transfer);
    let ping = IP.map(|ip| thread::spawn(move || ping(ip)));
    let tasks = HOSTS.map(|(_, url)| ["1.2", "1.3"].map(|v| thread::spawn(move || tls(url, v))));
    Diagnostics {
        tls: tasks
            .into_iter()
            .map(|pair| pair.map(|h| h.join().unwrap_or_default()))
            .collect(),
        transfer: transfer
            .join()
            .ok()
            .and_then(Result::ok)
            .unwrap_or_else(|| "не завершено".into()),
        ping: ping
            .into_iter()
            .map(|h| h.join().unwrap_or_default())
            .collect(),
    }
}
#[test]
#[ignore]
fn test_live() {
    let d = run();
    println!("{:?} {} {:?}", d.tls, d.transfer, d.ping);
    assert_eq!(d.tls.len(), 6)
}
