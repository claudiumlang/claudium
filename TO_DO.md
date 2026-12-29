# To do

Where Claudium stands next to Rust, and what to build next. Work goes from top to
bottom: each milestone makes the ones below it easier.

## Is it as general as Rust?

No. For a single-file tool, a game or number crunching it does the job, but Rust
has ten years of extra breadth.

| Area | Rust | Claudium today |
|---|---|---|
| Memory safety without a garbage collector | yes | yes, with simpler rules and fewer possibilities |
| Build speed | slow | 14 to 44 times faster in everyday builds |
| Generics, enums, `match`, error handling | yes | yes |
| Functions as values, closures | yes | yes |
| Threads without data races | yes | yes |
| Clean-up code of your own (`Drop`) | yes | yes |
| Traits, operator overloading | yes | yes; generic bodies are checked per type |
| Recursive types | `Box`, `Rc` | yes, `box` |
| Code that runs while compiling | parts of the language | the whole language |
| Raw memory, SIMD, inline assembly | yes | yes |
| Libraries for C and Python, kernels | yes | yes |
| Files, folders, processes, network | yes | yes, with HTTP and encrypted connections |
| Many connections on one thread | `async` | yes, without `async` functions; on Linux, Windows and macOS |
| Macros | yes | no |
| Packages | 200,000 or so | the tool is there, the packages are not; C libraries work directly |
| Editor support, formatter, debugger | yes | yes; debuggers show variables with `--debug` |
| Systems | nearly all | Linux on x86-64 and ARM64, Windows, macOS, WebAssembly, none at all |

## 1. Functions as values, and threads

The biggest gap, and everything else leans on it.

- [x] Tuples: `(i64, str)`, `t.0`, `let (a, b) = pair()`
- [x] Function values: store, return and pass them; `fn(i64, mut str) -> bool`
- [x] Closures. Written directly in a call, they may use and change the variables
      around them. Stored ones own what they use
- [x] Clean-up functions for structs that hold a file, a socket or a lock
- [x] Threads: `spawn`, `wait`, channels, `Shared<T>`, `par_map`, `par_each`.
      No data races are possible, because values are handed over, never shared
- [x] Claudium functions as callbacks for C libraries

## 2. Comfort

- [x] Patterns: nested, ranges `'a'..='z'`, tuples, and `if` conditions
- [x] Tests on patterns, `if x is Some(n) && n > 3`, and early exits,
      `let Some(n) = x else { return }`
- [x] Labels, to leave an outer loop
- [x] `a..=b` ranges and loops with a step
- [x] `x.f(y)` as another way to write `f(x, y)`, unless `f` changes `x`
- [x] Multi-line strings, and number formats such as `{x:8.2}`

## 3. Library

- [x] Sets, sorted maps, queues, priority queues
- [x] Folders, paths, file details, reading big files piece by piece
- [x] Starting other programs and reading their output; environment variables
- [x] TCP and UDP
- [x] HTTP/1.1 and HTTP/2 as client and server, encrypted too, with bodies piece by piece,
      compression and cookies; patterns in text (`std/regex`)
- [x] JSON, CSV, dates, Unicode-aware text, compression
- [x] Random numbers fit for secrets, SHA-256; TLS through a C library

## 4. Abstraction

- [x] Interfaces: `interface Shape { fn area(self) -> f64 }`, `impl Shape for Circle`,
      and `<T: Shape>`, so that mistakes are reported at the call
- [x] Values of different types behind one interface: `[any Shape]`
- [x] Operators for your own types: `fn +(a: Vec2, b: Vec2) -> Vec2`
- [x] Recursive types without a list: `box T`
- [x] Constants worked out once, by running ordinary functions while compiling

## 5. Close to the machine

- [x] SIMD types: `f32x8`, `i32x4`, `u8x16` and so on
- [x] Marked unsafe blocks, `unsafe { }`: raw reads, writes and inline assembly
- [x] C structs by value, unions, variable argument lists
- [x] Building `.so` libraries that C and Python can load: `build --lib`
- [x] Programs without an operating system: `build --bare`

## 6. Tools

- [x] Line numbers for `gdb` and `perf`, and a call trace after a panic
- [x] Variables in `gdb`, with `--debug`
- [x] `claudium fmt`
- [x] Editor support (a language server): `claudium lsp`, with renaming that proves itself
- [x] Packages, `claudium add`: a file listing dependencies, fetched from git and pinned
- [x] `claudium doc`, and benchmarks beside tests: `bench` blocks

## 7. Other systems

- [x] Linux on ARM64
- [x] WebAssembly
- [x] Windows
- [x] macOS, on Apple's processors and Intel's
- [x] Run the tests on real Macs, with Apple's processors and Intel's
- [x] Run them on real Windows and on a real ARM64 Linux
- [x] The compiler itself on ARM64 Linux and Windows, tried with qemu and Wine
- [ ] The compiler itself on macOS: it compiles for it, but nobody has run it there

## 8. Many things at once on one thread

- [x] An event loop for thousands of connections: `std/tasks`
- [x] The same on Windows, which has no `epoll`
- [x] Other threads wake the loop at once, instead of within 1 to 16 ms

## Left out on purpose

- **References stored in values.** They would bring lifetimes back.
- **Macros.** Constants worked out while compiling cover most uses.
- **Catching panics.** `Result` is for errors a program can handle.
