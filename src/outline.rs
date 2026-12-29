//! Release builds: what a function does before it panics moves to a function of its own.
//!
//! Putting a message together takes many instructions. LLVM counts them when it decides
//! whether to merge a function into its callers, so `swap`, which moves two items but
//! explains well what was wrong, was called in the innermost loops.
use crate::ir::*;

/// Up to so many instructions stay where they are; the call would be no shorter.
const FEW: usize = 5;

pub fn outline(m: &mut Module) {
    for i in 0..m.funcs.len() {
        if m.funcs[i].order.is_empty() || crate::llvm::rare(&m.funcs[i]) {
            continue;
        }
        for start in ends(&m.funcs[i]) {
            let id = m.funcs.len() as u32;
            if let Some(mut f) = cut(&mut m.funcs[i], start, id) {
                f.name = format!("cold.{id}");
                m.funcs.push(f);
            }
        }
    }
}

/// Where parts begin that can only end in a panic.
fn ends(f: &Func) -> Vec<B> {
    let mut lost = vec![false; f.blocks.len()];
    let mut more = true;
    while more {
        more = false;
        for b in f.scan.iter().rev().map(|b| *b as usize) {
            let now = match f.blocks[b].term {
                Term::Unreachable => true,
                Term::Jmp(a) => lost[a as usize],
                Term::Br(_, a, b) => lost[a as usize] && lost[b as usize],
                _ => false,
            };
            more |= now && !lost[b];
            lost[b] |= now;
        }
    }
    let mut out = vec![];
    for b in &f.order {
        if !lost[*b as usize] {
            out.extend(succs(&f.blocks[*b as usize].term).into_iter().flatten().filter(|s| lost[*s as usize]));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Takes everything from block `start` on out of `f`, and leaves a call of function `id`,
/// which is the result. None if that would not help or needs more than numbers and parameters.
fn cut(f: &mut Func, start: B, id: u32) -> Option<Func> {
    let mut part = vec![start];
    let mut at = 0;
    while at < part.len() {
        for s in succs(&f.blocks[part[at] as usize].term).into_iter().flatten() {
            if !part.contains(&s) {
                part.push(s);
            }
        }
        at += 1;
    }
    let inside = |b: B| part.contains(&b);
    if part.iter().map(|b| f.blocks[*b as usize].ins.len()).sum::<usize>() <= FEW {
        return None;
    }
    // Nothing else may lead into the middle of it.
    if f.order.iter().any(|b| !inside(*b) && succs(&f.blocks[*b as usize].term).into_iter().flatten().any(|s| s != start && inside(s))) {
        return None;
    }
    // Which registers and slots each side has to do with.
    let (mut used, mut made, mut made_before) = (vec![], vec![false; f.vt.len()], vec![false; f.vt.len()]);
    let (mut slots, mut slots_before) = (vec![false; f.slots.len()], vec![false; f.slots.len()]);
    let mut place = vec![false; f.vt.len()];
    f.params.iter().for_each(|p| made_before[p.0 as usize] = true);
    for b in &f.order {
        let (here, block) = (inside(*b), &f.blocks[*b as usize]);
        for i in &block.ins {
            if let Some(d) = i.def() {
                if here { made[d as usize] = true } else { made_before[d as usize] = true }
            }
            i.addrs(&mut |a| match a.base {
                Base::Slot(s) => if here { slots[s as usize] = true } else { slots_before[s as usize] = true },
                Base::V(v) => place[v as usize] |= here,
            });
            if let I::Lea(d, _) = i {
                place[*d as usize] = true;
            }
            if here {
                i.uses(&mut |v| used.push(v));
            }
        }
        if let (true, Term::Br(v, ..)) = (here, &block.term) {
            used.push(*v);
        }
    }
    if slots.iter().zip(&slots_before).any(|(a, b)| *a && *b) || made.iter().zip(&made_before).any(|(a, b)| *a && *b) {
        return None;
    }
    used.sort();
    used.dedup();
    used.retain(|v| !made[*v as usize]);
    let mut params = vec![];
    for v in &used {
        match f.params.iter().find(|p| p.0 == *v) {
            Some(p) => params.push(*p),
            // As a number, an address would count as known to everybody.
            None if place[*v as usize] => return None,
            None => params.push((*v, PAttr::Plain)),
        }
    }
    let blocks = part.iter().map(|b| {
        let to = |b: B| part.iter().position(|p| *p == b).unwrap() as B;
        let mut new = f.blocks[*b as usize].clone();
        new.term = match new.term {
            Term::Jmp(a) => Term::Jmp(to(a)),
            Term::Br(v, a, b) => Term::Br(v, to(a), to(b)),
            t => t,
        };
        new
    }).collect();
    let order: Vec<B> = (0..part.len() as B).collect();
    let out = Func { lib: f.lib, params, noreturn: true, vt: f.vt.clone(), slots: f.slots.clone(), blocks, scan: order.clone(), order, ..Func::default() };
    let first = &mut f.blocks[start as usize];
    first.ins = vec![I::Call(None, id, used.into_iter().map(O::V).collect())];
    first.at.truncate(1);
    first.term = Term::Unreachable;
    f.order.retain(|b| *b == start || !inside(*b));
    f.scan.retain(|b| *b == start || !inside(*b));
    for b in part.into_iter().filter(|b| *b != start) {
        f.blocks[b as usize].ins.clear();
        f.blocks[b as usize].term = Term::Unreachable;
    }
    Some(out)
}
