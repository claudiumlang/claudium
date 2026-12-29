"""Builds every test program for Windows and for Linux on ARM64 and puts them in a folder
with what they must print, to be run on real computers by run.sh. No source goes in.

    CLAUDIUM_ARM64_LIBC=... python3 tests/real/bundle.py CLAUDIUM FOLDER
"""
import concurrent.futures, os, pathlib, re, shutil, subprocess, sys, tempfile

exe, out = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2]).resolve()
root = pathlib.Path(__file__).resolve().parents[2]
PLAIN = ["-O1", "-ffreestanding", "-fno-builtin", "-fno-stack-protector"]
ENCRYPTION = '''import "std/tls"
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
'''

def tool(*args, **k):
    r = subprocess.run([str(a) for a in args], capture_output=True, text=True, **k)
    if r.returncode:
        sys.exit(f"{' '.join(map(str, args))}\n{r.stderr}")

for target in ["windows", "linux-arm64"]:
    windows = target == "windows"
    here, want = out / "bin" / target, out / "want" / target
    shutil.rmtree(here, ignore_errors=True)
    shutil.rmtree(want, ignore_errors=True)
    want.mkdir(parents=True)
    with tempfile.TemporaryDirectory() as tmp:
        # Everyday programs name their source files, so these must not be in a private folder.
        tmp = pathlib.Path(tmp) / "tests"
        shutil.copytree(root / "tests/ok", tmp)
        shutil.copy(root / "tests/c/crew.cld", tmp / "crew.cld")
        shutil.copy(root / "tests/c/crew.cld", tmp / "crew_forced.cld")
        if windows:
            shutil.copy(root / "tests/c/typed.cld", tmp)
        (tmp / "encryption.cld").write_text(ENCRYPTION)
        values = (root / "tests/c/values.cld").read_text()
        (tmp / "values_c.cld").write_text(values.replace("libvalues.so", "libvalues.dll") if windows else values)
        jobs = []
        for f in sorted(tmp.glob("*.cld")):
            text = f.read_text()
            if target in {w for l in re.findall(r"^//skip (.*)", text, re.M) for w in l.split()}:
                continue
            marked = lambda m: re.findall(rf"^\s*//{m} ?(.*)", text, re.M)
            w = want / f.stem
            w.with_suffix(".out").write_text("".join(l + "\n" for l in re.findall(r"^\s*//> ?(.*)", text, re.M)))
            w.with_suffix(".exit").write_text((marked("exit") or ["0"])[0].strip() + "\n")
            w.with_suffix(".err").write_text("".join(l + "\n" for l in marked("stderr")))
            jobs += [(f, k) for k in ("everyday", "release")]
        for k in ("everyday", "release"):
            (here / k).mkdir(parents=True)
            if windows:
                tool("clang", "--target=x86_64-pc-windows-msvc", *PLAIN, "-c", "-o", tmp / "v.o", root / "tests/c/values.c")
                tool("lld-link", "/nologo", "/dll", "/noentry", "/nodefaultlib", f"/out:{here / k / 'libvalues.dll'}", tmp / "v.o")
            else:
                tool("clang", "--target=aarch64-linux-gnu", *PLAIN, "-fPIC", "-shared", "-nostdlib", "-fuse-ld=lld", "-Wl,-soname,libvalues.so", "-o", here / k / "libvalues.so", root / "tests/c/values.c")
                # The compiler looks at it too.
                shutil.copy(here / k / "libvalues.so", tmp)
        def build(job):
            f, k = job
            # Built in a folder that says nothing: Windows' debug files hold its path.
            name = f.stem + ".exe" * windows
            (tmp / k).mkdir(exist_ok=True)
            tool(exe, "build", *(["--release"] if k == "release" else []), "--check-memory", "--target", target, "--out", tmp / k / name, f.name, cwd=f.parent)
            shutil.copy(tmp / k / name, here / k)
        with concurrent.futures.ThreadPoolExecutor(2) as p:
            list(p.map(build, jobs))
    print(target, len(jobs), "programs")
private = [str(pathlib.Path.home()).encode(), pathlib.Path.home().name.encode() + b"/"]
for f in out.rglob("*"):
    if f.is_file() and any(p in f.read_bytes() for p in private):
        sys.exit(f"{f} contains a private path")
# Windows would change the line ends otherwise.
(out / ".gitattributes").write_text("* -text\n")
shutil.copy(root / "tests/real/run.sh", out / "run_real.sh")
(out / "run_real.sh").chmod(0o755)
