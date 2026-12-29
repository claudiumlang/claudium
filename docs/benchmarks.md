# Claudium and Rust, measured

Each program in [`bench/`](../bench) exists in both languages, written the same way
and in safe code. Both versions must print the same result.

Measured on 2026-12-29 with an AMD PRO A12-8830B (4 cores, 2016), Arch Linux, rustc
1.101.0 and LLVM 23.1.7. Shortest of several runs. Differences below about 5% are
noise. Repeat it with `cargo bench`; it takes a few minutes.

## In short

- **Building:** everyday builds are 13 to 40 times faster than plain `rustc`.
  Release builds are 1.1 to 3.8 times faster than `rustc -O`. The aim was 2 times
  everywhere; the smallest programs miss it, because starting LLVM and the linker
  alone takes most of the time.
- **Running:** out of 12 programs, 8 are clearly faster than `rustc -O`, 3 are 4 to 7%
  faster, and `mandelbrot` is 6% slower. Against Rust built for the same CPU, 9 are faster,
  2 even, and `mandelbrot` is 6% slower.
- **Everyday builds** also run 1.4 to 13 times as fast as Rust debug builds, and 3 of the 12 come
  within 10% of their own release build.
- **Single library functions and small programs:** `bash bench/wide/run.sh` compares 209 of
  them. By the shortest of eight runs 128 were faster, 59 even and 22 slower; about ten
  change sides from one time to the next.
  [The slower ones](limitations.md#where-the-library-still-loses-to-rust).

This does not show that Claudium is faster than Rust in general. These are twelve
small programs, chosen by the author of Claudium. Rust has had years of tuning, and
a Rust programmer can get most of these gains by hand. See the notes below.

## Build time

Milliseconds, for the whole step from source to executable. Without `cargo`, and
with Rust's default settings.

| Program | Claudium | `rustc` | Faster | Claudium `--release` | `rustc -O` | Faster |
|---|---|---|---|---|---|---|
| mandelbrot | 9.1 | 139 | 15x | 133 | 161 | 1.2x |
| maps | 13.4 | 258 | 19x | 329 | 561 | 1.7x |
| matrix | 10.8 | 167 | 15x | 180 | 252 | 1.4x |
| nbody | 11.7 | 176 | 15x | 201 | 280 | 1.4x |
| particles | 11.5 | 151 | 13x | 185 | 214 | 1.2x |
| particles_plain | 12.1 | 158 | 13x | 159 | 218 | 1.4x |
| recursion | 9.8 | 123 | 13x | 132 | 148 | 1.1x |
| sieve | 10.1 | 148 | 15x | 134 | 188 | 1.4x |
| sorting | 18.5 | 233 | 13x | 478 | 637 | 1.3x |
| strings | 12.8 | 233 | 18x | 335 | 563 | 1.7x |
| sums | 11.5 | 167 | 15x | 187 | 250 | 1.3x |
| trees | 9.8 | 158 | 16x | 144 | 207 | 1.4x |
| large (4004 lines) | 44.2 | 1776 | 40x | 1398 | 5343 | 3.8x |

`large` is a generated program: 100 groups of a struct, an enum and four functions.
Both release compilers use all CPU cores for it.

## Run time

Milliseconds. "Native" is `-C target-cpu=native -C codegen-units=1`. Claudium's
`--release` always targets the CPU it runs on, so **the native column is the fairer
comparison**. Numbers above 1.00x mean Claudium is faster.

| Program | Claudium `--release` | `rustc -O` | `rustc -O` native | vs `-O` | vs native | Claudium everyday | `rustc` debug |
|---|---|---|---|---|---|---|---|
| mandelbrot | 220 | 207 | 207 | 0.94x | 0.94x | 217 | 580 |
| maps | 369 | 767 | 756 | 2.08x | 2.05x | 609 | 1940 |
| matrix | 382 | 492 | 479 | 1.29x | 1.26x | 775 | 7931 |
| nbody | 298 | 390 | 296 | 1.31x | 0.99x | 653 | 2487 |
| particles | 510 | 1354 | 1386 | 2.65x | 2.72x | 547 | 1872 |
| particles_plain | 1265 | 1349 | 1387 | 1.07x | 1.10x | 1309 | 1875 |
| recursion | 184 | 191 | 187 | 1.04x | 1.01x | 326 | 491 |
| sieve | 374 | 402 | 402 | 1.07x | 1.07x | 427 | 1087 |
| sorting | 107 | 209 | 204 | 1.95x | 1.90x | 272 | 3464 |
| strings | 121 | 211 | 203 | 1.74x | 1.67x | 189 | 794 |
| sums | 505 | 827 | 760 | 1.64x | 1.50x | 793 | 6653 |
| trees | 109 | 172 | 176 | 1.58x | 1.62x | 128 | 349 |

## From source to answer

What a person waits for: building the program *and* running it once. The program in
[`bench/start/`](../bench/start) counts the primes below 500,000 by trial division, written the same
way in four languages. Median of 7 runs (Python: 3), in milliseconds, on the computer above, with
g++ 16.2.1 and Python 3.14.10.

| | Build | Run | Together |
|---|---|---|---|
| Claudium, everyday build | 11 | 195 | 208 |
| Claudium `--release` | 150 | 191 | 340 |
| `rustc -O` | 173 | 185 | 365 |
| `g++ -O2` | 234 | 235 | 469 |
| Python | none | 2636 | 2636 |

Python has nothing to build, so it wins against the slower compilers when there is little to compute: "Hello, World!"
takes it 32 ms, `rustc -O` 151 ms and a Claudium everyday build 8 ms. C++ depends on what
it includes: with `<iostream>` in place of `<cstdio>`, the build alone takes about a second.

## Where the differences come from

| Program | |
|---|---|
| maps | Different defaults. Both hashes start from a secret number, but Rust's default, SipHash, is the more thorough and slower one. A Rust program can switch hashers. |
| particles | The Claudium version says `soa [Particle]`, which stores each field separately. In Rust you would restructure the data by hand or use a library. `particles_plain` is the same program without that word, and is even. The fields also lie so that the CPU does not take one for another. |
| sums | `sum` and `dot` add in 16 lanes. Rust adds floats strictly from left to right, so it cannot. The last digits may differ. |
| trees | Claudium's allocator is told the size when freeing and has no locks in a program without threads. Rust uses the C library's general one. |
| strings | Probably text being added in place, through simpler formatting code. |
| recursion | Both compilers end up with exactly the same instructions for `fib`. They are up to 12% faster or slower depending on the address they get, so release builds start loops at a multiple of 32. |
| sorting | Claudium's `sort` uses the digits of numbers and, for long lists, several cores; Rust's `sort_unstable` compares, on one core. In Rust a library such as `rayon` sorts on several cores. The 300 thousand records are sorted by comparing in both. |
| nbody | Even with native Rust. The gain over `-O` comes from newer CPU instructions. |
| mandelbrot, matrix, sieve | About even, or up to a quarter faster for `matrix`. Both end up as nearly the same LLVM code, index checks included. |

## What makes Rust slow to build, and what Claudium does about it

1. **LLVM runs even for debug builds.** Claudium has its own code generator for those.
2. **Linking** takes tens of milliseconds. Everyday builds write the executable directly.
3. **Generic code is copied per type, in every crate, and cleaned up by LLVM.**
   Claudium copies too, but only what the program reaches, once.
4. **Lifetimes and traits need whole-program reasoning.** Claudium has neither, so
   one pass per function is enough. This is also a real loss: Rust can express
   zero-copy data structures and interfaces that Claudium cannot.
