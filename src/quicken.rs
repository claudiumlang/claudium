//! Release builds: loops that look for the smallest or largest float.
//!
//! `min(a, b)` is `b` where b < a and else `a`, so in a row of them it matters where a NaN
//! stands, and which of 0.0 and -0.0 comes first. LLVM therefore goes one by one. Such a
//! loop gets a second version that may ignore both, which LLVM turns into vectors, and
//! that notes every NaN it meets. It runs first. When there was one, or the result is 0,
//! the loop as written runs from the start; until then nothing but variables has changed.
use crate::ir::*;
use crate::llvm::{base, rare};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// The library's `min` or `max` for floats.
    Extreme,
    /// Short, and does nothing but compute.
    Plain,
    Other,
}
/// Longer loops hardly become vectors.
const MOST: usize = 40;

/// A variable that keeps the smallest or largest number so far.
struct Best {
    var: V,
    /// The result of `min` or `max`, and the number that is new there.
    result: V,
    new: V,
    /// Whether the variable is the first argument, which wins between zeros.
    first: bool,
}

pub fn quicken(m: &mut Module) {
    let kinds: Vec<Kind> = m.funcs.iter().map(|f| {
        let ins = || f.order.iter().flat_map(|b| &f.blocks[*b as usize].ins);
        if f.lib && matches!(base(f), "min" | "max") && f.ret.is_some_and(T::float) {
            Kind::Extreme
        } else if !f.order.is_empty() && f.blocks.iter().all(|b| b.depth == 0) && ins().count() <= MOST && ins().all(computes) {
            Kind::Plain
        } else {
            Kind::Other
        }
    }).collect();
    for f in &mut m.funcs {
        // Blocks left out of the order may name functions that are gone.
        let has = f.order.iter().map(|b| &f.blocks[*b as usize]).any(|b| b.depth > 0 && b.ins.iter().any(|i| matches!(i, I::Call(_, g, _) if kinds[*g as usize] == Kind::Extreme)));
        if has && !rare(f) {
            loops(f, &kinds);
        }
    }
}
fn computes(i: &I) -> bool {
    use I::*;
    matches!(i, Mov(..) | FConst(..) | Bin(..) | FBin(..) | FUn(..) | Cmp(..) | FCmp(..) | Cast(..) | Bits(..) | Load(..) | Lea(..) | Data(..))
}

fn loops(f: &mut Func, kinds: &[Kind]) {
    let mut defs = vec![0u32; f.vt.len()];
    f.params.iter().for_each(|p| defs[p.0 as usize] += 1);
    f.order.iter().flat_map(|b| &f.blocks[*b as usize].ins).filter_map(I::def).for_each(|d| defs[d as usize] += 1);
    let mut at = 0;
    while at < f.order.len() {
        let last = f.order[at];
        at += 1;
        // The same test stands before the loop and at its end.
        let Some(test) = f.blocks[last as usize].test() else { continue };
        let Some(from) = f.order[..at].iter().position(|b| *b == test.yes) else { continue };
        let Some(before) = f.order[..from].iter().copied().find(|b| f.blocks[*b as usize].test() == Some(test)) else { continue };
        let body = f.order[from..at].to_vec();
        if let Some(best) = bests(f, &body, before, test, &defs, kinds) {
            let new = double(f, &body, before, test, &defs, &best);
            at += new.len();
            f.order.splice(from..from, new);
            defs.resize(f.vt.len(), 2);
        }
    }
}

/// What the loop keeps, if it is one that can run twice and may become vectors.
fn bests(f: &Func, body: &[B], before: B, test: Test, defs: &[u32], kinds: &[Kind]) -> Option<Vec<Best>> {
    let block = |b: B| &f.blocks[b as usize];
    // Where a register gets its value, if that is one place, and an operand without copies.
    let made = |v: V| f.order.iter().flat_map(|b| &block(*b).ins).find(|i| defs[v as usize] == 1 && i.def() == Some(v));
    let origin = |mut o: O| loop {
        match o {
            O::V(v) => match made(v) {
                Some(I::Mov(_, from)) => o = *from,
                _ => return o,
            },
            _ => return o,
        }
    };
    let length = |o: O| match origin(o) {
        O::V(v) => match made(v) {
            Some(I::Load(_, a)) => Some(*a),
            _ => None,
        },
        _ => None,
    };
    // LLVM drops the check of a position that counts up to the length. Any other would
    // keep it from making vectors.
    let fits = |b: B| block(b).test().is_some_and(|t| t.how.0 == Cc::Uge && origin(t.how.2) == origin(test.how.2) && length(t.how.3).is_some() && length(t.how.3) == length(test.how.3));
    // Straight on, except into a panic.
    let mut seen = body.to_vec();
    for (k, b) in body[..body.len() - 1].iter().enumerate() {
        for to in succs(&block(*b).term).into_iter().flatten() {
            if block(to).cold && matches!(block(to).term, Term::Unreachable) && fits(*b) {
                seen.push(to);
            } else if !body[k + 1..].contains(&to) {
                return None;
            }
        }
    }
    let enters = |b: &B| *b != before && !body.contains(b) && succs(&block(*b).term).iter().flatten().any(|to| body.contains(to));
    let ins = || body.iter().flat_map(|b| &block(*b).ins);
    let works = |i: &I| computes(i) || matches!(i, I::Call(Some(_), g, _) if kinds[*g as usize] != Kind::Other);
    if ins().count() > MOST || !ins().all(works) || f.order.iter().any(enters) {
        return None;
    }
    let mut uses = vec![0u32; f.vt.len()];
    seen.iter().flat_map(|b| &block(*b).ins).for_each(|i| i.uses(&mut |v| uses[v as usize] += 1));
    // The only number the loop puts into v, if there is just one place.
    let only = |v: V| {
        let mut all = ins().filter(|i| i.def() == Some(v));
        match (all.next(), all.next()) {
            (Some(I::Mov(_, O::V(x))), None) => Some(*x),
            _ => None,
        }
    };
    let mut best = vec![];
    for i in ins() {
        let I::Call(Some(result), g, args) = i else { continue };
        let [O::V(a), O::V(b)] = args[..] else { continue };
        if kinds[*g as usize] != Kind::Extreme {
            continue;
        }
        for (old, new, first) in [(a, b, true), (b, a, false)] {
            // The argument is a copy of the variable, and the variable then a copy of the result.
            let var = if defs[old as usize] == 1 { only(old).unwrap_or(old) } else { old };
            if defs[*result as usize] == 1 && defs[var as usize] > 1 && only(var) == Some(*result) && [old, var, *result].iter().all(|v| uses[*v as usize] == 1) {
                best.push(Best { var, result: *result, new, first });
                break;
            }
        }
    }
    // LLVM cannot make vectors with other floats that go from one round to the next.
    let other = ins().filter_map(I::def).any(|d| defs[d as usize] > 1 && f.vt[d as usize].float() && !best.iter().any(|b| b.var == d));
    let counts = matches!(test.how.2, O::V(i) if defs[i as usize] > 1);
    (!best.is_empty() && !other && counts).then_some(best)
}

/// Makes the second version. Returns its blocks and those that decide what comes next.
fn double(f: &mut Func, body: &[B], before: B, test: Test, defs: &[u32], best: &[Best]) -> Vec<B> {
    let mut changes: Vec<V> = body.iter().flat_map(|b| &f.blocks[*b as usize].ins).filter_map(I::def).filter(|d| defs[*d as usize] > 1).collect();
    changes.sort();
    changes.dedup();
    let old: Vec<V> = changes.iter().map(|v| reg(f, f.vt[*v as usize])).collect();
    let before_loop = |v: V| old[changes.binary_search(&v).unwrap()];
    let depth = f.blocks[before as usize].depth;
    let start = f.blocks.len() as B;
    let copy = |b: B| body.iter().position(|x| *x == b).map_or(b, |k| start + k as B);
    // After the copies: was there a NaN, is a result 0, for each result a block that puts
    // the zero from before the loop back, and the way to the loop as written.
    let (nan, zero) = (start + body.len() as B, start + body.len() as B + 1);
    let again = zero + 1 + 2 * best.len() as B;
    // As wide as the floats, so that vectors have as many lanes. Not 0 after a NaN.
    let wide = if best.iter().all(|b| f.vt[b.var as usize] == T::F32) { T::I32 } else { T::I64 };
    let met = reg(f, wide);
    // Other names for the results, as the calls in the loop as written do care.
    let results: Vec<V> = best.iter().map(|b| reg(f, f.vt[b.result as usize])).collect();
    f.loose.extend(&results);

    for b in body {
        let Block { ins, at, term, depth, cold } = f.blocks[*b as usize].clone();
        let (mut out, mut places, mut noted) = (vec![], vec![], vec![]);
        for (k, mut i) in ins.into_iter().enumerate() {
            places.extend(at.iter().filter(|a| a.0 as usize == k).map(|a| (out.len() as u32, a.1)));
            if let I::Call(Some(v), ..) | I::Mov(_, O::V(v)) = &mut i {
                if let Some(k) = best.iter().position(|b| b.result == *v) {
                    *v = results[k];
                    if matches!(i, I::Call(..)) && !noted.contains(&best[k].new) {
                        noted.push(best[k].new);
                        note(f, &mut out, best[k].new, met);
                    }
                }
            }
            out.push(i);
        }
        let term = match term {
            Term::Jmp(b) => Term::Jmp(copy(b)),
            Term::Br(v, a, b) if b == test.no => Term::Br(v, copy(a), nan),
            Term::Br(v, a, b) => Term::Br(v, copy(a), copy(b)),
            t => t,
        };
        f.blocks.push(Block { ins: out, at: places, term, depth, cold });
    }

    let block = |f: &mut Func, ins: Vec<I>, term: Term| f.blocks.push(Block { ins, at: vec![], term, depth, cold: false });
    let c = reg(f, T::I8);
    block(f, vec![I::Cmp(Cc::Ne, wide, c, O::V(met), O::C(0))], Term::Br(c, again, zero));
    let (matters, mut ins) = (reg(f, T::I8), vec![]);
    ins.push(I::Mov(matters, O::C(0)));
    for b in best {
        let is = is_zero(f, &mut ins, b.var);
        let mut both = is;
        if b.first {
            // One from before the loop stays, whatever zeros come later.
            let was = is_zero(f, &mut ins, before_loop(b.var));
            both = reg(f, T::I8);
            ins.push(I::Cmp(Cc::Ugt, T::I8, both, O::V(is), O::V(was)));
        }
        ins.push(I::Bin(Op::Or, matters, O::V(matters), O::V(both)));
    }
    block(f, ins, Term::Br(matters, again, zero + 1));
    for (k, b) in best.iter().enumerate() {
        let (this, mut ins) = (zero + 1 + 2 * k as B, vec![]);
        let next = if this + 2 == again { test.no } else { this + 2 };
        let is = is_zero(f, &mut ins, b.var);
        block(f, ins, Term::Br(is, this + 1, next));
        block(f, vec![I::Mov(b.var, O::V(before_loop(b.var)))], Term::Jmp(next));
    }
    let (how, c) = (test.how, reg(f, T::I8));
    let mut ins: Vec<I> = changes.iter().zip(&old).map(|(v, o)| I::Mov(*v, O::V(*o))).collect();
    ins.push(I::Cmp(how.0, how.1, c, how.2, how.3));
    block(f, ins, Term::Br(c, test.yes, test.no));

    // Into the second version instead of the first.
    let mut ins = std::mem::take(&mut f.blocks[before as usize].ins);
    let last = ins.pop().unwrap();
    ins.extend(changes.iter().zip(&old).map(|(v, o)| I::Mov(*o, O::V(*v))));
    ins.push(I::Mov(met, O::C(0)));
    best.iter().for_each(|b| note(f, &mut ins, b.var, met));
    ins.push(last);
    let b = &mut f.blocks[before as usize];
    b.ins = ins;
    if let Term::Br(_, yes, no) = &mut b.term {
        (*yes, *no) = (copy(test.yes), nan);
    }
    (start..=again).collect()
}
fn reg(f: &mut Func, t: T) -> V {
    f.vt.push(t);
    f.vt.len() as V - 1
}
/// Changes `met` from 0 if x is NaN.
fn note(f: &mut Func, ins: &mut Vec<I>, x: V, met: V) {
    let t = f.vt[met as usize];
    let (c, one) = (reg(f, T::I8), reg(f, t));
    // Counting is a step less in vectors, but 32 bits could get back to 0.
    let op = if t == T::I64 { Op::Add } else { Op::Or };
    ins.extend([I::FCmp(Cc::Ne, c, x, x), I::Cast(one, c, false), I::Bin(op, met, O::V(met), O::V(one))]);
}
fn is_zero(f: &mut Func, ins: &mut Vec<I>, x: V) -> V {
    let (zero, c) = (reg(f, f.vt[x as usize]), reg(f, T::I8));
    ins.extend([I::FConst(zero, 0), I::FCmp(Cc::Eq, c, x, zero)]);
    c
}
