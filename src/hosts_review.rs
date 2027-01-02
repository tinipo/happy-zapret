//! Unprivileged review and separately confirmed, append-only hosts updates.
//! Neither the preview text nor any user-provided path is an elevated input.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::net::IpAddr;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, ReplaceFileW, BY_HANDLE_FILE_INFORMATION,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
};

const URL: &str = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/refs/heads/main/.service/hosts";
const MAX_DOWNLOAD: u64 = 1024 * 1024;
const MAX_LOCAL: u64 = 16 * MAX_DOWNLOAD;
const MAX_PAIRS: usize = 32_768;
type Hosts = BTreeMap<String, BTreeSet<IpAddr>>;
const SUFFIXES: &[&str] = &[
    "discord.com",
    "discord.gg",
    "discordapp.com",
    "discordapp.net",
    "discord.media",
    "youtube.com",
    "youtube-nocookie.com",
    "youtu.be",
    "ytimg.com",
    "googlevideo.com",
];

fn permitted(name: &str) -> bool {
    SUFFIXES.iter().any(|&suffix| {
        name == suffix || name.strip_suffix(suffix).is_some_and(|s| s.ends_with('.'))
    })
}

// Use a conservative subset of global unicast. Local, translation, transition,
// documentation, benchmark, special-purpose and multicast ranges stay out.
fn public(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => !matches!(
            ip.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [168, 63, 129, 16]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 0, 0 | 2, _]
                | [192, 31, 196, _]
                | [192, 52, 193, _]
                | [192, 88, 99, _]
                | [192, 168, ..]
                | [192, 175, 48, _]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
        ),
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&a)
                && !matches!(
                    (a, b),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}

fn download() -> Result<Vec<u8>> {
    let response = reqwest::blocking::Client::builder()
        .user_agent("happy-zapret/2")
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(ms(5000))
        .timeout(ms(15000))
        .build()?
        .get(format!("{URL}?t={}", stamp()))
        .send()?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "Flowseal вернул HTTP {}",
        response.status()
    );
    let size = response.content_length();
    ensure!(
        size.is_none_or(|n| n <= MAX_DOWNLOAD),
        "Список hosts больше 1 МиБ"
    );
    let mut bytes = Vec::new();
    response.take(MAX_DOWNLOAD + 1).read_to_end(&mut bytes)?;
    ensure!(
        (1..=MAX_DOWNLOAD).contains(&(bytes.len() as u64))
            && size.is_none_or(|n| n == bytes.len() as u64),
        "Неверная длина списка hosts"
    );
    Ok(bytes)
}

fn domain(input: &str) -> Option<String> {
    let name = input.strip_suffix('.').unwrap_or(input);
    if name.len() > 253
        || !name.contains('.')
        || !name
            .rsplit('.')
            .next()?
            .bytes()
            .any(|b| b.is_ascii_alphabetic())
        || name.split('.').any(|label| {
            !(1..=63).contains(&label.len())
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    let name = name.to_ascii_lowercase();
    (!name.ends_with(".localhost")).then_some(name)
}

// Validate the entire remote list. For the local file, ignore unrelated names
// (including single-label aliases) and tolerate legacy encodings in comments.
fn mappings(bytes: &[u8], wanted: Option<&Hosts>) -> Result<Hosts> {
    ensure!(!bytes.contains(&0), "Неподдерживаемая кодировка hosts");
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let text = String::from_utf8_lossy(bytes);
    if wanted.is_none() {
        ensure!(
            !text.contains('\u{fffd}'),
            "Некорректный UTF-8 в списке Flowseal"
        );
    }
    let mut hosts = Hosts::new();
    let mut pairs = 0usize;
    for (index, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("");
        let line_no = index.saturating_add(1);
        if wanted.is_none() {
            ensure!(
                !line.bytes().any(|b| b.is_ascii_control() && b != b'\t'),
                "Служебный символ в строке {line_no} списка Flowseal"
            );
        }
        let line = line.trim_ascii();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        let mut fields = line.split_ascii_whitespace();
        let ip = fields.next().and_then(|s| s.parse::<IpAddr>().ok());
        if wanted.is_none() {
            ensure!(
                ip.is_some() && fields.clone().next().is_some(),
                "Неверная запись Flowseal в строке {line_no}"
            );
        }
        for field in fields {
            let Some(name) = domain(field) else {
                ensure!(wanted.is_some(), "Неверное имя Flowseal в строке {line_no}");
                continue;
            };
            if wanted.is_some_and(|set| !set.contains_key(&name)) {
                continue;
            }
            let address =
                ip.with_context(|| format!("Проверьте строку {line_no} в системном hosts"))?;
            pairs = pairs.saturating_add(1);
            ensure!(pairs <= MAX_PAIRS, "Слишком много сопоставлений hosts");
            hosts.entry(name).or_default().insert(address);
        }
    }
    ensure!(
        wanted.is_some() || !hosts.is_empty(),
        "Список Flowseal пуст"
    );
    Ok(hosts)
}

#[derive(Default)]
struct Difference {
    missing: Vec<String>,
    conflicts: Vec<String>,
    skipped: Vec<String>,
    matched: Vec<String>,
}

fn compare(remote: &Hosts, local: &Hosts) -> Difference {
    let mut diff = Difference::default();
    let empty = BTreeSet::new();
    for (name, expected) in remote {
        let current = local.get(name).unwrap_or(&empty);
        if current == expected {
            for ip in expected {
                diff.matched.push(format!("# {ip}\t{name}"));
            }
        } else if !current.is_empty() {
            let addresses = |ips: &BTreeSet<IpAddr>| {
                ips.iter()
                    .map(IpAddr::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            diff.conflicts.push(format!(
                "# {name}\r\n# В Windows  {}\r\n# У Flowseal  {}",
                addresses(current),
                addresses(expected)
            ));
        } else if !permitted(name) || !expected.iter().all(public) {
            let why = if !permitted(name) {
                "домен вне разрешённого списка"
            } else {
                "есть специальный или локальный адрес"
            };
            for ip in expected {
                diff.skipped.push(format!("# {ip}\t{name}  ({why})"));
            }
        } else {
            for ip in expected {
                diff.missing.push(format!("{ip}\t{name}"));
            }
        }
    }
    diff
}

impl Difference {
    fn report(&self, system: &Path) -> String {
        let mut text = format!(
            "\u{feff}# Проверка hosts в happy zapret\r\n\
             # Источник  {URL}\r\n\
             # Файл  {}\r\n\
             # Проверка ничего не изменила. Записи hosts действуют во всей системе.\r\n\
             # Проверьте каждый адрес. Программа не подтверждает, кому он принадлежит.\r\n\
             # Если вы доверяете списку, подтвердите добавление в happy zapret и Windows.\r\n\
             # Добавятся только строки без знака #. Существующие записи сохранятся.\r\n\
             # Программа сохранит копию. Отмена доступна до следующего изменения hosts.\r\n\
             # Правки в отчёте не влияют на применение. При расхождениях он обновится.\r\n",
            system.display()
        );
        if self.missing.is_empty() {
            text.push_str("\r\n# Для автоматического добавления записей нет.\r\n");
        } else {
            text.push_str("\r\n# Будут добавлены после подтверждения\r\n");
            text.push_str(&self.missing.join("\r\n"));
            text.push_str("\r\n");
        }
        if !self.conflicts.is_empty() {
            text.push_str(
                "\r\n# Пропущены. Для этих имён в Windows уже задан другой набор адресов.\r\n",
            );
            text.push_str(&self.conflicts.join("\r\n"));
            text.push_str("\r\n");
        }
        if !self.skipped.is_empty() {
            text.push_str("\r\n# Пропущены при проверке доменов и адресов\r\n");
            text.push_str(&self.skipped.join("\r\n"));
            text.push_str("\r\n");
        }
        if !self.matched.is_empty() {
            text.push_str("\r\n# Совпадают с записями Windows\r\n");
            text.push_str(&self.matched.join("\r\n"));
            text.push_str("\r\n");
        }
        text
    }
}

fn read_locked(path: &Path) -> Result<(fs::File, Vec<u8>)> {
    safe(path).context("Проверьте расположение файла hosts")?;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .open(path)
        .context("Не удалось открыть файл hosts для чтения")?;
    let meta = file.metadata()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    ensure!(
        meta.is_file()
            && meta.file_attributes() & 0x400 == 0
            // SAFETY: file owns the handle and info is writable for this call.
            && unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0
            && info.nNumberOfLinks == 1,
        "Файл hosts или его копия является ссылкой"
    );
    ensure!(meta.len() <= MAX_LOCAL, "Системный hosts больше 16 МиБ");
    let mut bytes = Vec::new();
    (&file).take(MAX_LOCAL + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == meta.len(),
        "Размер hosts изменился во время проверки"
    );
    Ok((file, bytes))
}

fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn plan(bytes: &[u8], remote: &Hosts) -> Result<(Difference, String)> {
    let local = mappings(bytes, Some(remote))?;
    let diff = compare(remote, &local);
    // Include the complete original bytes and EVERY validated remote mapping,
    // including excluded and conflicting names, in a stable canonical order.
    let mut hash = Sha256::new();
    hash.update(b"happy-zapret:hosts-review:v1\0");
    hash.update(Sha256::digest(bytes));
    for (name, addresses) in remote {
        for ip in addresses {
            hash.update(format!("{name}\t{ip}\n"));
        }
    }
    hash.update(b"\0");
    hash.update(diff.missing.join("\n"));
    Ok((diff, format!("{:x}", hash.finalize())))
}

pub(super) fn review() -> Result<(String, Option<String>)> {
    let remote = mappings(
        &download().context("Не удалось получить hosts от Flowseal")?,
        None,
    )?;
    let system = sys(r"drivers\etc\hosts");
    let (_, bytes) = read_locked(&system)?;
    let (diff, digest) = plan(&bytes, &remote)?;
    if diff.missing.is_empty() && diff.conflicts.is_empty() && diff.skipped.is_empty() {
        return Ok(("Все записи Flowseal найдены в системном hosts".into(), None));
    }
    let dir = home();
    safe(&dir)?;
    let report = dir.join("hosts-review.txt");
    if report.try_exists()? {
        safe(&report)?;
        ensure!(report.is_file(), "Проверьте расположение отчёта hosts");
    }
    atomic(report.clone(), diff.report(&system)).context("Не удалось сохранить отчёт hosts")?;
    Command::new(sys("notepad.exe"))
        .arg(&report)
        .spawn()
        .with_context(|| format!("Откройте отчёт вручную в {}", report.display()))?;
    let summary = format!(
        "Добавить {} · конфликтов {} · исключено {} · открыт Блокнот",
        diff.missing.len(),
        diff.conflicts.len(),
        diff.skipped.len()
    );
    Ok((summary, (!diff.missing.is_empty()).then_some(digest)))
}

fn append_block(original: &[u8], diff: &Difference) -> Result<Vec<u8>> {
    ensure!(!diff.missing.is_empty(), "Нет записей для добавления");
    let mut next = original.to_vec();
    let eol = if original.contains(&b'\n') && !original.windows(2).any(|s| s == b"\r\n") {
        "\n"
    } else {
        "\r\n"
    };
    if !original.is_empty() && !original.ends_with(b"\n") {
        next.extend_from_slice(eol.as_bytes());
    }
    write!(next, "# happy zapret begin {}{eol}", fingerprint(original))?;
    for entry in &diff.missing {
        write!(next, "{entry}{eol}")?;
    }
    write!(next, "# happy zapret end{eol}")?;
    ensure!(next.len() as u64 <= MAX_LOCAL, "Новый hosts больше 16 МиБ");
    Ok(next)
}

fn verified_update(bytes: &[u8], remote: &Hosts, digest: &str) -> Result<(Vec<u8>, usize)> {
    let (diff, expected) = plan(bytes, remote)?;
    ensure!(
        digest == expected,
        "Список Flowseal или hosts изменился. Проверьте ещё раз."
    );
    Ok((append_block(bytes, &diff)?, diff.missing.len()))
}

fn verify_undo(current: &[u8], previous: &[u8]) -> Result<()> {
    // A restore may only remove a block that this version could have created
    // after the exact previous byte sequence. No user-supplied path or payload.
    let suffix = current
        .strip_prefix(previous)
        .context("Изменилось содержимое hosts")?;
    let additions = mappings(suffix, None)?;
    let (diff, _) = plan(previous, &additions)?;
    ensure!(
        append_block(previous, &diff)? == current,
        "Копия не соответствует изменениям happy zapret"
    );
    Ok(())
}

fn backup_for(system: &Path, updated: &[u8]) -> P {
    system.with_file_name(format!("happy-zapret-hosts-{}.bak", fingerprint(updated)))
}

// ReplaceFileW merges the original file's DACL. In particular, do not set
// REPLACEFILE_IGNORE_ACL_ERRORS and do not fall back to truncating in place.
fn replace(system: &Path, expected: &[u8], next: &[u8], backup: Option<&Path>) -> Result<()> {
    let tmp = system.with_file_name(format!("happy-zapret-hosts-{}.tmp", stamp()));
    let mut staged = TemporaryFile::create(tmp, |out| {
        out.write_all(next)?;
        out.sync_all()
    })?;
    let (_lock, actual) = read_locked(system)?;
    ensure!(
        actual == expected,
        "Файл hosts изменился. Проверьте ещё раз."
    );
    if let Some(path) = backup {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
            Ok(_) => bail!("Копия hosts уже существует. Проверьте предыдущие изменения."),
        }
    }
    let target = w(system);
    let replacement = w(&staged.0);
    let path = backup.map(w);
    // SAFETY: each path is NUL terminated and remains alive through the
    // synchronous replacement. Optional and reserved fields may be null.
    let ok = unsafe {
        ReplaceFileW(
            target.as_ptr(),
            replacement.as_ptr(),
            path.as_ref().map_or(null(), |p| p.as_ptr()),
            0,
            null(),
            null(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error()).context("Windows не удалось заменить hosts");
    }
    staged.0.clear();
    let (_, after) = read_locked(system)?;
    ensure!(
        after == next,
        "После записи hosts был изменён. Проверьте файл."
    );
    Ok(())
}

fn require_worker() -> Result<()> {
    // SAFETY: IsUserAnAdmin takes no pointers and queries this process.
    let admin = unsafe { IsUserAnAdmin() } != 0;
    ensure!(
        *FIXED && admin && same(&env::current_exe()?, &exe()),
        "Подтвердите действие в установленном happy zapret"
    );
    Ok(())
}

pub(super) fn apply(digest: &str) -> Result<String> {
    require_worker()?;
    ensure!(
        digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "Повторите проверку hosts"
    );
    let remote = mappings(
        &download().context("Не удалось сверить hosts с Flowseal")?,
        None,
    )?;
    let system = sys(r"drivers\etc\hosts");
    let (_lock, bytes) = read_locked(&system)?;
    let (next, count) = verified_update(&bytes, &remote, digest)?;
    let backup = backup_for(&system, &next);
    cancelled()?;
    replace(&system, &bytes, &next, Some(&backup))?;
    let (_, saved) = read_locked(&backup)?;
    ensure!(saved == bytes, "Содержимое резервной копии изменилось");
    Ok(format!("Добавлено записей {count} · копия hosts сохранена"))
}

fn undo_data(system: &Path) -> Result<(Vec<u8>, Vec<u8>, P)> {
    let (_, current) = read_locked(system)?;
    let backup = backup_for(system, &current);
    let (_, previous) =
        read_locked(&backup).context("Нет копии для этой версии hosts. Отмена недоступна.")?;
    verify_undo(&current, &previous)?;
    Ok((current, previous, backup))
}

pub(super) fn can_undo() -> bool {
    undo_data(&sys(r"drivers\etc\hosts")).is_ok()
}

pub(super) fn undo() -> Result<String> {
    require_worker()?;
    let system = sys(r"drivers\etc\hosts");
    let (current, previous, backup) = undo_data(&system)?;
    cancelled()?;
    replace(&system, &current, &previous, None)?;
    if fs::remove_file(backup).is_err() {
        return Ok("Исходный hosts восстановлен · резервная копия осталась".into());
    }
    Ok("Исходный hosts восстановлен".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_addresses_aliases_and_middle_lines_are_compared() -> Result<()> {
        let remote = mappings(
            b"\xef\xbb\xbf# header\r\n192.0.2.1 A.example. b.example # note\r\n\
              2001:db8::1 b.example\n192.0.2.3 c.example\n192.0.2.3 C.example",
            None,
        )?;
        let local = mappings(
            b"127.0.0.1 localhost private.local # \xff\n192.0.2.1 a.EXAMPLE b.example\n\
              # 2001:db8::1 b.example\n192.0.2.3 c.example",
            Some(&remote),
        )?;
        assert_eq!(local.len(), 3);
        let diff = compare(&remote, &local);
        assert!(diff.missing.is_empty());
        assert_eq!(diff.conflicts.len(), 1);
        assert!(diff.conflicts[0].contains("2001:db8::1"));
        let complete = mappings(
            b"192.0.2.3 c.example\n2001:0db8:0::1 b.example\n192.0.2.1 b.example a.example",
            Some(&remote),
        )?;
        let diff = compare(&remote, &complete);
        assert!(diff.conflicts.is_empty() && diff.missing.is_empty());
        Ok(())
    }

    #[test]
    fn conflicting_names_are_only_comments() -> Result<()> {
        let remote = mappings(b"192.0.2.1 a.example b.example # untrusted text", None)?;
        let local = mappings(
            b"192.0.2.2 a.example local.example\n192.0.2.1 a.example",
            Some(&remote),
        )?;
        let diff = compare(&remote, &local);
        assert_eq!(diff.conflicts.len(), 1);
        assert_eq!(diff.skipped.len(), 1);
        let text = diff.report(Path::new("hosts"));
        assert!(!text.contains("local.example") && !text.contains("untrusted text"));
        let lines: Vec<_> = text
            .trim_start_matches('\u{feff}')
            .lines()
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
            .collect();
        assert!(lines.is_empty());
        Ok(())
    }

    #[test]
    fn allowlist_requires_domain_boundaries_and_public_addresses() {
        for name in ["discord.com", "www.youtube.com", "a.b.googlevideo.com"] {
            assert!(permitted(name));
        }
        for name in [
            "notdiscord.com",
            "discord.com.example",
            "youtube.example",
            "google.com",
        ] {
            assert!(!permitted(name));
        }
        for ip in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "127.0.0.1",
            "168.63.129.16",
            "169.254.169.254",
            "172.16.0.5",
            "192.168.10.1",
            "192.0.2.1",
            "198.18.5.1",
            "224.1.1.1",
            "255.255.255.255",
            "::",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:8.8.8.8",
            "2001:db8::1",
            "2002::1",
            "3fff:123::1",
            "ff02::1",
        ] {
            assert!(!public(&ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn approval_binds_every_mapping_and_every_local_byte() -> Result<()> {
        let original = b"\xef\xbb\xbf# local\r\n127.0.0.1 localhost\r\n127.0.0.1 www.youtube.com";
        let remote = mappings(
            b"1.1.1.1 www.youtube.com new.discord.com unknown.example\n\
              1.0.0.1 mixed.discord.com\n127.0.0.1 mixed.discord.com\n\
              2606:4700:4700::1111 video.googlevideo.com",
            None,
        )?;
        let (diff, digest) = plan(original, &remote)?;
        assert_eq!(diff.conflicts.len(), 1);
        assert_eq!(diff.skipped.len(), 3);
        assert_eq!(diff.missing.len(), 2);
        let text = diff.report(Path::new("hosts"));
        let visible: Vec<_> = text
            .trim_start_matches('\u{feff}')
            .lines()
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
            .collect();
        assert_eq!(visible, diff.missing);
        let (next, count) = verified_update(original, &remote, &digest)?;
        assert_eq!(count, 2);
        assert!(next.starts_with(original));
        verify_undo(&next, original)?;
        let mut edited = next.clone();
        edited.push(b' ');
        assert!(verify_undo(&edited, original).is_err());
        assert_ne!(
            backup_for(Path::new("hosts"), &next),
            backup_for(Path::new("hosts"), &edited)
        );
        assert!(verify_undo(&next, b"different contents").is_err());
        assert!(verified_update(&original[3..], &remote, &digest).is_err());
        let mut changed = remote.clone();
        changed.remove("unknown.example");
        assert!(verified_update(original, &changed, &digest).is_err());
        assert!(verified_update(&next, &remote, &digest).is_err());
        assert!(plan(&next, &remote)?.0.missing.is_empty());
        Ok(())
    }

    #[test]
    fn windows_replace_and_undo_in_private_fixture() -> Result<()> {
        let dir = env::temp_dir().join(format!("hz-hosts-fixture-{}", stamp()));
        fs::create_dir(&dir)?;
        let path = dir.join("fixture.txt");
        let original = b"# fixture\n";
        fs::write(&path, original)?;
        let remote = mappings(b"1.1.1.1 test.discord.com", None)?;
        let (diff, _) = plan(original, &remote)?;
        let next = append_block(original, &diff)?;
        let backup = backup_for(&path, &next);
        assert!(replace(&path, b"wrong", &next, Some(&backup)).is_err());
        assert_eq!(fs::read(&path)?, original);
        {
            let (_lock, bytes) = read_locked(&path)?;
            replace(&path, &bytes, &next, Some(&backup))?;
        }
        assert_eq!(fs::read(&backup)?, original);
        let (current, previous, saved) = undo_data(&path)?;
        assert_eq!(saved, backup);
        assert_eq!(current, next);
        fs::write(&path, b"other edits")?;
        assert!(undo_data(&path).is_err());
        assert!(replace(&path, &current, &previous, None).is_err());
        fs::write(&path, &current)?;
        replace(&path, &current, &previous, None)?;
        assert_eq!(fs::read(&path)?, original);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn reject_invalid_or_partial_downloads() {
        for text in [
            "",
            "# no data",
            "<html>error",
            "192.0.2.1",
            "bad a.example",
            "192.0.2.1 localhost",
            "192.0.2.1 bad..example",
            "192.0.2.1 -a.example",
            "192.0.2.1 192.0.2.2",
            "192.0.2.1 a.example\0",
            "192.0.2.1 a.example\rb.example",
            "192.0.2.1 a.example\n192.0.2.2 <bad>",
            "192.0.2.1 a.example\r\n<script>",
        ] {
            assert!(mappings(text.as_bytes(), None).is_err(), "{text:?}");
        }
    }
}
