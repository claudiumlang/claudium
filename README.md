# Claudium

A small, general-purpose compiled language. It is at home on Linux on x86-64, and also makes
programs for ARM64, Windows, macOS and WebAssembly. It aims for the speed of
Rust programs with far shorter builds.

```claudium
struct Ball { x: f64, y: f64, dx: f64, dy: f64 }

fn step(mut balls: [Ball], dt: f64) {
    for mut b in balls {
        b.x += b.dx * dt
        b.y += b.dy * dt
    }
}

fn main() {
    var balls: [Ball] = []
    push(mut balls, Ball { x: 0.0, y: 0.0, dx: 1.0, dy: 2.0 })
    step(mut balls, 0.5)
    print("the ball is at {balls[0].x}, {balls[0].y}")
    //> the ball is at 0.5, 1.0
}
```

- **Everyday builds** take milliseconds. Claudium writes the machine code and the
  executable itself; no assembler, linker or other tool is involved.
- **Release builds** go through LLVM for fast programs.
- **Memory is safe without a garbage collector.** Every value has one owner.
  There are no stored references, so there are no lifetimes to write.
- **Threads without data races.** Threads own what they use. `par_map` runs a function on
  all CPU cores.
- **Both kinds of build behave the same**, including integer overflow, rounding
  and panics. Tests compare them on hundreds of programs.

How it compares with Rust, measured and including the losses:
[docs/benchmarks.md](docs/benchmarks.md).

## Install

**Ready to use**, for Linux on x86-64 with glibc 2.39 or newer (Ubuntu 24.04, Fedora 40, Arch):
take `claudium-0.1.0-linux-x86_64.tar.gz` from the
[releases](https://github.com/claudiumlang/claudium/releases), unpack it, and put `claudium`
in a folder of your `PATH`. The library is inside, so this one file is all.

**From source** you need a recent Rust (1.101 is what it was tested with):

```sh
cargo install --git https://github.com/claudiumlang/claudium
```

Release builds of *your* programs also need `clang` and `lld`, as recent as possible: only version
23 was tested, and old ones do not understand all of the LLVM code. On Arch
Linux: `sudo pacman -S --needed clang lld`. Everyday builds on Linux need nothing else.

The compiler also works on Linux on ARM64 and on Windows, and compiles for macOS, where nobody
has tried it yet. On these it always needs `clang` and `lld`, for everyday builds as well.
[What has been tested](docs/limitations.md#limits-of-other-systems).

Cargo puts `claudium` in `~/.cargo/bin`. If your shell cannot find it, add that
folder to your `PATH` (in fish: `fish_add_path ~/.cargo/bin`).

## First program

Save this as `hello.cld`:

```claudium
fn main() {
    let name = "world"
    print("Hello, {name}!")
    //> Hello, world!
}
```

```sh
claudium run hello.cld               # build and run
claudium build hello.cld             # make an executable called `hello`
claudium build --release hello.cld   # the same, optimized
```

## Commands

| Command | What it does |
|---|---|
| `claudium run FILE [ARGS...]` | Builds and runs. Arguments after the file go to your program. |
| `claudium build FILE` | Makes an executable in the current folder, named after the file. |
| `claudium check FILE` | Only looks for errors. |
| `claudium test FILE` | Runs the file's `test` blocks. |
| `claudium bench FILE` | Measures the file's `bench` blocks, optimized. |
| `claudium fmt FILES OR FOLDERS` | Sets spaces and indentation. With `--check`, only lists files that need it. |
| `claudium add NAME ADDRESS [VERSION]` | Uses a package from git, pinned to one commit. |
| `claudium doc FILES OR FOLDERS` | Describes what they offer, as Markdown. Also for the library: `claudium doc std/time`. |
| `claudium lsp` | The language server for editors; [how to set it up](docs/guide.md#editors). |
| `claudium version`, `claudium help` | |

Options go before the file:

| Option | Meaning |
|---|---|
| `--release` | Optimize. Use it for anything you measure or give to others. |
| `--portable` | With `--release` on Linux on x86-64: run on any such CPU since about 2009. Without it, the program may need the CPU model it was built on. |
| `--out PATH` | Where `build` puts the executable. |
| `--target NAME` | With `build`: make a program for another system: `linux-arm64`, `windows`, `macos-arm64`, `macos-x64`, `wasm` or `linux-x64`; [what differs](docs/reference.md#other-systems). Needs clang and lld. |
| `--lib` | With `build`: make a shared library and a C header from the functions marked `export`. |
| `--bare` | With `build`: make an object file that needs no operating system. |
| `--debug` | Let `gdb` show parameters and variables. With `--release`, also keep what `gdb` and `perf` need to show lines; everyday builds always do that. |
| `--time` | Show how long each step took. |
| `--check-memory` | Report memory still in use when `main` ends. Threads get a second to finish first. For finding compiler and library bugs; safe programs cannot leak by accident. |
| `--keep-ir PATH` | With `--release`: also save the LLVM code. |

`build` replaces an older program of the same name, but refuses to overwrite any
other kind of file.

## Where to go next

- [docs/guide.md](docs/guide.md): learn the language, start to finish.
- [docs/reference.md](docs/reference.md): every feature and library function.
- [docs/internals.md](docs/internals.md): how the compiler works and how to change it.
- [docs/limitations.md](docs/limitations.md): what does not work, or is slow.
- [examples/bricks.cld](examples/bricks.cld): a small game using SDL3.
  Run it with `claudium run examples/bricks.cld` (needs the `sdl3` package).
- [examples/kernel](examples/kernel/kernel.cld): a program that boots without an
  operating system.

## Limits of version 0.1

[docs/limitations.md](docs/limitations.md) lists everything that is known not to work or to be slow, and [TO_DO.md](TO_DO.md) what is planned. This is a young compiler: expect rough edges, and keep tests for anything that matters.

## License

Claudium may be used under either of the [Apache License 2.0](LICENSE-APACHE) and the
[MIT license](LICENSE-MIT), as you like. Whatever you contribute to it comes under both,
unless you say otherwise.
