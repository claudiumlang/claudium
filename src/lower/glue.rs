//! Per-type operations: free, copy, compare, hash and format.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Glue {
    Drop,
    Copy,
    Eq,
    Hash,
    Fmt,
}

impl Lower {
    /// The function doing `g` for values of this type.
    pub(super) fn glue(&mut self, g: Glue, ty: Ty) -> u32 {
        let key = Key::Glue(g, ty);
        if let Some(&i) = self.ids.get(&key) {
            return i;
        }
        let name = format!("{g:?}.{}", self.t.name(ty)).to_lowercase().replace(|c: char| !c.is_ascii_alphanumeric() && c != '.', "_");
        self.new_fn(key, &name, Sig { ptys: vec![], ret: UNIT })
    }

    pub(super) fn push_lit(&mut self, out: Addr, b: &[u8]) {
        let p = self.data(b);
        let a = self.lea(out);
        self.std_call("__push_raw", &[a, p, O::C(b.len() as i64)]);
    }
    /// Appends a value's text to the string at `out`. Nested strings are quoted.
    pub(super) fn fmt(&mut self, out: Addr, ex: Ex, nested: bool, pos: Pos) -> Res<()> {
        let o = self.lea(out);
        match (self.t.k(ex.ty).clone(), ex.v) {
            (Tk::Bool, Val::S(x)) => {
                self.std_call("__fmt_bool", &[o, x]);
            }
            (Tk::Int(_, signed), Val::S(x)) => {
                let x = self.cast(ex.ty, if signed { I64 } else { U64 }, x, pos)?;
                self.std_call(if signed { "__fmt_int" } else { "__fmt_uint" }, &[o, x]);
            }
            (Tk::Float(bits), Val::S(x)) => {
                self.std_call(if bits == 32 { "__fmt_f32" } else { "__fmt_f64" }, &[o, x]);
            }
            (Tk::Ptr, Val::S(x)) => {
                self.std_call("__fmt_int", &[o, x]);
            }
            (Tk::Sig(..) | Tk::Code(..) | Tk::Fn(..), _) => {
                let text = self.t.name(ex.ty);
                self.push_lit(out, text.as_bytes());
            }
            (Tk::Boxed(_), _) => {
                let ex = self.open(ex);
                self.fmt(out, ex, nested, pos)?;
            }
            (Tk::Any(_), _) => {
                let text = self.t.name(ex.ty);
                self.push_lit(out, text.as_bytes());
            }
            (Tk::Str, Val::M(a, _)) if nested => {
                let a = self.lea(a);
                self.std_call("__fmt_quoted", &[o, a]);
            }
            (Tk::Str, Val::M(a, _)) => {
                let (p, l) = (self.load(T::I64, a), self.load(T::I64, a.plus(8)));
                self.std_call("__push_raw", &[o, p, l]);
            }
            (_, v) => {
                let x = match v {
                    Val::S(x) => x,
                    Val::M(a, _) => self.lea(a),
                    Val::None => return err(pos, "this has no value to print"),
                };
                let g = self.glue(Glue::Fmt, ex.ty);
                self.ins(I::Call(None, g, vec![o, x]));
            }
        }
        Ok(())
    }
    /// Adds a value to the text at `out` in the form `{x:...}` asks for.
    pub(super) fn fmt_as(&mut self, out: Addr, ex: Ex, spec: &Spec, pos: Pos) -> Res<()> {
        if *spec == Spec::default() {
            return self.fmt(out, ex, false, pos);
        }
        let ex = self.open(ex);
        let kind = self.t.k(ex.ty).clone();
        let number = matches!(kind, Tk::Int(..) | Tk::Float(_));
        let from = self.load(T::I64, out.plus(8));
        match (kind, ex.v) {
            _ if spec.bits > 0 && spec.places.is_some() => return err(pos, "a number has either places after the point, or `x` or `b`"),
            (Tk::Int(bits, _), Val::S(x)) if spec.bits > 0 => {
                // The bits of a negative number, as many as its type has.
                let plain = self.t.id(Tk::Int(bits, false));
                let x = self.cast(ex.ty, plain, x, pos)?;
                let x = self.cast(plain, U64, x, pos)?;
                let o = self.lea(out);
                self.std_call("__fmt_bits", &[o, x, O::C(spec.bits as i64)]);
            }
            (Tk::Float(_), Val::S(x)) if spec.places.is_some() => {
                let x = self.cast(ex.ty, F64, x, pos)?;
                let (s, f) = (self.slot(STR), self.std_fn("fixed"));
                let (to, o) = (self.lea(s), self.lea(out));
                self.ins(I::Call(None, f, vec![to, x, O::C(spec.places.unwrap() as i64)]));
                self.guard(s, STR);
                let f = self.std_fn("push_str");
                self.ins(I::Call(None, f, vec![o, to]));
            }
            _ if spec.bits > 0 => return err(pos, format!("`x` and `b` are for integers, not for {}", self.t.name(ex.ty))),
            _ if spec.places.is_some() => return err(pos, format!("only f32 and f64 have places after the point, not {}", self.t.name(ex.ty))),
            _ => self.fmt(out, ex, false, pos)?,
        }
        if spec.zeros && (!number || spec.left == Some(true)) {
            return err(pos, "only numbers can be filled up with zeros, and only at the front");
        }
        if spec.width > 0 {
            let o = self.lea(out);
            let left = spec.left.unwrap_or(!number);
            self.std_call("__pad", &[o, from, O::C(spec.width as i64), O::C(left as i64), O::C(spec.zeros as i64)]);
        }
        Ok(())
    }
    pub(super) fn copy_at(&mut self, to: Addr, from: Addr, ty: Ty) {
        let l = self.t.layout(ty);
        if l.copy {
            self.ins(I::Copy(to, from, l.size));
            return;
        }
        let (a, b) = (self.lea(to), self.lea(from));
        let g = self.glue(Glue::Copy, ty);
        self.ins(I::Call(None, g, vec![a, b]));
    }
    pub(super) fn equal(&mut self, ty: Ty, a: Addr, b: Addr) -> O {
        if self.op_fn("==", &[ty, ty]).is_some() {
            let (x, y) = (self.load_ty(ty, a), self.load_ty(ty, b));
            return match self.own_op("==", &[Ex { ty, v: x }, Ex { ty, v: y }], Pos::default()) {
                Ok(Some(Ex { v: Val::S(o), .. })) => o,
                r => {
                    self.t.errs.extend(r.err());
                    O::C(0)
                }
            };
        }
        if let Tk::Boxed(t) = *self.t.k(ty) {
            let (x, y) = (self.load(T::I64, a), self.load(T::I64, b));
            let (x, y) = (self.reg(T::I64, x), self.reg(T::I64, y));
            return self.equal(t, Addr::v(x), Addr::v(y));
        }
        if let Some(t) = self.t.scalar(ty) {
            let (x, y) = (self.load(t, a), self.load(t, b));
            if t.float() {
                let (x, y, d) = (self.reg(t, x), self.reg(t, y), self.v(T::I8));
                self.ins(I::FCmp(Cc::Eq, d, x, y));
                return O::V(d);
            }
            return O::V(self.cmp(Cc::Eq, t, x, y));
        }
        let (a, b) = (self.lea(a), self.lea(b));
        if ty == STR {
            return self.std_call("__same_str", &[a, b]);
        }
        let g = self.glue(Glue::Eq, ty);
        let d = self.v(T::I8);
        self.ins(I::Call(Some(d), g, vec![a, b]));
        O::V(d)
    }
    pub(super) fn hash(&mut self, ex: Ex, seed: O, pos: Pos) -> Res<O> {
        let ex = self.open(ex);
        if self.op_fn("==", &[ex.ty, ex.ty]).is_some() {
            let name = self.t.name(ex.ty);
            return err_help(pos, format!("{name} cannot be a map key, because it has its own `==`"), "use one of its fields as the key");
        }
        match (self.t.k(ex.ty), ex.v) {
            (Tk::Float(_), _) => err_help(pos, "floats cannot be map keys", "use an integer or a string"),
            (_, Val::S(o)) => {
                let t = self.t.scalar(ex.ty).unwrap();
                let o = if t == T::I64 {
                    o
                } else {
                    let (r, d) = (self.reg(t, o), self.v(T::I64));
                    self.ins(I::Cast(d, r, false));
                    O::V(d)
                };
                Ok(self.std_call("__hash_int", &[o, seed]))
            }
            (Tk::Str, Val::M(a, _)) => {
                let (p, l) = (self.load(T::I64, a), self.load(T::I64, a.plus(8)));
                Ok(self.std_call("__hash_bytes", &[p, l, seed]))
            }
            (_, Val::M(a, _)) => {
                let a = self.lea(a);
                let g = self.glue(Glue::Hash, ex.ty);
                let d = self.v(T::I64);
                self.ins(I::Call(Some(d), g, vec![a, seed]));
                Ok(O::V(d))
            }
            _ => err(pos, "this has no value"),
        }
    }

    /// Writes the body of a per-type function. Parameters by kind:
    /// drop(value) copy(to, from) eq(a, b) hash(value, seed) fmt(out, value)
    pub(super) fn glue_body(&mut self, id: u32, g: Glue, ty: Ty) -> Res<()> {
        self.begin(0, Rc::default(), UNIT);
        let l = self.t.layout(ty);
        let (read, own) = (PAttr::Read(l.size, l.align), PAttr::Excl(l.size, l.align));
        let sc = self.t.scalar(ty);
        let (first, second) = match g {
            Glue::Drop => (own, None),
            Glue::Copy => (own, Some((T::I64, read))),
            Glue::Eq => (read, Some((T::I64, read))),
            Glue::Hash => (read, Some((T::I64, PAttr::Plain))),
            Glue::Fmt => (PAttr::Excl(24, 8), Some(sc.map_or((T::I64, read), |t| (t, PAttr::Plain)))),
        };
        let a = self.param(T::I64, first);
        let b = second.map_or(a, |(t, p)| self.param(t, p));
        self.fb.f.ret = match g {
            Glue::Eq => Some(T::I8),
            Glue::Hash => Some(T::I64),
            _ => None,
        };
        let acc = self.v(T::I64);
        if g == Glue::Hash {
            self.ins(I::Mov(acc, O::V(b)));
        }
        let (aa, ba) = (Addr::v(a), Addr::v(b));
        // The value being read, and what a part's address is counted from.
        let val = if matches!(g, Glue::Fmt | Glue::Copy) { ba } else { aa };
        let first_of = |o: u32| if g == Glue::Fmt { aa } else { aa.plus(o) };
        match self.t.k(ty).clone() {
            Tk::Struct(..) | Tk::Tuple(_) => {
                if self.t.is_union(ty) && !matches!(g, Glue::Drop | Glue::Copy) {
                    return err(Pos::default(), format!("the union {} cannot be printed, compared or used as a key; pick one of its fields", self.t.name(ty)));
                }
                let fields = self.t.fields(ty);
                if self.clean_up(g, ty, aa, ba)? {
                    self.finish(id);
                    return Ok(());
                }
                // Collections of the library show what is in them, not how they keep it.
                if let (Glue::Fmt, Tk::Struct(d, targs)) = (g, self.t.k(ty).clone()) {
                    let (name, file) = (self.t.structs[d as usize].0.name, self.t.structs[d as usize].1);
                    if self.is_std[file as usize] {
                        if let Some(Def::Fn(f)) = self.t.lookup(file, sym(&format!("__show_{name}")), Pos::default())? {
                            let show = self.instance(f, targs, vec![STR, ty])?;
                            self.ins(I::Call(None, show, vec![O::V(a), O::V(b)]));
                            self.term(Term::Ret(None));
                            self.finish(id);
                            return Ok(());
                        }
                    }
                }
                let tuple = matches!(self.t.k(ty), Tk::Tuple(_));
                if g == Glue::Fmt {
                    let name = self.t.name(ty);
                    let open = if tuple { "(".into() } else { format!("{} {{", name.split('<').next().unwrap()) };
                    self.push_lit(aa, open.as_bytes());
                }
                for (i, (n, t, o)) in fields.list.iter().enumerate() {
                    if g == Glue::Fmt {
                        let comma = if i > 0 { "," } else { "" };
                        let label = match (tuple, i) {
                            (true, 0) => String::new(),
                            (true, _) => ", ".into(),
                            _ => format!("{comma} {n}: "),
                        };
                        self.push_lit(aa, label.as_bytes());
                    }
                    self.part(g, *t, first_of(*o), ba.plus(*o), acc)?;
                }
                if g == Glue::Fmt {
                    self.push_lit(aa, if tuple { b")" } else { b" }" });
                }
            }
            Tk::Sig(..) => {
                if !matches!(g, Glue::Drop | Glue::Copy) {
                    return err(Pos::default(), "functions cannot be compared or used as map keys");
                }
                self.fn_glue(g, aa, ba)?;
            }
            Tk::Boxed(_) | Tk::Any(_) if matches!(g, Glue::Drop | Glue::Copy) => self.box_glue(g, ty, aa, ba)?,
            Tk::Any(_) => return err(Pos::default(), format!("{} values cannot be compared or used as map keys", self.t.name(ty))),
            Tk::Enum(..) => {
                let vars = self.t.variants(ty);
                let tag = if sc.is_some() { O::V(b) } else { self.load(T::I32, val) };
                match g {
                    Glue::Copy => self.ins(I::Copy(aa, ba, l.size)),
                    Glue::Eq => {
                        let t2 = self.load(T::I32, ba);
                        let same = self.cmp(Cc::Eq, T::I32, tag, t2);
                        self.or_false(same);
                    }
                    Glue::Hash => {
                        let (d, r) = (self.v(T::I64), self.reg(T::I32, tag));
                        self.ins(I::Cast(d, r, false));
                        let h = self.std_call("__hash_int", &[O::V(d), O::V(acc)]);
                        self.ins(I::Mov(acc, h));
                    }
                    _ => {}
                }
                for (i, (n, pay)) in vars.list.iter().enumerate() {
                    let plain = pay.iter().all(|p| self.t.layout(p.0).copy);
                    if (pay.is_empty() && g != Glue::Fmt) || (plain && matches!(g, Glue::Drop | Glue::Copy)) {
                        continue;
                    }
                    let c = self.cmp(Cc::Eq, T::I32, tag, O::C(i as i64));
                    self.when(c, |s| {
                        if g == Glue::Fmt {
                            s.push_lit(aa, format!("{n}{}", if pay.is_empty() { "" } else { "(" }).as_bytes());
                        }
                        for (k, (t, o)) in pay.iter().enumerate() {
                            if g == Glue::Fmt && k > 0 {
                                s.push_lit(aa, b", ");
                            }
                            s.part(g, *t, first_of(*o), ba.plus(*o), acc)?;
                        }
                        if g == Glue::Fmt && !pay.is_empty() {
                            s.push_lit(aa, b")");
                        }
                        Ok(())
                    })?;
                }
            }
            Tk::Array(e, n) | Tk::Lanes(e, n) => {
                let size = self.t.layout(e).size;
                self.bracketed(g, aa, O::C(n as i64), |s, i| {
                    let x = if g == Glue::Fmt { aa } else { s.offset(aa, O::V(i), size) };
                    let y = if matches!(g, Glue::Drop | Glue::Hash) { ba } else { s.offset(ba, O::V(i), size) };
                    s.part(g, e, x, y, acc)
                })?;
            }
            _ => {
                let e = self.elem(ty).unwrap();
                let len = self.load(T::I64, val.plus(8));
                let at = |s: &mut Self, list: Addr, i: V| s.item(Place { ty, loc: Loc::M(list), root: None }, O::V(i), None);
                // `soa` items are gathered into a temporary first.
                let addr = |s: &mut Self, list: Addr, i: V| -> Res<Addr> {
                    let p = at(s, list, i)?;
                    Ok(match p.loc {
                        Loc::M(a) => a,
                        _ => {
                            let ex = s.read(&p);
                            s.hold(ex)
                        }
                    })
                };
                match g {
                    Glue::Drop => {
                        self.counted(len, |s, i| {
                            let x = addr(s, aa, i)?;
                            s.drop_at(x, e);
                            Ok(())
                        })?;
                        self.free_storage(aa, ty);
                    }
                    Glue::Copy => {
                        self.ins(I::Zero(aa, 24));
                        let has = self.cmp(Cc::Ne, T::I64, len, O::C(0));
                        let size = self.item_size(ty) as i64;
                        self.when(has, |s| {
                            // Only columns need a multiple of 8. Copies of many short lists
                            // stand closer together with no more than they hold.
                            let cap = if size >= 8 && !matches!(s.t.k(ty), Tk::Soa(_)) {
                                len
                            } else {
                                let cap = s.bin(Op::Add, T::I64, len, O::C(7));
                                s.bin(Op::And, T::I64, cap, O::C(!7))
                            };
                            let bytes = s.bin(Op::Mul, T::I64, cap, O::C(size));
                            let p = s.std_call("__alloc", &[bytes]);
                            s.ins(I::Store(T::I64, aa, p));
                            s.ins(I::Store(T::I64, aa.plus(8), len));
                            s.ins(I::Store(T::I64, aa.plus(16), cap));
                            if !matches!(s.t.k(ty), Tk::Soa(_)) && s.t.layout(e).copy {
                                let from = s.load(T::I64, ba);
                                let bytes = s.bin(Op::Mul, T::I64, len, O::C(size));
                                s.ins(I::MemCpy(p, from, bytes));
                                return Ok(());
                            }
                            s.counted(len, |s, i| {
                                let (x, y) = (at(s, aa, i)?, at(s, ba, i)?);
                                if let (Loc::M(x), Loc::M(y)) = (x.loc, y.loc) {
                                    s.copy_at(x, y, e);
                                } else {
                                    let v = s.read(&y);
                                    s.write(&x, v.v);
                                }
                                Ok(())
                            })
                        })?;
                    }
                    Glue::Eq => {
                        let l2 = self.load(T::I64, ba.plus(8));
                        let same = self.cmp(Cc::Eq, T::I64, len, l2);
                        self.or_false(same);
                        // Numbers are the same if their bytes are, floats excepted.
                        if matches!(self.t.k(ty), Tk::List(_)) && self.t.scalar(e).is_some_and(|t| !t.float()) && self.op_fn("==", &[e, e]).is_none() && !matches!(self.t.k(e), Tk::Boxed(_)) {
                            let (p, q) = (self.load(T::I64, aa), self.load(T::I64, ba));
                            let size = self.t.layout(e).size as i64;
                            let n = self.bin(Op::Mul, T::I64, len, O::C(size));
                            let same = self.std_call("__same", &[p, q, n]);
                            let same = self.reg(T::I8, same);
                            self.or_false(same);
                        } else {
                            self.counted(len, |s, i| {
                                let (x, y) = (addr(s, aa, i)?, addr(s, ba, i)?);
                                s.part(g, e, x, y, acc)
                            })?;
                        }
                    }
                    Glue::Hash | Glue::Fmt => {
                        if g == Glue::Hash {
                            let h = self.std_call("__hash_int", &[len, O::V(acc)]);
                            self.ins(I::Mov(acc, h));
                        }
                        self.bracketed(g, aa, len, |s, i| {
                            let x = addr(s, val, i)?;
                            s.part(g, e, if g == Glue::Fmt { aa } else { x }, x, acc)
                        })?;
                    }
                }
            }
        }
        self.term(Term::Ret(match g {
            Glue::Eq => Some(O::C(1)),
            Glue::Hash => Some(O::V(acc)),
            _ => None,
        }));
        self.finish(id);
        Ok(())
    }
    /// For structs with a clean-up function: calls it, unless the value was
    /// moved away, or calls their own way of copying. True if nothing is left
    /// to do for the fields.
    fn clean_up(&mut self, g: Glue, ty: Ty, aa: Addr, ba: Addr) -> Res<bool> {
        let (Some(flag), Tk::Struct(d, targs)) = (self.t.flag_at(ty), self.t.k(ty).clone()) else { return Ok(false) };
        let (decl, file) = self.t.structs[d as usize].clone();
        let name = match g {
            Glue::Drop => decl.drop.unwrap(),
            Glue::Copy => match decl.copy {
                Some(c) => c,
                None => return err(decl.pos, format!("{} cannot be copied, because it has a clean-up function", decl.name)),
            },
            _ => return Ok(false),
        };
        let Some(Def::Fn(f)) = self.t.lookup(file, name, decl.pos)? else {
            return err(decl.pos, format!("unknown function `{name}`"));
        };
        let fd = self.t.fns[f as usize].0.clone();
        let mode = if g == Glue::Drop { Mode::Mut } else { Mode::Read };
        let id = if fd.params.len() == 1 && fd.params[0].mode == mode && fd.generics.len() == targs.len() {
            Some(self.instance(f, targs.clone(), vec![ty])?)
        } else {
            None
        };
        let env = Env { file: self.t.fns[f as usize].1, gen: Rc::new(fd.generics.iter().copied().zip(targs).collect()) };
        let ret = if g == Glue::Drop { UNIT } else { ty };
        let fits = |s: &Self| id.is_some_and(|i| s.sigs[i as usize].ret == ret);
        if !fits(self) || self.t.resolve(&fd.params[0].ty, &env)? != ty {
            let n = self.t.name(ty);
            let want = if g == Glue::Drop { format!("fn {name}(mut x: {n})") } else { format!("fn {name}(x: {n}) -> {n}") };
            return err(fd.pos, format!("to be used by {}, this must be `{want}`", decl.name));
        }
        let id = id.unwrap();
        let (a, b) = (self.lea(aa), self.lea(ba));
        if g == Glue::Copy {
            self.ins(I::Call(None, id, vec![a, b]));
            self.term(Term::Ret(None));
            return Ok(true);
        }
        let used = self.load(T::I8, aa.plus(flag));
        let used = self.reg(T::I8, used);
        let (y, n) = (self.block(), self.block());
        self.term(Term::Br(used, y, n));
        self.switch(n);
        self.term(Term::Ret(None));
        self.switch(y);
        self.ins(I::Call(None, id, vec![a]));
        Ok(false)
    }
    /// Visits each item; when formatting, adds brackets and commas.
    fn bracketed(&mut self, g: Glue, out: Addr, n: O, f: impl FnOnce(&mut Self, V) -> Res<()>) -> Res<()> {
        if g != Glue::Fmt {
            return self.counted(n, f);
        }
        self.push_lit(out, b"[");
        self.counted(n, |s, i| {
            let c = s.cmp(Cc::Ne, T::I64, O::V(i), O::C(0));
            s.when(c, |s| {
                s.push_lit(out, b", ");
                Ok(())
            })?;
            f(s, i)
        })?;
        self.push_lit(out, b"]");
        Ok(())
    }
    /// Returns 0 from a compare function unless `ok`.
    fn or_false(&mut self, ok: V) {
        let (n, y) = (self.block(), self.block());
        self.term(Term::Br(ok, y, n));
        self.switch(n);
        self.term(Term::Ret(Some(O::C(0))));
        self.switch(y);
    }
    fn part(&mut self, g: Glue, t: Ty, a: Addr, b: Addr, acc: V) -> Res<()> {
        match g {
            Glue::Drop => self.drop_at(a, t),
            Glue::Copy => self.copy_at(a, b, t),
            Glue::Eq => {
                let o = self.equal(t, a, b);
                let v = self.reg(T::I8, o);
                self.or_false(v);
            }
            Glue::Hash => {
                let v = self.load_ty(t, a);
                let h = self.hash(Ex { ty: t, v }, O::V(acc), Pos::default())?;
                self.ins(I::Mov(acc, h));
            }
            Glue::Fmt => {
                let v = self.load_ty(t, b);
                self.fmt(a, Ex { ty: t, v }, true, Pos::default())?;
            }
        }
        Ok(())
    }
}
