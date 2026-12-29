# Claudium reference

## Contents

[Source text](#source-text) · [Types](#types) · [Declarations](#declarations) ·
[Statements](#statements) · [Expressions](#expressions) · [Ownership](#ownership) ·
[Panics](#panics) · [Always available](#always-available) · [Library files](#library-files) ·
[C libraries](#c-libraries) · [Unsafe code](#unsafe-code) ·
[Libraries for others](#libraries-for-others) · [Without an operating system](#without-an-operating-system) ·
[Other systems](#other-systems) · [Words with a meaning](#words-with-a-meaning)

## Source text

Files are UTF-8 and end in `.cld`. `//` starts a comment. A line break ends a
statement unless brackets `(` or `[` are open or the line ends with an operator;
`;` does the same within a line. Inside `{ }`, fields and cases
may be separated by commas or line breaks; inside `[ ]` and `( )`, only by commas.

| Literal | Examples |
|---|---|
| Integer | `42`, `1_000_000`, `0xFF`, `0b1011` |
| Float | `1.5`, `2.0`, `1e-9` |
| Character (a `u8`) | `'a'`, `'\n'` |
| String | `"total: {a + b}"` |
| Bool | `true`, `false` |

Escapes: `\n \t \r \0 \\ \" \' \{ \}` and `\xNN` for any byte. Expressions in `{}` may
contain strings themselves.

**Long strings** go between `"""` marks. The text starts on the line after the first,
and the last is on a line of its own. What it is indented by is removed from every line.
Quotes need no escape; everything else works as in other strings.

```claudium
let name = "Ada"
print("""
    Dear {name},
      "welcome"!
    """)
//> Dear Ada,
//>   "welcome"!
```

**Formats.** After a `:`, an expression in a string can say how to print it, in this
order:

| Part | Meaning |
|---|---|
| `<` or `>` | put it on the left or right; numbers go right by themselves, the rest left |
| `0` | fill up with zeros (numbers only) |
| `8` | at least this many characters |
| `.2` | digits after the point (`f32` and `f64` only) |
| `x`, `b` | hexadecimal, binary (integers only) |

```claudium
print("[{3.14159:8.2}] [{42:<5}] [{255:04x}] [{"ab":4}]")
//> [    3.14] [42   ] [00ff] [ab  ]
```

## Types

| Type | Size in bytes | Notes |
|---|---|---|
| `i8` `i16` `i32` `i64` | 1 2 4 8 | `i64` is the default for integers |
| `u8` `u16` `u32` `u64` | 1 2 4 8 | |
| `f32` `f64` | 4 8 | `f64` is the default for floats |
| `bool` | 1 | |
| `str` | 24 | text as bytes, usually UTF-8; owns its memory |
| `[T]` | 24 | list that can grow; owns its items |
| `soa [T]` | 24 | the same, storing each field of `T` separately |
| `[T; N]` | N × T | fixed array; `N` is a constant |
| `f32x8`, `i32x4`, ... | 16, 32 or 64 | a [vector](#vectors) of numbers the CPU works on at once |
| `(A, B)` | sum of parts, aligned as in C | a tuple of two or more values |
| `fn(A, mut B) -> C` | 16 | a [function](#functions-as-values) |
| `box T` | 8 | a `T` in memory of its own; see [boxes](#boxes) |
| `any I` | 16 | a value of any type that has the interface `I`; see [interfaces](#interfaces) |
| `ptr` | 8 | an address from a C library; `null` is the empty one |
| structs, enums | sum of parts, aligned as in C | an enum without data takes 4 |
| `never` | | the result of a function that does not return |

- `soa` needs a struct whose fields are all numbers or bools. A `soa [T]` can be
  passed where a function reads or changes a `[T]`. Its items have no single
  address, so changing one through a `mut` argument copies it there and back.
- A single value on the stack may take at most 1 MB. Use a list for more.
- A struct or enum cannot contain itself directly. It can hold itself in a box or
  a list.

## Declarations

Functions, structs, enums and constants can be declared in any order.

```claudium
const LIMIT: i64 = 8 * 1024
const NAMES: [str; 2] = ["on", "off"]

struct Entry<T> { key: str, value: T }

enum Token {
    Number(f64)
    Word(str)
    End
}

fn find_entry<T>(entries: [Entry<T>], key: str) -> Option<T> {
    for e in entries {
        if e.key == key { return Some(copy(e.value)) }
    }
    None
}

test "finding" {
    assert(is_none(find_entry::<i64>([], "a")))
}
```

- **Generics** are checked and compiled once per concrete type. Type arguments
  are worked out from the arguments and the expected result; write
  `name::<T>(...)` when they cannot be. One that nobody calls is not checked;
  `claudium check` names those.
- **Constants** are written with their type. The compiler works them out by
  running their code, so any function can be used, and the program finds the result
  ready in read-only memory. A panic in there is an error while compiling. The code
  cannot print, use files or other parts of the system, start threads, or call C.
  A constant can hold anything that has no clean-up function: lists, maps, boxes,
  functions. Reading one costs nothing; storing it somewhere makes a copy.
- **`import "path"`** makes the declarations of `path.cld`, relative to the
  importing file, usable here. Files may import each other. Imports are not
  passed on. A name is looked up in the file itself, then its imports, then the
  library functions that are always available. The same name in two imported files
  is an error only where it is used.
- **`main`** takes and returns nothing. When it ends, the exit code is 0.

### Interfaces

An interface is a list of functions that a type can have. `impl` gives them to a
type: your own, a built-in one, or a pattern like `[T]`.

```claudium
interface Shape {
    fn area(self) -> f64
    fn grow(mut self, by: f64)
    fn name(self) -> str { "shape" }
}
struct Circle { r: f64 }
struct Square { side: f64 }

impl Shape for Circle {
    fn area(self) -> f64 { 3.14 * self.r * self.r }
    fn grow(mut self, by: f64) { self.r += by }
    fn name(self) -> str { "circle" }
}
impl Shape for Square {
    fn area(self) -> f64 { self.side * self.side }
    fn grow(mut self, by: f64) { self.side += by }
}
fn total<T: Shape>(shapes: [T]) -> f64 {
    var sum = 0.0
    for s in shapes { sum += s.area() }
    sum
}
fn main() {
    print(total([Square { side: 1.0 }, Square { side: 2.0 }]))
    //> 5.0
    var mixed: [any Shape] = [Circle { r: 1.0 }, Square { side: 2.0 }]
    for mut s in mixed { grow(mut s, 1.0) }
    for s in mixed { print("{s.name()} {s.area()}") }
    //> circle 12.56
    //> shape 9.0
}
```

- `self` is the value itself, borrowed, `mut self` or `move self`. `Self` stands
  for its type. A function with a body in the interface is used by types that do
  not bring their own.
- The functions are called like all others, `s.area()` or `area(s)`, wherever the
  interface is visible.
- A function without `self` is chosen by the type it should give:
  `let z: Vec2 = zero()`, or `zero::<Vec2>()`.
- **`<T: Shape>`** asks for an interface, `<T: Shape + Key>` for two. The call is
  where a missing one is reported. Such functions are compiled once per type, so
  this costs nothing while running.
- **`any Shape`** is a value whose type is left open. Values turn into one wherever
  one is expected: they move into memory of their own, unless they are only lent for
  a call. Calls go through a table of functions, which takes a few nanoseconds.
  It needs an interface whose functions all start with `self`, have no type
  parameters, and mention `Self` nowhere else.
- `impl<T: Show> Show for [T]` covers all lists whose items have `Show`.

Always available, and settled by the compiler:

| Interface | Types that have it |
|---|---|
| `Equal` | everything that works with `==` |
| `Ordered` | everything that works with `<`: numbers, strings, and types that declare it |
| `Number` | the built-in integers and floats |
| `Float` | `f32`, `f64` |
| `Key` | everything maps and sets can find: no floats or functions inside, and no `==` of its own |

### Operators

```claudium
struct Vec2 { x: f32, y: f32 }

fn +(a: Vec2, b: Vec2) -> Vec2 { Vec2 { x: a.x + b.x, y: a.y + b.y } }
fn *(a: Vec2, k: f32) -> Vec2 { Vec2 { x: a.x * k, y: a.y * k } }
fn -(a: Vec2) -> Vec2 { a * -1 }

struct Version { major: i64, minor: i64 }
fn <(a: Version, b: Version) -> bool {
    a.major < b.major || a.major == b.major && a.minor < b.minor
}
fn main() {
    var v = Vec2 { x: 1, y: 2 }
    v += v * 2.5
    print(-v)
    //> Vec2 { x: -3.5, y: -7.0 }
    print(max(Version { major: 1, minor: 9 }, Version { major: 1, minor: 10 }))
    //> Version { major: 1, minor: 10 }
}
```

- `+ - * / % & | ^ << >>` with two values, `-` and `!` with one, and `==` and `<`.
  `!=` follows from `==`, and `> <= >=` from `<`. `a += b` is `a = a + b`.
- At least one side is a struct or an enum. Both are only borrowed.
- Operators work in the whole program, in library functions such as `sort` too, and
  need no import. `==` works on every struct and enum already; declare it only to
  compare differently.
- An interface can ask for operators: `interface Scale { fn *(self, k: f32) -> Self }`.
  Types that have the operator fit without an `impl`.

### Boxes

`box T` keeps a value in memory of its own, so that a type can contain itself.

```claudium
enum Tree {
    Leaf
    Node(box Tree, i64, box Tree)
}
fn add_to(move t: Tree, value: i64) -> Tree {
    match move t {
        Leaf => Node(Leaf, value, Leaf)
        Node(l, x, r) => if value < x { Node(add_to(l, value), x, r) } else { Node(l, x, add_to(r, value)) }
    }
}
fn total_of(t: Tree) -> i64 {
    match t { Leaf => 0, Node(l, x, r) => total_of(l) + x + total_of(r) }
}
fn main() {
    var t = Leaf
    for x in [5, 2, 8] { t = add_to(t, x) }
    print("{total_of(t)} {t}")
    //> 15 Node(Node(Leaf, 2, Leaf), 5, Node(Leaf, 8, Leaf))
}
```

Values go into boxes and come out of them where the types ask for it; `box x` does
it where nothing does. Fields, operators, patterns and calls use what is inside. A
box owns its value: copying it copies the value, and there is no box without one.
Use `Option<box T>` for that.

### Vectors

`f32x4`, `f64x4`, `u8x16`, `i32x8` and so on hold several numbers that the CPU
computes with in one step. Any number type works, with 16, 32 or 64 bytes in total.

```claudium
fn dot_product(a: [f32], b: [f32]) -> f32 {
    var total = f32x8(0.0)
    let whole = len(a) & -8
    for i in 0..whole by 8 { total += f32x8(a, i) * f32x8(b, i) }
    var rest = 0.0 as f32
    for i in whole..len(a) { rest += a[i] * b[i] }
    add_lanes(total) + rest
}
fn main() {
    print(dot_product(list(20, 1.5), list(20, 2.0)))
    //> 60.0
    let v: f32x4 = [1.0, -2.5, 3.5, 9.0]
    print("{v * 2.0} {v[2]} {max(v, f32x4(0.0))}")
    //> [2.0, -5.0, 7.0, 18.0] 3.5 [1.0, 0.0, 3.5, 9.0]
    let big = v > 2.0
    print("{big} {any_lane(big)} {pick_lanes(big, v, -v)}")
    //> [0, 0, -1, -1] true [-1.0, 2.5, 3.5, 9.0]
    print(v as i32x4 << 1)
    //> [2, -4, 6, 18]
}
```

| | |
|---|---|
| `f32x8(x)` | `x` in every lane |
| `f32x8(xs, i)` | 8 items of a list or array, starting at position `i` |
| `store(mut xs, i, v)` | puts the lanes into a list or array, starting at `i` |
| `v[i]`, `len(v)`, `for x in v`, `v[1..3]` | as for arrays |
| `+ - * / & \| ^ << >>`, unary `-` `!` | on each lane; one side may be a single number. Integers cannot be divided |
| `== != < <= > >=` | a vector of integers of the same size: -1 where it holds, else 0 |
| `any_lane(m)`, `all_lanes(m)` | does such a comparison hold for one lane, or for all |
| `pick_lanes(m, a, b)` | lanes of `a` where `m` holds, else of `b` |
| `add_lanes(v)` | the sum of all lanes |
| `v as i32x8` | converts each lane |
| `min` `max` `clamp` `abs` `sqrt` `floor` `ceil` `trunc` `round` | on each lane |

Release builds use the widest registers of this CPU. Everyday builds use 16-byte ones.

## Statements

| Statement | |
|---|---|
| `let x = v`, `let x: T = v` | a name that cannot change |
| `var x = v`, `var x: T = v` | a name that can |
| `place = v` | also `+= -= *= /= %= &= \|= ^= <<= >>=` |
| `_ = v` | run `v` and drop the result |
| `let PATTERN = v else { }` | takes `v` apart, or runs the `else` part, which must leave |
| `while c { }` | |
| `for i in a..b { }` | `b` is not included; both are worked out once |
| `for i in a..=b { }` | `b` is included |
| `for i in a..b by n { }` | in steps of `n`, which must be more than 0 |
| `for i in a..b by -n { }` | counts down from `a`, by `n` each time |
| `for x in xs { }` | reads each item of a list, array, slice or string |
| `for mut x in xs { }` | `x` *is* the item: changing it changes the list |
| `for i, x in xs { }` | with the position; also `for i, mut x in xs` |
| `break`, `continue`, `return`, `return v` | |
| `name: for ...`, `name: while ...` | names a loop, for `break name` and `continue name` |

`let (a, _, c) = v` and `var (a, b) = v` take a tuple apart. With `else`, any
[pattern](#patterns) will do:

```claudium
fn port(text: Option<str>) -> str {
    let Some(p) = copy(text) else { return "none" }
    "port {p}"
}
fn main() {
    print("{port(Some("80"))}, {port(None)}")
    //> port 80, none
}
```

A new variable may reuse a name. It hides the older one until its block ends.

## Expressions

From the tightest binding to the loosest:

| Operators | |
|---|---|
| `f(x)` `a[i]` `a[i..j]` `a.b` `x?` | |
| `-x` `!x` `move x` | |
| `x as T` | |
| `* / %` | |
| `+ -` | `+` also joins strings |
| `<< >>` | |
| `&` | |
| `^` | |
| `\|` | |
| `== != < <= > >=` | cannot be chained |
| `&&` | the right side runs only if needed |
| `\|\|` | the right side runs only if needed |

Both sides of an operator must have the same type, except for shifts. A plain
number adapts to the other side.

**Numbers.** These rules are the same in both kinds of build:

- Integer arithmetic wraps around.
- `/` on integers rounds toward zero, and `%` has the sign of the left side.
  Dividing by zero panics.
- A shift uses only the low bits of its distance: `1 << 64 == 1` for an `i64`.
- `as` between integers keeps the low bits. From float to integer it drops the
  fraction and stops at the target's limits; "not a number" becomes 0.
- Floats follow IEEE 754 and are never reordered or merged.

**Slices.** `xs[a..b]`, `xs[a..=b]`, `xs[a..]`, `xs[..b]` and `xs[..]` view part of a list or
string without copying. A slice can be read, looped over, passed on or copied, but
not kept: `let s = copy(xs[1..3])`.

**Tuples.** `(1, "a")` makes one, and `t.0`, `t.1` are its parts. They are compared,
copied and printed part by part.

**Comparing.** `==` and `!=` work on everything except functions, part by part. `<` and the others
work on numbers, bools excepted, and on strings, byte by byte.

**`if` and `match`** give values when used as one.

```claudium
let n = 5
let size = match n {
    0 => "none"
    1 | 2 | 3 => "few"
    _ => "many"
}
var o = Some("a")
match mut o {
    Some(s) => s += "b"
    None => {}
}
print("{size} {o}")
//> many Some("ab")
```

Every case must be covered, and an arm that can never run is an error.

### Patterns

| Pattern | Matches |
|---|---|
| `_` | anything |
| `name` | anything, and names it; must not start with a capital letter |
| `5`, `-1`, `'a'`, `"text"`, `true` | that value |
| `1..=9`, `'a'..='z'`, `0..10` | integers and characters in the range |
| `Circle(p)`, `Empty`, `Shape.Empty` | that variant, if its values match the patterns inside |
| `(p, q)` | a tuple whose parts match |
| `p \| q` | either one; these cannot name values |

In a `match`, an arm can add a condition: `Some(n) if n > 3 => ...`. Such arms do not
count when checking that every case is covered. `match (a, b)` looks at both values
where they are, without moving them.

**`x is PATTERN`** is a bool. In an `if` or `while`, the names in the pattern can be used
after it: in what follows with `&&`, and in the block.

```claudium
fn main() {
    let user = Some(("Ada", 36))
    if user is Some((name, age)) && age >= 18 { print("{name} is an adult") }
    //> Ada is an adult
    var jobs = [3, 1, 2]
    while pop(mut jobs) is Some(n) { write("{n} ") }
    print(len(jobs) == 0)
    //> 2 1 3 true
}
```

| Form | The names in patterns |
|---|---|
| `match x` | borrow parts of `x` |
| `match mut x` | change parts of `x` |
| `match move x` | own them; `x` is gone |

The same goes for `x is`, `mut x is` and `move x is`.

**`x?`** takes the value out of `Some` or `Ok`. For `None` or `Err` it returns that
from the current function, whose result must be an `Option`, or a `Result` with the
same error type.

## Functions as values

A function's name is a value of a type such as `fn(i64, mut str) -> bool`. So is a
closure, a function written in place:

```claudium
fn apply(xs: [i64], f: fn(i64) -> i64) -> [i64] {
    var out: [i64] = []
    for x in xs { push(mut out, f(x)) }
    out
}
fn adder(n: i64) -> fn(i64) -> i64 {
    fn(x) { x + n }
}
fn main() {
    var calls = 0
    print(apply([1, 2], fn(x) { calls += 1; x * 10 }))
    //> [10, 20]
    let add = adder(5)
    print("{add(1)} {calls}")
    //> 6 2
}
```

- The types of a closure's parameters may be left out where they are known from the
  place it is used, and its result type wherever it can be worked out.
- **Written directly as an argument** for a plain `fn(...)` parameter, a closure
  borrows the variables around it and may change them. The function it is passed to
  can call it and pass it on, but not keep it.
  A function that calls itself with a new closure around the one it got can do so only
  if none of them changes variables.
- **Anywhere else** (stored, returned, or passed as `move`) a closure owns what it
  uses. Those variables are handed over to it, as in an assignment; use a copy to
  keep one. Inside, they cannot be changed.
- `copy(f)` copies what the function owns. It panics if that includes something that
  cannot be copied.
- A parameter of type `par fn(...)` may be called from several threads at once.
  Closures that change variables around them are rejected there.

## Clean-up functions

`drop NAME` inside a struct names a function that runs when a value of it goes away.
Use it for things that must be given back, such as an open file.

```claudium
struct Door { name: str, drop shut }
fn shut(mut d: Door) { print("{d.name} is shut") }
fn main() {
    let a = Door { name: "front" }
    let b = Door { name: "back" }
    drop(b)
    //> back is shut
    print("leaving")
    //> leaving
    //> front is shut
}
```

- It must be `fn NAME(mut x: S)`, with the same type parameters as the struct. The
  fields are freed after it has run.
- Such a struct is never copied by itself, and its fields cannot be moved out.
  `copy(x)` is an error unless the struct also has `copy NAME`, for a function
  `fn NAME(x: S) -> S`.
- `exit`, a panic, and `main` ending while other threads run skip clean-up functions
  that have not run yet.

## Ownership

Numbers, bools, `ptr`, and structs, enums and arrays made only of them are copied.
All other values have one owner.

| Parameter | At the call | The function |
|---|---|---|
| `x: T` | `f(v)` | reads the caller's value |
| `mut x: T` | `f(mut v)` | changes the caller's value |
| `move x: T` | `f(v)` | owns it from now on |

- Assigning, returning, storing or passing as `move` hands a value over. The
  variable is empty afterwards and cannot be used until it is assigned again.
- A field can be taken out of a struct held by a variable. The other fields stay
  usable. Items of lists cannot be taken out; use `replace`, `pop` or `remove`.
- A variable from outside a loop cannot be handed over inside it, unless it gets
  a new value before the loop repeats.
- What is being read cannot change, and what is being changed cannot be touched
  otherwise. Different fields are independent; items of one list are not.
- `x.f(y)` is another way to write `f(x, y)`, which reads well in a chain:
  `line.trim().split(",")`. It is not possible for functions that change `x`; those are
  written `f(mut x, y)`, so that a call always shows what it may change. If `x` has a
  field `f` with a function in it, that one is called.
- `mut` and borrowed arguments are looked up after all other arguments have been
  worked out.
- Values are freed at the end of their block, last one first. Temporary values
  are freed at the end of the statement.

## Panics

A panic prints `panic at FILE:LINE:COLUMN: MESSAGE` to standard error, after
anything already printed, then in everyday builds the functions that were being
called, and ends the program with exit code 101. It cannot be
caught. These panic: a position or slice out of range, integer division by zero, a
failed `unwrap` or `assert`, `panic(...)`, running out of memory, and a full disk behind
standard output. If the mistake is in what was given to a library function, the line is one
in `std/`. The list of functions of an everyday build shows whose call it was, and release
builds add `called from FILE:LINE` with the line of the program.

Endless recursion never overwrites other memory. On Linux the program says "panic: out of
stack" after anything already printed, and ends with a segmentation fault (exit code 139 in a
shell); elsewhere it only ends.

## Order

What is written first is worked out first, also in `m[f()][g()]` and `pick(m[f()], g())`. Only
`a = b` and `a += b` work out `b` first, as in Rust.

## Always available

| Function | |
|---|---|
| `print(x)`, `print()` | writes `x` and a line break |
| `write(x)` | without the line break |
| `eprint(x)` | to standard error |
| `flush()` | send out what was written so far; happens by itself at the end, before reading input, and after each `print` to a terminal |
| `panic(message)` | |
| `assert(condition)` | |
| `exit(code)` | ends the program at once |
| `keep(x)` | works out `x` even if nothing uses it, for `bench` blocks |
| `len(x)` | items in a list, array or slice, or bytes in a string |
| `copy(x)` | an independent copy |
| `drop(x)` | frees a value now |
| `replace(mut place, new) -> T` | puts `new` there and gives you the old value |
| `address(x) -> ptr` | where a struct, array or function is, or the first item of a list or string; for [C libraries](#c-libraries) |

Lists:

| Function | |
|---|---|
| `push(mut xs, item)` | |
| `pop(mut xs) -> Option<T>` | removes the last item |
| `insert(mut xs, i, item)` | |
| `remove(mut xs, i) -> T` | moves later items down |
| `swap_remove(mut xs, i) -> T` | fills the gap with the last item: fast, changes the order |
| `swap(mut xs, i, j)` | |
| `truncate(mut xs, n)`, `clear(mut xs)` | |
| `extend(mut xs, more)` | adds copies |
| `reverse(mut xs)` | |
| `list(n, item) -> [T]` | `n` copies of `item` |
| `reserve(mut xs, total)` | makes room in advance |
| `index_of(xs, item) -> Option<i64>`, `contains(xs, item) -> bool` | |
| `sort(mut xs)` | smallest first, for everything that works with `<`; "not a number" goes to the ends. Long lists of numbers or text use [several cores](#several-cores) |
| `sort_by(mut xs, before)` | `before(a, b)` says whether `a` goes first; equal items may change order |
| `sum(xs) -> T`, `dot(xs, ys) -> T` | numbers |

`sum` and `dot` add item `i` to lane `i % 16`, then add up the lanes in pairs. For
floats the last digits can differ from adding left to right. The result is the same
in every build.

Strings: `push_str(mut s, more)`, `push_byte(mut s, b)`, and
`fixed(x, places) -> str` for a float with that many digits after the point.

Numbers:

| Function | |
|---|---|
| `min(a, b)`, `max(a, b)`, `clamp(x, low, high)` | also for strings |
| `abs(x)` | |
| `count_ones(x)`, `leading_zeros(x)`, `trailing_zeros(x)` | the bits of a whole number of any size; for 0 the last two give its number of bits |
| `sqrt(x)` `floor(x)` `ceil(x)` `trunc(x)` `round(x)` | `f32` or `f64`; halves round away from zero |

`Option<T>` is `Some(T)` or `None`. `Result<T, E>` is `Ok(T)` or `Err(E)`.

| Function | |
|---|---|
| `unwrap(x)` | the value, or a panic |
| `is_some(o)` `is_none(o)` `is_ok(r)` `is_err(r)` | |
| `unwrap_or(o, other)` | for `Option` |
| `ok_or(o, error) -> Result<T, E>` | |

## Library files

### `import "std/text"`

| Function | |
|---|---|
| `split(s, by) -> [str]` | |
| `words(s) -> [str]` | pieces between spaces, tabs and line breaks |
| `lines(s) -> [str]` | |
| `join(parts, between) -> str` | |
| `trim(s) -> str` | without spaces at both ends |
| `find(s, part) -> Option<i64>`, `find_from(s, part, start)` | |
| `has(s, part)` `starts_with(s, prefix)` `ends_with(s, suffix)` | |
| `replace_all(s, old, new) -> str` | |
| `upper(s)` `lower(s)` | ASCII letters only |
| `repeat(s, times)` | |
| `char(b) -> str` | a string of one byte |
| `parse_int(s) -> Option<i64>`, `parse_float(s) -> Option<f64>` | the whole text must be a number |

### `import "std/map"`

`Map<K, V>` has two lists, `keys` and `vals`, in matching order. You may read both
and change items of `vals`; nothing else in a map can be changed from outside. The same goes
for the fields of the other collections, of a `Regex` and of whatever closes by itself, such
as a `Stream`. Printing a map, set, queue or `Sorted` shows what is in it.

| Function | |
|---|---|
| `new_map()` | needs its type: `var m: Map<str, i64> = new_map()` |
| `set(mut m, key, value)` | |
| `get(m, key) -> Option<V>` | a copy |
| `get_or(m, key, other) -> V` | |
| `position(m, key) -> Option<i64>` | where in `keys` and `vals` |
| `entry(mut m, key, value) -> i64` | the position, adding `value` if the key is new |
| `has_key(m, key) -> bool` | |
| `delete(mut m, key) -> Option<V>` | the last entry moves into the gap |

Keys can be anything without floats. The hash starts from a secret number, different each
time the program runs, so strangers cannot choose keys that make a map slow.

### `import "std/set"`

A `Set<T>` holds each item once, in the list `items`, which you may read. Its items
can be anything a map takes as keys.

| Function | |
|---|---|
| `new_set()`, `set_of(list)` | the first needs its type: `var s: Set<str> = new_set()` |
| `add(mut s, item) -> bool` | false if it was there already |
| `take_out(mut s, item) -> bool` | false if it was not there; the last item moves into the gap |
| `has_item(s, item) -> bool` | |
| `union(a, b)`, `common(a, b)`, `minus(a, b)` | what is in either, in both, or only in `a` |
| `same_items(a, b) -> bool` | in any order |

### `import "std/sorted"`

A `Sorted<K, V>` is a map that keeps its keys in order. Keys are numbers or strings.
`count` is the number of entries. Strangers cannot slow it down with chosen keys.

| Function | |
|---|---|
| `new_sorted()` | needs its type |
| `put(mut m, key, value) -> Option<V>` | gives the old value |
| `look(m, key) -> Option<V>` | a copy |
| `take_key(mut m, key) -> Option<V>` | removes it |
| `lowest(m)`, `highest(m)` | `Option<(K, V)>` |
| `at_or_after(m, key)`, `before(m, key)` | the nearest entry, `Option<(K, V)>` |
| `each(m, f)`, `each_between(m, from, to, f)` | `f(key, value)` in order; `to` is not included |

### `import "std/queue"`

```claudium
import "std/queue"

struct Job { name: str, rank: i64 }
fn main() {
    var q: Queue<str> = new_queue()
    enqueue(mut q, "first")
    enqueue(mut q, "second")
    print(dequeue(mut q))
    //> Some("first")
    var jobs = new_heap(fn(a: Job, b: Job) { a.rank < b.rank })
    heap_push(mut jobs, Job { name: "sleep", rank: 9 })
    heap_push(mut jobs, Job { name: "eat", rank: 2 })
    if heap_pop(mut jobs) is Some(j) { print(j.name) }
    //> eat
}
```

| Function | |
|---|---|
| `new_queue()` | a `Queue<T>`; `count` is its length |
| `enqueue(mut q, item)`, `enqueue_first(mut q, item)` | |
| `dequeue(mut q)`, `dequeue_last(mut q)` | `Option<T>` |
| `peek_at(q, i) -> Option<T>` | a copy; 0 is the first |
| `new_heap(first) -> Heap<T>` | `first(a, b)` says whether `a` goes before `b` |
| `heap_push(mut h, item)`, `heap_pop(mut h) -> Option<T>` | the next one is `h.items[0]` |

### `import "std/math"`

`PI`, `TAU`, `E`; `sin` `cos` `tan` `asin` `acos` `atan` `atan2(y, x)` `exp` `ln`
`log2` `log10` `pow(x, y)` `hypot(x, y)`. All take and give `f64`, with angles in
radians of any size. At most 1.6 units in the last place off, `tan` 2.6; `exp`, `log10` and `pow` at most 0.51.
Everyday and release builds give the same digits.

### `import "std/random"`

| Function | |
|---|---|
| `rng(seed) -> Rng`, `rng_from_clock()` | |
| `next(mut r) -> u64` | |
| `below(mut r, n) -> i64` | from 0 up to but not including `n` |
| `between(mut r, low, high) -> i64` | both included |
| `unit(mut r) -> f64` | from 0.0 up to but not including 1.0 |
| `shuffle(mut xs, mut r)` | |

For games and tests. Never use it for passwords or keys; that is what `std/crypto`
is for.

### `import "std/io"`

| Function | |
|---|---|
| `args() -> [str]` | without the program's name |
| `read_file(path) -> Result<str, str>` | the error is a message |
| `write_file(path, text)`, `append_file(path, text)` | `Result<i64, str>`: bytes written |
| `file_exists(path) -> bool` | |
| `read_line() -> Option<str>` | from standard input; `None` at the end |
| `read_input() -> str` | everything left. Both panic if reading goes wrong |

**Piece by piece.** A `Stream` is an open file or connection. It closes by itself.
All of these give a `Result`, with a message as the error.

| Function | |
|---|---|
| `open_file(path)` | for reading |
| `create_file(path)`, `extend_file(path)` | for writing: from nothing, or at the end |
| `next_line(mut s)` | `Option<str>`, without the line break; `None` at the end |
| `read_some(mut s, most)` | what there is, at most `most` bytes; empty at the end |
| `read_bytes(mut s, n)` | `n` bytes, fewer only at the end |
| `read_rest(mut s)` | |
| `write_text(mut s, text)` | all of it, at once: join small pieces yourself first |
| `move_to(mut s, position)` | goes on at this byte of a file |

```claudium
import "std/io"

fn longest(path: str) -> Result<i64, str> {
    var file = open_file(path)?
    var most = 0
    while next_line(mut file)? is Some(line) { most = max(most, len(line)) }
    Ok(most)
}
```

### `import "std/files"`

All but the last three rows give a `Result`; `bool` ones are true if they did
something.

| Function | |
|---|---|
| `file_info(path)` | a `FileInfo`: `size`, `folder`, `link`, `changed` (as `unix_time`), `mode` |
| `list_folder(path)` | the names in it, sorted |
| `walk(path)` | the paths of all files in it and the folders inside; links are not followed, and folders that cannot be read are left out |
| `make_folder(path)`, `make_folders(path)` | the second also makes the ones it is in |
| `temp_folder()` | makes a private one where `TMPDIR` says or in `/tmp`, or where Windows keeps such things, and gives its path; removing it is up to you |
| `remove_file(path)`, `remove_folder(path)` | the folder must be empty |
| `rename_file(from, to)`, `copy_file(from, to)` | both replace `to` |
| `current_folder()` | |
| `is_folder(path) -> bool` | |
| `path_join(a, b)`, `folder_of(path)` | |
| `file_name(path)`, `extension(path)` | `extension` has no point |

`path_join(folder, name)` with a `name` from a stranger can lead anywhere: it may
start with `/` or contain `..`.

### `import "std/process"`

| Function | |
|---|---|
| `run(program, args) -> Result<Output, str>` | runs it to its end; `Output` has `code`, `out`, `err` |
| `run_with(program, args, input)` | the same, with something to read |
| `run_in(folder, vars, program, args, input)` | the same, starting in `folder` and with environment variables `vars`, such as `[("LANG", "C")]`, besides the ones there are. The program is looked for from here |
| `run_here(program, args) -> Result<i64, str>` | in the same terminal; gives the exit code |
| `env_var(name) -> Option<str>`, `env_vars() -> [(str, str)]` | |

```claudium
import "std/process"

fn main() {
    print(run("echo", ["$HOME", "a  b"]))
    //> Ok(Output { code: 0, out: "$HOME a  b\n", err: "" })
}
```

No shell is involved, so arguments need no quotes and cannot run anything else. The
code is negative if a signal ended the program, or on Windows if it crashed.

### `import "std/net"`

A connection is a `Stream`, so the functions in `std/io` read and write it. Hosts can
be names or addresses, IPv4 or IPv6. Except where noted, results are `Result`s.

```claudium
import "std/net"
import "std/io"
import "std/thread"

fn main() {
    let server = unwrap(listen("127.0.0.1", 0))
    let port = port_of(server)
    let t = spawn(fn() {
        var (client, _) = unwrap(accept(server))
        _ = write_text(mut client, "hello\n")
    })
    var s = unwrap(connect("127.0.0.1", port, 5.0))
    print(next_line(mut s))
    //> Ok(Some("hello"))
    wait(t)
}
```

| Function | |
|---|---|
| `connect(host, port, seconds)` | takes `seconds` at most, with asking for the name and trying all its addresses, IPv4 ones first. No later wait takes longer either; 0.0 is no limit |
| `wait_at_most(mut s, seconds)` | changes that limit, also for accepted connections |
| `end_writing(mut s)` | tells the other side that this was all |
| `listen(address, port)` | `"127.0.0.1"`: this computer only; `"0.0.0.0"`: everyone. Port 0 picks one |
| `port_of(listener) -> i64` | not a `Result` |
| `accept(listener)` | waits for a client: `(Stream, str)` with its address |
| `addresses(host)` | a list of strings |
| `open_udp(address, port)`, `udp_port(u) -> i64` | |
| `send_to(u, data, address, port)` | takes addresses only, not names |
| `receive_from(u, seconds)` | `(data, address, port)` |

Accepted connections have no time limit until you set one. Set it if strangers can
connect, or they can keep a thread waiting forever. It is a limit for each single wait:
somebody who sends one byte now and then stays below it. `std/http` and `encrypt` look at
the whole; with a protocol of your own, do that yourself.

### `import "std/tls"`

`connect_tls(host, port, seconds)` is `connect` with encryption, and gives the same
kind of `Stream`. It uses OpenSSL (`libssl.so`), version 3 or later. The server's certificate is
always checked and must be for `host`; this cannot be turned off. The variable
`SSL_CERT_FILE` can name another file of certificates to trust.

For servers:

| Function | |
|---|---|
| `load_identity(certificates, key) -> Result<Identity, str>` | from two PEM files: the certificate, followed by those that vouch for it, and its private key. `copy` gives another handle to the same one |
| `offer_http2(mut identity)` | tells clients that this server knows HTTP/2 as well; then answer with `serve_http` of `std/http2` |
| `encrypt(mut s, identity) -> Result<bool, str>` | for a connection from `accept`, before anything is read or written. After a failure nothing can be sent any more |

`encrypt` waits for the client. Call it in the task or thread that serves the client, after
`wait_at_most`, or one silent client keeps all others waiting. All of the first exchange
has to be done within that limit, or 60 seconds if there is none.

If the other side just disappears, reading gives an `Err`; the end of a stream is only an
end if the other side said so, encrypted. A certificate that was withdrawn by who issued it
is not noticed. Versions before TLS 1.2 and agreeing on new keys in the middle of TLS 1.2
are refused.

### `import "std/gzip"`

```claudium
import "std/gzip"
import "std/text"

fn main() {
    let small = gzip(repeat("the same again, ", 1000))
    print("{len(small)} {len(unwrap(gunzip(small, 1000000)))}")
    //> 83 16000
}
```

| Function | |
|---|---|
| `gzip(data) -> str` | as a `.gz` file. Takes 0.6 times as long as zlib at level 6, for about the same size |
| `gunzip(data, most) -> Result<str, str>` | what it was, with its checksum compared. An error above `most` bytes: a few can stand for a thousand times as many |
| `new_zipper()`, `zip_piece(mut z, piece) -> str`, `end_zip(mut z) -> str` | the same for data in pieces. With what `zip_piece` gives, the other side has all of the piece; that takes about 5 bytes, so join very small ones |
| `new_unzipper(most)`, `unzip_piece(mut u, piece) -> Result<str, str>`, `end_unzip(u)` | back again, for pieces cut anywhere. `end_unzip` is an `Err` if something is missing |
| `crc32(data) -> u32` | the checksum, also of zip and PNG files. Against accidents only; against people there is `sha256` |

### `import "std/http"`

HTTP/1.1, as a client and as a server. HTTP/2 is in `std/http2`. Addresses that begin with `https://` need `std/https`.

```claudium
import "std/http"
import "std/io"
import "std/net"
import "std/thread"

fn answer(r: Request) -> Response {
    if r.path != "/hello" { return response(404, "text/plain", "nothing here") }
    let name = unwrap_or(query_value(r.query, "name"), "you")
    response(200, "text/plain", "hello, {name}")
}
fn main() {
    let l = unwrap(listen("127.0.0.1", 0))
    let port = port_of(l)
    let t = spawn(fn() {
        var (c, _) = unwrap(accept(l))
        wait_at_most(mut c, 10.0)
        _ = serve_connection(mut c, 1000000, answer)
    })
    let r = unwrap(fetch("http://127.0.0.1:{port}/hello?name=Ada", 10.0))
    print("{r.status} {r.body}")
    //> 200 hello, Ada
    wait(t)
}
```

A `Request` has `method`, `path`, `query`, `headers` and `body`, a `Response` `status`,
`headers` and `body`. Headers are a list of `(name, value)`.

| Function | |
|---|---|
| `fetch(url, seconds) -> Result<Response, str>` | GET, following up to 10 redirects |
| `fetch_at_most(url, seconds, most)` | the same, with an `Err` if the body has more than `most` bytes. Without it that is 1 GB |
| `request_url(method, url, headers, body, seconds)` | any request; redirects only for a GET without headers of your own, since those can hold secrets |
| `send_request(mut stream, host, request)` | over a connection you made. It can be used again unless that failed or the answer says `Connection: close` |
| `serve_connection(mut stream, most, answer)` | answers all requests on it with `answer(Request) -> Response`; bodies may have `most` bytes. Gives how many there were, or what was wrong |
| `response(status, kind, body) -> Response` | with the header `Content-Type: kind` |
| `header(headers, name) -> Option<str>` | the first of that name; capital letters make no difference |
| `query_value(query, name) -> Option<str>` | also for the body of a form |
| `cookie(headers, name) -> Option<str>` | from a request; to set one, answer with a header `Set-Cookie` |
| `zipped(request, response) -> Response` | the answer, compressed if the asker takes that and it gets smaller. Not for one that holds a secret next to text the asker chose: its size would give the secret away bit by bit |
| `escape_url(text) -> str`, `unescape_url(text) -> Option<str>` | |

An error status such as 404 is still an `Ok`. For many clients, call `serve_connection` in
tasks or threads. Headers may have up to 64 KB together, answers in one piece up to 1 GB.
`fetch` and `request_url` ask for compressed answers and give them as they were, unless you
set `Accept-Encoding` or `Range` yourself. HTTP/2 is in `std/http2`, and `std/cookies`
keeps cookies.

**Time.** No single wait takes longer than the limit: `seconds`, or what `wait_at_most` set
for a server, or 60 seconds if it set nothing. From the first byte of a message on, all waits
together may take that long too, but every 1000 bytes that come or go bring back a second. So
slow connections are fine, and somebody who sends one byte now and then is not. What your own
function takes does not count.

**Big bodies** can come and go piece by piece, in an `Exchange`:

```claudium
import "std/http"
import "std/io"
import "std/net"
import "std/thread"

fn answer(mut e: Exchange) -> Result<bool, str> {
    _ = start_answer(mut e, 200, [("Content-Type", "text/plain")], None)?
    for i in 0..1000 { _ = write_piece(mut e, "line {i}\n")? }
    Ok(true)
}
fn main() {
    let l = unwrap(listen("127.0.0.1", 0))
    let port = port_of(l)
    let t = spawn(fn() {
        var (c, _) = unwrap(accept(l))
        _ = serve_pieces(mut c, answer)
    })
    var e = unwrap(fetch_pieces("http://127.0.0.1:{port}/", 10.0))
    var size = 0
    while true {
        let piece = unwrap(read_piece(mut e))
        if len(piece) == 0 { break }
        size += len(piece)
    }
    print("{e.response.status} {size}")
    //> 200 8890
    wait(t)
}
```

| Function | |
|---|---|
| `read_piece(mut e)` | some more of the body, up to 64 KB; empty at the end. What it gives before an `Err` is only part of a body |
| `write_piece(mut e, text)` | sends it at once, so join small pieces first |
| `fetch_pieces(url, seconds)` | like `fetch`; `e.response` has the status and headers |
| `start_request(method, url, headers, size, seconds)` | then `write_piece`, `read_answer(mut e)`, which gives the status, and `read_piece`. Follows no redirects |
| `serve_pieces(mut stream, answer)` | `answer(mut Exchange) -> Result<bool, str>` finds the request in `e.request` and reads its body with `read_piece`. An `Err` ends the connection, with status 500 if there was no answer yet |
| `start_answer(mut e, status, headers, size)` | then `write_piece` |
| `start_answer_zipped(mut e, status, headers)` | the same, and what `write_piece` gets goes out compressed if the other side can read that. The warning at `zipped` counts here too |

`size` is `Some(length)` or, if that is not known, `None`. How much to read is up to you:
there is no `most` here. `fetch_pieces` asks for compressed answers and gives them back as
they were, so a few bytes that come can be very many that `read_piece` gives. A body that `answer` does not read to its end closes the connection.

**What is left to you:**

- `path` and `query` come as they were sent. `path` begins with `/` (or is `*` for
  `OPTIONS`), but can be `//host/x` or hold `..` and `%2e%2e`. Before it becomes the name of
  a file, use `unescape_url` and refuse `..`; before a redirect goes there, refuse `//`.
- `Host` is whatever the client says. Compare it with your own names before you use it.
- A limit for how many connections there are at once, altogether and from one address.
- Addresses from strangers: `fetch` goes wherever they lead, also to `127.0.0.1` or other
  computers in your own network, and a redirect or a name can lead there later. Checking the
  text of the address is not enough. Connect to one of `addresses(host)` that you checked,
  and use `send_request`, which follows no redirects.
- Escaping text in HTML, and a `Date` header if you want one.

### `import "std/https"`

`fetch_safe`, `fetch_at_most_safe` and `request_safe` do the same as `fetch`, `fetch_at_most` and `request_url`, for `https://`
as well, and `fetch_pieces_safe` and `start_request_safe` the same as `fetch_pieces` and
`start_request`. They need OpenSSL, as `std/tls` does. A redirect from `https://` to
`http://` is an error. A server calls `encrypt` and then `serve_connection` or
`serve_pieces`.

`connect_http2(host, port, seconds) -> Result<Http2, str>` connects for `send_requests` of
`std/http2`, below. An `Err` if the server does not know HTTP/2.

### `import "std/http2"`

Many requests at the same time over one connection, as a client and as a server.

```claudium
import "std/http"
import "std/http2"
import "std/net"
import "std/thread"

fn page(r: Request) -> Response { response(200, "text/plain", "this is {r.path}") }
fn main() {
    let l = unwrap(listen("127.0.0.1", 0))
    let port = port_of(l)
    let t = spawn(fn() {
        var (c, _) = unwrap(accept(l))
        _ = serve_http(mut c, 1000000, page)
    })
    var c = http2_over(unwrap(connect("127.0.0.1", port, 10.0)), "127.0.0.1:{port}")
    let ask = fn(path: str) -> Request { Request { method: "GET", path: copy(path), query: "", headers: [], body: "" } }
    for a in send_requests(mut c, [ask("/one"), ask("/two")]) {
        match a { Ok(r) => print("{r.status} {r.body}"), Err(e) => print(e) }
    }
    //> 200 this is /one
    //> 200 this is /two
    drop(c)
    wait(t)
}
```

| Function | |
|---|---|
| `send_requests(mut c, requests) -> [Result<Response, str>]` | sends all of them at once, as far as the server allows, and gives the answers in the same order. An `Err` is about one request; if the connection fails, all without an answer have it, and a new connection is needed |
| `http2_over(stream, host) -> Http2` | over a connection to a server that is known to understand HTTP/2, such as one of your own behind a proxy. For all others there is `connect_http2` in `std/https` |
| `serve_http(mut s, most, answer)` | like `serve_connection`, for clients of either kind: HTTP/2 if they begin with that, else HTTP/1.1. Encrypted, call `offer_http2(mut identity)` once and `encrypt` first |
| `serve_http2(mut s, most, answer)` | only HTTP/2 |

- One connection takes up to 100 requests at a time and calls `answer` for one after the
  other. A slow `answer` keeps the others on this connection waiting.
- Bodies are in memory whole. For big ones use `serve_pieces` and `fetch_pieces`, which are
  HTTP/1.1.
- Names of headers arrive in small letters; `header` finds them either way.
- Answers are not compressed by themselves here; `zipped` works as in `std/http`.
- Whoever sends thousands of frames that lead nowhere, begins requests only to give them
  up, or takes an answer too slowly loses the connection.

### `import "std/cookies"`

Keeps the cookies that servers hand out and sends them back to those they are for, by the
rules of browsers: host, path, `Secure`, `Max-Age` and `Expires`.

```claudium
import "std/cookies"

fn main() {
    var c = new_cookies()
    keep_cookies(mut c, "https://shop.example.com/cart", [("Set-Cookie", "id=7; Path=/; Secure")])
    print(cookies_for(c, "https://shop.example.com/pay"))
    //> id=7
    print(len(cookies_for(c, "https://example.org/")))
    //> 0
}
```

| Function | |
|---|---|
| `request_with(mut c, method, url, headers, body, seconds, ask)` | a request with the right cookies, which keeps those that come back, also on the way through redirects. `ask` is `request_url`, or `request_safe` from `std/https` |
| `keep_cookies(mut c, url, headers)` | takes them out of the headers of an answer from `url` |
| `cookies_for(c, url) -> str` | what to send there as the header `Cookie`; empty if there is nothing |

A jar is only in memory; `c.all` has the cookies if you want to store them. There is no
list of endings under which strangers have names, such as `co.uk`, so a server at
`a.co.uk` could set a cookie for all of them.

### `import "std/crypto"`

| Function | |
|---|---|
| `secret_bytes(n) -> str` | bytes nobody can guess, for keys and tokens |
| `secret_below(n) -> i64` | the same as a number, from 0 up to but not including `n` |
| `same_secret(a, b) -> bool` | compares without giving away by its speed how much is right |
| `sha256(data) -> str` | 32 bytes |
| `new_sha256()`, `hash_more(mut h, data)`, `hash_end(h) -> str` | the same for data in pieces |
| `hex(bytes) -> str`, `from_hex(text) -> Option<str>` | |

SHA-256 is too fast for storing passwords: whoever steals the list can try billions.
Use a library made for passwords, such as `libsodium`.

### `import "std/time"`

`now() -> f64` in seconds, only good for differences; `unix_time() -> f64`;
`sleep(seconds)`.

### `import "std/date"`

A moment is a number of seconds since the start of 1970 in UTC, as an `i64`. The
present one is `unix_time() as i64`. A `Date` has `year`, `month`, `day`, `hour`,
`minute` and `second`.

```claudium
import "std/date"

fn main() {
    let t = unwrap(parse_moment("2026-12-26T09:50:00+01:00"))
    print("{t} {moment_text(t)}")
    //> 1798275000 2026-12-26T08:50:00Z
    var d = date_of(t)
    d.day += 30
    print("{date_text(date_of(moment_of(d)))} {weekday(d)}")
    //> 2027-01-25 1
}
```

| Function | |
|---|---|
| `date_of(moment) -> Date`, `moment_of(date) -> i64` | in UTC; `moment_of` allows day 32 or month 0 |
| `local_date(moment) -> Date` | on the clocks here |
| `local_offset(moment) -> i64` | how many seconds those are ahead of UTC |
| `zone_offset(zone, moment) -> Option<i64>` | the same for a zone such as `"Asia/Tokyo"` |
| `weekday(date)` | 1 for Monday to 7 for Sunday |
| `days_in_month(year, month)` | |
| `moment_text(moment)`, `date_text(date)`, `time_text(date)` | `2026-12-26T08:50:00Z` or one half of it |
| `parse_moment(text) -> Option<i64>` | the same forms, with any offset; UTC if there is none |

### `import "std/json"`

```claudium
import "std/json"

fn main() {
    let j = unwrap(parse_json("[\{\"name\": \"Ada\", \"age\": 36\}]"))
    if field(item(j, 0), "name") is Text(name) { print(name) }
    //> Ada
    print(to_json(Object([("ok", Bool(true)), ("list", List([Int(1), Num(2.5)]))])))
    //> {"ok":true,"list":[1,2.5]}
}
```

`Json` is an enum: `Null`, `Bool(bool)`, `Int(i64)`, `Num(f64)`, `Text(str)`,
`List([Json])` and `Object([(str, Json)])`.

| Function | |
|---|---|
| `parse_json(text) -> Result<Json, str>` | the error says in which line and column |
| `to_json(j)`, `to_json_lines(j)` | on one line, or indented |
| `field(j, name) -> Json`, `item(j, i) -> Json` | a copy; `Null` if it is not there |

To go through large documents without copies, use `match` on the lists.

### `import "std/csv"`

`parse_csv(text) -> Result<[[str]], str>` gives rows of fields, `parse_table(text, ';')`
does the same with another separator, and `to_csv(rows)` writes them.

### `import "std/regex"`

```claudium
import "std/regex"

fn main() {
    let r = unwrap(regex("(\\w+)@(\\w+)\\.org"))
    let m = unwrap(find_match(r, "write to ada@example.org", 0))
    print("{m.start} {group(m, 1)} {group(m, 2)}")
    //> 9 ada example
    print(replace_matches(r, "ada@example.org", fn(m) { "{group(m, 1)} at {group(m, 2)}" }))
    //> ada at example
}
```

| Function | |
|---|---|
| `regex(pattern) -> Result<Regex, str>` | make it once, use it often |
| `is_match(r, text) -> bool` | anywhere in the text; the fastest one |
| `find_match(r, text, from) -> Option<Match>` | the first from byte `from` on |
| `all_matches(r, text) -> [Match]` | from left to right, without overlaps |
| `replace_matches(r, text, f) -> str` | `f(Match) -> str` |
| `group(m, k) -> str` | the text of group `k`; 0 is all of it. `m.groups[k]` is an `Option` |

Patterns have `. [a-z] [^a-z] \d \w \s \D \W \S ^ $ \b \B ( ) (?: ) |` and
`* + ? {2} {2,} {2,5}`, which take as much as possible, or as little with a `?` behind. In
front, `(?i)` ignores capital letters (A to Z), `(?m)` lets `^` and `$` match at every line, and
`(?s)` lets `.` match line breaks. They work on characters, not bytes; `\d`, `\w`, `\s` and
`\b` know only ASCII. In a string, write each `\` twice and `{` as `\{`.

The time grows with the length of the text times that of the pattern and never explodes, also
for all matches together, so both can come from strangers. For that, `\1`, `(?=` and `(?<` do
not exist. A loop of your own around `find_match` has no such promise: with a pattern such as
`a[^b]*b|a`, each search may look at the whole rest of the text.

`regex` does most of the work: it takes some 10 to 600 microseconds and makes a table with
which most searches need one step per byte. So keep the result, in a constant if the pattern
is known: `const NUMBER: Regex = unwrap(regex("\\d+"))`. Patterns that contain a fixed text, as
`\w+@\w+\.com` does, are faster still. Several threads can use one `Regex`.

### `import "std/unicode"`

Strings are bytes; these see characters. A character is a number, its code point.

| Function | |
|---|---|
| `chars(s) -> [i64]`, `text_of(chars) -> str` | |
| `char_count(s)` | |
| `push_char(mut s, c)` | |
| `is_utf8(s)` | bytes that are not valid count as character U+FFFD elsewhere |
| `upper_text(s)`, `lower_text(s)` | in any script |
| `is_letter(c)` | |

What looks like one character can be several, such as a letter and an accent, or
many emoji. These functions do not group them.

### `import "std/thread"`

Threads cannot race for the same memory: a closure given to a thread owns what it
uses, and changing something together only works through `Shared`.

```claudium
import "std/thread"

fn main() {
    let t = spawn(fn() { 6 * 7 })
    let squares = par_map([1, 2, 3], fn(x) { x * x })
    print("{wait(t)} {squares}")
    //> 42 [1, 4, 9]
}
```

| Function | |
|---|---|
| `spawn(work) -> Thread<T>` | runs `work`, a `fn() -> T`, on a new thread |
| `wait(thread) -> T` | waits for it to end and gives its result |
| `is_done(thread) -> bool` | |
| `cores() -> i64` | how many CPU cores the program may use |
| `cpu_score() -> i64` | how good this computer is at working on several cores, see below |
| `par_sort_by(mut xs, before)` | `sort_by` on several cores, if the list is long enough |
| `par_map(xs, f) -> [R]` | `f(x)` for every item, on all cores, results in order |
| `par_each(mut xs, f)` | `f(mut x)` for every item, on all cores |

#### Several cores

`sort` uses several cores for long lists, on its own and without this import, if the
computer is good enough. It judges that by a score: 10 points for each core that keeps its
full speed while all others work too. A processor whose 4 cores share parts in pairs may
get 30 to 35. The program measures it once, in about 0.5 ms, when it first sorts at least
150,000 numbers or 18,750 texts. Then it estimates the time both ways, and takes several
cores if that saves a fifth. With 21 points or less it stays on one core.

Meanwhile a second list of the same size has to fit into memory. To decide yourself, set
the score in the environment: `CLAUDIUM_CPU_SCORE=10` means one core.

Your own `<` might change something, so `sort` and `sort_by` call it from one core only.
`par_sort_by` calls `before` from several threads at once and takes only functions for
which that is safe, as `par_map` does.

A `Shared<T>` is one value with several owners. `copy` makes another owner, not
another value.

| Function | |
|---|---|
| `share(value) -> Shared<T>` | |
| `with(shared, f) -> R` | calls `f(mut value)` while all others wait, and gives its result |
| `value_of(shared) -> T` | a copy of the value |

A `Channel<T>` passes values between threads, first in, first out. `copy` makes
another end of the same channel. It has no size limit.

| Function | |
|---|---|
| `channel() -> Channel<T>` | |
| `send(channel, value) -> bool` | false if the channel is closed |
| `receive(channel) -> Option<T>` | waits for a value; `None` once the channel is closed and empty |
| `try_receive(channel) -> Option<T>` | does not wait |
| `close(channel)` | nothing more can be sent |

- When `main` ends, the program ends, even if threads are still running.
- A panic in any thread ends the whole program.
- Using a `Shared` value inside `with` on that same value panics. Two threads that
  each hold one value and want the other's wait forever; take them in the same order.
- A thread has 8 MB of stack.
- Lines from `print` are never mixed with each other. `write` calls can be.
- C functions called from several threads must allow that; Claudium cannot check it.

### `import "std/tasks"`

Thousands of connections on one thread. Tasks take turns: one runs until it has to
wait, so nothing changes under its hands in between. On Linux, Windows and macOS.

| Function | |
|---|---|
| `run_tasks(first)` | runs `first`, a `fn()`, as a task; returns when it and all others have ended |
| `start(work)` | starts another task; it owns what it uses, like a thread |
| `start_with(thing, work)` | the same with something to change: `work` is a `fn(mut T)` |
| `pause()` | lets the others go on for a moment |

- These let the others go on while they wait: everything on connections from "std/net"
  and "std/tls", `accept`, `connect`, `receive_from`, `sleep`, `receive`, `with`,
  `value_of` and `wait`. Limits in seconds work as always.
- These keep everyone waiting: files, standard input, and running other programs.
- A task has 192 KB of stack. Running out of it ends the program, as everywhere.
- Each thread can have its own `run_tasks`. Channels and `Shared` values work between
  tasks, between threads, and between both.
- On Linux, `run_tasks` raises the number of files the program may have open as far as
  the system allows.

## C libraries

```claudium
extern "c" {
    fn getenv(name: str) -> ptr
    fn atoi(text: ptr) -> i32
}
fn main() {
    let p = getenv("CLAUDIUM_NOT_SET")
    if p == null { print("not set") }
    //> not set
}
```

| In Claudium | In C |
|---|---|
| numbers, `bool`, `ptr` | the matching type |
| `s: str` | `const char *`, with a zero byte added at the end |
| `x: [T]` | `const T *` to the first item |
| `x: S` for a struct or array | `const S *` |
| `mut x: T` | `T *`; the function may change it |
| `f: fn(...)` | a function pointer: a function's name, a closure that uses nothing around it, or `null` |
| `move x: S` | `S`, a struct by value |
| `...` at the end | the same: any further arguments |

A C function can return a number, a bool, a `ptr`, a struct or nothing. Structs are
laid out as in C. The library is found by its name, or by its path from the source
file if the name contains a `/`: `extern "./libphysics.so"`. The program looks for such a
file where it was when it was built, and then in its own folder, so you can give both to
somebody together.

```claudium
struct Division { quotient: i32, rest: i32 }
extern "c" {
    fn div(a: i32, b: i32) -> Division
    fn snprintf(out: ptr, size: u64, format: str, ...) -> i32
}
fn main() {
    print(div(17, 5))
    //> Division { quotient: 3, rest: 2 }
    print(snprintf(null, 0, "%d of %.2f", 3, 1.5))
    //> 9
}
```

**Unions** are for C code that uses them. All fields share the same memory. Setting
one is `Number { real: 1.5 }`; reading one needs [`unsafe`](#unsafe-code).

```claudium
union Number { whole: u32, real: f32 }

fn main() {
    let n = Number { real: 1.0 }
    print("{unsafe { n.whole }:x}")
    //> 3f800000
}
```

**Functions that C calls.** Their parameters follow the table too, so a struct
parameter is a pointer in C. They cannot take or return strings and lists. To put one
in a struct field of type `ptr`, use `address(name)`.

```claudium
extern "c" {
    fn qsort(mut items: [i32; 4], count: u64, size: u64, order: fn(Item, Item) -> i32)
}
struct Item { value: i32 }
fn main() {
    var xs: [i32; 4] = [3, 9, 1, 7]
    qsort(mut xs, 4, 4, fn(a, b) { a.value - b.value })
    print(xs)
    //> [1, 3, 7, 9]
}
```

C may call them on any thread, also on one that a library started itself, as some
audio libraries do.

**Structs that contain pointers.** Many libraries want a struct that points at
another one. `address(x)` gives the `ptr` to put in it:

```claudium
struct Part { base: ptr, size: u64 }
extern "c" {
    fn writev(file: i32, parts: [Part], count: i32) -> i64
}
fn main() {
    let a = "two "
    let b = "parts\n"
    let parts = [Part { base: address(a), size: 4 }, Part { base: address(b), size: 6 }]
    _ = writev(1, parts, 2)
    //> two parts
}
```

The address is only good while the variable exists and is not moved. For a list or
string, adding to it can also move it. Claudium cannot check what C does with an
address, and never reads through one itself. A string that C will look at needs its
own `\0` at the end here.

The library must be installed as `lib<name>.so` in `/usr/lib` or another usual
folder. Everyday builds need no linker for this.

**Nothing checks these declarations.** A wrong one can corrupt memory.

## Unsafe code

Inside `unsafe { ... }` you can use memory by address and write assembly code.
**Nothing checks that you are right**: a mistake can corrupt memory far from where it
is made. Everything else stays checked, and a closure needs an `unsafe` of its own.

```claudium
fn main() {
    let sum = unsafe {
        let p = allocate(24)
        for i in 0..3 { poke(p + i * 8, i * 10) }
        let total = sum(view::<i64>(p, 3)) + peek::<i64>(p + 16)
        free(p, 24)
        total
    }
    print(sum)
    //> 50
    let (whole, rest) = unsafe { asm("div rbx", rax = 100, rdx = 0, rbx = 7) -> (rax, rdx) }
    print("{whole} {rest}")
    //> 14 2
}
```

| Function | |
|---|---|
| `peek::<T>(p) -> T`, `poke(p, x)` | reads or writes a value. Numbers are read and written exactly as often and in the order the code says, as devices need it |
| `view::<T>(p, n)` | `n` items from `p` on, to use like a slice |
| `copy_bytes(to, from, n)` | the two may overlap |
| `allocate(bytes) -> ptr`, `free(p, bytes)` | from the memory all values come from |
| `zeroed::<T>() -> T` | all bytes 0 |
| `syscall(number, ...) -> i64` | asks Linux; up to 6 arguments |

These work on types that own no memory. An address is a `ptr`: `p + n` and `p - n`
move it by bytes, `p - q` gives the distance, and `as i64` and `as ptr` convert it.
`address(x)` tells where something is.

**`asm("code", register = value, ...) -> (register, ...)`** runs x86-64 assembly code
in Intel's notation. It gives an `i64` for each register after the arrow, an `f64`
for `xmm0` to `xmm15`, or nothing. For ARM64 systems it is ARM64 assembly code, with
`x0` to `x28` (except `x16` and `x18`) and `d0` to `d31`. The code may change all registers but must leave the stack pointer as it found it. Labels are numbers, `1:` and `jnz 1b`. It costs a
function call. Building needs clang.

## Libraries for others

`claudium build --lib stats.cld` makes `libstats.so` and `libstats.h` out of the
functions marked `export`. C, Python and everything else that can load C libraries
can use them. This needs clang and lld; add `--release` for full speed.

```claudium
export fn average(xs: [f64]) -> f64 { sum(xs) / len(xs) as f64 }
export fn greet(name: str) -> str { "hello {name}" }
```

```python
import ctypes
lib = ctypes.CDLL("./libstats.so")
lib.average.restype = ctypes.c_double
lib.greet.restype = ctypes.c_char_p
numbers = (ctypes.c_double * 3)(1, 2, 6)
print(lib.average(numbers, ctypes.c_int64(3)), lib.greet(b"you"))
```

| In Claudium | In C |
|---|---|
| numbers, `bool`, `ptr`, enums without data | the matching type |
| `s: str` | `const char *` |
| `xs: [T]` | `const T *xs, int64_t xs_len` |
| `x: S`, `mut x: S` for a struct or array | `const S *`, `S *` |
| returns `str` | `const char *`, good until the same thread gets the next one |

Any thread may call them. A panic ends the whole program with exit code 101.

## Without an operating system

`claudium build --bare kernel.cld` makes `kernel.o`, with the functions marked
`export`. Nothing in it needs an operating system or a C library. Where the library
would ask Linux for something, it calls this function, which you write:

```
export fn claudium_system(call: i64, a: i64, b: i64, c: i64, d: i64, e: i64, f: i64) -> i64
```

`call` is a Linux system call number. Three are enough for lists, strings and
`print`: 1 writes `c` bytes from address `b`, 9 gives `b` bytes of new zeroed memory,
231 ends everything and must not return. Return -38 for others.

Start code must provide a stack, allow floating point instructions (SSE up to 4.2),
and fill the uninitialized data with zeros. `examples/kernel` is a complete kernel
that boots in QEMU. The code runs on one CPU core, below the first 2 GB of addresses.

## Other systems

`claudium build --target NAME program.cld` makes a program for another system, with
`clang` and `lld`. Add `--release` to optimize it. Such programs run on any computer
of that kind, so `--portable` changes nothing. Without `--target`, programs are for the
system the compiler runs on; `linux-x64` is there for the others.

| | `linux-arm64` | `windows` | `macos-arm64`, `macos-x64` | `wasm` |
|---|---|---|---|---|
| Makes | `program` | `program.exe` | `program` | `program.wasm` |
| Runs on | any 64-bit ARM | Windows 10 and later, x86-64 | macOS 11 and later, Apple or Intel | anything with WASI preview 1 and SIMD, such as Node |
| Threads, tasks | yes | yes | yes | no |
| Network, other programs | yes | yes | yes | no |
| `extern` | yes | yes | yes, see below | yes, see below |
| `asm` | ARM64 | x86-64 | that of the processor | no |
| `std/tls` | yes | yes | yes | no |
| `syscall` | with the numbers of ARM64 | no | no | no |

Importing a library file that cannot work there is an error.

**Windows.** `extern "user32"` uses functions of `user32.dll`; `"c"` and `"m"` mean
`msvcrt.dll`. `std/tls` needs the DLLs of OpenSSL 3 next to the program or in `PATH`, and
trusts the certificates Windows trusts. Paths may be written with `/`.
Permissions in `file_info` only tell files that cannot be changed. An open file cannot
always be removed. Programs are looked for in the folders of `PATH` only, and `.exe`
may be left out; `.bat` and `.cmd` files are refused, because Windows takes their
arguments apart in ways nobody can make safe.

**macOS.** `extern "z"` means a library of the system, `"Cocoa.framework"` a framework, and
`"./libown.dylib"` a file next to the program. `std/tls` needs `openssl@3` from Homebrew.
Programs for Apple's processors get the signature those insist on, but not
one from Apple: a program that came through a browser has to be allowed first, with
`xattr -d com.apple.quarantine program`.

**WebAssembly.** A program sees only the folders its host opens for it. Functions
from the host are declared with the name of their module, and functions marked
`export` can be called from outside, also after `main` has ended:

```
extern "env" { fn show(x: i32) }
export fn add(a: i64, b: i64) -> i64 { a + b }
fn main() { show(42) }
```

`i64` is a `BigInt` in JavaScript, and an address needs `Number`.

## Words with a meaning

`as` `break` `const` `continue` `else` `enum` `extern` `false` `fn` `for` `if`
`import` `in` `let` `match` `move` `mut` `return` `soa` `struct` `test` `true`
`var` `while`

`par` has a meaning before `fn`, `is` after a value, `by` after a range, `box` and
`any` before a type, `interface`, `impl`, `union`, `export` and `bench` outside functions, `self` and `Self`
in interfaces, `unsafe` before `{`, `asm` before `("`, and `drop` and `copy` inside a struct. Elsewhere they are ordinary names.
