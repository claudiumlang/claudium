"""Builds every test program for macOS and puts them in a folder with what they must
print, to be run on a real Mac by the script that goes with them. No source goes in.

    python3 tests/macos/bundle.py CLAUDIUM APPLE_HEADERS FOLDER
"""
import concurrent.futures, os, pathlib, re, shutil, subprocess, sys, tempfile

exe, headers, out = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2]).resolve(), pathlib.Path(sys.argv[3]).resolve()
root = pathlib.Path(__file__).resolve().parents[2]
ARCH = {"arm64": "macos-arm64", "x86_64": "macos-x64"}
# What the stand-in cannot do: libraries that come with macOS, encryption, and
# programs that start themselves.
EXTRA = {
    "system_libraries": '''extern "z" {
    fn zlibVersion() -> ptr
    fn crc32(start: u64, p: str, n: u32) -> u64
}
extern "CoreFoundation.framework" {
    fn CFAbsoluteTimeGetCurrent() -> f64
    fn CFStringGetTypeID() -> u64
}
extern "m" { fn cbrt(x: f64) -> f64 }
fn main() {
    print("{unsafe { peek::<u8>(zlibVersion()) } == '1'} {crc32(0, "claudium", 8):x}")
//> true 17c3ed4d
    print("{CFAbsoluteTimeGetCurrent() > 7.0e8} {CFStringGetTypeID() > 0} {cbrt(27.0)}")
//> true true 3.0
}
''',
    "encryption": '''import "std/tls"
import "std/io"
import "std/net"
import "std/text"
fn first(host: str) -> Result<str, str> {
    var s = connect_tls(host, 443, 20.0)?
    _ = write_text(mut s, "GET / HTTP/1.0\\r\\nHost: {host}\\r\\n\\r\\n")?
    Ok(unwrap(next_line(mut s)?))
}
fn main() {
    print(match first("example.com") { Ok(l) => copy(l[..5]), Err(e) => e })
//> HTTP/
    // Asked for by its address, which its certificate does not name.
    let place = copy(unwrap(addresses("www.wikipedia.org"))[0])
    print(match first(place) { Ok(_) => "let in", Err(e) => replace_all(e, place, "it") })
//> it: the certificate is not valid: IP address mismatch
}
''',
}

def tool(*args, **k):
    r = subprocess.run([str(a) for a in args], capture_output=True, text=True, **k)
    if r.returncode:
        sys.exit(f"{' '.join(map(str, args))}\n{r.stderr}")

shutil.rmtree(out / "bin", ignore_errors=True)
shutil.rmtree(out / "want", ignore_errors=True)
(out / "want").mkdir(parents=True)
with tempfile.TemporaryDirectory() as tmp:
    # Everyday programs name their source files, so these must not be in a private folder.
    tmp = pathlib.Path(tmp) / "tests"
    shutil.copytree(root / "tests/ok", tmp)
    for name in ["values", "threads", "pipes"]:
        text = (root / f"tests/c/{name}.cld").read_text()
        (tmp / f"{name}_c.cld").write_text(re.sub(r'"\./lib(\w+)\.so"', r'"./lib\1.dylib"', text))
    # Once as this Mac sees fit, once with as many threads as it has cores.
    for name in ["crew", "crew_forced"]:
        shutil.copy(root / "tests/c/crew.cld", tmp / f"{name}.cld")
    for name, text in EXTRA.items():
        (tmp / f"{name}.cld").write_text(text)
    for name in EXTRA:
        tool(exe, "check", "--target", "macos-arm64", f"{name}.cld", cwd=tmp)
    jobs = []
    for f in sorted(tmp.glob("*.cld")):
        text = f.read_text()
        skip = {w for l in re.findall(r"^//skip (.*)", text, re.M) for w in l.split()}
        marked = lambda m: re.findall(rf"^\s*//{m} ?(.*)", text, re.M)
        arches = [a for a, t in ARCH.items() if t not in skip]
        if not arches:
            continue
        w = out / "want" / f.stem
        w.with_suffix(".out").write_text("".join(l + "\n" for l in re.findall(r"^\s*//> ?(.*)", text, re.M)))
        w.with_suffix(".exit").write_text((marked("exit") or ["0"])[0].strip() + "\n")
        w.with_suffix(".err").write_text("".join(l + "\n" for l in marked("stderr")))
        jobs += [(f, a, k) for a in arches for k in ("everyday", "release")]
    for a in ARCH:
        for k in ("everyday", "release"):
            (out / "bin" / a / k).mkdir(parents=True)
        (tmp / "s.tbd").write_text(f"--- !tapi-tbd\ntbd-version: 4\ntargets: [ {a}-macos ]\ninstall-name: '/usr/lib/libSystem.B.dylib'\nexports:\n  - targets: [ {a}-macos ]\n    symbols: [ _pthread_create, _pthread_join, dyld_stub_binder ]\n...\n")
        for lib in ["values", "threads"]:
            tool("clang", f"--target={a}-apple-macosx11.0", "-O1", "-ffreestanding", "-fno-stack-protector", "-isystem", headers, "-c", root / f"tests/c/{lib}.c", "-o", tmp / "o.o")
            tool("ld64.lld", "-arch", a, "-platform_version", "macos", "11.0", "11.0", "-dylib", "-install_name", f"@executable_path/lib{lib}.dylib", "-o", out / "bin" / a / f"everyday/lib{lib}.dylib", tmp / "o.o", tmp / "s.tbd")
            shutil.copy(out / "bin" / a / f"everyday/lib{lib}.dylib", out / "bin" / a / "release")
    def build(job):
        f, a, k = job
        tool(exe, "build", *(["--release"] if k == "release" else []), "--check-memory", "--target", ARCH[a], "--out", out / "bin" / a / k / f.stem, f.name, cwd=f.parent)
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as p:
        list(p.map(build, jobs))
private = str(pathlib.Path.home()).encode()
for f in (out / "bin").rglob("*"):
    if f.is_file() and private in f.read_bytes():
        sys.exit(f"{f} contains {private.decode()}")
shutil.copy(root / "tests/macos/on_a_mac.sh", out / "run.sh")
(out / "run.sh").chmod(0o755)
print(len(jobs), "programs")
