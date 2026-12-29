# How Claudium works inside

For changing the compiler, or understanding what it does to your program. The
reasons behind the design are in
[the design document](superpowers/specs/2026-12-25-claudium-design.md).

```
source ─ lex ─ parse ─ check and lower ─┬─ everyday ─ x64 ─ elf ──> executable
                                        └─ llvm ─ clang ─ ld.lld ─> executable
```

The compiler is about 19,700 lines of Rust with no dependencies. The library is
written in Claudium and built into the compiler.

| File | Job |
|---|---|
| `src/main.rs` | Commands, options, loading files and imports, printing errors, running clang and lld |
| `src/lex.rs` | Text to tokens. Strings with `{}` become nested token lists |
| `src/parse.rs` | Tokens to a syntax tree |
| `src/ast.rs` | The syntax tree, positions, errors, interned names |
| `src/types.rs` | Types, their layout, name lookup, type arguments |
| `src/lower.rs` | Checks functions and writes their IR in the same pass: expressions, statements, ownership |
| `src/lower/call.rs` | Calls, struct and list literals, built-in functions, the library's raw operations |
| `src/lower/func.rs` | Closures, functions as values, calls through them, callbacks for C |
| `src/lower/chars.rs`, `src/lower/store.rs` | Release builds: loops over the characters, words or lines of a text without a list of them; stores that need no jump |
| `src/lower/pattern.rs` | Patterns for `match`, `is` and `let`, and whether a `match` covers every case |
| `src/lower/debug.rs` | What debuggers are told about variables and types |
| `src/lower/glue.rs` | Generated per-type functions: free, copy, compare, hash, print |
| `src/ir.rs` | The IR both backends read |
| `src/everyday.rs` | Everyday builds: the few improvements that cost next to no time |
| `src/x64.rs` | Everyday backend: registers and x86-64 encoding |
| `src/x64/vars.rs` | Where the variables of a finished function are, for debuggers |
| `src/elf.rs` | Writes the executable file |
| `src/dwarf.rs` | Line numbers, frames, variables and types for gdb and perf, and the table a panicking program reads to list the calls |
| `src/asm.rs` | `asm` blocks: runs clang on them, wraps them in functions |
| `src/llvm.rs` | Release backend: IR as LLVM text |
| `src/quicken.rs` | Release builds: loops for the smallest or largest float |
| `src/thin.rs` | Release builds: passes what a function reads of a list, not the list's address |
| `src/blame.rs` | Release builds: tells library functions which line of the program called them, for panics |
| `src/apart.rs` | Release builds: finds big pieces of the library that can be optimized apart |
| `src/cache.rs` | Keeps what LLVM made of those |
| `src/outline.rs` | Release builds: moves what comes before a panic out of the way |
| `src/run.rs` | Runs IR while compiling, for constants |
| `src/fmt.rs`, `src/doc.rs` | `claudium fmt` and `claudium doc`, from tokens alone |
| `src/lsp.rs`, `src/json.rs` | The language server. It checks the whole program after each change; the compiler leaves notes on every name for it |
| `src/pack.rs` | Packages from git |
| `src/heap.rs` | Memory for the compiler itself |
| `std/os/*.cld` | What stands between the library and other systems |
| `std/*.cld` | The library. `prelude.cld` is always loaded and holds the runtime |

## Why builds are fast

1. **One pass per function.** Type checking, ownership checking and IR generation
   happen together. Signatures are always written out, so a function can be
   checked without looking into others.
2. **Only what is reachable.** Lowering starts at `main` and follows calls.
   Unused generic code costs only its parsing. The bodies of library functions are not
   even split into tokens until something calls them (`Later` in `src/lex.rs`).
3. **No tools for everyday builds.** The backend writes machine code in one go,
   and `elf.rs` wraps it into an executable, even with C libraries.
4. **Memory comes in big pieces.** The compiler has an allocator of its own, which takes 2 MB
   at a time, if possible as one page, and never gives any back. Before, a third of a build
   was spent in the system, mostly on handing out fresh memory 4 KB at a time.
5. **Release builds hand LLVM less work.** Rarely used library functions reuse the
   everyday backend's machine code. Functions that run only once are not merged
   into their callers. The allocator's slow half is shared instead of copied into
   every caller. Large programs are split across CPU cores.

## The IR

A function is a list of blocks of simple instructions on numbered registers.
Registers hold integers or floats; everything bigger lives in memory, in the
function's slots or on the heap. It is not SSA: a register may be set many times.
But one that is set *once* is always set before it is used on every path, and the
LLVM backend relies on that.

- The upper bits of registers holding narrow integers are undefined.
- Constants of narrow types are kept sign-extended.
- Results that do not fit a register are written through a hidden first
  parameter.
- Addresses are base + index × scale + offset, which matches x86.
- `cold` blocks (panics) are laid out last. `depth` is the loop depth.

`--keep-ir FILE` with `--release` shows the LLVM form, which is close to the IR.

The program's data is one block of bytes. `relocs` lists where it holds addresses: of
functions, or of other places in it.

### Running code while compiling

`src/run.rs` is an interpreter for the IR. `src/lower/consts.rs` compiles the code of a
constant like a function, runs it there, and copies the result into the data, following
the type. Lists get a capacity of 0, which means that nobody frees their storage. The
interpreter has its own memory with checked addresses, so a constant can go wrong but
cannot harm the compiler. Its stack grows as it is used, since a program may have thousands of
constants. It stops after 100 million steps, or 3 million for an editor, which asks again after
every change and gets a zero then.

### Interfaces, operators and boxes

All in `src/lower/iface.rs`. A function of an interface is a generic function whose
first type parameter is `Self`. `instance` swaps it for the function of the `impl`, so
type inference and calls treat it like any other. Calls on an `any` value go to a small
function that looks up the real one in a table: size, how to free, how to copy, then the
functions. An operator is looked up by the types on both sides. Bodies of generic
functions are still only checked per type; what `<T: ...>` asks for is checked first,
at the call.

### Vectors, assembly code and C values

A vector lives in memory like an array. `I::Vec` works on whole vectors there, and LLVM
moves them into registers. `split_lanes` turns those that the everyday backend has no
instruction for into one operation per lane.

`asm` blocks become functions of their own (`src/asm.rs`): they load the registers from a
block of memory, run the code, and store the registers again. Clang assembles them, and
both backends include the bytes. Inline assembly would save the call in release builds,
but would need the exact list of changed registers from the programmer.

`src/lower/raw.rs` takes structs passed to C by value apart, following the System V rules.

### Where instructions come from

`Block.at` says from which instruction on a place in the source applies. `Lower::ins`
fills it in from `Fb.pos`, which `eval` and `stmt` keep up to date. Code in the
library has none. Both backends turn it into line tables.

### Variables in debuggers

Only with `Module.vars` (`--debug`), and only for the program's own functions. `Lower::declare` adds
each variable to `Func.vars` with its register or address, and `Func.marks` records where
names start and scopes open and close. After lowering, `Lower::shapes` describes the types
that are needed in `Module.shapes`, so neither backend needs to know the language's types.

The everyday backend has to say where a variable is at each address. Stack slots and
spilled registers are easy: they belong to one value for the whole call, and `rsp` does not
move between the start and the end of a function. A CPU register is shared. `Fx::held` in
`src/x64/vars.rs` finds where it still holds the variable: from the instruction that sets
it to the one that puts something else there, or to a call if calls do not keep it, along
all paths into each block. That can be longer than the variable is needed, never wrong. At
the first instructions of a function, before they have moved it, a parameter is where the
caller put it; `break FUNCTION` stops there.

In functions with marks, being shown counts as a use up to the end of the scope, so the
register allocator keeps the value. That costs registers. Writing the tables also made
`claudium build` 8 % slower for a program of 4004 lines (47.8 to 51.7 ms) and the file 22 %
larger. That is why all this is not the default.

`src/dwarf.rs` writes DWARF 5. Each variable starts a block of its own, which hides an
earlier one with the same name and shows nothing before it has a value. The language is
given as Rust: gdb then prints enums with their variant, tuples, and as text or list every
struct with exactly the fields `data_ptr` and `length`. That is why the capacity is left
out. gdb finds text by the type's name, `&str`. For a result, only types that fit in a
register are given, because `finish` would look for others in the wrong place.

Release builds pass the same on to LLVM as metadata: `#dbg_declare` for what is in memory,
`#dbg_value` for registers. What the optimizer removes is gone.

### Kinds of output

`Module.kind`. Libraries and bare object files always go through LLVM. In a library the
state of each thread is in a thread-local variable instead of behind `gs`, because the
threads are not ours. In bare files `I::Sys` is a call to `claudium_system`.

## Memory and ownership

- `str` and `[T]` are `{pointer, length, capacity}`. Capacity 0 means the bytes are
  not owned: literals and slices. A `soa [T]` puts its fields' columns one after
  another in one block, each `capacity` items long.
- An enum is a 4-byte tag followed by the active variant's values. Enums without
  data are just the tag.
- **All-zero memory never needs freeing.** Moving copies the bytes and zeroes the
  source, so cleanup code can run whatever path was taken, without flags.
- `Lower` tracks two things while going through a function. `moved` holds the
  places that are empty now. `locks` holds the places being read or changed.
  Both use a variable plus a path of field names, so `a.b` and `a.c` are separate.
  List positions are ignored, so `xs[0]` and `xs[1]` count as the same place.
- A borrowed or `mut` parameter is a pointer. The rules guarantee that a `mut`
  one overlaps nothing else, which LLVM is told through `noalias`.

- A struct with a clean-up function has a hidden byte after its fields that is 1 while
  the value is in use. That keeps the zero rule: a moved-from value has 0 there.

The library reads and writes memory without checks where the fields of a collection promise
that it is there. So only the library can change those fields or put such a struct together
(`Lower::not_sealed`): all structs of `std/` with a clean-up function, and a short list of
others, which a new collection has to be added to. Only the items of `vals` in a map are open.

**Out of stack.** The pages below every stack cannot be used. On Linux a handler for the
signal that this gives (`__crashed` in the prelude) runs on a small stack of its own, writes
what is left to print and says why, then lets the signal end the program as usual.

**Functions as values.** A `fn(...)` value is two words, `{code, environment}`. The code
takes the environment as an extra last argument. An environment block starts with its
size, a function that frees what it holds, and one that copies it; the captured values
follow. It is 0 when nothing is captured. Named functions get a small wrapper with the
extra argument.

A closure written directly as an argument avoids all that. The function it is passed to
is compiled again for that closure (`Tk::Code`) and calls it directly; what is passed is
the address of a table of variable addresses on the caller's stack. LLVM can therefore
merge it into the loop. After four levels of functions compiled for each other's
closures, the ordinary form is used, so recursion cannot go on forever.

When a closure's result type is not written, its body is lowered once only to find it.

The allocator (in `prelude.cld`) keeps one free list per size: steps of 16 bytes
up to 1 KB, then powers of two up to 1 MB. Bigger blocks come straight from the
system. Callers always know the size, so blocks have no header. Memory in free
lists is reused but not returned to the system.

On Linux and macOS, every block above 64 KB gets 32 MB of addresses. Memory only counts once
it is touched, so this costs nothing, and a list can grow where it is. One freed big block is
kept for the next. Linux is told not to use pages of 2 MB for blocks that were asked for with
up to 1 MB, or the unused rest would count. A smaller block grows where it is as long as it
is the newest one its thread took from the system's memory.

With `ulimit -v`, addresses do cost something. The first block above 64 KB asks for that limit
(`__tight`), and with one all blocks get what they need, as on Windows. It is asked only once,
because a block has to be given back the way it came.

Linux is asked for pages of 2 MB (`__big_pages`) where a block passes 1 MB: filling one took
0.6 ms where 512 small ones took 1.5 ms.

A list that is full gets its new block from `__more`, which is given numbers instead of the
list. So LLVM sees that nobody else knows where the list is, and keeps its pointer, length and
capacity in registers in loops that call `push`.

**Threads.** A program that imports `std/thread` sets `Module.threads`, and
`__threads()` becomes true while compiling; other programs pay nothing. Each thread has
a state block with its own free lists, found through the `gs` register. The first word
of the block is its own address, because LLVM assumes that for `gs`. A free list that
passes 128 KB is handed to all threads, under a lock. Locks are one word and use the
`futex` system call. Threads are made with `clone`, or with `pthread_create` if the
program loads C libraries, which need their own state per thread. A lock looks some
hundred times before it sleeps, but not when others already sleep; most are held for a
shorter time than falling asleep takes. The two ends of a `Channel` have a lock each and
swap whole lists, so they rarely meet. The layout of the
block is described at the top of `prelude.cld`.

`--check-memory` counts bytes in use, fills freed blocks with junk, and reports
anything left when `main` ends. All tests run with and without it.

**Starting programs** on Linux uses `clone` with the memory shared until the new program
runs, instead of `fork`, which would copy the tables of all memory. Until then the calling
thread stands still, all signals are blocked, and `__become` may only make system calls.

## How the library gets its speed

- **`Map` and `Set`** keep the index apart from keys and values, which stay plain lists in
  order. It has two parts. The marks, a byte for each place, are in groups of 16 bytes: 15
  marks and, as in Boost's `unordered_flat_map`, 8 bits that say for which keys the search
  has to go on in the next group. One vector comparison checks a group. For a key that is not
  there, these few bytes, which stay in the cache, are mostly all that is read. The other part
  has the positions, and counts of the keys that went further, so that `delete` can clear such
  a bit again and leaves nothing behind that slows down later searches.
  An empty map points to one empty group that all share, so that a search needs no test for it.
  The fewer steps a look-up takes, the more of them the CPU works on at once while they wait
  for memory. That is why everything rare (`__find_far`, `__place_far`, `__uncount`, `__slot_of`)
  is a function of its own, and why the mark to compare with comes from a table: filling a
  vector from memory is quicker than bringing a number over from the other registers.
  Because three places are read one after another, `__prefetch` asks for the group of positions
  before the marks are there, `delete` for that of the key it moves as well, and growing for
  16 keys at a time.
  The hash starts from a number that each program draws from the system when it starts, so
  nobody can prepare keys that collide. Whole numbers are multiplied by it (Dietzfelbinger's
  multiply-shift), everything else goes through products of 128 bits. Constants are worked
  out with a fixed number, and a map keeps the one it was made with.
- **`Queue`** has two rings, of which it uses one. What needs no freeing is kept as it is;
  everything else as an `Option`, so that free places are known.
- **`soa` lists** get room for 48 more items than a multiple of 1024. Columns that lie a
  multiple of 4096 bytes apart share the low bits of their addresses, and the CPU then takes
  a read of one for a read of what was just written to another, and waits.
- **UTF-8** is checked 32 bytes at a time: each byte is compared with what the three before it
  allow. What passed is counted and taken apart without another check.
  `char_count` first tries 1024 bytes at once with a third of the work (`__count_block`): wrong
  bytes count as one each, so only those that go on a character have to be where they belong.
- **Short texts** are compared and copied as two pieces that may overlap, and never by
  reading past the end. `__same` is split so that its first steps are small enough to be copied
  into other parts of a release build.
- **Whole numbers** are read and written eight digits at a time, hexadecimal ones without a
  table.
- **`std/regex`** follows all ways to match at once, so its time never explodes. `regex()`
  makes an automaton of the pattern whose states are such sets of ways, in the order of
  preference, each with the registers that hold its groups (tagged automata, after Laurikari
  and Trafimovich). A transition stores at most one position, and values never move from one
  register to another, so one pass gives a match with its groups. Its columns are kinds of
  characters that the pattern does not tell apart. Bytes that are not ASCII are decoded, unless
  a run of them counts like a single one. The table is finished before the first search and
  only read then, so threads can share it, and it can be a constant. It gets 16,384 entries
  at most; a search that needs more continues in a copy of its own, up to 262,144 entries, starts that
  over when it is full, and goes on with the slow machine (`__walk`) if it fills too fast.
  When nothing has begun, `__skip` goes to the next place where a text is that all matches
  contain, or a first byte that can be right.
- **`std/http`** refuses whatever two programs could read in two ways. A `Stream` has some
  `patience`: waiting uses it up and bytes bring it back, so that a slow client is told apart
  from one that only pretends to send. OpenSSL never waits by itself; `std/tls` waits for it and
  looks at the same patience in the middle of a record.
- **`std/http2`** writes with `__write_and_read`: if the other side takes no more for now, it
  reads what came meanwhile. Two sides that only write would wait for each other forever as
  soon as the system's buffers are full, which Linux with its big ones hardly ever shows.
- **`Sorted`** keeps blocks of keys and, apart from them, the first key of each. The search
  has no branches that depend on keys, and fetches both keys that may be next while it waits
  for one. `Heap` fetches three steps ahead on the way down.
- **`__if(yes, n)`** gives `n` or 0 without a jump, for answers the CPU cannot guess. Written
  as `n & -(yes as i64)`, LLVM turns it back into one. **`__prefetch(address)`** asks for
  memory early.
- **Text of decimals** comes from Schubfach (`__shortest`), reading from the method of
  Eisel and Lemire (`__from_decimal`), with exact arithmetic for the rare undecided cases.
- **Search** compares the first and last byte of what is looked for at 32 places at once. If
  that finds too much that is wrong, it goes on with a way that is never slow.
- **`std/math`** uses small tables and short polynomials, with values in two parts where one
  is not exact enough. Fused operations are left out so that all builds agree. The tables
  for logarithms hold 1 / x with so few digits that `z * inverse - 1` is exact. The
  polynomials were fitted (Remez) to where they are used, |r| < 0.00574. Sums are grouped
  so that none waits long, which counts more here than one operation less.
- **`memcpy`, `memset`, `memcmp`** and a few more are `helpers` in `src/llvm.rs`. For Linux
  on x86-64 they are included as ready assembly, because optimizing them cost 50 ms per
  release build. After a change to `helpers`, write the files again:
  `cargo test --bins write_memory -- --ignored`. Copies of more than three quarters of the
  largest cache write past it. The size is put into the assembly in place of a number that
  stands for it (`PAST_CACHE_ASM`).

`bench/wide` holds the measurements that led here.

## Sorting

`sort` in `std/prelude.cld` picks a way by the type and the data:

1. A list already in order, or in reverse, is found in one pass. So is one where only the
   last two items are new; these are moved to their places.
   Short lists have ways of their own, because there a wrong guess of the processor costs
   more than the sorting. Up to 64 numbers (`__short`) are compared with their neighbours
   without a branch, which gives one bit for each. If few are set, the numbers behind them
   are moved to their places, as long as that stays short (`__few_moves`). Up to 20 texts
   (`__handful_texts`) are sorted by eight of their bytes and their index in one number.
   Up to 20 other items are inserted one by one (`__one_by_one`).
2. **Numbers mostly in order:** if a look at some neighbours finds hardly any that are the
   wrong way round, `__few_astray` takes out those out of place in one pass, sorts only
   them and puts them back in between ("drop-merge sort"). It needs memory for an eighth of
   the list at most, touches only what it uses, and gives up early if there are more. If
   the list starts again from below, the large ones in front are taken out instead.
3. **Numbers** are put into groups by their highest digits that differ (`__digits`), up to
   8192 items through spare memory, longer ones in place. Unsigned numbers and decimals are
   first changed so that they sort like signed ones, and back afterwards, unless none has
   its highest bit set. Before that, 64 items are looked at. If most would land in one group:
   - and that is the lowest one, it is moved to the front in one pass, and the rest is
     grouped again;
   - and many are the least number, that one is taken out in one pass;
   - or the groups go by the *length* of the numbers (`__length`: how many bits, then the
     highest bits), which is even for numbers that are mostly small and sometimes huge;
   - or it takes a quicksort step, if that is no better.

   If all numbers are less than 128 apart, they are only counted and written again.
4. **Text** is sorted by its first eight bytes (`__words`), then each group where these are
   equal by the next eight, and so on ("multikey quicksort" with cached characters). The
   bytes stand in the list itself as a number, in the place of the capacity, which shares
   the place of the length meanwhile. So that needs no memory, and comparing two of them
   does not follow their pointers. What a whole group shares is skipped at once.
5. **Everything else**, and short pieces, goes to a quicksort without unpredictable
   branches (`__quick`), and to a heapsort if the splits go badly. Pieces of up to 64 items
   of 4 or 8 bytes end in fixed lists of swaps for each quarter, which are then joined
   from both ends at once (`__tiny`). Larger items are inserted one by one.
6. **Long lists of numbers or text** go to a crew of threads, if the computer is good
   enough (`__crew_sort`): samples give up to 256 ranges, the threads mark the range of
   each item, move all items there, and sort the ranges one by one.

`bench/sorts/run.sh` compares all this with Rust's `sort_unstable` for many sizes and orders.

Crew threads touch only the lists. They have no state block, so nothing in them may
allocate or print; that is why they also work in programs without `std/thread`.

**The score.** `__cpu_score` runs a small piece of sorting work alone, then on all cores at
once. Each core gives up to 10 points: 10 if it is as fast as one alone. Two threads that
share a core, slow cores and other running programs lower it. `__several` then estimates
both ways from the score, the length, the measured speed and the time threads take to
start, and picks the crew if it saves a fifth. With 10 points or few items it never
does. The score is measured once, at the first long list, which takes about 0.5 ms.

## The everyday backend

Each IR register gets one home for its whole life: a CPU register or a stack slot.
A linear scan over live ranges decides, weighing uses by loop depth. Values that
live across calls only get registers that calls preserve. A block that ends in a
panic does not count as a call, because nothing runs after it. Neither does a call in a
block that rarely runs: what it would destroy is saved before it and brought back after
it (`Rescue`). `rax`, `rcx`, `rdx`, `xmm14` and `xmm15` are scratch and never homes.

One home for a whole life sounds wasteful, but measuring showed that hardly any value in a
loop without calls ends up in memory, so moving values between homes would gain nothing.

Before that, `everyday::improve` walks once over each function for each of four things:

- calls of tiny functions are replaced by what these do;
- parts of a struct that nobody has the address of get registers of their own;
- what was worked out just before is not worked out again, checks of positions included;
- products and constants that do not change go in front of the loop.

The third counts on a field being changed only through its own name and type. Functions for
which that may not be so, because they use a `union` or `view`, are marked (`Func::raw`), and
there every store ends what was known.

Code that runs once is left alone, and so is everything with `--debug`, where a debugger
has to find it as written. Anything slower belongs into release builds: the whole step
takes a millisecond or two. Large programs are split across CPU cores here too, and the
result does not depend on how many there are.

A comparison directly before a branch on it becomes one compare-and-jump.

Calls follow the C convention everywhere, so C functions need no special path and
release builds can include this backend's code.

## The release backend

- Registers set once become LLVM values. Others become stack variables, which
  LLVM turns into values itself.
- The IR has no pointer type, but LLVM needs one to optimize well. Registers used
  as addresses are found by walking back from loads and stores.
- Float to integer uses LLVM's saturating conversions, matching the other backend.
- The IR tests a counting loop before it and at its end. LLVM gets one test at the top:
  then it sees that the test holds in the whole body, drops checks of positions such as
  `i - 1`, and keeps the last item in a register where the next round needs it.
- `min` and `max` of floats depend on the order of NaN and of 0.0 and -0.0, which keeps
  LLVM from vectors. `quicken` puts a second version of such loops first that ignores
  both and counts NaN. After a NaN or a result of 0 the loop as written runs from the
  start, which is possible because it only computes. A zero from before the loop needs no
  second run where the variable is the first argument: it stays.
- A call of a function value (`I::CallPtr`) is first compared with the closures and named
  functions that it can be, if only one or two in the program fit (`values`). LLVM merges
  those into the caller, so a `Heap` with one order costs no calls.
- Without C libraries there is no libc, so `_start`, `memcpy` and a few others are
  included as assembly.
- `emit` splits big programs into parts. Small functions are copied into every part
  that calls them (`available_externally`), so they can still be merged into
  their callers. For calls in loops the limit is twice as high, or luck would decide which
  loops are fast.
  Functions that call each other in loops go into the same part (`share`).
  One that only its own part knows is `internal`, which lets LLVM leave it out once it is
  merged, and work with what all its calls have in common.
- Parameters that are addresses say how they are aligned. Without that LLVM may not load
  the length of a list before a loop, and then there are no vectors.
- `thin` passes the address of the items and the length in registers where a function only
  reads those of a list, also if it changes the items. This helps functions that call
  themselves most.
- `outline` moves the code that puts a panic's message together to functions of its own.
  LLVM counts it as part of the function otherwise, and `swap` was too big to be merged.
- `blame` gives library functions that may panic one more parameter, the address of a text such
  as `main.cld:12`. Checks of positions in maps and in functions whose name begins with `__` are
  left out: no caller can make those fail, and the parameter made maps up to 1.6 times slower.
- A closure copies the lists and numbers that it only reads when it starts, because LLVM has to
  assume that any store changes what an address from memory leads to.
- `if x < d[i] { d[i] = x }` in a loop stores the old item if the condition does not hold
  (`src/lower/store.rs`): no jump to guess, and vectors without masks.
- `let space = c == ' ' || c == '\n'` in a loop, or as what a closure gives, works out both
  answers and joins them (`Lower::both_quick`), if both sides only compare variables, numbers
  and fields of variables. A jump would be guessed wrong often: with
  `a.0 < b.0 || a.0 == b.0 && a.1 < b.1` as its order, a heap became 1.3 times as fast.
- LLVM is not told that lengths are never below 0. It was tried (`range`, `!range`), and LLVM
  then left more checks of positions in loops than it left out.
- Loops over `chars(text)`, `words(text)`, `lines(text)` and `split(text, by)` make no list
  (`src/lower/chars.rs`): they ask the library for the next piece, which is only lent, at
  each step. If the loop mentions the variable the text is in, there is a list after all,
  since the text might change or be given away.
- What a loop hardly ever calls (`SELDOM`), such as `__find_far`, saves all whole-number
  registers itself (`preserve_mostcc`), and its calls are marked as cold. So the loop around
  keeps its values in registers, and a small function with such a call saves none.
- Blocks that are `cold` in the IR get weights that say so.
- A `match` that covers every case becomes a `switch` whose other cases cannot happen
  (`cases`). From a row of comparisons LLVM would take the last case for "the rest", and then
  not use a table of addresses for four cases.
- On x86-64, loops start at multiples of 32. A small loop across such a border was up to 16 %
  slower on an AMD Excavator, so that `fib` was faster or slower with every other change.

Big pieces of the library, such as `sort` for decimals, get parts of their own (`apart`): a
library function that the program calls, with everything that only it brings along, from 1,000
instructions on. The object files are kept (`cache`), named after a sum of the part's whole
text, clang's options, the clang program and the CPU. So a file never has to be thrown away
because something changed. It would be useless if the text differed from program to program,
hence three rules. Functions in there are named after a sum of what is in them, not by number.
Texts come along as copies, not as places in the program's data. And whatever `emit` decides
about a function in a piece must depend on the piece alone, for example whether it is called
only once. If you break the third rule nothing goes wrong, the parts are just built again.

Two things are done in all builds. A list written where it is only read, such as
`for x in [1, 2, 3]` or an argument, is on the stack if it is small, or in the program's
data if nothing in it has to be worked out (`Lower::still`). And `x = f(x, ...)` passes a
struct without a copy, as the variable gets a new value right after (`Lower::spent_by`).

## Changing things

**Build and test:**

```sh
cargo build --profile quick     # fast to rebuild, for working on the compiler
cargo test --profile quick      # everything; about ten minutes, most of it other systems
cargo test --profile quick -- --skip on_    # without those; about two minutes
CLAUDIUM_FUZZ=2000 cargo test --profile quick --test fuzz   # many more random programs
CLAUDIUM_FUZZ=600 CLAUDIUM_SEED=1000 cargo test --profile quick --test twins   # the same against rustc
cargo bench                     # the comparison with Rust; a few minutes
bash bench/wide/run.sh          # 125 library functions and 84 small programs against Rust; over two minutes
```

| Tests | |
|---|---|
| `tests/ok/*.cld` | Run through both backends. `//> ` lines are the expected output, `//exit N` the exit code, `//stderr TEXT` must appear |
| `tests/fail/*.cld` | Many small programs per file. Each starts with `//error LINE:COLUMN TEXT`, counted from the line after it, and must be rejected there with that text |
| `tests/fuzz.rs` | Random programs must behave the same in both builds; damaged source must never crash the compiler; the formatter must change nothing the second time |
| `tests/twins.rs` | Random programs written in Claudium and in Rust at once must print the same. This finds what both builds do wrong in the same way |
| `tests/cli.rs` | Commands, examples, editors, debuggers, and every code block in the documentation |

Every bug fix should add a line to one of these.

A test that needs a program this computer lacks says "not tested" and passes. With
`CLAUDIUM_ALL=1` it fails instead; `.github/workflows/tests.yml` does that on every push,
and runs thousands of random programs once a week. A random program that fails is kept in
the folder for temporary files, and its number gives it again: `CLAUDIUM_SEED=NUMBER
CLAUDIUM_FUZZ=1`.

A compiler built with checks, as `quick` is, follows every register through each everyday
program it makes (`check_homes` in `x64.rs`) and stops if a value could be overwritten
while it is still needed.

**A library function.** Add it to a file in `std/`. Names starting with `__` are
private to the library, and only library files may use the raw operations
(`__load`, `__store`, `__ptr`, `__take`, ... in `call.rs`). Those skip all checks,
so make sure positions are valid before using them. A new library file also goes
into the `STD` table in `main.rs`.

`std/unicode.cld` has tables made from Python's `unicodedata`: lines of records with
fixed width, searched where they are.

**A built-in function** that ordinary Claudium cannot express, such as one that
accepts any type: add a case to `builtin` in `call.rs`.

**An operator or statement.** Token in `lex.rs`, syntax in `parse.rs`, tree node in
`ast.rs`, meaning in `lower.rs`. If the existing IR can express it, neither backend
changes.

**An IR instruction.** Add it to `I` in `ir.rs` with its `def` and `uses`, then to
`ins` in both `x64.rs` and `llvm.rs`. Add it to the random programs in
`tests/fuzz.rs`, which is the quickest way to find a disagreement.

**Tasks.** `std/tasks` gives each task a stack of 256 KB, of which only touched pages
use memory, and one thread's loop around `epoll`. `I::Switch` saves the registers that
calls keep, and changes the stack. The library waits in few places: `__move` and
`__await` in `std/io` for connections, `__wait` in the prelude for locks and channels,
and `sleep`. Each asks `__in_task()` and then calls `__park` instead of the system.
Other programs pay for one comparison there. Epoll reports each wait once
(`EPOLLONESHOT`), so nothing has to be cleaned up when a connection closes.

A task that waits for a number in memory to change, as locks and channels do, goes
into one of 64 lists of its loop, chosen by the address. `__wake` marks that list, and
if it is the first mark, rings: an `eventfd` on Linux, an empty report to the
completion port on Windows, `EVFILT_USER` on macOS. The task looks at the number once
more after it is on the list, so no change can slip through. While nobody waits,
`__wake` costs two comparisons and no system call.

On Windows the stacks are fibers, because the system must know the bounds of a stack
to let it grow; `I::Switch` is not used there. `windows.cld` answers the calls for
`epoll` the way libuv, wepoll and Rust's mio do: a request to the driver behind sockets
(`\Device\Afd`) per wait, reported to a completion port. Microsoft does not document
that request, but too many programs rely on it to change. Windows writes into a request
until it is reported, so a wait that ran out of time is called off and its memory
kept until then.

**The compiler on other systems.** `Os::HERE` is the system the compiler runs on, and what
it builds for if nobody says otherwise. On all but Linux on x86-64 that goes through LLVM.
The files come out the same whichever system the compiler runs on: on ARM64 this was
compared for all test programs. Rust needs a linker for the target to build it there.

**Another system or CPU.** The library asks for everything with the numbers and
layouts of Linux on x86-64. For other systems (`Os` in `ir.rs`) each request becomes a
call of `__system`, from the file in `std/os` that is added to the prelude, and that
function answers with what the system has. So a new system needs such a file, its start
code, thread block and helpers in `llvm.rs`, and its linker command in `main.rs`. These
numbers are ours: 1000 gives the arguments and the environment, 1001 starts a thread
and 1002 a program, and 1009 rings for a loop of tasks. `__svc` is a real system call. Everything goes through LLVM there;
`x64.rs` and `elf.rs` only know Linux.

macOS changes its system calls as it likes, so `macos.cld` calls `libSystem`. The
linker only needs the names, which `main.rs` writes into a `.tbd` file. `c_name` in
`llvm.rs` gives the real name of a function: `__c_` in front keeps the library's own
`write` apart from the one in C.

**macOS without a Mac.** `tests/macos/bundle.py CLAUDIUM APPLE_HEADERS FOLDER` puts all test
programs, compiled, into a folder with what they must print and a script, `run.sh`, that
runs them on a real Mac, for instance one of GitHub's. The last such run was on
2026-12-26. For everyday use `tests/macos` holds a stand-in: `system.c` is a `libSystem` that
asks Linux, compiled for macOS with Apple's headers, so numbers, layouts and the way
arguments are passed are the real ones; `loader.c` starts programs with it. It stops at
anything it does not know. What it cannot show is where the real system behaves
unlike its description.

Tests run on other systems with `qemu-aarch64-static` (or the path in
`CLAUDIUM_QEMU`), `node` and `wine`, and are left out where those are missing. The
headers of macOS come with the package `zig`, or from the folder in
`CLAUDIUM_MACOS_HEADERS`.
`//skip NAME` in a file in `tests/ok` leaves it out for one of them.

## A mistake of LLVM

LLVM 23.1.7 can compute `0.0 / x * y` as 0 when `x` is 0, instead of "not a number".
It happens when the zero is known while compiling and `x` cannot be "not a number"
itself. C programs built with clang have it as well. `dividend` in `src/llvm.rs` hides such
numbers behind an empty piece of assembly. Two rare cases are left, because hiding them
would cost loops their vectors: vectors divided as a whole, and a zero that a loop loads
from memory and LLVM can tell. The random tests divide by anything, zero included.

## Known shortcuts

- `std/http2` answers the requests of a connection one after another and with whole bodies,
  and never lets the other side remember its own headers, which costs some bytes for each.
- WebAssembly gets big pieces of memory from the host and keeps them for itself.

[limitations.md](limitations.md) lists everything that Claudium cannot do or does slowly.
