//! Release backend: IR to LLVM's text format, for clang to optimize.
//!
//! Registers assigned once become LLVM values; the rest become stack variables,
//! which LLVM turns back into values itself. The IR does not tell addresses from
//! integers, but LLVM optimizes far better when it can, so registers used as
//! addresses are found here and given pointer type.
use crate::ast::Pos;
use crate::ir::*;
use crate::x64::Target;
use std::collections::HashMap;
use std::fmt::Write;

fn ty(t: T) -> &'static str {
    match t {
        T::I8 => "i8",
        T::I16 => "i16",
        T::I32 => "i32",
        T::I64 => "i64",
        T::F32 => "float",
        T::F64 => "double",
    }
}

fn bin_name(op: Op) -> &'static str {
    match op {
        Op::Add => "add",
        Op::Sub => "sub",
        Op::Mul => "mul",
        Op::SDiv => "sdiv",
        Op::UDiv => "udiv",
        Op::SRem => "srem",
        Op::URem => "urem",
        Op::And => "and",
        Op::Or => "or",
        Op::Xor => "xor",
        Op::Shl => "shl",
        Op::LShr => "lshr",
        Op::AShr => "ashr",
        Op::Pick | Op::MulHi | Op::Low0 | Op::High0 => unreachable!(),
    }
}
fn fbin_name(op: FOp) -> &'static str {
    match op {
        FOp::Add => "fadd",
        FOp::Sub => "fsub",
        FOp::Mul => "fmul",
        FOp::Div => "fdiv",
    }
}
fn fun_name(op: FUn) -> &'static str {
    match op {
        FUn::Neg => "fneg",
        FUn::Abs => "fabs",
        FUn::Sqrt => "sqrt",
        FUn::Floor => "floor",
        FUn::Ceil => "ceil",
        FUn::Trunc => "trunc",
    }
}
fn cc_name(c: Cc) -> String {
    format!("{c:?}").to_lowercase()
}
fn fcc_name(c: Cc) -> &'static str {
    match c {
        Cc::Eq => "oeq",
        Cc::Ne => "une",
        Cc::Slt => "olt",
        Cc::Sle => "ole",
        Cc::Sgt => "ogt",
        Cc::Sge => "oge",
        Cc::Ult | Cc::Ule | Cc::Ugt | Cc::Uge => unreachable!("decimals have a sign"),
    }
}

/// What a C function returns, as LLVM writes it.
fn c_ret(e: &ExtFn) -> String {
    match (&e.parts[..], e.ret) {
        ([], None) => "void".into(),
        ([], Some(t)) => ty(t).into(),
        ([a], _) => ty(a.0).into(),
        (all, _) => format!("{{ {} }}", all.iter().map(|p| ty(p.0)).collect::<Vec<_>>().join(", ")),
    }
}
/// How LLVM writes parameter `i` of a C function.
fn c_param(e: &ExtFn, i: usize) -> String {
    match e.params[i] {
        Pass::T(_) if i == 0 && e.fills > 0 => format!("ptr sret([{} x i8]) align 8", e.fills),
        Pass::T(t) => format!("{}{}", ty(t), if matches!(t, T::I8 | T::I16) { " zeroext" } else { "" }),
        Pass::Signed(t) => format!("{} signext", ty(t)),
        Pass::Bytes(n) => format!("ptr byval([{n} x i8]) align 8"),
        Pass::Group(t, n) => format!("[{n} x {}]", ty(t)),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Known {
    /// A constant other than zero.
    Not0,
    /// Worked out or read from memory.
    Made,
    Param,
    Unknown,
}

struct Lx<'a> {
    o: String,
    m: &'a Module,
    f: &'a Func,
    /// Assigned more than once.
    var: Vec<bool>,
    ptr: Vec<bool>,
    /// What a division may start from without LLVM knowing it for zero, see `dividend`.
    known: Vec<Known>,
    /// Whether the current block is in a loop.
    deep: bool,
    /// The one-bit form of a comparison's result.
    flag: Vec<String>,
    n: u32,
    values: &'a Values,
    /// Descriptions for debuggers, and the current function's number in there.
    notes: Vec<String>,
    scope: Option<usize>,
    /// The number of the first of `Module::shapes` in there.
    shapes: usize,
    /// The texts used by a part that is the same in all programs, which brings its own.
    texts: Option<Vec<u32>>,
}

macro_rules! w { ($s:expr, $($a:tt)*) => {{ let _ = writeln!($s.o, $($a)*); }} }

/// Library functions worth sharing instead of copying into every caller.
const SHARED: &[&str] = &[
    "__alloc_slow", "__free_slow", "__more", "__concat", "__push_raw", "__print", "__print_int",
    "__fmt_int", "__fmt_uint", "__fmt_f64", "__fmt_f32", "__put_digits", "__odd_float", "__order", "__new_entry", "__new_item",
    "__find_far", "__place_far", "__uncount", "__slot_of", "__more_slots", "__count_block",
];
/// Library functions that loops call for each step and that are a little too big for LLVM to
/// merge them into every caller by itself. Every part of a program gets a copy, or it would be
/// luck which loops are fast.
const HOT: &[&str] = &[
    "entry", "add", "get", "get_or", "set", "has_key", "has_item", "__find", "__find_place", "__add_key", "__place", "__drop_key", "__swap_out",
    "delete", "take_out", "__rise", "push", "push_byte", "parse_int",
];
/// Library functions that rarely run. They take the everyday backend's machine
/// code, so LLVM does not spend time on them in every single build.
const RARE: &[&str] = &[
    "__start", "__write_all", "flush", "__eprint", "exit", "__panic", "__panic_index", "__panic_slice", "__map_pages",
    "__bump", "__alloc_slow", "__free_slow", "__realloc", "__too_long", "__grow_str", "__count", "__leaks", "__fmt_quoted",
    "__fmt_bool", "__error", "__crashed", "__crash_stack", "__ask_tight", "__cannot_write", "__fmt_huge", "__flush_if_free", "__map_big", "__unmap_big",
    // As it is, this keeps up with Rust, and costs LLVM 60 ms.
    "__shortest", "__times", "__power_of_five", "__high",
    "__mostly_in_order",
    "__show_calls", "__crew_sort", "__cpu_score", "__said_score", "__together", "__trial", "__cores", "__crew_thread",
];
/// What a loop calls now and then at most. LLVM keeps these calls out of the way of the rest,
/// and they save all registers but those of decimals themselves (`preserve_mostcc`). So a loop
/// can keep its values in registers, and a small function need not save any for such a call.
/// Saving them takes about 16 instructions, too much for `__grow`, which new lists need as well.
const SELDOM: &[&str] = &["__widen", "__find_far", "__place_far", "__uncount", "__slot_of", "__more_slots"];
/// Always copied into callers: worth it for the time it saves, but over LLVM's limit.
const COPIED: &[&str] = &["__ln", "__exp"];
/// What programs without an operating system call instead of one.
pub const SYSTEM: &str = "claudium_system";
/// Bigger functions are not copied into other parts of the program.
const SMALL: usize = 25;
/// The same for those that a loop calls: about as much as LLVM merges into a caller. Without
/// it, which part a function lands in would decide how fast a loop is.
const SMALL_IN_LOOP: usize = 50;
/// The same for functions used as values, which calls guess, see `values`.
const SMALL_VALUE: usize = 40;
/// Splitting programs below this many instructions gains nothing.
const PART: usize = 700;

fn quoted(s: &str) -> String {
    s.replace('\\', "\\5C").replace('"', "\\22")
}
pub fn base(f: &Func) -> &str {
    f.name.split('.').next().unwrap()
}
pub fn rare(f: &Func) -> bool {
    listed(f, RARE)
}
fn listed(f: &Func, list: &[&str]) -> bool {
    f.lib && list.contains(&base(f))
}
/// Whether calls of this function leave the registers of whole numbers alone. WebAssembly
/// has none, and the everyday backend's code saves fewer.
fn saves(m: &Module, f: &Func) -> bool {
    listed(f, SELDOM) && !rare(f) && m.os != Os::Wasm
}
pub fn size(f: &Func) -> usize {
    f.order.iter().map(|b| f.blocks[*b as usize].ins.len() + 1).sum()
}
pub fn callees(f: &Func) -> impl Iterator<Item = (u32, bool)> + '_ {
    f.order.iter().map(|b| &f.blocks[*b as usize]).flat_map(|b| {
        b.ins.iter().filter_map(|i| match i {
            I::Call(_, c, _) => Some((*c, b.depth > 0)),
            // May be called any number of times.
            I::FnAddr(_, c) => Some((*c, true)),
            _ => None,
        })
    })
}

/// Small functions used as values, by their parameters, whether these are addresses, and
/// their result. Where only one or two fit a call through an address, it is compared with
/// them, so that LLVM can merge them into the caller.
type Values = HashMap<(Vec<(T, bool)>, Option<T>), Vec<u32>>;
fn values(m: &Module) -> Values {
    let mut taken = vec![false; m.funcs.len()];
    let ins = m.funcs.iter().flat_map(|f| f.order.iter().flat_map(|b| &f.blocks[*b as usize].ins));
    ins.for_each(|i| if let I::FnAddr(_, f) = i { taken[*f as usize] = true });
    let mut out = Values::new();
    for (i, f) in m.funcs.iter().enumerate().filter(|(i, f)| taken[*i] && matches!(base(f), "closure" | "as_value")) {
        let params = f.params.iter().map(|(p, a)| (f.vt[*p as usize], *a != PAttr::Plain)).collect();
        out.entry((params, f.ret)).or_default().push(i as u32);
    }
    out.retain(|_, all| all.len() <= 2);
    out.values_mut().for_each(|all| all.retain(|f| size(&m.funcs[*f as usize]) <= SMALL_VALUE));
    out
}
fn guesses<'a>(v: &'a Values, args: &[(O, T, bool)], ret: Option<T>) -> &'a [u32] {
    v.get(&(args.iter().map(|a| (a.1, a.2)).collect(), ret)).map_or(&[], |all| all)
}

fn in_data(m: &Module) -> impl Iterator<Item = u32> + '_ {
    m.relocs.iter().filter_map(|r| if let Rel::Fn(f) = r.1 { Some(f) } else { None })
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    /// Machine code from the everyday backend.
    Ready,
    Never,
    Free,
}

/// How every text from here begins.
pub const MARK: &str = "target triple = ";

/// The program as texts that can be optimized side by side: up to `parts` with what is its own,
/// and as many for each big piece of the library, see `apart`, for which the flag is set. Copies of more
/// than `past_cache` bytes do not go through the cache of the CPU; None is for CPUs that
/// may not have AVX2.
pub fn emit(m: &mut Module, parts: usize, past_cache: Option<u64>) -> Vec<(String, bool)> {
    let n = m.funcs.len();
    let ready = m.kind == Kind::Program && m.os == Os::Linux;
    let ready = |f: &Func| {
        let calls_c = || f.blocks.iter().any(|b| b.ins.iter().any(|i| matches!(i, I::Ext(..))));
        ready && listed(f, RARE) && !calls_c() && crate::x64::can_compile(f)
    };
    let pieces = crate::apart::pieces(m, ready);
    let m = &*m;
    let mut how: Vec<How> = m.funcs.iter().map(|f| {
        if ready(f) {
            How::Ready
        } else if listed(f, SHARED) || listed(f, RARE) {
            How::Never
        } else {
            How::Free
        }
    }).collect();
    // What runs only once gains nothing from being merged into its caller, and
    // merging everything into `main` makes it slow to optimize.
    let mut sites = vec![0; n];
    m.funcs.iter().flat_map(callees).for_each(|(c, _)| sites[c as usize] += 1);
    // Whatever the data points to can be called from anywhere.
    in_data(m).for_each(|f| sites[f as usize] += 2);
    let mut once = if m.kind == Kind::Program { vec![m.main] } else { vec![] };
    // How often the program calls a piece must not change what is in the piece.
    for f in pieces.iter().map(|p| p[0]) {
        once.push(f);
        sites[f as usize] = 2;
        if size(&m.funcs[f as usize]) > SMALL_IN_LOOP {
            how[f as usize] = How::Never;
        }
    }
    while let Some(f) = once.pop() {
        for (c, in_loop) in callees(&m.funcs[f as usize]) {
            if !in_loop && sites[c as usize] == 1 {
                once.push(c);
                if how[c as usize] == How::Free && size(&m.funcs[c as usize]) > 40 {
                    how[c as usize] = How::Never;
                }
            }
        }
    }
    let ready: Vec<u32> = (0..n as u32).filter(|f| how[*f as usize] == How::Ready).collect();
    let mut elsewhere = vec![false; n];
    pieces.iter().flatten().for_each(|f| elsewhere[*f as usize] = true);
    let rest: Vec<u32> = (0..n as u32).filter(|f| how[*f as usize] != How::Ready && !elsewhere[*f as usize]).collect();
    let mut own = share(m, &how, &rest, parts);
    if let Some(p) = own.iter().position(|o| o.contains(&m.main)) {
        // What starts the program is in the first part and calls `main` by name.
        own.swap(0, p);
    }
    let program = own.len();
    pieces.iter().for_each(|p| own.extend(share(m, &how, p, parts)));
    let (values, parts) = (values(m), own.len());
    let states: Vec<Vec<u8>> = own.iter().enumerate().map(|(i, own)| mentioned(m, &how, &values, if i == 0 { &ready } else { &[] }, own, parts, i >= program)).collect();
    // What only its own part knows, LLVM may change as it likes: leave it out once all calls
    // are merged, and pass what an address leads to instead of the address.
    let mut known = vec![0; n];
    states.iter().flatten().enumerate().for_each(|(i, s)| known[i % n] += (*s != 0) as u32);
    in_data(m).chain(ready.iter().flat_map(|f| callees(&m.funcs[*f as usize]).map(|c| c.0))).for_each(|f| known[f as usize] = 2);
    pieces.iter().for_each(|p| known[p[0] as usize] = 2);
    states.iter().enumerate().map(|(i, state)| {
        let apart = i >= program;
        (part(m, &how, &values, if i == 0 { &ready } else { &[] }, state, &known, i, parts, past_cache, apart), apart)
    }).collect()
}

/// Deals the functions `all` out to at most `parts` parts of about the same size. A function
/// and what it calls are best optimized together, most of all if the call is in a loop.
fn share(m: &Module, how: &[How], all: &[u32], parts: usize) -> Vec<Vec<u32>> {
    let mut sizes: Vec<usize> = m.funcs.iter().map(size).collect();
    let total: usize = all.iter().map(|f| sizes[*f as usize]).sum();
    let parts = (total / PART).clamp(1, parts);
    if parts == 1 {
        return vec![all.to_vec()];
    }
    // Where they are in `all`, which does not depend on the rest of the program.
    let mut rank = vec![usize::MAX; m.funcs.len()];
    all.iter().enumerate().for_each(|(i, f)| rank[*f as usize] = i);
    let mut calls = vec![];
    let mut sites = vec![0; m.funcs.len()];
    for f in all {
        for b in m.funcs[*f as usize].order.iter().map(|b| &m.funcs[*f as usize].blocks[*b as usize]) {
            for i in &b.ins {
                // Small ones are copied anyway.
                if let I::Call(_, c, _) = i {
                    if how[*c as usize] == How::Free && sizes[*c as usize] > SMALL && rank[*c as usize] != usize::MAX {
                        calls.push((b.depth, *f, *c));
                        sites[*c as usize] += 1;
                    }
                }
            }
        }
    }
    calls.sort_by_key(|(depth, f, c)| (u32::MAX - depth, sites[*c as usize], rank[*c as usize], rank[*f as usize]));
    let mut group: Vec<u32> = (0..m.funcs.len() as u32).collect();
    let find = |group: &[u32], mut f: u32| {
        while group[f as usize] != f {
            f = group[f as usize];
        }
        f
    };
    for (_, f, c) in calls {
        let (a, b) = (find(&group, f), find(&group, c));
        let both = sizes[a as usize] + sizes[b as usize];
        if a != b && both <= total / parts {
            let (first, other) = if rank[a as usize] < rank[b as usize] { (a, b) } else { (b, a) };
            group[other as usize] = first;
            sizes[first as usize] = both;
        }
    }
    let mut firsts: Vec<u32> = all.iter().copied().filter(|f| group[*f as usize] == *f).collect();
    firsts.sort_by_key(|f| (usize::MAX - sizes[*f as usize], rank[*f as usize]));
    let (mut full, mut place) = (vec![0; parts], vec![0; m.funcs.len()]);
    for f in firsts {
        let p = (0..parts).min_by_key(|p| full[*p]).unwrap();
        full[p] += sizes[f as usize];
        place[f as usize] = p;
    }
    let mut own = vec![vec![]; parts];
    all.iter().for_each(|f| own[place[find(&group, *f) as usize]].push(*f));
    own.retain(|o| !o.is_empty());
    own
}

/// What a part mentions: 1 for its own functions, given in full, 2 for small ones from other
/// parts, as copies for inlining, 3 for the rest, by name only.
fn mentioned(m: &Module, how: &[How], values: &Values, ready: &[u32], own: &[u32], parts: usize, apart: bool) -> Vec<u8> {
    let mut state = vec![0u8; m.funcs.len()];
    own.iter().for_each(|f| state[*f as usize] = 1);
    let mut work = [own, ready].concat();
    while let Some(f) = work.pop() {
        let f = &m.funcs[f as usize];
        let guessed = f.order.iter().flat_map(|b| &f.blocks[*b as usize].ins).flat_map(|i| match i {
            I::CallPtr(d, _, a) => guesses(values, a, d.map(|d| f.vt[d as usize])),
            _ => &[],
        });
        for (c, most) in callees(f).map(|(c, in_loop)| (c, if in_loop { SMALL_IN_LOOP } else { SMALL })).chain(guessed.map(|c| (*c, SMALL_VALUE))) {
            if matches!(state[c as usize], 0 | 3) {
                let copy = parts > 1 && how[c as usize] == How::Free && (size(&m.funcs[c as usize]) <= most || listed(&m.funcs[c as usize], COPIED) || listed(&m.funcs[c as usize], HOT));
                state[c as usize] = if copy { 2 } else { 3 };
                if copy {
                    work.push(c);
                }
            }
        }
    }
    // The data is in the parts of the program only.
    for f in in_data(m).filter(|_| !apart) {
        if state[f as usize] == 0 {
            state[f as usize] = 3;
        }
    }
    state
}

fn part(m: &Module, how: &[How], values: &Values, ready: &[u32], state: &[u8], known: &[u32], index: usize, parts: usize, past_cache: Option<u64>, apart: bool) -> String {
    // The functions in here, which for a piece of the library must not come in an order that
    // depends on the program.
    let mut all: Vec<usize> = (0..m.funcs.len()).filter(|f| state[*f] != 0).collect();
    if apart {
        all.sort_by_key(|f| &m.funcs[*f].name);
    }
    // And it says only what it uses of what the program has.
    let (mut asms, mut exts) = (vec![!apart; m.asms.len()], vec![!apart; m.exts.len()]);
    let mut switches = !apart && m.funcs.iter().any(|f| f.blocks.iter().any(|b| b.ins.iter().any(|i| matches!(i, I::Switch(..)))));
    for i in all.iter().filter(|f| apart && state[**f] != 3).flat_map(|f| &m.funcs[*f].blocks).flat_map(|b| &b.ins) {
        match i {
            I::Asm(n, _) => asms[*n as usize] = true,
            I::Switch(..) => switches = true,
            I::Ext(_, f, _) => m.exts.iter().zip(&mut exts).for_each(|(e, used)| *used |= e.name == m.exts[*f as usize].name),
            _ => {}
        }
    }
    let mut o = String::with_capacity(1 << 16);
    let first = index == 0;
    let _ = writeln!(o, "{MARK}\"{}\"", triple(m.os));
    if m.os.mac() {
        if first {
            o.push_str(START_C);
        }
        for f in HELPED.iter().filter(|f| !matches!(**f, "wcslen" | "strlen")) {
            let _ = match *f {
                "memset" => writeln!(o, "declare ptr @memset(ptr, i32, i64) nounwind"),
                "memcpy" | "memmove" => writeln!(o, "declare ptr @{f}(ptr, ptr, i64) nounwind"),
                _ => writeln!(o, "declare i32 @{f}(ptr, ptr, i64) nounwind"),
            };
        }
    } else if first && m.os != Os::Linux {
        if m.kind == Kind::Program {
            o.push_str(match m.os {
                Os::Arm64 if m.libs.is_empty() => START_ARM64,
                Os::Arm64 => START_ARM64_C,
                Os::Windows => START_WINDOWS,
                _ => START_WASM,
            });
            if m.os == Os::Arm64 && !m.libs.is_empty() {
                o.push_str(START_C);
            }
        }
        o.push_str(&helpers(m.os, None));
    } else if first {
        if m.libs.is_empty() {
            if m.kind == Kind::Program {
                o.push_str(START);
            }
            // Optimizing them would take longer than the rest of a small program.
            let ready = match past_cache {
                Some(n) => include_str!("memory_avx2.s").replace(PAST_CACHE_ASM, &n.min(i32::MAX as u64).to_string()),
                None => include_str!("memory_sse2.s").to_string(),
            };
            for l in ready.lines() {
                let _ = writeln!(o, "module asm \"{}\"", quoted(l));
            }
        } else if m.kind == Kind::Program {
            o.push_str(START_C);
        }
        machine_code(&mut o, m, ready);
    }
    // Assembly code is ready bytes, which take the same registers everywhere.
    if first {
        let (low, hide) = match m.os {
            Os::MacArm | Os::MacX64 => ("_", ".private_extern"),
            Os::Windows => ("", ""),
            _ => ("", ".hidden"),
        };
        for (i, a) in m.asms.iter().enumerate() {
            let bytes: Vec<String> = a.ready.iter().map(|b| b.to_string()).collect();
            let hide = if hide.is_empty() { String::new() } else { format!("module asm \"{hide} {low}cl.asm.{i}\"\n") };
            let _ = writeln!(o, "module asm \".text\"\nmodule asm \".p2align 4\"\nmodule asm \".globl {low}cl.asm.{i}\"\n{hide}module asm \"{low}cl.asm.{i}: .byte {}\"", bytes.join(","));
        }
    }
    let link = match (parts, first) {
        (1, _) => "internal",
        (_, true) => "hidden",
        _ => "available_externally hidden",
    };
    // Other threads reach the state too, through addresses LLVM cannot follow.
    let link_rt = if m.threads { "hidden" } else { "internal" };
    if apart {
        o.push_str("@cl.data = external hidden unnamed_addr constant [0 x i8], align 16\n");
    } else {
        data(&mut o, m, link);
    }
    let _ = match (parts, first) {
        (1, _) => writeln!(o, "@cl.rt = {link_rt} global [{RT_SIZE} x i8] zeroinitializer, align 16"),
        (_, true) => writeln!(o, "@cl.rt = hidden global [{RT_SIZE} x i8] zeroinitializer, align 16"),
        _ => writeln!(o, "@cl.rt = external hidden global [{RT_SIZE} x i8], align 16"),
    };
    if own_tls(m) {
        let model = if m.os.mac() { "thread_local" } else { "thread_local(initialexec)" };
        let _ = match (parts, first) {
            (1, _) => writeln!(o, "@cl.tls = internal {model} global ptr null"),
            (_, true) => writeln!(o, "@cl.tls = hidden {model} global ptr null"),
            _ => writeln!(o, "@cl.tls = external hidden {model} global ptr"),
        };
    }
    for i in (0..m.asms.len()).filter(|i| asms[*i]) {
        let _ = writeln!(o, "declare hidden {} void @cl.asm.{i}(ptr) nounwind", if m.os == Os::Windows { "x86_64_sysvcc" } else { "ccc" });
    }
    for (i, e) in m.exts.iter().enumerate() {
        if !exts[i] || m.exts[..i].iter().any(|x| x.name == e.name) {
            continue;
        }
        let mut ps: Vec<String> = (0..e.open.unwrap_or(e.params.len())).map(|i| c_param(e, i)).collect();
        if e.open.is_some() {
            ps.push("...".into());
        }
        let helped = m.os != Os::Linux && HELPED.contains(&e.name.as_str()) && !(m.os.mac() && matches!(e.name.as_str(), "strlen" | "wcslen"));
        // Declared in every part for macOS, elsewhere defined in the first one.
        if helped && (first || m.os.mac()) {
            continue;
        }
        let r = c_ret(e);
        let from = if m.os == Os::Wasm && !helped { format!(" \"wasm-import-module\"=\"{}\" \"wasm-import-name\"=\"{}\"", e.lib, e.name) } else { String::new() };
        let _ = writeln!(o, "declare {r} @{}({}) nounwind{from}", c_name(m, e), ps.join(", "));
    }
    // The program may define it itself, perhaps in another part.
    if m.kind == Kind::Bare && !m.funcs.iter().zip(state).any(|(f, s)| f.export && f.name == SYSTEM && *s != 0) {
        let _ = writeln!(o, "declare i64 @{SYSTEM}({}) nounwind", ["i64"; 7].join(", "));
    }
    let mut lx = Lx { o, m, f: &m.funcs[0], var: vec![], ptr: vec![], known: vec![], deep: false, flag: vec![], n: 0, values, notes: vec![], scope: None, shapes: 0, texts: apart.then(Vec::new) };
    if m.debug {
        lx.start_notes();
    }
    for i in all {
        let f = &m.funcs[i];
        let link = match (state[i], parts) {
            (1, 1) => "internal ",
            (1, _) if known[i] == 1 => "internal ",
            (1, _) => "hidden ",
            (2, _) => "available_externally hidden ",
            _ => "hidden ",
        };
        let link = if i as u32 == m.main || f.export { "" } else { link };
        let inline = if how[i] == How::Never {
            " noinline"
        } else if listed(f, COPIED) {
            " alwaysinline"
        } else if listed(f, HOT) {
            " inlinehint"
        } else {
            ""
        };
        lx.function(f, i as u32 == m.main, link, inline, state[i] != 3);
    }
    // Functions reached from machine code must survive under their own names.
    if first && parts == 1 {
        let mut used: Vec<String> = ready.iter().flat_map(|f| callees(&m.funcs[*f as usize])).filter(|c| how[c.0 as usize] != How::Ready).map(|c| format!("ptr @\"{}\"", m.funcs[c.0 as usize].name)).collect();
        used.push("ptr @cl.data".into());
        used.push("ptr @cl.rt".into());
        used.sort();
        used.dedup();
        let _ = writeln!(lx.o, "@llvm.compiler.used = appending global [{} x ptr] [{}], section \"llvm.metadata\"", used.len(), used.join(", "));
    }
    for (i, at) in lx.texts.take().unwrap_or_default().into_iter().enumerate() {
        let text = m.text(at).unwrap();
        w!(lx, "@cl.text.{i} = private unnamed_addr constant [{} x i8] c\"{}\", align 1", text.len(), escaped(text));
    }
    if switches {
        lx.o.push_str("declare void @cl_switch(ptr, ptr) nounwind\n");
        if first {
            lx.o.push_str(&switch(m.os));
        }
    }
    // Windows and WebAssembly look after the end of the stack by themselves.
    lx.o.push_str(&if matches!(m.os, Os::Windows | Os::Wasm) { TAIL.replace("\"probe-stack\"=\"inline-asm\"", "") } else { TAIL.to_string() });
    if m.os == Os::Wasm {
        lx.o.push_str("declare i32 @llvm.wasm.memory.grow.i32(i32, i32)\n");
    }
    for (i, n) in std::mem::take(&mut lx.notes).iter().enumerate() {
        w!(lx, "!{i} = {n}");
    }
    lx.o
}

fn escaped(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len());
    for b in bytes {
        if b.is_ascii_graphic() && !matches!(b, b'"' | b'\\') || *b == b' ' {
            s.push(*b as char);
        } else {
            let _ = write!(s, "\\{b:02X}");
        }
    }
    s
}
/// The read-only data: bytes, with addresses in between.
/// A place in the block Windows keeps for every thread. It is there for programs to
/// use, and nothing else we load does.
const TEB_SLOT: &str = "ptr addrspace(256) inttoptr (i64 40 to ptr addrspace(256))";
fn data(o: &mut String, m: &Module, link: &str) {
    let mut rels = m.relocs.clone();
    rels.sort_by_key(|r| r.0);
    let (mut types, mut vals) = (vec![], vec![]);
    let mut at = 0;
    let bytes = |from: usize, to: usize, types: &mut Vec<String>| {
        types.push(format!("[{} x i8]", to - from));
        format!("[{} x i8] c\"{}\"", to - from, escaped(&m.data[from..to]))
    };
    for (pos, r) in rels {
        vals.push(bytes(at, pos as usize, &mut types));
        // An address keeps its 8 bytes where it only needs 4.
        let pad = if m.os == Os::Wasm { ", [4 x i8] zeroinitializer" } else { "" };
        types.push(if m.os == Os::Wasm { "ptr, [4 x i8]" } else { "ptr" }.into());
        let v = match r {
            Rel::Fn(f) => format!("ptr @\"{}\"", m.funcs[f as usize].name),
            Rel::Data(d) => format!("ptr getelementptr (i8, ptr @cl.data, i64 {d})"),
        };
        vals.push(v + pad);
        at = pos as usize + 8;
    }
    vals.push(bytes(at, m.data.len(), &mut types));
    let _ = writeln!(o, "@cl.data = {link} unnamed_addr constant <{{ {} }}> <{{ {} }}>, align 16", types.join(", "), vals.join(", "));
}

/// Includes finished machine code as data, with names for what it refers to.
fn machine_code(o: &mut String, m: &Module, ready: &[u32]) {
    let mut c = crate::x64::compile_some(m, ready);
    // Its own copies of memcpy and friends are at a known distance.
    for &(p, t, imm) in &c.fix {
        if let Target::Help(h) = t {
            let d = c.help[h as usize] as i32 - (p as i32 + 4 + imm as i32);
            c.b[p as usize..p as usize + 4].copy_from_slice(&d.to_le_bytes());
        }
    }
    let mut names: Vec<(u32, String)> = ready.iter().zip(&c.fns).map(|(f, at)| (*at, m.funcs[*f as usize].name.clone())).collect();
    names.sort();
    let fixes: Vec<_> = c.fix.iter().filter(|f| !matches!(f.1, Target::Help(_))).collect();
    let mut cuts: Vec<u32> = names.iter().map(|n| n.0).chain(fixes.iter().flat_map(|f| [f.0, f.0 + 4])).chain([0, c.b.len() as u32]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    o.push_str("module asm \".p2align 4\"\n");
    for w in cuts.windows(2) {
        for (_, n) in names.iter().filter(|n| n.0 == w[0]) {
            let _ = writeln!(o, "module asm \".globl \\22{n}\\22\"\nmodule asm \".hidden \\22{n}\\22\"\nmodule asm \"\\22{n}\\22:\"");
        }
        if let Some((_, t, imm)) = fixes.iter().find(|f| f.0 == w[0]) {
            let to = match t {
                Target::Fn(f) => format!("\\22{}\\22", m.funcs[*f as usize].name),
                Target::Data(d) => format!("cl.data+{d}"),
                Target::Rt => "cl.rt".into(),
                _ => unreachable!("functions calling C are left to LLVM"),
            };
            let _ = writeln!(o, "module asm \".long {to}-.-{}\"", 4 + imm);
        } else {
            let bytes: Vec<String> = c.b[w[0] as usize..w[1] as usize].iter().map(|b| b.to_string()).collect();
            let _ = writeln!(o, "module asm \".byte {}\"", bytes.join(","));
        }
    }
}

// LLVM may turn loops into calls to memcmp, bcmp, strlen and wcslen, so without
// a C library those must exist here.
pub fn triple(os: Os) -> &'static str {
    match os {
        Os::Linux => "x86_64-pc-linux-gnu",
        Os::Arm64 => "aarch64-unknown-linux-gnu",
        Os::Windows => "x86_64-pc-windows-msvc",
        Os::Wasm => "wasm32-unknown-wasip1",
        Os::MacArm => "arm64-apple-macosx11.0.0",
        Os::MacX64 => "x86_64-apple-macosx11.0.0",
    }
}
/// What LLVM calls by itself. macOS always has it, elsewhere it is included.
pub const HELPED: [&str; 7] = ["memcpy", "memmove", "memset", "memcmp", "bcmp", "strlen", "wcslen"];
/// Whether the state of a thread is reached through a variable of its own, because the
/// usual place belongs to a C library.
fn own_tls(m: &Module) -> bool {
    m.kind == Kind::Library || m.os.mac() || m.os == Os::Arm64 && !m.libs.is_empty()
}
/// What a C function is really called.
pub fn c_name(m: &Module, e: &ExtFn) -> String {
    match e.name.as_str() {
        n @ ("fdopendir" | "readdir" | "fstatat") if m.os == Os::MacX64 => format!("{n}$INODE64"),
        n => n.into(),
    }
}
/// See `SWITCH` in x64.rs. ARM64 has more registers that calls keep: x19 to x30, and
/// the lower halves of v8 to v15.
fn switch(os: Os) -> String {
    // Apple's names begin with `_`, and its assembler has other words.
    let (name, hide) = if os.mac() { ("_cl_switch", ".private_extern") } else { ("cl_switch", ".hidden") };
    let code = if matches!(os, Os::Arm64 | Os::MacArm) {
        let pairs = ["d8, d9", "d10, d11", "d12, d13", "d14, d15", "x29, x30", "x19, x20", "x21, x22", "x23, x24", "x25, x26", "x27, x28"];
        let all = |op: &str| pairs.iter().enumerate().map(|(i, p)| format!("{op} {p}, [sp, #{}]|", i * 16)).collect::<String>();
        format!("sub sp, sp, #160|{}mov x9, sp|str x9, [x0]|ldr x9, [x1]|mov sp, x9|{}add sp, sp, #160|ret", all("stp"), all("ldp"))
    } else {
        format!(".byte {}", crate::x64::SWITCH.map(|b| b.to_string()).join(","))
    };
    format!(".text|.p2align 4|.globl {name}|{hide} {name}|{name}:|{code}").split('|').map(|l| format!("module asm \"{l}\"\n")).collect()
}
/// Where there is a C library, that starts the program.
const START_C: &str = "define i32 @main(i32 %c, i64 %v) {\n  %n = sext i32 %c to i64\n  call void @cl_main(i64 %n, i64 %v)\n  unreachable\n}\n";
const START_ARM64_C: &str = r#"module asm ".globl _start"
module asm "_start: mov x29, xzr"
module asm "mov x30, xzr"
module asm "mov x5, x0"
module asm "ldr x1, [sp]"
module asm "add x2, sp, #8"
module asm "mov x6, sp"
module asm "adrp x0, main"
module asm "add x0, x0, :lo12:main"
module asm "mov x3, xzr"
module asm "mov x4, xzr"
module asm "bl __libc_start_main"
module asm "brk #0"
"#;
const START_ARM64: &str = r#"module asm ".globl _start"
module asm "_start: mov x29, xzr"
module asm "mov x30, xzr"
module asm "ldr x0, [sp]"
module asm "add x1, sp, #8"
module asm "bl cl_main"
module asm "brk #0"
"#;
// Big frames must touch the stack page by page there, through this function. The
// other name says that the program uses floating point numbers.
const START_WINDOWS: &str = r#"module asm ".globl __chkstk"
module asm "__chkstk: pushq %rcx"
module asm "pushq %rax"
module asm "cmpq $4096, %rax"
module asm "leaq 24(%rsp), %rcx"
module asm "jb 2f"
module asm "1: subq $4096, %rcx"
module asm "testq %rcx, (%rcx)"
module asm "subq $4096, %rax"
module asm "cmpq $4096, %rax"
module asm "ja 1b"
module asm "2: subq %rax, %rcx"
module asm "testq %rcx, (%rcx)"
module asm "popq %rax"
module asm "popq %rcx"
module asm "retq"
@_fltused = global i32 0
define void @cl_start() nounwind {
  call void @cl_main(i64 0, i64 0)
  unreachable
}
"#;
const START_WASM: &str = r#"define void @_start() nounwind {
  call void @cl_main(i64 0, i64 0)
  unreachable
}
"#;
// LLVM calls these by itself and must not turn them into calls of themselves.
//
// Up to 128 bytes, a copy reads its first and last bytes with the widest type that fits,
// where the two may overlap, and only then writes: no loop, and right for memmove as well.
// Longer ones take 64 bytes at a time. LLVM splits wide types into what the CPU has.
//
// For Linux on x86-64 this is only the source of src/memory_*.s, see the test below.
fn helpers(os: Os, past_cache: Option<&str>) -> String {
    let mut o = String::new();
    let list = |r: std::ops::Range<u32>| r.map(|i| format!("i32 {i}")).collect::<Vec<_>>().join(", ");
    const WIDTHS: [(u32, &str); 7] = [(1, "i8"), (2, "i16"), (4, "i32"), (8, "i64"), (16, "<16 x i8>"), (32, "<32 x i8>"), (64, "<64 x i8>")];
    // Finds the type for %n, which is at most 128 and not 0. Each block ends the function.
    let sizes = |o: &mut String, block: &dyn Fn(u32, &str) -> String| {
        o.push_str("  %none = icmp eq SIZE %n, 0\n  br i1 %none, label %done, label %some\ndone:\n  ret ptr %d\nsome:\n  %over8 = icmp ugt SIZE %n, 8\n  br i1 %over8, label %from9, label %to8\n");
        o.push_str("to8:\n  %over4 = icmp ugt SIZE %n, 3\n  br i1 %over4, label %w4, label %to3\nto3:\n  %over1 = icmp ugt SIZE %n, 1\n  br i1 %over1, label %w2, label %w1\n");
        o.push_str("from9:\n  %over32 = icmp ugt SIZE %n, 32\n  br i1 %over32, label %from33, label %to32\nto32:\n  %over16 = icmp ugt SIZE %n, 16\n  br i1 %over16, label %w16, label %w8\n");
        o.push_str("from33:\n  %over64 = icmp ugt SIZE %n, 64\n  br i1 %over64, label %w64, label %w32\n");
        for (w, t) in WIDTHS {
            let _ = write!(o, "w{w}:\n  %e{w} = sub SIZE %n, {w}\n  %q{w} = getelementptr i8, ptr %d, SIZE %e{w}\n{}  ret ptr %d\n", block(w, t));
        }
    };
    o.push_str("define weak hidden ptr @memmove(ptr %d, ptr %s, SIZE %n) \"no-builtins\" nounwind {\n  %long = icmp ugt SIZE %n, 128\n  br i1 %long, label %big, label %short\nshort:\n");
    sizes(&mut o, &|w, t| format!("  %p{w} = getelementptr i8, ptr %s, SIZE %e{w}\n  %x{w} = load {t}, ptr %s, align 1\n  %y{w} = load {t}, ptr %p{w}, align 1\n  store {t} %x{w}, ptr %d, align 1\n  store {t} %y{w}, ptr %q{w}, align 1\n"));
    // Beyond the size of the cache, writing past it saves reading what gets overwritten.
    // The two must not overlap, also not backwards.
    let stream = past_cache.map(|n| format!("  %huge0 = icmp ugt SIZE %n, {n}\n  %gap2 = sub SIZE %b, %a\n  %huge1 = icmp uge SIZE %gap2, %n\n  %huge = and i1 %huge0, %huge1\n  br i1 %huge, label %stream, label %forth\nstream:\n  %soff = and SIZE %a, 31\n  %sfirst = sub SIZE 32, %soff\n  br label %flow\nflow:\n  %f = phi SIZE [ %sfirst, %stream ], [ %f2, %flow ]\n  %fl.p = getelementptr i8, ptr %s, SIZE %f\n  %fl.q = getelementptr i8, ptr %d, SIZE %f\n  %fl.x = load <64 x i8>, ptr %fl.p, align 1\n  %fl.a = shufflevector <64 x i8> %fl.x, <64 x i8> poison, <32 x i32> <{}>\n  %fl.b = shufflevector <64 x i8> %fl.x, <64 x i8> poison, <32 x i32> <{}>\n  %fl.r = getelementptr i8, ptr %fl.q, SIZE 32\n  store <32 x i8> %fl.a, ptr %fl.q, align 32, !nontemporal !{{i32 1}}\n  store <32 x i8> %fl.b, ptr %fl.r, align 32, !nontemporal !{{i32 1}}\n  %f2 = add nuw SIZE %f, 64\n  %fl.more = icmp ult SIZE %f2, %last\n  br i1 %fl.more, label %flow, label %flowed\nflowed:\n  call void @llvm.x86.sse.sfence()\n  br label %ends\nforth:\n", list(0..32), list(32..64)));
    let before = if stream.is_some() { "forth" } else { "either" };
    o.push_str(&MOVE_BIG.replace("STREAM", stream.as_deref().unwrap_or("")).replace("%BEFORE", &format!("%{before}")));
    if stream.is_some() {
        o.push_str("declare void @llvm.x86.sse.sfence()\n");
    }
    o.push_str("define weak hidden ptr @memcpy(ptr %d, ptr %s, SIZE %n) \"no-builtins\" nounwind {\n  %r = tail call ptr @memmove(ptr %d, ptr %s, SIZE %n)\n  ret ptr %r\n}\n");
    o.push_str("define weak hidden ptr @memset(ptr %d, i32 %c, SIZE %n) \"no-builtins\" nounwind {\n  %b1 = trunc i32 %c to i8\n  %v = insertelement <64 x i8> poison, i8 %b1, i32 0\n  %b64 = shufflevector <64 x i8> %v, <64 x i8> poison, <64 x i32> zeroinitializer\n");
    for w in [2, 4, 8, 16, 32] {
        let _ = writeln!(o, "  %v{w} = shufflevector <64 x i8> %b64, <64 x i8> poison, <{w} x i32> <{}>", list(0..w));
        if w < 16 {
            let _ = writeln!(o, "  %b{w} = bitcast <{w} x i8> %v{w} to i{}", w * 8);
        }
    }
    o.push_str("  %long = icmp ugt SIZE %n, 128\n  br i1 %long, label %big, label %short\nshort:\n");
    sizes(&mut o, &|w, t| {
        let v = if matches!(w, 16 | 32) { 'v' } else { 'b' };
        format!("  store {t} %{v}{w}, ptr %d, align 1\n  store {t} %{v}{w}, ptr %q{w}, align 1\n")
    });
    o.push_str(SET_BIG);
    o.push_str(COMPARE);
    o.push_str(LENGTHS);
    o.replace("SIZE", if os == Os::Wasm { "i32" } else { "i64" }).replace("WIDE", if os == Os::Windows { "i16" } else { "i32" })
}
/// The first and last 64 bytes are read before and written after everything else. What
/// is between is written at multiples of 32, from the side that is safe.
const MOVE_BIG: &str = r#"big:
  %last = sub SIZE %n, 64
  %sl = getelementptr i8, ptr %s, SIZE %last
  %dl = getelementptr i8, ptr %d, SIZE %last
  %head = load <64 x i8>, ptr %s, align 1
  %tail = load <64 x i8>, ptr %sl, align 1
  %a = ptrtoint ptr %d to SIZE
  %b = ptrtoint ptr %s to SIZE
  %gap = sub SIZE %a, %b
  %apart = icmp uge SIZE %gap, %n
  br i1 %apart, label %either, label %back
either:
STREAM  %off = and SIZE %a, 31
  %first = sub SIZE 32, %off
  br label %up
up:
  %i = phi SIZE [ %first, %BEFORE ], [ %i2, %up ]
  %up.p = getelementptr i8, ptr %s, SIZE %i
  %up.q = getelementptr i8, ptr %d, SIZE %i
  %up.x = load <64 x i8>, ptr %up.p, align 1
  store <64 x i8> %up.x, ptr %up.q, align 32
  %i2 = add nuw SIZE %i, 64
  %up.more = icmp ult SIZE %i2, %last
  br i1 %up.more, label %up, label %ends
back:
  %end = add SIZE %a, %n
  %over = and SIZE %end, 31
  %top = sub SIZE %n, %over
  br label %down
down:
  %j = phi SIZE [ %top, %back ], [ %j2, %down ]
  %j2 = sub nuw SIZE %j, 64
  %dn.p = getelementptr i8, ptr %s, SIZE %j2
  %dn.q = getelementptr i8, ptr %d, SIZE %j2
  %dn.x = load <64 x i8>, ptr %dn.p, align 1
  store <64 x i8> %dn.x, ptr %dn.q, align 32
  %dn.more = icmp ugt SIZE %j2, 64
  br i1 %dn.more, label %down, label %ends
ends:
  store <64 x i8> %head, ptr %d, align 1
  store <64 x i8> %tail, ptr %dl, align 1
  ret ptr %d
}
"#;
const SET_BIG: &str = r#"big:
  %last = sub SIZE %n, 64
  %dl = getelementptr i8, ptr %d, SIZE %last
  store <64 x i8> %b64, ptr %d, align 1
  store <64 x i8> %b64, ptr %dl, align 1
  %a = ptrtoint ptr %d to SIZE
  %off = and SIZE %a, 31
  %first = sub SIZE 32, %off
  br label %up
up:
  %i = phi SIZE [ %first, %big ], [ %i2, %up ]
  %q = getelementptr i8, ptr %d, SIZE %i
  store <64 x i8> %b64, ptr %q, align 32
  %i2 = add nuw SIZE %i, 64
  %more = icmp ult SIZE %i2, %last
  br i1 %more, label %up, label %full
full:
  ret ptr %d
}
"#;
/// Short ones as one number whose highest byte is the first, longer ones 16 bytes at a time.
const COMPARE: &str = r#"declare i64 @llvm.bswap.i64(i64)
declare i32 @llvm.bswap.i32(i32)
declare i16 @llvm.cttz.i16(i16, i1)
define weak hidden i32 @memcmp(ptr %a, ptr %b, SIZE %n) "no-builtins" nounwind {
  %over16 = icmp ugt SIZE %n, 16
  br i1 %over16, label %big, label %to16
to16:
  %over7 = icmp ugt SIZE %n, 7
  br i1 %over7, label %w8, label %to7
to7:
  %over3 = icmp ugt SIZE %n, 3
  br i1 %over3, label %w4, label %bytes
bytes:
  %i = phi SIZE [ 0, %to7 ], [ %i2, %same ]
  %end = icmp eq SIZE %i, %n
  br i1 %end, label %equal, label %look
look:
  %p = getelementptr i8, ptr %a, SIZE %i
  %q = getelementptr i8, ptr %b, SIZE %i
  %x = load i8, ptr %p
  %y = load i8, ptr %q
  %i2 = add nuw SIZE %i, 1
  %eq = icmp eq i8 %x, %y
  br i1 %eq, label %same, label %differ
same:
  br label %bytes
differ:
  %xx = zext i8 %x to i64
  %yy = zext i8 %y to i64
  br label %order
w4:
  %e4 = sub SIZE %n, 4
  %p4 = getelementptr i8, ptr %a, SIZE %e4
  %q4 = getelementptr i8, ptr %b, SIZE %e4
  %a1 = load i32, ptr %a, align 1
  %a2 = load i32, ptr %p4, align 1
  %b1 = load i32, ptr %b, align 1
  %b2 = load i32, ptr %q4, align 1
  %a3 = call i32 @llvm.bswap.i32(i32 %a1)
  %a4 = call i32 @llvm.bswap.i32(i32 %a2)
  %b3 = call i32 @llvm.bswap.i32(i32 %b1)
  %b4 = call i32 @llvm.bswap.i32(i32 %b2)
  %a5 = zext i32 %a3 to i64
  %a6 = zext i32 %a4 to i64
  %b5 = zext i32 %b3 to i64
  %b6 = zext i32 %b4 to i64
  %a7 = shl i64 %a5, 32
  %b7 = shl i64 %b5, 32
  %a8 = or i64 %a7, %a6
  %b8 = or i64 %b7, %b6
  br label %order
w8:
  %c1 = load i64, ptr %a, align 1
  %d1 = load i64, ptr %b, align 1
  %c2 = call i64 @llvm.bswap.i64(i64 %c1)
  %d2 = call i64 @llvm.bswap.i64(i64 %d1)
  %first = icmp eq i64 %c1, %d1
  br i1 %first, label %rest8, label %order
rest8:
  %e8 = sub SIZE %n, 8
  %p8 = getelementptr i8, ptr %a, SIZE %e8
  %q8 = getelementptr i8, ptr %b, SIZE %e8
  %c3 = load i64, ptr %p8, align 1
  %d3 = load i64, ptr %q8, align 1
  %c4 = call i64 @llvm.bswap.i64(i64 %c3)
  %d4 = call i64 @llvm.bswap.i64(i64 %d3)
  br label %order
order:
  %l = phi i64 [ %xx, %differ ], [ %a8, %w4 ], [ %c2, %w8 ], [ %c4, %rest8 ]
  %r = phi i64 [ %yy, %differ ], [ %b8, %w4 ], [ %d2, %w8 ], [ %d4, %rest8 ]
  %gt = icmp ugt i64 %l, %r
  %lt = icmp ult i64 %l, %r
  %g = zext i1 %gt to i32
  %t = zext i1 %lt to i32
  %o = sub i32 %g, %t
  ret i32 %o
big:
  %last = sub SIZE %n, 16
  br label %next
next:
  %j = phi SIZE [ 0, %big ], [ %j3, %on ]
  %u = getelementptr i8, ptr %a, SIZE %j
  %v = getelementptr i8, ptr %b, SIZE %j
  %m = load <16 x i8>, ptr %u, align 1
  %w = load <16 x i8>, ptr %v, align 1
  %ne = icmp ne <16 x i8> %m, %w
  %bits = bitcast <16 x i1> %ne to i16
  %all = icmp eq i16 %bits, 0
  br i1 %all, label %go, label %found
go:
  %fin = icmp eq SIZE %j, %last
  br i1 %fin, label %equal, label %on
on:
  %j2 = add nuw SIZE %j, 16
  %far = icmp ugt SIZE %j2, %last
  %j3 = select i1 %far, SIZE %last, SIZE %j2
  br label %next
found:
  %z = call i16 @llvm.cttz.i16(i16 %bits, i1 true)
  %k = zext i16 %z to SIZE
  %f = getelementptr i8, ptr %u, SIZE %k
  %h = getelementptr i8, ptr %v, SIZE %k
  %fx = load i8, ptr %f
  %hx = load i8, ptr %h
  %fy = zext i8 %fx to i32
  %hy = zext i8 %hx to i32
  %dif = sub i32 %fy, %hy
  ret i32 %dif
equal:
  ret i32 0
}
define weak hidden i32 @bcmp(ptr %a, ptr %b, SIZE %n) "no-builtins" nounwind {
  %r = call i32 @memcmp(ptr %a, ptr %b, SIZE %n)
  ret i32 %r
}
"#;
const LENGTHS: &str = r#"define weak hidden SIZE @strlen(ptr %s) "no-builtins" nounwind {
  br label %next
next:
  %i = phi SIZE [ 0, %0 ], [ %j, %next ]
  %p = getelementptr i8, ptr %s, SIZE %i
  %x = load i8, ptr %p
  %j = add SIZE %i, 1
  %end = icmp eq i8 %x, 0
  br i1 %end, label %done, label %next
done:
  ret SIZE %i
}
define weak hidden SIZE @wcslen(ptr %s) "no-builtins" nounwind {
  br label %next
next:
  %i = phi SIZE [ 0, %0 ], [ %j, %next ]
  %p = getelementptr WIDE, ptr %s, SIZE %i
  %x = load WIDE, ptr %p
  %j = add SIZE %i, 1
  %end = icmp eq WIDE %x, 0
  br i1 %end, label %done, label %next
done:
  ret SIZE %i
}
"#;
const START: &str = r#"module asm ".globl _start"
module asm "_start: xorl %ebp, %ebp"
module asm "movq (%rsp), %rdi"
module asm "leaq 8(%rsp), %rsi"
module asm "andq $-16, %rsp"
module asm "call cl_main"
module asm "hlt"
"#;
const TAIL: &str = r#"declare i64 @llvm.cttz.i64(i64, i1)
declare i64 @llvm.ctlz.i64(i64, i1)
declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1)
declare void @llvm.memmove.p0.p0.i64(ptr, ptr, i64, i1)
declare void @llvm.memset.p0.i64(ptr, i8, i64, i1)
declare void @llvm.prefetch.p0(ptr, i32, i32, i32)
attributes #0 = { nounwind "probe-stack"="inline-asm" }
attributes #1 = { nounwind noreturn cold noinline "probe-stack"="inline-asm" }
"#;

impl Lx<'_> {
    fn t(&self, v: V) -> T {
        self.f.vt[v as usize]
    }
    fn tmp(&mut self) -> String {
        self.n += 1;
        format!("%t{}", self.n)
    }

    fn function(&mut self, f: &Func, main: bool, link: &str, inline: &str, body: bool) {
        // SAFETY of the borrow: `f` belongs to the same module as `self.m`.
        self.f = &self.m.funcs[self.m.funcs.iter().position(|x| std::ptr::eq(x, f)).unwrap()];
        let f = self.f;
        let n = f.vt.len();
        let mut defs = vec![0u32; n];
        let mut from: Vec<Option<&I>> = vec![None; n];
        self.ptr = vec![false; n];
        self.flag = vec![String::new(); n];
        for (p, a) in &f.params {
            defs[*p as usize] += 1;
            self.ptr[*p as usize] = *a != PAttr::Plain;
        }
        let mut work = vec![];
        for b in &f.order {
            for i in &f.blocks[*b as usize].ins {
                if let Some(d) = i.def() {
                    defs[d as usize] += 1;
                    from[d as usize] = Some(i);
                    if matches!(i, I::Lea(..) | I::Data(..) | I::Rt(_) | I::FnAddr(..) | I::Tls(_)) {
                        work.push(d);
                    }
                }
                let mut base = |a: &Addr| {
                    if let Base::V(v) = a.base {
                        work.push(v);
                    }
                };
                match i {
                    I::Load(_, a) | I::Peek(_, a) | I::Mask(.., a) | I::Store(_, a, _) | I::Poke(_, a, _) | I::Fill(_, _, a, _) | I::Lea(_, a) | I::Fetch(a) | I::Zero(a, _) => base(a),
                    I::Copy(a, b, _) => {
                        base(a);
                        base(b);
                    }
                    I::Vec(_, _, _, d, a, b) => [d, a, b].into_iter().for_each(|a| base(a)),
                    I::CallPtr(_, f, _) => work.push(*f),
                    I::Atomic(_, _, p, ..) | I::Asm(_, p) => work.push(*p),
                    _ => {}
                }
            }
        }
        self.var = defs.iter().map(|d| *d > 1).collect();
        self.known = (0..n).map(|v| match from[v] {
            _ if defs[v] > 1 => Known::Unknown,
            None => Known::Param,
            Some(I::FConst(_, bits)) if bits << 1 != 0 && *bits != 1 << 31 => Known::Not0,
            Some(I::FConst(..) | I::Mov(..)) => Known::Unknown,
            _ => Known::Made,
        }).collect();
        // The left side of an address sum is an address too. In WebAssembly they have
        // 32 bits but keep 64 in memory, so there they are all plain numbers.
        if self.m.os == Os::Wasm {
            work.clear();
        }
        while let Some(v) = work.pop() {
            if self.t(v) != T::I64 || self.ptr[v as usize] {
                continue;
            }
            self.ptr[v as usize] = true;
            if let (Some(I::Bin(Op::Add, _, O::V(a), _)), false) = (from[v as usize], self.var[v as usize]) {
                work.push(*a);
            }
        }
        let ps: Vec<String> = f.params.iter().map(|(p, a)| match a {
            PAttr::Plain => format!("{} %p{p}", ty(self.t(*p))),
            // Without the alignment, LLVM leaves loads after a check of a position in the loop.
            PAttr::Read(s, al) => format!("ptr noalias readonly captures(none) align {al} dereferenceable({s}) %p{p}"),
            PAttr::List => format!("ptr noalias readonly captures(none) align 8 dereferenceable(24) %p{p}"),
            PAttr::Items => format!("ptr noalias %p{p}"),
            PAttr::Address => format!("ptr %p{p}"),
            PAttr::Excl(s, al) => format!("ptr noalias captures(none) align {al} dereferenceable({s}) %p{p}"),
        }).collect();
        let name = if main { "@cl_main".to_string() } else { format!("@\"{}\"", f.name) };
        let (word, open) = if body { ("define", " {\nentry:") } else { ("declare", "") };
        self.scope = None;
        let at = f.blocks.get(f.order.first().map_or(0, |b| *b as usize)).and_then(|b| b.at.first()).map_or(Pos::default(), |a| a.1);
        if self.m.debug && body && at.line > 0 {
            self.scope = Some(self.notes.len());
            let n = crate::dwarf::name(&f.name);
            self.notes.push(format!("distinct !DISubprogram(name: \"{}\", scope: !{1}, file: !{1}, line: {2}, type: !DISubroutineType(types: !{{{3}}}), scopeLine: {2}, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !2)", quoted(n), at.file as usize + 3, at.line, f.gives.map_or("null".into(), |t| self.shape(t))));
        }
        let mut marks = if self.scope.is_some() { self.scopes(at) } else { vec![Default::default(); f.blocks.len()] };
        let note = self.scope.map_or(String::new(), |s| format!(" !dbg !{s}"));
        let open = open.replacen(" {", &format!("{note} {{"), 1);
        let link = if saves(self.m, f) { format!("{link}preserve_mostcc ") } else { link.into() };
        w!(self, "{word} {link}{} {name}({}) #{}{inline}{open}", f.ret.map_or("void", ty), ps.join(", "), if f.noreturn && !main { 1 } else { 0 });
        let from = self.o.len();
        if !body {
            return;
        }
        for (i, (s, a)) in f.slots.iter().enumerate() {
            w!(self, "  %s{i} = alloca [{s} x i8], align {}", if *s >= 16 { 16 } else { *a });
        }
        for v in 0..n {
            if self.var[v] {
                w!(self, "  %a{v} = alloca {}", self.kind(v as V));
            }
        }
        for (p, a) in &f.params {
            let (k, have) = (self.kind(*p), if *a == PAttr::Plain { ty(self.t(*p)) } else { "ptr" });
            let v = if k == have {
                format!("%p{p}")
            } else {
                let t = self.tmp();
                w!(self, "  {t} = inttoptr i64 %p{p} to ptr");
                t
            };
            self.set(*p, k, &v);
        }
        for (p, _) in &f.params {
            let divided = |i: &I| matches!(i, I::FBin(FOp::Div, _, a, _) if a == p);
            if self.known[*p as usize] == Known::Param && self.t(*p).float() && f.order.iter().any(|b| f.blocks[*b as usize].ins.iter().any(divided)) {
                let k = self.hide(&format!("%v{p}"), self.t(*p));
                w!(self, "  %h{p} = {k}");
            }
        }
        w!(self, "  br label %b{}", f.order[0]);
        self.note(from, Pos::default());
        let mut pos = at;
        // Loops come with their test twice, before them and at their end. With one test at
        // the top, LLVM sees in the whole body that it holds, and drops more checks of
        // positions. It moves the test to the end again by itself.
        // From the start of a body to its first test, and whether that comes again.
        let test = |b: B| f.blocks[b as usize].test();
        let mut tests: HashMap<B, (B, bool)> = HashMap::new();
        for b in &f.order {
            if let Some(t) = test(*b) {
                let e = tests.entry(t.yes).or_insert((*b, false));
                e.1 |= e.0 != *b && test(e.0) == Some(t);
            }
        }
        'blocks: for b in &f.order {
            w!(self, "b{b}:");
            let (start, marks) = std::mem::take(&mut marks[*b as usize]);
            let mut marks = marks.into_iter().peekable();
            self.scope = start;
            let bl = &f.blocks[*b as usize];
            self.deep = bl.depth > 0;
            let mut at = bl.at.iter().peekable();
            for (k, i) in bl.ins.iter().enumerate() {
                while let Some(p) = at.next_if(|a| a.0 as usize <= k) {
                    pos = p.1;
                }
                while let Some((_, scope, text)) = marks.next_if(|m| m.0 as usize <= k) {
                    self.scope = scope;
                    self.o += &text;
                }
                if k + 1 == bl.ins.len() {
                    if let Some(t) = test(*b) {
                        let (first, twice) = tests[&t.yes];
                        if twice && test(first) == Some(t) {
                            w!(self, "  br label %test{}", t.yes);
                            if first != *b {
                                continue 'blocks;
                            }
                            w!(self, "test{}:", t.yes);
                        }
                    }
                }
                let from = self.o.len();
                self.ins(i);
                self.note(from, pos);
            }
            for (_, scope, text) in marks {
                self.scope = scope;
                self.o += &text;
            }
            let from = self.o.len();
            match &bl.term {
                Term::Jmp(b) => {
                    w!(self, "  br label %b{b}");
                }
                Term::Br(v, a, b) => {
                    let mut c = self.flag[*v as usize].clone();
                    if c.is_empty() {
                        let x = self.val(O::V(*v), T::I8);
                        c = self.tmp();
                        w!(self, "  {c} = icmp ne i8 {x}, 0");
                    }
                    let cold = |b: B| f.blocks[b as usize].cold;
                    let odds = match (cold(*a), cold(*b)) {
                        (true, false) => ", !prof !{!\"branch_weights\", i32 1, i32 2000}",
                        (false, true) => ", !prof !{!\"branch_weights\", i32 2000, i32 1}",
                        _ => "",
                    };
                    match self.cases(*b, bl) {
                        Some((t, v, all, last)) => {
                            let x = self.val(O::V(v), t);
                            let to: Vec<String> = all.iter().map(|(n, b)| format!("{} {n}, label %b{b}", ty(t))).collect();
                            w!(self, "  switch {} {x}, label %b{last} [ {} ]", ty(t), to.join(" "));
                        }
                        None => w!(self, "  br i1 {c}, label %b{a}, label %b{b}{odds}"),
                    }
                }
                Term::Ret(Some(o)) => {
                    let t = f.ret.unwrap();
                    let x = self.val(*o, t);
                    w!(self, "  ret {} {x}", ty(t));
                }
                Term::Ret(None) if f.ret.is_none() => {
                    w!(self, "  ret void");
                }
                _ => {
                    w!(self, "  unreachable");
                }
            }
            self.note(from, pos);
        }
        w!(self, "}}");
    }
    /// A `match` that covers everything: the value, its cases, and the block for any other,
    /// which is never reached. LLVM finds cases in a row of comparisons by itself, but takes
    /// the last one for the rest then, and jumps to one of four with three branches.
    #[allow(clippy::type_complexity)]
    fn cases(&self, no: B, bl: &Block) -> Option<(T, V, Vec<(i64, B)>, B)> {
        let case = |b: &Block| match b.test() {
            Some(Test { how: (Cc::Eq, t, O::V(v), O::C(n)), yes, no }) if !self.var[v as usize] => Some(((t, v), (n, yes), no)),
            _ => None,
        };
        let (of, first, _) = case(bl)?;
        let (mut all, mut last) = (vec![first], no);
        loop {
            let next = &self.f.blocks[last as usize];
            match case(next) {
                Some((same, one, no)) if same == of && next.ins.len() == 1 && all.iter().all(|c| c.0 != one.0) => {
                    all.push(one);
                    last = no;
                }
                _ => break,
            }
        }
        let end = &self.f.blocks[last as usize];
        (all.len() > 3 && end.ins.is_empty() && matches!(end.term, Term::Unreachable)).then_some((of.0, of.1, all, last))
    }
    fn start_notes(&mut self) {
        self.o.push_str("!llvm.dbg.cu = !{!2}\n!llvm.module.flags = !{!0, !1}\n");
        self.notes.push("!{i32 2, !\"Debug Info Version\", i32 3}".into());
        self.notes.push("!{i32 7, !\"Dwarf Version\", i32 5}".into());
        self.notes.push("distinct !DICompileUnit(language: DW_LANG_Rust, file: !4, producer: \"claudium\", isOptimized: true, runtimeVersion: 0, emissionKind: FullDebug, nameTableKind: None)".into());
        let dir = std::env::current_dir().map(|d| d.display().to_string()).unwrap_or_default();
        for f in &self.m.files {
            self.notes.push(format!("!DIFile(filename: \"{}\", directory: \"{}\")", quoted(f), quoted(&dir)));
        }
        self.shapes = self.notes.len();
        for s in &self.m.shapes {
            let note = self.describe(s);
            self.notes.push(note);
        }
    }
    fn shape(&self, t: u32) -> String {
        format!("!{}", self.shapes + t as usize)
    }
    fn describe(&self, s: &Shape) -> String {
        let bits = |t: u32| self.m.shapes[t as usize].size * 8;
        let field = |(n, t, off): &(&str, u32, u32)| {
            format!("!DIDerivedType(tag: DW_TAG_member, name: \"{n}\", baseType: {}, size: {}, offset: {})", self.shape(*t), bits(*t), off * 8)
        };
        let whole = |tag: &str, parts: Vec<String>| {
            format!("!DICompositeType(tag: DW_TAG_{tag}_type, name: \"{}\", size: {}, elements: !{{{}}})", quoted(&s.name), s.size as u64 * 8, parts.join(", "))
        };
        match &s.k {
            ShapeK::Number(k) => {
                let k = match k {
                    2 => "boolean",
                    4 => "float",
                    5 => "signed",
                    _ => "unsigned",
                };
                format!("!DIBasicType(name: \"{}\", size: {}, encoding: DW_ATE_{k})", s.name, s.size * 8)
            }
            ShapeK::Address(t) => {
                let size = if self.m.os == Os::Wasm { 32 } else { 64 };
                format!("!DIDerivedType(tag: DW_TAG_pointer_type, baseType: {}, size: {size})", t.map_or("null".into(), |t| self.shape(t)))
            }
            ShapeK::Array(t, n) => format!("!DICompositeType(tag: DW_TAG_array_type, baseType: {}, size: {}, elements: !{{!DISubrange(count: {n})}})", self.shape(*t), s.size as u64 * 8),
            ShapeK::Fields(list, union) => whole(if *union { "union" } else { "structure" }, list.iter().map(field).collect()),
            ShapeK::Names(list) => whole("enumeration", list.iter().enumerate().map(|(i, n)| format!("!DIEnumerator(name: \"{n}\", value: {i})")).collect()),
            ShapeK::Variants(tag, list) => {
                let parts: Vec<String> = list.iter().enumerate().map(|(i, (n, t))| field(&(n, *t, 0)).replace("offset: 0", &format!("offset: 0, extraData: i32 {i}"))).collect();
                let tag = format!("!DIDerivedType(tag: DW_TAG_member, baseType: {}, size: 32, flags: DIFlagArtificial)", self.shape(*tag));
                whole("structure", vec![format!("!DICompositeType(tag: DW_TAG_variant_part, size: {}, elements: !{{{}}}, discriminator: {tag})", s.size as u64 * 8, parts.join(", "))])
            }
        }
    }
    /// For each block, the scope it starts in, and what changes that: from which
    /// instruction on, the scope from there, and what introduces the variable.
    #[allow(clippy::type_complexity)]
    fn scopes(&mut self, first: Pos) -> Vec<(Option<usize>, Vec<(u32, Option<usize>, String)>)> {
        let f = self.f;
        // Blocks added by `quicken` are not in `scan`, but calls in there need a scope too.
        let mut all = vec![(self.scope, vec![]); f.blocks.len()];
        let mut stack = vec![self.scope];
        let mut now = self.scope;
        let mut marks = f.marks.iter().peekable();
        let mut args = 0;
        for b in &f.scan {
            let mut here = vec![];
            let start = now;
            while let Some((_, at, m)) = marks.next_if(|m| m.0 == *b) {
                let mut text = String::new();
                match m {
                    Mark::Open => stack.push(now),
                    Mark::Close => now = stack.pop().unwrap(),
                    Mark::Var(v) => {
                        let v = &f.vars[*v as usize];
                        let pos = f.blocks[*b as usize].at.iter().rev().find(|a| a.0 <= *at).map_or(first, |a| a.1);
                        let (file, line) = (pos.file as usize + 3, pos.line);
                        let mut arg = String::new();
                        if v.param {
                            args += 1;
                            arg = format!("arg: {args}, ");
                        } else {
                            self.notes.push(format!("distinct !DILexicalBlock(scope: !{}, file: !{file}, line: {line}, column: {})", now.unwrap(), pos.col));
                            now = Some(self.notes.len() - 1);
                        }
                        let scope = now.unwrap();
                        self.notes.push(format!("!DILocalVariable(name: \"{}\", {arg}scope: !{scope}, file: !{file}, line: {line}, type: {})", v.name.str(), self.shape(v.shape)));
                        if let Some((how, what, sum)) = self.whereabouts(&v.at) {
                            let n = self.notes.len() - 1;
                            text = format!("    #dbg_{how}({what}, !{n}, !DIExpression({sum}), !DILocation(line: {line}, column: {}, scope: !{scope}))\n", pos.col);
                        }
                    }
                }
                here.push((*at, now, text));
            }
            all[*b as usize] = (start, here);
        }
        all
    }
    /// Whether the value or its place is known, from what, and how.
    fn whereabouts(&self, at: &At) -> Option<(&'static str, String, String)> {
        let a = match at {
            At::V(v) if self.var[*v as usize] => return Some(("declare", format!("ptr %a{v}"), String::new())),
            At::V(v) => return Some(("value", format!("{} %v{v}", self.kind(*v)), String::new())),
            // What LLVM knows about two registers at once does not last long.
            At::M(Addr { idx: Some(_), .. }) | At::Apart => return None,
            At::M(a) => a,
        };
        let sum = if a.off == 0 { String::new() } else { format!("DW_OP_plus_uconst, {}", a.off) };
        let then = |x: &str, y: &str| [x, y].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ");
        Some(match a.base {
            _ if a.off < 0 => return None,
            Base::Slot(s) => ("declare", format!("ptr %s{s}"), sum),
            Base::V(v) if self.var[v as usize] => ("declare", format!("ptr %a{v}"), then("DW_OP_deref", &sum)),
            Base::V(v) => ("value", format!("{} %v{v}", self.kind(v)), then(&sum, "DW_OP_deref")),
        })
    }
    /// Says where the instructions written since `from` come from.
    fn note(&mut self, from: usize, p: Pos) {
        let Some(s) = self.scope else { return };
        if self.o.len() == from {
            return;
        }
        let line = format!("!DILocation(line: {}, column: {}, scope: !{s})", p.line, p.col);
        if *self.notes.last().unwrap() != line {
            self.notes.push(line);
        }
        let new = self.o.split_off(from);
        for l in new.lines() {
            // Instructions are indented, labels are not.
            if l.starts_with("  ") {
                w!(self, "{l}, !dbg !{}", self.notes.len() - 1);
            } else {
                w!(self, "{l}");
            }
        }
    }
    /// The LLVM type a register is kept in.
    fn kind(&self, v: V) -> &'static str {
        if self.ptr[v as usize] { "ptr" } else { ty(self.t(v)) }
    }
    /// A name for a result of type `k` meant for register `v`.
    fn res(&mut self, v: V, k: &str) -> String {
        if !self.var[v as usize] && self.kind(v) == k { format!("%v{v}") } else { self.tmp() }
    }
    /// Gives register `v` a value already of type `k`.
    fn set(&mut self, v: V, k: &str, x: &str) {
        if x.strip_prefix("%v").is_some_and(|n| n == v.to_string()) {
            return;
        }
        let want = self.kind(v);
        let x = if k == want {
            x.to_string()
        } else {
            let (t, op) = (self.tmp(), if want == "ptr" { "inttoptr" } else { "ptrtoint" });
            w!(self, "  {t} = {op} {k} {x} to {want}");
            t
        };
        if self.var[v as usize] {
            w!(self, "  store {want} {x}, ptr %a{v}");
        } else {
            w!(self, "  %v{v} = bitcast {want} {x} to {want}");
        }
    }
    fn raw(&mut self, v: V) -> String {
        if !self.var[v as usize] {
            return format!("%v{v}");
        }
        let (t, k) = (self.tmp(), self.kind(v));
        w!(self, "  {t} = load {k}, ptr %a{v}");
        t
    }
    /// The first operand of a division. LLVM 23.1.7 takes `0.0 / x * y` for 0 where `x` is 0,
    /// if it knows the first zero while compiling. An empty piece of assembly hides that
    /// number. It costs nothing by itself, but keeps a loop from becoming vectors, so in
    /// loops it is left out for what no constant can be. Parameters are hidden at the start.
    fn dividend(&mut self, v: V, t: T) -> String {
        match self.known[v as usize] {
            Known::Param => return format!("%h{v}"),
            Known::Made if self.deep => {}
            Known::Not0 => {}
            _ => {
                let (x, h) = (self.val(O::V(v), t), self.tmp());
                let k = self.hide(&x, t);
                w!(self, "  {h} = {k}");
                return h;
            }
        }
        self.val(O::V(v), t)
    }
    fn hide(&self, x: &str, t: T) -> String {
        let place = match self.m.os {
            Os::Wasm => "r",
            Os::Arm64 | Os::MacArm => "w",
            _ => "x",
        };
        format!("call {} asm \"\", \"={place},0\"({} {x})", ty(t), ty(t))
    }
    /// An operand as a plain number of type `t`.
    fn val(&mut self, o: O, t: T) -> String {
        match o {
            O::C(c) => match t {
                T::I8 => (c as i8).to_string(),
                T::I16 => (c as i16).to_string(),
                T::I32 => (c as i32).to_string(),
                _ => c.to_string(),
            },
            O::V(v) => {
                let x = self.raw(v);
                if !self.ptr[v as usize] {
                    return x;
                }
                let t = self.tmp();
                w!(self, "  {t} = ptrtoint ptr {x} to i64");
                t
            }
        }
    }
    fn pointer(&mut self, o: O) -> String {
        if let O::V(v) = o {
            if self.ptr[v as usize] {
                return self.raw(v);
            }
        }
        let (x, t) = (self.val(o, T::I64), self.tmp());
        w!(self, "  {t} = inttoptr i64 {x} to ptr");
        t
    }
    fn addr(&mut self, a: Addr) -> String {
        let mut p = match a.base {
            Base::Slot(s) => format!("%s{s}"),
            Base::V(v) => self.pointer(O::V(v)),
        };
        if a.off != 0 {
            let t = self.tmp();
            w!(self, "  {t} = getelementptr inbounds i8, ptr {p}, i64 {}", a.off);
            p = t;
        }
        if let Some((i, s)) = a.idx {
            let (x, t) = (self.val(O::V(i), T::I64), self.tmp());
            w!(self, "  {t} = getelementptr inbounds i{}, ptr {p}, i64 {x}", s as u32 * 8);
            p = t;
        }
        p
    }

    fn ins(&mut self, i: &I) {
        match i {
            I::Mov(d, s) => {
                let k = self.kind(*d);
                let x = if k == "ptr" { self.pointer(*s) } else { self.val(*s, self.t(*d)) };
                self.set(*d, k, &x);
            }
            I::FConst(d, bits) => {
                // Both sizes are written as the bits of a double.
                let b = if self.t(*d) == T::F32 { (f32::from_bits(*bits as u32) as f64).to_bits() } else { *bits };
                self.set(*d, ty(self.t(*d)), &format!("0x{b:016X}"));
            }
            I::Bin(Op::Add, d, a @ O::V(p), b) if self.ptr[*d as usize] && self.ptr[*p as usize] => {
                let (x, y, t) = (self.pointer(*a), self.val(*b, T::I64), self.res(*d, "ptr"));
                w!(self, "  {t} = getelementptr i8, ptr {x}, i64 {y}");
                self.set(*d, "ptr", &t);
            }
            // WebAssembly has no instruction for this. LLVM would recognize the four small
            // products and make one of 128 bits, which needs a function that is not there;
            // the empty assembly hides one of them.
            I::Bin(Op::MulHi, d, a, b) if self.m.os == Os::Wasm => {
                let (x, y, t) = (self.val(*a, T::I64), self.val(*b, T::I64), self.res(*d, "i64"));
                let n: Vec<String> = (0..13).map(|_| self.tmp()).collect();
                w!(self, "  {} = and i64 {x}, 4294967295\n  {} = lshr i64 {x}, 32", n[0], n[1]);
                w!(self, "  {} = and i64 {y}, 4294967295\n  {} = lshr i64 {y}, 32", n[2], n[3]);
                w!(self, "  {} = mul i64 {}, {}\n  {} = lshr i64 {}, 32", n[4], n[0], n[2], n[5], n[4]);
                w!(self, "  {} = call i64 asm \"\", \"=r,0\"(i64 {})", n[6], n[5]);
                w!(self, "  {} = mul i64 {}, {}\n  {} = add i64 {}, {}", n[7], n[1], n[2], n[8], n[7], n[6]);
                w!(self, "  {} = and i64 {}, 4294967295\n  {} = mul i64 {}, {}", n[9], n[8], n[10], n[0], n[3]);
                w!(self, "  {} = add i64 {}, {}\n  {} = lshr i64 {}, 32", n[11], n[9], n[10], n[12], n[11]);
                let (high, up, sum) = (self.tmp(), self.tmp(), self.tmp());
                w!(self, "  {high} = mul i64 {}, {}\n  {up} = lshr i64 {}, 32", n[1], n[3], n[8]);
                w!(self, "  {sum} = add i64 {high}, {up}\n  {t} = add i64 {sum}, {}", n[12]);
                self.set(*d, "i64", &t);
            }
            I::Bin(Op::MulHi, d, a, b) => {
                let (x, y, t) = (self.val(*a, T::I64), self.val(*b, T::I64), self.res(*d, "i64"));
                let n = [self.tmp(), self.tmp(), self.tmp(), self.tmp()];
                w!(self, "  {} = zext i64 {x} to i128\n  {} = zext i64 {y} to i128\n  {} = mul nuw i128 {}, {}", n[0], n[1], n[2], n[0], n[1]);
                w!(self, "  {} = lshr i128 {}, 64\n  {t} = trunc i128 {} to i64", n[3], n[2], n[3]);
                self.set(*d, "i64", &t);
            }
            I::Bin(Op::Pick, d, a, b) => {
                let (x, y, c, t) = (self.val(*a, T::I64), self.val(*b, T::I64), self.tmp(), self.res(*d, "i64"));
                w!(self, "  {c} = icmp ne i64 {y}, 0\n  {t} = select i1 {c}, i64 {x}, i64 0, !unpredictable !{{}}");
                self.set(*d, "i64", &t);
            }
            I::Bin(op @ (Op::Low0 | Op::High0), d, a, _) => {
                let (x, t) = (self.val(*a, T::I64), self.res(*d, "i64"));
                w!(self, "  {t} = call i64 @llvm.{}.i64(i64 {x}, i1 true)", if *op == Op::Low0 { "cttz" } else { "ctlz" });
                self.set(*d, "i64", &t);
            }
            I::Bin(op, d, a, b) => {
                let ty_ = self.t(*d);
                let (x, y, t) = (self.val(*a, ty_), self.val(*b, ty_), self.res(*d, ty(ty_)));
                w!(self, "  {t} = {} {} {x}, {y}", bin_name(*op), ty(ty_));
                self.set(*d, ty(ty_), &t);
            }
            I::FBin(op, d, a, b) => {
                let ty_ = self.t(*d);
                let x = if *op == FOp::Div { self.dividend(*a, ty_) } else { self.val(O::V(*a), ty_) };
                let (y, t) = (self.val(O::V(*b), ty_), self.res(*d, ty(ty_)));
                w!(self, "  {t} = {} {} {x}, {y}", fbin_name(*op), ty(ty_));
                self.set(*d, ty(ty_), &t);
            }
            I::FUn(op, d, a) => {
                let ty_ = self.t(*d);
                let (x, t, n) = (self.val(O::V(*a), ty_), self.res(*d, ty(ty_)), ty(ty_));
                if *op == FUn::Neg {
                    w!(self, "  {t} = fneg {n} {x}");
                } else {
                    w!(self, "  {t} = call {n} @llvm.{}.f{}({n} {x})", fun_name(*op), ty_.size() * 8);
                }
                self.set(*d, n, &t);
            }
            I::Cmp(c, ty_, d, a, b) => {
                let (x, y, t, z) = (self.val(*a, *ty_), self.val(*b, *ty_), self.tmp(), self.res(*d, "i8"));
                w!(self, "  {t} = icmp {} {} {x}, {y}\n  {z} = zext i1 {t} to i8", cc_name(*c), ty(*ty_));
                if !self.var[*d as usize] {
                    self.flag[*d as usize] = t;
                }
                self.set(*d, "i8", &z);
            }
            I::FCmp(c, d, a, b) => {
                let ty_ = self.t(*a);
                let (x, y, t, z) = (self.val(O::V(*a), ty_), self.val(O::V(*b), ty_), self.tmp(), self.res(*d, "i8"));
                w!(self, "  {t} = fcmp {} {} {x}, {y}\n  {z} = zext i1 {t} to i8", fcc_name(*c), ty(ty_));
                if !self.var[*d as usize] {
                    self.flag[*d as usize] = t;
                }
                self.set(*d, "i8", &z);
            }
            I::Cast(d, s, signed) => {
                let (f, to) = (self.t(*s), self.t(*d));
                let (x, t) = (self.val(O::V(*s), f), self.res(*d, ty(to)));
                let sign = if *signed { 's' } else { 'u' };
                let op = match (f.float(), to.float()) {
                    (false, false) if to.size() < f.size() => "trunc".into(),
                    (false, false) if *signed => "sext".into(),
                    (false, false) => "zext".into(),
                    (true, true) if to.size() < f.size() => "fptrunc".into(),
                    (true, true) => "fpext".into(),
                    (false, true) => format!("{sign}itofp"),
                    (true, false) => {
                        w!(self, "  {t} = call {} @llvm.fpto{sign}i.sat.{}.f{}({} {x})", ty(to), ty(to), f.size() * 8, ty(f));
                        self.set(*d, ty(to), &t);
                        return;
                    }
                };
                w!(self, "  {t} = {op} {} {x} to {}", ty(f), ty(to));
                self.set(*d, ty(to), &t);
            }
            I::Bits(d, s) => {
                let (f, to) = (self.t(*s), self.t(*d));
                let (x, t) = (self.val(O::V(*s), f), self.res(*d, ty(to)));
                w!(self, "  {t} = bitcast {} {x} to {}", ty(f), ty(to));
                self.set(*d, ty(to), &t);
            }
            I::Load(d, a) | I::Peek(d, a) => {
                let how = if matches!(i, I::Peek(..)) { "volatile " } else { "" };
                let k = if self.m.os == Os::Wasm { ty(self.t(*d)) } else { self.kind(*d) };
                let (p, t) = (self.addr(*a), self.res(*d, k));
                w!(self, "  {t} = load {how}{k}, ptr {p}, align {}", self.t(*d).size());
                self.set(*d, k, &t);
            }
            I::Fetch(a) => {
                let p = self.addr(*a);
                w!(self, "  call void @llvm.prefetch.p0(ptr {p}, i32 0, i32 3, i32 1)");
            }
            I::Store(t, a, s) | I::Poke(t, a, s) => {
                let how = if matches!(i, I::Poke(..)) { "volatile " } else { "" };
                let p = self.addr(*a);
                match s {
                    O::V(v) if self.ptr[*v as usize] && self.m.os != Os::Wasm => {
                        let x = self.raw(*v);
                        w!(self, "  store {how}ptr {x}, ptr {p}, align 8");
                    }
                    _ => {
                        let x = self.val(*s, *t);
                        w!(self, "  store {how}{} {x}, ptr {p}, align {}", ty(*t), t.size());
                    }
                }
            }
            I::Vec(op, t, n, d, a, b) => {
                let (d, a, b) = (self.addr(*d), self.addr(*a), self.addr(*b));
                let (x, y, mut r) = (self.tmp(), self.tmp(), self.tmp());
                let v = format!("<{n} x {}>", ty(*t));
                w!(self, "  {x} = load {v}, ptr {a}, align {0}\n  {y} = load {v}, ptr {b}, align {0}", t.size());
                let mut to = *t;
                match op {
                    VOp::Bin(op) => w!(self, "  {r} = {} {v} {x}, {y}", bin_name(*op)),
                    VOp::FBin(op) => w!(self, "  {r} = {} {v} {x}, {y}", fbin_name(*op)),
                    VOp::FUn(FUn::Neg) => w!(self, "  {r} = fneg {v} {x}"),
                    VOp::FUn(op) => w!(self, "  {r} = call {v} @llvm.{}.v{n}f{}({v} {x})", fun_name(*op), t.size() * 8),
                    VOp::Cmp(c) | VOp::FCmp(c) => {
                        to = mask_of(*t);
                        let bit = self.tmp();
                        let how = if t.float() { format!("fcmp {}", fcc_name(*c)) } else { format!("icmp {}", cc_name(*c)) };
                        w!(self, "  {bit} = {how} {v} {x}, {y}\n  {r} = sext <{n} x i1> {bit} to <{n} x {}>", ty(to));
                    }
                    VOp::Cast(k, s) => {
                        to = *k;
                        let (u, sg) = (format!("<{n} x {}>", ty(to)), if *s { 's' } else { 'u' });
                        let how = match (t.float(), to.float()) {
                            (true, false) => {
                                let f = format!("llvm.fpto{sg}i.sat.v{n}i{}.v{n}f{}", to.size() * 8, t.size() * 8);
                                w!(self, "  {r} = call {u} @{f}({v} {x})");
                                ""
                            }
                            (true, true) => ["fptrunc", "fpext"][(to.size() > t.size()) as usize],
                            (false, true) => if *s { "sitofp" } else { "uitofp" },
                            _ if to.size() > t.size() => if *s { "sext" } else { "zext" },
                            _ => "trunc",
                        };
                        if to == *t {
                            r = x;
                        } else if !how.is_empty() {
                            w!(self, "  {r} = {how} {v} {x} to {u}");
                        }
                    }
                }
                w!(self, "  store <{n} x {}> {r}, ptr {d}, align {}", ty(to), to.size());
            }
            // LLVM joins these itself.
            I::Fill(t, n, a, o) => (0..*n).for_each(|k| self.ins(&I::Store(*t, a.plus(k * t.size()), *o))),
            I::Mask(d, t, n, a) => {
                let (p, x, y, z, r) = (self.addr(*a), self.tmp(), self.tmp(), self.tmp(), self.res(*d, "i64"));
                w!(self, "  {x} = load <{n} x {0}>, ptr {p}, align {1}\n  {y} = icmp slt <{n} x {0}> {x}, zeroinitializer", ty(*t), t.size());
                w!(self, "  {z} = bitcast <{n} x i1> {y} to i{n}");
                if *n == 64 { w!(self, "  {r} = add i64 {z}, 0") } else { w!(self, "  {r} = zext i{n} {z} to i64") }
                self.set(*d, "i64", &r);
            }
            I::Lea(d, a) => {
                let p = self.addr(*a);
                self.set(*d, "ptr", &p);
            }
            I::Data(d, o) => {
                let own = self.texts.as_mut().filter(|_| self.m.text(*o).is_some()).map(|all| {
                    let i = all.iter().position(|t| t == o).unwrap_or(all.len());
                    if i == all.len() {
                        all.push(*o);
                    }
                    format!("@cl.text.{i}")
                });
                self.set(*d, "ptr", &own.unwrap_or_else(|| format!("getelementptr (i8, ptr @cl.data, i64 {o})")));
            }
            I::Rt(d) => self.set(*d, "ptr", "@cl.rt"),
            // Only everyday builds can show the calls before a panic.
            I::Calls(d) | I::Frame(d) => self.set(*d, "i64", "0"),
            I::FnAddr(d, f) => self.set(*d, "ptr", &format!("@\"{}\"", self.m.funcs[*f as usize].name)),
            I::Tls(d) if self.m.os == Os::Arm64 && !own_tls(self.m) => {
                let t = self.res(*d, "ptr");
                w!(self, "  {t} = call ptr asm \"mrs $0, tpidr_el0\", \"=r\"() nounwind memory(read)");
                self.set(*d, "ptr", &t);
            }
            I::Tls(d) => {
                let t = self.res(*d, "ptr");
                w!(self, "  {t} = load ptr, {}, align 8", if own_tls(self.m) { "ptr @cl.tls" } else if self.m.os == Os::Windows { TEB_SLOT } else { "ptr addrspace(256) null" });
                self.set(*d, "ptr", &t);
            }
            I::SetTls(p) => {
                let p = self.pointer(*p);
                match self.m.os {
                    Os::Arm64 if !own_tls(self.m) => w!(self, "  call void asm sideeffect \"msr tpidr_el0, $0\", \"r,~{{memory}}\"(ptr {p}) nounwind"),
                    Os::Windows => w!(self, "  store volatile ptr {p}, {TEB_SLOT}, align 8"),
                    _ => w!(self, "  store ptr {p}, ptr @cl.tls, align 8"),
                }
            }
            I::CallPtr(d, f, a) => {
                let args: Vec<String> = a.iter().map(|(o, t, ptr)| if *ptr { format!("ptr {}", self.pointer(*o)) } else { format!("{} {}", ty(*t), self.val(*o, *t)) }).collect();
                let (f, args) = (self.pointer(O::V(*f)), args.join(", "));
                let ret = d.map(|d| self.t(d));
                let word = ret.map_or("void", ty);
                let (all, mut from) = (self.values, String::new());
                let guesses = guesses(all, a, ret);
                self.n += 1;
                let n = self.n;
                let mut call = |s: &mut Self, name: &str, at: &str| match ret {
                    Some(_) => {
                        let t = s.tmp();
                        w!(s, "  {t} = call {word} {name}({args})");
                        let _ = write!(from, "{}[ {t}, %{at} ]", if from.is_empty() { "" } else { ", " });
                    }
                    None => w!(s, "  call void {name}({args})"),
                };
                for g in guesses {
                    let c = self.tmp();
                    let name = format!("@\"{}\"", self.m.funcs[*g as usize].name);
                    w!(self, "  {c} = icmp eq ptr {f}, {name}\n  br i1 {c}, label %is{n}.{g}, label %not{n}.{g}\nis{n}.{g}:");
                    call(self, &name, &format!("is{n}.{g}"));
                    w!(self, "  br label %done{n}\nnot{n}.{g}:");
                }
                match guesses.last() {
                    None => self.call(*d, ret, &f, &[args], false),
                    Some(g) => {
                        call(self, &f, &format!("not{n}.{g}"));
                        w!(self, "  br label %done{n}\ndone{n}:");
                        if let Some(d) = d {
                            let t = self.res(*d, word);
                            w!(self, "  {t} = phi {word} {from}");
                            self.set(*d, word, &t);
                        }
                    }
                }
            }
            I::Atomic(op, d, p, a, b) => {
                let (p, t) = (self.pointer(O::V(*p)), self.res(*d, "i64"));
                match op {
                    AOp::Load => {
                        w!(self, "  {t} = load atomic i64, ptr {p} seq_cst, align 8");
                    }
                    AOp::Add | AOp::Swap => {
                        let x = self.val(*a, T::I64);
                        w!(self, "  {t} = atomicrmw {} ptr {p}, i64 {x} seq_cst", if *op == AOp::Add { "add" } else { "xchg" });
                    }
                    AOp::Cas => {
                        let (x, y, both) = (self.val(*a, T::I64), self.val(*b, T::I64), self.tmp());
                        w!(self, "  {both} = cmpxchg ptr {p}, i64 {x}, i64 {y} seq_cst seq_cst\n  {t} = extractvalue {{ i64, i1 }} {both}, 0");
                    }
                }
                self.set(*d, "i64", &t);
            }
            I::Switch(a, b) => {
                let (a, b) = (self.pointer(*a), self.pointer(*b));
                w!(self, "  call void @cl_switch(ptr {a}, ptr {b})");
            }
            I::Clone(d, a) if self.m.os == Os::Arm64 => {
                let args: Vec<String> = a.iter().map(|o| format!("i64 {}", self.val(*o, T::I64))).collect();
                let t = self.res(*d, "i64");
                // The last two come in another order than on x86-64.
                w!(self, "  {t} = call i64 asm sideeffect \"svc #0; cbnz x0, 1f; mov x29, xzr; mov x30, xzr; ldp x9, x0, [sp], #16; blr x9; brk #0; 1:\", \"={{x0}},{{x8}},{{x0}},{{x1}},{{x2}},{{x4}},~{{x9}},~{{memory}}\"(i64 220, {})", args.join(", "));
                self.set(*d, "i64", &t);
            }
            I::Clone(d, a) => {
                let args: Vec<String> = a.iter().map(|o| format!("i64 {}", self.val(*o, T::I64))).collect();
                let t = self.res(*d, "i64");
                w!(self, "  {t} = call i64 asm sideeffect \"syscall; testq %rax, %rax; jnz 1f; xorl %ebp, %ebp; popq %rax; popq %rdi; callq *%rax; ud2; 1:\", \"={{rax}},{{rax}},{{rdi}},{{rsi}},{{rdx}},{{r10}},~{{rcx}},~{{r11}},~{{flags}},~{{memory}}\"(i64 56, {})", args.join(", "));
                self.set(*d, "i64", &t);
            }
            I::Copy(a, b, n) => {
                let (p, q) = (self.addr(*a), self.addr(*b));
                w!(self, "  call void @llvm.memcpy.p0.p0.i64(ptr {p}, ptr {q}, i64 {n}, i1 false)");
            }
            I::Zero(a, n) => {
                let p = self.addr(*a);
                w!(self, "  call void @llvm.memset.p0.i64(ptr {p}, i8 0, i64 {n}, i1 false)");
            }
            I::MemCpy(a, b, n) | I::MemMove(a, b, n) => {
                let (p, q, n) = (self.pointer(*a), self.pointer(*b), self.val(*n, T::I64));
                let f = if matches!(i, I::MemCpy(..)) { "memcpy" } else { "memmove" };
                w!(self, "  call void @llvm.{f}.p0.p0.i64(ptr {p}, ptr {q}, i64 {n}, i1 false)");
            }
            I::MemSet(a, b, n) => {
                let (p, b, n, t) = (self.pointer(*a), self.val(*b, T::I64), self.val(*n, T::I64), self.tmp());
                w!(self, "  {t} = trunc i64 {b} to i8\n  call void @llvm.memset.p0.i64(ptr {p}, i8 {t}, i64 {n}, i1 false)");
            }
            // Neither NaN nor the sign of zeros matters here, see src/quicken.rs.
            I::Call(Some(d), f, a) if self.f.loose.contains(d) => {
                let t = self.t(*d);
                let (n, x, y, c, r) = (ty(t), self.val(a[0], t), self.val(a[1], t), self.tmp(), self.tmp());
                let (l, g) = if base(&self.m.funcs[*f as usize]) == "min" { (&y, &x) } else { (&x, &y) };
                w!(self, "  {c} = fcmp nnan nsz olt {n} {l}, {g}\n  {r} = select nnan nsz i1 {c}, {n} {y}, {n} {x}");
                self.set(*d, n, &r);
            }
            I::Call(d, f, a) => {
                let g = &self.m.funcs[*f as usize];
                let args: Vec<String> = a.iter().zip(&g.params).map(|(o, (p, at))| match at {
                    PAttr::Plain => {
                        let t = g.vt[*p as usize];
                        format!("{} {}", ty(t), self.val(*o, t))
                    }
                    _ => format!("ptr {}", self.pointer(*o)),
                }).collect();
                self.call(*d, g.ret, &format!("@\"{}\"", g.name), &args, saves(self.m, g));
            }
            I::Ext(d, f, a) => {
                let e = &self.m.exts[*f as usize];
                let split = !e.parts.is_empty();
                let args: Vec<String> = a[split as usize..].iter().zip(&e.params).enumerate().map(|(i, (o, p))| {
                    let v = match p {
                        Pass::T(_) if i == 0 && e.fills > 0 => self.pointer(*o),
                        Pass::T(t) | Pass::Signed(t) => self.val(*o, *t),
                        Pass::Bytes(_) => self.pointer(*o),
                        Pass::Group(t, n) => {
                            let (p, v) = (self.pointer(*o), self.tmp());
                            w!(self, "  {v} = load [{n} x {}], ptr {p}, align 8", ty(*t));
                            v
                        }
                    };
                    format!("{} {v}", c_param(e, i))
                }).collect();
                let name = match e.open {
                    // The full type is needed to tell which arguments are extra.
                    Some(n) => {
                        let ps: Vec<String> = e.params[..n].iter().map(|p| match p { Pass::T(t) | Pass::Signed(t) => ty(*t).into(), Pass::Bytes(_) => "ptr".into(), Pass::Group(t, n) => format!("[{n} x {}]", ty(*t)) }).chain(["...".into()]).collect();
                        format!("({}) @{}", ps.join(", "), c_name(self.m, e))
                    }
                    None => format!("@{}", c_name(self.m, e)),
                };
                if split {
                    let (t, p) = (self.tmp(), self.pointer(a[0]));
                    w!(self, "  {t} = call {} {name}({})", c_ret(e), args.join(", "));
                    for (i, (k, to)) in e.parts.iter().enumerate() {
                        let (mut x, at) = (t.clone(), self.tmp());
                        if e.parts.len() > 1 {
                            x = self.tmp();
                            w!(self, "  {x} = extractvalue {} {t}, {i}", c_ret(e));
                        }
                        w!(self, "  {at} = getelementptr i8, ptr {p}, i64 {to}\n  store {} {x}, ptr {at}, align 1", ty(*k));
                    }
                    return;
                }
                self.call(*d, e.ret, &name, &args, false);
            }
            I::Asm(n, p) => {
                let p = self.pointer(O::V(*p));
                w!(self, "  call {} void @cl.asm.{n}(ptr {p})", if self.m.os == Os::Windows { "x86_64_sysvcc" } else { "ccc" });
            }
            I::Sys(d, a) if self.m.kind == Kind::Bare => {
                let mut args: Vec<String> = a.iter().map(|o| format!("i64 {}", self.val(*o, T::I64))).collect();
                args.resize(7, "i64 0".into());
                let t = self.res(*d, "i64");
                w!(self, "  {t} = call i64 @{SYSTEM}({})", args.join(", "));
                self.set(*d, "i64", &t);
            }
            I::Sys(d, a) if self.m.os == Os::Wasm => {
                let (x, y, z, t) = (self.val(a[1], T::I64), self.tmp(), self.tmp(), self.res(*d, "i64"));
                w!(self, "  {y} = trunc i64 {x} to i32\n  {z} = call i32 @llvm.wasm.memory.grow.i32(i32 0, i32 {y})\n  {t} = sext i32 {z} to i64");
                self.set(*d, "i64", &t);
            }
            I::Sys(d, a) if self.m.os == Os::Arm64 => {
                let args: Vec<String> = a.iter().map(|o| format!("i64 {}", self.val(*o, T::I64))).collect();
                let regs: String = (0..a.len() - 1).map(|i| format!(",{{x{i}}}")).collect();
                let t = self.res(*d, "i64");
                w!(self, "  {t} = call i64 asm sideeffect \"svc #0\", \"={{x0}},{{x8}}{regs},~{{memory}}\"({})", args.join(", "));
                self.set(*d, "i64", &t);
            }
            I::Sys(d, a) => {
                let regs = ["{rax}", "{rdi}", "{rsi}", "{rdx}", "{r10}", "{r8}", "{r9}"];
                let args: Vec<String> = a.iter().map(|o| format!("i64 {}", self.val(*o, T::I64))).collect();
                let t = self.res(*d, "i64");
                w!(self, "  {t} = call i64 asm sideeffect \"syscall\", \"={{rax}},{},~{{rcx}},~{{r11}},~{{memory}}\"({})", regs[..a.len()].join(","), args.join(", "));
                self.set(*d, "i64", &t);
            }
        }
    }
    fn call(&mut self, d: Option<V>, ret: Option<T>, name: &str, args: &[String], saves: bool) {
        let args = args.join(", ");
        let (call, how) = if saves { ("call preserve_mostcc", " cold") } else { ("call", "") };
        match ret {
            Some(r) => {
                let t = match d {
                    Some(d) => self.res(d, ty(r)),
                    None => self.tmp(),
                };
                w!(self, "  {t} = {call} {} {name}({args}){how}", ty(r));
                if let Some(d) = d {
                    self.set(d, ty(r), &t);
                }
            }
            None => {
                w!(self, "  {call} void {name}({args}){how}");
            }
        }
    }
}

/// Stand in the source and in src/memory_avx2.s for the size beyond which copies go past
/// the cache. LLVM makes "more than n" into "n + 1 or more".
#[cfg(test)]
const PAST_CACHE: &str = "305419896";
const PAST_CACHE_ASM: &str = "305419897";

#[cfg(test)]
mod tests {
    /// Otherwise the size would stay the one that stands there for it.
    #[test]
    fn past_cache_is_found() {
        assert_eq!(include_str!("memory_avx2.s").matches(super::PAST_CACHE_ASM).count(), 1);
    }
    /// Writes src/memory_*.s again. To be run after changing `helpers`:
    /// cargo test --bins write_memory -- --ignored
    #[test]
    #[ignore]
    fn write_memory() {
        for (name, cpu, past) in [("avx2", "x86-64-v3", Some(super::PAST_CACHE)), ("sse2", "x86-64", None)] {
            let ir = std::env::temp_dir().join(format!("claudium-memory-{}.ll", std::process::id()));
            std::fs::write(&ir, super::helpers(super::Os::Linux, past)).unwrap();
            let march = format!("-march={cpu}");
            let args = ["--target=x86_64-linux-gnu", march.as_str(), "-O2", "-ffunction-sections", "-Wno-override-module", "-S", "-o", "-"];
            let made = std::process::Command::new("clang").args(args).arg(&ir).output().unwrap();
            std::fs::remove_file(&ir).unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            let text = String::from_utf8(made.stdout).unwrap();
            let skip = ["#", ".file", ".ident", ".addrsig", ".cfi", ".prefalign", ".section\t\".note"];
            let lines = text.lines().map(|l| l.split('#').next().unwrap().trim_end()).filter(|l| !l.is_empty() && !skip.iter().any(|s| l.trim_start().starts_with(s)));
            // Other names than LLVM gives to the labels of the program.
            let text = lines.collect::<Vec<_>>().join("\n").replace(".LBB", ".Lmemory").replace(".Lfunc", ".Lmemory_f");
            let head = "# Made by the test `write_memory` in llvm.rs. Do not edit.\n";
            assert_eq!(text.matches(super::PAST_CACHE_ASM).count(), past.map_or(0, |_| 1));
            std::fs::write(format!("{}/src/memory_{name}.s", env!("CARGO_MANIFEST_DIR")), format!("{head}{text}\n")).unwrap();
        }
    }
}
