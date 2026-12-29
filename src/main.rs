//! The `claudium` command: finds source files, runs the compiler, reports errors.
mod apart;
mod asm;
mod blame;
mod cache;
mod ast;
mod doc;
mod dwarf;
mod fmt;
mod heap;
mod elf;
mod ir;
mod json;
mod lex;
mod llvm;
mod lower;
mod lsp;
mod outline;
mod pack;
mod parse;
mod everyday;
mod quicken;
mod run;
mod thin;
mod types;
mod x64;

use ast::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::rc::Rc;
use std::time::Instant;
use types::*;

const STD: &[(&str, &str)] = &[
    ("std/prelude", include_str!("../std/prelude.cld")),
    ("std/cookies", include_str!("../std/cookies.cld")),
    ("std/crypto", include_str!("../std/crypto.cld")),
    ("std/csv", include_str!("../std/csv.cld")),
    ("std/date", include_str!("../std/date.cld")),
    ("std/files", include_str!("../std/files.cld")),
    ("std/gzip", include_str!("../std/gzip.cld")),
    ("std/http", include_str!("../std/http.cld")),
    ("std/http2", include_str!("../std/http2.cld")),
    ("std/https", include_str!("../std/https.cld")),
    ("std/io", include_str!("../std/io.cld")),
    ("std/json", include_str!("../std/json.cld")),
    ("std/map", include_str!("../std/map.cld")),
    ("std/math", include_str!("../std/math.cld")),
    ("std/net", include_str!("../std/net.cld")),
    ("std/process", include_str!("../std/process.cld")),
    ("std/queue", include_str!("../std/queue.cld")),
    ("std/random", include_str!("../std/random.cld")),
    ("std/regex", include_str!("../std/regex.cld")),
    ("std/set", include_str!("../std/set.cld")),
    ("std/sorted", include_str!("../std/sorted.cld")),
    ("std/text", include_str!("../std/text.cld")),
    ("std/thread", include_str!("../std/thread.cld")),
    ("std/time", include_str!("../std/time.cld")),
    ("std/tasks", include_str!("../std/tasks.cld")),
    ("std/tls", include_str!("../std/tls.cld")),
    ("std/unicode", include_str!("../std/unicode.cld")),
];

#[global_allocator]
static HEAP: heap::Heap = heap::Heap;

const HELP: &str = "\
Claudium compiler

  claudium run FILE [ARGS...]    build and run
  claudium build FILE            build an executable
  claudium check FILE            look for errors only
  claudium test FILE             run the file's `test` blocks
  claudium bench FILE            measure the file's `bench` blocks, optimized
  claudium fmt FILES|FOLDERS     set spaces and indentation (--check: only list)
  claudium doc FILES|FOLDERS     describe what they offer, as Markdown
  claudium add NAME ADDRESS [VERSION]
                                 use a package from git
  claudium lsp                   the language server, started by editors
  claudium version

Options, before FILE:
  --release      optimize through LLVM (needs clang and lld)
  --portable     with --release: run on any x86-64 CPU since about 2009, not
                 only this kind
  --out PATH     with build: where to put the executable
  --debug        let gdb show variables; with --release: also keep what gdb and
                 perf need to show lines
  --time         show how long each step took
  --check-memory report memory still in use when `main` ends (slower)
  --lib          with build: make a shared library, `libNAME.so`, from the
                 functions marked `export`, and `libNAME.h` for C (needs clang)
  --target NAME  with build: for another system: linux-arm64, windows,
                 macos-arm64, macos-x64 or wasm (needs clang and lld)
  --bare         with build: make an object file, `NAME.o`, that needs no
                 operating system (needs clang)
  --keep-ir PATH with --release: also save the LLVM code
";

#[derive(Default)]
struct Opts {
    /// Files open in an editor, as they are there.
    open: HashMap<PathBuf, String>,
    release: bool,
    portable: bool,
    time: bool,
    check_memory: bool,
    kind: ir::Kind,
    os: ir::Os,
    debug: bool,
    out: Option<PathBuf>,
    keep: Option<PathBuf>,
}

fn main() -> ExitCode {
    // Deeply nested code recurses deeply; give the compiler room for it.
    let t = std::thread::Builder::new().stack_size(256 << 20).spawn(cli).unwrap();
    match t.join() {
        Ok(Ok(code)) => ExitCode::from(code),
        Ok(Err(msg)) => {
            eprintln!("{}", msg.trim_end());
            ExitCode::from(1)
        }
        Err(_) => {
            eprintln!("this is a bug in the compiler; please keep the program that caused it");
            ExitCode::from(2)
        }
    }
}

fn cli() -> Result<u8, String> {
    let mut args = std::env::args_os().skip(1);
    let cmd = args.next().map(|a| a.to_string_lossy().into_owned()).unwrap_or_default();
    match cmd.as_str() {
        "run" | "build" | "check" | "test" | "bench" => {}
        "lsp" => return lsp::serve(),
        "doc" => return document(args.map(PathBuf::from).collect()),
        "add" => {
            let a: Vec<String> = args.map(|a| a.to_string_lossy().into_owned()).collect();
            if a.len() != 2 && a.len() != 3 {
                return Err("usage: claudium add NAME ADDRESS [VERSION]".into());
            }
            return pack::add(&a[0], &a[1], a.get(2).map(|v| v.as_str())).map(|_| 0);
        }
        "fmt" => return format_files(args.map(PathBuf::from).collect()),
        "version" | "--version" | "-V" => {
            println!("claudium {}", env!("CARGO_PKG_VERSION"));
            return Ok(0);
        }
        "help" | "--help" | "-h" | "" => {
            print!("{HELP}");
            return Ok(0);
        }
        _ => return Err(format!("unknown command `{cmd}`; try `claudium help`")),
    }
    let mut o = Opts { os: ir::Os::HERE, ..Opts::default() };
    let file = loop {
        let Some(a) = args.next() else { return Err(format!("usage: claudium {cmd} FILE")) };
        let mut path = |name: &str| args.next().map(PathBuf::from).ok_or(format!("{name} needs a path"));
        match a.to_str() {
            Some("--release") => o.release = true,
            Some("--portable") => o.portable = true,
            Some("--time") => o.time = true,
            Some("--check-memory") => o.check_memory = true,
            Some("--debug") => o.debug = true,
            Some("--target") if cmd == "build" || cmd == "check" => {
                o.os = match path("--target")?.to_str() {
                    Some("linux-x64") => ir::Os::Linux,
                    Some("linux-arm64") => ir::Os::Arm64,
                    Some("windows") => ir::Os::Windows,
                    Some("wasm") => ir::Os::Wasm,
                    Some("macos-arm64") => ir::Os::MacArm,
                    Some("macos-x64") => ir::Os::MacX64,
                    _ => return Err("--target needs one of linux-x64, linux-arm64, windows, macos-arm64, macos-x64, wasm".into()),
                }
            }
            Some("--lib") if cmd == "build" => o.kind = ir::Kind::Library,
            Some("--bare") if cmd == "build" => o.kind = ir::Kind::Bare,
            Some("--out" | "-o") => o.out = Some(path("--out")?),
            Some("--keep-ir") => o.keep = Some(path("--keep-ir")?),
            Some(x) if x.starts_with('-') => return Err(format!("unknown option `{x}`; try `claudium help`")),
            _ => break PathBuf::from(a),
        }
    };
    o.release |= cmd == "bench";
    if o.os != ir::Os::Linux && o.kind != ir::Kind::Program {
        return Err("--lib and --bare only work for Linux on x86-64".into());
    }
    if ir::Os::HERE != ir::Os::Linux && o.kind == ir::Kind::Library {
        return Err("--lib only works on Linux on x86-64".into());
    }
    let rest: Vec<_> = args.collect();
    if cmd != "run" && !rest.is_empty() {
        return Err(format!("unexpected `{}`; options go before the file", rest[0].to_string_lossy()));
    }
    let start = Instant::now();
    let (module, tests) = front(&file, &cmd, &o)?;
    // The process ends soon, which frees all of it at once.
    let mut module = std::mem::ManuallyDrop::new(module);
    if o.time {
        eprintln!("{:>9.2} ms  read and check", start.elapsed().as_secs_f64() * 1e3);
    }
    match cmd.as_str() {
        "check" => Ok(0),
        "build" => {
            let out = match &o.out {
                Some(p) => p.clone(),
                None => {
                    let name = file.file_stem().ok_or("the file has no name")?.to_string_lossy();
                    PathBuf::from(match o.kind {
                        ir::Kind::Program if o.os == ir::Os::Windows => format!("{name}.exe"),
                        ir::Kind::Program if o.os == ir::Os::Wasm => format!("{name}.wasm"),
                        ir::Kind::Program => name.into_owned(),
                        ir::Kind::Library => format!("lib{name}.so"),
                        ir::Kind::Bare => format!("{name}.o"),
                    })
                }
            };
            produce(&mut module, &o, &out)?;
            Ok(0)
        }
        _ => {
            let dir = Temp::new()?;
            let exe = dir.0.join(if cfg!(windows) { "program.exe" } else { "program" });
            produce(&mut module, &o, &exe)?;
            if cmd == "test" {
                return run_tests(&exe, &tests);
            }
            if cmd == "bench" {
                return run_benches(&exe, &tests);
            }
            let mut running = Command::new(&exe).args(rest).spawn().map_err(|e| format!("cannot start the program: {e}"))?;
            // Linux keeps what runs, so the file can go now. Ctrl-C ends this process too, and
            // would leave it behind.
            #[cfg(target_os = "linux")]
            drop(dir);
            let s = running.wait().map_err(|e| format!("cannot wait for the program: {e}"))?;
            let signal = killed_by(&s);
            if signal == 11 {
                // On Linux, programs tell themselves when they are out of stack.
                eprintln!("{}", if cfg!(target_os = "linux") { "the program crashed (signal 11)" } else { "the program crashed: it probably ran out of stack from endless recursion" });
            }
            // Windows has exit codes of 32 bits, and `ExitCode` holds only 8.
            #[cfg(windows)]
            if let Some(code) = s.code() {
                drop(dir);
                std::process::exit(code);
            }
            Ok(s.code().unwrap_or(128 + signal) as u8)
        }
    }
}

/// The number of the signal that ended a program, or 0. Windows has none.
#[cfg(unix)]
fn killed_by(s: &std::process::ExitStatus) -> i32 {
    std::os::unix::process::ExitStatusExt::signal(s).unwrap_or(0)
}
#[cfg(not(unix))]
fn killed_by(_: &std::process::ExitStatus) -> i32 {
    0
}
/// Formats files, and all `.cld` files in folders. With `--check`, only lists
/// those that would change.
fn format_files(mut paths: Vec<PathBuf>) -> Result<u8, String> {
    let check = paths.iter().position(|p| p.as_os_str() == "--check").map(|i| paths.remove(i)).is_some();
    if let Some(p) = paths.iter().find(|p| p.to_string_lossy().starts_with('-')) {
        return Err(format!("unknown option `{}`; try `claudium help`", p.display()));
    }
    if paths.is_empty() {
        return Err("usage: claudium fmt [--check] FILES OR FOLDERS".into());
    }
    let mut changed = 0;
    let mut bad = String::new();
    for p in source_files(paths)? {
        let shown = p.display();
        let text = std::fs::read_to_string(&p).map_err(|e| format!("cannot read {shown}: {e}"))?;
        match fmt::format(&text, 0) {
            Ok(new) if new != text => {
                changed += 1;
                println!("{shown}");
                if !check {
                    save(&p, &new).map_err(|e| format!("cannot write {shown}: {e}"))?;
                }
            }
            Ok(_) => {}
            Err(e) => bad += &show(&Loaded { names: vec![shown.to_string()], texts: vec![text], is_std: vec![], ..Loaded::default() }, &e),
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    Ok((check && changed > 0) as u8)
}
/// Writes a file so that it has its old contents or all of the new ones, even when the disk
/// is full or the power fails halfway.
fn save(p: &Path, text: &str) -> std::io::Result<()> {
    // Where a link leads, as the link itself should stay.
    let p = p.canonicalize().unwrap_or(p.to_path_buf());
    let temp = p.with_file_name(format!(".{}.{}", p.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
    let mut new = std::fs::OpenOptions::new();
    new.write(true).create_new(true);
    let old = std::fs::metadata(&p).ok();
    #[cfg(unix)]
    if old.is_some() {
        std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
    }
    let mut f = match new.open(&temp) {
        Ok(f) => f,
        // The file may be changed, but nothing may be added to its folder.
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && old.is_some() => return std::fs::write(&p, text),
        Err(e) => return Err(e),
    };
    let r = (|| {
        f.write_all(text.as_bytes())?;
        if let Some(old) = old {
            #[cfg(unix)]
            {
                use std::os::unix::fs::{fchown, MetadataExt};
                // Only an administrator can give files away, and only then it matters.
                let _ = fchown(&f, Some(old.uid()), Some(old.gid()));
            }
            f.set_permissions(old.permissions())?;
        }
        f.sync_all()?;
        drop(f);
        std::fs::rename(&temp, &p)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    r
}
/// The files, with folders replaced by the `.cld` files in them. Hidden folders
/// are left out.
fn source_files(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    let mut out = vec![];
    for p in paths {
        if !p.is_dir() {
            out.push(p);
            continue;
        }
        let list = std::fs::read_dir(&p).map_err(|e| format!("cannot read {}: {e}", p.display()))?;
        let mut inside: Vec<PathBuf> = list.filter_map(|e| Some(e.ok()?.path())).collect();
        inside.retain(|q| !q.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) && !q.is_symlink() && (q.is_dir() || q.extension().is_some_and(|x| x == "cld")));
        inside.sort();
        out.extend(source_files(inside)?);
    }
    Ok(out)
}

/// A private folder, removed when done.
struct Temp(PathBuf);
impl Temp {
    fn new() -> Result<Temp, String> {
        #[allow(unused_mut)]
        let mut make = std::fs::DirBuilder::new();
        // On Windows each person has a folder for these anyway.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        for n in 0..1000 {
            let p = std::env::temp_dir().join(format!("claudium-{}-{n}", std::process::id()));
            match make.create(&p) {
                Ok(()) => return Ok(Temp(p)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("cannot create {}: {e}", p.display())),
            }
        }
        Err("cannot create a temporary folder".into())
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_tests(exe: &Path, tests: &[String]) -> Result<u8, String> {
    let mut failed = 0;
    for (i, name) in tests.iter().enumerate() {
        let r = Command::new(exe).arg(i.to_string()).output().map_err(|e| format!("cannot start the tests: {e}"))?;
        if r.status.success() {
            println!("ok    {name}");
        } else {
            failed += 1;
            println!("FAIL  {name}");
            for l in [&r.stdout, &r.stderr] {
                String::from_utf8_lossy(l).lines().for_each(|l| println!("      {l}"));
            }
        }
    }
    println!("{} passed, {failed} failed", tests.len() - failed);
    Ok((failed > 0) as u8)
}

fn run_benches(exe: &Path, names: &[String]) -> Result<u8, String> {
    let wide = names.iter().map(|n| n.chars().count()).max().unwrap_or(0);
    for (i, name) in names.iter().enumerate() {
        let r = Command::new(exe).arg(i.to_string()).output().map_err(|e| format!("cannot start the benchmarks: {e}"))?;
        let out = String::from_utf8_lossy(&r.stdout);
        if !r.status.success() {
            return Err(format!("{name} failed\n{out}{}", String::from_utf8_lossy(&r.stderr)));
        }
        // What the benchmark itself prints comes before the result.
        println!("{name:wide$}  {:>12}", out.lines().last().unwrap_or(""));
    }
    if names.is_empty() {
        println!("no benchmarks; write some as `bench \"name\" {{ keep(work()) }}`");
    }
    Ok(0)
}
/// Describes files, folders and library files such as `std/time`.
fn document(paths: Vec<PathBuf>) -> Result<u8, String> {
    if paths.is_empty() {
        let all = STD.iter().map(|s| s.0).collect::<Vec<_>>().join(", ");
        return Err(format!("usage: claudium doc FILES OR FOLDERS\nThe library: {all}"));
    }
    let mut out = String::new();
    for p in source_files(paths)? {
        let name = p.with_extension("").display().to_string();
        let text = match STD.iter().find(|s| s.0 == name && !p.exists()) {
            Some(s) => s.1.to_string(),
            None => std::fs::read_to_string(&p).map_err(|e| format!("cannot read {}: {e}", p.display()))?,
        };
        let md = doc::markdown(&name, &text).map_err(|e| show(&Loaded { names: vec![p.display().to_string()], texts: vec![text], is_std: vec![], ..Loaded::default() }, &e))?;
        if !out.is_empty() {
            out.push('\n');
        }
        out += &md;
    }
    use std::io::Write;
    // Whoever reads it may stop early, as `head` does.
    let _ = std::io::stdout().write_all(out.as_bytes());
    Ok(0)
}

/// Turns a checked program into an executable file.
fn produce(m: &mut ir::Module, o: &Opts, out: &Path) -> Result<(), String> {
    let t = Instant::now();
    asm::assemble(m)?;
    let shown = out.display();
    // `claudium build notes.cld` must not wipe out an unrelated file `notes`.
    if let Ok(old) = std::fs::File::open(out) {
        use std::io::Read;
        let mut head = vec![];
        old.take(4).read_to_end(&mut head).map_err(|e| format!("cannot replace {shown}: {e}"))?;
        if !head.is_empty() && head != b"\x7fELF" && head != b"\0asm" && head != b"\xCF\xFA\xED\xFE" && !head.starts_with(b"MZ") {
            return Err(format!("{shown} exists and is not a program, so it was left alone; choose another name with --out"));
        }
    }
    if !o.release && m.kind == ir::Kind::Program && m.os == ir::Os::Linux {
        everyday::improve(m);
        let code = x64::compile(m);
        let bytes = elf::link(m, code)?;
        if o.time {
            eprintln!("{:>9.2} ms  generate code", t.elapsed().as_secs_f64() * 1e3);
        }
        let t = Instant::now();
        let _ = std::fs::remove_file(out);
        let mut new = std::fs::OpenOptions::new();
        new.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o755);
        let mut f = new.open(out).map_err(|e| format!("cannot write {shown}: {e}"))?;
        f.write_all(&bytes).map_err(|e| format!("cannot write {shown}: {e}"))?;
        if o.time {
            eprintln!("{:>9.2} ms  write {} KB", t.elapsed().as_secs_f64() * 1e3, bytes.len() / 1024);
        }
        return Ok(());
    }
    if ir::Os::HERE != ir::Os::Linux && m.os == ir::Os::Linux && !m.libs.is_empty() {
        return Err(format!("the library `{}` can only be linked on Linux on x86-64; build there, or without --release", m.libs[0]));
    }
    let dir = Temp::new()?;
    // Programs for other systems run on other computers, and on Windows and macOS they are
    // mostly made for other people.
    let cpu = match m.os {
        ir::Os::Arm64 => "-march=armv8-a",
        ir::Os::Wasm => "-msimd128",
        ir::Os::MacArm => "-mcpu=apple-m1",
        ir::Os::Linux if !o.portable && m.kind != ir::Kind::Bare && ir::Os::HERE == ir::Os::Linux => "-march=native",
        _ => "-march=x86-64-v2",
    };
    // Three quarters of this CPU's largest cache.
    let past_cache = if cpu == "-march=native" && has_avx2() {
        let sizes = (0..8).filter_map(|i| std::fs::read_to_string(format!("/sys/devices/system/cpu/cpu0/cache/index{i}/size")).ok());
        Some(sizes.filter_map(|s| s.trim().strip_suffix('K')?.parse::<u64>().ok()).max().map_or(u64::MAX, |k| k * 768))
    } else {
        None
    };
    if !m.debug {
        blame::blame(m);
    }
    if o.release {
        if !m.debug {
            thin::thin(m);
        }
        quicken::quicken(m);
        if !m.debug {
            outline::outline(m);
        }
    }
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let texts = llvm::emit(m, cores, past_cache);
    if let Some(k) = &o.keep {
        // Like the program itself, this must not wipe out something else.
        if std::fs::read(k).is_ok_and(|old| !old.is_empty() && !old.starts_with(llvm::MARK.as_bytes())) {
            return Err(format!("{} exists and was not made by --keep-ir, so it was left alone; choose another name", k.display()));
        }
        std::fs::write(k, texts.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join("\n; ---- next part ----\n")).map_err(|e| format!("cannot write {}: {e}", k.display()))?;
    }
    // One clang per part.
    let mut objs = vec![];
    let mut jobs = vec![];
    let machine = if texts.iter().any(|t| t.1) { cache::machine() } else { vec![] };
    for (i, (text, apart)) in texts.iter().enumerate() {
        let (ll, obj) = (dir.0.join(format!("{i}.ll")), dir.0.join(format!("{i}.o")));
        let mut cc = Command::new("clang");
        cc.args([if o.release { "-O3" } else { "-O1" }, cpu, "-ffp-contract=off", "-Wno-override-module", "-c"]).arg(&ll).arg("-o").arg(&obj);
        match m.os {
            ir::Os::Arm64 => drop(cc.args([format!("--target={}", llvm::triple(m.os)).as_str(), "-mno-outline-atomics", "-fno-pic"])),
            ir::Os::Linux | ir::Os::Windows | ir::Os::MacArm | ir::Os::MacX64 => drop(cc.arg(format!("--target={}", llvm::triple(m.os)))),
            ir::Os::Wasm => drop(cc.args([format!("--target={}", llvm::triple(m.os)).as_str(), "-mbulk-memory", "-mnontrapping-fptoint", "-msign-ext"])),
        }
        // These CPUs fetch 32 bytes at a time, from a multiple of 32. A small loop across such
        // a border was up to 16 % slower, and its place was a matter of luck.
        if matches!(m.os, ir::Os::Linux | ir::Os::Windows | ir::Os::MacX64) {
            cc.arg("-falign-loops=32");
        }
        match m.kind {
            ir::Kind::Program => {}
            ir::Kind::Library => drop(cc.arg("-fPIC")),
            ir::Kind::Bare => drop(cc.args(["-ffreestanding", "-mno-red-zone", "-fno-pic"])),
        }
        objs.push(obj.clone());
        // The files have other names each time.
        let options: Vec<&str> = cc.get_args().filter(|a| *a != ll.as_os_str() && *a != obj.as_os_str()).filter_map(|a| a.to_str()).collect();
        let key = apart.then(|| cache::key(&[options.join(" ").as_bytes(), &machine, text.as_bytes()]));
        if let Some(old) = key.as_ref().and_then(|k| cache::get(k)) {
            std::fs::write(&obj, old).map_err(|e| format!("cannot write {}: {e}", obj.display()))?;
            continue;
        }
        std::fs::write(&ll, text).map_err(|e| format!("cannot write {}: {e}", ll.display()))?;
        jobs.push((text.len(), std::sync::Mutex::new(cc), obj, key));
    }
    // As many at a time as there are cores, the longest first, so that none of those is left
    // for the end.
    jobs.sort_by_key(|j| usize::MAX - j.0);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut result = Ok(());
        while let Some((_, cc, obj, key)) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            let one = tool(&mut cc.lock().unwrap(), "clang");
            if let (Ok(()), Some(k), Ok(new)) = (&one, key, std::fs::read(obj)) {
                cache::put(k, &new);
            }
            result = result.and(one);
        }
        result
    };
    std::thread::scope(|s| {
        let all: Vec<_> = (0..cores.min(jobs.len())).map(|_| s.spawn(work)).collect();
        // Wait for all of them, so none is left running after a failure.
        all.into_iter().map(|j| j.join().unwrap()).fold(Ok(()), Result::and)
    })?;
    if o.time {
        eprintln!("{:>9.2} ms  optimize", t.elapsed().as_secs_f64() * 1e3);
    }
    let t = Instant::now();
    if m.os == ir::Os::Windows {
        let mut ld = Command::new("lld-link");
        // Only the name of the debug file goes in, not the folder it was built in.
        ld.args(["/pdbaltpath:%_PDB%", "/nologo", "/entry:cl_start", "/subsystem:console", "/nodefaultlib", "/opt:ref", "/stack:8388608", if m.debug { "/debug" } else { "/debug:none" }]);
        ld.arg(format!("/out:{shown}")).args(&objs);
        let mut libs: Vec<&str> = m.exts.iter().map(|e| e.lib.as_str()).collect();
        libs.sort();
        libs.dedup();
        for (i, l) in libs.into_iter().enumerate() {
            // The names are all the linker needs to know about a library.
            let (def, lib) = (dir.0.join(format!("{i}.def")), dir.0.join(format!("{i}.lib")));
            let file = match l {
                _ if l.contains('.') => l.rsplit('/').next().unwrap().to_string(),
                _ => file_of(m.os, l),
            };
            let names: Vec<&str> = m.exts.iter().filter(|e| e.lib == l).map(|e| e.name.as_str()).collect();
            std::fs::write(&def, format!("LIBRARY \"{file}\"\nEXPORTS\n{}\n", names.join("\n"))).map_err(|e| e.to_string())?;
            let mut dt = Command::new("llvm-dlltool");
            dt.args(["-m", "i386:x86-64", "-d"]).arg(&def).arg("-l").arg(&lib);
            tool(&mut dt, "llvm-dlltool")?;
            ld.arg(lib);
        }
        tool(&mut ld, "lld-link")?;
    } else if m.os.mac() {
        // The names are all the linker needs to know about a library. Some are used by
        // LLVM and for variables of a thread.
        let arch = if m.os == ir::Os::MacArm { "arm64" } else { "x86_64" };
        let mut ld = Command::new("ld64.lld");
        ld.args(["-arch", arch, "-platform_version", "macos", "11.0", "11.0", "-dead_strip", "-o"]).arg(out).args(&objs);
        let mut all = by_file(m);
        let own = all.entry(file_of(m.os, "c")).or_default();
        own.extend(llvm::HELPED.iter().chain(&["bzero", "__bzero", "memset_pattern16", "_tlv_bootstrap"]).map(|n| n.to_string()));
        for (i, (file, mut names)) in all.into_iter().enumerate() {
            names.iter_mut().for_each(|n| *n = format!("'_{n}'"));
            if file.ends_with("libSystem.B.dylib") {
                names.push("dyld_stub_binder".into());
            }
            names.sort();
            names.dedup();
            let tbd = dir.0.join(format!("{i}.tbd"));
            std::fs::write(&tbd, format!("--- !tapi-tbd\ntbd-version: 4\ntargets: [ {arch}-macos ]\ninstall-name: '{file}'\nexports:\n  - targets: [ {arch}-macos ]\n    symbols: [ {} ]\n...\n", names.join(", "))).map_err(|e| e.to_string())?;
            ld.arg(tbd);
        }
        if !m.debug {
            ld.args(["-x", "-S"]);
        }
        tool(&mut ld, "ld64.lld")?;
    } else if m.os == ir::Os::Wasm {
        let mut ld = Command::new("wasm-ld");
        ld.args(["-z", "stack-size=8388608", "--stack-first", "--gc-sections"]).arg(if m.debug { "-O1" } else { "-s" });
        ld.args(m.funcs.iter().filter(|f| f.export).map(|f| format!("--export={}", f.name)));
        ld.arg("-o").arg(out).args(&objs);
        tool(&mut ld, "wasm-ld")?;
    } else if m.kind == ir::Kind::Bare {
        // One object file, whose names other than the exported ones are gone.
        let mut ld = Command::new("ld.lld");
        ld.args(["-r", "-o"]).arg(out).args(&objs);
        tool(&mut ld, "ld.lld")?;
    } else if m.os == ir::Os::Arm64 && !m.libs.is_empty() {
        let mut ld = Command::new("ld.lld");
        ld.args([if m.debug { "-O1" } else { "-s" }, "--gc-sections", "--dynamic-linker=/lib/ld-linux-aarch64.so.1", "--allow-shlib-undefined", "-o"]).arg(out).args(&objs);
        let mut all = by_file(m);
        all.entry(file_of(m.os, "c")).or_default().push("__libc_start_main".into());
        for (i, (file, names)) in all.into_iter().enumerate() {
            if file.contains('/') {
                elf::sonames(&file)?;
                let (dir, name) = file.rsplit_once('/').unwrap();
                ld.arg(format!("-L{dir}")).arg(format!("-l:{name}")).arg(format!("-rpath={dir}")).arg("-rpath=$ORIGIN");
                continue;
            }
            // A library with nothing but the names, in place of the one over there.
            let at = |end: &str| dir.0.join(format!("lib{i}.{end}"));
            let text: String = names.iter().map(|n| format!(".globl {n}\n.type {n}, %function\n{n}:\n")).collect();
            std::fs::write(at("s"), text).map_err(|e| e.to_string())?;
            let mut cc = Command::new("clang");
            cc.args(["--target=aarch64-linux-gnu", "-c"]).arg(at("s")).arg("-o").arg(at("o"));
            tool(&mut cc, "clang")?;
            let mut so = Command::new("ld.lld");
            so.args(["-shared", "-m", "aarch64linux", "-soname", &file]).arg(at("o")).arg("-o").arg(at("so"));
            tool(&mut so, "ld.lld")?;
            ld.arg(at("so"));
        }
        tool(&mut ld, "ld.lld")?;
    } else if m.libs.is_empty() {
        let mut ld = Command::new("ld.lld");
        ld.args([if m.debug { "-O1" } else { "-s" }, "--gc-sections", "-o"]).arg(out).args(&objs);
        tool(&mut ld, "ld.lld")?;
    } else {
        let mut ld = Command::new("clang");
        ld.args(["-fuse-ld=lld", if m.debug { "-g" } else { "-s" }, "-o"]).arg(out).args(&objs);
        if m.kind == ir::Kind::Library {
            // It must stay: threads that were in here come back when they end.
            ld.args(["-shared", "-Wl,--gc-sections", "-Wl,-z,nodelete"]);
        }
        for l in &m.libs {
            elf::sonames(l)?;
            match l.rsplit_once('/') {
                // Looked for where it was, then next to the program.
                Some((dir, name)) => ld.arg(format!("-L{dir}")).arg(format!("-l:{name}")).args(["-Xlinker", "-rpath", "-Xlinker", dir, "-Wl,-rpath,$ORIGIN"]),
                _ => ld.arg(format!("-l{l}")),
            };
        }
        tool(&mut ld, "clang")?;
    }
    if m.kind == ir::Kind::Library {
        let h = out.with_extension("h");
        // Never replace a header that someone else wrote.
        if std::fs::read_to_string(&h).is_ok_and(|t| !t.starts_with("// Made by claudium")) {
            return Err(format!("{} exists and was not made by claudium, so it was left alone; choose another name with --out", h.display()));
        }
        std::fs::write(&h, &m.header).map_err(|e| format!("cannot write {}: {e}", h.display()))?;
    }
    if o.time {
        eprintln!("{:>9.2} ms  link", t.elapsed().as_secs_f64() * 1e3);
    }
    Ok(())
}
/// The file of a library on another system.
fn file_of(os: ir::Os, l: &str) -> String {
    let brew = if os == ir::Os::MacArm { "/opt/homebrew" } else { "/usr/local" };
    match (os, l) {
        (ir::Os::Windows, "c" | "m") => "msvcrt.dll".into(),
        (ir::Os::Windows, "ssl" | "crypto") => format!("lib{l}-3-x64.dll"),
        (ir::Os::Windows, _) => format!("{l}.dll"),
        (ir::Os::Arm64, "" | "c") => "libc.so.6".into(),
        (ir::Os::Arm64, "m") => "libm.so.6".into(),
        (ir::Os::Arm64, "ssl" | "crypto") => format!("lib{l}.so.3"),
        (ir::Os::MacArm | ir::Os::MacX64, "" | "c" | "m") => "/usr/lib/libSystem.B.dylib".into(),
        // macOS has none for others to use; this one comes from Homebrew.
        (ir::Os::MacArm | ir::Os::MacX64, "ssl" | "crypto") => format!("{brew}/opt/openssl@3/lib/lib{l}.3.dylib"),
        (ir::Os::MacArm | ir::Os::MacX64, _) => match l.strip_suffix(".framework") {
            Some(name) => format!("/System/Library/Frameworks/{l}/{name}"),
            None if l.starts_with(['/', '@']) => l.into(),
            None => format!("/usr/lib/lib{l}.dylib"),
        },
        _ => l.into(),
    }
}
/// The files of all libraries used, each with the names it is used for.
fn by_file(m: &ir::Module) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut all = std::collections::BTreeMap::<_, Vec<String>>::new();
    for e in &m.exts {
        all.entry(file_of(m.os, &e.lib)).or_default().push(llvm::c_name(m, e));
    }
    all
}
fn tool(c: &mut Command, name: &str) -> Result<(), String> {
    match c.output() {
        Ok(r) if r.status.success() => Ok(()),
        Ok(r) => Err(format!("{name} failed:\n{}", String::from_utf8_lossy(&r.stderr))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("this build needs `{name}`, which was not found. Install the clang and lld packages{}", if ir::Os::HERE == ir::Os::Linux { ", or build for this system without --release" } else { "" }))
        }
        Err(e) => Err(format!("cannot run {name}: {e}")),
    }
}

#[derive(Default)]
struct Loaded {
    /// Where each file is, and what it is called in messages.
    paths: Vec<PathBuf>,
    names: Vec<String>,
    /// The files that each one imports.
    links: Vec<Vec<u32>>,
    notes: Option<Rc<RefCell<lsp::Notes>>>,
    texts: Vec<String>,
    is_std: Vec<bool>,
    /// Which files come from packages.
    from_others: Vec<bool>,
}

/// What stands between the library and another system.
fn os_text(os: ir::Os) -> &'static str {
    match os {
        ir::Os::Linux => "",
        ir::Os::Arm64 => include_str!("../std/os/arm64.cld"),
        ir::Os::Windows => include_str!("../std/os/windows.cld"),
        ir::Os::Wasm => include_str!("../std/os/wasm.cld"),
        ir::Os::MacArm | ir::Os::MacX64 => include_str!("../std/os/macos.cld"),
    }
}

/// Reads the program with everything it imports, and checks it.
fn front(file: &Path, cmd: &str, o: &Opts) -> Result<(ir::Module, Vec<String>), String> {
    let mut l = Loaded::default();
    match load(&mut l, file, cmd, o) {
        Ok(r) => {
            if let (Ok((m, _)), "check") = (&r, cmd) {
                let of: Vec<String> = m.unchecked.iter().filter(|u| !l.from_others[u.1.file as usize]).map(|(n, p)| format!("`{n}` ({}:{})", l.names[p.file as usize], p.line)).collect();
                if !of.is_empty() {
                    eprintln!("note: nobody calls these generic functions, so what is in them was not checked: {}", of.join(", "));
                }
            }
            r.map_err(|e| e.iter().map(|e| show(&l, e)).collect::<Vec<_>>().join("\n"))
        }
        Err(e) => Err(show(&l, &e)),
    }
}
type Checked = Result<(ir::Module, Vec<String>), Vec<Error>>;

fn load(l: &mut Loaded, file: &Path, cmd: &str, o: &Opts) -> Res<Checked> {
    let mut t = Types::new();
    let mut ids: HashMap<PathBuf, u32> = HashMap::new();
    let mut libs: Vec<String> = vec![];
    // Those that a file of the program itself names, which may count on their being there.
    let mut wanted: Vec<String> = vec!["c".into()];
    let mut tests = vec![];
    // (path, who asked for it)
    let mut queue: Vec<(PathBuf, Option<Pos>)> = vec![("std/prelude".into(), None), (file.to_path_buf(), None)];
    let mut links: Vec<Vec<(Pos, PathBuf)>> = vec![];
    // The folders of packages in use, with the names they go by.
    let mut packs: Vec<(PathBuf, String)> = vec![];
    let mut lists: HashMap<PathBuf, Vec<pack::Package>> = HashMap::new();
    let mut i = 0;
    while i < queue.len() {
        let (path, asked) = queue[i].clone();
        let builtin = STD.iter().find(|s| Path::new(s.0) == path && i != 1);
        let text = match builtin {
            Some(s) if i == 0 => format!("{}{}", s.1, os_text(o.os)),
            Some(s) => s.1.to_string(),
            None if o.open.contains_key(&path) => o.open[&path].clone(),
            None => match std::fs::read(&path) {
                Ok(b) => String::from_utf8(b).map_err(|_| Error { pos: asked.unwrap_or_default(), msg: format!("{} is not UTF-8 text", path.display()), help: None })?,
                Err(e) => return err(asked.unwrap_or(Pos { file: u32::MAX, line: 0, col: 0 }), format!("cannot read {}: {e}", path.display())),
            },
        };
        let id = i as u32;
        let pack = packs.iter().find(|p| path.starts_with(&p.0)).cloned();
        l.names.push(match &pack {
            Some((dir, name)) => format!("{name}/{}", path.strip_prefix(dir).unwrap().display()),
            None if builtin.is_some() => format!("{}.cld", path.display()),
            None => path.display().to_string(),
        });
        l.is_std.push(builtin.is_some());
        l.from_others.push(pack.is_some());
        l.paths.push(path.clone());
        l.texts.push(text);
        ids.insert(path.clone(), id);
        let f = parse::parse(&l.texts[i], id, builtin.is_some())?;
        let mut wants = vec![];
        for (pos, name) in f.imports {
            let p = if name.starts_with("std/") {
                if !STD.iter().any(|s| s.0 == name) {
                    let all = STD[1..].iter().map(|s| s.0).collect::<Vec<_>>().join(", ");
                    return err_help(pos, format!("there is no library file \"{name}\""), format!("there are: {all}"));
                }
                let missing: &[&str] = match o.os {
                    ir::Os::Wasm => &["std/net", "std/http", "std/http2", "std/https", "std/cookies", "std/tls", "std/process", "std/thread", "std/tasks"],
                    _ => &[],
                };
                if missing.contains(&name.as_str()) {
                    return err(pos, format!("\"{name}\" does not work on this system yet"));
                }
                PathBuf::from(name)
            } else {
                let here = path.parent().unwrap_or(Path::new(""));
                // Packages have a list of their own.
                let list = match &pack {
                    Some((dir, _)) => Some(dir.join(pack::LIST)).filter(|p| p.is_file()),
                    None => pack::find(here),
                };
                let known = match &list {
                    Some(f) if !lists.contains_key(f) => {
                        let all = pack::read(f).map_err(|m| Error { pos, msg: m, help: None })?;
                        lists.entry(f.clone()).or_insert(all).clone()
                    }
                    Some(f) => lists[f].clone(),
                    None => vec![],
                };
                let (first, rest) = name.split_once('/').unwrap_or((&name, "lib"));
                let p = match known.iter().find(|p| p.name == first) {
                    Some(p) => {
                        let dir = pack::folder(p).map_err(|m| Error { pos, msg: m, help: None })?;
                        if !packs.iter().any(|q| q.0 == dir) {
                            packs.push((dir.clone(), p.name.clone()));
                        }
                        dir.join(format!("{rest}.cld"))
                    }
                    None => here.join(format!("{name}.cld")),
                };
                if (pack.is_some() || p.starts_with(packs.last().map_or(Path::new("//"), |p| &p.0))) && Path::new(&name).components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
                    return err(pos, "a package can only import its own files and other packages");
                }
                // One file reached by two routes is still one file.
                match queue.iter().find(|q| q.0 == p || same_file(&q.0, &p)) {
                    Some(q) => q.0.clone(),
                    None => p,
                }
            };
            if !queue.iter().any(|q| q.0 == p) {
                queue.push((p.clone(), Some(pos)));
            }
            wants.push((pos, p));
        }
        links.push(wants);
        let mut scope: HashMap<Sym, Def> = HashMap::new();
        let mut add = |n: Sym, d: Def, pos: Pos| match scope.insert(n, d) {
            None => Ok(()),
            Some(_) => err(pos, format!("`{n}` is declared twice in this file")),
        };
        for d in f.fns {
            add(d.name, Def::Fn(t.fns.len() as u32), d.pos)?;
            t.fns.push((Rc::new(d), id));
        }
        for d in f.structs {
            add(d.name, Def::Struct(t.structs.len() as u32), d.pos)?;
            t.structs.push((Rc::new(d), id));
        }
        for d in f.enums {
            let e = t.enums.len() as u32;
            add(d.name, Def::Enum(e), d.pos)?;
            for (k, v) in d.variants.iter().enumerate() {
                add(v.0, Def::Variant(e, k as u32), d.pos)?;
            }
            t.enums.push((Rc::new(d), id));
        }
        for d in f.consts {
            add(d.name, Def::Const(t.consts.len() as u32), d.pos)?;
            t.consts.push((Rc::new(d), id));
        }
        for (mut lib, fns) in f.externs {
            if lib.contains('/') {
                // A file next to the program, not an installed library.
                let p = path.parent().unwrap_or(Path::new("")).join(&lib);
                if o.os.mac() && !lib.starts_with('/') {
                    lib = format!("@executable_path/{}", p.file_name().unwrap_or_default().to_string_lossy());
                } else {
                    lib = p.canonicalize().unwrap_or(p).to_string_lossy().into_owned();
                }
            }
            // Other systems load them by name, and have no C library behind them.
            if matches!(o.os, ir::Os::Linux | ir::Os::Arm64) && !fns.is_empty() && !libs.contains(&lib) && !(lib.is_empty() && o.kind == ir::Kind::Bare) {
                libs.push(lib.clone());
            }
            if !fns.is_empty() && !l.is_std[id as usize] {
                wanted.push(lib.clone());
            }
            if o.os == ir::Os::Arm64 && !fns.is_empty() && !lib.contains('/') && file_of(o.os, &lib) == lib && !lib.contains(".so") {
                return err_help(fns[0].pos, format!("nothing here knows the file of the library \"{lib}\" on ARM64"), format!("write its whole name, such as \"lib{lib}.so.1\""));
            }
            for d in fns {
                add(d.name, Def::Ext(t.exts.len() as u32), d.pos)?;
                t.exts.push(ExtDecl { d, lib: lib.clone(), file: id });
            }
        }
        for d in f.ops {
            t.ops.entry(d.name).or_default().push(t.fns.len() as u32);
            t.fns.push((Rc::new(d), id));
        }
        for d in f.ifaces {
            let n = t.ifaces.len() as u32;
            add(d.name, Def::Iface(n), d.pos)?;
            let mut fns = vec![];
            for m in &d.fns {
                let at = t.fns.len() as u32;
                if !types::is_op(m.name) {
                    add(m.name, Def::Fn(at), m.pos)?;
                    t.iface_of.insert(at, n);
                }
                t.fns.push((Rc::new(m.clone()), id));
                fns.push(at);
            }
            t.ifaces.push(types::Iface { d: Rc::new(d), file: id, fns });
        }
        for d in f.impls {
            let first = t.fns.len() as u32;
            t.fns.extend(d.fns.iter().map(|m| (Rc::new(m.clone()), id)));
            let fns = d.fns.iter().enumerate().map(|(i, m)| (m.name, first + i as u32)).collect();
            t.impls.push(types::Impl { d: Rc::new(d), file: id, iface: u32::MAX, fns });
        }
        for (pos, name, body, bench) in f.tests {
            if id == 1 && cmd == if bench { "bench" } else { "test" } {
                tests.push((name, t.fns.len() as u32));
            }
            let d = FnDecl { pos, name: sym("test"), generics: vec![], bounds: vec![], params: vec![], ret: TyE { pos, k: TyK::Unit }, body: Some(body), later: None, open: false, export: false };
            t.fns.push((Rc::new(d), id));
        }
        t.scopes.push(scope);
        i += 1;
    }
    t.imports = links.iter().map(|w| w.iter().map(|(_, p)| ids[p]).collect()).collect();
    l.links = t.imports.clone();
    t.notes = l.notes.clone();
    t.is_std = l.is_std.clone();
    let mut lo = lower::Lower::new(t, l.names.clone(), l.is_std.clone(), 1);
    lo.library = l.texts.iter().zip(&l.is_std).map(|(t, s)| if *s { t.clone() } else { String::new() }).collect();
    lo.m.libs = libs;
    lo.m.kind = o.kind;
    lo.m.os = o.os;
    lo.m.files = l.names.clone();
    lo.m.optimized = o.release;
    lo.m.debug = o.debug || cmd == "build" && !o.release;
    lo.m.vars = o.debug;
    if o.kind == ir::Kind::Library && !lo.m.libs.iter().any(|l| l == "c") {
        lo.m.libs.push("c".into());
    }
    if o.kind == ir::Kind::Bare && !lo.m.libs.is_empty() {
        return err_help(Pos { file: 1, line: 1, col: 1 }, "a program without an operating system cannot load C libraries", "declare functions from other object files in `extern \"\"`");
    }
    lo.m.threads = o.kind == ir::Kind::Library || l.names.iter().zip(&l.is_std).any(|(n, s)| *s && n == "std/thread.cld");
    lo.check_memory = o.check_memory && o.kind == ir::Kind::Program;
    lo.bench = cmd == "bench";
    let (names, which): (Vec<String>, Vec<u32>) = tests.into_iter().unzip();
    let r = lo.run(if matches!(cmd, "test" | "bench") { Some(which) } else { None }, matches!(cmd, "run" | "build"));
    Ok(r.map(|mut m| {
        // What only the library could have used and did not, nobody has to install.
        let used: Vec<bool> = m.libs.iter().map(|l| wanted.contains(l) || m.exts.iter().any(|e| e.lib == *l)).collect();
        if used.contains(&false) {
            let mut keep = used.into_iter();
            m.libs.retain(|_| keep.next().unwrap());
            // The program was made for one that begins in the C library.
            if m.libs.is_empty() {
                m.libs.push("c".into());
            }
        }
        (m, names)
    }))
}
fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn show(l: &Loaded, e: &Error) -> String {
    let mut s = format!("error: {}\n", e.msg);
    if let Some(name) = l.names.get(e.pos.file as usize) {
        if e.pos.line > 0 {
            s += &format!("  --> {name}:{}:{}\n", e.pos.line, e.pos.col);
            if let Some(line) = l.texts[e.pos.file as usize].lines().nth(e.pos.line as usize - 1) {
                let n = e.pos.line.to_string();
                // Columns count bytes.
                let before = String::from_utf8_lossy(&line.as_bytes()[..(e.pos.col as usize).saturating_sub(1).min(line.len())]);
                let pad: String = before.chars().filter(|c| *c != '\u{feff}').map(|c| if c == '\t' { '\t' } else { ' ' }).collect();
                s += &format!("{n} | {line}\n{} | {pad}^\n", " ".repeat(n.len()));
            }
        }
    }
    if let Some(h) = &e.help {
        s += &format!("  help: {h}\n");
    }
    s
}

fn has_avx2() -> bool {
    #[cfg(target_arch = "x86_64")]
    return std::is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    false
}
