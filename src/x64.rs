//! Everyday backend: IR straight to x86-64 machine code.
//!
//! Every register of the IR gets one home for its whole life, a CPU register or
//! a stack slot, picked by a linear scan that keeps values used in loops in
//! registers. rax, rcx, rdx, xmm14 and xmm15 are never homes: instruction
//! selection uses them freely.
use crate::ast::Pos;
use crate::ir::*;

pub mod vars;

const RAX: u8 = 0;
const RCX: u8 = 1;
const RDX: u8 = 2;
const RBX: u8 = 3;
const RSP: u8 = 4;
const RBP: u8 = 5;
const RSI: u8 = 6;
const RDI: u8 = 7;
const FA: u8 = 15;
const FB: u8 = 14;
/// Lost across calls, then kept across calls.
const INT_REGS: [u8; 12] = [RSI, RDI, 8, 9, 10, 11, RBX, RBP, 12, 13, 14, 15];
const KEPT: usize = 6;
const ARGS: [u8; 6] = [RDI, RSI, RDX, RCX, 8, 9];
const SYS_ARGS: [u8; 6] = [RDI, RSI, RDX, 10, 8, 9];
/// C expects integers below 32 bits widened: which, and whether with a sign.
fn small(p: &Pass) -> Option<(T, bool)> {
    match p {
        Pass::T(t @ (T::I8 | T::I16)) => Some((*t, false)),
        Pass::Signed(t) => Some((*t, true)),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Home {
    None,
    R(u8),
    X(u8),
    /// Offset from rsp.
    S(i32),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Rm {
    R(u8),
    M(u8, Option<(u8, u8)>, i32),
    Rip(Target),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Fn(u32),
    Data(u32),
    Rt,
    Ext(u32),
    /// memcpy, memmove, memset
    Help(u8),
    /// Library start function of C programs.
    LibcStart,
    Asm(u32),
    Calls,
}
/// A finished function: where it starts, where its stack space is reserved, where
/// its own code begins, its `ret` instructions, and where it ends.
pub struct Info {
    pub f: u32,
    pub start: u32,
    pub lowered: u32,
    pub body: u32,
    pub rets: Vec<u32>,
    pub end: u32,
    pub frame: u32,
    /// Registers of the caller and where they are kept.
    pub saved: Vec<(u8, i32)>,
    /// Where its variables start in `Code::vars`, and its marks, with one more for its end.
    pub vars: u32,
    pub marks: u32,
}
#[derive(Default)]
pub struct Code {
    pub b: Vec<u8>,
    /// (where, what it refers to, bytes between the field and the next instruction)
    pub fix: Vec<(u32, Target, u8)>,
    pub fns: Vec<u32>,
    pub help: [u32; 3],
    pub asms: Vec<u32>,
    /// Whether to fill in these two.
    pub notes: bool,
    pub infos: Vec<Info>,
    /// From which byte on a place in the source applies.
    pub lines: Vec<(u32, Pos)>,
    pub vars: vars::Vars,
}

pub fn compile(m: &Module) -> Code {
    let mut c = Code { notes: true, ..Code::default() };
    let dynamic = !m.libs.is_empty();
    // Program start.
    if dynamic {
        c.op(None, true, &[0x89], RDX, Rm::R(9));
        let at = c.b.len();
        c.op(None, true, &[0x8D], RDI, Rm::Rip(Target::Fn(0)));
        c.op(None, true, &[0x8B], RSI, Rm::M(RSP, None, 0));
        c.op(None, true, &[0x8D], RDX, Rm::M(RSP, None, 8));
        c.op(None, false, &[0x31], RCX, Rm::R(RCX));
        c.op(None, false, &[0x31], 8, Rm::R(8));
        c.b.extend([0x48, 0x83, 0xE4, 0xF0, 0x50, 0x54]); // align the stack; push rax; push rsp
        c.op(None, false, &[0xFF], 2, Rm::Rip(Target::LibcStart));
        c.b.push(0xF4);
        // C passes argc as 32 bits.
        let stub = c.b.len();
        c.op(None, true, &[0x63], RDI, Rm::R(RDI));
        c.b.push(0xE9);
        c.fix.push((c.b.len() as u32, Target::Fn(m.main), 0));
        c.b.extend([0; 4]);
        c.fix.remove(0);
        let d = stub as i32 - (at as i32 + 7);
        c.b[at + 3..at + 7].copy_from_slice(&d.to_le_bytes());
    } else {
        c.op(None, false, &[0x31], RBP, Rm::R(RBP));
        c.op(None, true, &[0x8B], RDI, Rm::M(RSP, None, 0));
        c.op(None, true, &[0x8D], RSI, Rm::M(RSP, None, 8));
        c.b.extend([0x48, 0x83, 0xE4, 0xF0]);
        c.call(Target::Fn(m.main));
        c.b.push(0xF4);
    }
    c.helpers();
    // What debuggers are told about variables is one long list.
    let crew = if m.vars { 1 } else { crew(&m.funcs) };
    let parts = shares(&m.funcs, crew);
    if let [all] = &parts[..] {
        c.functions(m, all.start as u32..all.end as u32);
    } else {
        std::thread::scope(|s| {
            let jobs: Vec<_> = parts.into_iter().map(|p| s.spawn(move || {
                let mut c = Code { notes: true, ..Code::default() };
                c.functions(m, p.start as u32..p.end as u32);
                c
            })).collect();
            jobs.into_iter().for_each(|j| c.append(j.join().unwrap_or_else(|e| std::panic::resume_unwind(e))));
        });
    }
    for a in &m.asms {
        c.asms.push(c.b.len() as u32);
        c.b.extend(&a.ready);
    }
    c
}
/// How many threads are worth it: starting them takes as long as a few thousand instructions.
pub fn crew(funcs: &[Func]) -> usize {
    let size: usize = funcs.iter().flat_map(|f| &f.blocks).map(|b| b.ins.len()).sum();
    std::thread::available_parallelism().map_or(1, |n| n.get()).min(size / 1500 + 1).min(8)
}
/// Splits the functions into rows of about the same amount of work.
pub fn shares(funcs: &[Func], n: usize) -> Vec<std::ops::Range<usize>> {
    let work = |f: &Func| 20 + f.blocks.iter().map(|b| b.ins.len() + 3).sum::<usize>();
    let all: usize = funcs.iter().map(work).sum();
    let (mut out, mut from, mut done) = (vec![], 0, 0);
    for (k, f) in funcs.iter().enumerate() {
        done += work(f);
        if done * n >= all * (out.len() + 1) && out.len() + 1 < n {
            out.push(from..k + 1);
            from = k + 1;
        }
    }
    out.push(from..funcs.len());
    out
}
/// Code for some functions only, which release builds include as it is.
pub fn compile_some(m: &Module, which: &[u32]) -> Code {
    let mut c = Code::default();
    c.helpers();
    c.functions(m, which.iter().copied());
    c
}
/// Whether this backend can compile a function as it is, without `ir::split_lanes`.
pub fn can_compile(f: &Func) -> bool {
    f.blocks.iter().flat_map(|b| &b.ins).all(|i| !matches!(i, I::Vec(op, t, ..) if !has_packed(*op, *t)))
}

/// The packed instruction for an operation, if everyday CPUs have one: prefix,
/// opcode, what follows it, whether to swap the operands or invert the result.
struct Packed {
    pre: Option<u8>,
    opc: &'static [u8],
    imm: Option<u8>,
    swap: bool,
    not: bool,
}
fn packed(op: VOp, t: T) -> Option<Packed> {
    let k = t.size().trailing_zeros() as usize;
    let int = |opc: &'static [u8]| Some(Packed { pre: Some(0x66), opc, imm: None, swap: false, not: false });
    let pre = if t == T::F64 { Some(0x66) } else { None };
    let float = |opc: &'static [u8]| Some(Packed { pre, opc, imm: None, swap: false, not: false });
    let round = |m: u8| Some(Packed { pre: Some(0x66), opc: if t == T::F64 { &[0x0F, 0x3A, 0x09] } else { &[0x0F, 0x3A, 0x08] }, imm: Some(m), swap: false, not: false });
    match op {
        VOp::Bin(Op::Add) => int([&[0x0F, 0xFC][..], &[0x0F, 0xFD], &[0x0F, 0xFE], &[0x0F, 0xD4]][k]),
        VOp::Bin(Op::Sub) => int([&[0x0F, 0xF8][..], &[0x0F, 0xF9], &[0x0F, 0xFA], &[0x0F, 0xFB]][k]),
        VOp::Bin(Op::Mul) if k == 1 => int(&[0x0F, 0xD5]),
        VOp::Bin(Op::Mul) if k == 2 => int(&[0x0F, 0x38, 0x40]),
        VOp::Bin(Op::And) => int(&[0x0F, 0xDB]),
        VOp::Bin(Op::Or) => int(&[0x0F, 0xEB]),
        VOp::Bin(Op::Xor) => int(&[0x0F, 0xEF]),
        VOp::Cmp(c @ (Cc::Eq | Cc::Ne)) => int([&[0x0F, 0x74][..], &[0x0F, 0x75], &[0x0F, 0x76], &[0x0F, 0x38, 0x29]][k]).map(|p| Packed { not: c == Cc::Ne, ..p }),
        VOp::Cmp(c @ (Cc::Sgt | Cc::Slt | Cc::Sge | Cc::Sle)) => {
            let p = int([&[0x0F, 0x64][..], &[0x0F, 0x65], &[0x0F, 0x66], &[0x0F, 0x38, 0x37]][k]);
            p.map(|p| Packed { swap: matches!(c, Cc::Slt | Cc::Sge), not: matches!(c, Cc::Sge | Cc::Sle), ..p })
        }
        VOp::FBin(FOp::Add) => float(&[0x0F, 0x58]),
        VOp::FBin(FOp::Mul) => float(&[0x0F, 0x59]),
        VOp::FBin(FOp::Sub) => float(&[0x0F, 0x5C]),
        VOp::FBin(FOp::Div) => float(&[0x0F, 0x5E]),
        VOp::FUn(FUn::Sqrt) => float(&[0x0F, 0x51]),
        VOp::FUn(FUn::Floor) => round(9),
        VOp::FUn(FUn::Ceil) => round(10),
        VOp::FUn(FUn::Trunc) => round(11),
        VOp::FCmp(c) => {
            let imm = match c {
                Cc::Eq => 0,
                Cc::Ne => 4,
                Cc::Slt | Cc::Sgt | Cc::Ult | Cc::Ugt => 1,
                _ => 2,
            };
            let swap = matches!(c, Cc::Sgt | Cc::Ugt | Cc::Sge | Cc::Uge);
            float(&[0x0F, 0xC2]).map(|p| Packed { imm: Some(imm), swap, ..p })
        }
        _ => None,
    }
}
/// Can this backend do it for several lanes at once?
pub fn has_packed(op: VOp, t: T) -> bool {
    packed(op, t).is_some()
}

fn up8(n: u32) -> i32 {
    n.next_multiple_of(8) as i32
}
fn fits(c: i64) -> bool {
    c == c as i32 as i64
}

impl Code {
    fn functions(&mut self, m: &Module, which: impl Iterator<Item = u32>) {
        for f in which {
            while self.b.len() % 16 != 0 {
                self.b.push(0xCC);
            }
            self.fns.push(self.b.len() as u32);
            function(self, &m.funcs[f as usize], m);
            if let (true, Some(i)) = (self.notes, self.infos.last_mut()) {
                (i.f, i.end) = (f, self.b.len() as u32);
            }
        }
    }
    /// Adds code made elsewhere, as if it had been made here.
    fn append(&mut self, c: Code) {
        while self.b.len() % 16 != 0 {
            self.b.push(0xCC);
        }
        let by = self.b.len() as u32;
        self.b.extend(c.b);
        self.fix.extend(c.fix.into_iter().map(|f| (f.0 + by, f.1, f.2)));
        self.fns.extend(c.fns.into_iter().map(|f| f + by));
        self.lines.extend(c.lines.into_iter().map(|l| (l.0 + by, l.1)));
        self.infos.extend(c.infos.into_iter().map(|mut i| {
            [&mut i.start, &mut i.lowered, &mut i.body, &mut i.end].into_iter().chain(&mut i.rets).for_each(|x| *x += by);
            i
        }));
    }
    /// Encodes [prefix] [REX] opcode modrm. `reg` is a register or an opcode digit.
    fn op(&mut self, pre: Option<u8>, w: bool, opc: &[u8], reg: u8, rm: Rm) {
        self.enc(pre, w, opc, reg, rm, false, 0)
    }
    /// 8-bit form: sil, dil, bpl need a REX prefix. `imm`: bytes that follow.
    #[allow(clippy::too_many_arguments)]
    fn enc(&mut self, pre: Option<u8>, w: bool, opc: &[u8], reg: u8, rm: Rm, byte: bool, imm: u8) {
        self.b.extend(pre);
        let (x, base) = match rm {
            Rm::R(r) => (0, r),
            Rm::M(b, i, _) => (i.map_or(0, |i| i.0), b),
            Rm::Rip(_) => (0, 0),
        };
        let rex = 0x40 | (w as u8) << 3 | (reg >> 3) << 2 | (x >> 3) << 1 | base >> 3;
        let low = byte && ((4..8).contains(&reg) || matches!(rm, Rm::R(4..=7)));
        if rex != 0x40 || low {
            self.b.push(rex);
        }
        self.b.extend(opc);
        let r = (reg & 7) << 3;
        match rm {
            Rm::R(b) => self.b.push(0xC0 | r | b & 7),
            Rm::Rip(t) => {
                self.b.push(r | 5);
                self.fix.push((self.b.len() as u32, t, imm));
                self.b.extend([0; 4]);
            }
            Rm::M(b, i, d) => {
                let md = if d == 0 && b & 7 != 5 { 0 } else if d == d as i8 as i32 { 0x40 } else { 0x80 };
                if i.is_some() || b & 7 == 4 {
                    self.b.push(md | r | 4);
                    let (x, s) = i.unwrap_or((4, 1));
                    self.b.push((s.trailing_zeros() as u8) << 6 | (x & 7) << 3 | b & 7);
                } else {
                    self.b.push(md | r | b & 7);
                }
                match md {
                    0x40 => self.b.push(d as u8),
                    0x80 => self.b.extend(d.to_le_bytes()),
                    _ => {}
                }
            }
        }
    }
    fn call(&mut self, t: Target) {
        self.b.push(0xE8);
        self.fix.push((self.b.len() as u32, t, 0));
        self.b.extend([0; 4]);
    }
    fn mov(&mut self, d: u8, s: u8) {
        if d != s {
            self.op(None, true, &[0x89], s, Rm::R(d));
        }
    }
    fn movx(&mut self, d: u8, s: u8) {
        if d != s {
            self.op(None, false, &[0x0F, 0x28], d, Rm::R(s));
        }
    }
    fn imm(&mut self, d: u8, c: i64) {
        if c as u64 <= u32::MAX as u64 {
            if d >= 8 {
                self.b.push(0x41);
            }
            self.b.push(0xB8 | d & 7);
            self.b.extend((c as u32).to_le_bytes());
        } else if fits(c) {
            self.op(None, true, &[0xC7], 0, Rm::R(d));
            self.b.extend((c as i32).to_le_bytes());
        } else {
            self.b.push(0x48 | d >> 3);
            self.b.push(0xB8 | d & 7);
            self.b.extend(c.to_le_bytes());
        }
    }
    /// add 0, or 1, and 4, sub 5, xor 6, cmp 7 with a constant.
    fn alu_imm(&mut self, w: bool, digit: u8, rm: Rm, c: i32) {
        if c == c as i8 as i32 {
            self.enc(None, w, &[0x83], digit, rm, false, 1);
            self.b.push(c as u8);
        } else {
            self.enc(None, w, &[0x81], digit, rm, false, 4);
            self.b.extend(c.to_le_bytes());
        }
    }
    /// A forward jump inside one instruction's code; returns what `land` needs.
    fn skip(&mut self, cc: u8) -> usize {
        self.b.extend([0x70 | cc, 0]);
        self.b.len()
    }
    fn skip_always(&mut self) -> usize {
        self.b.extend([0xEB, 0]);
        self.b.len()
    }
    fn land(&mut self, from: usize) {
        let d = self.b.len() - from;
        assert!(d < 128);
        self.b[from - 1] = d as u8;
    }

    /// memcpy and memmove (rdi, rsi, rdx) and memset (rdi, sil, rdx).
    fn helpers(&mut self) {
        // memcpy: short sizes with two overlapping moves, then 16 bytes a time.
        self.help[0] = self.b.len() as u32;
        let cmp = |s: &mut Self, n: i32| s.alu_imm(true, 7, Rm::R(RDX), n);
        cmp(self, 16);
        let big = self.skip(3);
        cmp(self, 8);
        let u8_ = self.skip(2);
        let end = |k: i32| Rm::M(RSI, Some((RDX, 1)), -k);
        let dend = |k: i32| Rm::M(RDI, Some((RDX, 1)), -k);
        for w in [true, false] {
            let k = if w { 8 } else { 4 };
            self.op(None, w, &[0x8B], RAX, Rm::M(RSI, None, 0));
            self.op(None, w, &[0x8B], RCX, end(k));
            self.op(None, w, &[0x89], RAX, Rm::M(RDI, None, 0));
            self.op(None, w, &[0x89], RCX, dend(k));
            self.b.push(0xC3);
            if w {
                self.land(u8_);
                cmp(self, 4);
                // Under 4 bytes: one at a time.
                let more = self.skip(3);
                self.op(None, true, &[0x85], RDX, Rm::R(RDX));
                let done = self.skip(4);
                let top = self.b.len();
                self.op(None, false, &[0x0F, 0xB6], RAX, end(1));
                self.op(None, false, &[0x88], RAX, dend(1));
                self.alu_imm(true, 5, Rm::R(RDX), 1);
                self.b.push(0x75);
                self.b.push((top as i64 - self.b.len() as i64 - 1) as u8);
                self.land(done);
                self.b.push(0xC3);
                self.land(more);
            }
        }
        self.land(big);
        // The last 16 bytes are read first, and written last.
        self.op(None, false, &[0x0F, 0x10], FB, end(16));
        self.op(None, true, &[0x8D], RCX, dend(16));
        let top = self.b.len();
        self.op(None, false, &[0x0F, 0x10], FA, Rm::M(RSI, None, 0));
        self.op(None, false, &[0x0F, 0x11], FA, Rm::M(RDI, None, 0));
        self.alu_imm(true, 0, Rm::R(RSI), 16);
        self.alu_imm(true, 0, Rm::R(RDI), 16);
        self.op(None, true, &[0x39], RCX, Rm::R(RDI));
        self.b.push(0x72);
        self.b.push((top as i64 - self.b.len() as i64 - 1) as u8);
        self.op(None, false, &[0x0F, 0x11], FB, Rm::M(RCX, None, 0));
        self.b.push(0xC3);

        // memmove: forwards through memcpy when safe, else backwards.
        self.help[1] = self.b.len() as u32;
        self.mov(RAX, RDI);
        self.op(None, true, &[0x29], RSI, Rm::R(RAX));
        self.op(None, true, &[0x39], RDX, Rm::R(RAX)); // to - from >= n, unsigned
        let back = self.skip(2);
        // To a lower address memcpy is right however near that is: it never writes to what
        // it still has to read, as the end was read first. Except under 4 bytes, where it
        // begins at the end.
        cmp(self, 4);
        let few = self.skip(2);
        self.b.push(0xE9);
        let d = self.help[0] as i32 - (self.b.len() as i32 + 4);
        self.b.extend(d.to_le_bytes());
        self.land(few);
        self.mov(RCX, RDX);
        self.b.extend([0xF3, 0xA4, 0xC3]); // rep movsb; ret
        self.land(back);
        let top = self.b.len();
        self.alu_imm(true, 7, Rm::R(RDX), 8);
        let few = self.skip(2);
        self.op(None, true, &[0x8B], RAX, end(8));
        self.op(None, true, &[0x89], RAX, dend(8));
        self.alu_imm(true, 5, Rm::R(RDX), 8);
        self.b.push(0xEB);
        self.b.push((top as i64 - self.b.len() as i64 - 1) as u8);
        self.land(few);
        let top = self.b.len();
        self.op(None, true, &[0x85], RDX, Rm::R(RDX));
        let done = self.skip(4);
        self.op(None, false, &[0x0F, 0xB6], RAX, end(1));
        self.op(None, false, &[0x88], RAX, dend(1));
        self.alu_imm(true, 5, Rm::R(RDX), 1);
        self.b.push(0xEB);
        self.b.push((top as i64 - self.b.len() as i64 - 1) as u8);
        self.land(done);
        self.b.push(0xC3);

        // memset: 16 bytes a time, with the end done by one overlapping move.
        self.help[2] = self.b.len() as u32;
        self.enc(None, false, &[0x0F, 0xB6], RAX, Rm::R(RSI), true, 0);
        self.alu_imm(true, 7, Rm::R(RDX), 16);
        let small = self.skip(2);
        self.imm(RCX, 0x0101_0101_0101_0101);
        self.op(None, true, &[0x0F, 0xAF], RAX, Rm::R(RCX));
        self.op(Some(0x66), true, &[0x0F, 0x6E], FA, Rm::R(RAX));
        self.op(Some(0x66), false, &[0x0F, 0x6C], FA, Rm::R(FA));
        self.op(None, true, &[0x8D], RCX, dend(16));
        let top = self.b.len();
        self.op(None, false, &[0x0F, 0x11], FA, Rm::M(RDI, None, 0));
        self.alu_imm(true, 0, Rm::R(RDI), 16);
        self.op(None, true, &[0x39], RCX, Rm::R(RDI));
        self.b.push(0x72);
        self.b.push((top as i64 - self.b.len() as i64 - 1) as u8);
        self.op(None, false, &[0x0F, 0x11], FA, Rm::M(RCX, None, 0));
        self.b.push(0xC3);
        self.land(small);
        let top = self.b.len();
        self.op(None, true, &[0x85], RDX, Rm::R(RDX));
        let done = self.skip(4);
        self.op(None, false, &[0x88], RAX, dend(1));
        self.alu_imm(true, 5, Rm::R(RDX), 1);
        self.b.push(0xEB);
        self.b.push((top as i64 - self.b.len() as i64 - 1) as u8);
        self.land(done);
        self.b.push(0xC3);
    }
}

/// Bigger fixed-size copies and clears call a helper.
const INLINE: u32 = 128;

/// Saves the registers that calls keep, changes the stack from the one at rdi to
/// the one at rsi, and takes them from there.
pub const SWITCH: [u8; 27] = [
    0x55, 0x53, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, // push rbp, rbx, r12 to r15
    0x48, 0x89, 0x27, 0x48, 0x8B, 0x26, // mov [rdi], rsp; mov rsp, [rsi]
    0x41, 0x5F, 0x41, 0x5E, 0x41, 0x5D, 0x41, 0x5C, 0x5B, 0x5D, 0xC3, // pop r15 to r12, rbx, rbp; ret
];
fn is_call(i: &I) -> bool {
    match i {
        I::Call(..) | I::CallPtr(..) | I::Ext(..) | I::Asm(..) | I::Sys(..) | I::Clone(..) | I::Switch(..) | I::MemCpy(..) | I::MemMove(..) | I::MemSet(..) => true,
        I::Copy(_, _, n) | I::Zero(_, n) => *n > INLINE,
        _ => false,
    }
}
fn pure(i: &I) -> bool {
    !is_call(i) && !matches!(i, I::Store(..) | I::Fill(..) | I::Peek(..) | I::Poke(..) | I::Fetch(_) | I::Vec(..) | I::Copy(..) | I::Zero(..) | I::Atomic(..))
}

struct Fx<'a> {
    c: &'a mut Code,
    f: &'a Func,
    home: Vec<Home>,
    rescue: Rescue,
    slots: Vec<i32>,
    uses: Vec<u32>,
    at: Vec<u32>,
    jumps: Vec<(u32, B)>,
    frame: i32,
    /// Where the address for a `CallPtr` waits while arguments are placed.
    ptr_at: i32,
    saved: Vec<(u8, i32)>,
    /// The 16 bytes the last instruction wrote here are still in `FA`.
    held: Option<Addr>,
    /// For functions whose variables are shown: the address of each instruction and of
    /// the end of each block, where those of a block start, and where parameters came.
    show: bool,
    starts: Vec<u32>,
    first: Vec<u32>,
    came: Vec<Home>,
}

/// Picks a home for every register. Returns homes, spill slots used, and which
/// call-preserved registers were taken.
///
/// A call in a rarely executed block does not count as one: what it would destroy is saved
/// before it and brought back after it. `Rescue` lists where that is.
type Rescue = Vec<(B, u32, Vec<(Home, i32)>)>;
fn allocate(f: &Func, uses: &mut Vec<u32>, seen: &mut Option<vars::Seen>) -> (Vec<Home>, u32, Vec<u8>, Rescue) {
    let n = f.vt.len();
    let nb = f.blocks.len();
    // Most registers are set and read in one block. Only the others, which some block
    // needs from the ones before it, get a bit in the sets for each block.
    let mut wide: Vec<V> = vec![];
    let mut bit = vec![u32::MAX; n];
    let mut needs: Vec<(B, u32)> = vec![];
    let mut sets: Vec<(B, V)> = vec![];
    // The block that set or needed a register last.
    let mut set_in = vec![B::MAX; n];
    let mut weight = vec![0f32; n];
    *uses = vec![0; n];
    let mut hint = vec![u32::MAX; n];
    // Where arguments arrive or have to go: a position among the homes below.
    let mut want = vec![usize::MAX; n];
    let place = |want: &mut Vec<usize>, args: &mut dyn Iterator<Item = Option<V>>| {
        let (mut ni, mut nf) = (0, 0);
        for a in args {
            let float = a.is_some_and(|v| f.vt[v as usize].float());
            let at = if float { nf += 1; (nf <= 8).then(|| 11 + nf) } else { ni += 1; ARGS.get(ni - 1).and_then(|r| INT_REGS.iter().position(|i| i == r)) };
            if let (Some(v), Some(at)) = (a, at) {
                if want[v as usize] == usize::MAX {
                    want[v as usize] = at;
                }
            }
        }
    };
    place(&mut want, &mut f.params.iter().map(|p| Some(p.0)));
    for &b in &f.order {
        let bl = &f.blocks[b as usize];
        let w = if bl.cold { 0.01 } else { 10f32.powi(bl.depth.min(6) as i32) };
        let mut touch = |v: V, set_in: &mut [B]| {
            uses[v as usize] += 1;
            weight[v as usize] += w;
            if set_in[v as usize] != b {
                set_in[v as usize] = b;
                if bit[v as usize] == u32::MAX {
                    bit[v as usize] = wide.len() as u32;
                    wide.push(v);
                }
                needs.push((b, bit[v as usize]));
            }
        };
        for i in &bl.ins {
            i.uses(&mut |v| touch(v, &mut set_in));
            // Results go where the first value was, if that is free by then.
            match i {
                I::Mov(d, O::V(s)) => hint[*d as usize] = *s,
                I::Bin(_, d, O::V(s), _) | I::Bin(_, d, _, O::V(s)) | I::Cast(d, s, _) if hint[*d as usize] == u32::MAX => hint[*d as usize] = *s,
                I::Call(_, _, a) => place(&mut want, &mut a.iter().map(|o| if let O::V(v) = o { Some(*v) } else { None })),
                _ => {}
            }
            if let Some(d) = i.def() {
                if set_in[d as usize] != b {
                    set_in[d as usize] = b;
                    sets.push((b, d));
                }
            }
        }
        match bl.term {
            Term::Br(v, ..) | Term::Ret(Some(O::V(v))) => touch(v, &mut set_in),
            _ => {}
        }
        for i in &bl.ins {
            if let Some(d) = i.def() {
                weight[d as usize] += w;
            }
        }
    }
    let words = wide.len().div_ceil(64);
    let mut gen = vec![0u64; words * nb];
    let mut kill = vec![0u64; words * nb];
    let flag = |b: B, k: u32| (b as usize * words + k as usize / 64, 1u64 << (k % 64));
    for (b, k) in needs {
        let (i, m) = flag(b, k);
        gen[i] |= m;
    }
    for (b, v) in sets {
        if bit[v as usize] != u32::MAX {
            let (i, m) = flag(b, bit[v as usize]);
            kill[i] |= m;
        }
    }
    let mut live_in = gen.clone();
    loop {
        let mut changed = false;
        for &b in f.order.iter().rev() {
            let next = succs(&f.blocks[b as usize].term);
            for w in 0..words {
                let out = next.iter().flatten().fold(0, |a, s| a | live_in[*s as usize * words + w]);
                let i = b as usize * words + w;
                let new = gen[i] | (out & !kill[i]);
                if new != live_in[i] {
                    live_in[i] = new;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    // One range per register: [first, last]. Reads are at 2k, writes at 2k + 1.
    let mut range = vec![(u32::MAX, 0u32); n];
    let grow = |r: &mut Vec<(u32, u32)>, v: V, p: u32| {
        let r = &mut r[v as usize];
        *r = (r.0.min(p), r.1.max(p));
    };
    let mut calls = vec![];
    let mut keep = vec![false; n];
    let mut k = 1;
    let stay = !f.marks.is_empty();
    let mut firsts = vec![0; if stay { nb } else { 0 }];
    if stay {
        // Being shown is a use, so the code that sets it stays too.
        f.vars.iter().flat_map(|v| vars::needs(&v.at)).flatten().for_each(|v| uses[v as usize] += 1);
    }
    for (p, _) in &f.params {
        if uses[*p as usize] > 0 {
            grow(&mut range, *p, 0);
        }
    }
    // Where each block starts and ends.
    let mut spans = Vec::with_capacity(f.scan.len());
    for &b in &f.scan {
        let bl = &f.blocks[b as usize];
        let start = 2 * k;
        // A panic never returns, so its calls disturb nothing outside its block.
        // But it is the best reason to look at variables.
        let last = bl.cold && matches!(bl.term, Term::Unreachable) && !stay;
        if stay {
            firsts[b as usize] = k;
        }
        let mut called = false;
        if let Some(s) = seen {
            s.of[b as usize] = (s.list.len() as u32, 0);
        }
        for (n, i) in bl.ins.iter().enumerate() {
            i.uses(&mut |v| {
                grow(&mut range, v, 2 * k);
                keep[v as usize] |= last && called;
            });
            if let Some(d) = i.def() {
                grow(&mut range, d, 2 * k + 1);
                if let Some(s) = seen {
                    s.list.push((n as u32, d));
                }
            }
            if is_call(i) {
                if let Some(s) = seen {
                    s.list.push((n as u32, vars::CALL));
                }
                called = true;
                if !last && (stay || !bl.cold) {
                    calls.push(2 * k);
                }
            }
            k += 1;
        }
        if let Term::Br(v, ..) | Term::Ret(Some(O::V(v))) = bl.term {
            grow(&mut range, v, 2 * k);
        }
        if let Some(s) = seen {
            s.of[b as usize].1 = s.list.len() as u32;
        }
        spans.push((b, start, 2 * k));
        k += 1;
    }
    // What is alive between blocks. Only the first and the last place count, and each value
    // is looked at once for either: in a big function many are alive in many blocks.
    let mut news = |b: B, met: &mut [u64], p: u32| {
        for (w, met) in met.iter_mut().enumerate() {
            let mut m = live_in[b as usize * words + w] & !*met;
            *met |= m;
            while m != 0 {
                grow(&mut range, wide[w * 64 + m.trailing_zeros() as usize], p);
                m &= m - 1;
            }
        }
    };
    let mut met = vec![0; words];
    for &(b, start, end) in &spans {
        news(b, &mut met, start);
        succs(&f.blocks[b as usize].term).into_iter().flatten().for_each(|s| news(s, &mut met, end));
    }
    met.fill(0);
    for &(b, start, end) in spans.iter().rev() {
        succs(&f.blocks[b as usize].term).into_iter().flatten().for_each(|s| news(s, &mut met, end));
        news(b, &mut met, start);
    }
    if stay {
        // From where a variable has its name to where that ends.
        let mut ends = vec![k];
        for (b, i, m) in f.marks.iter().rev() {
            let at = firsts[*b as usize] + i;
            match m {
                Mark::Close => ends.push(at),
                Mark::Open => drop(ends.pop()),
                Mark::Var(v) => {
                    for v in vars::needs(&f.vars[*v as usize].at).into_iter().flatten() {
                        grow(&mut range, v, 2 * at);
                        grow(&mut range, v, 2 * ends.last().unwrap());
                    }
                }
            }
        }
    }
    let mut order: Vec<V> = (0..n as u32).filter(|v| range[*v as usize].0 != u32::MAX).collect();
    order.sort_unstable_by_key(|v| range[*v as usize].0);
    let mut home = vec![Home::None; n];
    let mut spills = 0;
    let mut taken = vec![];
    // Current owner of each register: ints 0..12 (positions in INT_REGS), then floats.
    let mut owner = [u32::MAX; 26];
    for v in order {
        let (from, to) = range[v as usize];
        for o in &mut owner {
            // A value read last by the instruction that makes the next one can
            // hand over its register.
            if *o != u32::MAX && range[*o as usize].1 < from {
                *o = u32::MAX;
            }
        }
        let c = calls.partition_point(|c| *c < from);
        let crosses = keep[v as usize] || calls.get(c).is_some_and(|c| *c < to);
        let float = f.vt[v as usize].float();
        let pool = match (float, crosses) {
            (false, false) => 0..12,
            (false, true) => KEPT..12,
            (true, false) => 12..26,
            (true, true) => 0..0,
        };
        let per_len = |v: V| weight[v as usize] / (range[v as usize].1 - range[v as usize].0 + 1) as f32;
        let reg = |i: usize| if i < 12 { Home::R(INT_REGS[i]) } else { Home::X(i as u8 - 12) };
        let near = hint[v as usize];
        let wish = if near != u32::MAX { pool.clone().find(|i| owner[*i] == u32::MAX && home[near as usize] == reg(*i)) } else { None };
        let sent = Some(want[v as usize]).filter(|i| pool.contains(i) && owner[*i] == u32::MAX);
        let free = wish.or(sent).or_else(|| pool.clone().find(|i| owner[*i] == u32::MAX));
        let pick = match free {
            Some(i) => Some(i),
            None => {
                let worst = pool.min_by(|a, b| per_len(owner[*a]).total_cmp(&per_len(owner[*b])));
                match worst {
                    Some(i) if per_len(owner[i]) < per_len(v) => {
                        home[owner[i] as usize] = Home::S(spills);
                        spills += 1;
                        Some(i)
                    }
                    _ => None,
                }
            }
        };
        match pick {
            Some(i) => {
                owner[i] = v;
                home[v as usize] = reg(i);
                if (KEPT..12).contains(&i) && !taken.contains(&INT_REGS[i]) {
                    taken.push(INT_REGS[i]);
                }
            }
            None => {
                home[v as usize] = Home::S(spills);
                spills += 1;
            }
        }
    }
    let mut rescue: Rescue = vec![];
    let mut kept_at = [-1i32; 26];
    for &b in f.scan.iter().filter(|b| !stay && f.blocks[**b as usize].cold) {
        let bl = &f.blocks[b as usize];
        if matches!(bl.term, Term::Unreachable) || !bl.ins.iter().any(is_call) {
            continue;
        }
        // Few enough to go through one by one.
        let mut live: Vec<V> = vec![];
        for w in 0..words {
            let mut m = succs(&bl.term).into_iter().flatten().fold(0, |a, s| a | live_in[s as usize * words + w]);
            while m != 0 {
                live.push(wide[w * 64 + m.trailing_zeros() as usize]);
                m &= m - 1;
            }
        }
        // Those that never have a register need no care.
        live.retain(|v| !matches!(home[*v as usize], Home::S(_)));
        if let Term::Br(v, ..) | Term::Ret(Some(O::V(v))) = bl.term {
            live.push(v);
        }
        for (n, i) in bl.ins.iter().enumerate().rev() {
            live.retain(|v| i.def() != Some(*v));
            if is_call(i) {
                let mut list = vec![];
                for v in &live {
                    let k = match home[*v as usize] {
                        Home::X(x) => 12 + x as usize,
                        Home::R(r) => match INT_REGS[..KEPT].iter().position(|i| *i == r) {
                            Some(k) => k,
                            None => continue,
                        },
                        _ => continue,
                    };
                    if kept_at[k] < 0 {
                        kept_at[k] = spills;
                        spills += 1;
                    }
                    if list.iter().all(|x: &(Home, i32)| x.0 != home[*v as usize]) {
                        list.push((home[*v as usize], kept_at[k]));
                    }
                }
                if !list.is_empty() {
                    rescue.push((b, n as u32, list));
                }
            }
            i.uses(&mut |v| if !live.contains(&v) { live.push(v) });
        }
    }
    if cfg!(debug_assertions) {
        check_homes(f, &home, &live_in, words, &wide, &rescue);
    }
    (home, spills as u32, taken, rescue)
}
/// Goes through every block backwards and makes sure that no instruction writes over a
/// value that is still needed. Only in compilers built for tests, where it sees every
/// program of the suite and of the fuzzer.
fn check_homes(f: &Func, home: &[Home], live_in: &[u64], words: usize, wide: &[V], rescue: &Rescue) {
    // Here every register has a bit.
    let (few, words) = (words, f.vt.len().div_ceil(64));
    let mut all = vec![0u64; words * f.blocks.len()];
    for b in 0..f.blocks.len() {
        for (k, v) in wide.iter().enumerate() {
            if live_in[b * few + k / 64] >> (k % 64) & 1 == 0 {
                continue;
            }
            all[b * words + *v as usize / 64] |= 1 << (v % 64);
        }
    }
    let start = |b: B| &all[b as usize * words..][..words];
    let each = |live: &[u64], see: &mut dyn FnMut(V)| {
        for (w, m) in live.iter().enumerate() {
            let mut m = *m;
            while m != 0 {
                see((w * 64) as u32 + m.trailing_zeros());
                m &= m - 1;
            }
        }
    };
    let mut first = vec![];
    each(start(f.order[0]), &mut |v| first.push(home[v as usize]));
    for (i, h) in first.iter().enumerate() {
        assert!(*h != Home::None && !first[..i].contains(h), "{}: two parameters share {h:?}", f.name);
    }
    for &b in &f.order {
        let bl = &f.blocks[b as usize];
        let mut live = vec![0; words];
        for s in succs(&bl.term).into_iter().flatten() {
            live.iter_mut().zip(start(s)).for_each(|(l, s)| *l |= s);
        }
        let set = |live: &mut Vec<u64>, v: V| live[v as usize / 64] |= 1 << (v % 64);
        if let Term::Br(v, ..) | Term::Ret(Some(O::V(v))) = bl.term {
            set(&mut live, v);
        }
        for (n, i) in bl.ins.iter().enumerate().rev() {
            let to = i.def();
            if let Some(d) = to {
                live[d as usize / 64] &= !(1 << (d % 64));
            }
            each(&live, &mut |v| {
                let h = home[v as usize];
                assert!(h != Home::None && to.is_none_or(|d| home[d as usize] != h), "{}: block {b}, instruction {n} writes {to:?} over {v} in {h:?}", f.name);
                let kept = matches!(h, Home::S(_)) || INT_REGS[KEPT..].iter().any(|r| h == Home::R(*r));
                let kept = kept || is_call(i) && rescue.iter().any(|r| r.0 == b && r.1 == n as u32 && r.2.iter().any(|x| x.0 == h));
                assert!(kept || !is_call(i), "{}: block {b}, the call at {n} loses {v} in {h:?}", f.name);
            });
            i.uses(&mut |v| set(&mut live, v));
        }
        assert!(live == start(b), "{}: what block {b} needs was not worked out right", f.name);
    }
}

fn function(c: &mut Code, f: &Func, m: &Module) {
    let mut uses = vec![];
    let size = f.order.iter().map(|b| f.blocks[*b as usize].ins.len() + 2).sum();
    let mut seen = (c.notes && !f.marks.is_empty()).then(|| vars::Seen { list: Vec::with_capacity(size), of: vec![(0, 0); f.blocks.len()] });
    let (mut home, spills, kept, mut rescue) = allocate(f, &mut uses, &mut seen);
    // Frame, from rsp up: arguments for calls, spilled values, slots, saved registers.
    let mut out = 0;
    let mut through_ptr = false;
    let is_float = |o: &O| matches!(o, O::V(v) if f.vt[*v as usize].float());
    for &b in &f.order {
        for i in &f.blocks[b as usize].ins {
            let (n, float) = match i {
                I::Call(_, _, a) => (a.len(), a.iter().filter(|o| is_float(o)).count()),
                I::Ext(_, e, a) => {
                    let e = &m.exts[*e as usize];
                    through_ptr |= !e.parts.is_empty();
                    out = out.max(a.len() + e.params.iter().map(|p| if let Pass::Bytes(n) = p { *n as usize / 8 + 1 } else { 0 }).sum::<usize>());
                    continue;
                }
                I::CallPtr(_, _, a) => {
                    through_ptr = true;
                    (a.len(), a.iter().filter(|a| is_float(&a.0)).count())
                }
                _ => continue,
            };
            out = out.max((n - float).saturating_sub(6) + float.saturating_sub(8));
        }
    }
    let ptr_at = out as i32 * 8;
    let mut at = ptr_at + through_ptr as i32 * 8;
    for h in &mut home {
        if let Home::S(k) = h {
            *k = at + *k * 8;
        }
    }
    rescue.iter_mut().flat_map(|r| &mut r.2).for_each(|x| x.1 = at + x.1 * 8);
    at += spills as i32 * 8;
    let mut slots = vec![];
    for (size, align) in &f.slots {
        // 16-byte moves of larger values like aligned slots.
        let al = if *size >= 16 { 16 } else { *align as i32 };
        at = (at + al - 1) & !(al - 1);
        slots.push(at);
        at += *size as i32;
    }
    at = (at + 7) & !7;
    let saved: Vec<(u8, i32)> = kept.iter().enumerate().map(|(i, r)| (*r, at + i as i32 * 8)).collect();
    at += saved.len() as i32 * 8;
    // rsp is 8 past a multiple of 16 on entry. Nobody minds that if nothing is called.
    let alone = at == 0 && !f.order.iter().any(|b| f.blocks[*b as usize].ins.iter().any(is_call));
    let frame = if alone { 0 } else { ((at + 8 + 15) & !15) - 8 };
    let mut x = Fx { c, f, home, rescue, slots, uses, at: vec![0; f.blocks.len()], jumps: vec![], frame, ptr_at, saved, held: None, show: seen.is_some(), starts: vec![], first: vec![], came: vec![] };
    if x.show {
        x.first = vec![0; f.blocks.len()];
        x.starts.reserve(size);
    }
    if x.c.notes {
        let start = x.c.b.len() as u32;
        x.c.infos.push(Info { f: 0, start, lowered: 0, body: 0, rets: vec![], end: 0, frame: frame as u32, saved: x.saved.clone(), vars: x.c.vars.all.len() as u32, marks: x.c.vars.marks.len() as u32 });
        x.note(f.blocks[f.order[0] as usize].at.first().map_or(Pos::default(), |a| a.1));
    }
    x.prologue();
    for (i, &b) in f.order.iter().enumerate() {
        x.at[b as usize] = x.c.b.len() as u32;
        x.block(b, f.order.get(i + 1).copied(), m);
    }
    for (p, b) in std::mem::take(&mut x.jumps) {
        let d = x.at[b as usize] as i32 - (p as i32 + 4);
        x.c.b[p as usize..p as usize + 4].copy_from_slice(&d.to_le_bytes());
    }
    if let Some(seen) = seen {
        let mut to = std::mem::take(&mut x.c.vars);
        x.shown(&seen, &mut to);
        x.c.vars = to;
    }
}

/// Where a moved value comes from.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Src {
    R(u8),
    Mem(i32),
    Imm(i64),
}

impl Fx<'_> {
    fn t(&self, v: V) -> T {
        self.f.vt[v as usize]
    }
    fn h(&self, v: V) -> Home {
        self.home[v as usize]
    }
    /// What follows comes from this place.
    fn note(&mut self, p: Pos) {
        let (at, c) = (self.c.b.len() as u32, &mut *self.c);
        let first = c.infos.last().is_some_and(|i| i.start == at);
        match c.lines.last_mut() {
            Some(l) if l.0 == at && !first => l.1 = p,
            Some(l) if (l.1.line, l.1.file) == (p.line, p.file) && !first => {}
            _ => c.lines.push((at, p)),
        }
    }
    fn prologue(&mut self) {
        if self.frame > 4096 {
            // Touch every page, so running out of stack is always caught.
            let c = &mut self.c;
            c.op(None, true, &[0x8D], RAX, Rm::M(RSP, None, -self.frame));
            let top = c.b.len();
            c.alu_imm(true, 5, Rm::R(RSP), 4096);
            c.op(None, true, &[0x85], RSP, Rm::M(RSP, None, 0));
            c.op(None, true, &[0x39], RAX, Rm::R(RSP));
            c.b.push(0x77);
            c.b.push((top as i64 - c.b.len() as i64 - 1) as u8);
            c.mov(RSP, RAX);
        } else if self.frame > 0 {
            self.c.alu_imm(true, 5, Rm::R(RSP), self.frame);
        }
        let lowered = self.c.b.len() as u32;
        for (r, o) in self.saved.clone() {
            self.c.op(None, true, &[0x89], r, Rm::M(RSP, None, o));
        }
        if let Some(i) = self.c.infos.last_mut() {
            (i.lowered, i.body) = (lowered, self.c.b.len() as u32);
        }
        let (mut ni, mut nf, mut ns) = (0, 0, 0);
        let (mut ints, mut floats, mut late) = (vec![], vec![], vec![]);
        for (p, _) in &self.f.params.clone() {
            let fl = self.t(*p).float();
            let from = if fl && nf < 8 {
                nf += 1;
                Src::R(nf - 1)
            } else if !fl && ni < 6 {
                ni += 1;
                Src::R(ARGS[ni - 1])
            } else {
                ns += 1;
                Src::Mem(self.frame + 8 * ns)
            };
            if self.show {
                self.came.push(match from {
                    Src::R(r) if fl => Home::X(r),
                    Src::R(r) => Home::R(r),
                    Src::Mem(o) => Home::S(o),
                    Src::Imm(_) => Home::None,
                });
            }
            match (self.h(*p), from) {
                (Home::None, _) => {}
                (Home::S(o), Src::R(r)) if fl => self.c.op(Some(0xF2), false, &[0x0F, 0x11], r, Rm::M(RSP, None, o)),
                (Home::S(o), Src::R(r)) => self.c.op(None, true, &[0x89], r, Rm::M(RSP, None, o)),
                (Home::S(o), Src::Mem(s)) => late.push((s, o)),
                (Home::R(d), s) => ints.push((d, s)),
                (Home::X(d), s) => floats.push((d, s)),
                _ => {}
            }
        }
        for (s, o) in late {
            self.c.op(None, true, &[0x8B], RAX, Rm::M(RSP, None, s));
            self.c.op(None, true, &[0x89], RAX, Rm::M(RSP, None, o));
        }
        self.shuffle(ints, false);
        self.shuffle(floats, true);
    }
    fn epilogue(&mut self) {
        for (r, o) in self.saved.clone() {
            self.c.op(None, true, &[0x8B], r, Rm::M(RSP, None, o));
        }
        if self.frame > 0 {
            self.c.alu_imm(true, 0, Rm::R(RSP), self.frame);
        }
        if let Some(i) = self.c.infos.last_mut() {
            i.rets.push(self.c.b.len() as u32);
        }
        self.c.b.push(0xC3);
    }
    /// Performs moves as if all at once, going through a spare register when
    /// they form a circle.
    fn shuffle(&mut self, mut moves: Vec<(u8, Src)>, float: bool) {
        let spare = if float { FA } else { RAX };
        while moves.iter().any(|m| matches!(m.1, Src::R(_))) {
            let ready = moves.iter().position(|(d, s)| matches!(s, Src::R(_)) && !moves.iter().any(|(d2, s2)| d2 != d && *s2 == Src::R(*d)));
            let Some(i) = ready else {
                let (_, Src::R(r)) = *moves.iter().find(|m| matches!(m.1, Src::R(_))).unwrap() else { unreachable!() };
                self.regmove(spare, r, float);
                for m in &mut moves {
                    if m.1 == Src::R(r) {
                        m.1 = Src::R(spare);
                    }
                }
                continue;
            };
            let (d, Src::R(s)) = moves.swap_remove(i) else { unreachable!() };
            self.regmove(d, s, float);
        }
        for (d, s) in moves {
            match s {
                Src::Mem(o) if float => self.c.op(Some(0xF2), false, &[0x0F, 0x10], d, Rm::M(RSP, None, o)),
                Src::Mem(o) => self.c.op(None, true, &[0x8B], d, Rm::M(RSP, None, o)),
                Src::Imm(c) => self.c.imm(d, c),
                Src::R(_) => {}
            }
        }
    }
    fn regmove(&mut self, d: u8, s: u8, float: bool) {
        if float {
            self.c.movx(d, s);
        } else {
            self.c.mov(d, s);
        }
    }

    // ---- operands ----

    /// The value in a CPU register: its home, or loaded into `spare`.
    fn int(&mut self, o: O, spare: u8) -> u8 {
        match o {
            O::C(c) => self.c.imm(spare, c),
            O::V(v) => match self.h(v) {
                Home::R(r) => return r,
                Home::S(s) => self.c.op(None, true, &[0x8B], spare, Rm::M(RSP, None, s)),
                _ => {}
            },
        }
        spare
    }
    fn float(&mut self, v: V, spare: u8) -> u8 {
        match self.h(v) {
            Home::X(r) => return r,
            Home::S(s) => self.c.op(Some(0xF2), false, &[0x0F, 0x10], spare, Rm::M(RSP, None, s)),
            _ => {}
        }
        spare
    }
    fn rm(&self, v: V) -> Rm {
        match self.h(v) {
            Home::R(r) | Home::X(r) => Rm::R(r),
            Home::S(s) => Rm::M(RSP, None, s),
            Home::None => Rm::R(RAX),
        }
    }
    /// Register to compute a result in; `done` stores it if its home is memory.
    fn to(&self, d: V, spare: u8) -> u8 {
        match self.h(d) {
            Home::R(r) | Home::X(r) => r,
            _ => spare,
        }
    }
    fn done(&mut self, d: V, r: u8) {
        match self.h(d) {
            Home::S(s) if self.t(d).float() => self.c.op(Some(0xF2), false, &[0x0F, 0x11], r, Rm::M(RSP, None, s)),
            Home::S(s) => self.c.op(None, true, &[0x89], r, Rm::M(RSP, None, s)),
            Home::R(h) => self.c.mov(h, r),
            Home::X(h) => self.c.movx(h, r),
            Home::None => {}
        }
    }
    /// Uses `s1` and `s2` to fetch spilled parts; only `s1` stays in use.
    fn addr(&mut self, a: Addr, s1: u8, s2: u8) -> Rm {
        let (base, off) = match a.base {
            Base::Slot(s) => (RSP, self.slots[s as usize] + a.off),
            Base::V(v) => (self.int(O::V(v), s1), a.off),
        };
        let Some((i, scale)) = a.idx else { return Rm::M(base, None, off) };
        let spare = if base == s1 { s2 } else { s1 };
        let i = self.int(O::V(i), spare);
        if i == s2 {
            self.c.op(None, true, &[0x8D], s1, Rm::M(base, Some((i, scale)), off));
            return Rm::M(s1, None, 0);
        }
        Rm::M(base, Some((i, scale)), off)
    }
    fn plus(m: Rm, o: u32) -> Rm {
        match m {
            Rm::M(b, i, d) => Rm::M(b, i, d + o as i32),
            m => m,
        }
    }

    // ---- instructions ----

    fn block(&mut self, b: B, next: Option<B>, m: &Module) {
        let f = self.f;
        let bl = &f.blocks[b as usize];
        let mut n = bl.ins.len();
        // A comparison used only by the branch right after it sets the flags.
        let fuse = match (&bl.term, bl.ins.last()) {
            (Term::Br(v, ..), Some(I::Cmp(_, _, d, ..) | I::FCmp(_, d, ..))) if v == d && self.uses[*v as usize] == 1 => true,
            _ => false,
        };
        if fuse {
            n -= 1;
            if let (Term::Br(v, ..), true) = (&bl.term, self.show) {
                self.home[*v as usize] = Home::None;
            }
        }
        let mut at = bl.at.iter().peekable();
        if self.show {
            self.first[b as usize] = self.starts.len() as u32;
        }
        for (k, i) in bl.ins[..n].iter().enumerate() {
            if self.show {
                self.starts.push(self.c.b.len() as u32);
            }
            while let Some(p) = at.next_if(|a| a.0 as usize <= k) {
                if self.c.notes {
                    self.note(p.1);
                }
            }
            if let (true, Some(d)) = (pure(i), i.def().filter(|d| self.uses[*d as usize] == 0)) {
                if self.show {
                    self.home[d as usize] = Home::None;
                }
                continue;
            }
            let saved = match self.rescue.iter().position(|r| r.0 == b && r.1 as usize == k) {
                Some(r) if bl.cold => self.rescue.swap_remove(r).2,
                _ => vec![],
            };
            for (h, at) in &saved {
                let at = Rm::M(RSP, None, *at);
                match h {
                    Home::X(x) => self.c.op(Some(0xF2), false, &[0x0F, 0x11], *x, at),
                    Home::R(x) => self.c.op(None, true, &[0x89], *x, at),
                    _ => {}
                }
            }
            self.ins(i, m);
            for (h, at) in &saved {
                let at = Rm::M(RSP, None, *at);
                match h {
                    Home::X(x) => self.c.op(Some(0xF2), false, &[0x0F, 0x10], *x, at),
                    Home::R(x) => self.c.op(None, true, &[0x8B], *x, at),
                    _ => {}
                }
            }
            self.held = match i {
                I::Vec(_, t, n, d, ..) if n * t.size() == 16 => Some(*d),
                _ => None,
            };
        }
        if self.show {
            self.starts.extend((n..=bl.ins.len()).map(|_| self.c.b.len() as u32));
        }
        match bl.term {
            Term::Jmp(t) => {
                if next != Some(t) {
                    self.jmp(t);
                }
            }
            Term::Br(v, t, e) => {
                let cc = match bl.ins.last() {
                    Some(I::Cmp(c, ty, _, a, b)) if fuse => self.compare(*c, *ty, *a, *b),
                    Some(I::FCmp(c, _, a, b)) if fuse => {
                        if matches!(c, Cc::Eq | Cc::Ne) {
                            let (a, r) = (self.float(*a, FA), self.rm(*b));
                            self.ucomi(self.t(*b), a, r);
                            // Unequal, or NaN on either side.
                            let other = if *c == Cc::Eq { e } else { t };
                            self.jcc(0x5, other);
                            self.jcc(0xA, other);
                            let same = if *c == Cc::Eq { t } else { e };
                            if next != Some(same) {
                                self.jmp(same);
                            }
                            return;
                        }
                        self.fcompare(*c, *a, *b)
                    }
                    _ => {
                        let r = self.int(O::V(v), RAX);
                        self.c.enc(None, false, &[0x84], r, Rm::R(r), true, 0);
                        0x5
                    }
                };
                if next == Some(t) {
                    self.jcc(cc ^ 1, e);
                } else {
                    self.jcc(cc, t);
                    if next != Some(e) {
                        self.jmp(e);
                    }
                }
            }
            Term::Ret(o) => {
                match o {
                    Some(O::V(v)) if self.t(v).float() => {
                        let r = self.float(v, 0);
                        self.c.movx(0, r);
                    }
                    Some(o) => {
                        let r = self.int(o, RAX);
                        self.c.mov(RAX, r);
                    }
                    None => {}
                }
                self.epilogue();
            }
            Term::Unreachable | Term::None => self.c.b.extend([0x0F, 0x0B]),
        }
    }
    fn jmp(&mut self, b: B) {
        self.c.b.push(0xE9);
        self.jumps.push((self.c.b.len() as u32, b));
        self.c.b.extend([0; 4]);
    }
    fn jcc(&mut self, cc: u8, b: B) {
        self.c.b.extend([0x0F, 0x80 | cc]);
        self.jumps.push((self.c.b.len() as u32, b));
        self.c.b.extend([0; 4]);
    }
    fn compare(&mut self, c: Cc, t: T, a: O, b: O) -> u8 {
        let (mut a, mut b, mut c) = (a, b, c);
        if let (O::C(_), O::V(_)) = (a, b) {
            (a, b) = (b, a);
            c = match c {
                Cc::Slt => Cc::Sgt,
                Cc::Sle => Cc::Sge,
                Cc::Sgt => Cc::Slt,
                Cc::Sge => Cc::Sle,
                Cc::Ult => Cc::Ugt,
                Cc::Ule => Cc::Uge,
                Cc::Ugt => Cc::Ult,
                Cc::Uge => Cc::Ule,
                c => c,
            };
        }
        let (w, byte) = (t == T::I64, t == T::I8);
        let pre = if t == T::I16 { Some(0x66) } else { None };
        match b {
            O::C(k) if fits(k) => {
                let rm = match a {
                    O::V(v) => self.rm(v),
                    _ => Rm::R(self.int(a, RAX)),
                };
                match (k, rm) {
                    (0, Rm::R(r)) => self.c.enc(pre, w, if byte { &[0x84] } else { &[0x85] }, r, rm, byte, 0),
                    _ if byte => {
                        self.c.enc(None, false, &[0x80], 7, rm, true, 1);
                        self.c.b.push(k as u8);
                    }
                    _ if k == k as i8 as i64 => {
                        self.c.enc(pre, w, &[0x83], 7, rm, false, 1);
                        self.c.b.push(k as u8);
                    }
                    _ => {
                        let n = if t == T::I16 { 2 } else { 4 };
                        self.c.enc(pre, w, &[0x81], 7, rm, false, n);
                        self.c.b.extend(&(k as i32).to_le_bytes()[..n as usize]);
                    }
                }
            }
            _ => {
                let x = self.int(a, RAX);
                let rm = match b {
                    O::V(v) => self.rm(v),
                    O::C(_) => Rm::R(self.int(b, RCX)),
                };
                self.c.enc(pre, w, if byte { &[0x3A] } else { &[0x3B] }, x, rm, byte, 0);
            }
        }
        match c {
            Cc::Eq => 0x4,
            Cc::Ne => 0x5,
            Cc::Slt => 0xC,
            Cc::Sge => 0xD,
            Cc::Sle => 0xE,
            Cc::Sgt => 0xF,
            Cc::Ult => 0x2,
            Cc::Uge => 0x3,
            Cc::Ule => 0x6,
            Cc::Ugt => 0x7,
        }
    }
    fn ucomi(&mut self, t: T, a: u8, b: Rm) {
        self.c.op(if t == T::F64 { Some(0x66) } else { None }, false, &[0x0F, 0x2E], a, b);
    }
    /// Orders two floats so that "above" is true and NaN makes it false.
    fn fcompare(&mut self, c: Cc, a: V, b: V) -> u8 {
        let (a, b, cc) = match c {
            Cc::Slt => (b, a, 0x7),
            Cc::Sle => (b, a, 0x3),
            Cc::Sgt => (a, b, 0x7),
            _ => (a, b, 0x3),
        };
        let (x, rm) = (self.float(a, FA), self.rm(b));
        self.ucomi(self.t(b), x, rm);
        cc
    }
    fn set(&mut self, cc: u8, d: V) {
        let r = self.to(d, RAX);
        self.c.enc(None, false, &[0x0F, 0x90 | cc], 0, Rm::R(r), true, 0);
        self.done(d, r);
    }
    /// Widens the low bits of `s` to all 64 bits of `d`.
    fn extend(&mut self, d: u8, s: Rm, t: T, signed: bool) {
        match (t, signed) {
            (T::I8, false) => self.c.enc(None, false, &[0x0F, 0xB6], d, s, true, 0),
            (T::I8, true) => self.c.enc(None, true, &[0x0F, 0xBE], d, s, true, 0),
            (T::I16, false) => self.c.op(None, false, &[0x0F, 0xB7], d, s),
            (T::I16, true) => self.c.op(None, true, &[0x0F, 0xBF], d, s),
            (T::I32, false) => self.c.op(None, false, &[0x8B], d, s),
            (T::I32, true) => self.c.op(None, true, &[0x63], d, s),
            _ => self.c.op(None, true, &[0x8B], d, s),
        }
    }
    fn wide(&mut self, o: O, d: u8, t: T, signed: bool) {
        match o {
            O::V(v) => {
                let rm = self.rm(v);
                self.extend(d, rm, t, signed);
            }
            O::C(c) => self.c.imm(d, match (t, signed) {
                (T::I8, false) => c as u8 as i64,
                (T::I16, false) => c as u16 as i64,
                (T::I32, false) => c as u32 as i64,
                _ => c,
            }),
        }
    }

    fn bin(&mut self, op: Op, d: V, a: O, b: O) {
        let op = if op == Op::Pick { Op::And } else { op };
        let t = self.t(d);
        let w = t == T::I64;
        match op {
            Op::SDiv | Op::UDiv | Op::SRem | Op::URem => {
                let signed = matches!(op, Op::SDiv | Op::SRem);
                let rem = matches!(op, Op::SRem | Op::URem);
                if let (false, O::C(k)) = (signed, b) {
                    let k = if w { k as u64 } else { k as u64 & (u64::MAX >> (64 - 8 * t.size())) };
                    if k.is_power_of_two() && k <= 1 << 31 {
                        let r = self.to(d, RAX);
                        self.wide(a, r, t, false);
                        if rem {
                            if k == 1 << 31 {
                                self.c.imm(RCX, k as i64 - 1);
                                self.c.op(None, true, &[0x21], RCX, Rm::R(r));
                            } else {
                                self.c.alu_imm(true, 4, Rm::R(r), k as i32 - 1);
                            }
                        } else if k > 1 {
                            self.c.enc(None, true, &[0xC1], 5, Rm::R(r), false, 1);
                            self.c.b.push(k.trailing_zeros() as u8);
                        }
                        self.done(d, r);
                        return;
                    }
                }
                self.wide(b, RCX, t, signed);
                self.wide(a, RAX, t, signed);
                if signed {
                    self.c.b.extend(if w { &[0x48u8, 0x99][..] } else { &[0x99] });
                } else {
                    self.c.op(None, false, &[0x31], RDX, Rm::R(RDX));
                }
                self.c.op(None, w, &[0xF7], if signed { 7 } else { 6 }, Rm::R(RCX));
                self.done(d, if rem { RDX } else { RAX });
            }
            Op::MulHi => {
                self.wide(b, RCX, t, false);
                self.wide(a, RAX, t, false);
                self.c.op(None, true, &[0xF7], 4, Rm::R(RCX)); // rdx:rax = rax * rcx
                self.done(d, RDX);
            }
            Op::Low0 | Op::High0 => {
                self.wide(a, RCX, t, false);
                // tzcnt, which AMD does much faster than bsf. Old CPUs take it for bsf, and
                // both give the same for anything but 0. This does not go for lzcnt and bsr.
                let (pre, code) = if op == Op::Low0 { (Some(0xF3), 0xBC) } else { (None, 0xBD) };
                self.c.op(pre, true, &[0x0F, code], RAX, Rm::R(RCX));
                if op == Op::High0 {
                    self.c.alu_imm(true, 6, Rm::R(RAX), 63);
                }
                self.done(d, RAX);
            }
            Op::Shl | Op::LShr | Op::AShr => {
                let digit = match op {
                    Op::Shl => 4,
                    Op::LShr => 5,
                    _ => 7,
                };
                if let O::V(_) = b {
                    let r = self.int(b, RCX);
                    self.c.mov(RCX, r);
                }
                // The distance is in rcx by now, so this may be its register.
                let r = self.to(d, RAX);
                if matches!(t, T::I8 | T::I16) && op != Op::Shl {
                    self.wide(a, r, t, op == Op::AShr);
                } else {
                    let s = self.int(a, r);
                    self.c.mov(r, s);
                }
                match b {
                    O::C(k) => {
                        self.c.enc(None, w, &[0xC1], digit, Rm::R(r), false, 1);
                        self.c.b.push(k as u8);
                    }
                    _ => self.c.op(None, w, &[0xD3], digit, Rm::R(r)),
                }
                self.done(d, r);
            }
            _ => {
                let commutes = op != Op::Sub;
                let (mut a, mut b) = (a, b);
                let r = self.to(d, RAX);
                let is = |s: &Self, o: O| matches!(o, O::V(v) if s.h(v) == Home::R(r));
                if commutes && (matches!(a, O::C(_)) || is(self, b)) {
                    (a, b) = (b, a);
                }
                if let (O::V(v), O::C(k), true) = (a, b, fits(match b { O::C(k) => k, _ => 0 })) {
                    let rm = self.rm(v);
                    match (op, rm) {
                        (Op::Mul, _) => {
                            self.c.enc(None, w, &[0x69], r, rm, false, 4);
                            self.c.b.extend((k as i32).to_le_bytes());
                            self.done(d, r);
                            return;
                        }
                        (Op::Add, Rm::R(x)) if x != r => {
                            self.c.op(None, w, &[0x8D], r, Rm::M(x, None, k as i32));
                            self.done(d, r);
                            return;
                        }
                        _ => {}
                    }
                }
                if let (Op::Add, O::V(x), O::V(y)) = (op, a, b) {
                    if let (Rm::R(x), Rm::R(y)) = (self.rm(x), self.rm(y)) {
                        if x != r && y != r {
                            self.c.op(None, w, &[0x8D], r, Rm::M(x, Some((y, 1)), 0));
                            self.done(d, r);
                            return;
                        }
                    }
                }
                // The right side must not sit in the register being built.
                let r = if is(self, b) && !is(self, a) { RAX } else { r };
                let s = self.int(a, r);
                self.c.mov(r, s);
                let code = match op {
                    Op::Add => 0x03,
                    Op::Sub => 0x2B,
                    Op::And => 0x23,
                    Op::Or => 0x0B,
                    _ => 0x33,
                };
                match b {
                    O::C(k) if fits(k) && op != Op::Mul => {
                        let digit = match op {
                            Op::Add => 0,
                            Op::Or => 1,
                            Op::And => 4,
                            Op::Sub => 5,
                            _ => 6,
                        };
                        self.c.alu_imm(w, digit, Rm::R(r), k as i32);
                    }
                    _ => {
                        let rm = match b {
                            O::V(v) => self.rm(v),
                            _ => Rm::R(self.int(b, RCX)),
                        };
                        if op == Op::Mul {
                            self.c.op(None, w, &[0x0F, 0xAF], r, rm);
                        } else {
                            self.c.op(None, w, &[code], r, rm);
                        }
                    }
                }
                self.done(d, r);
            }
        }
    }

    fn cast(&mut self, d: V, s: V, signed: bool) {
        let (ft, tt) = (self.t(s), self.t(d));
        match (ft.float(), tt.float()) {
            (false, false) => {
                let r = self.to(d, RAX);
                let rm = self.rm(s);
                if tt.size() > ft.size() {
                    self.extend(r, rm, ft, signed);
                } else {
                    self.c.op(None, true, &[0x8B], r, rm);
                }
                self.done(d, r);
            }
            (true, true) => {
                let r = self.to(d, FA);
                let x = self.float(s, FA);
                self.c.op(Some(if ft == T::F64 { 0xF2 } else { 0xF3 }), false, &[0x0F, 0x5A], r, Rm::R(x));
                self.done(d, r);
            }
            (false, true) => {
                let r = self.to(d, FA);
                let p = Some(if tt == T::F64 { 0xF2 } else { 0xF3 });
                self.wide(O::V(s), RAX, ft, signed);
                self.c.op(None, false, &[0x0F, 0x57], r, Rm::R(r));
                let big = ft == T::I64 && !signed;
                let mut end = 0;
                if big {
                    // Halve numbers above 2^63, keeping the lowest bit for rounding.
                    self.c.op(None, true, &[0x85], RAX, Rm::R(RAX));
                    let small = self.c.skip(0x9);
                    self.c.mov(RCX, RAX);
                    self.c.op(None, true, &[0xD1], 5, Rm::R(RAX));
                    self.c.alu_imm(false, 4, Rm::R(RCX), 1);
                    self.c.op(None, true, &[0x09], RCX, Rm::R(RAX));
                    self.c.op(p, true, &[0x0F, 0x2A], r, Rm::R(RAX));
                    self.c.op(p, false, &[0x0F, 0x58], r, Rm::R(r));
                    end = self.c.skip_always();
                    self.c.land(small);
                }
                self.c.op(p, true, &[0x0F, 0x2A], r, Rm::R(RAX));
                if big {
                    self.c.land(end);
                }
                self.done(d, r);
            }
            (true, false) => {
                let p = Some(if ft == T::F64 { 0xF2 } else { 0xF3 });
                let x = self.float(s, FA);
                if tt == T::I64 && !signed {
                    // 2^63 as a float, to split the range in two.
                    let half = if ft == T::F64 { 0x43E0_0000_0000_0000u64 } else { 0x5F00_0000 };
                    self.c.imm(RCX, half as i64);
                    self.c.op(Some(0x66), ft == T::F64, &[0x0F, 0x6E], FB, Rm::R(RCX));
                    self.ucomi(ft, x, Rm::R(FB));
                    let low = self.c.skip(0x2); // below, or NaN
                    self.c.movx(FA, x);
                    self.c.op(p, false, &[0x0F, 0x5C], FA, Rm::R(FB));
                    self.c.op(p, true, &[0x0F, 0x2C], RAX, Rm::R(FA));
                    self.c.imm(RCX, i64::MIN);
                    self.c.op(None, true, &[0x39], RCX, Rm::R(RAX));
                    let over = self.c.skip(0x4);
                    self.c.op(None, true, &[0x31], RCX, Rm::R(RAX));
                    let e1 = self.c.skip_always();
                    self.c.land(over);
                    self.c.imm(RAX, -1);
                    let e2 = self.c.skip_always();
                    self.c.land(low);
                    self.c.op(p, true, &[0x0F, 0x2C], RAX, Rm::R(x));
                    // Negative numbers and NaN (which converts to the minimum) give 0.
                    self.c.op(None, false, &[0x31], RCX, Rm::R(RCX));
                    self.c.op(None, true, &[0x85], RAX, Rm::R(RAX));
                    self.c.op(None, true, &[0x0F, 0x48], RAX, Rm::R(RCX));
                    self.c.land(e1);
                    self.c.land(e2);
                    self.done(d, RAX);
                    return;
                }
                self.c.op(p, true, &[0x0F, 0x2C], RAX, Rm::R(x));
                // The minimum may mean "did not fit": subtracting 1 overflows.
                self.c.alu_imm(true, 7, Rm::R(RAX), 1);
                let fine = self.c.skip(0x1);
                self.ucomi(ft, x, Rm::R(x));
                let num = self.c.skip(0xB);
                self.c.imm(RAX, 0);
                let e = self.c.skip_always();
                self.c.land(num);
                self.c.op(None, false, &[0x0F, 0x57], FB, Rm::R(FB));
                self.ucomi(ft, x, Rm::R(FB));
                let neg = self.c.skip(0x6);
                self.c.imm(RAX, i64::MAX);
                self.c.land(neg);
                self.c.land(e);
                self.c.land(fine);
                if tt != T::I64 {
                    let bits = tt.size() * 8;
                    let (lo, hi) = if signed { (-1i64 << (bits - 1), (1i64 << (bits - 1)) - 1) } else { (0, (1i64 << bits) - 1) };
                    for (k, cc) in [(lo, 0x4C), (hi, 0x4F)] {
                        self.c.imm(RCX, k);
                        self.c.op(None, true, &[0x39], RCX, Rm::R(RAX));
                        self.c.op(None, true, &[0x0F, cc], RAX, Rm::R(RCX));
                    }
                }
                self.done(d, RAX);
            }
        }
    }

    /// Moves arguments into place. `regs` holds the integer argument registers.
    fn args(&mut self, a: &[O], regs: &[u8]) -> usize {
        self.c_args(a, regs, &[])
    }
    fn c_args(&mut self, a: &[O], regs: &[u8], how: &[Pass]) -> usize {
        let (mut ints, mut floats, mut out) = (vec![], vec![], 0);
        for (i, o) in a.iter().enumerate() {
            if let Some(Pass::Bytes(n)) = how.get(i) {
                let from = self.int(*o, RAX);
                for k in (0..*n as i32).step_by(8) {
                    self.c.op(None, true, &[0x8B], RCX, Rm::M(from, None, k));
                    self.c.op(None, true, &[0x89], RCX, Rm::M(RSP, None, out + k));
                }
                out += up8(*n);
                continue;
            }
            let fl = matches!(o, O::V(v) if self.t(*v).float());
            let src = match *o {
                O::C(c) => Src::Imm(c),
                O::V(v) => match self.h(v) {
                    Home::R(r) | Home::X(r) => Src::R(r),
                    Home::S(s) => Src::Mem(s),
                    Home::None => Src::Imm(0),
                },
            };
            if fl && floats.len() < 8 {
                floats.push((floats.len() as u8, src));
            } else if !fl && ints.len() < regs.len() {
                ints.push((regs[ints.len()], src));
            } else {
                let to = Rm::M(RSP, None, out);
                out += 8;
                if fl {
                    let O::V(v) = *o else { unreachable!() };
                    let r = self.float(v, FA);
                    self.c.op(Some(0xF2), false, &[0x0F, 0x11], r, to);
                } else {
                    let mut r = self.int(*o, RAX);
                    if let Some((t, signed)) = how.get(i).and_then(small) {
                        self.extend(RAX, Rm::R(r), t, signed);
                        r = RAX;
                    }
                    self.c.op(None, true, &[0x89], r, to);
                }
            }
        }
        let n = floats.len();
        self.shuffle(ints, false);
        self.shuffle(floats, true);
        n
    }
    fn result(&mut self, d: Option<V>) {
        if let Some(d) = d {
            self.done(d, if self.t(d).float() { 0 } else { RAX });
        }
    }

    fn ins(&mut self, i: &I, m: &Module) {
        match i {
            I::Mov(d, s) => {
                if self.t(*d).float() {
                    let O::V(s) = *s else { unreachable!() };
                    let r = self.to(*d, FA);
                    let x = self.float(s, r);
                    self.done(*d, x);
                } else {
                    let r = self.to(*d, RAX);
                    let x = self.int(*s, r);
                    self.done(*d, x);
                }
            }
            I::FConst(d, bits) => {
                let r = self.to(*d, FA);
                if *bits == 0 {
                    self.c.op(None, false, &[0x0F, 0x57], r, Rm::R(r));
                } else {
                    self.c.imm(RAX, *bits as i64);
                    self.c.op(Some(0x66), true, &[0x0F, 0x6E], r, Rm::R(RAX));
                }
                self.done(*d, r);
            }
            I::Bin(op, d, a, b) => self.bin(*op, *d, *a, *b),
            I::FBin(op, d, a, b) => {
                let p = Some(if self.t(*d) == T::F64 { 0xF2 } else { 0xF3 });
                // The result replaces the first operand, so rather that one is given up.
                let (a, b) = if matches!(op, FOp::Add | FOp::Mul) && self.h(*a) != self.h(*d) && (self.h(*b) == self.h(*d) || matches!((self.h(*a), self.h(*b)), (Home::S(_), Home::X(_)))) { (b, a) } else { (a, b) };
                let code = match op {
                    FOp::Add => 0x58,
                    FOp::Mul => 0x59,
                    FOp::Sub => 0x5C,
                    FOp::Div => 0x5E,
                };
                let mut r = self.to(*d, FA);
                if self.h(*b) == Home::X(r) && self.h(*a) != Home::X(r) {
                    r = FA;
                }
                let x = self.float(*a, r);
                self.c.movx(r, x);
                let rm = self.rm(*b);
                self.c.op(p, false, &[0x0F, code], r, rm);
                self.done(*d, r);
            }
            I::FUn(op, d, a) => {
                let dbl = self.t(*d) == T::F64;
                let r = self.to(*d, FA);
                let x = self.float(*a, FB);
                match op {
                    FUn::Sqrt => self.c.op(Some(if dbl { 0xF2 } else { 0xF3 }), false, &[0x0F, 0x51], r, Rm::R(x)),
                    FUn::Floor | FUn::Ceil | FUn::Trunc => {
                        self.c.enc(Some(0x66), false, &[0x0F, 0x3A, if dbl { 0x0B } else { 0x0A }], r, Rm::R(x), false, 1);
                        self.c.b.push(match op {
                            FUn::Floor => 9,
                            FUn::Ceil => 10,
                            _ => 11,
                        });
                    }
                    FUn::Neg | FUn::Abs => {
                        let sign = if dbl { 1u64 << 63 } else { 1 << 31 };
                        let (mask, code) = if *op == FUn::Neg { (sign, 0x57) } else { (sign - 1, 0x54) };
                        self.c.movx(FB, x);
                        self.c.imm(RAX, mask as i64);
                        self.c.op(Some(0x66), true, &[0x0F, 0x6E], FA, Rm::R(RAX));
                        self.c.op(None, false, &[0x0F, code], FA, Rm::R(FB));
                        self.done(*d, FA);
                        return;
                    }
                }
                self.done(*d, r);
            }
            I::Cmp(c, t, d, a, b) => {
                let cc = self.compare(*c, *t, *a, *b);
                self.set(cc, *d);
            }
            I::FCmp(c, d, a, b) => {
                if !matches!(c, Cc::Eq | Cc::Ne) {
                    let cc = self.fcompare(*c, *a, *b);
                    self.set(cc, *d);
                    return;
                }
                let (x, rm) = (self.float(*a, FA), self.rm(*b));
                self.ucomi(self.t(*b), x, rm);
                // Equal means zero flag set and no NaN.
                let eq = *c == Cc::Eq;
                self.c.enc(None, false, &[0x0F, if eq { 0x94 } else { 0x95 }], 0, Rm::R(RAX), true, 0);
                self.c.enc(None, false, &[0x0F, if eq { 0x9B } else { 0x9A }], 0, Rm::R(RCX), true, 0);
                self.c.op(None, false, &[if eq { 0x21 } else { 0x09 }], RCX, Rm::R(RAX));
                self.done(*d, RAX);
            }
            I::Cast(d, s, signed) => self.cast(*d, *s, *signed),
            I::Bits(d, s) => {
                let w = self.t(*s).size() == 8;
                if self.t(*d).float() {
                    let (r, x) = (self.to(*d, FA), self.int(O::V(*s), RAX));
                    self.c.op(Some(0x66), w, &[0x0F, 0x6E], r, Rm::R(x));
                    self.done(*d, r);
                } else {
                    let (r, x) = (self.to(*d, RAX), self.float(*s, FA));
                    self.c.op(Some(0x66), w, &[0x0F, 0x7E], x, Rm::R(r));
                    self.done(*d, r);
                }
            }
            I::Load(d, a) | I::Peek(d, a) => {
                let at = self.addr(*a, RCX, RDX);
                let t = self.t(*d);
                if t.float() {
                    let r = self.to(*d, FA);
                    self.c.op(Some(if t == T::F64 { 0xF2 } else { 0xF3 }), false, &[0x0F, 0x10], r, at);
                    self.done(*d, r);
                } else {
                    let r = self.to(*d, RAX);
                    self.extend(r, at, t, false);
                    self.done(*d, r);
                }
            }
            I::Fetch(a) => {
                let at = self.addr(*a, RCX, RDX);
                self.c.op(None, false, &[0x0F, 0x18], 1, at); // prefetcht0
            }
            I::Store(t, a, s) | I::Poke(t, a, s) => {
                let at = self.addr(*a, RCX, RDX);
                match (*s, t) {
                    (O::V(v), T::F32 | T::F64) => {
                        let r = self.float(v, FA);
                        self.c.op(Some(if *t == T::F64 { 0xF2 } else { 0xF3 }), false, &[0x0F, 0x11], r, at);
                    }
                    (O::C(k), T::I32 | T::I64) if fits(k) => {
                        self.c.enc(None, *t == T::I64, &[0xC7], 0, at, false, 4);
                        self.c.b.extend((k as i32).to_le_bytes());
                    }
                    (O::C(k), T::I8) => {
                        self.c.enc(None, false, &[0xC6], 0, at, false, 1);
                        self.c.b.push(k as u8);
                    }
                    _ => {
                        let r = self.int(*s, RAX);
                        self.store(*t, r, at);
                    }
                }
            }
            I::Lea(d, a) => {
                let at = self.addr(*a, RCX, RDX);
                let r = self.to(*d, RAX);
                self.c.op(None, true, &[0x8D], r, at);
                self.done(*d, r);
            }
            I::Data(d, o) => self.global(*d, Target::Data(*o)),
            I::Rt(d) => self.global(*d, Target::Rt),
            I::Calls(d) if self.c.notes => self.global(*d, Target::Calls),
            I::Frame(d) if self.c.notes => {
                let r = self.to(*d, RAX);
                self.c.op(None, true, &[0x8D], r, Rm::M(RSP, None, self.frame));
                self.done(*d, r);
            }
            I::Calls(d) | I::Frame(d) => {
                let r = self.to(*d, RAX);
                self.c.op(None, false, &[0x31], r, Rm::R(r));
                self.done(*d, r);
            }
            I::FnAddr(d, f) => self.global(*d, Target::Fn(*f)),
            I::Tls(d) => {
                let r = self.to(*d, RAX);
                // mov r, gs:[0]: the state starts with its own address there.
                self.c.b.extend([0x65, 0x48 | (r >> 3) << 2, 0x8B, (r & 7) << 3 | 4, 0x25, 0, 0, 0, 0]);
                self.done(*d, r);
            }
            I::SetTls(_) => unreachable!("libraries are built by LLVM"),
            I::CallPtr(d, f, a) => {
                let r = self.int(O::V(*f), RAX);
                self.c.op(None, true, &[0x89], r, Rm::M(RSP, None, self.ptr_at));
                let a: Vec<O> = a.iter().map(|a| a.0).collect();
                self.args(&a, &ARGS);
                self.c.op(None, false, &[0xFF], 2, Rm::M(RSP, None, self.ptr_at));
                self.result(*d);
            }
            I::Atomic(op, d, p, a, b) => {
                let p = self.int(O::V(*p), RCX);
                let at = Rm::M(p, None, 0);
                match op {
                    AOp::Load => self.c.op(None, true, &[0x8B], RAX, at),
                    AOp::Add | AOp::Swap => {
                        let v = self.int(*a, RAX);
                        self.c.mov(RAX, v);
                        self.c.op(if *op == AOp::Add { Some(0xF0) } else { None }, true, if *op == AOp::Add { &[0x0F, 0xC1] } else { &[0x87] }, RAX, at);
                    }
                    AOp::Cas => {
                        let v = self.int(*b, RDX);
                        self.c.mov(RDX, v);
                        let v = self.int(*a, RAX);
                        self.c.mov(RAX, v);
                        self.c.op(Some(0xF0), true, &[0x0F, 0xB1], RDX, at);
                    }
                }
                self.done(*d, RAX);
            }
            I::Clone(d, a) => {
                self.args(a, &SYS_ARGS);
                self.c.imm(RAX, 56);
                self.c.b.extend([0x0F, 0x05]);
                self.c.op(None, true, &[0x85], RAX, Rm::R(RAX));
                let parent = self.c.skip(0x5);
                // The new thread: xor ebp, ebp; pop rax; pop rdi; call rax; ud2
                self.c.b.extend([0x31, 0xED, 0x58, 0x5F, 0xFF, 0xD0, 0x0F, 0x0B]);
                self.c.land(parent);
                self.result(Some(*d));
            }
            I::Switch(a, b) => {
                self.args(&[*a, *b], &SYS_ARGS);
                // A call of what follows, which returns on the other stack.
                self.c.b.extend([0xE8, 5, 0, 0, 0, 0xE9, SWITCH.len() as u8, 0, 0, 0]);
                self.c.b.extend(SWITCH);
            }
            I::Copy(a, b, n) => {
                if *n > INLINE {
                    let from = self.addr(*b, RCX, RDX);
                    self.c.op(None, true, &[0x8D], RCX, from);
                    let to = self.addr(*a, RDX, RAX);
                    self.c.op(None, true, &[0x8D], RDI, to);
                    self.c.mov(RSI, RCX);
                    self.c.imm(RDX, *n as i64);
                    self.c.call(Target::Help(0));
                    return;
                }
                let from = self.addr(*b, RCX, RDX);
                let to = self.addr(*a, RDX, RAX);
                self.pieces(*n, |s, o, k| {
                    let (f, t) = (Self::plus(from, o), Self::plus(to, o));
                    match k {
                        16 => {
                            s.c.op(None, false, &[0x0F, 0x10], FA, f);
                            s.c.op(None, false, &[0x0F, 0x11], FA, t);
                        }
                        _ => {
                            let ty = [T::I8, T::I16, T::I32, T::I64][k.trailing_zeros() as usize];
                            s.extend(RAX, f, ty, false);
                            s.store(ty, RAX, t);
                        }
                    }
                });
            }
            I::Vec(op, t, n, d, a, b) => {
                let p = packed(*op, *t).expect("split_lanes ran before");
                let (a, b) = if p.swap { (b, a) } else { (a, b) };
                let (a, b, d) = (self.addr(*a, RCX, RCX), self.addr(*b, RDX, RDX), self.addr(*d, RAX, RAX));
                let one = matches!(op, VOp::FUn(_));
                for o in (0..n * t.size()).step_by(16) {
                    self.c.op(None, false, &[0x0F, 0x10], FA, Self::plus(a, o));
                    if !one {
                        self.c.op(None, false, &[0x0F, 0x10], FB, Self::plus(b, o));
                    }
                    self.c.op(p.pre, false, p.opc, FA, Rm::R(if one { FA } else { FB }));
                    self.c.b.extend(p.imm);
                    if p.not {
                        self.c.op(Some(0x66), false, &[0x0F, 0x76], FB, Rm::R(FB));
                        self.c.op(Some(0x66), false, &[0x0F, 0xEF], FA, Rm::R(FB));
                    }
                    self.c.op(None, false, &[0x0F, 0x11], FA, Self::plus(d, o));
                }
            }
            // In whole registers: reading 16 bytes just written one by one makes the CPU wait.
            I::Fill(t, n, a, s) => {
                let at = self.addr(*a, RCX, RCX);
                match (*s, t) {
                    (O::V(v), T::F32 | T::F64) => {
                        let r = self.float(v, FA);
                        if r != FA {
                            self.c.op(None, false, &[0x0F, 0x28], FA, Rm::R(r));
                        }
                    }
                    _ => {
                        let r = self.int(*s, RAX);
                        match t {
                            T::I8 => self.c.enc(None, false, &[0x0F, 0xB6], RAX, Rm::R(r), true, 0),
                            T::I16 => self.c.op(None, false, &[0x0F, 0xB7], RAX, Rm::R(r)),
                            _ if r != RAX => self.c.op(None, true, &[0x8B], RAX, Rm::R(r)),
                            _ => {}
                        }
                        if let T::I8 | T::I16 = t {
                            self.c.enc(None, false, &[0x69], RAX, Rm::R(RAX), false, 4);
                            self.c.b.extend((if *t == T::I8 { 0x01010101u32 } else { 0x00010001 }).to_le_bytes());
                        }
                        self.c.op(Some(0x66), t.size() == 8, &[0x0F, 0x6E], FA, Rm::R(RAX));
                    }
                }
                // The lowest 8 or 4 bytes go everywhere.
                if t.size() == 8 {
                    self.c.op(Some(0x66), false, &[0x0F, 0x6C], FA, Rm::R(FA));
                } else {
                    self.c.enc(Some(0x66), false, &[0x0F, 0x70], FA, Rm::R(FA), false, 1);
                    self.c.b.push(0);
                }
                for o in (0..n * t.size()).step_by(16) {
                    self.c.op(None, false, &[0x0F, 0x11], FA, Self::plus(at, o));
                }
            }
            I::Mask(d, t, n, a) => {
                let held = self.held == Some(*a);
                let a = self.addr(*a, RCX, RCX);
                let (pre, code) = match t {
                    T::I8 => (Some(0x66), 0xD7),
                    T::I32 => (None, 0x50),
                    _ => (Some(0x66), 0x50),
                };
                if n * t.size() == 16 {
                    if !held {
                        self.c.op(None, false, &[0x0F, 0x10], FA, a);
                    }
                    let r = self.to(*d, RAX);
                    self.c.op(pre, false, &[0x0F, code], r, Rm::R(FA));
                    self.done(*d, r);
                    return;
                }
                self.c.op(None, false, &[0x31], RAX, Rm::R(RAX));
                // From the last 16 bytes to the first, moving up what is there.
                for o in (0..n * t.size()).step_by(16).rev() {
                    self.c.op(None, false, &[0x0F, 0x10], FA, Self::plus(a, o));
                    self.c.op(pre, false, &[0x0F, code], RDX, Rm::R(FA));
                    self.c.enc(None, true, &[0xC1], 4, Rm::R(RAX), false, 1);
                    self.c.b.push((16 / t.size()) as u8);
                    self.c.op(None, true, &[0x09], RDX, Rm::R(RAX));
                }
                self.done(*d, RAX);
            }
            I::Zero(a, n) => {
                let to = self.addr(*a, RCX, RDX);
                if *n > INLINE {
                    self.c.op(None, true, &[0x8D], RDI, to);
                    self.c.imm(RSI, 0);
                    self.c.imm(RDX, *n as i64);
                    self.c.call(Target::Help(2));
                    return;
                }
                if *n >= 16 {
                    self.c.op(None, false, &[0x0F, 0x57], FA, Rm::R(FA));
                }
                self.pieces(*n, |s, o, k| {
                    let t = Self::plus(to, o);
                    match k {
                        16 => s.c.op(None, false, &[0x0F, 0x11], FA, t),
                        1 => {
                            s.c.enc(None, false, &[0xC6], 0, t, false, 1);
                            s.c.b.push(0);
                        }
                        2 => {
                            s.c.enc(Some(0x66), false, &[0xC7], 0, t, false, 2);
                            s.c.b.extend([0; 2]);
                        }
                        _ => {
                            s.c.enc(None, k == 8, &[0xC7], 0, t, false, 4);
                            s.c.b.extend([0; 4]);
                        }
                    }
                });
            }
            I::MemCpy(a, b, n) | I::MemMove(a, b, n) | I::MemSet(a, b, n) => {
                self.args(&[*a, *b, *n], &ARGS);
                self.c.call(Target::Help(match i {
                    I::MemCpy(..) => 0,
                    I::MemMove(..) => 1,
                    _ => 2,
                }));
            }
            I::Call(d, f, a) => {
                self.args(a, &ARGS);
                self.c.call(Target::Fn(*f));
                self.result(*d);
            }
            I::Asm(n, p) => {
                self.args(&[O::V(*p)], &ARGS);
                self.c.call(Target::Asm(*n));
            }
            I::Ext(d, f, a) => {
                let e = &m.exts[*f as usize];
                let mut a = &a[..];
                if !e.parts.is_empty() {
                    let r = self.int(a[0], RAX);
                    self.c.op(None, true, &[0x89], r, Rm::M(RSP, None, self.ptr_at));
                    a = &a[1..];
                }
                let fl = self.c_args(a, &ARGS, &e.params);
                // C expects small integers widened to 32 bits.
                let mut k = 0;
                for p in e.params.iter().filter(|p| matches!(p, Pass::Signed(_)) || matches!(p, Pass::T(t) if !t.float())).take(6) {
                    if let Some((t, signed)) = small(p) {
                        self.extend(ARGS[k], Rm::R(ARGS[k]), t, signed);
                    }
                    k += 1;
                }
                self.c.imm(RAX, fl as i64);
                self.c.op(None, false, &[0xFF], 2, Rm::Rip(Target::Ext(*f)));
                if !e.parts.is_empty() {
                    self.c.op(None, true, &[0x8B], RCX, Rm::M(RSP, None, self.ptr_at));
                    let (mut ints, mut floats) = ([RAX, RDX].into_iter(), 0..2);
                    for (i, (t, _)) in e.parts.iter().enumerate() {
                        let at = Rm::M(RCX, None, i as i32 * 8);
                        if t.float() {
                            self.c.op(Some(if *t == T::F64 { 0xF2 } else { 0xF3 }), false, &[0x0F, 0x11], floats.next().unwrap(), at);
                        } else {
                            self.store(*t, ints.next().unwrap(), at);
                        }
                    }
                }
                self.result(*d);
            }
            I::Sys(d, a) => {
                if let O::C(n) = a[0] {
                    self.args(&a[1..], &SYS_ARGS);
                    self.c.imm(RAX, n);
                } else {
                    // No value lives in RCX, and moving the others may need RAX.
                    self.args(a, &[RCX, RDI, RSI, RDX, 10, 8, 9]);
                    self.c.mov(RAX, RCX);
                }
                self.c.b.extend([0x0F, 0x05]);
                self.result(Some(*d));
            }
        }
    }
    fn store(&mut self, t: T, r: u8, at: Rm) {
        match t {
            T::I8 => self.c.enc(None, false, &[0x88], r, at, true, 0),
            T::I16 => self.c.op(Some(0x66), false, &[0x89], r, at),
            _ => self.c.op(None, t == T::I64, &[0x89], r, at),
        }
    }
    fn global(&mut self, d: V, t: Target) {
        let r = self.to(d, RAX);
        self.c.op(None, true, &[0x8D], r, Rm::Rip(t));
        self.done(d, r);
    }
    fn pieces(&mut self, n: u32, mut f: impl FnMut(&mut Self, u32, u32)) {
        let mut o = 0;
        while o < n {
            let k = [16, 8, 4, 2, 1].into_iter().find(|k| *k <= n - o).unwrap();
            f(self, o, k);
            o += k;
        }
    }
}
