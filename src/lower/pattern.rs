//! Patterns, for `match`, `is` and `let`. First `check` settles names and
//! literals for a type. Then `test` branches on it and `bind` declares its names.
use super::*;

/// A pattern that fits the type it is used on.
pub(super) enum P {
    Any,
    Name(Sym),
    /// A variant of an enum, or a tuple as number 0, with its parts.
    Part(usize, Vec<P>),
    /// What is in a box.
    Boxed(Box<P>),
    /// Integers and bools, both ends included.
    Range(i128, i128),
    Num(f64),
    Text(Vec<u8>),
    Or(Vec<P>),
}
static ANY: P = P::Any;

/// The value being matched, or one part of it.
pub(super) struct Src {
    ty: Ty,
    k: SrcK,
}
enum SrcK {
    One {
        v: Val,
        /// Where it is, for changing it in place.
        loc: Loc,
        /// The number of the variant, for an enum.
        tag: O,
        /// It belongs to a variable: this one, if known.
        borrowed: bool,
        root: Option<Root>,
    },
    /// `match (a, b)` looks at each part where it is.
    Tuple(Vec<Src>),
}

/// How much work checking one pattern may take. Only absurd ones need more.
const EFFORT: u32 = 3_000_000;

fn has_is(e: &Expr) -> bool {
    match &e.k {
        ExprK::Is(..) => true,
        ExprK::Bin(BinOp::And, a, b) => has_is(a) || has_is(b),
        _ => false,
    }
}

impl Lower {
    // ---- the matched value ----

    fn source(&mut self, x: &Expr, mutable: bool) -> Res<Src> {
        if let ExprK::Tuple(items) = &x.k {
            // Working out one part may not disturb those before it.
            let locks = self.fb.locks.len();
            let (mut parts, mut guards) = (vec![], vec![]);
            for e in items {
                let s = self.source(e, mutable)?;
                self.t.value_ty(s.ty, e.pos)?;
                if let SrcK::One { v, borrowed, root, .. } = &s.k {
                    if *borrowed {
                        self.lock(root.clone(), mutable);
                    } else {
                        guards.push(self.guard_val(Ex { ty: s.ty, v: *v }));
                    }
                }
                parts.push(s);
            }
            self.fb.locks.truncate(locks);
            guards.into_iter().for_each(|g| self.unguard(g));
            let ty = self.t.id(Tk::Tuple(parts.iter().map(|p| p.ty).collect()));
            return Ok(Src { ty, k: SrcK::Tuple(parts) });
        }
        let borrowed = self.is_place(x);
        if mutable && !borrowed {
            return err(x.pos, "only a variable can be matched with `mut`");
        }
        let (ex, loc, root) = if borrowed {
            let p = self.place(x, mutable)?;
            let p = self.open_place(p);
            (self.read(&p), p.loc, p.root)
        } else {
            let ex = self.value(x, None)?;
            let ex = self.unbox(ex, None);
            (ex, if let Val::M(a, _) = ex.v { Loc::M(a) } else { Loc::None }, None)
        };
        let v = match ex.v {
            Val::S(o) => Val::S(self.snap(o)),
            Val::M(..) => ex.v,
            Val::None => return err(x.pos, "this has no value to match"),
        };
        Ok(self.one(ex.ty, v, loc, borrowed, root))
    }
    fn one(&mut self, ty: Ty, v: Val, loc: Loc, borrowed: bool, root: Option<Root>) -> Src {
        let tag = match (self.t.k(ty), v) {
            (Tk::Enum(..), Val::M(a, _)) => self.load(T::I32, a),
            (_, Val::S(o)) => o,
            _ => O::C(0),
        };
        Src { ty, k: SrcK::One { v, loc, tag, borrowed, root } }
    }
    /// The types and offsets of what a variant or tuple holds.
    fn parts(&mut self, ty: Ty, i: usize) -> Vec<(Ty, u32)> {
        match self.t.k(ty) {
            Tk::Enum(..) => self.t.variants(ty).list[i].1.clone(),
            _ => self.t.fields(ty).list.iter().map(|f| (f.1, f.2)).collect(),
        }
    }
    /// One part of a value in memory. Only valid where the variant is known.
    fn src_part(&mut self, s: &Src, (ty, o): (Ty, u32)) -> Src {
        let SrcK::One { v: Val::M(a, _), borrowed, root, .. } = &s.k else { unreachable!() };
        let (at, borrowed, root) = (a.plus(o), *borrowed, root.clone());
        let v = self.load_ty(ty, at);
        self.one(ty, v, Loc::M(at), borrowed, root)
    }

    /// What is in a box, borrowed.
    fn src_boxed(&mut self, s: &Src) -> Src {
        let (&Tk::Boxed(ty), SrcK::One { v: Val::M(a, _), borrowed, root, .. }) = (self.t.k(s.ty), &s.k) else { unreachable!() };
        let (a, borrowed, root) = (*a, *borrowed, root.clone());
        let p = self.load(T::I64, a);
        let at = Addr::v(self.reg(T::I64, p));
        let v = self.load_ty(ty, at);
        self.one(ty, v, Loc::M(at), borrowed, root)
    }

    // ---- checking against the type ----

    fn domain(&self, ty: Ty) -> Option<(i128, i128)> {
        match *self.t.k(ty) {
            Tk::Bool => Some((0, 1)),
            Tk::Int(b, true) => Some((-(1 << (b - 1)), (1 << (b - 1)) - 1)),
            Tk::Int(b, false) => Some((0, (1 << b) - 1)),
            _ => None,
        }
    }
    /// The value of a number literal of this type.
    pub(super) fn whole(&self, c: i64, ty: Ty) -> i128 {
        match *self.t.k(ty) {
            Tk::Int(_, true) => c as i128,
            _ => widen(c, self.t.scalar(ty).unwrap_or(T::I64), false) as u64 as i128,
        }
    }
    fn check(&mut self, p: &Pat, ty: Ty, names: &mut Vec<Sym>) -> Res<P> {
        let pos = p.pos;
        if let Tk::Boxed(t) = *self.t.k(ty) {
            let whole = match &p.k {
                PatK::Wild => true,
                PatK::Name(n) => {
                    let known = matches!(self.t.k(t), Tk::Enum(..)) && self.t.variants(t).list.iter().any(|v| v.0 == *n);
                    !known && !n.str().starts_with(|c: char| c.is_ascii_uppercase())
                }
                _ => false,
            };
            if !whole {
                return Ok(P::Boxed(Box::new(self.check(p, t, names)?)));
            }
        }
        match &p.k {
            PatK::Wild => Ok(P::Any),
            PatK::Name(n) => {
                let known = matches!(self.t.k(ty), Tk::Enum(..)) && self.t.variants(ty).list.iter().any(|v| v.0 == *n);
                if known || n.str().starts_with(|c: char| c.is_ascii_uppercase()) {
                    return self.check_variant(None, *n, &[], ty, pos, names);
                }
                if names.contains(n) {
                    return err(pos, format!("`{n}` is named twice"));
                }
                names.push(*n);
                Ok(P::Name(*n))
            }
            PatK::Variant(q, n, ps) => self.check_variant(*q, *n, ps, ty, pos, names),
            PatK::Tuple(ps) => {
                let Tk::Tuple(tys) = self.t.k(ty).clone() else {
                    return err(pos, format!("expected a tuple, found {}", self.t.name(ty)));
                };
                if tys.len() != ps.len() {
                    return err(pos, format!("this tuple holds {}, but {} named here", plural(tys.len(), "value"), ps.len()));
                }
                let ps = ps.iter().zip(tys).map(|(p, t)| self.check(p, t, names)).collect::<Res<_>>()?;
                Ok(P::Part(0, ps))
            }
            PatK::Lit(l) => {
                if let Tk::Enum(..) = self.t.k(ty) {
                    return err(pos, format!("expected a variant of {}", self.t.name(ty)));
                }
                if let ExprK::Str(b) = &l.k {
                    self.same(ty, STR, l.pos)?;
                    return Ok(P::Text(b.clone()));
                }
                let ex = self.eval(l, Some(ty), None)?;
                self.same(ty, ex.ty, l.pos)?;
                Ok(match (ex.v, &l.k) {
                    (Val::S(O::C(c)), _) => {
                        let c = self.whole(c, ty);
                        P::Range(c, c)
                    }
                    (_, ExprK::Int(v)) => P::Num(*v as f64),
                    (_, ExprK::Un(_, x)) => P::Num(if let ExprK::Int(v) = x.k { -(v as f64) } else { 0.0 }),
                    _ => return err(pos, "this cannot be used as a pattern"),
                })
            }
            PatK::Range(a, b, incl) => {
                if !matches!(self.t.k(ty), Tk::Int(..)) {
                    return err(pos, format!("a range matches integers and characters, but the matched value is {}", self.t.name(ty)));
                }
                let mut ends = [0; 2];
                for (end, e) in ends.iter_mut().zip([a, b]) {
                    let ex = self.eval(e, Some(ty), None)?;
                    self.same(ty, ex.ty, e.pos)?;
                    let Val::S(O::C(c)) = ex.v else { return err(e.pos, "this cannot be used as a pattern") };
                    *end = self.whole(c, ty);
                }
                let last = ends[1] - !incl as i128;
                if last < ends[0] {
                    return err_help(pos, "there is nothing in this range", "`a..b` stops before `b`; `a..=b` includes it");
                }
                Ok(P::Range(ends[0], last))
            }
            PatK::Or(ps) => {
                let before = names.len();
                let ps = ps.iter().map(|p| self.check(p, ty, names)).collect::<Res<_>>()?;
                if names.len() > before {
                    return err(pos, "patterns joined with `|` cannot name values; use `_`");
                }
                Ok(P::Or(ps))
            }
        }
    }
    fn check_variant(&mut self, q: Option<Sym>, n: Sym, ps: &[Pat], ty: Ty, pos: Pos, names: &mut Vec<Sym>) -> Res<P> {
        let Tk::Enum(d, _) = *self.t.k(ty) else {
            return err_help(
                pos,
                format!("`{n}` is a variant, but the matched value is {}", self.t.name(ty)),
                "use `_` to match anything, or a name that starts with a small letter to use the value",
            );
        };
        let (en, at) = (self.t.enums[d as usize].0.name, self.t.enums[d as usize].0.pos);
        if let Some(q) = q.filter(|q| *q != en) {
            return err(pos, format!("the matched value is {en}, not {q}"));
        }
        for x in q.into_iter().chain([n]) {
            self.t.note(pos, x, String::new(), Some(at));
        }
        let vars = self.t.variants(ty);
        let Some(i) = vars.list.iter().position(|v| v.0 == n) else {
            let l = vars.list.iter().map(|v| v.0.str()).collect::<Vec<_>>().join(", ");
            return err_help(pos, format!("{en} has no variant `{n}`"), format!("it has: {l}"));
        };
        let tys = &vars.list[i].1;
        if ps.len() != tys.len() {
            return err_help(
                pos,
                format!("`{n}` holds {}, but {} named here", plural(tys.len(), "value"), ps.len()),
                "use `_` for values you do not need",
            );
        }
        let ps = ps.iter().zip(tys).map(|(p, t)| self.check(p, t.0, names)).collect::<Res<_>>()?;
        Ok(P::Part(i, ps))
    }
    /// Whether nothing needs testing.
    fn always(&mut self, p: &P, ty: Ty) -> bool {
        match p {
            P::Any | P::Name(_) => true,
            P::Boxed(p) => self.always(p, self.unboxed(ty)),
            P::Part(i, ps) => {
                let one = !matches!(self.t.k(ty), Tk::Enum(..)) || self.t.variants(ty).list.len() == 1;
                one && self.parts(ty, *i).iter().zip(ps).all(|(t, p)| self.always(p, t.0))
            }
            P::Range(a, b) => self.domain(ty) == Some((*a, *b)),
            P::Or(ps) => ps.iter().any(|p| self.always(p, ty)),
            P::Num(_) | P::Text(_) => false,
        }
    }

    // ---- testing and naming ----

    /// Ends the current block: goes to `ok` if the value matches, else to `no`.
    fn test(&mut self, p: &P, s: &Src, ok: B, no: B) -> Res<()> {
        if self.always(p, s.ty) {
            self.term(Term::Jmp(ok));
            return Ok(());
        }
        if let P::Or(ps) = p {
            for p in ps {
                let next = self.block();
                self.test(p, s, ok, next)?;
                self.switch(next);
            }
            self.term(Term::Jmp(no));
            return Ok(());
        }
        if let P::Boxed(p) = p {
            let inner = self.src_boxed(s);
            return self.test(p, &inner, ok, no);
        }
        if let P::Part(i, ps) = p {
            if let (Tk::Enum(..), SrcK::One { tag, .. }) = (self.t.k(s.ty), &s.k) {
                let tag = *tag;
                if self.t.variants(s.ty).list.len() > 1 {
                    let c = self.cmp(Cc::Eq, T::I32, tag, O::C(*i as i64));
                    let inner = self.block();
                    self.term(Term::Br(c, inner, no));
                    self.switch(inner);
                }
            }
            let tys = self.parts(s.ty, *i);
            for (k, (p, t)) in ps.iter().zip(tys).enumerate() {
                if self.always(p, t.0) {
                    continue;
                }
                let made;
                let part = match &s.k {
                    SrcK::Tuple(parts) => &parts[k],
                    _ => {
                        made = self.src_part(s, t);
                        &made
                    }
                };
                let next = self.block();
                self.test(p, part, next, no)?;
                self.switch(next);
            }
            self.term(Term::Jmp(ok));
            return Ok(());
        }
        let SrcK::One { v, .. } = s.k else { unreachable!() };
        let c = match (p, v) {
            (P::Range(a, b), Val::S(o)) => {
                let t = self.t.scalar(s.ty).unwrap();
                let c = |x: i128| O::C(narrow(x as i64, t));
                let (low, high) = self.domain(s.ty).unwrap();
                let signed = low < 0;
                if a == b {
                    self.cmp(Cc::Eq, t, o, c(*a))
                } else if *a == low {
                    self.cmp(if signed { Cc::Sle } else { Cc::Ule }, t, o, c(*b))
                } else if *b == high {
                    self.cmp(if signed { Cc::Sge } else { Cc::Uge }, t, o, c(*a))
                } else {
                    // Values below the range wrap around to large ones.
                    let d = self.bin(Op::Sub, t, o, c(*a));
                    self.cmp(Cc::Ule, t, d, c(b - a))
                }
            }
            _ => {
                let lit = match p {
                    P::Text(b) => self.eval(&Expr::new(Pos::default(), ExprK::Str(b.clone())), None, None)?,
                    P::Num(f) => self.float_lit(*f, Some(s.ty))?,
                    _ => unreachable!(),
                };
                let o = self.compare(BinOp::Eq, Ex { ty: s.ty, v }, lit, Pos::default())?;
                self.reg(T::I8, o)
            }
        };
        self.term(Term::Br(c, ok, no));
        Ok(())
    }
    /// Declares the names in the current scope, which from now on also frees
    /// what the pattern took over but does not name.
    fn bind(&mut self, p: &P, s: &Src, mutable: bool, pos: Pos) -> Res<()> {
        let (v, loc, borrowed, root) = match (&s.k, p) {
            (SrcK::Tuple(_), P::Name(n)) => {
                return err_help(pos, format!("`{n}` would stand for several values that are not together"), "name each part, as in `(a, b)`");
            }
            (SrcK::Tuple(parts), _) => {
                let subs = if let P::Part(_, ps) = p { Some(ps) } else { None };
                for (i, part) in parts.iter().enumerate() {
                    self.bind(subs.map_or(&ANY, |ps| &ps[i]), part, mutable, pos)?;
                }
                return Ok(());
            }
            (SrcK::One { v, loc, borrowed, root, .. }, _) => (*v, *loc, *borrowed, root.clone()),
        };
        match p {
            P::Name(n) => {
                let loc = match (v, self.t.scalar(s.ty)) {
                    (Val::S(o), Some(t)) if mutable && !borrowed => {
                        let d = self.v(t);
                        self.ins(I::Mov(d, o));
                        self.fb.changing.insert(d);
                        Loc::V(d)
                    }
                    (Val::S(o), Some(t)) if !mutable => Loc::V(self.reg(t, o)),
                    (Val::M(a, _), _) if !mutable => Loc::M(a),
                    _ => loc,
                };
                if !borrowed {
                    if let Loc::M(a) = loc {
                        self.guard(a, s.ty);
                    }
                } else if mutable || self.t.scalar(s.ty).is_none() {
                    self.lock(root, mutable);
                }
                let here = self.place_at(pos);
                self.declare(*n, s.ty, loc, mutable, !borrowed);
                self.fb.pos = here;
            }
            P::Boxed(p) if borrowed => {
                let inner = self.src_boxed(s);
                self.bind(p, &inner, mutable, pos)?;
            }
            P::Boxed(p) => {
                let ex = self.unbox(Ex { ty: s.ty, v }, None);
                let loc = if let Val::M(a, _) = ex.v { Loc::M(a) } else { Loc::None };
                let inner = self.one(ex.ty, ex.v, loc, false, None);
                self.bind(p, &inner, mutable, pos)?;
            }
            P::Part(i, ps) => {
                for (p, t) in ps.iter().zip(self.parts(s.ty, *i)) {
                    if let (P::Any | P::Range(..) | P::Num(_), true) = (p, borrowed || self.t.layout(t.0).copy) {
                        continue;
                    }
                    let part = self.src_part(s, t);
                    self.bind(p, &part, mutable, pos)?;
                }
            }
            _ => {
                if let (Val::M(a, _), false) = (v, borrowed) {
                    self.guard(a, s.ty);
                }
            }
        }
        Ok(())
    }

    // ---- conditions ----

    /// Goes on where `e` is true, with the names from its patterns in the
    /// current scope. Otherwise frees scopes `base..` and jumps to `no`.
    pub(super) fn holds(&mut self, e: &Expr, no: B, base: usize) -> Res<()> {
        match &e.k {
            ExprK::Bin(BinOp::And, a, b) => {
                self.holds(a, no, base)?;
                self.holds(b, no, base)?;
            }
            ExprK::Is(x, mutable, p) => {
                let s = self.source(x, *mutable)?;
                let pat = self.check(p, s.ty, &mut vec![])?;
                let (ok, bad) = (self.block(), self.block());
                self.test(&pat, &s, ok, bad)?;
                self.switch(bad);
                self.push_scope();
                self.bind(&ANY, &s, false, p.pos)?;
                self.leave(base);
                self.close_scope();
                self.term(Term::Jmp(no));
                self.switch(ok);
                self.bind(&pat, &s, *mutable, p.pos)?;
            }
            _ => {
                let ok = self.block();
                if self.fb.scopes[base..].iter().all(|s| s.drops.is_empty()) {
                    self.cond(e, ok, no)?;
                } else {
                    let bad = self.block();
                    self.cond(e, ok, bad)?;
                    self.switch(bad);
                    self.leave(base);
                    self.term(Term::Jmp(no));
                }
                self.switch(ok);
            }
        }
        Ok(())
    }
    /// A test with patterns whose names end with it. False if there are none.
    pub(super) fn cond_is(&mut self, e: &Expr, t: B, f: B) -> Res<bool> {
        if !has_is(e) {
            return Ok(false);
        }
        self.push_scope();
        let locks = self.fb.locks.len();
        self.holds(e, f, self.fb.scopes.len() - 1)?;
        self.fb.locks.truncate(locks);
        self.pop_scope();
        self.term(Term::Jmp(t));
        Ok(true)
    }

    // ---- let ----

    pub(super) fn let_pat(&mut self, pat: &Pat, init: &Expr, mutable: bool, other: Option<&crate::ast::Block>) -> Res<()> {
        self.push_scope();
        let ex = self.value(init, None)?;
        let ex = self.unbox(ex, None);
        self.pop_scope();
        if ex.ty == NEVER {
            return Ok(());
        }
        let p = self.check(pat, ex.ty, &mut vec![])?;
        let loc = match ex.v {
            Val::M(a, _) => Loc::M(a),
            Val::S(_) => Loc::None,
            Val::None => return err(init.pos, "expected a value here"),
        };
        let s = self.one(ex.ty, ex.v, loc, false, None);
        match (self.always(&p, ex.ty), other) {
            (true, None) => {}
            (true, Some(_)) => return err(pat.pos, "this pattern always matches, so the `else` part can never run"),
            (false, None) => {
                return err_help(pat.pos, "the value may not match this pattern", "add `else { ... }` with a `return`, `break` or `continue`, or use `match`");
            }
            (false, Some(b)) => {
                let (ok, bad) = (self.block(), self.block());
                self.test(&p, &s, ok, bad)?;
                self.switch(bad);
                let before = self.fb.moved.clone();
                self.push_scope();
                self.bind(&ANY, &s, false, pat.pos)?;
                self.pop_scope();
                self.block_ex(b, None, None, true)?;
                if self.fb.reach {
                    return err_help(b.end, "this `else` part must not run to its end", "leave with `return`, `break`, `continue` or `panic(...)`");
                }
                self.term(Term::Unreachable);
                self.fb.moved = before;
                self.switch(ok);
            }
        }
        self.bind(&p, &s, mutable, pat.pos)
    }

    // ---- match ----

    #[allow(clippy::too_many_arguments)]
    pub(super) fn match_ex(&mut self, x: &Expr, mutable: bool, arms: &[Arm], want: Option<Ty>, dst: Option<Addr>, discard: bool, pos: Pos) -> Res<Ex> {
        self.push_scope();
        let s = self.source(x, mutable)?;
        let mut j = self.join(want, dst, discard);
        let mut before = self.fb.moved.clone();
        let pats = arms.iter().map(|a| self.check(&a.pat, s.ty, &mut vec![])).collect::<Res<Vec<P>>>()?;
        self.covered(&pats, arms, s.ty, pos)?;
        for (arm, p) in arms.iter().zip(&pats) {
            let (body, next) = (self.block(), self.block());
            self.test(p, &s, body, next)?;
            self.switch(body);
            self.fb.moved = before.clone();
            let locks = self.fb.locks.len();
            if let Some(c) = &arm.cond {
                // Later arms may still need the value: here it is only lent, and
                // freed if the condition leaves the function.
                self.push_scope();
                let lent = self.lend_src(&s);
                self.bind(&ANY, &s, false, arm.pos)?;
                self.bind(p, &lent, false, arm.pos)?;
                let ok = self.block();
                self.cond(c, ok, next)?;
                self.close_scope();
                self.fb.locks.truncate(locks);
                self.switch(ok);
                before.extend(self.fb.moved.clone());
            }
            self.push_scope();
            self.bind(p, &s, mutable, arm.pos)?;
            self.branch(&mut j, arm.body.pos, |s, w, d| {
                let r = s.tail_ex(&arm.body, w, d, discard)?;
                s.fb.locks.truncate(locks);
                s.pop_scope();
                Ok(r)
            })?;
            self.switch(next);
        }
        self.term(Term::Unreachable);
        let ex = self.joined(j);
        self.pop_scope();
        Ok(ex)
    }
    /// The same value, borrowed. Its variables cannot change until the locks
    /// taken here are released.
    fn lend_src(&mut self, s: &Src) -> Src {
        let k = match &s.k {
            SrcK::One { v, loc, tag, root, .. } => {
                self.lock(root.clone(), false);
                SrcK::One { v: *v, loc: *loc, tag: *tag, borrowed: true, root: root.clone() }
            }
            SrcK::Tuple(parts) => SrcK::Tuple(parts.iter().map(|p| self.lend_src(p)).collect()),
        };
        Src { ty: s.ty, k }
    }

    // ---- is every case covered, and every arm needed? ----

    fn covered(&mut self, pats: &[P], arms: &[Arm], ty: Ty, pos: Pos) -> Res<()> {
        let mut rows: Vec<Vec<&P>> = vec![];
        let mut left = EFFORT;
        let hard = |left: u32| if left == 0 { err(pos, "this match is too complicated to check") } else { Ok(()) };
        for (arm, p) in arms.iter().zip(pats) {
            let mut each = vec![];
            flatten(p, &mut each);
            let old = rows.len();
            for q in each {
                if self.missed(&rows, &[q], &[ty], &mut left).is_none() {
                    hard(left)?;
                    let all = rows.iter().any(|r| matches!(r[0], P::Any | P::Name(_)));
                    return err(arm.pos, match q {
                        _ if all => "this can never match: an earlier arm covers everything".into(),
                        P::Part(i, _) if matches!(self.t.k(ty), Tk::Enum(..)) => format!("`{}` is already handled above", self.t.variants(ty).list[*i].0),
                        P::Range(..) | P::Num(_) | P::Text(_) => "this value is already handled above".into(),
                        _ => "this can never match: the arms above cover it".to_string(),
                    });
                }
                rows.push(vec![q]);
            }
            // An arm with a condition may not run, so it covers nothing.
            if arm.cond.is_some() {
                rows.truncate(old);
            }
        }
        let mut missing = vec![];
        if let Tk::Enum(..) = self.t.k(ty) {
            for i in 0..self.t.variants(ty).list.len() {
                let parts = self.parts(ty, i).iter().map(|_| P::Any).collect();
                missing.extend(self.missed(&rows, &[&P::Part(i, parts)], &[ty], &mut left));
            }
        } else {
            missing.extend(self.missed(&rows, &[&ANY], &[ty], &mut left));
        }
        hard(left)?;
        if missing.is_empty() {
            return Ok(());
        }
        let l = missing.concat().join(", ");
        let help = if arms.iter().any(|a| a.cond.is_some()) { "add the missing arms, or `_ => ...`; arms with an `if` do not count" } else { "add the missing arms, or `_ => ...`" };
        err_help(pos, format!("this match does not handle: {l}"), help)
    }
    /// An example of values that `q` matches and no row does, one per column.
    /// None if there is none, or if `left` ran out and is now 0.
    fn missed<'a>(&mut self, rows: &[Vec<&'a P>], q: &[&'a P], tys: &[Ty], left: &mut u32) -> Option<Vec<String>> {
        *left = left.saturating_sub(1 + rows.len() as u32 / 64);
        if *left == 0 {
            return None;
        }
        let Some((&head, rest)) = q.split_first() else {
            return if rows.is_empty() { Some(vec![]) } else { None };
        };
        if let P::Or(ps) = head {
            return ps.iter().find_map(|p| {
                let q: Vec<&P> = [p].into_iter().chain(rest.iter().copied()).collect();
                self.missed(rows, &q, tys, left)
            });
        }
        let split: Vec<Vec<&P>>;
        let rows = if rows.iter().any(|r| matches!(r[0], P::Or(_))) {
            let mut all = vec![];
            for r in rows {
                let mut each = vec![];
                flatten(r[0], &mut each);
                all.extend(each.into_iter().map(|p| [p].into_iter().chain(r[1..].iter().copied()).collect()));
            }
            split = all;
            &split
        } else {
            rows
        };
        let ty = tys[0];
        if let Tk::Boxed(_) = self.t.k(ty) {
            fn inner(p: &P) -> &P {
                if let P::Boxed(p) = p { inner(p) } else { p }
            }
            let rows: Vec<Vec<&P>> = rows.iter().map(|r| [inner(r[0])].into_iter().chain(r[1..].iter().copied()).collect()).collect();
            let q: Vec<&P> = [inner(head)].into_iter().chain(rest.iter().copied()).collect();
            let tys: Vec<Ty> = [self.unboxed(ty)].into_iter().chain(tys[1..].iter().copied()).collect();
            return self.missed(&rows, &q, &tys, left);
        }
        // The rows still in play once the first column has a certain value.
        let with = |fits: &dyn Fn(&P) -> bool| -> Vec<Vec<&'a P>> { rows.iter().filter(|r| matches!(r[0], P::Any | P::Name(_)) || fits(r[0])).map(|r| r[1..].to_vec()).collect() };
        let shown = |s: String, mut w: Vec<String>| {
            w.insert(0, s);
            w
        };
        match head {
            P::Part(i, ps) => {
                let subs: Vec<Ty> = self.parts(ty, *i).iter().map(|p| p.0).collect();
                let n = subs.len();
                let open = |p: &'a P, r: &[&'a P]| -> Option<Vec<&'a P>> {
                    let first: Vec<&P> = match p {
                        P::Part(k, ps) if k == i => ps.iter().collect(),
                        P::Part(..) => return None,
                        _ => vec![&ANY; n],
                    };
                    Some(first.into_iter().chain(r.iter().copied()).collect())
                };
                let inner: Vec<_> = rows.iter().filter_map(|r| open(r[0], &r[1..])).collect();
                let q: Vec<&P> = ps.iter().chain(rest.iter().copied()).collect();
                let tys: Vec<Ty> = subs.into_iter().chain(tys[1..].iter().copied()).collect();
                let mut w = self.missed(&inner, &q, &tys, left)?;
                let tail = w.split_off(n);
                let list = format!("({})", w.join(", "));
                let name = match self.t.k(ty) {
                    Tk::Enum(..) if n == 0 => self.t.variants(ty).list[*i].0.to_string(),
                    Tk::Enum(..) => format!("{}{list}", self.t.variants(ty).list[*i].0),
                    _ => list,
                };
                Some(shown(name, tail))
            }
            P::Range(a, b) => self.missed_in(*a, *b, rows, rest, tys, left),
            P::Num(_) | P::Text(_) => {
                let same = |p: &P| match (p, head) {
                    (P::Num(x), P::Num(y)) => x == y,
                    (P::Text(x), P::Text(y)) => x == y,
                    _ => false,
                };
                let w = self.missed(&with(&same), rest, &tys[1..], left)?;
                Some(shown("_".into(), w))
            }
            _ => {
                let used = |f: &dyn Fn(&P) -> bool| rows.iter().any(|r| f(r[0]));
                if used(&|p| matches!(p, P::Part(..))) {
                    let n = if let Tk::Enum(..) = self.t.k(ty) { self.t.variants(ty).list.len() } else { 1 };
                    for i in 0..n {
                        let any = P::Part(i, self.parts(ty, i).iter().map(|_| P::Any).collect());
                        let q: Vec<&P> = [&any].into_iter().chain(rest.iter().copied()).collect();
                        if let Some(w) = self.missed(rows, &q, tys, left) {
                            return Some(w);
                        }
                    }
                    return None;
                }
                if let (Some((a, b)), true) = (self.domain(ty), used(&|p| matches!(p, P::Range(..)))) {
                    return self.missed_in(a, b, rows, rest, tys, left);
                }
                let w = self.missed(&with(&|_| false), rest, &tys[1..], left)?;
                Some(shown("_".into(), w))
            }
        }
    }
    /// `missed` for a first column with the integers `from..=to`: tried once for
    /// each stretch in which the same rows match.
    fn missed_in<'a>(&mut self, from: i128, to: i128, rows: &[Vec<&'a P>], rest: &[&'a P], tys: &[Ty], left: &mut u32) -> Option<Vec<String>> {
        let bool = matches!(self.t.k(tys[0]), Tk::Bool);
        let shown = |a: i128, b: i128| match (a == b, bool) {
            (true, true) => (a == 1).to_string(),
            (true, false) => a.to_string(),
            _ => "_".into(),
        };
        if rest.is_empty() {
            // The usual case, and big tables need it fast: walk over the ranges
            // in order and stop at the first gap.
            let mut some = vec![];
            for r in rows {
                match r[0] {
                    P::Any | P::Name(_) => return None,
                    P::Range(a, b) if *b >= from && *a <= to => some.push((*a, *b)),
                    _ => {}
                }
            }
            some.sort_unstable();
            let mut at = from;
            for (a, b) in some {
                if a > at {
                    return Some(vec![shown(at, a - 1)]);
                }
                at = at.max(b + 1);
            }
            return if at <= to { Some(vec![shown(at, to)]) } else { None };
        }
        let mut cuts = vec![from];
        for r in rows {
            if let P::Range(a, b) = r[0] {
                cuts.extend([*a, b + 1].into_iter().filter(|c| *c > from && *c <= to));
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut gap = false;
        for (i, &a) in cuts.iter().enumerate() {
            let b = cuts.get(i + 1).map_or(to, |c| c - 1);
            let inside = |p: &P| matches!(p, P::Range(x, y) if *x <= a && b <= *y);
            // All stretches that no range covers are alike.
            if !rows.iter().any(|r| inside(r[0])) && std::mem::replace(&mut gap, true) {
                continue;
            }
            let some: Vec<Vec<&P>> = rows.iter().filter(|r| matches!(r[0], P::Any | P::Name(_)) || inside(r[0])).map(|r| r[1..].to_vec()).collect();
            if let Some(mut w) = self.missed(&some, rest, &tys[1..], left) {
                w.insert(0, shown(a, b));
                return Some(w);
            }
        }
        None
    }
}
fn flatten<'a>(p: &'a P, to: &mut Vec<&'a P>) {
    match p {
        P::Or(ps) => ps.iter().for_each(|p| flatten(p, to)),
        p => to.push(p),
    }
}
