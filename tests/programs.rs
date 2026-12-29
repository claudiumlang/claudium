//! Runs every program in tests/ok through both backends and compares the output
//! with its `//> ` lines, and checks that every program in tests/fail is
//! rejected with its `//error ` text. Examples in the documentation are
//! compiled too.
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_claudium");

fn files(dir: &str, ext: &str) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
    let mut v: Vec<PathBuf> = std::fs::read_dir(root).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == ext)).collect();
    v.sort();
    v
}
/// Runs a command, stopping it after a minute.
fn run(mut c: Command) -> Output {
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).spawn().unwrap();
    let start = Instant::now();
    // Output of these programs fits in a pipe, so waiting first is safe.
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(60) {
            // With all it started: a program that goes on would keep the pipes open, and this
            // would wait for ever without saying which one it was.
            assert!(Command::new("kill").args(["-KILL", "--", &format!("-{}", child.id())]).status().unwrap().success());
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    child.wait_with_output().unwrap()
}
/// Checks all items on every CPU core and reports all failures together.
fn all<T: Sync>(items: &[T], check: impl Fn(&T) -> Result<(), String> + Sync) {
    let next = AtomicUsize::new(0);
    let bad = Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            s.spawn(|| {
                while let Some(x) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = check(x) {
                        bad.lock().unwrap().push(e);
                    }
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "{} of {} failed:\n\n{}", bad.len(), items.len(), bad.join("\n\n"));
}
fn marked(text: &str, mark: &str) -> Vec<String> {
    // The space at the end is not there if nothing follows.
    let line = |l: &str| l.trim_start().strip_prefix(mark).or((l.trim_start() == mark.trim_end()).then_some("")).map(|l| l.to_string());
    text.lines().filter_map(line).collect()
}

fn skipped(p: &Path, target: &str) -> bool {
    marked(&std::fs::read_to_string(p).unwrap(), "//skip ").iter().any(|l| l.split(' ').any(|w| w == target))
}

fn accepted(release: bool) {
    // With and without the memory check, which finds leaks and double frees.
    let runs: Vec<_> = files("tests/ok", "cld").into_iter().filter(|p| !skipped(p, "linux-x64")).flat_map(|p| [(p.clone(), false), (p, true)]).collect();
    all(&runs, |(p, check)| {
        let text = std::fs::read_to_string(p).unwrap();
        let mut c = Command::new(EXE);
        c.arg("run");
        if release {
            c.arg("--release");
        }
        if *check {
            c.arg("--check-memory");
        }
        c.current_dir(p.parent().unwrap()).arg(p.file_name().unwrap()).args(["one", "two words"]);
        let r = run(c);
        let want: String = marked(&text, "//> ").iter().map(|l| format!("{l}\n")).collect();
        let code: i32 = marked(&text, "//exit ").first().map_or(0, |c| c.trim().parse().unwrap());
        let (out, errs) = (String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        let stderr_ok = marked(&text, "//stderr ").iter().all(|l| errs.contains(l.as_str()));
        if out != want || r.status.code() != Some(code) || !stderr_ok {
            return Err(format!("{} (release: {release}, check: {check})\n--- expected (exit {code})\n{want}--- found (exit {:?})\n{out}{errs}", p.display(), r.status.code()));
        }
        Ok(())
    });
}
#[test]
fn everyday_builds() {
    accepted(false);
}
#[test]
fn release_builds() {
    accepted(true);
}

/// Runs what is built for another system, with whatever can: `start` and then the
/// program. `//skip NAME` in a file says that it makes no sense there.
fn here(program: &str) -> bool {
    let mut c = Command::new(program);
    c.arg("--version").stdout(Stdio::null()).stderr(Stdio::null());
    let yes = c.status().is_ok_and(|s| s.success());
    if !yes {
        skip(&format!("{program} is not here"));
    }
    yes
}
/// Says that a test could not run here. With CLAUDIUM_ALL=1 that is a failure, so that
/// nobody takes it for a success.
fn skip(why: &str) {
    assert!(std::env::var_os("CLAUDIUM_ALL").is_none(), "{why}");
    eprintln!("not tested: {why}");
}
fn elsewhere(target: &str, start: &[&str]) {
    let dir = std::env::temp_dir().join(format!("claudium-{target}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    run_there(target, start, files("tests/ok", "cld").into_iter().filter(|p| !skipped(p, target)).collect(), &dir);
    std::fs::remove_dir_all(&dir).unwrap();
}
/// Whole structs, given to a library in C and back. `make` builds it from values.c.
fn structs_there(target: &str, start: &[&str], library: &str, make: &[&[&str]]) {
    let dir = std::env::temp_dir().join(format!("claudium-values-{target}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c");
    std::fs::copy(from.join("values.c"), dir.join("values.c")).unwrap();
    for m in make {
        assert!(Command::new(m[0]).args(&m[1..]).current_dir(&dir).status().unwrap().success());
    }
    let file = dir.join("values.cld");
    std::fs::write(&file, std::fs::read_to_string(from.join("values.cld")).unwrap().replace("libvalues.so", library)).unwrap();
    run_there(target, start, vec![file], &dir);
    std::fs::remove_dir_all(&dir).unwrap();
}
const PLAIN: [&str; 4] = ["-O1", "-ffreestanding", "-fno-builtin", "-fno-stack-protector"];
fn run_there(target: &str, start: &[&str], files: Vec<PathBuf>, dir: &Path) {
    let all_files: Vec<_> = files.into_iter().flat_map(|p| [(p.clone(), false), (p, true)]).collect();
    all(&all_files, |(p, release)| {
        let text = std::fs::read_to_string(p).unwrap();
        let exe = dir.join(format!("{}{release}.exe", p.file_stem().unwrap().to_string_lossy()));
        let mut c = Command::new(EXE);
        c.arg("build").args(release.then_some("--release"));
        c.args(["--check-memory", "--target", target, "--out"]).arg(&exe).current_dir(p.parent().unwrap()).arg(p.file_name().unwrap());
        let r = run(c);
        if !r.status.success() {
            return Err(format!("{}: {}", p.display(), String::from_utf8_lossy(&r.stderr)));
        }
        // Otherwise qemu leaves a file behind for each program that crashes on purpose.
        let mut c = Command::new("sh");
        c.args(["-c", "ulimit -c 0; exec \"$@\"", "sh"]).args(start).arg(&exe).args(["one", "two words"]).current_dir(p.parent().unwrap()).env("WINEDEBUG", "-all").env("NODE_NO_WARNINGS", "1");
        let r = run(c);
        let want: String = marked(&text, "//> ").iter().map(|l| format!("{l}\n")).collect();
        let code: i32 = marked(&text, "//exit ").first().map_or(0, |c| c.trim().parse().unwrap());
        let (out, errs) = (String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        let stderr_ok = marked(&text, "//stderr ").iter().all(|l| errs.contains(l.as_str()));
        // The emulator dies like the program it runs.
        let ended = r.status.code().or(r.status.signal().map(|s| 128 + s));
        if out != want || ended != Some(code) || !stderr_ok {
            return Err(format!("{} for {target} (release: {release})\n--- expected (exit {code})\n{want}--- found (exit {:?})\n{out}{errs}", p.display(), r.status.code()));
        }
        Ok(())
    });
}
#[test]
fn on_arm64() {
    let qemu = qemu();
    if here(&qemu) {
        elsewhere("linux-arm64", &[&qemu]);
        // From the package `aarch64-linux-gnu-glibc`, or any other place.
        let c = std::env::var("CLAUDIUM_ARM64_LIBC").unwrap_or("/usr/aarch64-linux-gnu".into());
        if !Path::new(&c).join("lib/libc.so.6").exists() {
            skip(&format!("there are no C libraries for ARM64 in {c}"));
            return;
        }
        let start = [&qemu, "-L", &c];
        structs_there("linux-arm64", &start, "libvalues.so", &[&[&["clang", "--target=aarch64-linux-gnu"], &PLAIN[..], &["-fPIC", "-shared", "-nostdlib", "-fuse-ld=lld", "-Wl,-soname,libvalues.so", "-o", "libvalues.so", "values.c"]].concat()]);
        let dir = std::env::temp_dir().join(format!("claudium-arm-c-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        run_there("linux-arm64", &start, files("tests/ok", "cld").into_iter().filter(|p| ["address.cld", "callbacks.cld"].iter().any(|n| p.ends_with(n))).collect(), &dir);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
/// From the package `qemu-user-static`, or any other place.
fn qemu() -> String {
    std::env::var("CLAUDIUM_QEMU").unwrap_or("qemu-aarch64-static".into())
}
/// Not the real system, but programs made for it, with a stand-in for its library
/// that is compiled with Apple's headers. Those come with the package `zig`.
fn on_macos(target: &str, apple: &str, linux: &str, start: &[&str]) {
    let headers = std::env::var("CLAUDIUM_MACOS_HEADERS").unwrap_or("/usr/lib/zig/libc/include/any-darwin-any".into());
    if !Path::new(&headers).join("dirent.h").exists() {
        skip(&format!("there are no headers of macOS in {headers}"));
        return;
    }
    let dir = std::env::temp_dir().join(format!("claudium-stand-in-{target}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let (loader, object, library) = (at("loader"), at("system.o"), at("libSystem.dylib"));
    let own = Command::new("clang").arg("-print-resource-dir").output().unwrap().stdout;
    let own = format!("{}/include", String::from_utf8(own).unwrap().trim());
    let source = |name| format!("{}/tests/macos/{name}", env!("CARGO_MANIFEST_DIR"));
    let mut a = Command::new("clang");
    a.arg(format!("--target={linux}-linux-gnu")).args(PLAIN).args(["-static", "-nostdlib", "-fuse-ld=lld", "-o", &loader, &source("loader.c")]);
    let mut b = Command::new("clang");
    let cpu = format!("--target={apple}-apple-macosx11.0");
    b.arg(&cpu).args(PLAIN).args(["-nostdinc", "-isystem", &own, "-isystem", &headers, "-c", "-o", &object, &source("system.c")]);
    let mut c = Command::new("ld64.lld");
    c.args(["-arch", apple, "-platform_version", "macos", "11.0", "11.0", "-dylib", "-install_name", "/usr/lib/libSystem.B.dylib", "-o", &library, &object]);
    for mut c in [a, b, c] {
        assert!(c.status().unwrap().success());
    }
    let start = [start, &[&loader, &library]].concat();
    elsewhere(target, &start);
    structs_there(target, &start, "libvalues.dylib", &[
        &[&["clang", &cpu], &PLAIN[..], &["-c", "-o", "values.o", "values.c"]].concat(),
        &["ld64.lld", "-arch", apple, "-platform_version", "macos", "11.0", "11.0", "-dylib", "-install_name", "@executable_path/libvalues.dylib", "-o", "libvalues.dylib", "values.o", &library],
    ]);
    std::fs::remove_dir_all(&dir).unwrap();
}
#[test]
fn on_macos_x64() {
    on_macos("macos-x64", "x86_64", "x86_64", &[]);
}
#[test]
fn on_macos_arm64() {
    let qemu = qemu();
    if here(&qemu) {
        on_macos("macos-arm64", "arm64", "aarch64", &[&qemu]);
    }
}
#[test]
fn on_wasm() {
    if here("node") {
        elsewhere("wasm", &["node", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/wasi.mjs")]);
    }
}
#[test]
fn on_windows() {
    if here("wine") {
        elsewhere("windows", &["wine"]);
        structs_there("windows", &["wine"], "libvalues.dll", &[
            &[&["clang", "--target=x86_64-pc-windows-msvc"], &PLAIN[..], &["-c", "-o", "values.o", "values.c"]].concat(),
            &["lld-link", "/nologo", "/dll", "/noentry", "/nodefaultlib", "/out:libvalues.dll", "values.o"],
        ]);
    }
}

#[test]
fn rejected() {
    // One file holds many programs, each starting with its `//error ` line.
    let mut cases = vec![];
    for p in files("tests/fail", "cld") {
        for part in std::fs::read_to_string(&p).unwrap().split("//error ").skip(1) {
            let (want, code) = part.split_once('\n').unwrap();
            cases.push((p.file_name().unwrap().to_string_lossy().into_owned(), want.to_string(), code.to_string()));
        }
    }
    let dir = std::env::temp_dir().join(format!("claudium-fail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let numbered: Vec<_> = cases.iter().enumerate().collect();
    all(&numbered, |(i, (file, want, code))| {
        let f = dir.join(format!("{i}.cld"));
        std::fs::write(&f, code).unwrap();
        let mut c = Command::new(EXE);
        c.arg("check").arg(&f);
        let r = run(c);
        let errs = String::from_utf8_lossy(&r.stderr);
        // `//error 2:9 text`: the line, counted from the one below, and the column.
        let (at, text) = want.split_once(' ').unwrap();
        if r.status.code() != Some(1) || !errs.contains(text) || !errs.lines().any(|l| l.starts_with("  --> ") && l.ends_with(&format!(".cld:{at}"))) {
            return Err(format!("{file}: expected: {want}\n{code}--- found (exit {:?})\n{errs}", r.status.code()));
        }
        Ok(())
    });
    std::fs::remove_dir_all(&dir).unwrap();
}
