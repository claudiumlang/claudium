//! Release builds: a panic in the library also says which line of the program asked for it.
//!
//! Everyday builds list the functions that were being called, from a table that says how to
//! walk up the stack. LLVM merges and reorders too much for that. So library functions that
//! may panic get one more parameter: 0, or the address of a text such as `main.cld:12`. LLVM
//! drops it again wherever it merges the function into its caller.
use crate::ir::*;
use std::collections::HashMap;

/// They take that text as their last argument, 0 if the panic is in the program itself.
const PANICS: [&str; 3] = ["__panic", "__panic_index", "__panic_slice"];

pub fn blame(m: &mut Module) {
    let fixed = crate::thin::fixed(m);
    let panics: Vec<bool> = m.funcs.iter().map(|f| f.lib && PANICS.contains(&crate::llvm::base(f))).collect();
    // A list with too many items for any computer is not worth a parameter for each `push`.
    let may = |f: usize| m.funcs[f].lib && !fixed[f] && !m.funcs[f].export && !panics[f] && crate::llvm::base(&m.funcs[f]) != "__too_long";
    let callees = |f: &Func| -> Vec<u32> {
        let all = f.order.iter().flat_map(|b| &f.blocks[*b as usize].ins);
        all.filter_map(|i| if let I::Call(_, g, _) = i { Some(*g) } else { None }).collect()
    };
    // Where a function that is not for programs, or a map, checks a position, that is its own,
    // and no caller can make it wrong. A parameter more made maps up to 1.6 times slower.
    let own = |f: &Func| crate::llvm::base(f).starts_with("__") || f.blocks.iter().flat_map(|b| &b.at).any(|a| m.files[a.1.file as usize] == "std/map.cld");
    let mut callers = vec![vec![]; m.funcs.len()];
    for f in (0..m.funcs.len()).filter(|f| may(*f)) {
        let own = own(&m.funcs[f]);
        let all = callees(&m.funcs[f]).into_iter();
        all.filter(|g| !own || !panics[*g as usize] || crate::llvm::base(&m.funcs[*g as usize]) == PANICS[0]).for_each(|g| callers[g as usize].push(f));
    }
    let mut asks = vec![false; m.funcs.len()];
    let mut left: Vec<usize> = (0..m.funcs.len()).filter(|f| panics[*f]).collect();
    while let Some(g) = left.pop() {
        for f in &callers[g] {
            if !std::mem::replace(&mut asks[*f], true) {
                left.push(*f);
            }
        }
    }
    let mut known: HashMap<(u32, u32), u32> = HashMap::new();
    for (k, f) in m.funcs.iter_mut().enumerate() {
        let who = asks[k].then(|| {
            f.vt.push(T::I64);
            f.params.push((f.vt.len() as V - 1, PAttr::Plain));
            O::V(f.vt.len() as V - 1)
        });
        for b in f.order.clone() {
            let b = &mut f.blocks[b as usize];
            if !b.ins.iter().any(|i| matches!(i, I::Call(_, g, _) if asks[*g as usize] || panics[*g as usize])) {
                continue;
            }
            let mut at = std::mem::take(&mut b.at).into_iter().peekable();
            for (n, mut i) in std::mem::take(&mut b.ins).into_iter().enumerate() {
                while let Some((_, p)) = at.next_if(|a| a.0 as usize <= n) {
                    b.at.push((b.ins.len() as u32, p));
                }
                match &mut i {
                    I::Call(_, g, args) if panics[*g as usize] => {
                        if let (Some(who), Some(last)) = (who, args.last_mut()) {
                            *last = who;
                        }
                    }
                    I::Call(_, g, args) if asks[*g as usize] => args.push(match (who, b.at.last()) {
                        (Some(who), _) => who,
                        (None, Some((_, p))) if !f.lib => {
                            let text = *known.entry((p.file, p.line)).or_insert_with(|| {
                                let from = m.data.len() as u32;
                                m.data.extend(format!("{}:{}\0", m.files[p.file as usize], p.line).bytes());
                                from
                            });
                            f.vt.push(T::I64);
                            b.ins.push(I::Data(f.vt.len() as V - 1, text));
                            O::V(f.vt.len() as V - 1)
                        }
                        _ => O::C(0),
                    }),
                    _ => {}
                }
                b.ins.push(i);
            }
        }
    }
}
