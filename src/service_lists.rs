//! IPSet controls from service.bat. Review is read-only. Only a staged copy
//! can receive the byte-for-byte update accepted by the user or a mode change.
use super::{atomic, ms, net::read_asset, safe};
use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{fs, io::ErrorKind, net::IpAddr, os::windows::fs::MetadataExt, path::Path};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

const URL: &str = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/refs/heads/main/.service/ipset-service.txt";
const LIST: &str = "ipset-all.txt";
const BACKUP: &str = "ipset-all.txt.backup";
const DISABLED: &str = "203.0.113.113/32";
const LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
enum State {
    List(usize),
    Any,
    Off,
}

fn entry(line: &str) -> bool {
    let (address, prefix) = match line.split_once('/') {
        Some((addr, bits)) => (addr, Some(bits)),
        None => (line, None),
    };
    let Ok(ip) = address.parse::<IpAddr>() else {
        return false;
    };
    let Some(bits) = prefix else {
        return true;
    };
    let max = if ip.is_ipv4() { 32 } else { 128 };
    !bits.starts_with('0')
        && bits.bytes().all(|n| n.is_ascii_digit())
        && bits.parse::<u8>().is_ok_and(|n| (1..=max).contains(&n))
}

// Only the local switch may use the empty file or the reserved address.
// Accept CRLF and LF. Do not trim other controls or forgive a bad line.
fn inspect(data: &[u8]) -> Result<State> {
    ensure!(data.len() as u64 <= LIMIT, "слишком большой список ipset");
    if data.is_empty() {
        return Ok(State::Any);
    }
    let text = std::str::from_utf8(data).context("неверная кодировка списка ipset")?;
    if text == DISABLED
        || text
            .strip_suffix("\r\n")
            .or_else(|| text.strip_suffix('\n'))
            == Some(DISABLED)
    {
        return Ok(State::Off);
    }
    let mut count = 0usize;
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        // service.bat searches for the literal marker anywhere in the file,
        // including the IPv4 suffix of an IPv6 address.
        ensure!(
            !line.ends_with(DISABLED) && entry(line),
            "список ipset содержит недопустимые данные"
        );
        count = count.saturating_add(1);
    }
    ensure!(count > 0, "пустой список ipset");
    Ok(State::List(count))
}

fn checked_list(data: &[u8]) -> Result<usize> {
    match inspect(data)? {
        State::List(count) => Ok(count),
        _ => bail!("в файле нет списка адресов ipset"),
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
        .get(URL)
        .send()
        .context("не удалось получить список ipset с github")?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "github не вернул список ipset · код {}",
        response.status().as_u16()
    );
    ensure!(
        response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .is_none_or(|value| {
                value.to_str().is_ok_and(|mime| {
                    let kind = mime.split(';').next().unwrap_or_default().trim();
                    kind.eq_ignore_ascii_case("text/plain")
                        || kind.eq_ignore_ascii_case("application/octet-stream")
                })
            }),
        "вместо списка ipset получен другой тип файла"
    );
    let len = response.content_length();
    read_asset(response, len, LIMIT)
}

// A missing file can be repaired via update. A link, directory or unreadable
// file must never be treated as an empty filter.
fn local_file(dir: &Path, name: &str) -> Result<Option<fs::Metadata>> {
    safe(dir)?;
    let path = dir.join(name);
    let meta = match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    ensure!(
        meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "нужен обычный файл {name}"
    );
    Ok(Some(meta))
}

fn local(dir: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    let Some(meta) = local_file(dir, name)? else {
        return Ok(None);
    };
    Ok(Some(read_asset(
        fs::File::open(dir.join(name))?,
        Some(meta.len()),
        LIMIT,
    )?))
}

fn current(root: &Path) -> Result<Option<Vec<u8>>> {
    local(&root.join("lists"), LIST)
}

fn local_state(data: &[u8]) -> Result<State> {
    // Older PowerShell downloads (Out-File -Encoding UTF8) may carry a BOM.
    if let Some(text) = data.strip_prefix(b"\xef\xbb\xbf") {
        ensure!(!text.is_empty(), "пустой список ipset");
        inspect(text)
    } else {
        inspect(data)
    }
}

pub(super) fn status(root: &Path) -> String {
    match current(root)
        .ok()
        .flatten()
        .and_then(|b| local_state(&b).ok())
    {
        Some(State::List(n)) => format!("по списку · {n}"),
        Some(State::Any) => "все адреса".into(),
        Some(State::Off) => "выключен".into(),
        None => "недоступен".into(),
    }
}

fn sha256(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn compare(root: &Path, data: &[u8]) -> Result<(String, Option<String>)> {
    let count = checked_list(data)?;
    let prior = current(root)?;
    if prior.as_deref() == Some(data) {
        return Ok((format!("список уже актуален · записей {count}"), None));
    }
    let message = match prior.as_deref().and_then(|b| local_state(b).ok()) {
        Some(State::List(n)) => {
            format!("список изменился · записей сейчас {n}, в обновлении {count}")
        }
        Some(State::Any | State::Off) => {
            format!("обновление включит режим «по списку» · записей {count}")
        }
        None => format!("список недоступен · в новом списке записей {count}"),
    };
    Ok((message, Some(sha256(data))))
}

pub(super) fn review(root: &Path) -> Result<(String, Option<String>)> {
    compare(root, &download()?)
}

// setup::stage creates build-{stamp:032x}/.managed before it calls prepare.
// Check the marker and reject a previously published active copy as well.
fn staged(root: &Path) -> Result<()> {
    let parent = root.parent().context("нет временной папки")?;
    let tag = parent
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("build-"));
    ensure!(
        root.file_name().is_some_and(|s| s == "zapret")
            && tag.is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            && local(parent, ".managed")?.as_deref() == Some(b"rust"),
        "изменение ipset доступно только в новой копии"
    );
    let base = parent.parent().context("нет папки приложения")?;
    if let Some(active) = local(base, "active.txt")? {
        let path = std::str::from_utf8(&active)?
            .lines()
            .next()
            .context("нет рабочего пути")?;
        let path = path.trim_start_matches('\u{feff}').to_lowercase();
        let target = root.to_string_lossy().to_lowercase();
        ensure!(
            Path::new(&path) != Path::new(&target),
            "нельзя менять рабочую копию"
        );
    }
    safe(&root.join("lists"))
}

fn publish(root: &Path, expected: &str, data: &[u8]) -> Result<()> {
    checked_list(data)?;
    ensure!(
        sha256(data).eq_ignore_ascii_case(expected),
        "список изменился после проверки. проверьте обновление ещё раз"
    );
    staged(root)?;
    local_file(&root.join("lists"), LIST)?;
    atomic(root.join("lists").join(LIST), data)
}

pub(super) fn install(new_root: &Path, digest: &str) -> Result<()> {
    ensure!(
        digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "сначала проверьте обновление ipset"
    );
    staged(new_root)?;
    publish(new_root, digest, &download()?)
}

pub(super) fn mode(new_root: &Path, mode: &str) -> Result<()> {
    ensure!(
        matches!(mode, "list" | "none" | "any"),
        "неизвестный режим ipset"
    );
    staged(new_root)?;
    let dir = new_root.join("lists");
    let list = dir.join(LIST);
    let backup = dir.join(BACKUP);
    let data = current(new_root)?;
    let state = data.as_deref().map(local_state).transpose()?;
    if mode == "list" {
        if !matches!(state, Some(State::List(_))) {
            let saved =
                local(&dir, BACKUP).context("не удалось прочитать копию. обновите ipset")?;
            ensure!(
                saved
                    .as_deref()
                    .is_some_and(|b| matches!(local_state(b), Ok(State::List(_)))),
                "нет сохранённого списка. сначала обновите ipset"
            );
            fs::rename(backup, list)?;
        }
        return Ok(());
    }
    if matches!(state, Some(State::List(_))) {
        local_file(&dir, BACKUP)?;
        atomic(backup, data.context("нет списка ipset")?)?;
    }
    if mode == "none" {
        atomic(list, format!("{DISABLED}\r\n"))
    } else {
        atomic(list, b"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ORIGINAL: &[u8] = b"192.0.2.0/24\r\n2001:db8::1\r\n";
    const UPDATE: &[u8] = b"192.0.2.1\n198.51.100.0/24\n2001:db8::/32\n";

    fn with_stage(test: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        let dir = std::env::temp_dir().join(format!("happy-ipset-{}", crate::stamp()));
        fs::create_dir(&dir)?;
        let build = dir.join(format!("build-{:032x}", crate::stamp()));
        let root = build.join("zapret");
        fs::create_dir_all(root.join("lists"))?;
        fs::write(build.join(".managed"), "rust")?;
        fs::write(root.join("lists").join(LIST), ORIGINAL)?;
        let result = test(&root);
        fs::remove_dir_all(&dir)?;
        result
    }

    #[test]
    fn updates_accept_only_actual_addresses_and_prefixes() {
        assert_eq!(checked_list(ORIGINAL).unwrap(), 2);
        assert_eq!(checked_list(UPDATE).unwrap(), 3);
        assert_eq!(checked_list(b"::1/128\n\n192.0.2.7/32").unwrap(), 2);
        for bad in [
            "",
            "\r\n",
            " ",
            "<html>error</html>",
            DISABLED,
            "none",
            "203.0.113.113/32\n192.0.2.1",
            "192.0.2.1\n203.0.113.113/32\n",
            "::ffff:203.0.113.113/32",
            "192.0.2.1/0",
            "::/0",
            "192.0.2.1/33",
            "::/129",
            "::/+1",
            "::/01",
            "::/8/16",
            "1.2.3.256",
            "192.0.2.1\0",
            "192.0.2.1\r",
            "192.0.2.1\t",
            "192.0.2.1\n<script>",
            "::1%eth0",
            "192.0.2.1 & echo",
            "::1\n#comment",
            "192.0.2.1\u{202e}",
            "192.0.2.1\n\u{feff}192.0.2.2",
        ] {
            assert!(checked_list(bad.as_bytes()).is_err(), "{bad:?}");
        }
        assert!(checked_list(&[0xff]).is_err());
        assert!(checked_list(&vec![b'\n'; LIMIT as usize + 1]).is_err());
    }

    #[test]
    fn review_and_update_bind_the_exact_candidate_without_touching_other_files() -> Result<()> {
        with_stage(|root| {
            let dir = root.join("lists");
            let path = dir.join(LIST);
            fs::write(dir.join(BACKUP), b"saved separately")?;
            fs::write(dir.join("user.txt"), b"user")?;
            assert_eq!(status(root), "по списку · 2");
            assert!(compare(root, ORIGINAL)?.1.is_none());
            let (summary, hash) = compare(root, UPDATE)?;
            assert!(summary.chars().count() <= 74);
            let hash = hash.unwrap();
            assert_eq!(hash.len(), 64);
            assert!(publish(root, &hash, ORIGINAL).is_err());
            assert!(publish(root, &sha256(b"bad"), b"bad").is_err());
            assert_eq!(fs::read(&path)?, ORIGINAL);
            publish(root, &hash, UPDATE)?;
            assert_eq!(fs::read(&path)?, UPDATE);
            assert_eq!(fs::read(dir.join(BACKUP))?, b"saved separately");
            assert_eq!(fs::read(dir.join("user.txt"))?, b"user");
            assert_eq!(fs::read_dir(dir)?.count(), 3);
            Ok(())
        })
    }

    #[test]
    fn switch_preserves_original_until_exact_restore_and_explains_reset() -> Result<()> {
        with_stage(|root| {
            let dir = root.join("lists");
            let path = dir.join(LIST);
            let backup = dir.join(BACKUP);
            fs::write(&backup, UPDATE)?;
            mode(root, "none")?;
            assert_eq!(status(root), "выключен");
            assert_eq!(fs::read(&backup)?, ORIGINAL);
            assert_eq!(fs::read(&path)?, b"203.0.113.113/32\r\n");
            mode(root, "any")?;
            assert_eq!(status(root), "все адреса");
            assert_eq!(fs::read(&path)?, b"");
            let (notice, digest) = compare(root, ORIGINAL)?;
            assert!(notice.contains("по списку") && digest.is_some());
            mode(root, "list")?;
            assert_eq!(fs::read(&path)?, ORIGINAL);
            assert!(!backup.exists());
            mode(root, "any")?;
            mode(root, "none")?;
            mode(root, "list")?;
            assert_eq!(fs::read(&path)?, ORIGINAL);
            Ok(())
        })
    }

    #[test]
    fn refuse_bad_restore_unmanaged_and_already_active_paths() -> Result<()> {
        with_stage(|root| {
            let path = root.join("lists").join(LIST);
            let marker = root.parent().unwrap().join(".managed");
            let active = root.parent().unwrap().parent().unwrap().join("active.txt");
            fs::write(&active, format!("{}\r\ngeneral\r\n", root.display()))?;
            assert!(mode(root, "any").is_err());
            assert!(publish(root, &sha256(UPDATE), UPDATE).is_err());
            fs::remove_file(active)?;
            fs::remove_file(&marker)?;
            assert!(mode(root, "none").is_err());
            assert_eq!(fs::read(&path)?, ORIGINAL);
            fs::write(marker, b"rust")?;
            assert!(mode(root, "other").is_err());
            fs::write(&path, b"")?;
            assert!(mode(root, "list")
                .unwrap_err()
                .to_string()
                .contains("обновите"));
            fs::write(root.join("lists").join(BACKUP), b"::/0")?;
            assert!(mode(root, "list").is_err());
            assert_eq!(fs::read(&path)?, b"");
            fs::remove_file(&path)?;
            assert_eq!(status(root), "недоступен");
            publish(root, &sha256(UPDATE), UPDATE)?;
            assert_eq!(status(root), "по списку · 3");
            Ok(())
        })
    }
}
