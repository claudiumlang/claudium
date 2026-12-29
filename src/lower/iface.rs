//! Interfaces, operators for the program's own types, boxes, and values whose
//! type is only known by an interface it has.
//!
//! A function of an interface is an ordinary generic function whose first type
//! parameter is `Self`. `instance` replaces it by the one from the `impl` for
//! that type, so calls and type inference need to know nothing about it.
use super::*;

type Bound = Vec<(Sym, Ty)>;
/// Where the functions start in the table behind an `any`.
const TABLE: u32 = 24;

impl Lower {
    // ---- which types have which interface ----

    /// Joins each `impl` to its interface, and checks both and all operators.
    pub(super) fn check_impls(&mut self) {
        for i in 0..self.t.impls.len() {
            let (d, file) = (self.t.impls[i].d.clone(), self.t.impls[i].file);
            match self.t.iface(d.iface, file, d.pos) {
                Ok(n) => self.t.impls[i].iface = n,
                Err(e) => self.t.errs.push(e),
            }
        }
        for i in 0..self.t.impls.len() {
            if self.t.impls[i].iface != u32::MAX {
                let r = self.check_impl(i);
                self.t.errs.extend(r.err());
            }
        }
        let ops: Vec<u32> = self.t.ops.values().flatten().copied().collect();
        for d in ops {
            let r = self.check_op(d);
            self.t.errs.extend(r.err());
        }
    }
    fn check_impl(&mut self, i: usize) -> Res<()> {
        let (d, file, iface) = (self.t.impls[i].d.clone(), self.t.impls[i].file, self.t.impls[i].iface);
        let decl = self.t.ifaces[iface as usize].d.clone();
        for f in &d.fns {
            if is_op(f.name) {
                return err_help(f.pos, "operators are not declared inside an `impl`", format!("write `fn {}(...)` outside of it; every type that has the operator fits", f.name));
            }
            if !decl.fns.iter().any(|x| x.name == f.name) {
                let all = decl.fns.iter().map(|f| f.name.str()).collect::<Vec<_>>().join(", ");
                return err_help(f.pos, format!("{} has no function `{}`", decl.name, f.name), format!("it has: {all}"));
            }
        }
        let missing: Vec<&str> = decl.fns.iter().filter(|f| f.body.is_none() && !is_op(f.name) && !d.fns.iter().any(|x| x.name == f.name)).map(|f| f.name.str()).collect();
        if !missing.is_empty() {
            return err(d.pos, format!("this is missing: {}", missing.join(", ")));
        }
        if !d.generics.is_empty() {
            return Ok(());
        }
        let ty = self.t.resolve(&d.ty, &Env { file, gen: Rc::default() })?;
        self.t.value_ty(ty, d.ty.pos)?;
        for j in 0..i {
            let o = &self.t.impls[j];
            if o.iface == iface && o.d.generics.is_empty() {
                let (od, env) = (o.d.clone(), Env { file: o.file, gen: Rc::default() });
                if self.t.resolve(&od.ty, &env).ok() == Some(ty) {
                    return err(d.pos, format!("{} already has {}, on line {} of {}", self.t.name(ty), decl.name, od.pos.line, self.files[od.pos.file as usize]));
                }
            }
        }
        for (n, f) in self.t.impls[i].fns.clone() {
            let k = decl.fns.iter().position(|x| x.name == n).unwrap();
            let f0 = self.t.ifaces[iface as usize].fns[k];
            if decl.fns[k].generics.len() == 1 {
                self.fits(f, f0, ty, &[], &[])?;
            }
        }
        Ok(())
    }
    /// Is `f` declared the way the interface's `f0` says, with `Self` as `me`?
    fn fits(&mut self, f: u32, f0: u32, me: Ty, outer: &[Ty], own: &[Ty]) -> Res<()> {
        let ((d, file), (d0, file0)) = (self.t.fns[f as usize].clone(), self.t.fns[f0 as usize].clone());
        let gen = |d: &FnDecl, a: &[Ty], b: &[Ty]| Rc::new(d.generics.iter().copied().zip(a.iter().chain(b).copied()).collect::<Bound>());
        let (env, env0) = (Env { file, gen: gen(&d, outer, own) }, Env { file: file0, gen: gen(&d0, &[me], own) });
        let mut ok = d.params.len() == d0.params.len() && d.generics.len() + 1 == d0.generics.len() + outer.len();
        let mut want = vec![];
        for (i, p) in d0.params.iter().enumerate() {
            let t = self.t.resolve(&p.ty, &env0)?;
            let word = match p.mode {
                Mode::Read => "",
                Mode::Mut => "mut ",
                Mode::Move => "move ",
            };
            want.push(if p.name.str() == "self" { format!("{word}self") } else { format!("{word}{}: {}", p.name, self.t.name(t)) });
            if let Some(q) = d.params.get(i) {
                ok &= q.mode == p.mode && self.t.resolve(&q.ty, &env)? == t;
            }
        }
        let ret = self.t.resolve(&d0.ret, &env0)?;
        ok &= self.t.resolve(&d.ret, &env)? == ret;
        if ok {
            return Ok(());
        }
        let ret = if ret == UNIT { String::new() } else { format!(" -> {}", self.t.name(ret)) };
        err(d.pos, format!("the interface asks for `fn {}({}){ret}`", d.name, want.join(", ")))
    }
    /// The `impl` of an interface for a type, with its type arguments.
    pub(super) fn find_impl(&mut self, iface: u32, ty: Ty) -> Option<(usize, Vec<Ty>)> {
        if let Some(r) = self.impl_of.get(&(iface, ty)) {
            return r.clone();
        }
        // An `impl<T: I> I for ...` may ask about this very type again.
        self.impl_of.insert((iface, ty), None);
        let mut found: Option<(usize, Vec<Ty>)> = None;
        for i in 0..self.t.impls.len() {
            let im = &self.t.impls[i];
            if im.iface != iface {
                continue;
            }
            let (d, file) = (im.d.clone(), im.file);
            let Some(targs) = self.fit_types(&d.generics, &d.bounds, file, &[&d.ty], &[ty]) else { continue };
            if let Some((j, _)) = found {
                let (name, at) = (self.t.name(ty), self.t.impls[j].d.pos);
                self.t.errs.push(Error { pos: d.pos, msg: format!("{name} already has {}, on line {} of {}", d.iface, at.line, self.files[at.file as usize]), help: None });
            } else {
                found = Some((i, targs));
            }
        }
        self.impl_of.insert((iface, ty), found.clone());
        found
    }
    /// The type arguments for which the declared types are exactly `have`.
    fn fit_types(&mut self, names: &[Sym], bounds: &[crate::ast::Bound], file: u32, decl: &[&TyE], have: &[Ty]) -> Option<Vec<Ty>> {
        let mut got: Bound = vec![];
        for (te, t) in decl.iter().zip(have) {
            self.t.unify(te, *t, file, names, &mut got);
        }
        let targs = names.iter().map(|n| got.iter().find(|g| g.0 == *n).map(|g| g.1)).collect::<Option<Vec<Ty>>>()?;
        let env = Env { file, gen: Rc::new(got) };
        for (te, t) in decl.iter().zip(have) {
            if self.t.resolve(te, &env).ok()? != *t {
                return None;
            }
        }
        for b in bounds {
            let i = self.t.iface(b.iface, file, b.pos).ok()?;
            let t = env.gen.iter().find(|g| g.0 == b.ty)?.1;
            self.has(i, t).ok()?;
        }
        Some(targs)
    }
    /// Does the type have the interface? If not, what to do about it.
    pub(super) fn has(&mut self, iface: u32, ty: Ty) -> Result<(), String> {
        let (d, file) = (self.t.ifaces[iface as usize].d.clone(), self.t.ifaces[iface as usize].file);
        if ty == NEVER || *self.t.k(ty) == Tk::Any(iface) {
            return Ok(());
        }
        let name = self.t.name(ty);
        if file == 0 && d.fns.is_empty() {
            let kind = self.t.k(ty);
            return match d.name.str() {
                "Number" if matches!(kind, Tk::Int(..) | Tk::Float(_)) => Ok(()),
                "Number" => Err("the numbers are i8 to i64, u8 to u64, f32 and f64".into()),
                "Float" if matches!(kind, Tk::Float(_)) => Ok(()),
                "Float" => Err("only f32 and f64 are; convert with `as f64`".into()),
                _ => match self.no_key(ty) {
                    None => Ok(()),
                    Some(t) if self.op_fn("==", &[t, t]).is_some() => Err(format!("{} has its own `==`, so it cannot be a key", self.t.name(t))),
                    Some(t) if t == ty => Err(format!("{name} values cannot be keys")),
                    Some(t) => Err(format!("it holds {}, which cannot be part of a key", self.t.name(t))),
                },
            };
        }
        if let (Tk::Lanes(..), true) = (self.t.k(ty), file == 0) {
            return Err("operators on vectors work on each lane; look at the lanes one by one, or see `all_lanes`".into());
        }
        for f in &d.fns {
            if is_op(f.name) && !self.has_op(f, file, ty) {
                let sig = if f.params.len() == 1 { format!("a: {name}") } else { format!("a: {name}, b: {name}") };
                let ret = if matches!(f.name.str(), "==" | "<") { "bool" } else { &name };
                return Err(format!("{name} has no `{0}`; declare `fn {0}({sig}) -> {ret} {{ ... }}`", f.name));
            }
        }
        if d.fns.iter().any(|f| !is_op(f.name)) && self.find_impl(iface, ty).is_none() {
            return Err(format!("write `impl {} for {name} {{ ... }}`", d.name));
        }
        Ok(())
    }
    /// The part of a type that keeps it from being a key in a map.
    fn no_key(&mut self, ty: Ty) -> Option<Ty> {
        let own: Vec<Ty> = if self.t.ops.contains_key(&sym("==")) { self.parts_with_eq(ty) } else { vec![] };
        self.t.inside(ty, &|t, x| own.contains(&x) || matches!(t.k(x), Tk::Float(_) | Tk::Sig(..) | Tk::Any(_)))
    }
    fn parts_with_eq(&mut self, ty: Ty) -> Vec<Ty> {
        let all = std::cell::RefCell::new(vec![]);
        self.t.inside(ty, &|_, x| {
            all.borrow_mut().push(x);
            false
        });
        all.into_inner().into_iter().filter(|x| self.op_fn("==", &[*x, *x]).is_some()).collect()
    }
    fn has_op(&mut self, f: &FnDecl, file: u32, ty: Ty) -> bool {
        let env = Env { file, gen: Rc::new(vec![(sym("Self"), ty)]) };
        let Ok(tys) = f.params.iter().map(|p| self.t.resolve(&p.ty, &env)).collect::<Res<Vec<Ty>>>() else { return false };
        let Ok(ret) = self.t.resolve(&f.ret, &env) else { return false };
        let n = f.name.str();
        if let Some((d, targs)) = self.op_fn(n, &tys) {
            let (d, file) = self.t.fns[d as usize].clone();
            let env = Env { file, gen: Rc::new(d.generics.iter().copied().zip(targs).collect()) };
            return self.t.resolve(&d.ret, &env).ok() == Some(ret);
        }
        let k = self.t.k(ty).clone();
        let (int, float) = (matches!(k, Tk::Int(..)), matches!(k, Tk::Float(_)));
        let built_in = match n {
            "==" => self.t.inside(ty, &|t, x| matches!(t.k(x), Tk::Sig(..) | Tk::Any(_))).is_none(),
            "<" => int || float || k == Tk::Str,
            "-" if tys.len() == 1 => float || matches!(k, Tk::Int(_, true)),
            "+" => int || float || k == Tk::Str,
            "-" | "*" | "/" => int || float,
            "&" | "|" | "^" | "!" => int || k == Tk::Bool,
            _ => int,
        };
        built_in && tys.iter().all(|t| *t == ty) && ret == if matches!(n, "==" | "<") { BOOL } else { ty }
    }
    /// Checks what a function asks of its type parameters.
    pub(super) fn check_bounds(&mut self, d: u32, targs: &[Ty], pos: Pos) -> Res<()> {
        if self.lanes_fn(d, targs).is_some() {
            return Ok(());
        }
        let (decl, file) = self.t.fns[d as usize].clone();
        for b in &decl.bounds {
            let i = self.t.iface(b.iface, file, b.pos)?;
            let k = decl.generics.iter().position(|g| *g == b.ty).unwrap();
            if let Err(help) = self.has(i, targs[k]) {
                let name = self.t.name(targs[k]);
                return err_help(pos, format!("`{}` needs a type that has {}, and {name} does not", decl.name, b.iface), help);
            }
        }
        if let Some(&i) = self.t.iface_of.get(&d) {
            if let Err(help) = self.has(i, targs[0]) {
                let name = self.t.name(targs[0]);
                return err_help(pos, format!("`{}` belongs to {}, which {name} does not have", decl.name, self.t.ifaces[i as usize].d.name), help);
            }
        }
        Ok(())
    }
    /// The function that does the work when `d` comes from an interface.
    pub(super) fn dispatch(&mut self, d: u32, targs: Vec<Ty>) -> Res<(u32, Vec<Ty>)> {
        if let Some(own) = self.lanes_fn(d, &targs) {
            return Ok((own, targs));
        }
        let Some(&iface) = self.t.iface_of.get(&d) else { return Ok((d, targs)) };
        let name = self.t.fns[d as usize].0.name;
        let Some((i, mut all)) = self.find_impl(iface, targs[0]) else {
            self.check_bounds(d, &targs, self.t.fns[d as usize].0.pos)?;
            return Ok((d, targs));
        };
        let Some(&(_, f)) = self.t.impls[i].fns.iter().find(|f| f.0 == name) else { return Ok((d, targs)) };
        if !self.t.impls[i].d.generics.is_empty() || targs.len() > 1 {
            self.fits(f, d, targs[0], &all, &targs[1..])?;
        }
        all.extend(&targs[1..]);
        Ok((f, all))
    }

    // ---- operators ----

    fn check_op(&mut self, d: u32) -> Res<()> {
        let (decl, file) = self.t.fns[d as usize].clone();
        let n = decl.name.str();
        let ok = decl.params.len() == 2 && n != "!" || decl.params.len() == 1 && matches!(n, "-" | "!");
        if !ok {
            return err(decl.pos, format!("`{n}` takes {}", if n == "!" { "one value" } else if n == "-" { "one value or two" } else { "two values" }));
        }
        if let Some(p) = decl.params.iter().find(|p| p.mode != Mode::Read) {
            return err_help(p.pos, "operators only look at their values", "remove `mut` or `move`");
        }
        let mut own = false;
        for p in &decl.params {
            if let TyK::Name(n, _) = &p.ty.k {
                own |= !decl.generics.contains(n) && matches!(self.t.lookup(file, *n, p.pos)?, Some(Def::Struct(_) | Def::Enum(_)));
            }
        }
        if !own {
            return err(decl.pos, "an operator needs a struct or an enum on at least one side");
        }
        if matches!(n, "==" | "<") && !matches!(&decl.ret.k, TyK::Name(n, _) if n.str() == "bool") {
            return err(decl.pos, format!("`{n}` must return bool"));
        }
        Ok(())
    }
    /// The function declared for an operator between these types.
    pub(super) fn op_fn(&mut self, op: &str, tys: &[Ty]) -> Option<(u32, Vec<Ty>)> {
        if self.t.ops.is_empty() {
            return None;
        }
        let key = (sym(op), tys.to_vec());
        if let Some(r) = self.op_of.get(&key) {
            return r.clone();
        }
        let mut found: Option<(u32, Vec<Ty>)> = None;
        for d in self.t.ops.get(&key.0).cloned().unwrap_or_default() {
            let (decl, file) = self.t.fns[d as usize].clone();
            if decl.params.len() != tys.len() {
                continue;
            }
            let ps: Vec<&TyE> = decl.params.iter().map(|p| &p.ty).collect();
            let Some(targs) = self.fit_types(&decl.generics, &decl.bounds, file, &ps, tys) else { continue };
            if let Some((o, _)) = found {
                let at = self.t.fns[o as usize].0.pos;
                self.t.errs.push(Error { pos: decl.pos, msg: format!("`{op}` for these types is already declared on line {} of {}", at.line, self.files[at.file as usize]), help: None });
            } else {
                found = Some((d, targs));
            }
        }
        self.op_of.insert(key, found.clone());
        found
    }
    /// The type to expect on the other side of an operator, for numbers written
    /// out (`lit`) or if there is only one way to use it.
    pub(super) fn op_hint(&mut self, op: BinOp, side: usize, ty: Ty, lit: bool) -> Option<Ty> {
        if let Tk::Lanes(e, _) = *self.t.k(ty) {
            return Some(if lit { e } else { ty });
        }
        if ty == PTR && matches!(op, BinOp::Add | BinOp::Sub) {
            return Some(I64);
        }
        if !matches!(self.t.k(ty), Tk::Struct(..) | Tk::Enum(..)) {
            return None;
        }
        let mut found = None;
        for d in self.t.ops.get(&sym(crate::parse::op_str(op))).cloned().unwrap_or_default() {
            let (decl, file) = self.t.fns[d as usize].clone();
            if decl.params.len() != 2 {
                continue;
            }
            let Some(targs) = self.fit_types(&decl.generics, &decl.bounds, file, &[&decl.params[side].ty], &[ty]) else { continue };
            let env = Env { file, gen: Rc::new(decl.generics.iter().copied().zip(targs).collect()) };
            let t = self.t.resolve(&decl.params[1 - side].ty, &env).ok()?;
            if lit && !matches!(self.t.k(t), Tk::Int(..) | Tk::Float(_)) {
                continue;
            }
            if found.is_some_and(|f| f != t) {
                return None;
            }
            found = Some(t);
        }
        found
    }
    /// `a op b` or `op a` for types of the program, if it is declared for them.
    pub(super) fn own_op(&mut self, op: &str, vals: &[Ex], pos: Pos) -> Res<Option<Ex>> {
        let tys: Vec<Ty> = vals.iter().map(|v| v.ty).collect();
        let Some((d, targs)) = self.op_fn(op, &tys) else { return Ok(None) };
        let id = self.instance(d, targs, tys)?;
        let ret = self.sigs[id as usize].ret;
        if ret == UNIT {
            return err(pos, format!("this `{op}` gives nothing"));
        }
        let r = self.t.scalar(ret).map(|t| self.v(t));
        let mut ops = vec![];
        let mut v = r.map_or(Val::None, |r| Val::S(O::V(r)));
        if r.is_none() && ret != NEVER {
            let a = self.slot(ret);
            ops.push(self.lea(a));
            v = Val::M(a, true);
        }
        for x in vals {
            ops.push(match x.v {
                Val::S(o) => o,
                Val::M(a, _) => self.lea(a),
                Val::None => O::C(0),
            });
        }
        self.ins(I::Call(r, id, ops));
        if ret == NEVER {
            self.dead();
        }
        Ok(Some(Ex { ty: ret, v }))
    }

    // ---- boxes ----

    pub(super) fn unboxed(&self, mut ty: Ty) -> Ty {
        while let Tk::Boxed(t) = *self.t.k(ty) {
            ty = t;
        }
        ty
    }
    /// What is in a box, still belonging to it. Anything else stays as it is.
    pub(super) fn open(&mut self, mut ex: Ex) -> Ex {
        while let (Tk::Boxed(t), Val::M(a, _)) = (self.t.k(ex.ty).clone(), ex.v) {
            self.guard_val(ex);
            let p = self.load(T::I64, a);
            let p = self.reg(T::I64, p);
            ex = Ex { ty: t, v: self.load_ty(t, Addr::v(p)) };
        }
        ex
    }
    pub(super) fn open_place(&mut self, mut p: Place) -> Place {
        while let (Tk::Boxed(t), Loc::M(a)) = (self.t.k(p.ty).clone(), p.loc) {
            let q = self.load(T::I64, a);
            p = Place { ty: t, loc: Loc::M(Addr::v(self.reg(T::I64, q))), root: p.root };
        }
        p
    }
    /// Takes a value the caller owns out of its box, which is freed.
    pub(super) fn unbox(&mut self, mut ex: Ex, dst: Option<Addr>) -> Ex {
        while let (Tk::Boxed(t), Val::M(a, _)) = (self.t.k(ex.ty).clone(), ex.v) {
            let p = self.load(T::I64, a);
            let at = Addr::v(self.reg(T::I64, p));
            let v = match self.load_ty(t, at) {
                Val::M(..) => {
                    let to = dst.unwrap_or_else(|| self.slot(t));
                    self.put(to, t, Val::M(at, false));
                    Val::M(to, true)
                }
                v => v,
            };
            let size = self.t.layout(t).size;
            self.std_call("__free", &[p, O::C(size as i64)]);
            ex = Ex { ty: t, v };
        }
        ex
    }
    /// Moves a value into new memory and returns its address.
    fn onto_heap(&mut self, ex: Ex) -> O {
        let size = self.t.layout(ex.ty).size;
        let p = self.std_call("__alloc", &[O::C(size as i64)]);
        let p = self.reg(T::I64, p);
        self.put(Addr::v(p), ex.ty, ex.v);
        O::V(p)
    }
    pub(super) fn boxed(&mut self, ex: Ex, dst: Option<Addr>) -> Ex {
        let ty = self.t.id(Tk::Boxed(ex.ty));
        let p = self.onto_heap(ex);
        let a = dst.unwrap_or_else(|| self.slot(ty));
        self.ins(I::Store(T::I64, a, p));
        Ex { ty, v: Val::M(a, true) }
    }
    /// Can a value of type `have` become a `want` by changing only what is
    /// around it?
    pub(super) fn wraps(&self, want: Ty, have: Ty) -> bool {
        want != have && have != NEVER && (matches!(self.t.k(want), Tk::Boxed(_) | Tk::Any(_)) || matches!(self.t.k(have), Tk::Boxed(_)))
    }
    /// Puts a value the caller owns into a box or behind an interface, or takes
    /// it out of a box, if that gives a `want`.
    pub(super) fn coerce(&mut self, ex: Ex, want: Ty, dst: Option<Addr>, pos: Pos) -> Res<Ex> {
        if !self.wraps(want, ex.ty) {
            return Ok(ex);
        }
        match (self.t.k(want).clone(), self.t.k(ex.ty).clone()) {
            (Tk::Boxed(t), k) if !matches!(k, Tk::Boxed(_)) => {
                let ex = self.coerce(ex, t, None, pos)?;
                self.same(t, ex.ty, pos)?;
                Ok(self.boxed(ex, dst))
            }
            (Tk::Any(i), k) => {
                let mut ty = ex.ty;
                let data = match (k, ex.v) {
                    // What is in a box already has memory of its own.
                    (Tk::Boxed(t), Val::M(a, _)) if self.has(i, ty).is_err() => {
                        ty = t;
                        self.load(T::I64, a)
                    }
                    _ => O::C(0),
                };
                if let Tk::Boxed(_) = self.t.k(ty) {
                    let ex = self.unbox(ex, None);
                    return self.coerce(ex, want, dst, pos);
                }
                if let Err(help) = self.has(i, ty) {
                    return err_help(pos, format!("expected {}, and {} is not one", self.t.name(want), self.t.name(ty)), help);
                }
                let data = if data == O::C(0) { self.onto_heap(ex) } else { data };
                let a = dst.unwrap_or_else(|| self.slot(want));
                self.store_any(a, i, ty, data)?;
                Ok(Ex { ty: want, v: Val::M(a, true) })
            }
            (_, Tk::Boxed(_)) if self.unboxed(ex.ty) == want => Ok(self.unbox(ex, dst)),
            _ => Ok(ex),
        }
    }
    fn store_any(&mut self, a: Addr, iface: u32, ty: Ty, data: O) -> Res<()> {
        let at = self.table(iface, ty)?;
        let t = self.v(T::I64);
        self.ins(I::Data(t, at));
        self.ins(I::Store(T::I64, a, data));
        self.ins(I::Store(T::I64, a.plus(8), O::V(t)));
        Ok(())
    }

    // ---- lending arguments ----

    /// How a place of type `t` is seen by a parameter of type `want`: as itself,
    /// or as what is in its box.
    pub(super) fn seen_as(&mut self, want: Ty, mut t: Ty) -> Ty {
        while let Tk::Boxed(inner) = *self.t.k(t) {
            let any = if let Tk::Any(i) = *self.t.k(want) { Some(i) } else { None };
            let fits = t == want || any.is_some_and(|i| self.has(i, t).is_ok());
            if fits || matches!(self.t.k(want), Tk::Boxed(_)) {
                break;
            }
            t = inner;
        }
        t
    }
    /// A borrowed argument for a parameter that sees it as `seen` and has the
    /// type `want`, if that is known: its type and address.
    pub(super) fn lend_to(&mut self, e: &Expr, write: bool, seen: Ty, want: Option<Ty>, back: &mut Vec<(Place, Addr)>) -> Res<(Ty, O)> {
        let (mut ty, mut o) = self.borrow(e, write, back)?;
        while let (Tk::Boxed(t), true) = (self.t.k(ty).clone(), ty != seen) {
            let p = self.reg(T::I64, o);
            (ty, o) = (t, self.load(T::I64, Addr::v(p)));
        }
        if let Some(Tk::Any(i)) = want.map(|w| self.t.k(w).clone()) {
            if Some(ty) != want {
                if let Err(help) = self.has(i, ty) {
                    return err_help(e.pos, format!("expected {}, and {} is not one", self.t.name(want.unwrap()), self.t.name(ty)), help);
                }
                // Nothing is moved: this pair only lives for the call.
                let a = self.slot(want.unwrap());
                self.store_any(a, i, ty, o)?;
                return Ok((want.unwrap(), self.lea(a)));
            }
        }
        Ok((ty, o))
    }

    // ---- behind an interface ----

    /// The table for a type and an interface, as a position in the data.
    fn table(&mut self, iface: u32, ty: Ty) -> Res<u32> {
        if let Some(&at) = self.tables.get(&(iface, ty)) {
            return Ok(at);
        }
        let l = self.t.layout(ty);
        let whole = |t: &Types, x: Ty| matches!(t.k(x), Tk::Struct(d, _) if t.structs[*d as usize].0.drop.is_some() && t.structs[*d as usize].0.copy.is_none());
        let fns = self.t.ifaces[iface as usize].fns.clone();
        let at = self.new_data(TABLE as usize + 8 * fns.len());
        self.tables.insert((iface, ty), at);
        self.m.data[at as usize..at as usize + 8].copy_from_slice(&(l.size as u64).to_le_bytes());
        if !l.copy {
            let free = self.glue(Glue::Drop, ty);
            self.m.relocs.push((at + 8, Rel::Fn(free)));
            if self.t.inside(ty, &whole).is_some() {
                self.m.data[at as usize + 16..at as usize + 24].fill(0xFF);
            } else {
                let copy = self.glue(Glue::Copy, ty);
                self.m.relocs.push((at + 16, Rel::Fn(copy)));
            }
        }
        for (k, f) in fns.into_iter().enumerate() {
            let (d, file) = self.t.fns[f as usize].clone();
            let env = Env { file, gen: Rc::new(vec![(sym("Self"), ty)]) };
            let ptys = d.params.iter().map(|p| self.t.resolve(&p.ty, &env)).collect::<Res<Vec<Ty>>>()?;
            let mut id = self.instance(f, vec![ty], ptys)?;
            if self.t.scalar(ty).is_some() && d.params[0].mode != Mode::Mut {
                id = self.by_address(id, &d);
            }
            self.m.relocs.push((at + TABLE + 8 * k as u32, Rel::Fn(id)));
        }
        Ok(at)
    }
    /// Room for this many zero bytes in the data.
    pub(super) fn new_data(&mut self, size: usize) -> u32 {
        let at = self.m.data.len().next_multiple_of(16);
        self.m.data.resize(at + size, 0);
        at as u32
    }
    /// A version of `f` that takes the address of its first parameter, which
    /// travels in a register otherwise.
    fn by_address(&mut self, f: u32, d: &FnDecl) -> u32 {
        if let Some(&i) = self.ids.get(&Key::ByAddress(f)) {
            return i;
        }
        let sig = self.sigs[f as usize].clone();
        let id = self.sigs.len() as u32;
        self.ids.insert(Key::ByAddress(f), id);
        self.sigs.push(sig.clone());
        self.m.funcs.push(Func { name: format!("by_address.{id}"), ..Func::default() });
        let outer = std::mem::take(&mut self.fb);
        self.begin(outer.file, Rc::default(), sig.ret);
        let mut ops: Vec<O> = self.fb.sret.map(|a| self.lea(a)).into_iter().collect();
        for (i, (p, t)) in d.params.iter().zip(&sig.ptys).enumerate() {
            let s = self.t.scalar(*t);
            if let (0, Some(s)) = (i, s) {
                let a = self.param(T::I64, PAttr::Read(s.size(), s.size()));
                ops.push(self.load(s, Addr::v(a)));
                continue;
            }
            let a = self.attr(p.mode, *t);
            ops.push(O::V(self.param(if a == PAttr::Plain { s.unwrap() } else { T::I64 }, a)));
        }
        self.pass_on(f, sig.ret, ops);
        self.finish(id);
        self.fb = outer;
        id
    }
    fn pass_on(&mut self, f: u32, ret: Ty, ops: Vec<O>) {
        let r = self.t.scalar(ret).map(|t| self.v(t));
        self.ins(I::Call(r, f, ops));
        self.term(if ret == NEVER { Term::Unreachable } else { Term::Ret(r.map(O::V)) });
    }
    /// An interface's function for `any` value of it: calls the one in the table.
    pub(super) fn any_body(&mut self, id: u32, f: u32) -> Res<()> {
        let (d, file) = self.t.fns[f as usize].clone();
        let sig = self.sigs[id as usize].clone();
        let iface = self.t.iface_of[&f];
        let k = self.t.ifaces[iface as usize].fns.iter().position(|x| *x == f).unwrap() as u32;
        self.begin(file, Rc::default(), sig.ret);
        let mut ops: Vec<(O, T, bool)> = vec![];
        if let Some(a) = self.fb.sret {
            ops.push((self.lea(a), T::I64, true));
        }
        let mut me = Addr::v(0);
        for (i, (p, t)) in d.params.iter().zip(&sig.ptys).enumerate() {
            let a = self.attr(p.mode, *t);
            let r = if a == PAttr::Plain { self.t.scalar(*t).unwrap() } else { T::I64 };
            let v = self.param(r, a);
            if i == 0 {
                me = Addr::v(v);
            }
            ops.push((O::V(v), r, a != PAttr::Plain));
        }
        let (data, table) = (self.load(T::I64, me), self.load(T::I64, me.plus(8)));
        let table = Addr::v(self.reg(T::I64, table));
        ops[self.fb.sret.is_some() as usize].0 = data;
        let code = self.load(T::I64, table.plus(TABLE + 8 * k));
        let code = self.reg(T::I64, code);
        let r = self.t.scalar(sig.ret).map(|t| self.v(t));
        let size = self.load(T::I64, table);
        self.ins(I::CallPtr(r, code, ops));
        if sig.ret == NEVER {
            self.term(Term::Unreachable);
        } else {
            // The function took the value over, but not the memory it was in.
            if d.params[0].mode == Mode::Move {
                self.std_call("__free", &[data, size]);
            }
            self.term(Term::Ret(r.map(O::V)));
        }
        self.finish(id);
        Ok(())
    }
    /// Bodies of the functions that free and copy boxes and `any` values.
    pub(super) fn box_glue(&mut self, g: Glue, ty: Ty, aa: Addr, ba: Addr) -> Res<()> {
        let from = if g == Glue::Copy { ba } else { aa };
        let p = self.load(T::I64, from);
        if g == Glue::Copy {
            let n = self.t.layout(ty).size;
            self.ins(I::Copy(aa, ba, n));
        }
        let has = self.cmp(Cc::Ne, T::I64, p, O::C(0));
        self.when(has, |s| {
            let at = Addr::v(s.reg(T::I64, p));
            if let Tk::Boxed(t) = *s.t.k(ty) {
                let size = O::C(s.t.layout(t).size as i64);
                if g == Glue::Drop {
                    s.drop_at(at, t);
                    s.std_call("__free", &[p, size]);
                } else {
                    let new = s.std_call("__alloc", &[size]);
                    s.ins(I::Store(T::I64, aa, new));
                    let new = s.reg(T::I64, new);
                    s.copy_at(Addr::v(new), at, t);
                }
                return Ok(());
            }
            let table = s.load(T::I64, from.plus(8));
            let table = Addr::v(s.reg(T::I64, table));
            let size = s.load(T::I64, table);
            let how = s.load(T::I64, table.plus(if g == Glue::Copy { 16 } else { 8 }));
            let special = s.cmp(Cc::Ne, T::I64, how, O::C(0));
            let how = s.reg(T::I64, how);
            if g == Glue::Drop {
                s.when(special, |s| {
                    s.ins(I::CallPtr(None, how, vec![(p, T::I64, true)]));
                    Ok(())
                })?;
                s.std_call("__free", &[p, size]);
                return Ok(());
            }
            let never = s.cmp(Cc::Eq, T::I64, O::V(how), O::C(-1));
            s.cold_if(never, |s| {
                s.std_call("__no_copy", &[]);
                Ok(())
            })?;
            let new = s.std_call("__alloc", &[size]);
            s.ins(I::Store(T::I64, aa, new));
            s.ins(I::MemCpy(new, p, size));
            s.when(special, |s| {
                s.ins(I::CallPtr(None, how, vec![(new, T::I64, true), (p, T::I64, true)]));
                Ok(())
            })
        })
    }
}
