//! `cargo bench`: compares Claudium with Rust on every pair in this folder and
//! writes the tables of docs/benchmarks.md to standard output.
//! Needs rustc, clang and lld. Close other programs first.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const CLD: &str = env!("CARGO_BIN_EXE_claudium");

/// Shortest of `n` runs in milliseconds, and the output.
fn time(n: usize, mut make: impl FnMut() -> Command) -> (f64, String) {
    let mut best = f64::MAX;
    let mut out = String::new();
    for _ in 0..n {
        let mut c = make();
        let t = Instant::now();
        let r = c.output().unwrap();
        best = best.min(t.elapsed().as_secs_f64() * 1e3);
        assert!(r.status.success(), "{c:?} failed:\n{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        out = String::from_utf8_lossy(&r.stdout).into_owned();
    }
    (best, out)
}

include!("large.rs");

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("bench");
    let dir = std::env::temp_dir().join(format!("claudium-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let only: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with('-')).collect();
    let (c, r) = large(100);
    let lines = c.lines().count();
    std::fs::write(dir.join("large.cld"), c).unwrap();
    std::fs::write(dir.join("large.rs"), r).unwrap();
    let mut pairs: Vec<PathBuf> = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "cld")).collect();
    pairs.sort();
    pairs.push(dir.join("large.cld"));

    let exe = |n: &str| dir.join(n);
    let rustc = |src: &Path, out: &Path, flags: &[&str]| {
        let mut c = Command::new("rustc");
        c.args(["--edition", "2021", "-Awarnings"]).args(flags).arg(src).arg("-o").arg(out);
        c
    };
    let cld = |src: &Path, out: &Path, flags: &[&str]| {
        let mut c = Command::new(CLD);
        c.arg("build").args(flags).arg("--out").arg(out).arg(src);
        c
    };
    let mut builds = String::new();
    let mut runs = String::new();
    for p in pairs {
        let name = p.file_stem().unwrap().to_str().unwrap().to_string();
        if !only.is_empty() && !only.contains(&name) {
            continue;
        }
        eprintln!("{name}");
        let rs = p.with_extension("rs");
        let (ce, _) = time(5, || cld(&p, &exe("ce"), &[]));
        let few = if name == "large" { 1 } else { 3 };
        let (rd, _) = time(few, || rustc(&rs, &exe("rd"), &[]));
        let (cr, _) = time(3, || cld(&p, &exe("cr"), &["--release"]));
        let (ro, _) = time(few, || rustc(&rs, &exe("ro"), &["-O"]));
        let label = if name == "large" { format!("large ({lines} lines)") } else { name.clone() };
        builds += &format!("| {label} | {ce:.1} | {rd:.0} | {:.0}x | {cr:.0} | {ro:.0} | {:.1}x |\n", rd / ce, ro / cr);
        if name == "large" {
            continue;
        }
        time(1, || rustc(&rs, &exe("rn"), &["-O", "-C", "target-cpu=native", "-C", "codegen-units=1"]));
        let run = |n: usize, e: &str| time(n, || Command::new(exe(e)));
        let (a, want) = run(5, "cr");
        let results = [("ro", 5), ("rn", 5), ("ce", 3), ("rd", 1)].map(|(e, n)| run(n, e));
        for (_, out) in &results[2..3] {
            assert_eq!(*out, want, "{name}: the two Claudium builds disagree");
        }
        if results[0].1 != want {
            // `sum` adds in several lanes, so the last digits may differ.
            assert!(name == "sums", "{name}: Claudium {want}  Rust {}", results[0].1);
        }
        let [(o, _), (n, _), (e, _), (d, _)] = results;
        runs += &format!("| {name} | {a:.0} | {o:.0} | {n:.0} | {:.2}x | {:.2}x | {e:.0} | {d:.0} |\n", o / a, n / a);
    }
    println!("Build time in milliseconds\n\n| Program | Claudium | `rustc` | Faster | Claudium `--release` | `rustc -O` | Faster |\n|---|---|---|---|---|---|---|\n{builds}");
    println!("Run time in milliseconds\n\n| Program | Claudium `--release` | `rustc -O` | `rustc -O` native | vs `-O` | vs native | Claudium everyday | `rustc` debug |\n|---|---|---|---|---|---|---|---|\n{runs}");
    std::fs::remove_dir_all(&dir).unwrap();
}
