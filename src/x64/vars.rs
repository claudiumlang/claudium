//! Where debuggers find the variables of a finished function.
//!
//! A variable on the stack stays there. A register is shared: it holds a variable from
//! where that is set to where something else is put there or a call loses it. Which of
//! these came last is worked out along all paths, as for any other question about data.
use super::*;

/// What debuggers need to know about the variables of all functions. There are thousands
/// of these, so each kind is in one list.
#[derive(Default)]
pub struct Vars {
    pub all: Vec<Shown>,
    pub marks: Vec<Pair>,
    /// In DWARF's language.
    pub code: Vec<u8>,
    pub parts: Vec<(u32, u32)>,
}
/// Where something is: a range of `Vars::code`, and between which addresses that applies:
/// a range of `Vars::parts`. If that is empty, wherever the variable has its name.
#[derive(Clone, Copy)]
pub struct Place {
    pub code: (u32, u32),
    pub parts: (u32, u32),
}
/// Where a parameter came, and where a variable is.
pub type Shown = [Option<Place>; 2];
/// Which instruction of a block sets which register, or is a call, and which of these
/// belong to each block. The allocator looks at every instruction anyway.
pub struct Seen {
    pub list: Vec<(u32, V)>,
    pub of: Vec<(u32, u32)>,
}
pub const CALL: V = V::MAX;
/// An address in the ordinary code of a function, and one in the rare code after it.
pub type Pair = [u32; 2];

/// Numbered differently than in instructions.
pub fn number(r: u8) -> u8 {
    [0, 2, 1, 3, 7, 6, 4, 5, 8, 9, 10, 11, 12, 13, 14, 15][r as usize]
}
/// An operation followed by a signed number.
fn with(o: &mut Vec<u8>, op: u8, n: i32) {
    o.push(op);
    crate::dwarf::sleb(o, n as i64);
}

/// The registers of the IR that say where a variable is.
pub fn needs(at: &At) -> [Option<V>; 2] {
    match at {
        At::V(v) => [Some(*v), None],
        At::M(a) => [if let Base::V(v) = a.base { Some(v) } else { None }, a.idx.map(|i| i.0)],
        At::Apart => [None, None],
    }
}

impl Fx<'_> {
    /// From the start of the frame, which is what the caller's `rsp` was before the call.
    fn in_frame(&self, o: &mut Vec<u8>, at: i32) {
        with(o, 0x91, at - self.frame - 8);
    }
    /// The number in a register plus `off`. False if it is nowhere.
    fn sum(&self, o: &mut Vec<u8>, h: Home, off: i32) -> bool {
        match h {
            Home::R(r) => with(o, 0x70 + number(r), off),
            Home::S(at) => {
                self.in_frame(o, at);
                o.push(6);
                if off != 0 {
                    with(o, 0x11, off);
                    o.push(0x22);
                }
            }
            _ => return false,
        }
        true
    }
    /// Writes down where something is, and gives where that is written.
    fn place(&self, o: &mut Vec<u8>, at: &At, home: impl Fn(V) -> Home) -> Option<(u32, u32)> {
        let from = o.len() as u32;
        match at {
            At::V(v) => match home(*v) {
                Home::R(r) => o.push(0x50 + number(r)),
                Home::X(r) => o.push(0x61 + r),
                Home::S(at) => self.in_frame(o, at),
                Home::None => return None,
            },
            At::M(a) => {
                match a.base {
                    Base::Slot(s) => self.in_frame(o, self.slots[s as usize] + a.off),
                    Base::V(v) => self.sum(o, home(v), a.off).then_some(())?,
                }
                if let Some((i, scale)) = a.idx {
                    self.sum(o, home(i), 0).then_some(())?;
                    o.extend([0x30 + scale, 0x1E, 0x22]);
                }
            }
            At::Apart => return None,
        }
        Some((from, o.len() as u32))
    }

    /// Adds where each variable is, and the address of each mark and of the end.
    pub fn shown(&self, seen: &Seen, to: &mut Vars) {
        let f = self.f;
        let end = self.c.b.len() as u32;
        let start = self.c.infos.last().unwrap().start;
        let body = self.c.infos.last().unwrap().body;
        let first = f.order[0];
        let ready = self.at[first as usize];

        let rare = |b: B| f.blocks[b as usize].cold && b != first;
        let mut next = [f.order.iter().find(|b| rare(**b)).map_or(end, |b| self.at[*b as usize]), end];
        let whole = next;
        let mut pairs = vec![next; f.blocks.len()];
        for b in f.scan.iter().rev() {
            next[rare(*b) as usize] = self.at[*b as usize];
            pairs[*b as usize] = next;
        }
        to.marks.extend(f.marks.iter().map(|(b, i, _)| {
            let mut p = pairs[*b as usize];
            p[rare(*b) as usize] = self.starts[(self.first[*b as usize] + i) as usize];
            p
        }));
        to.marks.push(whole);

        let mut regs: Vec<V> = f.vars.iter().flat_map(|v| needs(&v.at)).flatten().filter(|v| matches!(self.h(*v), Home::R(_) | Home::X(_))).collect();
        regs.sort_unstable();
        regs.dedup();
        let mut held = vec![];
        regs.chunks(64).for_each(|r| self.held(r, seen, end, &mut held));
        held.sort_by_key(|h| h.0);
        let holds = |v: Option<V>| {
            let v = v.filter(|v| regs.binary_search(v).is_ok())?;
            let from = held.partition_point(|h| h.0 < v);
            Some(&held[from..from + held[from..].partition_point(|h| h.0 == v)])
        };

        for v in &f.vars {
            let regs = needs(&v.at);
            // Before the first instructions have moved it, a parameter is where it came.
            let n = regs[0].filter(|_| v.param).and_then(|p| f.params.iter().position(|x| x.0 == p));
            let until = if ready > body { body + 1 } else { body };
            let came = n.filter(|_| until > start).and_then(|n| {
                let code = self.place(&mut to.code, &v.at, |_| self.came[n])?;
                to.parts.push((start, until));
                Some(Place { code, parts: (to.parts.len() as u32 - 1, to.parts.len() as u32) })
            });
            let is = self.place(&mut to.code, &v.at, |r| self.h(r)).and_then(|code| {
                let from = to.parts.len() as u32;
                match regs.map(holds) {
                    [None, None] if came.is_none() => return Some(Place { code, parts: (from, from) }),
                    [None, None] => to.parts.push((ready, end)),
                    [Some(a), None] | [None, Some(a)] => to.parts.extend(a.iter().map(|x| (x.1, x.2))),
                    [Some(a), Some(b)] => to.parts.extend(a.iter().flat_map(|x| b.iter().map(|y| (x.1.max(y.1), x.2.min(y.2)))).filter(|x| x.0 < x.1)),
                }
                // Nowhere, which an empty range would not say.
                (from < to.parts.len() as u32).then_some(Place { code, parts: (from, to.parts.len() as u32) })
            });
            to.all.push([came, is]);
        }
    }

    /// Adds between which addresses each of these registers, 64 at most, is in its CPU
    /// register.
    fn held(&self, regs: &[V], seen: &Seen, end: u32, parts: &mut Vec<(V, u32, u32)>) {
        let f = self.f;
        let place = |h: Home| match h {
            Home::R(r) => Some(r as usize),
            Home::X(r) => Some(16 + r as usize),
            _ => None,
        };
        let bit = |v: V| regs.binary_search(&v).map_or(0, |i| 1u64 << i);
        let mut users = [0u64; 32];
        regs.iter().for_each(|v| users[place(self.h(*v)).unwrap()] |= bit(*v));
        let kept: u64 = INT_REGS[KEPT..].iter().map(|r| users[*r as usize]).fold(0, |a, x| a | x);
        let lost = users.iter().fold(0, |a, x| a | x) & !kept;

        // For each block: instruction, what it loses, what it sets.
        let mut events: Vec<(u32, u64, u64)> = vec![];
        let mut blocks = vec![];
        for &b in &f.order {
            let bl = &f.blocks[b as usize];
            let from = events.len();
            let (a, z) = seen.of[b as usize];
            for &(k, v) in &seen.list[a as usize..z as usize] {
                let (mut out, mut set) = (lost, 0);
                if v != CALL {
                    let Some(at) = place(self.h(v)) else { continue };
                    if users[at] == 0 {
                        continue;
                    }
                    set = bit(v);
                    out = users[at] & !set;
                }
                if out | set != 0 {
                    // A call loses registers before its result arrives.
                    let last = events[from..].last_mut().filter(|e| e.0 == k);
                    match last {
                        Some(e) => (e.1, e.2) = (e.1 | out, e.2 | set),
                        None => events.push((k, out, set)),
                    }
                }
            }
            // On the way out, the caller gets its registers back.
            if let (Term::Ret(_), true) = (&bl.term, kept != 0) {
                events.push((bl.ins.len() as u32, kept, 0));
            }
            blocks.push((b, from..events.len()));
        }
        let mut before = vec![!0u64; f.blocks.len()];
        before[f.order[0] as usize] = f.params.iter().fold(0, |a, p| a | bit(p.0));
        loop {
            let mut changed = false;
            for (b, r) in &blocks {
                let after = events[r.clone()].iter().fold(before[*b as usize], |m, e| m & !e.1 | e.2);
                for s in succs(&f.blocks[*b as usize].term).into_iter().flatten() {
                    changed |= before[s as usize] & !after != 0;
                    before[s as usize] &= after;
                }
            }
            if !changed {
                break;
            }
        }

        let mut since = [0u32; 64];
        let mut on = 0u64;
        let mut change = |to: u64, at: u32| {
            let mut m = on ^ to;
            while m != 0 {
                let i = m.trailing_zeros() as usize;
                if to >> i & 1 != 0 {
                    since[i] = at;
                } else if since[i] < at {
                    parts.push((regs[i], since[i], at));
                }
                m &= m - 1;
            }
            on = to;
            on
        };
        for (b, r) in blocks {
            let mut now = change(before[b as usize], self.at[b as usize]);
            for (k, out, set) in &events[r] {
                let at = (self.first[b as usize] + k) as usize;
                // While an instruction has not started, everything is still there.
                let next = self.starts.get(at + 1).map_or(end, |x| *x);
                if now & out != 0 {
                    now = change(now & !out, (self.starts[at] + 1).min(next));
                }
                now = change(now | set, next);
            }
        }
        change(0, end);
    }
}
