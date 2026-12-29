//! Release builds: what a function reads of a borrowed value is passed in registers.
//!
//! A borrowed list is the address of its address and length. If the function only reads
//! those, its callers can as well: that saves the way through memory for each call, which
//! counts most for functions that call themselves with smaller and smaller slices. And LLVM
//! learns that nobody changes the items meanwhile. The same goes for small structs, and for
//! `mut` lists whose items change but not their number.
use crate::ir::*;

/// So many registers may take the place of one address, and all numbers of a call together.
const MOST: usize = 3;
const REGISTERS: usize = 6;

/// What a function reads behind one of its parameters, or None if it needs the address.
type Parts = Option<Vec<(u32, T)>>;

/// Functions that something else than an ordinary call can reach stay as they are.
pub fn fixed(m: &Module) -> Vec<bool> {
    let mut fixed = vec![false; m.funcs.len()];
    // A library has no `main`.
    fixed.get_mut(m.main as usize).into_iter().for_each(|f| *f = true);
    m.relocs.iter().for_each(|r| if let Rel::Fn(f) = r.1 { fixed[f as usize] = true });
    for f in &m.funcs {
        for b in &f.order {
            f.blocks[*b as usize].ins.iter().for_each(|i| if let I::FnAddr(_, g) = i { fixed[*g as usize] = true });
        }
    }
    fixed
}

pub fn thin(m: &mut Module) {
    let fixed = fixed(m);
    let mut parts: Vec<Vec<Parts>> = m.funcs.iter().zip(&fixed).map(|(f, fixed)| {
        f.params.iter().map(|p| (matches!(p.1, PAttr::Read(..) | PAttr::List | PAttr::Excl(..)) && !fixed && !f.export && !f.order.is_empty()).then(Vec::new)).collect()
    }).collect();
    for f in &m.funcs {
        for i in f.order.iter().flat_map(|b| &f.blocks[*b as usize].ins) {
            if let I::Call(_, g, args) = i {
                args.iter().zip(&mut parts[*g as usize]).for_each(|(o, p)| if let O::C(_) = o { *p = None });
            }
        }
    }
    // What one function needs, those that hand a parameter on to it need too.
    loop {
        let mut more = false;
        for f in 0..m.funcs.len() {
            if parts[f].iter().any(Option::is_some) {
                let new = needs(&m.funcs[f], f, &parts);
                more |= new != parts[f];
                parts[f] = new;
            }
        }
        if !more {
            break;
        }
    }
    let wanted = |f: usize, p: usize| -> Option<&Vec<(u32, T)>> { parts[f].get(p)?.as_ref() };
    // The types of the new registers: addresses are declared as such.
    let mut attrs: Vec<Vec<Vec<PAttr>>> = m.funcs.iter().enumerate().map(|(k, f)| {
        (0..f.params.len()).map(|p| match wanted(k, p) {
            Some(w) => w.iter().map(|(off, _)| if f.params[p].1 == PAttr::List && *off == 0 { if f.lib { PAttr::Address } else { PAttr::Items } } else { PAttr::Plain }).collect(),
            None => vec![],
        }).collect()
    }).collect();
    for (k, f) in m.funcs.iter().enumerate() {
        let mut address = vec![false; f.vt.len()];
        let all = || f.order.iter().flat_map(|b| &f.blocks[*b as usize].ins);
        all().for_each(|i| i.addrs(&mut |a| if let Base::V(v) = a.base { address[v as usize] = true }));
        for i in all() {
            if let I::Load(d, Addr { base: Base::V(v), idx: None, off }) = i {
                if address[*d as usize] {
                    if let Some(p) = f.params.iter().position(|p| p.0 == *v) {
                        if let Some(n) = wanted(k, p).and_then(|w| w.iter().position(|w| w == &(*off as u32, T::I64))) {
                            if attrs[k][p][n] == PAttr::Plain {
                                attrs[k][p][n] = PAttr::Address;
                            }
                        }
                    }
                }
            }
        }
    }
    for k in 0..m.funcs.len() {
        let f = &mut m.funcs[k];
        // The registers that stand for each part of each parameter.
        let mut new: Vec<(V, Vec<(u32, T, V)>)> = vec![];
        let mut params = vec![];
        for (p, &(v, a)) in f.params.iter().enumerate() {
            let Some(w) = wanted(k, p) else {
                params.push((v, a));
                continue;
            };
            let mut regs = vec![];
            for (&(off, t), a) in w.iter().zip(&attrs[k][p]) {
                f.vt.push(t);
                let r = f.vt.len() as V - 1;
                params.push((r, *a));
                regs.push((off, t, r));
            }
            new.push((v, regs));
        }
        f.params = params;
        for b in f.order.clone() {
            let b = &mut f.blocks[b as usize];
            let calls = b.ins.iter().any(|i| matches!(i, I::Call(_, g, _) if parts[*g as usize].iter().any(Option::is_some)));
            if new.is_empty() && !calls {
                continue;
            }
            let mut at = std::mem::take(&mut b.at).into_iter().peekable();
            for (n, i) in std::mem::take(&mut b.ins).into_iter().enumerate() {
                while let Some((_, p)) = at.next_if(|a| a.0 as usize <= n) {
                    b.at.push((b.ins.len() as u32, p));
                }
                match i {
                    I::Load(d, Addr { base: Base::V(v), idx: None, off }) if new.iter().any(|n| n.0 == v) => {
                        let regs = &new.iter().find(|n| n.0 == v).unwrap().1;
                        let r = regs.iter().find(|r| (r.0, r.1) == (off as u32, f.vt[d as usize])).unwrap().2;
                        b.ins.push(I::Mov(d, O::V(r)));
                    }
                    I::Call(d, g, args) if parts[g as usize].iter().any(Option::is_some) => {
                        let mut to = vec![];
                        for (p, o) in args.into_iter().enumerate() {
                            let (Some(w), O::V(v)) = (wanted(g as usize, p), o) else {
                                to.push(o);
                                continue;
                            };
                            let own = new.iter().find(|n| n.0 == v);
                            for &(off, t) in w {
                                if let Some(regs) = own {
                                    to.push(O::V(regs.1.iter().find(|r| (r.0, r.1) == (off, t)).unwrap().2));
                                    continue;
                                }
                                f.vt.push(t);
                                let r = f.vt.len() as V - 1;
                                b.ins.push(I::Load(r, Addr::v(v).plus(off)));
                                to.push(O::V(r));
                            }
                        }
                        b.ins.push(I::Call(d, g, to));
                    }
                    i => b.ins.push(i),
                }
            }
        }
    }
}

/// Looks at every use of the parameters that may still be split.
fn needs(f: &Func, k: usize, parts: &[Vec<Parts>]) -> Vec<Parts> {
    let mut out = parts[k].clone();
    let place = |v: V, out: &[Parts]| f.params.iter().position(|p| p.0 == v).filter(|p| out[*p].is_some());
    fn add(out: &mut [Parts], p: usize, part: (u32, T)) {
        if let Some(w) = &mut out[p] {
            if !w.contains(&part) {
                w.push(part);
                w.sort_by_key(|p| p.0);
            }
        }
    }
    for b in &f.order {
        let b = &f.blocks[*b as usize];
        for i in &b.ins {
            match i {
                I::Load(d, Addr { base: Base::V(v), idx: None, off }) if place(*v, &out).is_some() => {
                    add(&mut out, place(*v, &parts[k]).unwrap(), (*off as u32, f.vt[*d as usize]));
                }
                I::Call(_, g, args) => {
                    for (q, o) in args.iter().enumerate() {
                        let O::V(v) = o else { continue };
                        let Some(p) = place(*v, &out) else { continue };
                        match &parts[*g as usize][q] {
                            Some(w) => w.iter().for_each(|w| add(&mut out, p, *w)),
                            None => out[p] = None,
                        }
                    }
                }
                i => i.uses(&mut |v| if let Some(p) = place(v, &out) { out[p] = None }),
            }
            if let Some(p) = i.def().and_then(|d| place(d, &out)) {
                out[p] = None;
            }
        }
        if let Term::Br(v, ..) | Term::Ret(Some(O::V(v))) = b.term {
            if let Some(p) = place(v, &out) {
                out[p] = None;
            }
        }
    }
    let mut total = f.params.len();
    for w in &mut out {
        if let Some(n) = w.as_ref().map(Vec::len) {
            if n > MOST || total + n > REGISTERS + 1 {
                *w = None;
            } else {
                total = total + n - 1;
            }
        }
    }
    out
}
