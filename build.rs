use std::{env, fs, path::PathBuf, process::Command};

type Build<T> = Result<T, Box<dyn std::error::Error>>;
fn u(b: &mut Vec<u8>, n: u16) {
    b.extend(n.to_le_bytes())
}
fn d(b: &mut Vec<u8>, n: u32) {
    b.extend(n.to_le_bytes())
}
fn pad(b: &mut Vec<u8>) {
    while b.len() % 4 != 0 {
        b.push(0)
    }
}
fn res(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) -> Build<()> {
    d(out, u32::try_from(data.len())?);
    d(out, 32);
    for n in [
        65535,
        kind,
        65535,
        id,
        0,
        0,
        if kind == 0 { 0 } else { 0x30 },
        0,
        0,
        0,
        0,
        0,
    ] {
        u(out, n)
    }
    out.extend(data);
    pad(out);
    Ok(())
}
fn block(key: &str, typ: u16, value: &[u8], children: &[Vec<u8>]) -> Build<Vec<u8>> {
    let mut b = vec![0, 0];
    let length = match typ {
        0 => value.len(),
        1 if value.len() % 2 == 0 => value.len() / 2,
        _ => return Err(format!("invalid version resource type or length for {key}").into()),
    };
    u(&mut b, u16::try_from(length)?);
    u(&mut b, typ);
    for n in key.encode_utf16().chain([0]) {
        u(&mut b, n)
    }
    pad(&mut b);
    b.extend(value);
    for c in children {
        pad(&mut b);
        b.extend(c)
    }
    let n = u16::try_from(b.len())?;
    b.first_chunk_mut::<2>()
        .ok_or("missing block length")?
        .copy_from_slice(&n.to_le_bytes());
    Ok(b)
}

fn icons(out: &mut Vec<u8>, ico: &[u8]) -> Build<()> {
    let (header, entries) = ico.split_first_chunk::<6>().ok_or("truncated ICO header")?;
    let [0, 0, 1, 0, low, high] = *header else {
        return Err("invalid ICO header".into());
    };
    let count = u16::from_le_bytes([low, high]);
    let (entries, _) = entries.as_chunks::<16>();
    let directory = entries
        .get(..usize::from(count))
        .ok_or("truncated ICO directory")?;
    if directory.is_empty() {
        return Err("empty or truncated ICO directory".into());
    }
    let directory_end = header
        .len()
        .checked_add(std::mem::size_of_val(directory))
        .ok_or("oversized ICO directory")?;
    let mut group = header.to_vec();
    for (id, entry) in (1..=count).zip(directory) {
        let (descriptor, offset) = entry
            .split_first_chunk::<12>()
            .ok_or("truncated ICO entry")?;
        let size = u32::from_le_bytes(*descriptor.last_chunk::<4>().ok_or("missing ICO size")?);
        let offset = usize::try_from(u32::from_le_bytes(offset.try_into()?))?;
        if size == 0 || offset < directory_end {
            return Err(format!("invalid ICO image {id}").into());
        }
        let size = usize::try_from(size)?;
        let image = ico
            .get(offset..)
            .and_then(|tail| tail.get(..size))
            .ok_or_else(|| format!("truncated ICO image {id}"))?;
        res(out, 3, id, image)?;
        group.extend(descriptor);
        u(&mut group, id)
    }
    res(out, 14, 1, &group)
}

fn file_version(version: &str) -> Build<(u32, u32)> {
    // Keep prerelease/build metadata in the display string only.
    let core = version.split(['-', '+']).next().ok_or("missing version")?;
    let mut parts = core.split('.');
    let mut part = || -> Build<u32> {
        Ok(parts
            .next()
            .ok_or("incomplete version")?
            .parse::<u16>()?
            .into())
    };
    let (major, minor, patch) = (part()?, part()?, part()?);
    if parts.next().is_some() {
        return Err("too many version components".into());
    }
    Ok((major << 16 | minor, patch << 16))
}

fn main() -> Build<()> {
    for f in ["assets/stars.ico", "src/tray.rs", "build.rs", "Cargo.toml"] {
        println!("cargo:rerun-if-changed={f}")
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?);
    let rust = env::var_os("RUSTC").ok_or("missing RUSTC")?;
    let sys = Command::new(&rust).args(["--print", "sysroot"]).output()?;
    if !sys.status.success() {
        return Err(format!(
            "rustc --print sysroot failed: {}",
            String::from_utf8_lossy(&sys.stderr)
        )
        .into());
    }
    let lld = PathBuf::from(std::str::from_utf8(&sys.stdout)?.trim())
        .join(r"lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe");
    let status = Command::new(rust)
        .args([
            "src/tray.rs",
            "--edition=2021",
            "-C",
            &format!("linker={}", lld.display()),
            "-Cpanic=abort",
            "-Copt-level=s",
            "-Clto",
            "-Clink-arg=/DEBUG:NONE",
            "-Clink-arg=/Brepro",
            "-Clink-arg=/entry:entry",
            "-Clink-arg=/nodefaultlib",
            "-o",
        ])
        .arg(out.join("happy-tray.exe"))
        .status()?;
    if !status.success() {
        return Err(format!("failed to compile happy-tray.exe ({status})").into());
    }
    let mut b = vec![];
    res(&mut b, 0, 0, &[])?;
    // Keep the copyright and license in the standalone executable, too.
    println!("cargo:rerun-if-changed=assets/JetBrainsMono-OFL.txt");
    res(
        &mut b,
        10,
        101,
        include_bytes!("assets/JetBrainsMono-OFL.txt"),
    )?;
    icons(&mut b, &fs::read("assets/stars.ico")?)?;
    let v = env!("CARGO_PKG_VERSION");
    let (hi, lo) = file_version(v)?;
    let mut fixed = vec![];
    for n in [
        0xfeef04bd, 0x10000, hi, lo, hi, lo, 63, 0, 0x40004, 1, 0, 0, 0,
    ] {
        d(&mut fixed, n)
    }
    // The local demo must not pass the installed app's update identity check.
    let product = if cfg!(feature = "motion-preview") {
        "happy zapret - ASCII preview"
    } else {
        "happy zapret"
    };
    let strings = [
        ("FileDescription", product),
        ("ProductName", product),
        ("FileVersion", v),
        ("ProductVersion", v),
    ]
    .into_iter()
    .map(|(k, s)| {
        block(
            k,
            1,
            &s.encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
            &[],
        )
    })
    .collect::<Build<Vec<_>>>()?;
    res(
        &mut b,
        16,
        1,
        &block(
            "VS_VERSION_INFO",
            0,
            &fixed,
            &[
                block(
                    "StringFileInfo",
                    1,
                    &[],
                    &[block("040904b0", 1, &[], &strings)?],
                )?,
                block(
                    "VarFileInfo",
                    1,
                    &[],
                    &[block("Translation", 0, &[9, 4, 176, 4], &[])?],
                )?,
            ],
        )?,
    )?;
    // Layered child windows require Windows 8+ awareness.
    res(&mut b,24,1,br#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility></assembly>"#)?;
    // PDB identifiers depend on the build directory. Strip them in release
    // builds and use a content hash for the PE timestamp.
    if env::var("PROFILE").as_deref() == Ok("release")
        && env::var("DEBUG").as_deref() == Ok("false")
    {
        println!("cargo:rustc-link-arg=/DEBUG:NONE");
        println!("cargo:rustc-link-arg=/Brepro");
        if env::var("RUSTC_LINKER").is_ok_and(|s| s.ends_with("rust-lld.exe")) {
            println!("cargo:rustc-link-arg=/threads:1");
        }
    }
    println!("cargo:rustc-link-arg=/MANIFEST:NO");
    let file = out.join("stars.res");
    fs::write(&file, b)?;
    println!("cargo:rustc-link-arg={}", file.display());
    Ok(())
}

#[test]
fn malformed_resource_data_is_rejected() -> Build<()> {
    let mut output = Vec::new();
    let icon = include_bytes!("assets/stars.ico");
    icons(&mut output, icon)?;
    assert!(!output.is_empty());
    for data in [&[][..], &[0, 0, 1, 0, 0, 0], &[0, 0, 1, 0, 0, 1]] {
        assert!(icons(&mut Vec::new(), data).is_err());
    }
    let mut bad = icon.to_vec();
    bad.get_mut(18..22).ok_or("missing icon entry")?.fill(255);
    assert!(icons(&mut Vec::new(), &bad).is_err());
    assert!(block("overflow", 0, &vec![0; 65536], &[]).is_err());
    assert!(block("odd", 1, &[1], &[]).is_err());
    Ok(())
}

#[test]
fn version_fields_must_fit_words() -> Build<()> {
    assert_eq!(
        file_version("2.7.6-beta.2+local")?,
        (0x00020007, 0x00060000)
    );
    for version in ["", "2.7", "1.2.3.4", "1.2.65536"] {
        assert!(file_version(version).is_err());
    }
    Ok(())
}
