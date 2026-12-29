//! Constants: worked out once, by running their code while compiling, and kept
//! in read-only memory.
use super::*;
use crate::run::{Machine, CODE, DATA};

#[derive(Clone, Copy)]
pub(super) enum Const {
    /// Being worked out right now.
    Busy,
    /// The bits of a number.
    Num(u64),
    /// Position in the data.
    Mem(u32),
}

/// Written out in full, so there is nothing to work out.
fn literal(e: &Expr) -> bool {
    match &e.k {
        ExprK::Int(_) | ExprK::Float(_) | ExprK::Bool(_) | ExprK::Char(_) | ExprK::Str(_) => true,
        ExprK::Un(UnOp::Neg, x) => matches!(x.k, ExprK::Int(_) | ExprK::Float(_)),
        _ => false,
    }
}

impl Lower {
    pub(super) fn constant(&mut self, c: u32, dst: Option<Addr>) -> Res<Ex> {
        let (d, file) = self.t.consts[c as usize].clone();
        let ty = self.t.resolve(&d.ty, &Env { file, gen: Rc::default() })?;
        if literal(&d.init) {
            let r = self.eval(&d.init, Some(ty), dst)?;
            self.same(ty, r.ty, d.init.pos)?;
            return Ok(r);
        }
        let v = match self.const_value(c, ty)? {
            Const::Num(bits) => match self.t.scalar(ty).unwrap() {
                t if t.float() => {
                    let r = self.v(t);
                    self.ins(I::FConst(r, bits));
                    Val::S(O::V(r))
                }
                t => Val::S(O::C(narrow(bits as i64, t))),
            },
            Const::Mem(at) => {
                let r = self.v(T::I64);
                self.ins(I::Data(r, at));
                Val::M(Addr::v(r), false)
            }
            Const::Busy => unreachable!(),
        };
        Ok(Ex { ty, v })
    }
    /// Works out the program's constants, so that mistakes in them are found
    /// and array lengths can use them.
    pub(super) fn all_consts(&mut self) {
        for c in 0..self.t.consts.len() {
            let (d, file) = self.t.consts[c].clone();
            if self.is_std[file as usize] {
                continue;
            }
            let r = self.t.resolve(&d.ty, &Env { file, gen: Rc::default() }).and_then(|ty| {
                if literal(&d.init) {
                    self.begin(file, Rc::default(), UNIT);
                    let r = self.eval(&d.init, Some(ty), None)?;
                    return self.same(ty, r.ty, d.init.pos);
                }
                self.const_value(c as u32, ty).map(|_| ())
            });
            self.t.errs.extend(r.err());
        }
    }
    fn const_value(&mut self, c: u32, ty: Ty) -> Res<Const> {
        let pos = self.t.consts[c as usize].0.pos;
        match self.consts.get(&c) {
            Some(Const::Busy) => return err(pos, format!("constant `{}` needs itself to be worked out", self.t.consts[c as usize].0.name)),
            Some(v) => return Ok(*v),
            None => {}
        }
        self.consts.insert(c, Const::Busy);
        let outer = std::mem::take(&mut self.fb);
        let r = self.work_out(c, ty);
        self.fb = outer;
        let v = match r {
            Ok(v) => v,
            Err(e) => {
                // Reported once; whatever uses it goes on with zeros.
                self.t.errs.push(e);
                let size = self.t.layout(ty).size as usize;
                if self.t.scalar(ty).is_some() { Const::Num(0) } else { Const::Mem(self.new_data(size)) }
            }
        };
        self.consts.insert(c, v);
        if let (Const::Num(n), Tk::Int(..)) = (v, self.t.k(ty)) {
            self.t.const_vals.insert(c, n as i64);
        }
        Ok(v)
    }
    fn work_out(&mut self, c: u32, ty: Ty) -> Res<Const> {
        let (d, file) = self.t.consts[c as usize].clone();
        let pos = d.init.pos;
        self.t.value_ty(ty, d.ty.pos)?;
        let cleans = |t: &Types, x: Ty| matches!(t.k(x), Tk::Struct(d, _) if t.structs[*d as usize].0.drop.is_some());
        if let Some(t) = self.t.inside(ty, &cleans) {
            return err(d.ty.pos, format!("a constant cannot hold {}, which has a clean-up function", self.t.name(t)));
        }
        if let Some(at) = self.numbers(&d.init, ty)? {
            return Ok(Const::Mem(at));
        }
        // Those waiting already may need this very constant, and it may not need them.
        let waiting = self.queue.len();
        let id = self.sigs.len() as u32;
        self.sigs.push(Rc::new(Sig { ptys: vec![], ret: ty }));
        self.m.funcs.push(Func { name: format!("const.{id}"), ..Func::default() });
        self.begin(file, Rc::default(), ty);
        let body = crate::ast::Block { stmts: vec![], tail: Some(Box::new(d.init.clone())), end: pos, raw: false };
        self.whole_body(&body, &format!("constant `{}`", d.name))?;
        self.finish(id);
        self.drain(waiting);
        let size = self.t.layout(ty).size;
        let (r, memory) = loop {
            if !self.t.errs.is_empty() {
                return Ok(if self.t.scalar(ty).is_some() { Const::Num(0) } else { Const::Mem(self.new_data(size as usize)) });
            }
            let mut mc = Machine::new(&self.m);
            // An editor asks again after every change, so it does without what takes long.
            let hurry = self.t.notes.is_some();
            if hurry {
                mc.steps = 3_000_000;
            }
            let r = mc.run(id, size);
            if hurry && mc.steps == 0 {
                return Ok(if self.t.scalar(ty).is_some() { Const::Num(0) } else { Const::Mem(self.new_data(size as usize)) });
            }
            let (missing, memory) = (mc.missing, mc.memory);
            // It does need one of those waiting: make that one, and start again.
            let Some(i) = self.queue.iter().position(|(f, ..)| Some(*f) == missing) else { break (r, memory) };
            let (f, key, asked) = self.queue.remove(i);
            let waiting = self.queue.len();
            self.make(f, key, asked);
            self.drain(waiting);
        };
        let r = r.or_else(|why| err(pos, format!("cannot work out constant `{}`: {why}", d.name)))?;
        if self.t.scalar(ty).is_some() {
            if *self.t.k(ty) == Tk::Ptr && r != 0 {
                return err(pos, "an address cannot be a constant, it only exists while the program runs");
            }
            return Ok(Const::Num(r));
        }
        let at = self.new_data(size as usize);
        self.keep(&memory, ty, r, at, pos)?;
        Ok(Const::Mem(at))
    }
    /// An array of plain numbers has nothing to be worked out. Without this, a table could not
    /// be used by what is needed to work out anything, such as printing numbers.
    fn numbers(&mut self, init: &Expr, ty: Ty) -> Res<Option<u32>> {
        let (ExprK::List(items), Tk::Array(e, n)) = (&init.k, self.t.k(ty).clone()) else { return Ok(None) };
        let (Some(t), true) = (self.t.scalar(e), items.len() as u64 == n) else { return Ok(None) };
        let mut bytes = Vec::with_capacity(items.len() * t.size() as usize);
        for x in items {
            let (neg, k) = match &x.k {
                ExprK::Un(UnOp::Neg, y) => (true, &y.k),
                k => (false, k),
            };
            let v = match (k, self.t.k(e)) {
                (ExprK::Int(v), Tk::Int(..)) => match self.int_lit(*v, neg, Some(e), x.pos)?.v {
                    Val::S(O::C(c)) => c as u64,
                    _ => return Ok(None),
                },
                (ExprK::Float(f), Tk::Float(bits)) => {
                    let f = if neg { -f } else { *f };
                    if *bits == 32 { (f as f32).to_bits() as u64 } else { f.to_bits() }
                }
                _ => return Ok(None),
            };
            bytes.extend(&v.to_le_bytes()[..t.size() as usize]);
        }
        let at = self.new_data(bytes.len());
        self.m.data[at as usize..at as usize + bytes.len()].copy_from_slice(&bytes);
        Ok(Some(at))
    }
    /// If all that instructions from `start` on do is to put things known already at `at`,
    /// leaves them out and gives the place of those bytes in the program's data.
    pub(super) fn still(&mut self, start: usize, at: Addr, item: Ty, size: u32) -> Option<u32> {
        let cleans = |t: &Types, x: Ty| matches!(t.k(x), Tk::Struct(d, _) if t.structs[*d as usize].0.drop.is_some());
        if self.t.inside(item, &cleans).is_some() {
            return None;
        }
        // What the slots hold: bytes, and where in them addresses of texts are.
        let mut slots: HashMap<u32, (Vec<u8>, BTreeMap<u32, u32>)> = HashMap::new();
        let (mut texts, mut floats) = (HashMap::new(), HashMap::new());
        let f = &self.fb.f;
        let place = |a: &Addr, n: u32| match a {
            Addr { base: Base::Slot(s), idx: None, off } => Some((*s, *off as usize..(*off as u32 + n) as usize)),
            _ => None,
        };
        let new = |s: &u32| (vec![0; f.slots[*s as usize].0 as usize], BTreeMap::new());
        for i in &f.blocks[self.fb.cur as usize].ins[start..] {
            let (to, n) = match i {
                I::Data(v, d) => {
                    texts.insert(*v, *d);
                    continue;
                }
                I::FConst(v, bits) => {
                    floats.insert(*v, *bits);
                    continue;
                }
                I::Store(t, a, _) => (a, t.size()),
                I::Zero(a, n) | I::Copy(a, _, n) => (a, *n),
                _ => return None,
            };
            let (mut bytes, mut addresses) = (vec![0; n as usize], vec![]);
            match i {
                I::Store(_, _, O::C(c)) => bytes.copy_from_slice(&c.to_le_bytes()[..n as usize]),
                I::Store(_, _, O::V(v)) => match (texts.get(v), floats.get(v)) {
                    (Some(d), _) if n == 8 => addresses.push((0, *d)),
                    (_, Some(bits)) => bytes.copy_from_slice(&bits.to_le_bytes()[..n as usize]),
                    _ => return None,
                },
                I::Copy(_, from, _) => {
                    let (s, range) = place(from, n)?;
                    let (from, all) = slots.get(&s)?;
                    addresses.extend(all.range(range.start as u32..range.end as u32).map(|(o, d)| (o - range.start as u32, *d)));
                    bytes.copy_from_slice(&from[range]);
                }
                _ => {}
            }
            let (s, range) = place(to, n)?;
            let (all, known) = slots.entry(s).or_insert_with(|| new(&s));
            known.retain(|o, _| !range.contains(&(*o as usize)));
            known.extend(addresses.iter().map(|(o, d)| (o + range.start as u32, *d)));
            all[range].copy_from_slice(&bytes);
        }
        let (s, _) = place(&at, size)?;
        let (bytes, addresses) = slots.remove(&s)?;
        let to = self.new_data(size as usize);
        self.m.data[to as usize..(to + size) as usize].copy_from_slice(&bytes[..size as usize]);
        self.m.relocs.extend(addresses.into_iter().map(|(o, d)| (to + o, Rel::Data(d))));
        let b = &mut self.fb.f.blocks[self.fb.cur as usize];
        b.ins.truncate(start);
        b.at.retain(|p| p.0 as usize <= start);
        Some(to)
    }
    /// Copies a value from the memory it was worked out in to the program's data.
    fn keep(&mut self, mc: &crate::run::Memory, ty: Ty, from: u64, to: u32, pos: Pos) -> Res<()> {
        let word = |o: u64| mc.word(from + o);
        let at = to as usize;
        if self.m.data.len() > 256 << 20 {
            return err(pos, "constants may take up to 256 MB");
        }
        if let Some(t) = self.t.scalar(ty) {
            let n = t.size() as usize;
            self.m.data[at..at + n].copy_from_slice(mc.bytes(from, n as u64));
            if *self.t.k(ty) == Tk::Ptr && word(0) != 0 {
                return err(pos, "an address cannot be a constant, it only exists while the program runs");
            }
            return Ok(());
        }
        match self.t.k(ty).clone() {
            Tk::Struct(..) | Tk::Tuple(_) => {
                for (_, t, o) in &self.t.fields(ty).list {
                    self.keep(mc, *t, from + *o as u64, to + o, pos)?;
                }
            }
            Tk::Enum(..) => {
                let tag = word(0) as u32;
                self.m.data[at..at + 4].copy_from_slice(&tag.to_le_bytes());
                for (t, o) in &self.t.variants(ty).list[tag as usize].1 {
                    self.keep(mc, *t, from + *o as u64, to + o, pos)?;
                }
            }
            Tk::Array(e, n) | Tk::Lanes(e, n) => {
                let size = self.t.layout(e).size;
                for i in 0..n {
                    self.keep(mc, e, from + i * size as u64, to + i as u32 * size, pos)?;
                }
            }
            Tk::Boxed(t) => {
                if word(0) != 0 {
                    let size = self.t.layout(t).size as usize;
                    let block = self.new_data(size);
                    self.keep(mc, t, word(0), block, pos)?;
                    self.m.relocs.push((to, Rel::Data(block)));
                }
            }
            Tk::Sig(..) => {
                if word(8) != 0 {
                    return err_help(pos, "a function in a constant cannot use anything from around it", "use the name of a function");
                }
                self.m.relocs.push((to, Rel::Fn((word(0) - CODE) as u32)));
            }
            Tk::Any(_) => {
                let table = (word(8) - DATA) as u32;
                let t = self.tables.iter().find(|t| *t.1 == table).map(|t| t.0 .1).unwrap();
                let size = self.t.layout(t).size as usize;
                let block = self.new_data(size);
                self.keep(mc, t, word(0), block, pos)?;
                self.m.relocs.push((to, Rel::Data(block)));
                self.m.relocs.push((to + 8, Rel::Data(table)));
            }
            _ => {
                let (p, n) = (word(0), word(8));
                let soa = matches!(self.t.k(ty), Tk::Soa(_));
                let e = self.elem(ty).unwrap();
                // Fields of `soa` lists are found by the capacity, so that stays.
                // For other lists 0 means that nobody frees the storage.
                let cap = if soa { word(16) } else { 0 };
                self.m.data[at + 8..at + 16].copy_from_slice(&n.to_le_bytes());
                self.m.data[at + 16..at + 24].copy_from_slice(&cap.to_le_bytes());
                if n == 0 {
                    return Ok(());
                }
                let size = self.item_size(ty) as u64;
                let block = if ty != STR && !soa && !self.t.layout(e).copy {
                    let block = self.new_data((n * size) as usize);
                    for i in 0..n {
                        self.keep(mc, e, p + i * size, block + (i * size) as u32, pos)?;
                    }
                    block
                } else if ty == STR {
                    let b = mc.bytes(p, n).to_vec();
                    self.data_pos(&b)
                } else {
                    // An address among them would not be noticed.
                    if self.t.inside(e, &|t, x| matches!(t.k(x), Tk::Ptr | Tk::Code(..))).is_some() {
                        return err(pos, "a list in a constant cannot hold addresses, they only exist while the program runs");
                    }
                    let bytes = if soa { cap } else { n } * size;
                    let block = self.new_data(bytes as usize);
                    self.m.data[block as usize..][..bytes as usize].copy_from_slice(mc.bytes(p, bytes));
                    block
                };
                self.m.relocs.push((to, Rel::Data(block)));
            }
        }
        Ok(())
    }
}
