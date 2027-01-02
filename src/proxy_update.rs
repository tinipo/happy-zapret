// The only destination is our per-user copy. Never replace a manually
// installed copy in Downloads or terminate another proxy by image name.
fn proxy_asset<'a>(expected: &str, r: &'a Value) -> Result<(String, &'a str, u64)> {
    ensure!(published(r), "Нет стабильного релиза TGWSProxy");
    release_asset(&format!("v{expected}"), r, "Flowseal/tg-ws-proxy", TG)
}

pub const PROXY_DECLINED: &str = "Обновление TGWSProxy отменено";

fn publish_proxy(
    staged: TemporaryFile,
    dest: &Path,
    previous: Option<&str>,
    restart: impl FnOnce(fs::File) -> Result<()>,
) -> Result<()> {
    if let Err(error) = staged.publish(dest) {
        if let Some(hash) = previous {
            checked_binary(dest, hash).and_then(restart).with_context(|| {
                format!("Не удалось заменить TGWSProxy ({error}) и восстановить прежнюю версию. Проверьте запуск из трея")
            })?;
            return Err(error)
                .context("Не удалось заменить TGWSProxy. Прежняя версия запущена снова");
        }
        return Err(error)
            .context("Не удалось заменить TGWSProxy. Закройте прокси и повторите попытку");
    }
    Ok(())
}

pub fn update_tg(expected: &str) -> Result<()> {
    // SAFETY: IsUserAnAdmin queries the calling process and takes no pointers.
    let elevated = unsafe { IsUserAnAdmin() } != 0;
    ensure!(!elevated, "Запустите без повышения прав");
    let dir = home();
    safe(&dir)?;
    let dest = dir.join(TG);
    let current = tgpath();
    let version = filever(&current);
    ensure!(
        newer(expected, &version),
        "Проверьте версию TGWSProxy ещё раз"
    );
    report(10, "Проверяю релиз TGWSProxy…", "");
    let release = release("tg-ws-proxy")?;
    let (url, hash, size) = proxy_asset(expected, &release)?;
    report(25, "Скачиваю TGWSProxy…", "");
    let bytes = fetch(&url, hash)?;
    ensure!(
        bytes.len() as u64 == size,
        "Размер файла отличается от релиза"
    );
    report(75, "Проверяю SHA-256 и версию TGWSProxy…", "");
    let staged = TemporaryFile::staged(&dest, bytes)?;
    let verified = checked_binary(&staged.0, hash)?;
    ensure!(
        ver(&filever(&staged.0)) == ver(expected),
        "Версия файла отличается от релиза"
    );
    cancelled()?;
    ensure!(
        same(&tgpath(), &current) && filever(&current) == version,
        "Установка TGWSProxy изменилась"
    );
    if dest.try_exists()? {
        safe(&dest)?;
        ensure!(dest.is_file(), "Проверьте путь к TGWSProxy");
    }
    let running = process_snapshot(TG, true)?
        .into_iter()
        .filter(|(_, file)| same(&current, file))
        .collect::<Vec<_>>();
    ensure!(
        running.len() <= 1,
        "Закройте дополнительные экземпляры TGWSProxy"
    );
    let previous = if let Some((pid, _)) = running.first() {
        ensure!(
            same(&current, &dest),
            "Закройте TGWSProxy из Загрузок и повторите обновление"
        );
        let identity = isolate::identity(*pid)?;
        let (old_file, digest) = verified_proxy(&current)
            .context("Не удалось подготовить безопасный перезапуск. Закройте TGWSProxy вручную и повторите попытку")?;
        ensure!(
            filever(&current) == version,
            "Установка TGWSProxy изменилась"
        );
        if !ask(&format!("Файл TGWSProxy v{expected} проверен. Перезапустить TGWSProxy для обновления? Связь с Telegram кратко прервётся.")) {
            report(100, PROXY_DECLINED, "");
            return Ok(());
        }
        cancelled()?;
        terminate_known(*pid, &current, Some(&identity))?;
        drop(old_file);
        Some(digest)
    } else {
        None
    };
    drop(verified);
    publish_proxy(staged, &dest, previous.as_deref(), |guard| {
        let status = telegram_inner(dest.clone(), Some(guard))?;
        atomic(dir.join("telegram-status.txt"), status)
    })?;
    let verified = checked_binary(&dest, hash)?;
    if !running.is_empty() {
        report(90, "Запускаю новую версию TGWSProxy…", "");
        let status = telegram_inner(dest, Some(verified))
            .context("Обновление установлено. Проверьте запуск TGWSProxy из трея")?;
        atomic(dir.join("telegram-status.txt"), &status)?;
    }
    report(100, "TGWSProxy обновлён", "");
    Ok(())
}

#[test]
fn proxy_update_is_bound_to_a_single_stable_windows_release() {
    use serde_json::json;
    let valid = json!({
        "tag_name":"v1.13.0", "draft":false, "prerelease":false,
        "assets":[{"name":TG,"state":"uploaded","size":12345,
            "browser_download_url":format!("https://github.com/Flowseal/tg-ws-proxy/releases/download/v1.13.0/{TG}"),
            "digest":format!("sha256:{}", "a".repeat(64))}]
    });
    let expected = "1.13.0";
    assert!(proxy_asset(expected, &valid).is_ok());
    assert!(proxy_asset("1.12.0", &valid).is_err());
    for name in ["draft", "prerelease"] {
        let mut bad = valid.clone();
        bad[name] = json!(true);
        assert!(proxy_asset(expected, &bad).is_err());
    }
    for field in ["name", "state", "size", "browser_download_url", "digest"] {
        let mut bad = valid.clone();
        bad["assets"][0][field] = Value::Null;
        assert!(proxy_asset(expected, &bad).is_err());
    }
    let mut dup = valid.clone();
    dup["assets"]
        .as_array_mut()
        .unwrap()
        .push(valid["assets"][0].clone());
    assert!(proxy_asset(expected, &dup).is_err());
}

#[test]
fn failed_proxy_publish_restarts_only_the_original_verified_file() -> Result<()> {
    let dir = env::temp_dir().join(format!("proxy-publish-{}-{}", std::process::id(), stamp()));
    fs::create_dir(&dir)?;
    let dest = dir.join("fixture.bin");
    fs::write(&dest, b"old")?;
    let hash = format!("{:x}", Sha256::digest(b"old"));
    let mut restarted = 0;
    for expected in [Some(hash.as_str()), Some("invalid"), None] {
        let staged = TemporaryFile::staged(&dest, b"new")?;
        // Simulate a missing staged download without locking the destination.
        fs::remove_file(&staged.0)?;
        let result = publish_proxy(staged, &dest, expected, |_guard| {
            restarted += 1;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&dest)?, b"old");
        assert_eq!(restarted, 1);
    }
    let staged = TemporaryFile::staged(&dest, b"new")?;
    publish_proxy(staged, &dest, Some(&hash), |_| {
        panic!("unexpected rollback")
    })?;
    assert_eq!(fs::read(&dest)?, b"new");
    fs::remove_file(dest)?;
    fs::remove_dir(dir)?;
    Ok(())
}

#[test]
#[ignore = "Downloads the public Windows release to a temporary file without launching it"]
fn proxy_asset_live() -> Result<()> {
    let r = release("tg-ws-proxy")?;
    let v = r["tag_name"]
        .as_str()
        .and_then(|tag| tag.strip_prefix('v'))
        .context("Нет версии TGWSProxy")?;
    let (url, hash, size) = proxy_asset(v, &r)?;
    let bytes = fetch(&url, hash)?;
    ensure!(bytes.len() as u64 == size);
    let staged = TemporaryFile::staged(&env::temp_dir().join(TG), bytes)?;
    let _guard = checked_binary(&staged.0, hash)?;
    ensure!(ver(&filever(&staged.0)) == ver(v));
    println!("Verified proxy v{v}, {size} bytes");
    Ok(())
}

#[test]
#[ignore = "Downloads the public archive in memory without extraction or activation"]
fn zap_archive_live() -> Result<()> {
    let (version, hash) = latest()?;
    let url = format!(
        "https://github.com/Flowseal/zapret-discord-youtube/releases/download/{version}/zapret-discord-youtube-{version}.zip"
    );
    let bytes = fetch(&url, &hash)?;
    let size = bytes.len();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let name = format!("zapret-discord-youtube-{version}/service.bat");
    ensure!(zip.by_name(&name)?.is_file());
    println!("Verified zapret {version}, {size} bytes");
    Ok(())
}
