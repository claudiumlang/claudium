//! Keeps what LLVM made of parts of the library, for the next build.
//!
//! A file is named after everything that went into it, so there is nothing to invalidate, and
//! begins with a sum of the rest, because after a power cut it may be empty or half there.
//! Whatever goes wrong here only costs time: the part is built again.
use std::hash::{DefaultHasher, Hasher};
use std::path::PathBuf;
use std::time::SystemTime;

/// Above this many files, the older half goes.
const MOST: usize = 400;

/// Where programs keep what they can do without.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| Some(if cfg!(windows) { std::env::var_os("LOCALAPPDATA")?.into() } else { PathBuf::from(std::env::var_os("HOME")?).join(".cache") }))
}
fn folder() -> Option<PathBuf> {
    Some(home()?.join("claudium/parts"))
}
fn sum(pieces: &[&[u8]], salt: u8) -> u64 {
    let mut h = DefaultHasher::new();
    h.write_u8(salt);
    for p in pieces {
        h.write_usize(p.len());
        h.write(p);
    }
    h.finish()
}
/// What a part made from these is called.
pub fn key(from: &[&[u8]]) -> String {
    format!("{:016x}{:016x}.o", sum(from, 1), sum(from, 2))
}
pub fn get(key: &str) -> Option<Vec<u8>> {
    let path = folder()?.join(key);
    let mut all = std::fs::read(&path).ok()?;
    let have = u64::from_le_bytes(all.get(..8)?.try_into().ok()?);
    let object = all.split_off(8);
    if have != sum(&[&object], 0) {
        return None;
    }
    // The ones that are used stay.
    let _ = std::fs::File::options().append(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
    Some(object)
}
pub fn put(key: &str, object: &[u8]) {
    let Some(dir) = folder() else { return };
    let mut make = std::fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    if make.create(&dir).is_err() {
        return;
    }
    // Another build may read it at any time, so it appears all at once.
    let new = dir.join(format!("{key}.{}", std::process::id()));
    let all = [&sum(&[object], 0).to_le_bytes(), object].concat();
    if std::fs::write(&new, all).and_then(|_| std::fs::rename(&new, dir.join(key))).is_err() {
        let _ = std::fs::remove_file(&new);
        return;
    }
    let Ok(list) = std::fs::read_dir(&dir) else { return };
    let mut old: Vec<(SystemTime, PathBuf)> = list.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if old.len() > MOST {
        old.sort();
        old.truncate(MOST / 2);
        old.iter().for_each(|f| drop(std::fs::remove_file(&f.1)));
    }
}
/// What `-march=native` and the installed clang stand for here.
pub fn machine() -> Vec<u8> {
    let cpu = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let mut out: Vec<&str> = cpu.lines().take_while(|l| !l.is_empty()).filter(|l| ["vendor_id", "cpu family", "model", "stepping", "flags"].iter().any(|w| l.split('\t').next() == Some(w))).collect();
    let clang = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(if cfg!(windows) { "clang.exe" } else { "clang" })).find(|c| c.is_file()));
    let clang = clang.and_then(|c| Some(format!("{:?}{:?}", c.canonicalize().ok()?, c.metadata().ok().map(|m| (m.len(), m.modified().ok()))))).unwrap_or_default();
    out.push(&clang);
    out.join("\n").into_bytes()
}
