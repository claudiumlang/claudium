//! The command line, large release builds, the examples and the code in the
//! documentation.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

include!("../bench/large.rs");

const EXE: &str = env!("CARGO_BIN_EXE_claudium");

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("claudium-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, text).unwrap();
        p
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
/// Exit code, standard output, standard error.
fn run(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new("timeout").arg("60").arg(EXE).args(args).current_dir(dir).env("SDL_VIDEODRIVER", "dummy").env("SDL_RENDER_DRIVER", "software").stdin(Stdio::null()).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (o.status.code().unwrap_or(-1), text(&o.stdout), text(&o.stderr))
}

#[test]
fn test_command_reports_each_test() {
    let d = Dir::new("tests");
    d.write("a.cld", "import \"b\"\nfn add(a: i64, b: i64) -> i64 { a + b }\ntest \"adds\" { assert(add(1, 2) == 3) }\ntest \"is wrong\" {\n    print(\"hint\")\n    assert(add(1, 2) == 4)\n}\n");
    d.write("b.cld", "test \"of another file\" { assert(false) }\n");
    let (code, out, _) = run(&d.0, &["test", "a.cld"]);
    assert_eq!((code, out.as_str()), (1, "ok    adds\nFAIL  is wrong\n      hint\n      panic at a.cld:6:5: assertion failed\n1 passed, 1 failed\n"));
}

#[test]
fn build_replaces_programs_but_no_other_files() {
    let d = Dir::new("build");
    d.write("a.cld", "fn main() { print(1) }");
    assert_eq!(run(&d.0, &["build", "a.cld"]).0, 0);
    d.write("a.cld", "fn main() { print(2) }");
    assert_eq!(run(&d.0, &["build", "a.cld"]).0, 0);
    let o = Command::new(d.0.join("a")).output().unwrap();
    assert_eq!(o.stdout, b"2\n");
    let notes = d.write("notes", "precious");
    let (code, _, err) = run(&d.0, &["build", "--out", "notes", "a.cld"]);
    assert_eq!((code, err.contains("left alone")), (1, true), "{err}");
    assert_eq!(std::fs::read_to_string(notes).unwrap(), "precious");
}

#[test]
fn wrong_use_is_explained() {
    let d = Dir::new("usage");
    d.write("a.cld", "fn main() {\n\tprint(x)\n}\n");
    for (args, want) in [
        (&["fly"][..], "unknown command `fly`"),
        (&["run"], "usage: claudium run FILE"),
        (&["run", "--fast", "a.cld"], "unknown option `--fast`"),
        (&["run", "gone.cld"], "cannot read gone.cld"),
        (&["check", "a.cld"], "error: unknown name `x`\n  --> a.cld:2:8\n2 | \tprint(x)\n  | \t      ^"),
    ] {
        let (code, _, err) = run(&d.0, args);
        assert_eq!((code, err.contains(want)), (1, true), "{args:?} gave: {err}");
    }
    assert!(run(&d.0, &["help"]).1.contains("claudium run FILE"));
}

#[test]
fn large_programs_are_built_in_parts() {
    let d = Dir::new("large");
    d.write("a.cld", &large(60).0);
    let everyday = run(&d.0, &["run", "--check-memory", "a.cld"]);
    let release = run(&d.0, &["run", "--check-memory", "--release", "--keep-ir", "a.ll", "a.cld"]);
    assert_eq!(everyday.0, 0, "{}", everyday.2);
    assert_eq!(everyday, release);
    let parts = std::fs::read_to_string(d.0.join("a.ll")).unwrap().matches("; ---- next part").count();
    assert!(parts > 0 || std::thread::available_parallelism().map_or(1, |n| n.get()) == 1);
}

#[test]
fn portable_release_builds_work() {
    let d = Dir::new("portable");
    d.write("a.cld", "fn main() { print(\"{floor(2.5)} {sqrt(2.0)}\") }");
    assert_eq!(run(&d.0, &["run", "--release", "--portable", "a.cld"]).1, "2.0 1.4142135623730951\n");
}

#[test]
fn examples_work() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for dir in ["examples", "bench"] {
        for e in std::fs::read_dir(root.join(dir)).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|e| e == "cld") {
                let (code, _, err) = run(root, &["check", p.to_str().unwrap()]);
                assert_eq!(code, 0, "{err}");
            }
        }
    }
    if !Path::new("/usr/lib/libSDL3.so").exists() {
        eprintln!("SDL3 is not installed, so the game was only checked");
        return;
    }
    let a = run(root, &["run", "--check-memory", "examples/bricks.cld", "300"]);
    let b = run(root, &["run", "--check-memory", "--release", "examples/bricks.cld", "300"]);
    assert_eq!((a.0, a.1.as_str()), (0, "frames 300, score 20\n"), "{}", a.2);
    assert_eq!(a, b);
}

/// Says that a test could not run here. With CLAUDIUM_ALL=1 that is a failure, so that
/// nobody takes it for a success.
fn skip(why: &str) {
    assert!(std::env::var_os("CLAUDIUM_ALL").is_none(), "{why}");
    eprintln!("not tested: {why}");
}
/// Encrypted connections must work with a trusted certificate for the right name,
/// and with nothing else.
#[test]
fn tls_checks_certificates() {
    if !Path::new("/usr/lib/libssl.so").exists() || Command::new("openssl").arg("version").output().is_err() {
        skip("OpenSSL is not installed, which TLS needs");
        return;
    }
    struct Server(std::process::Child, String);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let d = Dir::new("tls");
    let openssl = |args: &[&str]| {
        let mut c = Command::new("openssl");
        c.args(args).current_dir(&d.0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        c
    };
    let serve = |name: &str, host: &str| {
        let (key, cert) = (format!("{name}.key"), format!("{name}.pem"));
        assert!(openssl(&["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", &key, "-out", &cert, "-days", "2", "-subj", "/CN=test", "-addext", &format!("subjectAltName={host}")]).status().unwrap().success());
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string();
        let s = Server(openssl(&["s_server", "-accept", &port, "-cert", &cert, "-key", &key, "-www", "-quiet"]).spawn().unwrap(), port);
        for _ in 0..100 {
            if std::net::TcpStream::connect(format!("127.0.0.1:{}", s.1)).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        s
    };
    let (good, other) = (serve("good", "DNS:localhost,IP:127.0.0.1"), serve("other", "DNS:other.test"));
    let both = std::fs::read_to_string(d.0.join("good.pem")).unwrap() + &std::fs::read_to_string(d.0.join("other.pem")).unwrap();
    d.write("trust.pem", &both);
    d.write("a.cld", r#"
import "std/tls"
import "std/io"
import "std/text"
fn get(host: str, port: i64) -> Result<str, str> {
    var s = connect_tls(host, port, 10.0)?
    _ = write_text(mut s, "GET / HTTP/1.0\r\n\r\n")?
    let first = next_line(mut s)?
    assert(len(read_rest(mut s)?) > 100)
    Ok(unwrap(first))
}
fn main() {
    let a = args()
    print(get(a[0], unwrap(parse_int(a[1]))))
}
"#);
    for flags in [&["build"][..], &["build", "--release"]] {
        let (code, _, err) = run(&d.0, &[flags, &["a.cld"]].concat());
        assert_eq!(code, 0, "{err}");
        let ask = |host: &str, port: &str, trust: bool| {
            let mut c = Command::new(d.0.join("a"));
            c.args([host, port]);
            if trust {
                c.env("SSL_CERT_FILE", d.0.join("trust.pem"));
            }
            String::from_utf8(c.output().unwrap().stdout).unwrap()
        };
        assert_eq!(ask("localhost", &good.1, true), "Ok(\"HTTP/1.0 200 ok\")\n");
        assert_eq!(ask("127.0.0.1", &good.1, true), "Ok(\"HTTP/1.0 200 ok\")\n");
        assert_eq!(ask("localhost.", &good.1, true), "Ok(\"HTTP/1.0 200 ok\")\n");
        for (port, trust) in [(&good.1, false), (&other.1, true)] {
            let out = ask("localhost", port, trust);
            assert!(out.starts_with("Err(\"localhost: the certificate is not valid"), "{out}");
        }
    }
    // The same as a server, with a client of our own, somebody who does not encrypt and
    // somebody who sends a byte now and then. Failures elsewhere are not mixed up.
    d.write("b.cld", r#"
import "std/https"
import "std/http"
import "std/http2"
import "std/tls"
import "std/net"
import "std/io"
import "std/text"
import "std/thread"
import "std/tasks"
import "std/time"
fn slow(id: Identity) {
    let l = unwrap(listen("127.0.0.1", 0))
    let port = port_of(l)
    run_tasks(fn() {
        start(fn() {
            var c = unwrap(connect("127.0.0.1", port, 5.0))
            _ = write_text(mut c, "\x16\x03\x01\x02\x00\x01\x00\x01\xFC\x03\x03")
            for _ in 0..40 {
                sleep(0.05)
                _ = load_identity("missing", "x")
                if write_text(mut c, "a") is Err(_) { return }
            }
        })
        var (c, _) = unwrap(accept(l))
        wait_at_most(mut c, 0.3)
        print(encrypt(mut c, id))
    })
}
fn pieces(id: Identity) {
    let l = unwrap(listen("127.0.0.1", 0))
    let port = port_of(l)
    let mine = copy(id)
    let t = spawn(fn() {
        for _ in 0..2 {
            var (c, _) = unwrap(accept(l))
            wait_at_most(mut c, 5.0)
            _ = unwrap(encrypt(mut c, mine))
            _ = serve_pieces(mut c, fn(mut e: Exchange) -> Result<bool, str> {
                _ = start_answer(mut e, 200, [], None)?
                while true {
                    let p = read_piece(mut e)?
                    if len(p) == 0 { break }
                    _ = write_piece(mut e, "{len(p)}")?
                }
                _ = write_piece(mut e, repeat("x", 300000))?
                Ok(true)
            })
        }
    })
    var e = unwrap(start_request_safe("POST", "https://localhost:{port}/", [], None, 5.0))
    _ = unwrap(write_piece(mut e, "abc"))
    var n = unwrap(read_answer(mut e))
    while read_piece(mut e) is Ok(p) && len(p) > 0 { n += len(p) }
    var e = unwrap(fetch_pieces_safe("https://localhost:{port}/", 5.0))
    while read_piece(mut e) is Ok(p) && len(p) > 0 { n += len(p) }
    drop(e)
    wait(t)
    print(n)
}
fn one(l: Listener, id: Identity) -> Result<i64, str> {
    var (c, _) = accept(l)?
    wait_at_most(mut c, 5.0)
    if encrypt(mut c, id) is Err(e) {
        assert(write_text(mut c, "secret") is Err(_) && read_rest(mut c) is Err(_))
        return Err(copy(e))
    }
    serve_connection(mut c, 1000000, fn(r: Request) { response(200, "text/plain", "{r.method} {r.path} {len(r.body)}") })
}
/// Both sides choose HTTP/2, and a client that knows nothing of it is served as well.
fn second(id: Identity) {
    let l = unwrap(listen("127.0.0.1", 0))
    let port = port_of(l)
    var mine = unwrap(load_identity("good.pem", "good.key"))
    offer_http2(mut mine)
    let other = copy(id)
    let t = spawn(fn() {
        for i in 0..3 {
            var (c, _) = unwrap(accept(l))
            wait_at_most(mut c, 5.0)
            _ = unwrap(encrypt(mut c, if i < 2 { copy(mine) } else { copy(other) }))
            _ = serve_http(mut c, 1000000, fn(r: Request) { response(200, "text/plain", "{r.path} {len(r.body)}") })
        }
    })
    var c = unwrap(connect_http2("localhost", port, 5.0))
    var all: [Request] = []
    for i in 0..3 { push(mut all, Request { method: "POST", path: "/{i}", query: "", headers: [], body: repeat("x", i * 300000) }) }
    for a in send_requests(mut c, all) { print(unwrap(copy(a)).body) }
    drop(c)
    print(unwrap(fetch_safe("https://localhost:{port}/old", 5.0)).body)
    print(connect_http2("localhost", port, 5.0) is Err(_))
    wait(t)
}
fn main() {
    second(unwrap(load_identity("good.pem", "good.key")))
    print("{load_identity("good.pem", "other.key") is Err(_)} {load_identity("missing", "good.key") is Err(_)}")
    let id = unwrap(load_identity("good.pem", "good.key"))
    slow(id)
    pieces(id)
    let l = unwrap(listen("127.0.0.1", 0))
    let port = port_of(l)
    let t = spawn(fn() { let id2 = copy(id); [one(l, id), one(l, id2), one(l, id)] })
    print(unwrap(fetch_safe("https://localhost:{port}/a", 5.0)).body)
    var plain = unwrap(connect("127.0.0.1", port, 5.0))
    _ = write_text(mut plain, "GET / HTTP/1.1\r\nHost: x\r\n\r\n")
    _ = read_rest(mut plain)
    drop(plain)
    let big = repeat("x", 900000)
    print(unwrap(request_safe("POST", "https://127.0.0.1:{port}/b", [], big, 5.0)).body)
    let r = wait(t)
    print("{r[0]} {r[1] is Err(_)} {r[2]}")
}
"#);
    for flags in [&["build"][..], &["build", "--release"], &["build", "--check-memory"]] {
        let (code, _, err) = run(&d.0, &[flags, &["b.cld"]].concat());
        assert_eq!(code, 0, "{err}");
        let out = Command::new(d.0.join("b")).current_dir(&d.0).env("SSL_CERT_FILE", d.0.join("trust.pem")).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "/0 0\n/1 300000\n/2 600000\n/old 0\ntrue\ntrue true\nErr(\"it took too long\")\n600201\nGET /a 0\nPOST /b 900000\nOk(1) true Ok(1)\n", "{}", String::from_utf8_lossy(&out.stderr));
    }
}

/// Checks every ```claudium block. Blocks without `fn main` are put inside
/// one if they are statements. `//> ` lines give the expected output, and a
/// block marked `claudium error` must be rejected.
#[test]
fn documentation_examples_work() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let d = Dir::new("docs");
    let mut count = 0;
    for file in ["README.md", "docs/guide.md", "docs/reference.md", "docs/internals.md", "docs/limitations.md", "docs/benchmarks.md"] {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        for (i, part) in text.split("```claudium").enumerate().skip(1) {
            let (head, rest) = part.split_once('\n').unwrap();
            let code = rest.split("```").next().unwrap();
            let item = |l: &str| ["fn ", "struct ", "enum ", "import ", "const ", "extern ", "test ", "export ", "union ", "bench "].iter().any(|w| l.starts_with(w));
            let program = if code.contains("fn main") {
                code.to_string()
            } else if code.lines().any(item) {
                format!("{code}\nfn main() {{ }}\n")
            } else {
                format!("fn main() {{\n{code}\n}}\n")
            };
            let p = d.write("a.cld", &program);
            let line = text[..part.as_ptr() as usize - text.as_ptr() as usize].lines().count();
            let place = format!("{file}:{line} (block {i})");
            count += 1;
            if head.trim() == "error" {
                assert_eq!(run(&d.0, &["check", p.to_str().unwrap()]).0, 1, "{place} should be rejected");
                continue;
            }
            let want: String = code.lines().filter_map(|l| l.split_once("//> ")).map(|l| format!("{}\n", l.1)).collect();
            let (code, out, err) = run(&d.0, &[if want.is_empty() { "check" } else { "run" }, p.to_str().unwrap()]);
            assert_eq!(code, 0, "{place}\n{program}\n{err}");
            assert_eq!(out, want, "{place}");
        }
    }
    assert!(count > 20, "only {count} examples found");
}

/// Runs a tool that is not part of the project.
fn tool(dir: &Path, name: &str, args: &[&str]) -> (i32, String, String) {
    let o = Command::new("timeout").arg("30").arg(name).args(args).current_dir(dir).stdin(Stdio::null()).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (o.status.code().unwrap_or(-1), text(&o.stdout), text(&o.stderr))
}
fn copy_all(from: &str, to: &Dir) {
    for f in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(from)).unwrap() {
        let f = f.unwrap();
        if f.path().is_dir() {
            continue;
        }
        std::fs::copy(f.path(), to.0.join(f.file_name())).unwrap();
    }
}

#[test]
fn values_travel_to_c_and_back() {
    let d = Dir::new("values");
    copy_all("tests/c", &d);
    for name in ["values", "threads"] {
        assert_eq!(tool(&d.0, "clang", &["-O2", "-shared", "-fPIC", &format!("{name}.c"), "-o", &format!("lib{name}.so")]).0, 0);
        let file = format!("{name}.cld");
        let text = std::fs::read_to_string(d.0.join(&file)).unwrap();
        let want: String = text.lines().filter_map(|l| l.strip_prefix("//> ")).map(|l| format!("{l}\n")).collect();
        for args in [&["run", "--check-memory", &file][..], &["run", "--release", &file]] {
            assert_eq!(run(&d.0, args), (0, want.clone(), String::new()));
        }
        // Both given to somebody else, in a folder of their own.
        for release in [&[][..], &["--release"]] {
            let (there, lib) = (Dir::new(&format!("moved-{name}")), format!("lib{name}.so"));
            assert_eq!(run(&d.0, &[&["build"], release, &["--out", there.0.join("program").to_str().unwrap(), &file]].concat()).0, 0);
            std::fs::rename(d.0.join(&lib), there.0.join(&lib)).unwrap();
            assert_eq!(tool(Path::new("/"), there.0.join("program").to_str().unwrap(), &[]), (0, want.clone(), String::new()));
            std::fs::rename(there.0.join(&lib), d.0.join(&lib)).unwrap();
        }
    }
}

#[test]
fn libraries_work_from_c() {
    let d = Dir::new("library");
    copy_all("tests/c", &d);
    for args in [&["build", "--lib", "stats.cld"][..], &["build", "--lib", "--release", "stats.cld"]] {
        let r = run(&d.0, args);
        assert_eq!(r.0, 0, "{}", r.2);
        let r = tool(&d.0, "clang", &["stats.c", "./libstats.so", "-Wl,-rpath,.", "-o", "use"]);
        assert_eq!(r.0, 0, "{}", r.2);
        let want = "2 2 hello c 1 -3\nbad 0, squares 332833500\nclaudium says hi\n";
        let panic = "panic at stats.cld:29:42: position 9 is out of range, the length is 3\n";
        assert_eq!(tool(&d.0, "./use", &[]), (101, want.into(), panic.into()));
    }
    d.write("libstats.h", "mine");
    assert!(run(&d.0, &["build", "--lib", "stats.cld"]).2.contains("left alone"));
    d.write("none.cld", "fn f() {}");
    assert!(run(&d.0, &["build", "--lib", "none.cld"]).2.contains("nothing in here can be called"));
}

/// Boots the example. Without QEMU only checks that nothing is missing in it.
#[test]
fn programs_run_without_an_operating_system() {
    let d = Dir::new("kernel");
    copy_all("examples/kernel", &d);
    for args in [&["build", "--bare", "kernel.cld"][..], &["build", "--bare", "--release", "kernel.cld"]] {
        let r = run(&d.0, args);
        assert_eq!(r.0, 0, "{}", r.2);
        assert_eq!(tool(&d.0, "clang", &["--target=x86_64-none-elf", "-c", "boot.s", "-o", "boot.o"]).0, 0);
        let r = tool(&d.0, "ld.lld", &["-T", "link.ld", "boot.o", "kernel.o", "-o", "kernel.elf"]);
        assert_eq!(r.0, 0, "{}", r.2);
        if Command::new("qemu-system-x86_64").arg("--version").output().is_err() {
            skip("the kernel needs qemu-system-x86_64");
            return;
        }
        let (code, out, _) = tool(&d.0, "qemu-system-x86_64", &["-cpu", "max", "-no-reboot", "-kernel", "kernel.elf", "-display", "none", "-serial", "stdio", "-device", "isa-debug-exit,iobase=0xf4"]);
        assert_eq!((code, out.as_str()), (1, "running without an operating system\ntask a: 2 left, 1.414\ntask b: 1 left, 1.000\ntask a: 1 left, 1.000\nsum 7.5\n"));
    }
}

#[test]
fn assembly_errors_are_shown() {
    let d = Dir::new("asm");
    d.write("a.cld", "fn main() { unsafe { asm(\"mov rax, qqq\\n frob\") } }");
    let (code, _, err) = run(&d.0, &["run", "a.cld"]);
    assert_eq!((code, err.contains("invalid instruction mnemonic 'frob'")), (1, true), "{err}");
    d.write("b.cld", "fn main() { unsafe { asm(\"call printf\") } }");
    assert!(run(&d.0, &["run", "b.cld"]).2.contains("labels of its own"));
}

#[test]
fn panics_show_the_calls_before_them() {
    let d = Dir::new("calls");
    d.write("a.cld", "fn pick(xs: [i64], i: i64) -> i64 {\n    xs[i]\n}\nfn each<T>(xs: [T], f: fn(T) -> i64) -> i64 {\n    var t = 0\n    for x in xs {\n        t += f(x)\n    }\n    t\n}\nfn deep(n: i64) { if n == 0 { panic(\"end\") } else { deep(n - 1) } }\nfn main() {\n    let xs = [1, 2]\n    if len(arguments()) > 0 { deep(50) }\n    print(each([0, 5], fn(i) {\n        pick(xs, i)\n    }))\n}\nfn arguments() -> [i64] { [] }\n");
    let want = "panic at a.cld:2:7: position 5 is out of range, the length is 2\n  in pick, a.cld:2\n  in closure, a.cld:16\n  in each, a.cld:7\n  in main, a.cld:15\n";
    assert_eq!(run(&d.0, &["run", "a.cld"]), (101, String::new(), want.into()));
    // Optimized programs only say where it happened,
    assert_eq!(run(&d.0, &["run", "--release", "a.cld"]).2, want.lines().next().unwrap().to_string() + "\n");
    // and for the library, which line of the program asked for it.
    for (code, line) in [
        ("var xs = [1]\n    more(mut xs)", 2),
        ("print(split(\"a\", \"\"))", 5),
        ("var xs = [3, 1, 2]\n    sort_by(mut xs, fn(a, b) {\n        var ys = [a]\n        insert(mut ys, b + 5, a)\n        a < b\n    })", 8),
    ] {
        d.write("b.cld", &format!("import \"std/text\"\nfn more(mut xs: [i64]) {{ insert(mut xs, 9, 1) }}\n\nfn main() {{\n    {code}\n}}\n"));
        let (code, _, err) = run(&d.0, &["run", "--release", "b.cld"]);
        assert!(code == 101 && err.starts_with("panic at std/") && err.ends_with(&format!("\n  called from b.cld:{line}\n")), "{err}");
    }
    for args in [&["build", "a.cld"][..], &["build", "--release", "--debug", "a.cld"]] {
        assert_eq!(run(&d.0, args).0, 0);
        let (code, out, _) = tool(&d.0, "llvm-dwarfdump", &["--verify", "a"]);
        assert_eq!((code, out.contains("No errors")), (0, true), "{out}");
        let out = tool(&d.0, "llvm-dwarfdump", &["--debug-line", "a"]).1;
        assert!(out.contains("a.cld") && out.contains("is_stmt"), "{out}");
    }
}

/// What gdb says after stopping at each of these places in turn.
fn debugged(d: &Dir, stops: &[&str]) -> Option<String> {
    let mut args = ["-nx", "-batch", "-ex", "set print frame-arguments all"].map(String::from).to_vec();
    let mut ex = |s: String| args.extend(["-ex".into(), s]);
    stops.iter().for_each(|s| ex(format!("break {s}")));
    ex("run".into());
    for _ in stops {
        ["frame", "info locals", "continue"].iter().for_each(|s| ex(s.to_string()));
    }
    let o = Command::new("timeout").arg("30").arg("gdb").args(args).arg("./a").current_dir(&d.0).env("DEBUGINFOD_URLS", "").env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    // Not there, or not allowed to run anything.
    out.contains("Breakpoint 1, ").then_some(out)
}
#[test]
fn debuggers_show_variables() {
    let d = Dir::new("variables");
    d.write("a.cld", "struct Point { x: i64, y: f32 }
enum Color { Red, Green }
enum Shape {
    Dot
    Circle(Point, f64)
    Label(str)
}
struct Unit { name: str, hits: [i64], at: Point, next: Option<box Unit> }
fn many(a: i64, b: u8, c: i16, d: bool, e: i32, f: u64, g: i64, h: i64, z: f64) -> i64 {
    a + b as i64 + c as i64 + e as i64 + f as i64 + g + h + z as i64 + d as i64
}
fn area(s: Shape, k: f64, c: Color) -> f64 {
    match s {
        Dot => 0.0
        Circle(p, r) => {
            let r = r * k
            let list = [p.x, 5]
            r + list[1] as f64
        }
        Label(t) => len(t) as f64
    }
}
fn change(mut u: Unit, mut n: i32, move text: str) -> i64 {
    n += 2
    u.name = u.name + text
    var sum = 0
    for i, h in u.hits {
        sum += h * i
    }
    let pair = (sum, \"four\")
    let grid = [[1, 2], [3, 4]]
    grid[1][0] + pair.0
}
fn main() {
    var u = Unit { name: \"unit\", hits: [1, 2, 3], at: Point { x: -3, y: 1.5 }, next: None }
    var n: i32 = -1
    print(many(1, 200, -3, true, 5, 6, 7, 8, 9.5))
    print(area(Circle(Point { x: 9, y: 0.5 }, 3.0), 1.5, Green))
    print(change(mut u, mut n, \"!\"))
    let far = -5000000000
    let add = fn(q: i64) -> i64 {
        q + far
    }
    print(add(n as i64))
}
");
    let stops = ["many", "a.cld:18", "a.cld:27", "a.cld:31", "a.cld:42"];
    let shown = [
        "many (a=1, b=200, c=-3, d=true, e=5, f=6, g=7, h=8, z=9.5)",
        "p = Point {x: 9, y: 0.5}\n", "r = 4.5\n", "list = [i64] [9, 5]\n", "k=1.5, c=", "Green) at a.cld:18",
        "sum = 0\n", "n=1, text=\"!\") at a.cld:27", "Unit {name: \"unit!\", hits: [i64] [1, 2, 3], at: Point {x: -3, y: 1.5}",
        "pair = (8, \"four\")\n", "closure (q=1) at a.cld:42",
    ];
    for args in [&["build", "a.cld"][..], &["build", "--release", "--debug", "a.cld"], &["build", "--debug", "a.cld"]] {
        built(&d, args);
        let (code, out, _) = tool(&d.0, "llvm-dwarfdump", &["--verify", "a"]);
        assert_eq!((code, out.contains("No errors")), (0, true), "{out}");
        let out = tool(&d.0, "llvm-dwarfdump", &["--debug-info", "a"]).1;
        for w in ["DW_AT_name\t(\"grid\")", "DW_TAG_variant_part", "DW_AT_name\t(\"Circle\")"] {
            assert_eq!(out.contains(w), args.contains(&"--debug"), "{args:?} {w}:\n{out}");
        }
    }
    let Some(out) = debugged(&d, &stops) else { return };
    for w in shown {
        assert!(out.contains(w), "gdb does not show {w}:\n{out}");
    }
    assert!(!out.contains("optimized out"), "{out}");
    assert!(out.ends_with("exited normally]\n"), "{out}");
}

#[test]
fn formatting_changes_only_space() {
    let d = Dir::new("format");
    let messy = "import   \"std/map\"\n\n\nfn  main( ){\n\n  let m:Map<str,i64> =new_map( )\n      let v = f::<i64>( 1 ,-2 )   // two\n        if v<3&&!done( v ){ print( v ) }\n  let long=v+\n  3*v\n  call(1,fn(x){\n  x-1\n  },[\n  1,2,\n  -3 ])\n// last\n\n  }\nfn -(a:P)->P{a}\nfn ==<T:Equal>(a:Q<T>,b:Q<T>)->bool{true}\nstruct P{x:f32,y:[f32;2]}\n";
    let neat = "import \"std/map\"\n\nfn main() {\n    let m: Map<str, i64> = new_map()\n    let v = f::<i64>(1, -2)   // two\n    if v < 3 && !done(v) { print(v) }\n    let long = v +\n        3 * v\n    call(1, fn(x) {\n        x - 1\n    }, [\n        1, 2,\n        -3])\n    // last\n}\nfn -(a: P) -> P { a }\nfn ==<T: Equal>(a: Q<T>, b: Q<T>) -> bool { true }\nstruct P { x: f32, y: [f32; 2] }\n";
    let p = d.write("a.cld", messy);
    assert_eq!(run(&d.0, &["fmt", "--check", "a.cld"]), (1, "a.cld\n".into(), String::new()));
    assert_eq!(std::fs::read_to_string(&p).unwrap(), messy);
    assert_eq!(run(&d.0, &["fmt", "."]).0, 0);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), neat);
    d.write("a.cld", "fn main() { print(1 }");
    assert!(run(&d.0, &["fmt", "a.cld"]).2.contains("a.cld:1:21"));
    // Whatever it does to real programs, it does not do more the second time,
    // and it would notice itself if anything but space changed.
    let e = Dir::new("format-all");
    for from in ["std", "tests/ok", "examples/kernel"] {
        copy_all(from, &e);
    }
    assert_eq!(run(&e.0, &["fmt", "."]).0, 0);
    assert_eq!(run(&e.0, &["fmt", "--check", "."]), (0, String::new(), String::new()));
}

#[test]
fn packages_come_from_git_and_stay_pinned() {
    let d = Dir::new("packages");
    let sh = |code: &str| {
        let r = Command::new("sh").args(["-ec", code]).current_dir(&d.0).env("C", EXE).env("XDG_CACHE_HOME", d.0.join("cache")).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
        (r.status.code().unwrap_or(-1), String::from_utf8_lossy(&r.stdout).into_owned(), String::from_utf8_lossy(&r.stderr).into_owned())
    };
    let r = sh("
        commit() { git add . && git -c user.name=t -c user.email=t@example.com commit -qm x; }
        mkdir base shapes app; T=$PWD
        cd $T/base; git init -q; echo 'fn twice(x: i64) -> i64 { x * 2 }' > lib.cld; commit; git tag v1
        echo 'fn twice(x: i64) -> i64 { x * 3 }' > lib.cld; commit
        cd $T/shapes; git init -q; $C add base $T/base v1; mkdir round
        printf 'import \"base\"\\nimport \"round/circle\"\\nfn edge(x: i64) -> i64 { twice(twice(x)) + one() }' > lib.cld
        echo 'fn one() -> i64 { 1 }' > round/circle.cld; commit
        cd $T/app; $C add shapes $T/shapes
        printf 'import \"shapes\"\\nimport \"shapes/round/circle\"\\nfn main() { print(edge(5) + one()) }' > a.cld; $C run a.cld");
    assert_eq!((r.0, r.1.lines().last()), (0, Some("22")), "{}", r.2);
    // Nothing is downloaded again, and changes there do not matter here.
    let r = sh("cd shapes; echo 'fn one() -> i64 { 100 }' > round/circle.cld; git add .; git -c user.name=t -c user.email=t@example.com commit -qm x; mv ../base ../gone; cd ../app; $C run a.cld");
    assert_eq!(r, (0, "22\n".into(), String::new()));
    let r = sh("cd app; $C add shapes $PWD/../shapes; $C run a.cld; grep -c shapes claudium.packages");
    assert_eq!((r.0, r.1.ends_with("220\n1\n")), (0, true), "{r:?}");
    for (args, want) in [
        ("x --upload-pack=ls", "is not an address"),
        ("x 'ext::sh -c id'", "is not an address"),
        ("x http://example.com/x", "is not an address"),
        ("../x https://example.com/x", "cannot be the name"),
        ("std https://example.com/x", "cannot be the name"),
        ("x $PWD/../shapes v9", "has no version `v9`"),
        ("x $PWD/../shapes -v", "is not a version"),
    ] {
        let r = sh(&format!("cd app; $C add {args}"));
        assert_eq!((r.0, r.2.contains(want)), (1, true), "{args}: {}", r.2);
    }
    let r = sh("cd shapes; echo 'import \"../../secret\"' > round/circle.cld; git add .; git -c user.name=t -c user.email=t@example.com commit -qm x; cd ../app; $C add shapes $PWD/../shapes; $C run a.cld");
    assert_eq!((r.0, r.2.contains("can only import its own files")), (1, true), "{}", r.2);
}

/// `git commit` tells its hooks about its own files, and what they start must not use those.
#[test]
fn packages_can_be_added_in_a_git_hook() {
    let d = Dir::new("hook");
    let r = Command::new("sh")
        .args(["-ec", "
        commit() { git add . && git -c user.name=t -c user.email=t@example.com commit -qm x; }
        mkdir base app; T=$PWD
        cd $T/base; git init -q; echo 'fn twice(x: i64) -> i64 { x * 2 }' > lib.cld; commit
        cd $T/app; git init -q; echo mine > mine; commit; git log > ../before
        export GIT_DIR=$T/app/.git GIT_INDEX_FILE=$T/app/.git/index GIT_WORK_TREE=$T/app
        $C add base $T/base
        git log | cmp - ../before; git status --short; cat mine"])
        .current_dir(&d.0)
        .env("C", EXE)
        .env("XDG_CACHE_HOME", d.0.join("cache"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    let (out, errs) = (String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    assert!(r.status.success() && out.ends_with("?? claudium.packages\nmine\n"), "{out}{errs}");
}

/// Changing a file never leaves half of it, also if there is no room for the new one.
#[test]
fn files_are_saved_whole() {
    let d = Dir::new("saved");
    let old = "fn main() {\n".to_string() + &"  print( 1 )\n".repeat(5000) + "}\n";
    let file = d.write("a.cld", &old);
    let r = tool(&d.0, "sh", &["-c", "trap '' XFSZ; ulimit -f 8; exec \"$0\" fmt a.cld", EXE]);
    assert_eq!((r.0, std::fs::read_to_string(&file).unwrap() == old), (1, true), "{}", r.2);
    assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 1);
    // Links and permissions stay.
    let r = tool(&d.0, "sh", &["-ec", "chmod 640 a.cld; ln -s a.cld b.cld; \"$0\" fmt b.cld; test -L b.cld; stat -c %a a.cld; grep -c '^    print(1)$' a.cld", EXE]);
    assert_eq!((r.0, r.1), (0, "b.cld\n640\n5000\n".into()), "{}", r.2);
}

/// Programs that cannot go on say why, and what they printed before is not lost.
#[test]
fn programs_say_why_they_end() {
    let d = Dir::new("ends");
    d.write("a.cld", r#"
import "std/io"
import "std/tasks"
import "std/thread"
fn deep(n: i64) -> i64 { if n == -1 { 0 } else { deep(n + 1) * 3 + n } }
fn many() { for i in 0..60000 { print("line {i}") } }
fn main() {
    let how = copy(args()[0])
    if how == "print" || how == "room" {
        if how == "room" { var all: [[i64]] = []; for _ in 0..200 { push(mut all, list(10000, 1)) }; print(len(all)) } else { many() }
        return
    }
    print("before")
    if how == "main" { print(deep(0)) }
    if how == "thread" { wait(spawn(fn() { print(deep(0)) })) }
    if how == "task" { run_tasks(fn() { _ = start(fn() { print(deep(0)) }) }) }
}
"#);
    for release in [&[][..], &["--release"]] {
        assert_eq!(run(&d.0, &[&["build"], release, &["--out", "a", "a.cld"]].concat()).0, 0);
        let sh = |code: &str| tool(&d.0, "sh", &["-c", &format!("ulimit -c 0; {code}; exit $?")]);
        for how in ["main", "thread", "task"] {
            let r = sh(&format!("./a {how}"));
            assert_eq!((r.0, r.1.as_str(), r.2.contains("panic: out of stack, probably from endless recursion")), (139, "before\n", true), "{how} {release:?}: {}", r.2);
        }
        let r = sh("./a print > /dev/full");
        assert_eq!((r.0, r.2.contains("cannot write to stdout")), (101, true), "{}", r.2);
        let r = sh("./a print | head -n 1");
        assert_eq!(r, (0, "line 0\n".into(), String::new()));
        // Addresses can be rationed too.
        assert_eq!(sh("ulimit -v 200000; ./a room"), (0, "200\n".into(), String::new()));
    }
}

#[test]
fn benchmarks_and_descriptions() {
    let d = Dir::new("bench");
    d.write("a.cld", "// About this.\n\n/// Adds up.\nfn slow(n: i64) -> i64 { var t = 0; for i in 0..n { t += i * i ^ t }; t }\nfn __hidden() {}\nstruct P {\n    x: i64\n}\nbench \"slow\" { keep(slow(1000)) }\nbench \"nothing\" {}\ntest \"t\" { assert(slow(1) == 0) }\n");
    let (code, out, err) = run(&d.0, &["bench", "a.cld"]);
    assert_eq!(code, 0, "{err}");
    let l: Vec<Vec<&str>> = out.lines().map(|l| l.split_whitespace().collect()).collect();
    assert!(l.len() == 2 && l[0][0] == "slow" && l[0][1].parse::<f64>().unwrap() > 0.1 && l[1][2] == "ns", "{out}");
    assert_eq!(run(&d.0, &["test", "a.cld"]).1, "ok    t\n1 passed, 0 failed\n");
    let want = "# a\n\nAbout this.\n\n```claudium\nfn slow(n: i64) -> i64\n```\n\nAdds up.\n\n```claudium\nstruct P {\n    x: i64\n}\n```\n";
    assert_eq!(run(&d.0, &["doc", "a.cld"]).1, want);
    assert!(run(&d.0, &["doc", "std/time"]).1.contains("fn now() -> f64"));
}

/// Talks to the language server the way an editor does.
#[test]
fn editors_get_answers() {
    use std::io::Write;
    let d = Dir::new("lsp");
    d.write("util.cld", "/// A point.\nstruct Spot { x: i64, tag: str }\n/// How far.\nfn far(s: Spot, k: i64) -> i64 { s.x * k }\n");
    let uri = format!("file://{}/main.cld", d.0.display());
    let text = "import \\\"util\\\"\\nfn main() {\\n    let spot = Spot { x: 3, tag: \\\"é\\\" }\\n    var total = far(spot, 2)\\n    total += spot.x\\n    print(\\\"é{spot.tag} {total}\\\")\\n}\\n";
    let mut send = String::new();
    let mut id = 0;
    let mut say = |method: &str, params: String| {
        id += 1;
        // Notifications have no number.
        let id = if method.contains("did") { String::new() } else { format!("\"id\":{id},") };
        let m = format!("{{\"jsonrpc\":\"2.0\",{id}\"method\":\"{method}\",\"params\":{params}}}");
        send += &format!("Content-Length: {}\r\n\r\n{m}", m.len());
    };
    let doc = |more: &str| format!("{{\"textDocument\":{{\"uri\":\"{uri}\"}}{more}}}");
    let at = |l: u32, c: u32| doc(&format!(",\"position\":{{\"line\":{l},\"character\":{c}}}"));
    say("initialize", "{}".into());
    say("textDocument/didOpen", format!("{{\"textDocument\":{{\"uri\":\"{uri}\",\"text\":\"{text}\"}}}}"));
    let mut c = Command::new("timeout").args(["30", EXE, "lsp"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = c.stdin.take().unwrap();
    input.write_all(send.as_bytes()).unwrap();
    // The check runs once nothing else is waiting.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    send.clear();
    let mut say = |method: &str, params: String| {
        id += 1;
        let id = if method.contains("did") { String::new() } else { format!("\"id\":{id},") };
        let m = format!("{{\"jsonrpc\":\"2.0\",{id}\"method\":\"{method}\",\"params\":{params}}}");
        send += &format!("Content-Length: {}\r\n\r\n{m}", m.len());
    };
    let new = |l: u32, c: u32, name: &str| at(l, c).replace("}}", &format!("}},\"newName\":\"{name}\"}}"));
    say("textDocument/references", at(2, 9));
    // `x` is declared in the other file, and in the name `total` something else.
    say("textDocument/rename", new(4, 18, "across"));
    say("textDocument/rename", new(4, 5, "spot"));
    say("textDocument/rename", new(4, 5, "let"));
    say("textDocument/rename", new(5, 5, "say"));
    for help in ["add `import \\\"std/text\\\"`", "did you mean `total`?"] {
        say("textDocument/codeAction", doc(&format!(",\"context\":{{\"diagnostics\":[{{{},\"message\":\"unknown\\nhelp: {help}\"}}]}}", "\"range\":{\"start\":{\"line\":3,\"character\":8},\"end\":{\"line\":3,\"character\":13}}")));
    }
    say("textDocument/hover", at(3, 17));
    say("textDocument/definition", at(3, 17));
    // Inside a string, after a character of two bytes.
    say("textDocument/hover", at(5, 19));
    say("textDocument/didChange", doc(&format!(",\"contentChanges\":[{{\"text\":\"{}\"}}]", text.replace("total += spot.x", "total  += spot."))));
    say("textDocument/completion", at(4, 19));
    say("textDocument/didChange", doc(&format!(",\"contentChanges\":[{{\"text\":\"{}\"}}]", text.replace("spot, 2)", "spot,true)"))));
    say("textDocument/formatting", doc(""));
    say("textDocument/semanticTokens/full", doc(""));
    say("no/such", "{}".into());
    input.write_all(send.as_bytes()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    drop(input);
    let out = String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap();
    let spot = |(line, from, to): (u32, u32, u32)| format!("\"range\":{{\"start\":{{\"line\":{line},\"character\":{from}}},\"end\":{{\"line\":{line},\"character\":{to}}}}}");
    let spots = |l: &[(u32, u32, u32)]| l.iter().map(|p| format!("{{\"uri\":\"{uri}\",{}}}", spot(*p))).collect::<Vec<_>>().join(",");
    for want in [
        "\"diagnostics\":[]",
        "fn far(s: Spot, k: i64) -> i64\\n```\\nHow far.",
        "util.cld\",\"range\":{\"start\":{\"line\":3,\"character\":3}",
        "tag: str",
        "[{\"label\":\"x\",\"kind\":5,\"detail\":\"i64\"},{\"label\":\"tag\",\"kind\":5,\"detail\":\"str\"}]",
        "\"range\":{\"start\":{\"line\":3,\"character\":25},\"end\":{\"line\":3,\"character\":29}},\"severity\":1,\"source\":\"claudium\",\"message\":\"expected i64, found bool\"",
        "far(spot, true)",
        "\"data\":[0,0,6,0,0,0,7,6,1,0,",
        "no/such is not supported",
        &spots(&[(2, 8, 12), (3, 20, 24), (4, 13, 17), (5, 13, 17)]),
        &format!("\"{uri}\":[{}]", [(2, 22, 23), (4, 18, 19)].map(|p| format!("{{{},\"newText\":\"across\"}}", spot(p))).join(",")),
        &format!("util.cld\":[{{{},\"newText\":\"across\"}},{{{},\"newText\":\"across\"}}]", spot((1, 14, 15)), spot((3, 35, 36))),
        "with `spot` this would not compile any more",
        "`let` cannot be a name",
        "[{\"range\":{\"start\":{\"line\":1,\"character\":0},\"end\":{\"line\":1,\"character\":0}},\"newText\":\"import \\\"std/text\\\"\\n\"}]",
        "[{\"range\":{\"start\":{\"line\":3,\"character\":8},\"end\":{\"line\":3,\"character\":13}},\"newText\":\"total\"}]",
        "only names that this project declares can change",
    ] {
        assert!(out.contains(want), "no {want} in:\n{out}");
    }
}
fn built(d: &Dir, args: &[&str]) {
    let (code, _, err) = run(&d.0, args);
    assert_eq!(code, 0, "{args:?} gave: {err}");
}
/// What a program prints, or nothing if this computer does not have it.
fn with(d: &Dir, program: &str, args: &[&str]) -> Option<String> {
    let program = if program.starts_with("./") { d.0.join(program) } else { program.into() };
    let o = Command::new(program).args(args).current_dir(&d.0).env("WINEDEBUG", "-all").stdin(Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).into_owned())
}
#[test]
fn other_systems() {
    let d = Dir::new("systems");
    let exports = "export fn add(a: i64, b: i64) -> i64 { a + b }\nextern \"env\" { fn show(x: i32) }\nfn main() { show(add(40, 2) as i32) }\n";
    d.write("page.cld", exports);
    built(&d, &["build", "--release", "--target", "wasm", "page.cld"]);
    d.write("page.mjs", "import { readFileSync } from 'node:fs'\nconst wasi = { proc_exit(c) { throw c }, args_sizes_get: () => 0, environ_sizes_get: () => 0, args_get: () => 0, environ_get: () => 0 }\nconst none = new Proxy(wasi, { get: (t, k) => t[k] ?? (() => 52), has: () => true })\nconst { instance } = await WebAssembly.instantiate(readFileSync('page.wasm'), { env: { show: x => console.log('shown', x) }, wasi_snapshot_preview1: none })\ntry { instance.exports._start() } catch (c) { console.log('ended', c) }\nconsole.log(instance.exports.add(1n, 2n))\n");
    if let Some(out) = with(&d, "node", &["page.mjs"]) {
        assert_eq!(out, "shown 42\nended 0\n3n\n");
    }
    // Arguments must arrive as they were, though Windows passes them as one line.
    d.write("echo.cld", "import \"std/io\"\nfn main() { print(args()) }\n");
    d.write("twice.cld", "import \"std/process\"\nfn main() {\n    print(unwrap(run(\"./echo\", [\"a\", \"\", \"b c\", \"\\\"\", \"x\\\\\", \"y z\\\\\", \"\\\\\\\"q\", \"\\\\\\\\s \\\"t\\\" \"])).out)\n    print(run(\"x.bat. \", [\"a\"]) is Err(_))\n}\n");
    for f in ["echo.cld", "twice.cld"] {
        built(&d, &["build", "--target", "windows", f]);
        built(&d, &["build", f]);
    }
    // Much in both directions at once, to and from 8 programs.
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c/pipes.cld"), d.0.join("pipes.cld")).unwrap();
    built(&d, &["build", "pipes.cld"]);
    assert_eq!(with(&d, "./pipes", &["./pipes"]).unwrap(), "24\n");
    built(&d, &["build", "--target", "windows", "pipes.cld"]);
    if let Some(out) = with(&d, "wine", &["pipes.exe", "./pipes.exe"]) {
        assert_eq!(out, "24\n");
    }
    if let Some(out) = with(&d, "wine", &["twice.exe"]) {
        assert_eq!(out, with(&d, "./twice", &[]).unwrap().replace("false", "true"));
    }
    // Letters typed in a console.
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c/typed.cld"), d.0.join("typed.cld")).unwrap();
    built(&d, &["build", "--target", "windows", "typed.cld"]);
    if let Some(out) = with(&d, "wine", &["typed.exe"]) {
        assert_eq!(out, "8 bytes: häß é\n6 bytes: 漢字\n11 bytes: 😀 smile!\n5000 bytes\nend\n");
    }
    for (code, target, want) in [
        ("import \"std/thread\"\nfn main() {}\n", "wasm", "does not work on this system"),
        ("fn main() { unsafe { asm(\"nop\", rax = 1) } }\n", "linux-arm64", "`rax` is not a register"),
        ("fn main() { unsafe { asm(\"nop\") } }\n", "wasm", "no assembly code"),
        ("fn main() { unsafe { _ = syscall(39) } }\n", "windows", "`syscall` is only for Linux"),
        ("extern \"z\" { fn zlibVersion() -> i64 }\nfn main() { print(zlibVersion()) }\n", "linux-arm64", "write its whole name"),
        ("fn main() { unsafe { _ = syscall(39) } }\n", "macos-arm64", "`syscall` is only for Linux"),
    ] {
        d.write("no.cld", code);
        let (code, _, e) = run(&d.0, &["build", "--target", target, "no.cld"]);
        assert!(code == 1 && e.contains(want), "{e}");
    }
}

/// What LLVM makes of big pieces of the library is kept, and is the same as built anew.
#[test]
fn pieces_of_the_library_are_kept() {
    let d = Dir::new("kept");
    let build = |from: &str, to: &str, more: &[&str]| {
        let o = Command::new(EXE).args(["build", "--release", "--out", to]).args(more).arg(from).current_dir(&d.0).env("XDG_CACHE_HOME", d.0.join("cache")).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        std::fs::read(d.0.join(to)).unwrap()
    };
    let kept = || {
        let mut all: Vec<PathBuf> = std::fs::read_dir(d.0.join("cache/claudium/parts")).unwrap().map(|f| f.unwrap().path()).collect();
        all.sort();
        all
    };
    d.write("a.cld", "fn main() { var xs = [2.5, 1.5]; sort(mut xs); print(xs) }\n");
    d.write("b.cld", "struct P { a: i64, b: str }\nfn main() {\n    let ps = [P { a: 1, b: \"x\" }]\n    var xs = [3.5, -1.0, 2.0]\n    sort(mut xs)\n    print(\"{ps} {xs}\")\n}\n");
    let first = build("a.cld", "a", &[]);
    let files = kept();
    assert!(!files.is_empty());
    assert!(build("a.cld", "a2", &[]) == first);
    // Another program with the same sort takes them, too.
    build("b.cld", "b", &[]);
    assert_eq!(kept(), files);
    assert_eq!(with(&d, "./b", &[]).unwrap(), "[P { a: 1, b: \"x\" }] [-1.0, 2.0, 3.5]\n");
    // Damaged ones are not used.
    for (i, f) in files.iter().enumerate() {
        let old = std::fs::read(f).unwrap();
        std::fs::write(f, if i == 0 { vec![] } else { old[..old.len() / 2].to_vec() }).unwrap();
    }
    assert!(build("a.cld", "a3", &[]) == first);
    assert_eq!(with(&d, "./a3", &[]).unwrap(), "[1.5, 2.5]\n");
    // They are for this CPU, so others get their own.
    build("a.cld", "a4", &["--portable"]);
    assert_eq!(kept().len(), files.len() * 2);
}
/// Sorting must give the same with one thread and with several, on every system.
#[test]
fn several_cores_sort_like_one() {
    let d = Dir::new("crew");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c/crew.cld"), d.0.join("crew.cld")).unwrap();
    std::fs::write(d.0.join("run.sh"), "CLAUDIUM_CPU_SCORE=$1; export CLAUDIUM_CPU_SCORE; shift; exec \"$@\"\n").unwrap();
    let modes: [&[&str]; 6] = [&[], &["--check-memory"], &["--release"], &["--release", "--check-memory"], &["--target", "windows"], &["--target", "linux-arm64"]];
    std::thread::scope(|s| {
        for (i, mode) in modes.iter().enumerate() {
            let d = &d;
            s.spawn(move || {
                let name = format!("crew{i}{}", if mode.contains(&"windows") { ".exe" } else { "" });
                built(d, &[&["build", "--out", &name], *mode, &["crew.cld"]].concat());
                let program = format!("./{name}");
                for score in ["10", "1000"] {
                    let start: &[&str] = match i {
                        4 => &["wine"],
                        5 => &["qemu-aarch64-static"],
                        _ => &[],
                    };
                    if start.iter().any(|t| with(d, t, &["--version"]).is_none()) {
                        continue;
                    }
                    let out = with(d, "sh", &[&["run.sh", score], start, &[&program]].concat()).unwrap();
                    assert_eq!(out, "0\n", "{mode:?} with score {score}");
                }
            });
        }
    });
}

/// A name with 100 addresses, too many for one packet: the first answer says so, and
/// the program must ask again over TCP. Nobody answers at any of them, and trying all
/// would take 20 seconds. In a network of its own, where port 53 is free.
#[test]
fn long_answers_about_names() {
    let d = Dir::new("names");
    d.write("a.cld", "import \"std/net\"\nimport \"std/time\"\nfn main() {\n    match addresses(\"big.example\") { Ok(a) => print(\"{len(a)} {a[len(a) - 1]}\"), Err(e) => print(e) }\n    let t = now()\n    print(\"{connect(\"big.example\", 1, 0.1) is Err(_)} {now() - t < 5.0}\")\n}\n");
    d.write("resolv.conf", "nameserver 127.0.0.1\n");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c/names.py"), d.0.join("names.py")).unwrap();
    let (code, _, e) = run(&d.0, &["build", "a.cld"]);
    assert_eq!(code, 0, "{e}");
    let own = |script: &str| Command::new("timeout").args(["20", "unshare", "-rnm", "sh", "-c", script]).current_dir(&d.0).stdin(Stdio::null()).output();
    if !own("ip link set lo up && mount --bind resolv.conf /etc/resolv.conf && test -x /usr/bin/python3").is_ok_and(|o| o.status.success()) {
        skip("long answers about names need `unshare`, `ip` and Python");
        return;
    }
    let o = own("ip link set lo up; ip link add d0 type dummy; ip addr add 10.0.1.1/8 dev d0; ip link set d0 up; mount --bind resolv.conf /etc/resolv.conf; /usr/bin/python3 names.py > ready & server=$!; while ! test -s ready; do sleep 0.05; done; ./a; kill $server").unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "100 10.0.0.99\ntrue true\n", "{}", String::from_utf8_lossy(&o.stderr));
}
/// Two sides that both write more than the system keeps for them must not wait for each
/// other. Here it keeps very little, as Windows and macOS do.
#[test]
fn both_sides_may_write() {
    let d = Dir::new("both");
    d.write("a.cld", r#"import "std/http"
import "std/http2"
import "std/https"
import "std/io"
import "std/net"
import "std/tasks"
import "std/text"
import "std/thread"
import "std/tls"
fn ask(port: i64, safe: bool) {
    let up = repeat("abc", 1000000)
    var c = if safe { unwrap(connect_http2("localhost", port, 5.0)) } else { http2_over(unwrap(connect("127.0.0.1", port, 5.0)), "x") }
    var all: [Request] = []
    for path in ["/a", "/b", "/c"] { push(mut all, Request { method: "POST", path: copy(path), query: "", headers: [], body: copy(up) }) }
    var got = 0
    for a in send_requests(mut c, all) { got += len(unwrap(copy(a)).body) }
    print(got)
}
fn answer(move c: Stream, id: Identity, safe: bool) {
    var c = c
    wait_at_most(mut c, 5.0)
    if safe { _ = unwrap(encrypt(mut c, id)) }
    _ = serve_http(mut c, 3000000, fn(r: Request) { response(200, "text/plain", repeat("0123456789", len(r.body) / 10)) })
}
fn main() {
    var id = unwrap(load_identity("k.pem", "k.key"))
    offer_http2(mut id)
    for safe in [false, true] {
        let l = unwrap(listen("127.0.0.1", 0))
        let port = port_of(l)
        let mine = copy(id)
        let t = spawn(fn() {
            let (c, _) = unwrap(accept(l))
            answer(c, mine, safe)
        })
        ask(port, safe)
        wait(t)
        let l = unwrap(listen("127.0.0.1", 0))
        let port = port_of(l)
        let mine = copy(id)
        run_tasks(fn() {
            start(fn() { ask(port, safe) })
            let (c, _) = unwrap(accept(l))
            answer(c, mine, safe)
        })
    }
}
"#);
    let made = Command::new("openssl").args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "k.key", "-out", "k.pem", "-days", "2", "-subj", "/CN=test", "-addext", "subjectAltName=DNS:localhost"]).current_dir(&d.0).stdin(Stdio::null()).output();
    let own = |script: &str| Command::new("timeout").args(["60", "unshare", "-rn", "sh", "-c", script]).current_dir(&d.0).env("SSL_CERT_FILE", d.0.join("k.pem")).stdin(Stdio::null()).output();
    let small = "ip link set lo up && ip link set lo mtu 16384 && for f in rmem wmem; do echo '4096 16384 16384' > /proc/sys/net/ipv4/tcp_$f; done";
    if !made.is_ok_and(|o| o.status.success()) || !Path::new("/usr/lib/libssl.so").exists() || !own(small).is_ok_and(|o| o.status.success()) {
        skip("two sides that write at once need OpenSSL, `unshare` and `ip`");
        return;
    }
    for flags in [&["build"][..], &["build", "--check-memory"]] {
        let (code, _, e) = run(&d.0, &[flags, &["a.cld"]].concat());
        assert_eq!(code, 0, "{e}");
        let o = own(&format!("{small}; ./a")).unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), "9000000\n".repeat(4), "{}", String::from_utf8_lossy(&o.stderr));
    }
}
/// What this compiler writes by itself must be right to tools that check such files,
/// and still run after they have changed it.
#[test]
fn tools_understand_programs() {
    let d = Dir::new("tools");
    d.write("a.cld", "struct P { x: i64, names: [str] }\nfn main() {\n    let p = P { x: 2, names: [\"a\", \"b\"] }\n    let x = p.x\n    let f = fn(k: i64) -> i64 { k * x }\n    print(\"{p} {f(4)}\")\n}\n");
    d.write("c.cld", "extern \"c\" { fn abs(x: i32) -> i32 }\nfn main() { print(abs(-8)) }\n");
    for (file, want) in [("a.cld", "P { x: 2, names: [\"a\", \"b\"] } 8\n"), ("c.cld", "8\n")] {
        for how in ["--out", "--debug"] {
            built(&d, &[&["build"][..], &[how], if how == "--out" { &["p"] } else { &["--out", "p"] }, &[file]].concat());
            let r = tool(&d.0, "readelf", &["-aW", "p"]);
            assert!(r.0 == 0 && r.2.is_empty(), "{file} {how}: {}", r.2);
            let r = tool(&d.0, "llvm-dwarfdump", &["--verify", "p"]);
            assert!(r.0 == 0 && r.1.contains("No errors."), "{file} {how}: {}", r.1);
            assert_eq!(tool(&d.0, "strip", &["p"]).0, 0);
            assert_eq!(with(&d, "./p", &[]).unwrap(), want);
        }
    }
}
