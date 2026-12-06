// bakes assets/icon.ico into the .exe so explorer shows the logo too, not just the window.
// writes the Windows resource file by hand, which saves adding a build
// library or going hunting for rc.exe.

use std::path::PathBuf;
use std::{env, fs};

// windows resource type numbers
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    // .res files are an MSVC linker thing
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let ico = fs::read("assets/icon.ico").expect("assets/icon.ico is missing");

    let mut res = Vec::new();
    // every .res opens with this empty entry
    entry(&mut res, 0, 0, &[]);
    // an .ico is: 6 byte header, a 16 byte line per size, then the pictures. the exe wants the
    // same lines, except "where in the file" (last 4 bytes) becomes "which resource number"
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut group = ico[..6].to_vec();
    let (lines, _) = ico[6..].as_chunks::<16>();
    for (id, line) in (1..=count).zip(lines) {
        let number = |at: usize| u32::from_le_bytes(line[at..at + 4].try_into().unwrap()) as usize;
        let (size, start) = (number(8), number(12));
        entry(&mut res, RT_ICON, id, &ico[start..start + size]);
        group.extend(&line[..12]);
        group.extend(id.to_le_bytes());
    }
    entry(&mut res, RT_GROUP_ICON, 1, &group);

    let path = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets this")).join("icon.res");
    fs::write(&path, res).expect("couldn't write the icon resource");
    println!("cargo:rustc-link-arg-bins={}", path.display());
}

// one resource: 32 byte header, the data, padded to 4 bytes
fn entry(res: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    let (flags, language): (u16, u16) = if kind == 0 { (0, 0) } else { (0x1030, 0x0409) };
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes());
    // 0xFFFF = "a number follows, not a name"
    for word in [0xFFFF, kind, 0xFFFF, id] {
        res.extend(word.to_le_bytes());
    }
    res.extend([0; 4]); // data version
    res.extend(flags.to_le_bytes());
    res.extend(language.to_le_bytes());
    res.extend([0; 8]); // version, characteristics
    res.extend(data);
    res.resize(res.len().next_multiple_of(4), 0);
}
