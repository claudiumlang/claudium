//! The small typed IR both backends consume. Virtual registers may be assigned
//! more than once; structs, lists and other large values live in stack slots.
use crate::ast::{Pos, Sym};
pub type V = u32;
pub type B = u32;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum T {
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
}
impl T {
    pub fn float(self) -> bool {
        matches!(self, T::F32 | T::F64)
    }
    pub fn size(self) -> u32 {
        match self {
            T::I8 => 1,
            T::I16 => 2,
            T::I32 | T::F32 => 4,
            T::I64 | T::F64 => 8,
        }
    }
}

/// Operand: a register, or an integer constant.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum O {
    V(V),
    C(i64),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Base {
    V(V),
    Slot(u32),
}
/// base + index * scale + off
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Addr {
    pub base: Base,
    pub idx: Option<(V, u8)>,
    pub off: i32,
}
impl Addr {
    pub fn v(v: V) -> Addr {
        Addr { base: Base::V(v), idx: None, off: 0 }
    }
    pub fn plus(self, o: u32) -> Addr {
        Addr { off: self.off + o as i32, ..self }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Add,
    Sub,
    Mul,
    SDiv,
    UDiv,
    SRem,
    URem,
    And,
    Or,
    Xor,
    Shl,
    LShr,
    AShr,
    /// And, where the second number has all bits set or none. For answers that the CPU
    /// cannot guess: LLVM makes no jump of it.
    Pick,
    /// The upper half of the product of two u64.
    MulHi,
    /// How many zero bits are below or above all others in a u64 that is not 0. The second
    /// operand has no meaning.
    Low0,
    High0,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FOp {
    Add,
    Sub,
    Mul,
    Div,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FUn {
    Neg,
    Abs,
    Sqrt,
    Floor,
    Ceil,
    Trunc,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cc {
    Eq,
    Ne,
    Slt,
    Sle,
    Sgt,
    Sge,
    Ult,
    Ule,
    Ugt,
    Uge,
}

/// All are full barriers on 8 bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AOp {
    Load,
    Add,
    Swap,
    /// Stores the second operand if the memory equals the first.
    Cas,
}

/// Work on each lane of a vector. Vectors live in memory; LLVM moves them into
/// registers by itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum VOp {
    Bin(Op),
    FBin(FOp),
    FUn(FUn),
    /// Lanes of the result have the same size, and are -1 or 0.
    Cmp(Cc),
    FCmp(Cc),
    /// To this type. The flag means signed.
    Cast(T, bool),
}

#[derive(Clone, Debug)]
pub enum I {
    /// Operation, type of the lanes read, how many, result, both operands. The
    /// addresses have no index.
    Vec(VOp, T, u32, Addr, Addr, Addr),
    Mov(V, O),
    /// Raw bits of an f32 or f64.
    FConst(V, u64),
    Bin(Op, V, O, O),
    FBin(FOp, V, V, V),
    FUn(FUn, V, V),
    Cmp(Cc, T, V, O, O),
    FCmp(Cc, V, V, V),
    /// Converts between the two registers' types. The flag means signed.
    /// Float to integer saturates, and NaN gives 0.
    Cast(V, V, bool),
    /// Same bits, other register class.
    Bits(V, V),
    Load(V, Addr),
    Store(T, Addr, O),
    /// The same for memory that others watch: never left out, moved or joined.
    Peek(V, Addr),
    /// From what a comparison of this many lanes of this type gave: bit k tells whether it
    /// holds for lane k. Not for I16. The address has no index.
    Mask(V, T, u32, Addr),
    Poke(T, Addr, O),
    /// Brings this memory into the cache, as it is needed soon. Any address will do.
    Fetch(Addr),
    /// The same number in this many lanes, 16 bytes or more. The address has no index.
    Fill(T, u32, Addr, O),
    /// Runs one of `Module::asms` on the values at this address.
    Asm(u32, V),
    Lea(V, Addr),
    /// Address of a byte offset in the read-only data.
    Data(V, u32),
    /// Address of the zeroed global runtime state.
    Rt(V),
    /// Where the current function's return address is, or 0.
    Frame(V),
    /// What `dwarf::calls` made, or 0.
    Calls(V),
    Copy(Addr, Addr, u32),
    Zero(Addr, u32),
    MemCpy(O, O, O),
    MemMove(O, O, O),
    MemSet(O, O, O),
    Call(Option<V>, u32, Vec<O>),
    Ext(Option<V>, u32, Vec<O>),
    Sys(V, Vec<O>),
    /// Address of a function's code.
    FnAddr(V, u32),
    /// Calls the code at an address. The flags mark arguments that are
    /// addresses in the callee's own declaration; the types are the callee's.
    CallPtr(Option<V>, V, Vec<(O, T, bool)>),
    /// Address of this thread's runtime state.
    Tls(V),
    /// Makes this the state of the current thread. Only for `Kind::Library`.
    SetTls(O),
    /// Reads or changes shared memory; gives the value from before.
    Atomic(AOp, V, V, O, O),
    /// Starts a thread: flags, stack, two places for its number. On top of the
    /// new stack are the address of its function and that function's argument.
    /// Goes on with another stack: its place is at the second address, that of the
    /// one left goes to the first.
    Switch(O, O),
    Clone(V, Vec<O>),
}
#[derive(Clone, Debug)]
pub enum Term {
    None,
    Jmp(B),
    Br(V, B, B),
    Ret(Option<O>),
    Unreachable,
}
#[derive(Clone, Debug)]
pub struct Block {
    pub ins: Vec<I>,
    /// From which instruction on a place in the source applies.
    pub at: Vec<(u32, Pos)>,
    pub term: Term,
    pub depth: u32,
    pub cold: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PAttr {
    Plain,
    /// Pointer nothing else writes through during the call, with size and alignment.
    Read(u32, u32),
    /// The same, of a list or text.
    List,
    /// Pointer nothing else uses during the call.
    Excl(u32, u32),
    /// Address of the items of a list that nobody changes during the call, see `thin`.
    Items,
    /// An address about which nothing is known.
    Address,
}
/// Where the value of a variable is.
#[derive(Clone, Copy, Debug)]
pub enum At {
    V(V),
    M(Addr),
    /// In pieces.
    Apart,
}
/// A variable, for debuggers.
#[derive(Clone, Copy, Debug)]
pub struct Var {
    pub name: Sym,
    /// Position in `Module::shapes`.
    pub shape: u32,
    pub at: At,
    pub param: bool,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    /// Names from here on are forgotten at the `Close` that belongs to this.
    Open,
    Close,
    /// The variable at this position in `Func::vars` has its value from here on.
    Var(u32),
}
/// A type, for debuggers. Numbers are positions in `Module::shapes`.
pub struct Shape {
    pub name: String,
    pub size: u32,
    pub k: ShapeK,
}
pub enum ShapeK {
    /// What DWARF calls its encoding.
    Number(u8),
    /// Of a value of this type, or of anything.
    Address(Option<u32>),
    Array(u32, u64),
    /// Names, types and where they are. The flag is for unions, where that is 0 for all.
    Fields(Vec<(&'static str, u32, u32)>, bool),
    /// Enums without data.
    Names(Vec<&'static str>),
    /// Enums with data: a u32 (the first number) that says which of these it is. Their
    /// types include that u32.
    Variants(u32, Vec<(&'static str, u32)>),
}

#[derive(Clone, Debug, Default)]
pub struct Func {
    pub name: String,
    /// Comes from a library file.
    pub lib: bool,
    /// Something in it can be seen as several types: a union, or the memory behind a `view`.
    pub raw: bool,
    /// Called by C, under its own name.
    pub export: bool,
    pub params: Vec<(V, PAttr)>,
    pub ret: Option<T>,
    pub noreturn: bool,
    pub vt: Vec<T>,
    /// (size, align)
    pub slots: Vec<(u32, u32)>,
    pub blocks: Vec<Block>,
    /// Blocks in layout order.
    pub order: Vec<B>,
    /// The same blocks in source order, where panic blocks sit by their checks.
    pub scan: Vec<B>,
    /// Results of calls of `min` and `max` for floats that may ignore NaN and the sign of
    /// zeros. Only for release builds.
    pub loose: Vec<V>,
    /// For debuggers: the type of a result that fits in a register, all variables, and
    /// where they start and end, in the order of `scan`: block, instruction, what.
    pub gives: Option<u32>,
    pub vars: Vec<Var>,
    pub marks: Vec<(B, u32, Mark)>,
}
/// A comparison at the end of a block that decides where it goes on.
#[derive(Clone, Copy, PartialEq)]
pub struct Test {
    pub how: (Cc, T, O, O),
    pub yes: B,
    pub no: B,
}
impl Block {
    pub fn test(&self) -> Option<Test> {
        match (self.ins.last(), &self.term) {
            (Some(I::Cmp(c, t, d, x, y)), Term::Br(v, yes, no)) if d == v => Some(Test { how: (*c, *t, *x, *y), yes: *yes, no: *no }),
            _ => None,
        }
    }
}
/// How C gets an argument.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pass {
    T(T),
    /// An i8 or i16, which C expects widened to 32 bits with its sign.
    Signed(T),
    /// The operand is the address of this many bytes, which are copied to the
    /// stack.
    Bytes(u32),
    /// The operand is the address of this many numbers, which stay together: all in
    /// registers or all on the stack.
    Group(T, u32),
}
#[derive(Clone, PartialEq)]
pub struct ExtFn {
    pub name: String,
    /// The library it was declared for.
    pub lib: String,
    pub params: Vec<Pass>,
    pub ret: Option<T>,
    /// For structs that come back in registers: the type of each, and where it
    /// belongs. The first operand of the call is then the address of the struct.
    pub parts: Vec<(T, u32)>,
    /// If not 0, the first parameter is where to put a struct of this size, which
    /// comes back in memory.
    pub fills: u32,
    /// For functions with `...`: how many parameters come before it.
    pub open: Option<usize>,
}
/// Assembly code with the registers to set before it, and to read after it.
/// Compiled to a function that takes the address of all their values, 8 bytes
/// each, first those to set.
#[derive(Clone)]
pub struct AsmFn {
    pub code: String,
    pub ins: Vec<String>,
    pub outs: Vec<String>,
    pub ready: Vec<u8>,
}
/// An address stored in the data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rel {
    Fn(u32),
    /// Position in the data.
    Data(u32),
}
#[derive(Default)]
pub struct Module {
    pub funcs: Vec<Func>,
    pub main: u32,
    pub data: Vec<u8>,
    /// Where texts begin in there and how long they are, in this order.
    pub texts: Vec<(u32, u32)>,
    /// Where the data holds addresses, 8 bytes each, zero in `data` itself.
    pub relocs: Vec<(u32, Rel)>,
    pub exts: Vec<ExtFn>,
    pub asms: Vec<AsmFn>,
    pub libs: Vec<String>,
    /// Each thread has its own runtime state, found through the gs register.
    pub threads: bool,
    pub kind: Kind,
    pub os: Os,
    /// Names of the source files.
    pub files: Vec<String>,
    /// This is a release build.
    pub optimized: bool,
    /// Generic functions of the program that nobody calls, so that nothing in them was checked.
    pub unchecked: Vec<(String, Pos)>,
    /// Include what debuggers and profilers read.
    pub debug: bool,
    /// Also what they need to show variables, which keep their values until their names end.
    pub vars: bool,
    pub shapes: Vec<Shape>,
    /// What a C program that uses this library needs to know.
    pub header: String,
}
impl Module {
    /// The text at this place of the data, if there is one.
    pub fn text(&self, at: u32) -> Option<&[u8]> {
        let i = self.texts.binary_search_by_key(&at, |t| t.0).ok()?;
        self.data.get(at as usize..(at + self.texts[i].1) as usize)
    }
}
/// The system a program is for. All but the first are built by LLVM only, and
/// have a file in `std/os` that answers in place of Linux on x86-64.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Os {
    #[default]
    Linux,
    Arm64,
    Windows,
    Wasm,
    MacArm,
    MacX64,
}
impl Os {
    /// The one that this compiler runs on.
    pub const HERE: Os = if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") { Os::MacArm } else { Os::MacX64 }
    } else if cfg!(target_arch = "aarch64") {
        Os::Arm64
    } else {
        Os::Linux
    };
    pub fn arm(self) -> bool {
        matches!(self, Os::Arm64 | Os::MacArm)
    }
    pub fn mac(self) -> bool {
        matches!(self, Os::MacArm | Os::MacX64)
    }
}
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Kind {
    #[default]
    Program,
    /// A `.so` file. Threads that were made elsewhere call into it, so the
    /// state of each is in an ordinary thread-local variable.
    Library,
    /// An object file for something without an operating system. What would be
    /// a system call calls the function `claudium_system` instead.
    Bare,
}
pub const RT_SIZE: u32 = 1 << 17;

pub fn succs(t: &Term) -> [Option<B>; 2] {
    match *t {
        Term::Jmp(b) => [Some(b), None],
        Term::Br(_, a, b) => [Some(a), Some(b)],
        _ => [None, None],
    }
}

impl I {
    pub fn def(&self) -> Option<V> {
        use I::*;
        match self {
            Mov(d, _) | FConst(d, _) | Bin(_, d, ..) | FBin(_, d, ..) | FUn(_, d, _) | Cmp(_, _, d, ..)
            | FCmp(_, d, ..) | Cast(d, ..) | Bits(d, _) | Load(d, _) | Peek(d, _) | Mask(d, ..) | Lea(d, _) | Data(d, _) | Rt(d) | Frame(d) | Calls(d) | Sys(d, _)
            | FnAddr(d, _) | Tls(d) | Atomic(_, d, ..) | Clone(d, _) => Some(*d),
            Call(d, ..) | Ext(d, ..) | CallPtr(d, ..) => *d,
            Store(..) | Fill(..) | Fetch(_) | SetTls(_) | Switch(..) | Poke(..) | Asm(..) | Vec(..) | Copy(..) | Zero(..) | MemCpy(..) | MemMove(..) | MemSet(..) => None,
        }
    }
    pub fn uses(&self, f: &mut impl FnMut(V)) {
        use I::*;
        let mut o = |o: &O| {
            if let O::V(v) = o {
                f(*v)
            }
        };
        fn ad(a: &Addr, o: &mut impl FnMut(&O)) {
            if let Base::V(v) = a.base {
                o(&O::V(v));
            }
            if let Some((v, _)) = a.idx {
                o(&O::V(v));
            }
        }
        match self {
            Switch(a, b) => {
                o(a);
                o(b);
            }
            Mov(_, a) | SetTls(a) => o(a),
            Bin(_, _, a, b) | Cmp(_, _, _, a, b) => {
                o(a);
                o(b);
            }
            FBin(_, _, a, b) | FCmp(_, _, a, b) => {
                o(&O::V(*a));
                o(&O::V(*b));
            }
            FUn(_, _, a) | Cast(_, a, _) | Bits(_, a) => o(&O::V(*a)),
            Load(_, a) | Peek(_, a) | Mask(.., a) | Lea(_, a) | Fetch(a) | Zero(a, _) => ad(a, &mut o),
            Asm(_, p) => o(&O::V(*p)),
            Store(_, a, s) | Poke(_, a, s) | Fill(_, _, a, s) => {
                ad(a, &mut o);
                o(s);
            }
            Copy(a, b, _) => {
                ad(a, &mut o);
                ad(b, &mut o);
            }
            Vec(_, _, _, d, a, b) => [d, a, b].into_iter().for_each(|a| ad(a, &mut o)),
            MemCpy(a, b, c) | MemMove(a, b, c) | MemSet(a, b, c) => {
                o(a);
                o(b);
                o(c);
            }
            Call(_, _, v) | Ext(_, _, v) | Sys(_, v) | Clone(_, v) => v.iter().for_each(o),
            CallPtr(_, f, v) => {
                o(&O::V(*f));
                v.iter().for_each(|a| o(&a.0));
            }
            Atomic(_, _, p, a, b) => {
                o(&O::V(*p));
                o(a);
                o(b);
            }
            FConst(..) | Data(..) | Rt(_) | FnAddr(..) | Tls(_) | Frame(_) | Calls(_) => {}
        }
    }
    /// Shows every register, operand and slot of the instruction, to be replaced.
    pub fn change(&mut self, f: &mut impl FnMut(Piece)) {
        use I::*;
        let ad = |a: &mut Addr, f: &mut dyn FnMut(Piece)| {
            match &mut a.base {
                Base::V(v) => f(Piece::Use(v)),
                Base::Slot(s) => f(Piece::Slot(s)),
            }
            if let Some((v, _)) = &mut a.idx {
                f(Piece::Use(v));
            }
        };
        match self {
            Switch(a, b) => {
                f(Piece::Val(a));
                f(Piece::Val(b));
            }
            SetTls(a) => f(Piece::Val(a)),
            Mov(d, a) => {
                f(Piece::Val(a));
                f(Piece::Def(d));
            }
            Bin(_, d, a, b) | Cmp(_, _, d, a, b) => {
                f(Piece::Val(a));
                f(Piece::Val(b));
                f(Piece::Def(d));
            }
            FBin(_, d, a, b) | FCmp(_, d, a, b) => {
                f(Piece::Use(a));
                f(Piece::Use(b));
                f(Piece::Def(d));
            }
            FUn(_, d, a) | Cast(d, a, _) | Bits(d, a) => {
                f(Piece::Use(a));
                f(Piece::Def(d));
            }
            Load(d, a) | Peek(d, a) | Mask(d, .., a) | Lea(d, a) => {
                ad(a, f);
                f(Piece::Def(d));
            }
            Fetch(a) | Zero(a, _) => ad(a, f),
            Asm(_, p) => f(Piece::Use(p)),
            Store(_, a, s) | Poke(_, a, s) | Fill(_, _, a, s) => {
                ad(a, f);
                f(Piece::Val(s));
            }
            Copy(a, b, _) => {
                ad(a, f);
                ad(b, f);
            }
            Vec(_, _, _, d, a, b) => [d, a, b].into_iter().for_each(|a| ad(a, f)),
            MemCpy(a, b, c) | MemMove(a, b, c) | MemSet(a, b, c) => [a, b, c].into_iter().for_each(|o| f(Piece::Val(o))),
            Call(d, _, v) | Ext(d, _, v) => {
                v.iter_mut().for_each(|o| f(Piece::Val(o)));
                d.iter_mut().for_each(|d| f(Piece::Def(d)));
            }
            Sys(d, v) | Clone(d, v) => {
                v.iter_mut().for_each(|o| f(Piece::Val(o)));
                f(Piece::Def(d));
            }
            CallPtr(d, p, v) => {
                f(Piece::Use(p));
                v.iter_mut().for_each(|a| f(Piece::Val(&mut a.0)));
                d.iter_mut().for_each(|d| f(Piece::Def(d)));
            }
            Atomic(_, d, p, a, b) => {
                f(Piece::Use(p));
                f(Piece::Val(a));
                f(Piece::Val(b));
                f(Piece::Def(d));
            }
            FConst(d, _) | Data(d, _) | Rt(d) | FnAddr(d, _) | Tls(d) | Frame(d) | Calls(d) => f(Piece::Def(d)),
        }
    }
    pub fn addrs(&self, f: &mut impl FnMut(&Addr)) {
        use I::*;
        match self {
            Load(_, a) | Peek(_, a) | Mask(.., a) | Lea(_, a) | Fetch(a) | Zero(a, _) | Store(_, a, _) | Poke(_, a, _) | Fill(_, _, a, _) => f(a),
            Copy(a, b, _) => {
                f(a);
                f(b);
            }
            Vec(_, _, _, d, a, b) => [d, a, b].into_iter().for_each(f),
            _ => {}
        }
    }
    pub fn each_addr(&mut self, f: &mut impl FnMut(&mut Addr)) {
        use I::*;
        match self {
            Load(_, a) | Peek(_, a) | Mask(.., a) | Lea(_, a) | Fetch(a) | Zero(a, _) | Store(_, a, _) | Poke(_, a, _) | Fill(_, _, a, _) => f(a),
            Copy(a, b, _) => {
                f(a);
                f(b);
            }
            Vec(_, _, _, d, a, b) => [d, a, b].into_iter().for_each(f),
            _ => {}
        }
    }
}
/// A piece of an instruction, for `I::change`.
pub enum Piece<'a> {
    Def(&'a mut V),
    /// May be a constant as well.
    Val(&'a mut O),
    /// Must stay a register.
    Use(&'a mut V),
    Slot(&'a mut u32),
}

/// The type of a mask's lanes for vectors with lanes of type `t`.
pub fn mask_of(t: T) -> T {
    match t {
        T::F32 => T::I32,
        T::F64 => T::I64,
        t => t,
    }
}
/// Replaces the vector operations for which `keep` says no by one operation
/// for each lane.
pub fn split_lanes(f: &mut Func, keep: impl Fn(VOp, T) -> bool) {
    for (n, b) in f.blocks.iter_mut().enumerate() {
        if !b.ins.iter().any(|i| matches!(i, I::Vec(op, t, ..) if !keep(*op, *t))) {
            continue;
        }
        let mut at = std::mem::take(&mut b.at).into_iter().peekable();
        let mut marks = f.marks.iter_mut().filter(|m| m.0 == n as B).peekable();
        for (k, i) in std::mem::take(&mut b.ins).into_iter().enumerate() {
            while let Some((_, p)) = at.next_if(|a| a.0 as usize <= k) {
                b.at.push((b.ins.len() as u32, p));
            }
            while let Some(m) = marks.next_if(|m| m.1 as usize <= k) {
                m.1 = b.ins.len() as u32;
            }
            let (op, t, n, d, x, y) = match i {
                I::Vec(op, t, n, d, x, y) if !keep(op, t) => (op, t, n, d, x, y),
                i => {
                    b.ins.push(i);
                    continue;
                }
            };
            let mut v = |t: T| {
                f.vt.push(t);
                f.vt.len() as V - 1
            };
            let to = match op {
                VOp::Cmp(_) | VOp::FCmp(_) => mask_of(t),
                VOp::Cast(to, _) => to,
                _ => t,
            };
            for k in 0..n {
                let (p, q, r) = (v(t), v(t), v(to));
                b.ins.push(I::Load(p, x.plus(k * t.size())));
                b.ins.push(I::Load(q, y.plus(k * t.size())));
                let (l, m) = (O::V(p), O::V(q));
                match op {
                    VOp::Bin(op) => b.ins.push(I::Bin(op, r, l, m)),
                    VOp::FBin(op) => b.ins.push(I::FBin(op, r, p, q)),
                    VOp::FUn(op) => b.ins.push(I::FUn(op, r, p)),
                    VOp::Cast(..) if to == t => b.ins.push(I::Mov(r, l)),
                    VOp::Cast(_, s) => b.ins.push(I::Cast(r, p, s)),
                    VOp::Cmp(_) | VOp::FCmp(_) => {
                        let (yes, wide) = (v(T::I8), v(to));
                        b.ins.push(match op {
                            VOp::Cmp(c) => I::Cmp(c, t, yes, l, m),
                            VOp::FCmp(c) => I::FCmp(c, yes, p, q),
                            _ => unreachable!(),
                        });
                        b.ins.push(if to == T::I8 { I::Mov(wide, O::V(yes)) } else { I::Cast(wide, yes, false) });
                        b.ins.push(I::Bin(Op::Sub, r, O::C(0), O::V(wide)));
                    }
                }
                b.ins.push(I::Store(to, d.plus(k * to.size()), O::V(r)));
            }
        }
        marks.for_each(|m| m.1 = b.ins.len() as u32);
    }
}

/// Drops blocks that cannot be reached and moves cold ones to the end.
pub fn tidy(f: &mut Func) {
    let mut seen = vec![false; f.blocks.len()];
    let mut work = vec![f.order[0]];
    while let Some(b) = work.pop() {
        if std::mem::replace(&mut seen[b as usize], true) {
            continue;
        }
        work.extend(succs(&f.blocks[b as usize].term).into_iter().flatten());
    }
    // What starts or ends in a block that is dropped does so where the next one starts.
    if !f.marks.is_empty() {
        let last = f.order.iter().rev().find(|b| seen[**b as usize]).map_or(0, |b| *b);
        let mut next = (last, f.blocks[last as usize].ins.len() as u32);
        let mut to = vec![next; f.blocks.len()];
        for b in f.order.iter().rev() {
            if seen[*b as usize] {
                next = (*b, 0);
            }
            to[*b as usize] = next;
        }
        f.marks.retain_mut(|m| {
            if seen[m.0 as usize] {
                return true;
            }
            (m.0, m.1) = to[m.0 as usize];
            !matches!(m.2, Mark::Var(_))
        });
    }
    f.order.retain(|b| seen[*b as usize]);
    f.scan = f.order.clone();
    let first = f.order[0];
    f.order.sort_by_key(|b| *b != first && f.blocks[*b as usize].cold);
}
