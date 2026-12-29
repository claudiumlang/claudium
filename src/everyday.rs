//! Everyday builds: the improvements that cost next to no time, before machine code is made.
//!
//! 1. Tiny functions are put in the place of calls. Those of the library may still panic,
//!    as call traces do not show them; others only if they call nothing.
//! 2. Parts of structs that nobody has the address of live in registers.
//! 3. What is worked out twice in a row is worked out once, checks of positions too.
//! 4. Products and constants that stay the same go in front of the loop.
//!
//! Each is one walk over the function. Functions that a debugger can show stay as written.
use crate::ast::Pos;
use crate::ir::*;

/// Instructions on the common way through a function that is put in place of a call.
const TINY: usize = 14;
/// Longer functions without a loop stay as they are.
const SHORT: usize = 80;
/// Parts of one value that may live in registers.
const PARTS: usize = 12;
/// How many results are remembered at a time.
const KNOWN: usize = 24;

/// A function to be put in place, and what is needed each time.
struct Tiny {
    f: Func,
    /// Parameters that it changes.
    set: Vec<bool>,
    /// The place of each block among those that are new for each call.
    at: Vec<B>,
}

pub fn improve(m: &mut Module) {
    let shown = m.vars;
    let tiny: Vec<Option<Tiny>> = if shown { vec![] } else { m.funcs.iter().enumerate().map(|(n, f)| is_tiny(f, n as u32).then(|| tiny(f))).collect() };
    let parts = crate::x64::shares(&m.funcs, crate::x64::crew(&m.funcs));
    let each = |f: &mut Func| {
        split_lanes(f, crate::x64::has_packed);
        // What runs once is not worth it, and most code does. Small functions may be
        // called from loops.
        let size: usize = f.order.iter().map(|b| f.blocks[*b as usize].ins.len()).sum();
        if shown || f.order.is_empty() || size > SHORT && f.order.iter().all(|b| f.blocks[*b as usize].depth == 0) {
            return;
        }
        let raw = put_in_place(f, &tiny) || f.lib || f.raw;
        take_apart(f);
        once(f, raw);
        out_of_loops(f);
    };
    if parts.len() == 1 {
        return m.funcs.iter_mut().for_each(each);
    }
    std::thread::scope(|s| {
        let mut rest = &mut m.funcs[..];
        for p in parts {
            let (mine, more) = std::mem::take(&mut rest).split_at_mut(p.len());
            rest = more;
            let each = &each;
            s.spawn(move || mine.iter_mut().for_each(each));
        }
    });
}

fn reg(f: &mut Func, t: T) -> V {
    f.vt.push(t);
    f.vt.len() as V - 1
}
/// Keeps the place in the source while a block is written anew.
#[derive(Default)]
struct Out {
    ins: Vec<I>,
    at: Vec<(u32, Pos)>,
}
impl Out {
    fn new(p: Option<Pos>) -> Out {
        Out { ins: vec![], at: p.map(|p| (0, p)).into_iter().collect() }
    }
    fn place(&mut self, p: Pos) {
        let n = self.ins.len() as u32;
        match self.at.last_mut() {
            Some(l) if l.0 == n => l.1 = p,
            _ => self.at.push((n, p)),
        }
    }
}

// ---- 1. tiny functions ----

fn is_tiny(f: &Func, me: u32) -> bool {
    if f.order.is_empty() || f.order.len() > 10 || f.export || f.noreturn || !f.marks.is_empty() || f.slots.iter().map(|s| s.0).sum::<u32>() > 64 {
        return false;
    }
    let mut n = 0;
    for b in f.order.iter().map(|b| &f.blocks[*b as usize]) {
        if b.depth > 0 || matches!(b.term, Term::None) {
            return false;
        }
        for i in &b.ins {
            match i {
                I::Call(_, g, _) if !f.lib || *g == me => return false,
                I::CallPtr(..) | I::Ext(..) if !f.lib => return false,
                I::Frame(_) | I::Calls(_) | I::SetTls(_) | I::Switch(..) | I::Clone(..) | I::Asm(..) | I::Sys(..) => return false,
                _ => {}
            }
        }
        n += if b.cold { 0 } else { b.ins.len() + matches!(b.term, Term::Br(..)) as usize };
    }
    n <= TINY
}

fn tiny(f: &Func) -> Tiny {
    let mut set = vec![false; f.params.len()];
    for d in f.blocks.iter().flat_map(|b| &b.ins).filter_map(I::def) {
        if let Some(k) = f.params.iter().position(|p| p.0 == d) {
            set[k] = true;
        }
    }
    let mut at = vec![B::MAX; f.blocks.len()];
    f.scan.iter().filter(|b| **b != f.order[0]).enumerate().for_each(|(k, b)| at[*b as usize] = k as B);
    Tiny { f: f.clone(), set, at }
}

/// Whether anything came in that may treat memory as it likes.
fn put_in_place(f: &mut Func, tiny: &[Option<Tiny>]) -> bool {
    let short = f.scan.iter().map(|b| f.blocks[*b as usize].ins.len()).sum::<usize>() <= SHORT;
    let here = |b: &Block| !b.cold && (short || b.depth > 0) && b.ins.iter().any(|i| matches!(i, I::Call(_, g, _) if tiny[*g as usize].is_some()));
    if !f.scan.iter().any(|b| here(&f.blocks[*b as usize])) {
        return false;
    }
    let mut raw = false;
    let mut scan = Vec::with_capacity(f.scan.len() * 2);
    for b in std::mem::take(&mut f.scan) {
        scan.push(b);
        if !here(&f.blocks[b as usize]) {
            continue;
        }
        let old = &mut f.blocks[b as usize];
        let (ins, at, term) = (std::mem::take(&mut old.ins), std::mem::take(&mut old.at), std::mem::replace(&mut old.term, Term::None));
        let mut at = at.into_iter().peekable();
        let mut now = None;
        let (mut cur, mut out) = (b, Out::default());
        for (k, i) in ins.into_iter().enumerate() {
            while let Some((_, p)) = at.next_if(|a| a.0 as usize <= k) {
                now = Some(p);
                out.place(p);
            }
            match i {
                I::Call(d, g, args) if tiny[g as usize].is_some() => {
                    let g = tiny[g as usize].as_ref().unwrap();
                    raw |= g.f.raw || g.f.lib && g.f.blocks.iter().flat_map(|b| &b.ins).any(|i| matches!(i, I::Load(..) | I::Store(..)));
                    copy_in(f, g, d, &args, &mut cur, &mut out, now, &mut scan);
                }
                i => out.ins.push(i),
            }
        }
        let c = &mut f.blocks[cur as usize];
        (c.ins, c.at, c.term) = (out.ins, out.at, term);
    }
    f.order = scan;
    tidy(f);
    raw
}

/// Writes `g` where it was called. `cur` and `out` are the block being written, before and after.
#[allow(clippy::too_many_arguments)]
fn copy_in(f: &mut Func, t: &Tiny, d: Option<V>, args: &[O], cur: &mut B, out: &mut Out, now: Option<Pos>, scan: &mut Vec<B>) {
    let g = &t.f;
    let (first, slots) = (f.vt.len() as V, f.slots.len() as u32);
    f.vt.extend(&g.vt);
    f.slots.extend(&g.slots);
    let mut new: Vec<O> = (0..g.vt.len() as V).map(|v| O::V(first + v)).collect();
    for (((p, _), a), set) in g.params.iter().zip(args).zip(&t.set) {
        let other = matches!(a, O::V(a) if f.vt[*a as usize] != g.vt[*p as usize]);
        if other || *set {
            out.ins.push(I::Mov(first + p, *a));
        } else {
            new[*p as usize] = *a;
        }
    }
    let depth = f.blocks[*cur as usize].depth;
    let start = f.blocks.len() as B;
    let entry = g.order[0];
    // One block for each but the first, then the one that goes on.
    let whole = g.order.len() == 1;
    // Its blocks form no loop, so none goes back to the first.
    let of = |b: B| start + t.at[b as usize];
    let after = start + g.order.len() as B - 1;
    if !whole {
        for b in g.scan.iter().filter(|b| **b != entry) {
            f.blocks.push(Block { ins: vec![], at: vec![], term: Term::None, depth, cold: g.blocks[*b as usize].cold });
        }
        f.blocks.push(Block { ins: vec![], at: vec![], term: Term::None, depth, cold: false });
    }
    for b in std::iter::once(entry).chain(g.scan.iter().copied().filter(|b| *b != entry)) {
        let from = &g.blocks[b as usize];
        let mut to = if b == entry { std::mem::take(out) } else { Out::new(now) };
        for i in &from.ins {
            let mut i = i.clone();
            i.change(&mut |x| match x {
                Piece::Def(v) => *v += first,
                Piece::Val(o) => {
                    if let O::V(v) = *o {
                        *o = new[v as usize];
                    }
                }
                Piece::Use(v) => *v = register(f, new[*v as usize], g.vt[*v as usize], &mut to.ins),
                Piece::Slot(s) => *s += slots,
            });
            to.ins.push(i);
        }
        let term = match from.term {
            Term::Jmp(b) => Term::Jmp(of(b)),
            Term::Br(v, y, n) => Term::Br(register(f, new[v as usize], g.vt[v as usize], &mut to.ins), of(y), of(n)),
            Term::Ret(o) => {
                if let (Some(d), Some(o)) = (d, o) {
                    to.ins.push(I::Mov(d, if let O::V(v) = o { new[v as usize] } else { o }));
                }
                Term::Jmp(after)
            }
            _ => Term::Unreachable,
        };
        if whole {
            *out = to;
            return;
        }
        let this = if b == entry { *cur } else { of(b) };
        if b != entry {
            scan.push(this);
        }
        let t = &mut f.blocks[this as usize];
        (t.ins, t.at, t.term) = (to.ins, to.at, term);
    }
    scan.push(after);
    *cur = after;
    *out = Out::new(now);
}
fn register(f: &mut Func, o: O, t: T, ins: &mut Vec<I>) -> V {
    match o {
        O::V(v) => v,
        O::C(_) => {
            let v = reg(f, t);
            ins.push(I::Mov(v, o));
            v
        }
    }
}

// ---- 2. structs in registers ----

#[derive(Default, Clone)]
struct Slot {
    /// Somebody has its address, or uses it in pieces that do not fit together.
    bad: bool,
    /// Where each part is, its type, and later its register.
    parts: Vec<(u32, T, V)>,
    /// How much single parts are used, and how much copying it whole would cost more.
    gain: f32,
    loss: f32,
    filled: bool,
    read: bool,
}
impl Slot {
    fn part(&mut self, off: i32, t: T, size: u32) {
        if off < 0 || off as u32 + t.size() > size {
            self.bad = true;
            return;
        }
        let off = off as u32;
        if self.parts.iter().any(|p| p.0 == off && p.1 == t) {
            return;
        }
        self.bad |= self.parts.len() == PARTS || self.parts.iter().any(|p| p.0 < off + t.size() && off < p.0 + p.1.size());
        self.parts.push((off, t, 0));
    }
    /// The parts between two places, or None if one lies across the border.
    fn within(&self, from: i32, n: u32) -> Option<Vec<(u32, T, V)>> {
        let (a, b) = (from, from + n as i32);
        let all: Vec<_> = self.parts.iter().filter(|p| (p.0 as i32) < b && (p.0 + p.1.size()) as i32 > a).copied().collect();
        all.iter().all(|p| p.0 as i32 >= a && (p.0 + p.1.size()) as i32 <= b).then_some(all)
    }
}
fn slot(a: &Addr) -> Option<usize> {
    match (a.base, a.idx) {
        (Base::Slot(s), None) => Some(s as usize),
        _ => None,
    }
}

fn take_apart(f: &mut Func) {
    if f.slots.is_empty() {
        return;
    }
    let n = f.vt.len();
    let mut defs = vec![0u32; n];
    f.params.iter().for_each(|p| defs[p.0 as usize] += 1);
    let scan = std::mem::take(&mut f.scan);
    scan.iter().flat_map(|b| &f.blocks[*b as usize].ins).filter_map(I::def).for_each(|d| defs[d as usize] += 1);
    // Registers that are nothing but the address of a slot.
    let mut leads: Vec<Option<(u32, i32)>> = vec![None; n];
    let mut uses = vec![0u32; n];
    for b in &scan {
        let b = &mut f.blocks[*b as usize];
        for i in &mut b.ins {
            i.each_addr(&mut |a| {
                if let Base::V(v) = a.base {
                    if let Some((s, o)) = leads[v as usize] {
                        if let Some(o) = o.checked_add(a.off) {
                            (a.base, a.off) = (Base::Slot(s), o);
                        }
                    }
                }
            });
            if let I::Lea(d, Addr { base: Base::Slot(s), idx: None, off }) = i {
                if defs[*d as usize] == 1 {
                    leads[*d as usize] = Some((*s, *off));
                }
            }
            i.uses(&mut |v| uses[v as usize] += 1);
        }
        if let Term::Br(v, ..) | Term::Ret(Some(O::V(v))) = b.term {
            uses[v as usize] += 1;
        }
    }
    let sizes: Vec<u32> = f.slots.iter().map(|s| s.0).collect();
    let mut all = vec![Slot::default(); sizes.len()];
    let mut pairs = vec![];
    for b in &scan {
        let b = &f.blocks[*b as usize];
        let w = if b.cold { 0.01 } else { 10f32.powi(b.depth.min(6) as i32) };
        for i in &b.ins {
            let fits = |t: T, o: &O| match o {
                O::V(v) => f.vt[*v as usize].float() == t.float() && (!t.float() || f.vt[*v as usize] == t),
                O::C(_) => true,
            };
            match i {
                I::Load(d, a) if slot(a).is_some() => {
                    let s = slot(a).unwrap();
                    all[s].part(a.off, f.vt[*d as usize], sizes[s]);
                    all[s].gain += w;
                }
                I::Store(t, a, o) if slot(a).is_some() && fits(*t, o) => {
                    let s = slot(a).unwrap();
                    all[s].part(a.off, *t, sizes[s]);
                    all[s].gain += w;
                }
                I::Zero(a, _) if slot(a).is_some() => all[slot(a).unwrap()].filled = true,
                I::Copy(a, b, n) => {
                    let (x, y) = (slot(a), slot(b));
                    if let Some(x) = x {
                        all[x].filled = true;
                        all[x].bad |= x == y.unwrap_or(usize::MAX) || a.off < 0 || a.off as u32 + n > sizes[x];
                    }
                    if let Some(y) = y {
                        all[y].read = true;
                        all[y].bad |= b.off < 0 || b.off as u32 + n > sizes[y];
                    }
                    if let (Some(x), Some(y)) = (x, y) {
                        pairs.push((x, a.off, y, b.off, *n));
                    }
                    for a in [a, b] {
                        if let (Base::Slot(s), Some(_)) = (a.base, a.idx) {
                            all[s as usize].bad = true;
                        }
                    }
                }
                I::Lea(d, _) if uses[*d as usize] == 0 => {}
                i => {
                    i.addrs(&mut |a| {
                        if let Base::Slot(s) = a.base {
                            all[s as usize].bad = true;
                        }
                    });
                }
            }
        }
    }
    // What is copied on needs all its bytes, also those that nobody looks at here.
    for (s, size) in all.iter_mut().zip(&sizes) {
        s.bad |= s.parts.is_empty() || *size > 128;
        if s.bad || !s.filled || !s.read {
            continue;
        }
        let mut at = 0;
        while at < *size && !s.bad {
            let next = s.parts.iter().filter(|p| p.0 >= at).map(|p| p.0).min().unwrap_or(*size);
            if next == at {
                at += s.parts.iter().find(|p| p.0 == at).unwrap().1.size();
                continue;
            }
            let t = [T::I64, T::I32, T::I16, T::I8].into_iter().find(|t| at % t.size() == 0 && at + t.size() <= next).unwrap();
            s.part(at as i32, t, *size);
            at += t.size();
        }
    }
    // Both sides of a copy have to agree on the parts.
    for round in 0..4 {
        let mut changed = false;
        for &(x, xo, y, yo, n) in &pairs {
            if all[x].bad || all[y].bad {
                continue;
            }
            let (Some(p), Some(q)) = (all[x].within(xo, n), all[y].within(yo, n)) else {
                (all[x].bad, all[y].bad) = (true, true);
                changed = true;
                continue;
            };
            let (was_x, was_y) = (all[x].parts.len(), all[y].parts.len());
            p.iter().for_each(|p| all[y].part(p.0 as i32 - xo + yo, p.1, sizes[y]));
            q.iter().for_each(|q| all[x].part(q.0 as i32 - yo + xo, q.1, sizes[x]));
            if all[x].parts.len() != was_x || all[y].parts.len() != was_y || all[x].bad || all[y].bad {
                changed = true;
                if round == 3 {
                    (all[x].bad, all[y].bad) = (true, true);
                }
            }
        }
        if !changed {
            break;
        }
    }
    for b in &scan {
        let b = &f.blocks[*b as usize];
        let w = if b.cold { 0.01 } else { 10f32.powi(b.depth.min(6) as i32) };
        for i in &b.ins {
            let (sides, n) = match i {
                I::Copy(a, b, n) => ([Some(a), Some(b)], *n),
                I::Zero(a, n) => ([Some(a), None], *n),
                _ => continue,
            };
            for a in sides.into_iter().flatten() {
                let Some(s) = slot(a) else { continue };
                match all[s].within(a.off, n) {
                    // A copy is a read and a write for each 16 bytes, or for each part.
                    Some(p) => all[s].loss += w * (p.len() as f32 - n.div_ceil(16) as f32),
                    None => all[s].bad = true,
                }
            }
        }
    }
    all.iter_mut().for_each(|s| s.bad |= s.loss > s.gain);
    // A slot that stays may be the reason for another one to stay.
    if all.iter().all(|s| s.bad) {
        f.scan = scan;
        return;
    }
    for s in all.iter_mut().filter(|s| !s.bad) {
        for p in &mut s.parts {
            f.vt.push(p.1);
            p.2 = f.vt.len() as V - 1;
        }
    }
    let good = |a: &Addr| slot(a).filter(|s| !all[*s].bad);
    let zero = |d: V, t: T| if t.float() { I::FConst(d, 0) } else { I::Mov(d, O::C(0)) };
    for b in &scan {
        let b = &mut f.blocks[*b as usize];
        let mut at = std::mem::take(&mut b.at).into_iter().peekable();
        let mut out = Out::default();
        for (k, i) in std::mem::take(&mut b.ins).into_iter().enumerate() {
            while let Some((_, p)) = at.next_if(|a| a.0 as usize <= k) {
                out.place(p);
            }
            let part = |s: usize, off: i32| all[s].parts.iter().find(|p| p.0 as i32 == off).unwrap().2;
            match i {
                I::Load(d, a) if good(&a).is_some() => out.ins.push(I::Mov(d, O::V(part(slot(&a).unwrap(), a.off)))),
                I::Store(t, a, o) if good(&a).is_some() => {
                    let p = part(slot(&a).unwrap(), a.off);
                    out.ins.push(match o {
                        O::C(c) if t.float() => I::FConst(p, if t == T::F32 { c as u32 as u64 } else { c as u64 }),
                        o => I::Mov(p, o),
                    });
                }
                I::Zero(a, n) if good(&a).is_some() => {
                    out.ins.extend(all[slot(&a).unwrap()].within(a.off, n).unwrap().iter().map(|p| zero(p.2, p.1)));
                }
                I::Copy(a, b, n) if good(&a).is_some() || good(&b).is_some() => {
                    let from = good(&b).map(|s| all[s].within(b.off, n).unwrap());
                    match (good(&a).map(|s| all[s].within(a.off, n).unwrap()), from) {
                        (Some(to), Some(_)) => out.ins.extend(to.iter().map(|p| I::Mov(p.2, O::V(part(slot(&b).unwrap(), p.0 as i32 - a.off + b.off))))),
                        (Some(to), None) => out.ins.extend(to.iter().map(|p| I::Load(p.2, Addr { off: b.off + p.0 as i32 - a.off, ..b }))),
                        (None, Some(from)) => out.ins.extend(from.iter().map(|p| I::Store(p.1, Addr { off: a.off + p.0 as i32 - b.off, ..a }, O::V(p.2)))),
                        _ => unreachable!(),
                    }
                }
                I::Lea(d, _) if uses[d as usize] == 0 => {}
                i => out.ins.push(i),
            }
        }
        (b.ins, b.at) = (out.ins, out.at);
    }
    for (s, a) in f.slots.iter_mut().zip(&all) {
        if !a.bad {
            *s = (0, 1);
        }
    }
    f.scan = scan;
}

// ---- 3. once is enough ----

/// What is known on the way to an instruction.
enum Fact {
    /// These two hold the same.
    Same(V, V),
    /// The register holds what this instruction would compute.
    Is(V, I),
    /// How a comparison ended.
    Went(Cc, T, O, O, bool),
}

fn once(f: &mut Func, raw: bool) {
    let mut into = vec![0u32; f.blocks.len()];
    for b in &f.scan {
        succs(&f.blocks[*b as usize].term).into_iter().flatten().for_each(|s| into[s as usize] += 1);
    }
    let mut facts: Vec<Fact> = Vec::with_capacity(KNOWN);
    // Registers that may be in a fact, as they were set or used before.
    let mut met = vec![false; f.vt.len()];
    // The block the facts are about, and what they are at its end.
    let mut last = B::MAX;
    let mut dropped = false;
    let scan = std::mem::take(&mut f.scan);
    for b in &scan {
        let mut block = std::mem::replace(&mut f.blocks[*b as usize], Block { ins: vec![], at: vec![], term: Term::None, depth: 0, cold: false });
        if block.cold {
            f.blocks[*b as usize] = block;
            continue;
        }
        let goes_on = last != B::MAX && into[*b as usize] == 1 && succs(&f.blocks[last as usize].term).contains(&Some(*b));
        if !goes_on {
            facts.clear();
        }
        for i in &mut block.ins {
            if facts.iter().any(|x| matches!(x, Fact::Same(..))) {
                let same = |v: V| facts.iter().find_map(|x| if let Fact::Same(a, b) = x { (*a == v).then_some(*b) } else { None }).unwrap_or(v);
                i.change(&mut |x| match x {
                    Piece::Val(O::V(v)) | Piece::Use(v) => *v = same(*v),
                    _ => {}
                });
            }
            let known = |i: &I| facts.iter().find_map(|x| match x {
                Fact::Is(v, j) if alike(i, j) => Some(*v),
                _ => None,
            });
            if let Some(d) = i.def() {
                if let Some(v) = remembered(i).then(|| known(i)).flatten().filter(|v| f.vt[*v as usize] == f.vt[d as usize]) {
                    *i = I::Mov(d, O::V(v));
                }
            }
            // What it changes is not known any more.
            match i {
                I::Store(t, a, _) => {
                    let (t, a) = (*t, *a);
                    facts.retain(|x| !matches!(x, Fact::Is(v, I::Load(_, l)) if !apart(raw, t, &a, f.vt[*v as usize], l)));
                }
                I::Poke(..) | I::Fill(..) | I::Vec(..) | I::Copy(..) | I::Zero(..) | I::MemCpy(..) | I::MemMove(..) | I::MemSet(..) | I::Call(..) | I::Ext(..) | I::CallPtr(..)
                | I::Sys(..) | I::Asm(..) | I::Atomic(..) | I::Clone(..) | I::Switch(..) | I::SetTls(_) | I::Peek(..) => facts.retain(|x| !matches!(x, Fact::Is(_, I::Load(..)))),
                _ => {}
            }
            let Some(d) = i.def() else { continue };
            i.uses(&mut |u| met[u as usize] = true);
            if std::mem::replace(&mut met[d as usize], true) {
            facts.retain(|x| match x {
                Fact::Same(a, b) => *a != d && *b != d,
                Fact::Is(v, i) => {
                    let mut ok = *v != d;
                    i.uses(&mut |u| ok &= u != d);
                    ok
                }
                Fact::Went(_, _, a, b, _) => *a != O::V(d) && *b != O::V(d),
            });
            }
            let mut itself = false;
            i.uses(&mut |u| itself |= u == d);
            if itself {
                continue;
            }
            let fact = match i {
                I::Mov(_, O::V(s)) if f.vt[*s as usize] == f.vt[d as usize] => Fact::Same(d, *s),
                i if remembered(i) => Fact::Is(d, i.clone()),
                _ => continue,
            };
            if facts.len() == KNOWN {
                facts.remove(0);
            }
            facts.push(fact);
        }
        if !facts.is_empty() {
            let same = |v: V| facts.iter().find_map(|x| if let Fact::Same(a, b) = x { (*a == v).then_some(*b) } else { None }).unwrap_or(v);
            match &mut block.term {
                Term::Br(v, ..) | Term::Ret(Some(O::V(v))) => *v = same(*v),
                _ => {}
            }
        }
        // A check that was made before goes only one way.
        if let Some(t) = block.test() {
            let (c, ty, x, y) = t.how;
            let went = facts.iter().find_map(|w| if let Fact::Went(a, b, p, q, r) = w { ((*a, *b, *p, *q) == (c, ty, x, y)).then_some(*r) } else { None });
            match went {
                Some(yes) => {
                    block.term = Term::Jmp(if yes { t.yes } else { t.no });
                    into[if yes { t.no } else { t.yes } as usize] -= 1;
                    dropped = true;
                }
                None if t.yes != t.no => {
                    // Facts go on into the block that is not cold.
                    if facts.len() == KNOWN {
                        facts.remove(0);
                    }
                    if f.blocks[t.yes as usize].cold {
                        facts.push(Fact::Went(c, ty, x, y, false));
                    }
                }
                None => {}
            }
        }
        last = *b;
        f.blocks[*b as usize] = block;
    }
    f.scan = scan;
    if dropped {
        f.order = std::mem::take(&mut f.scan);
        tidy(f);
    }
}
/// Worth remembering, and always the same for the same operands.
fn remembered(i: &I) -> bool {
    match i {
        I::Bin(op, ..) => !matches!(op, Op::SDiv | Op::UDiv | Op::SRem | Op::URem),
        I::Load(..) | I::Cast(..) | I::FBin(..) => true,
        I::Lea(_, a) => a.idx.is_some(),
        _ => false,
    }
}
fn alike(i: &I, j: &I) -> bool {
    match (i, j) {
        (I::Bin(o, _, a, b), I::Bin(p, _, x, y)) => o == p && a == x && b == y,
        (I::FBin(o, _, a, b), I::FBin(p, _, x, y)) => o == p && a == x && b == y,
        (I::Load(_, a), I::Load(_, b)) | (I::Lea(_, a), I::Lea(_, b)) => a == b,
        (I::Cast(_, a, s), I::Cast(_, b, t)) => a == b && s == t,
        _ => false,
    }
}
/// Whether a store leaves what was loaded as it is. In code without raw memory, a place
/// that holds a float holds nothing else while it can be reached.
fn apart(raw: bool, t: T, a: &Addr, u: T, b: &Addr) -> bool {
    if a.base == b.base && a.idx == b.idx {
        return a.off + t.size() as i32 <= b.off || b.off + u.size() as i32 <= a.off;
    }
    !raw && t.float() != u.float()
}

// ---- 4. loops ----

fn out_of_loops(f: &mut Func) {
    if f.scan.iter().all(|b| f.blocks[*b as usize].depth == 0) {
        return;
    }
    let mut place = vec![usize::MAX; f.blocks.len()];
    f.scan.iter().enumerate().for_each(|(k, b)| place[*b as usize] = k);
    // From a block back to an earlier one: a loop, if it is entered only there.
    let mut loops: Vec<(usize, usize)> = vec![];
    for (k, b) in f.scan.iter().enumerate() {
        for s in succs(&f.blocks[*b as usize].term).into_iter().flatten() {
            let h = place[s as usize];
            if h <= k {
                match loops.iter_mut().find(|l| l.0 == h) {
                    Some(l) => l.1 = k,
                    None => loops.push((h, k)),
                }
            }
        }
    }
    loops.sort_by_key(|l| l.1 - l.0);
    // How often each register is set, and the last loop looked at that sets it.
    let mut defs = vec![(0u32, usize::MAX); f.vt.len()];
    f.params.iter().for_each(|p| defs[p.0 as usize].0 += 1);
    f.scan.iter().flat_map(|b| &f.blocks[*b as usize].ins).filter_map(I::def).for_each(|d| defs[d as usize].0 += 1);
    for (this, (from, to)) in loops.into_iter().enumerate() {
        let mut before = None;
        let mut good = true;
        for (k, b) in f.scan.iter().enumerate().filter(|(k, _)| *k < from || *k > to) {
            for s in succs(&f.blocks[*b as usize].term).into_iter().flatten() {
                let at = place[s as usize];
                if at == from && before.is_none() && k < from && !f.blocks[*b as usize].cold {
                    before = Some(k);
                } else {
                    good &= at < from || at > to;
                }
            }
        }
        let (Some(before), true) = (before, good) else { continue };
        f.scan[from..=to].iter().flat_map(|b| &f.blocks[*b as usize].ins).filter_map(I::def).for_each(|d| defs[d as usize].1 = this);
        let mut moved = vec![];
        for b in f.scan[from..=to].iter().map(|b| *b as usize).filter(|b| !f.blocks[*b].cold) {
            for (n, i) in f.blocks[b].ins.iter().enumerate() {
                let stays = |o: &O| !matches!(o, O::V(v) if defs[*v as usize].1 == this);
                let d = match i {
                    I::Bin(Op::Mul, d, x, y) if stays(x) && stays(y) => *d,
                    I::FConst(d, bits) if *bits != 0 => *d,
                    _ => continue,
                };
                if defs[d as usize].0 == 1 {
                    defs[d as usize].1 = usize::MAX;
                    moved.push((b, n));
                }
            }
        }
        if moved.is_empty() {
            continue;
        }
        let mut ins = vec![];
        for (b, n) in moved {
            // Nobody reads this, so it becomes nothing.
            let gone = reg(f, T::I8);
            defs.push((1, usize::MAX));
            ins.push(std::mem::replace(&mut f.blocks[b].ins[n], I::Mov(gone, O::C(0))));
        }
        let b = &mut f.blocks[f.scan[before] as usize];
        // The comparison that decides stays next to the branch.
        let at = match (b.ins.last(), &b.term) {
            (Some(I::Cmp(_, _, d, ..) | I::FCmp(_, d, ..)), Term::Br(v, ..)) if d == v => b.ins.len() - 1,
            _ => b.ins.len(),
        };
        let n = ins.len() as u32;
        b.at.iter_mut().filter(|a| a.0 as usize >= at && a.0 > 0).for_each(|a| a.0 += n);
        b.ins.splice(at..at, ins);
    }
}
