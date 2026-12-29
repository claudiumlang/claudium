# Known limitations

Everything known that Claudium cannot do, does slowly, or does differently from what
one might expect. State on 2026-12-29.

## Fixed

| | Where | What it was | Now |
|---|---|---|---|
| 1 | macOS | a program started by one thread could inherit a file another thread was opening | programs only get what is meant for them |
| 2 | Windows | the same with pipes | the same |
| 3 | Windows | `run` and `run_with` looked at the pipes every millisecond, or without a pause | they sleep until something happens |
| 4 | `std/net` | long answers of a name server were only used in part | asks again over TCP |
| 5 | WebAssembly | freed memory was said not to be joined | it is; the note was out of date |
| 6 | Threads | the stacks of threads that ended were kept | what they used is given back when a thread ends |
| 7 | Threads | `spawn`, `par_map` and `par_each` started new threads each time | idle threads are used again |
| 8 | Libraries for C | each thread that ever came in kept 4 KB | freed when the thread ends |
| 9 | C libraries | C could not call Claudium on a thread of its own | it can |
| 10 | `std/sorted` | adding got slower above ten million entries | it does not |
| 11 | `sort` | a fifth slower than Rust's for numbers | faster from about 600 random numbers on, see below |
| 12 | ARM64, Windows, macOS | C functions could not take or return whole structs | they can |
| 13 | ARM64, Windows, macOS | no `asm` | there is; not for WebAssembly |
| 14 | macOS | `extern` only for `"c"` and `"m"` | any library, and frameworks |
| 15 | Linux on ARM64 | no `extern` | any library |
| 16 | ARM64, Windows, macOS | no `std/tls` | works with OpenSSL 3 |
| 17 | macOS | had never run on a real Mac | all test programs right, as everyday and as release builds, on macOS 15 and 26 with an Apple processor, and on macOS 26 with an Intel one |
| 18 | Library | many functions were 2 to 50 times slower than Rust's | see below |
| 19 | `parse_float` | numbers with more than 19 digits could be off by the last bit | always the nearest number |
| 20 | `Map`, `Set` | the hash was predictable, so somebody who picked the keys could make a map slow | it starts from a secret number |
| 21 | `Map` in everyday builds | big maps were up to 1.7 times as slow as before they were rebuilt | as fast as then, or faster |
| 22 | `std/tls` | only for clients | for servers too |
| 23 | Lists | adding structs one by one half as fast as in Rust | 0.9 times |
| 24 | Library | no HTTP and no patterns | `std/http`, `std/https`, `std/regex` |
| 25 | `Map`, `Set` | looking for a key that is not there could go on forever in a small, nearly full map whose keys come and go | looks at each part of the table once at most |
| 26 | `std/http`, `std/tls` | somebody who sent a byte now and then could keep a server busy forever | messages have to go on at some speed |
| 27 | `std/http` | bodies had to be in memory whole | they can come and go piece by piece |
| 28 | `std/regex` | followed the pattern step by step | builds an automaton, 2 to 3,800 times as fast on 1 MB of text |
| 29 | Debuggers | showed lines, but no variables | they do with `--debug` |
| 30 | Constants | two that used the same functions could be refused with "needs itself to be worked out" | only a real circle is |
| 31 | C libraries of one's own | a program found them only in the folder where it was built | also beside the program |
| 32 | Windows, Linux on ARM64 | had only run with Wine and qemu | all test programs right on Windows Server 2025 and on Ubuntu 24.04 with an ARM64 processor |
| 33 | `std/math` | `sin`, `cos` and `tan` got worse above a million and were useless at 10^17; `atan2`, `hypot` and `-0.0` were wrong at their edges | right for every number, compared with the C library |
| 34 | Library | no compression | `std/gzip`, and HTTP uses it |
| 35 | Editors | no renaming, no list of uses | both, and corrections for unknown names |
| 36 | Everyday programs with C libraries | `readelf` and `strip` could not read them | they can |
| 37 | Release builds | `0.0 / x * y` could give 0 when `x` is 0, by a mistake of LLVM | "not a number", but for [two rare cases](internals.md#a-mistake-of-llvm) |
| 38 | Everyday builds | nothing at all was optimized | a few cheap improvements: up to 2.8 times as fast, and they take no longer to build |
| 39 | Library | no HTTP/2, no cookies kept, only whole bodies compressed | `std/http2`, `std/cookies`, and compression piece by piece |
| 40 | `sort` | small lists, and long ones already in order, were often slower than in Rust | ordered numbers are up to 2 times as fast, short texts about even or better |
| 41 | Programs with C libraries | needed OpenSSL as soon as they imported `std/https`, used or not | only what is used |
| 42 | `soa` lists | with 1024 items or more the columns got in each other's way in the CPU | up to 2.8 times as fast |
| 43 | The compiler | ran only on Linux on x86-64 | on ARM64 and on Windows too, see [below](#limits-of-other-systems) |
| 44 | `sort_by` on a `soa` list | release builds damaged items of 4 or 8 bytes | right, and tested |
| 45 | `Regex` | repeating what can be empty, as in `(\|a)*`, gave other matches than Rust and Python | the same as Rust in 35,000 random cases |
| 46 | The compiler | long sums, functions with thousands of variables and many computed constants took seconds | 20,000 terms 0.04 s, 4,000 variables 0.05 s, 3,000 constants 0.06 s |
| 47 | Collections | a program could change their inner fields and so make the library read memory that is not its own | only the library can |
| 48 | Everyday builds | reading one field of a `union` after storing another could give the old value | gives the new one |
| 49 | Library | output to a full disk was lost without a word; endless recursion said nothing | both are reported, see [Panics](reference.md#panics) |
| 50 | `std/regex` | `all_matches` and `replace_matches` took quadratic time with a few patterns: half a minute for 80,000 letters | 0.07 s, and twice that for twice the text |
| 51 | The language | `m[f()][g()]` and `pick(m[f()], g())` called `g` first | `f` first |
| 52 | Release builds | a panic in the library only named a line in `std/` | also the line of the program |
| 53 | Windows | letters outside ASCII typed at a console arrived as `?` or one byte each, and paths of 260 characters and more failed | both work |
| 54 | Release builds | `sort` was optimized again in every build | once for each type of items |
| 55 | Tasks | a program could hang for ever, about once in 700 runs of a test, if `run_tasks` began or ended on one thread while another woke a task | both use the same kind of lock |

## Where the library still loses to Rust

`bash bench/wide/run.sh` measures 125 library functions and 84 small programs in both
languages, with `rustc -O -C target-cpu=native`. On the AMD PRO A12-8830B, by the shortest of
eight runs, 128 were faster, 59 about even and 22 slower; about ten change sides from one
time to the next. The slower ones:

| Case | Speed against Rust | Why |
|---|---|---|
| `char_count` | 0.54x | Rust knows that its text is valid UTF-8 and only counts bytes; a `str` here may hold anything |
| A chain of `Option` steps in a loop | 0.57x | LLVM turns Rust's version into vector code, but not this one |
| More threads than two at one `Shared` value | 0.4x to 1.2x | how waiting threads take turns. With two it is 1.5x |
| Shortest paths (`dijkstra`) | 0.9x | |
| `find` with many near misses | 0.7x to 1.07x | |
| `sum`, `max` and simple loops over 100,000 numbers, adding structs | 0.84x to 1.04x | the same instructions; it changes from run to run |
| Functions that call themselves (`ackermann`, going through a tree or a graph) | 0.82x to 0.94x | where the code lies in memory. `fib` is even |
| An expression parser, printing many formatted lines, going through characters, roman numbers | 0.88x to 0.93x | |
| `log2` | 0.92x | fused operations are left out, so that all builds and CPUs give the same result |

## Where sorting still loses to Rust

`bash bench/sorts/run.sh` measures 675 cases against `sort_unstable`: numbers, structs
and texts, 10 to 1,000,000 of them, in 13 kinds of order. On one core of an AMD PRO
A12-8830B, 529 were faster, 103 about even and 43 slower. Typically 4-byte numbers are 1.4
times as fast, 8-byte ones and text 1.5 times, decimals twice, and structs even.

- **10 or 20 numbers in a sawtooth order:** up to 30 % slower. The benchmark sorts the same
  list again and again, so the CPU learns Rust's branches by heart. With lists that differ it
  is the other way round.
- **50 or 100 structs with `sort_by`:** up to 30 % slower in some orders.
- **Decimals with only a few different values:** up to 25 % slower.
- **Text already in order:** up to 35 % slower for 50 or 100, and 100,000 take more than
  twice as long. Most of that is where the benchmark's texts lie in memory.
- **`sort_by` and types with their own `<`** always use one core, because the comparison
  might change something. `par_sort_by` takes only functions for which that is ruled out.
- Several cores need memory for a second list while they sort. Setting
  `CLAUDIUM_CPU_SCORE=10` keeps a program on one core.
- The first release build with `sort` for a type of items takes about half a second, because
  LLVM optimizes the sort for that type. The result is kept in `~/.cache/claudium/parts` (at most
  400 files, and you can delete them at any time), so later builds take a tenth to a fifth of a
  second, also those of other programs. `sort_by` is only kept if it is big enough and the
  comparison is the same.

## Limits of other systems

- **All:** everyday builds for another system need clang and lld too.
- **The compiler itself** makes everyday programs without other tools only on Linux on x86-64.
  On other systems it needs clang and lld for them, so a build takes a few tenths of a
  second; `--lib` works only on Linux on x86-64. On ARM64 it was tried with qemu, where it
  makes the same files, and on Windows with Wine, where all test programs are right. It
  compiles for macOS, but nobody has run it there, nor on a real computer of the other kinds.
- **WebAssembly:** no threads, no network, no other programs, no `asm`. Memory never
  goes back to the host, which has no way to take it.
- **Windows:** `.bat` and `.cmd` files are refused, because Windows takes their arguments
  apart in ways nobody can make safe.
- **macOS:** encryption needs OpenSSL 3 from Homebrew. Programs have no signature from
  Apple, so one that came through a browser has to be allowed first.
- **`syscall`** exists only on Linux.
- **Without an operating system:** one core, below the first 2 GB of addresses.

## Limits of the language and library

- Release builds do not say which line of the program called the library if the call went
  through a function stored in a variable, or if a map found a mistake in itself.
- On Linux a list of more than 64 KB reserves 32 MB of addresses, not memory, so it can grow
  without being moved. If addresses are rationed when the program starts (`ulimit -v`), it
  takes only what it needs. Strict overcommit (`vm.overcommit_memory=2`) is not noticed.
- On macOS, programs started from a task inherit that many files may be open.
- No references inside values, no macros, no catching of panics: left out on purpose,
  see [TO_DO.md](../TO_DO.md).
- One value on the stack may take up to 1 MB. Longer lists belong in a `[T]`.
- `upper` and `lower` change only the letters A to Z; `std/unicode` has the rest.
- `std/http2` works with whole bodies and answers the requests of a connection one after
  another. For bodies in pieces there is HTTP/1.1.
- `std/cookies` has no list of endings under which anybody can register names, such as
  `co.uk`, so it cannot refuse a cookie for all of them.
- `std/regex` knows no `\1` and no looking around, on purpose. `regex()` takes 2 to 570
  microseconds, so keep what it gives.

## Limits of the compiler

- Everyday builds use only instructions that every x86-64 CPU has, so no AVX.
- Everyday programs always sit at the same addresses, and nothing in them guards against
  attacks on mistakes in `unsafe` code or in C libraries. They are for trying things out: give
  others release builds.
- An `else if` chain may have 1000 links.
- Editors leave constants alone that take long to work out; `claudium check` does not.
- There is no public registry: packages come from git addresses.
