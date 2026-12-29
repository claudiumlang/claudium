# Claudium design

Status: approved 2026-12-25, with a request to look for more effective approaches first. The "Speed features" section is the result.

## Intent

A general-purpose compiled language for games, apps and everything else, built
from the ground up, with documentation good enough to pick it up again later.

What the owner asked for:

- Faster than Rust in overall runtime performance, if possible.
- If that is not possible, faster than Rust at compiling. This one must hold.
- Rust's strengths and weaknesses as the inspiration.
- Full usage instructions.

Everything below that is not in that list is a proposal by the builder.

## What Rust taught us

| Rust does | Effect | Claudium does |
|---|---|---|
| Optimizes through LLVM | Fast programs, slow builds | LLVM for release only; own code generator for everyday builds |
| Copies generic code per type, then asks LLVM to clean up | Fast programs, a lot of work for LLVM | Copies per type too, but only what is reachable, once per program |
| Tracks reference lifetimes across functions | Memory safety, complex rules | No stored references, so ownership checks stay inside one function |
| Checks list indexes | Safety, some lost speed | Keeps the checks; skips them where a loop proves them unnecessary |
| Targets a generic CPU by default | Portable, leaves speed unused | Release targets the current CPU by default; `--portable` turns it off |
| Supports unwinding after a panic | Extra code paths | A panic prints the location and exits |
| Links through a general linker | Tens of milliseconds per build | Everyday builds write the executable directly |

### Measurements behind this (this machine, AMD A12-8830B)

Sieve of 50 million plus `fib(38)`, three runs each:

| | Compile | Run |
|---|---|---|
| `rustc -O` | 0.31-0.32 s | 1.37-1.41 s |
| `rustc -O`, native CPU, 1 codegen unit | 0.30-0.32 s | 1.36-1.38 s |
| LLVM IR through `clang -O3`, linked with lld | 0.12-0.13 s | 1.32-1.34 s |

The IR came from equivalent C with no index checks, so it stands in for
Claudium's release path and is not a Claudium result. It is one small program.

## Goals

1. Everyday builds at least 10x faster than `rustc` debug builds on the
   benchmark programs.
2. Release builds at least 2x faster than `rustc -O` on the same programs.
3. Release programs within 5% of `rustc -O` or better on every benchmark, and
   ahead on some.
4. Can open a window and draw through SDL3, so games and apps are possible.
5. Documentation a newcomer can follow from install to a finished program.

Goals 1-3 are targets, not promises. The benchmark report prints real numbers,
including losses, against both `rustc -O` and `rustc -O -C target-cpu=native`.

## Non-goals for version 1

Threads, closures, a package manager, editor support, Windows, macOS, ARM,
incremental compilation, and a compiler written in Claudium itself.

## Anti-goals

- Winning benchmarks by silently dropping safety checks.
- Claiming to be faster than Rust in general on the strength of a few programs.

## Approaches considered

1. **Own code generator only.** Fastest builds, fully from the ground up.
   Programs would run well behind optimized Rust.
2. **LLVM only.** Programs match Rust. Builds beat Rust, but cannot get below
   LLVM's and the linker's own time.
3. **Both (chosen).** Own code generator for everyday builds, LLVM for release.
   Costs a second backend, and both must behave identically.

The owner gave outcomes and left the method open, so the builder chose 3: it is
the only one that serves both goals.

## Speed features

Matching Rust's optimizer gives a tie. These are what can put Claudium ahead,
because ordinary Rust does not do them by default. Measured as Rust prototypes
on this machine, best of five:

| Idea | Ordinary Rust | With the idea | Gain |
|---|---|---|---|
| `soa [T]` lists: each field stored in its own array | 87.2 ms | 19.9 ms | 4.4x |
| `sum` and `dot` add in 16 lanes, in a fixed documented order | 58.3 ms | 3.6 ms | 16x |
| Maps use a fast hash | 138.6 ms | 63.6 ms | 2.2x |
| Pooled allocator that is told the size when freeing | 82.6 ms | 28.8 ms | 2.9x |

- `soa` is one word on the list's type. Functions taking `[T]` accept both.
  Fields must be plain numbers or bools.
- The lane order is part of the language, so both build modes give identical
  sums. The result can differ in the last digits from adding left to right.
- The fast hash does not resist deliberately chosen colliding keys. Rust's
  default does. The documentation must say so.
- Rust can do all four by hand or with libraries. Benchmarks must label them
  as differences in defaults, not as something Rust cannot do.

Also adopted: everyday builds write dynamic executables directly, so programs
using C libraries need no linker either; and the everyday generator keeps
variables in registers, so those programs run well ahead of Rust debug builds.

Rejected: relaxed floating point everywhere (results would differ between build
modes), removing index checks (anti-goal), a build cache (builds should be
fast enough without one). Deferred: `par for` loops across CPU cores, the
first candidate after version 1.

## The language

```
import "std/io"

struct Ball { x: f32, y: f32, dx: f32, dy: f32 }

enum Shape {
    Circle(f32)
    Rect(f32, f32)
}

fn area(s: Shape) -> f32 {
    match s {
        Circle(r)  => 3.14159 * r * r
        Rect(w, h) => w * h
    }
}

fn step(mut balls: [Ball], dt: f32) {
    for mut b in balls {
        b.x += b.dx * dt
        b.y += b.dy * dt
    }
}

fn main() {
    var balls: [Ball] = []
    push(mut balls, Ball { x: 0.0, y: 0.0, dx: 1.0, dy: 2.0 })
    step(mut balls, 0.016)
    print("{balls[0].x} {area(Circle(2.0))}")
}
```

- **Types:** `i8`-`i64`, `u8`-`u64`, `f32`, `f64`, `bool`, `str`, structs, enums
  with data, fixed arrays `[T; N]`, growable lists `[T]`.
- **Inference:** inside functions only. Signatures are always written out, so
  each function can be checked alone.
- **Generics:** `fn max<T>(a: T, b: T) -> T`, checked per concrete type.
- **Errors:** `Option<T>` and `Result<T, E>` with `?`.
- **C libraries:** `extern "SDL3" { fn SDL_Init(flags: u32) -> bool }`, plus an
  opaque `ptr` type usable only with `extern` functions.

### Memory

- Every value has one owner and is freed when its owner goes out of scope.
- Assigning or returning a list or string moves it. `copy(x)` duplicates it.
- Arguments are read-only borrows by default. `mut` gives the callee exclusive
  access and must be written at the call as well. `move` hands over ownership.
- References cannot be stored or returned, so there are no lifetimes. Linked
  structures use indexes into lists.
- One call may not pass the same variable, or the same field of it, as `mut` and
  as anything else. Different fields are independent.

This also tells LLVM that mutable arguments never overlap.

### Safety, identical in both build modes

- An index out of range, division by zero, or a failed `unwrap` panics.
- Integer overflow wraps, always. Rust panics in debug and wraps in release.
- Calls into C libraries are the one place memory safety is not guaranteed.

## The compiler

Written in Rust with no dependencies: it is installed, and the owner's other
projects use it. The compiler's own language does not limit the speed of the
programs it produces.

```
source -> tokens -> syntax tree -> checked, typed IR -+-> x86-64 -> executable
                                                      +-> LLVM IR -> clang -> lld
```

Commands: `claudium run`, `claudium build`, `claudium build --release`,
`claudium check`, `claudium test`.

- Everyday builds need no external tool, even when the program uses a C library.
- Release builds need `clang` and `lld`. Both are installed. If missing, the
  error names the package to install.
- Errors show file, line, the source text and a suggested fix where known.
- Target: x86-64 Linux.

## Verification

- Every test program runs through both backends and must give the same output.
- Programs that must be rejected are tested for the exact error.
- Benchmarks pair each Claudium program with an equivalent safe Rust one: sieve,
  recursion, n-body, matrix multiply, sorting, string building, struct updates.
- An SDL3 demo proves the C library path.

## Documentation

`README.md` (install, first program), `docs/guide.md` (tutorial),
`docs/reference.md` (every feature and built-in), `docs/internals.md` (how the
compiler works, how to extend it), `docs/benchmarks.md` (results and how to
reproduce them). Every code example is compiled by the test suite.

## Order of work

1. Language core with both backends and the comparison tests.
2. Enums, `match`, generics, errors, multiple files.
3. C libraries and the SDL3 demo.
4. Benchmarks, tuning, documentation.

Each step ends with a working compiler.

## Left to the builder

IR layout, register allocation, allocator design, standard library contents
beyond printing, files, math and strings, and exact error wording.
