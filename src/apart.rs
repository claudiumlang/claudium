//! Release builds: big pieces of the library are optimized apart from the program.
//!
//! LLVM needs half a second for `sort` of decimals and a tenth of that for a small program,
//! in every build, though the library is always the same. So a function of the library that
//! brings along a lot of code nobody else calls gets parts of its own, and `cache.rs` keeps
//! what LLVM makes of them. That only helps if their text is the same in the next build, and in
//! other programs: names must not depend on what else there is, nor the order of functions.
use crate::ir::*;
use crate::llvm::callees;
use std::collections::HashMap;
use std::fmt::Write;
use std::hash::{DefaultHasher, Hasher};

/// So many instructions are worth parts of their own.
const BIG: usize = 1000;

/// The pieces, each beginning with the function that the rest of the program calls. `ready`
/// tells which functions LLVM does not see; they are left out, but not what they call.
pub fn pieces(m: &mut Module, ready: impl Fn(&Func) -> bool) -> Vec<Vec<u32>> {
    if m.kind != Kind::Program || m.debug {
        return vec![];
    }
    let n = m.funcs.len();
    let ready: Vec<bool> = m.funcs.iter().map(ready).collect();
    let sizes: Vec<usize> = m.funcs.iter().zip(&ready).map(|(f, r)| if *r { 0 } else { crate::llvm::size(f) }).collect();
    let calls: Vec<Vec<u32>> = m.funcs.iter().map(|f| callees(f).map(|c| c.0).collect()).collect();
    let mut callers: Vec<Vec<u32>> = vec![vec![]; n];
    calls.iter().enumerate().for_each(|(f, all)| all.iter().for_each(|c| callers[*c as usize].push(f as u32)));
    let mut pinned = vec![false; n];
    pinned[m.main as usize] = true;
    m.relocs.iter().for_each(|r| if let Rel::Fn(f) = r.1 { pinned[f as usize] = true });
    let free = |f: u32| m.funcs[f as usize].lib && !m.funcs[f as usize].export && !pinned[f as usize];
    // What a function calls and what that calls, in the order in which it is met.
    let reach = |from: &[u32], ok: &dyn Fn(u32) -> bool| {
        let (mut seen, mut out) = (vec![false; n], vec![]);
        let mut work: Vec<u32> = from.iter().rev().copied().collect();
        while let Some(f) = work.pop() {
            if ok(f) && !std::mem::replace(&mut seen[f as usize], true) {
                out.push(f);
                work.extend(calls[f as usize].iter().rev());
            }
        }
        out
    };
    let sum = |all: &[u32]| all.iter().map(|f| sizes[*f as usize]).sum::<usize>();
    let firsts = (0..n as u32).filter(|f| free(*f) && !ready[*f as usize] && callers[*f as usize].iter().any(|c| !m.funcs[*c as usize].lib));
    let mut found: Vec<(usize, u32)> = firsts.map(|f| (sum(&reach(&[f], &free)), f)).filter(|f| f.0 >= BIG).collect();
    found.sort_by_key(|(size, f)| (usize::MAX - size, *f));
    let mut taken = vec![false; n];
    let mut out: Vec<Vec<u32>> = vec![];
    for (_, first) in found {
        let mut all = reach(&[first], &|f| free(f) && !taken[f as usize]);
        // Only what nobody else calls.
        loop {
            let mut inside = vec![false; n];
            all.iter().for_each(|f| inside[*f as usize] = true);
            let before = all.len();
            all.retain(|f| *f == first || callers[*f as usize].iter().all(|c| inside[*c as usize]));
            if all.len() == before {
                break;
            }
        }
        all.retain(|f| !ready[*f as usize]);
        if all.first() == Some(&first) && sum(&all) >= BIG {
            all.iter().for_each(|f| taken[*f as usize] = true);
            out.push(all);
        }
    }
    let named = reach(&out.concat(), &|_| true);
    rename(m, &named);
    out
}

struct Hash(DefaultHasher);
impl Write for Hash {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.write(s.as_bytes());
        Ok(())
    }
}

/// Names these functions after what is in them, instead of by their number.
fn rename(m: &mut Module, all: &[u32]) {
    let stem = |f: &Func| f.name.rsplit_once('.').map(|n| n.0.to_string());
    let mut now: HashMap<u32, u64> = all.iter().map(|f| {
        let (f, mut h) = (*f, Hash(DefaultHasher::new()));
        let x = &m.funcs[f as usize];
        let _ = write!(h, "{:?}{:?}{:?}{}{:?}{:?}{:?}", stem(x), x.params, x.ret, x.noreturn, x.vt, x.slots, x.order);
        for b in x.order.iter().map(|b| &x.blocks[*b as usize]) {
            for i in &b.ins {
                let _ = match i {
                    I::Call(d, _, a) => write!(h, "call{d:?}{a:?}"),
                    I::FnAddr(d, _) => write!(h, "function{d}"),
                    I::Data(d, at) => write!(h, "data{d}{:?}", m.text(*at)),
                    I::Ext(d, f, a) => write!(h, "ext{d:?}{}{a:?}", m.exts[*f as usize].name),
                    I::Asm(n, p) => write!(h, "asm{p}{:?}", m.asms[*n as usize].ready),
                    i => write!(h, "{i:?}"),
                };
            }
            let _ = write!(h, "{:?}{}{}", b.term, b.depth, b.cold);
        }
        (f, h.0.finish())
    }).collect();
    // Two that differ only in what they call, or in what that calls.
    for _ in 0..4 {
        now = all.iter().map(|f| {
            let mut h = DefaultHasher::new();
            h.write_u64(now[f]);
            callees(&m.funcs[*f as usize]).for_each(|c| h.write_u64(now[&c.0]));
            (*f, h.finish())
        }).collect();
    }
    let mut used: HashMap<String, u32> = HashMap::new();
    for f in all {
        let x = &mut m.funcs[*f as usize];
        let (Some(stem), false) = (stem(x), x.export) else { continue };
        let name = format!("{stem}.{:016x}", now[f]);
        let times = used.entry(name.clone()).or_default();
        x.name = if *times == 0 { name } else { format!("{name}_{times}") };
        *times += 1;
    }
}
