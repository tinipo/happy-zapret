use std::{env, fs, path::PathBuf, process::Command};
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
fn res(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    d(out, data.len() as u32);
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
    pad(out)
}
fn block(key: &str, typ: u16, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    u(&mut b, (value.len() >> typ) as u16);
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
    let n = b.len() as u16;
    b[..2].copy_from_slice(&n.to_le_bytes());
    b
}
fn main() {
    for f in ["assets/stars.ico", "src/tray.rs", "build.rs", "Cargo.toml"] {
        println!("cargo:rerun-if-changed={f}")
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let rust = env::var("RUSTC").unwrap();
    let sys = Command::new(&rust)
        .args(["--print", "sysroot"])
        .output()
        .unwrap();
    let lld = PathBuf::from(String::from_utf8(sys.stdout).unwrap().trim())
        .join(r"lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe");
    assert!(Command::new(rust)
        .args([
            "src/tray.rs",
            "--edition=2021",
            "-C",
            &format!("linker={}", lld.display()),
            "-Cpanic=abort",
            "-Copt-level=s",
            "-Clto",
            "-Clink-arg=/entry:entry",
            "-Clink-arg=/nodefaultlib",
            "-o"
        ])
        .arg(out.join("happy-tray.exe"))
        .status()
        .unwrap()
        .success());
    let mut b = vec![];
    res(&mut b, 0, 0, &[]);
    let ico = fs::read("assets/stars.ico").unwrap();
    let mut group = ico[..6].to_vec();
    for i in 0..ico[4] as usize {
        let e = &ico[6 + i * 16..];
        let size = u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize;
        let off = u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize;
        let id = i as u16 + 1;
        res(&mut b, 3, id, &ico[off..off + size]);
        group.extend(&e[..12]);
        u(&mut group, id)
    }
    res(&mut b, 14, 1, &group);
    let v = env!("CARGO_PKG_VERSION");
    let nums = v
        .split('.')
        .map(|s| s.parse::<u32>().unwrap())
        .collect::<Vec<_>>();
    let hi = nums[0] << 16 | nums[1];
    let lo = nums[2] << 16;
    let mut fixed = vec![];
    for n in [
        0xfeef04bd, 0x10000, hi, lo, hi, lo, 63, 0, 0x40004, 1, 0, 0, 0,
    ] {
        d(&mut fixed, n)
    }
    let strings = [
        ("FileDescription", "happy zapret"),
        ("ProductName", "happy zapret"),
        ("FileVersion", v),
        ("ProductVersion", v),
    ]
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
    });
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
                    &[block("040904b0", 1, &[], &strings)],
                ),
                block(
                    "VarFileInfo",
                    1,
                    &[],
                    &[block("Translation", 0, &[9, 4, 176, 4], &[])],
                ),
            ],
        ),
    );
    // Layered child windows require Windows 8+ awareness.
    res(&mut b,24,1,br#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility></assembly>"#);
    println!("cargo:rustc-link-arg=/MANIFEST:NO");
    let file = out.join("stars.res");
    fs::write(&file, b).unwrap();
    println!("cargo:rustc-link-arg={}", file.display());
}
