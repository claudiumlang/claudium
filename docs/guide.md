# Claudium guide

This takes you from nothing to a finished program. It assumes you have written
some code in any language. For exact rules, see the [reference](reference.md).

The lines starting with `//>` show what a program prints.

## Values and variables

```claudium
let speed = 12          // cannot change
var lives = 3           // can change
lives -= 1
let height: f64 = 1.75  // with the type written out
print("{speed} {lives} {height}")
//> 12 2 1.75
```

`let` is for values that stay the same and `var` for ones that change. Types are
worked out for you; write them when you want a particular one.

Whole numbers are `i64` unless something says otherwise, and numbers with a point
are `f64`. Types never convert silently. Use `as`:

```claudium
let count = 7
let average = count as f64 / 2.0
let small = 300 as u8
print("{average} {small}")
//> 3.5 44
```

Statements end at the end of the line. To put two on one line, separate them
with `;`.

## Text

```claudium
let name = "Ada"
let n = 3
print("{name} has {n + 1} points")
var log = "start"
log += ", {name}"
print("{log} ({len(log)} bytes)")
print("write \{ for a brace")
//> Ada has 4 points
//> start, Ada (10 bytes)
//> write { for a brace
```

Anything in `{}` inside a string is an expression. Every type can be printed,
including your own.

## Functions

```claudium
fn area(w: f64, h: f64) -> f64 {
    w * h
}
fn greet(name: str) {
    print("hi {name}")
}
fn main() {
    greet("you")
    print(area(2.0, 3.0))
    //> hi you
    //> 6.0
}
```

The last expression of a function is its result. `return` leaves early. Parameter
types are always written out.

## Decisions and loops

```claudium
let n = 7
let kind = if n % 2 == 0 { "even" } else { "odd" }
print(kind)

for i in 0..3 { write("{i} ") }
print()

var x = 100
while x > 10 {
    x /= 2
    if x == 25 { break }
}
print(x)
//> odd
//> 0 1 2 
//> 25
```

`if` gives a value, so there is no separate `?:`. A range `a..b` stops before `b`, and
`a..=b` includes it. `for i in 10..0 by -2` counts down in twos.
`print` adds a line break; `write` does not.

## Lists

```claudium
var scores = [40, 10, 30]
push(mut scores, 20)
sort(mut scores)
print("{scores}, first {scores[0]}, total {sum(scores)}")
for s in scores { write("{s} ") }
print()
for i, s in scores { write("{i}:{s} ") }
print()
for mut s in scores { s *= 2 }
print(scores[1..3])
//> [10, 20, 30, 40], first 10, total 100
//> 10 20 30 40 
//> 0:10 1:20 2:30 3:40 
//> [40, 60]
```

Notice the `mut` in `push(mut scores, 20)`. A function can only change what you
hand it with `mut`, so reading a call tells you what it may touch.

A position outside the list stops the program and names the line. It never reads
stray memory.

An empty list needs its type: `var names: [str] = []`.

## Structs

```claudium
struct Player { name: str, health: i64, pos: [f64; 2] }

fn hurt(mut p: Player, amount: i64) {
    p.health = max(p.health - amount, 0)
}
fn main() {
    var p = Player { name: "Kim", health: 100, pos: [0.0, 5.0] }
    hurt(mut p, 30)
    p.pos[0] += 1.5
    print(p)
    //> Player { name: "Kim", health: 70, pos: [1.5, 5.0] }
}
```

`[f64; 2]` is an array: always two items, stored inside the struct.

## Enums and match

An enum is one of several things, each with its own data.

```claudium
enum Shape {
    Circle(f64)
    Rect(f64, f64)
    Empty
}
fn area(s: Shape) -> f64 {
    match s {
        Circle(r) => 3.14159 * r * r
        Rect(w, h) => w * h
        Empty => 0.0
    }
}
fn main() {
    let shapes = [Circle(1.0), Rect(2.0, 3.0), Empty]
    for s in shapes { print("{s}: {area(s)}") }
    //> Circle(1.0): 3.14159
    //> Rect(2.0, 3.0): 6.0
    //> Empty: 0.0
}
```

Forget a case and the compiler tells you which one. `_` covers the rest.

Patterns can look deeper, and check ranges and conditions:

```claudium
fn describe(at: (i64, i64), name: Option<str>) -> str {
    match (at, name) {
        ((0, 0), _) => "the start"
        ((x, 0..=9), Some(n)) if x < 0 => "{n}, left of the start"
        (_, Some(n)) => "{n}"
        (_, None) => "somewhere"
    }
}
fn main() {
    print(describe((-2, 5), Some("a tree")))
    //> a tree, left of the start
}
```

If you care about one case only, test for it with `is`:

```claudium
fn main() {
    let best = Some(12)
    if best is Some(points) && points > 10 { print("{points} points!") }
    //> 12 points!
}
```

## Things that can go wrong

There are no exceptions and no null values. A function that may have nothing to
give returns an `Option`; one that can fail returns a `Result`.

```claudium
import "std/text"

fn parse_pair(s: str) -> Option<i64> {
    let parts = split(s, "+")
    if len(parts) != 2 { return None }
    let a = parse_int(parts[0])?
    let b = parse_int(parts[1])?
    Some(a + b)
}
fn main() {
    print(parse_pair("12+30"))
    print(parse_pair("12+x"))
    match parse_pair("1+1") {
        Some(n) => print("got {n}")
        None => print("not a sum")
    }
    print(unwrap_or(parse_pair(""), 0))
    //> Some(42)
    //> None
    //> got 2
    //> 0
}
```

`?` means "give me the value, or return the failure from this function".
`unwrap(x)` means "I am sure"; if you are wrong, the program stops there.

## Who owns what

This is the one idea that may be new. Numbers and bools are copied freely.
Strings, lists, and anything containing them have exactly one owner, and
assigning them hands them over:

```claudium error
let a = "text"
let b = a
print(a)   // error: `a` was moved on line 3 and is empty now
```

You have three choices:

```claudium
let a = [1, 2, 3]
let b = copy(a)       // two independent lists
print(len(a))         // only looking: functions borrow, they do not take
let c = a             // handed over; `a` may not be used after this
print("{b} {c}")
//> 3
//> [1, 2, 3] [1, 2, 3]
```

Function parameters come in three kinds:

```claudium
fn total(xs: [i64]) -> i64 { sum(xs) }                 // looks
fn add_one(mut xs: [i64]) { push(mut xs, 1) }          // changes yours
fn keep(move xs: [i64]) -> [i64] { xs }                // takes it

fn main() {
    var xs = [5]
    add_one(mut xs)
    print(total(xs))
    let mine = keep(xs)
    print(mine)
    //> 6
    //> [5, 1]
}
```

Memory is freed the moment its owner goes away. There is no garbage collector and
nothing to free by hand.

Two rules follow, and the compiler checks both:

- While something is being read, it cannot change. You cannot `push` to a list
  inside `for x in list`. Loop over positions instead.
- While something is being changed, nothing else may touch it. Different fields
  of a struct count as different things.

To take a value out of the middle of something, swap a new one in:

```claudium
var names = ["first", "second"]
let old = replace(mut names[0], "new")
print("{old} {names}")
//> first ["new", "second"]
```

### Things that point at each other

A tree owns its branches, and `box` makes that possible:
`enum Tree { Leaf, Node(box Tree, i64, box Tree) }`. The
[reference](reference.md#boxes) has a complete example.

For anything less tidy there are no references to store. Use positions in a list. This is also what fast
games do, because the items sit side by side in memory.

```claudium
struct Node { name: str, parent: i64 }

fn main() {
    var nodes: [Node] = []
    push(mut nodes, Node { name: "root", parent: -1 })
    push(mut nodes, Node { name: "leaf", parent: 0 })
    let leaf = 1
    print(nodes[nodes[leaf].parent].name)
    //> root
}
```

## Functions for any type

```claudium
struct Pair<A, B> { first: A, second: B }

fn swap_pair<A, B>(move p: Pair<A, B>) -> Pair<B, A> {
    Pair { first: p.second, second: p.first }
}
fn largest<T: Ordered>(xs: [T]) -> T {
    var best = 0
    for i in 1..len(xs) { if xs[i] > xs[best] { best = i } }
    copy(xs[best])
}
fn main() {
    print(swap_pair(Pair { first: 1, second: "one" }))
    print("{largest([3, 9, 4])} {largest(["b", "c", "a"])}")
    //> Pair { first: "one", second: 1 }
    //> 9 c
}
```

`T: Ordered` says what the function needs, here `<`. Someone who calls it with a type
that has no order is told so at the call. You can name your own needs with an
`interface`, keep values of different types in one list with `any`, and declare
operators such as `+` for your types: see
[interfaces and operators](reference.md#interfaces).

## Functions as values

You can hand a function to another by name, or write it in place:

```claudium
fn longer(a: str, b: str) -> bool { len(a) > len(b) }
fn main() {
    var words = ["fig", "banana", "pear"]
    sort_by(mut words, longer)
    print(words)
    //> ["banana", "pear", "fig"]
    sort_by(mut words, fn(a, b) { a < b })
    print(words)
    //> ["banana", "fig", "pear"]
}
```

A function written in place is a closure: it can use, and change, the variables around
it. One that you store or return takes them over instead.

```claudium
fn greeter(greeting: str) -> fn(str) -> str {
    let mine = copy(greeting)
    fn(name) { "{mine}, {name}!" }
}
fn main() {
    let hello = greeter("Hello")
    print(hello("Ada"))
    //> Hello, Ada!
}
```

To give back more than one value, use a tuple:

```claudium
fn split_time(seconds: i64) -> (i64, i64) { (seconds / 60, seconds % 60) }
fn main() {
    let (m, s) = split_time(200)
    print("{m} min {s} s")
    //> 3 min 20 s
}
```

## Maps

```claudium
import "std/map"
import "std/text"

fn main() {
    var count: Map<str, i64> = new_map()
    for w in words("a rose is a rose") {
        count.vals[entry(mut count, copy(w), 0)] += 1
    }
    print("{get(count, "rose")} {get(count, "tulip")}")
    for i, k in count.keys { write("{k}={count.vals[i]} ") }
    print()
    //> Some(2) None
    //> a=2 rose=2 is=1 
}
```

## Using all CPU cores

For the same work on many items, `par_map` is all you need:

```claudium
import "std/thread"

fn divisors(n: i64) -> i64 {
    var count = 0
    for d in 1..n + 1 { if n % d == 0 { count += 1 } }
    count
}
fn main() {
    print(par_map([12, 97, 360], divisors))
    //> [6, 2, 24]
}
```

For different jobs side by side, `spawn` starts a thread and `wait` gets its result. A
thread owns everything it uses, so two threads can never trip over the same variable.
They work together through a channel, or through a `Shared` value:

```claudium
import "std/thread"

fn main() {
    let total = share(0)
    var workers: [Thread<()>] = []
    for i in 1..5 {
        let mine = copy(total)
        push(mut workers, spawn(fn() { with(mine, fn(mut t) { t += i }) }))
    }
    while len(workers) > 0 { wait(unwrap(pop(mut workers))) }
    print(value_of(total))
    //> 10
}
```

Starting a thread costs far more than calling a function. It pays off for work that
takes a millisecond or more.

## Many connections at once

A program that mostly waits, such as a server, needs no thread per connection. Tasks
share one thread, and cost a few kilobytes each. You write each of them as if it were
alone: whenever one has to wait, the others go on.

```claudium
import "std/tasks"
import "std/net"
import "std/io"

fn serve(mut c: Stream) {
    while next_line(mut c) is Ok(Some(line)) { _ = write_text(mut c, "you said {line}\n") }
}
fn main() {
    run_tasks(fn() {
        let l = unwrap(listen("127.0.0.1", 0))
        let port = port_of(l)
        start(fn() {
            for _ in 0..100 {
                let (c, _) = unwrap(accept(l))
                start_with(c, fn(mut c) { serve(mut c) })
            }
        })
        for i in 0..100 {
            start(fn() {
                var c = unwrap(connect("127.0.0.1", port, 5.0))
                _ = unwrap(write_text(mut c, "{i}\n"))
                assert(unwrap(next_line(mut c)) == Some("you said {i}"))
            })
        }
    })
    print("all done")
    //> all done
}
```

`run_tasks` returns when the last task has ended. A long calculation keeps all others
waiting; call `pause()` in it now and then, or give it to a thread.

## More than one file

`import "shapes"` makes everything in `shapes.cld`, next to the current file,
usable by name. `import "parts/wheel"` looks in a folder. Names starting with
`std/` are library files. Imports are not passed on: import what you use.

## Packages

Code of others comes from git:

```sh
claudium add shapes https://example.com/someone/shapes v1.2
```

This looks up the version (a tag or branch, or the newest commit if you name none)
and writes its commit into the file `claudium.packages`. Then `import "shapes"`
means the file `lib.cld` in there, and `import "shapes/round/circle"` any other one.

Keep `claudium.packages` with your program. Builds download what is missing, always
exactly that commit, and git checks its contents. To update, run `claudium add`
again. Packages can use packages: each has its own list, so two versions of the same
one can be in a program, with separate types. To publish one, put the files in a git
repository; `lib.cld` is what others import first.

A package runs with all the rights of your program. Read what you add.

## Editors

`claudium lsp` is a language server: errors while you type, types and descriptions
of what the cursor is on, going to a declaration, every use of a name, completion,
formatting and colors. Unknown names come with a correction, such as the missing `import`.
Renaming changes every file of the folder, and proves itself: if the program would not
compile afterwards, or any name would mean something else, nothing is changed and you are
told why.
For Neovim 0.11 or newer, put this in `init.lua`:

```lua
vim.filetype.add({ extension = { cld = 'claudium' } })
vim.lsp.config('claudium', { cmd = { 'claudium', 'lsp' }, filetypes = { 'claudium' } })
vim.lsp.enable('claudium')
```

For Helix, this in `languages.toml`:

```toml
[language-server.claudium]
command = "claudium"
args = ["lsp"]

[[language]]
name = "claudium"
scope = "source.claudium"
file-types = ["cld"]
comment-token = "//"
indent = { tab-width = 4, unit = "    " }
language-servers = ["claudium"]
```

Other editors need the command, `claudium lsp`, and that it is for `.cld` files.

`claudium fmt .` sets spaces, indentation and blank lines in all files of a folder.
Where lines end stays as you wrote it.

## Finding mistakes

A panic in an everyday build shows the calls that led to it:

```
panic at a.cld:2:7: position 5 is out of range, the length is 2
  in pick, a.cld:2
  in main, a.cld:15
```

`gdb` can stop at lines and functions of everyday builds made with `claudium build`,
and `perf` can say which lines take the time. With `--debug`, `gdb` also shows parameters
and variables:

```
$ claudium build --debug a.cld
$ gdb ./a
(gdb) break a.cld:12
(gdb) run
(gdb) info locals
best = 40
u = Unit {id: 7, name: "seven", hits: [i64] [1, 2, 3]}
(gdb) print u.hits.length
$1 = 3
```

`gdb` treats the program as if it were written in Rust, whose values look much the same:
`print u.id + 1`, `print grid[1][0]` and `print *next` for a `box` work. `break __panic`
stops at a panic; `up` then goes to the function it happened in.

Such a build takes a little longer, and the program is somewhat slower, because every
variable keeps its value until its name ends. With `--release --debug` you can look into
optimized programs, but what they no longer need is shown as `<optimized out>`.

## Tests

```claudium
fn double(x: i64) -> i64 { x * 2 }

test "doubling" {
    assert(double(4) == 8)
}
```

`claudium test file.cld` runs each block as its own process and lists the results.

How long something takes is measured the same way, by `claudium bench file.cld`. It
optimizes, runs each block as often as needed, and shows the shortest time for one
run. `keep(x)` makes sure `x` is worked out although nothing uses it.

```claudium
bench "adding up" { keep(sum(list(1000, 1.5))) }
```

## Files and arguments

```claudium
import "std/io"
import "std/text"

fn count_lines(path: str) -> Result<i64, str> {
    let text = read_file(path)?
    Ok(len(lines(text)))
}
fn main() {
    for path in args() {
        match count_lines(path) {
            Ok(n) => print("{n} {path}")
            Err(why) => eprint("{path}: {why}")
        }
    }
}
```

Run it with `claudium run count.cld README.md`. `read_file` takes the whole file into
memory; for huge ones there is `open_file` with `next_line`.

The library also has folders, other programs, network connections, HTTP, patterns, JSON, CSV,
dates and more. The [reference](reference.md#library-files) lists all of it.

## Making it fast

Work with everyday builds and measure with `--release`. Beyond that:

1. **Say how big a list gets**, if you know: `reserve(mut xs, 1000000)`, or
   `list(n, 0)` for a filled one.
2. **Use `soa` for big lists of small structs** when loops touch only some
   fields. Each field is then stored in its own run of memory, which suits the
   CPU far better. It is one word, and the code using the list stays the same:

   ```claudium
   struct Spark { x: f32, y: f32, dx: f32, dy: f32, life: f32, size: f32 }
   fn main() {
       var sparks: soa [Spark] = []
       for i in 0..1000 {
           push(mut sparks, Spark { x: 0.0, y: 0.0, dx: i as f32, dy: 1.0, life: 1.0, size: 2.0 })
       }
       for mut s in sparks { s.x += s.dx * 0.5 }
       print(sparks[10].x)
       //> 5.0
   }
   ```
3. **Add up lists with `sum` and `dot`.** They work on many items at once.
4. **Add to strings with `+=`** instead of building new ones.
5. Loop over the list (`for x in xs`) rather than its positions when you can. It
   needs no checks.

## Using C libraries

```claudium
extern "m" {
    fn cos(x: f64) -> f64
}
extern "c" {
    fn getpid() -> i32
}
fn main() {
    print("{cos(0.0)} {getpid() > 0}")
    //> 1.0 true
}
```

The name in quotes is the library, as in `-lm`. [examples/sdl.cld](../examples/sdl.cld)
shows a bigger one: opening a window, drawing and reading keys with SDL3. C code is
the one place Claudium cannot keep memory safe, so check these declarations against
the library's own documentation.

## A finished program

[examples/bricks.cld](../examples/bricks.cld) is a complete game in about 170
lines and uses most of what is above. Read it next, then change it.
