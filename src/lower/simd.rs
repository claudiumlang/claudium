//! Vector types such as `f32x8`. Operators work on each lane; comparisons give
//! a vector of integers of the same size, -1 where they hold and 0 elsewhere.
use super::*;

impl Lower {
    fn lanes_of(&self, ty: Ty) -> Option<(Ty, u64)> {
        if let Tk::Lanes(e, n) = *self.t.k(ty) { Some((e, n)) } else { None }
    }
    /// The type a comparison of such vectors gives.
    fn mask_ty(&mut self, ty: Ty) -> Ty {
        let (e, n) = self.lanes_of(ty).unwrap();
        let e = match self.t.scalar(e).unwrap().size() {
            1 => I8,
            2 => I16,
            4 => I32,
            _ => I64,
        };
        self.t.id(Tk::Lanes(e, n))
    }
    /// A place without an index, as vector instructions want it.
    fn plain(&mut self, a: Addr) -> Addr {
        if a.idx.is_none() {
            return a;
        }
        let o = self.lea(a);
        Addr::v(self.reg(T::I64, o))
    }
    fn vec(&mut self, op: VOp, ty: Ty, out: Ty, a: Addr, b: Addr) -> Ex {
        let (e, n) = self.lanes_of(ty).unwrap();
        let (a, b, d) = (self.plain(a), self.plain(b), self.slot(out));
        let t = self.t.scalar(e).unwrap();
        self.ins(I::Vec(op, t, n as u32, d, a, b));
        Ex { ty: out, v: Val::M(d, true) }
    }
    /// The same number in every lane.
    fn spread(&mut self, ty: Ty, o: O) -> Addr {
        let (e, n) = self.lanes_of(ty).unwrap();
        let (t, d) = (self.t.scalar(e).unwrap(), self.slot(ty));
        self.ins(I::Fill(t, n as u32, d, o));
        d
    }
    fn operand(&mut self, ex: Ex, ty: Ty, pos: Pos) -> Res<Addr> {
        let (e, _) = self.lanes_of(ty).unwrap();
        match ex.v {
            Val::M(a, _) if ex.ty == ty => Ok(a),
            Val::S(o) if ex.ty == e => Ok(self.spread(ty, o)),
            _ => {
                let (want, e, have) = (self.t.name(ty), self.t.name(e), self.t.name(ex.ty));
                err(pos, format!("expected {want}, or {e} for every lane, found {have}"))
            }
        }
    }
    pub(super) fn lanes_op(&mut self, op: BinOp, l: Ex, r: Ex, pos: Pos) -> Res<Ex> {
        let ty = if self.lanes_of(l.ty).is_some() { l.ty } else { r.ty };
        let (e, _) = self.lanes_of(ty).unwrap();
        let (a, mut b) = (self.operand(l, ty, pos)?, self.operand(r, ty, pos)?);
        let name = crate::parse::op_str(op);
        let (float, signed) = match *self.t.k(e) {
            Tk::Int(_, s) => (false, s),
            _ => (true, true),
        };
        if op.is_cmp() {
            let c = match (op, signed) {
                (BinOp::Eq, _) => Cc::Eq,
                (BinOp::Ne, _) => Cc::Ne,
                (BinOp::Lt, true) => Cc::Slt,
                (BinOp::Le, true) => Cc::Sle,
                (BinOp::Gt, true) => Cc::Sgt,
                (BinOp::Ge, true) => Cc::Sge,
                (BinOp::Lt, _) => Cc::Ult,
                (BinOp::Le, _) => Cc::Ule,
                (BinOp::Gt, _) => Cc::Ugt,
                (BinOp::Ge, _) => Cc::Uge,
                _ => return err(pos, format!("`{name}` does not work on vectors")),
            };
            let out = self.mask_ty(ty);
            return Ok(self.vec(if float { VOp::FCmp(c) } else { VOp::Cmp(c) }, ty, out, a, b));
        }
        let v = match (op, float) {
            (BinOp::Add, true) => VOp::FBin(FOp::Add),
            (BinOp::Sub, true) => VOp::FBin(FOp::Sub),
            (BinOp::Mul, true) => VOp::FBin(FOp::Mul),
            (BinOp::Div, true) => VOp::FBin(FOp::Div),
            (BinOp::Add, _) => VOp::Bin(Op::Add),
            (BinOp::Sub, _) => VOp::Bin(Op::Sub),
            (BinOp::Mul, _) => VOp::Bin(Op::Mul),
            (BinOp::BitAnd, false) => VOp::Bin(Op::And),
            (BinOp::BitOr, false) => VOp::Bin(Op::Or),
            (BinOp::BitXor, false) => VOp::Bin(Op::Xor),
            (BinOp::Shl | BinOp::Shr, false) => {
                // Only the low bits of the distance count, as for single numbers.
                let bits = self.t.scalar(e).unwrap().size() as i64 * 8;
                let low = self.spread(ty, O::C(bits - 1));
                let Val::M(m, _) = self.vec(VOp::Bin(Op::And), ty, ty, b, low).v else { unreachable!() };
                b = m;
                VOp::Bin(if op == BinOp::Shl { Op::Shl } else if signed { Op::AShr } else { Op::LShr })
            }
            (BinOp::Div | BinOp::Rem, false) => return err_help(pos, format!("`{name}` does not work on {}", self.t.name(ty)), "CPUs cannot divide integers in lanes; divide each lane, or convert to floats with `as`"),
            _ => return err(pos, format!("`{name}` does not work on {}", self.t.name(ty))),
        };
        Ok(self.vec(v, ty, ty, a, b))
    }
    pub(super) fn lanes_unary(&mut self, op: UnOp, ex: Ex, pos: Pos) -> Res<Ex> {
        let Val::M(a, _) = ex.v else { unreachable!() };
        let (e, _) = self.lanes_of(ex.ty).unwrap();
        match (op, self.t.k(e).clone()) {
            (UnOp::Neg, Tk::Float(_)) => Ok(self.vec(VOp::FUn(FUn::Neg), ex.ty, ex.ty, a, a)),
            (UnOp::Neg, Tk::Int(_, true)) => {
                let z = self.spread(ex.ty, O::C(0));
                Ok(self.vec(VOp::Bin(Op::Sub), ex.ty, ex.ty, z, a))
            }
            (UnOp::Not, Tk::Int(..)) => {
                let ones = self.spread(ex.ty, O::C(-1));
                Ok(self.vec(VOp::Bin(Op::Xor), ex.ty, ex.ty, a, ones))
            }
            _ => err(pos, format!("`{}` does not work on {}", if op == UnOp::Neg { "-" } else { "!" }, self.t.name(ex.ty))),
        }
    }
    /// `v as i32x8`: converts each lane, as `as` does for single numbers.
    pub(super) fn lanes_cast(&mut self, x: &Expr, to: Ty, pos: Pos) -> Res<Ex> {
        let ex = self.eval(x, None, None)?;
        self.guard_val(ex);
        let ex = self.open(ex);
        let (e, n) = self.lanes_of(to).unwrap();
        let (Some((from, m)), Val::M(a, _)) = (self.lanes_of(ex.ty), ex.v) else {
            return err_help(pos, format!("cannot convert {} to {}", self.t.name(ex.ty), self.t.name(to)), format!("`{}(x)` puts a number in every lane", self.t.name(to)));
        };
        if m != n {
            return err(pos, format!("cannot convert {} to {}, they have {m} and {n} lanes", self.t.name(ex.ty), self.t.name(to)));
        }
        // Whole numbers follow their own sign; for floats the target decides.
        let signed = match (self.t.k(from), self.t.k(e)) {
            (Tk::Int(_, s), _) | (_, Tk::Int(_, s)) => *s,
            _ => true,
        };
        let t = self.t.scalar(e).unwrap();
        Ok(self.vec(VOp::Cast(t, signed), ex.ty, to, a, a))
    }
    pub(super) fn lanes_math(&mut self, name: &str, x: &Expr) -> Res<Ex> {
        let ex = self.eval(x, None, None)?;
        let Val::M(a, _) = ex.v else { unreachable!() };
        let op = match name {
            "__sqrt" => FUn::Sqrt,
            "__floor" => FUn::Floor,
            "__ceil" => FUn::Ceil,
            "__trunc" => FUn::Trunc,
            _ => FUn::Abs,
        };
        Ok(self.vec(VOp::FUn(op), ex.ty, ex.ty, a, a))
    }
    /// Library functions on numbers that have a version for vectors.
    pub(super) fn lanes_fn(&mut self, d: u32, targs: &[Ty]) -> Option<u32> {
        let (e, _) = self.lanes_of(*targs.first()?)?;
        let (decl, file) = &self.t.fns[d as usize];
        let n = decl.name.str();
        let float = matches!(self.t.k(e), Tk::Float(_));
        let known = matches!(n, "min" | "max" | "clamp" | "abs") || float && matches!(n, "sqrt" | "floor" | "ceil" | "trunc" | "round");
        if *file != 0 || !known {
            return None;
        }
        match self.t.scopes[0].get(&sym(&format!("__{n}_lanes"))) {
            Some(Def::Fn(d)) => Some(*d),
            _ => None,
        }
    }
    /// `f32x8(...)`, `store`, and what looks at several lanes together.
    pub(super) fn lanes_call(&mut self, name: &str, args: &[Arg], pos: Pos) -> Res<Option<Ex>> {
        if let Some(ty) = self.t.lanes(name) {
            return self.new_lanes(ty, args, pos).map(Some);
        }
        let want = match name {
            "store" | "pick_lanes" => 3,
            "add_lanes" | "any_lane" | "all_lanes" | "__lane_bits" => 1,
            _ => return Ok(None),
        };
        self.arity(sym(name), args, want, pos)?;
        if name == "store" {
            // store(mut xs, i, v)
            let i = self.index(&args[1].e)?;
            let (ty, v) = self.vector(&args[2].e)?;
            if !args[0].mutable {
                return err_help(args[0].e.pos, "`store` changes this argument", "write `mut` before it to allow that");
            }
            let at = self.run_of(&args[0].e, true, i, ty, pos)?;
            let size = self.t.layout(ty).size;
            self.ins(I::Copy(at, v, size));
            return Ok(Some(NOTHING));
        }
        let (ty, a) = self.vector(&args[0].e)?;
        let (e, n) = self.lanes_of(ty).unwrap();
        let t = self.t.scalar(e).unwrap();
        if name == "add_lanes" {
            // In pairs, which suits the CPU and keeps floats more exact.
            let mut xs: Vec<O> = (0..n as u32).map(|i| self.load(t, a.plus(i * t.size()))).collect();
            while xs.len() > 1 {
                let half = xs.len() / 2;
                xs = (0..half).map(|i| self.arith(BinOp::Add, e, xs[i], xs[i + half], pos)).collect::<Res<_>>()?;
            }
            return Ok(Some(Ex { ty: e, v: Val::S(xs[0]) }));
        }
        if self.mask_ty(ty) != ty {
            return err(args[0].e.pos, format!("expected the result of a comparison, such as {}, found {}", { let m = self.mask_ty(ty); self.t.name(m) }, self.t.name(ty)));
        }
        if name == "pick_lanes" {
            // (m & a) | (!m & b), on the bits.
            let (tx, x) = self.vector(&args[1].e)?;
            let (ty2, y) = self.vector(&args[2].e)?;
            self.same(tx, ty2, args[2].e.pos)?;
            if self.mask_ty(tx) != ty {
                return err(args[1].e.pos, format!("{} and {} do not have the same lanes", self.t.name(ty), self.t.name(tx)));
            }
            let mut go = |op: Op, a: Addr, b: Addr| match self.vec(VOp::Bin(op), ty, ty, a, b).v {
                Val::M(a, _) => a,
                _ => unreachable!(),
            };
            let differ = go(Op::Xor, x, y);
            let chosen = go(Op::And, differ, a);
            let out = go(Op::Xor, chosen, y);
            return Ok(Some(Ex { ty: tx, v: Val::M(out, true) }));
        }
        if name == "__lane_bits" {
            let d = self.v(T::I64);
            self.ins(I::Mask(d, t, n as u32, a));
            return Ok(Some(Ex { ty: I64, v: Val::S(O::V(d)) }));
        }
        let op = if name == "any_lane" { Op::Or } else { Op::And };
        let words = self.t.layout(ty).size / 8;
        let mut all = self.load(T::I64, a);
        for i in 1..words {
            let w = self.load(T::I64, a.plus(i * 8));
            all = self.bin(op, T::I64, all, w);
        }
        let (c, k) = if name == "any_lane" { (Cc::Ne, 0) } else { (Cc::Eq, -1) };
        Ok(Some(Ex { ty: BOOL, v: Val::S(O::V(self.cmp(c, T::I64, all, O::C(k)))) }))
    }
    fn vector(&mut self, e: &Expr) -> Res<(Ty, Addr)> {
        let ex = self.eval(e, None, None)?;
        self.guard_val(ex);
        let ex = self.open(ex);
        match ex.v {
            Val::M(a, _) if self.lanes_of(ex.ty).is_some() => Ok((ex.ty, self.plain(a))),
            _ => err(e.pos, format!("expected a vector such as f32x8, found {}", self.t.name(ex.ty))),
        }
    }
    /// Where as many items as a vector has lanes start in a list or array.
    fn run_of(&mut self, xs: &Expr, write: bool, i: O, ty: Ty, pos: Pos) -> Res<Addr> {
        let (e, n) = self.lanes_of(ty).unwrap();
        let p = self.place(xs, write)?;
        let p = self.open_place(p);
        let len = match (self.t.k(p.ty).clone(), p.loc) {
            (Tk::List(_), Loc::M(a)) => self.load(T::I64, a.plus(8)),
            (Tk::Array(_, k), Loc::M(_)) => O::C(k as i64),
            _ => return err(xs.pos, format!("expected a list or an array, found {}", self.t.name(p.ty))),
        };
        self.same(e, self.elem(p.ty).unwrap(), xs.pos)?;
        // i > len - n, with the sum done so that nothing can wrap around.
        let end = self.bin(Op::Sub, T::I64, len, O::C(n as i64));
        let (low, far) = (self.cmp(Cc::Slt, T::I64, i, O::C(0)), self.cmp(Cc::Sgt, T::I64, i, end));
        let bad = self.bin(Op::Or, T::I8, O::V(low), O::V(far));
        let bad = self.reg(T::I8, bad);
        self.cold_if(bad, |s| {
            let to = s.bin(Op::Add, T::I64, i, O::C(n as i64));
            let [x, y] = s.loc_args(pos);
            s.std_call("__panic_slice", &[x, y, i, to, len, O::C(0)]);
            Ok(())
        })?;
        match self.item(p, i, None)?.loc {
            Loc::M(a) => Ok(a),
            _ => unreachable!(),
        }
    }
    fn new_lanes(&mut self, ty: Ty, args: &[Arg], pos: Pos) -> Res<Ex> {
        let (e, n) = self.lanes_of(ty).unwrap();
        match args {
            [x] => {
                let (have, o) = self.scalar(&x.e, Some(e))?;
                self.same(e, have, x.e.pos)?;
                let a = self.spread(ty, o);
                Ok(Ex { ty, v: Val::M(a, true) })
            }
            [xs, i] => {
                let i = self.index(&i.e)?;
                let at = self.run_of(&xs.e, false, i, ty, pos)?;
                let (d, size) = (self.slot(ty), self.t.layout(ty).size);
                self.ins(I::Copy(d, at, size));
                Ok(Ex { ty, v: Val::M(d, true) })
            }
            _ => {
                let name = self.t.name(ty);
                err_help(pos, format!("`{name}` takes one number for all lanes, or a list and a position"), format!("write {n} different ones as a list: `let v: {name} = [...]`"))
            }
        }
    }
}
