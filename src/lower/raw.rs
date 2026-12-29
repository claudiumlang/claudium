//! What gives up the language's guarantees: raw memory, assembly code, and
//! values passed to C the way C passes its own.
use super::*;

/// Arguments of a C call, taken apart the way the x86-64 rules for Linux say.
#[derive(Default)]
pub(super) struct CArgs {
    pub ops: Vec<O>,
    pub how: Vec<Pass>,
    pub parts: Vec<(T, u32)>,
    pub fills: u32,
    ints: usize,
    floats: usize,
}
impl CArgs {
    pub fn push(&mut self, t: T, o: O) {
        *(if t.float() { &mut self.floats } else { &mut self.ints }) += 1;
        self.how.push(Pass::T(t));
        self.ops.push(o);
    }
    /// A number of the type `k`.
    pub fn number(&mut self, k: &Tk, t: T, o: O) {
        self.push(t, o);
        if let Tk::Int(8 | 16, true) = k {
            *self.how.last_mut().unwrap() = Pass::Signed(t);
        }
    }
}
const REGS: [&str; 15] = ["rax", "rbx", "rcx", "rdx", "rsi", "rdi", "rbp", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"];

impl Lower {
    // ---- raw memory ----

    pub(super) fn ptr_op(&mut self, op: BinOp, l: Ex, r: Ex, pos: Pos) -> Res<Ex> {
        let (Val::S(a), Val::S(b)) = (l.v, r.v) else { return err(pos, "expected a number of bytes") };
        let ty = match r.ty {
            I64 => PTR,
            PTR if op == BinOp::Sub => I64,
            _ => return err_help(pos, format!("expected i64, found {}", self.t.name(r.ty)), "addresses move by a number of bytes"),
        };
        let o = self.bin(if op == BinOp::Add { Op::Add } else { Op::Sub }, T::I64, a, b);
        Ok(Ex { ty, v: Val::S(o) })
    }
    fn at(&mut self, e: &Expr) -> Res<Addr> {
        let (ty, o) = self.scalar(e, Some(PTR))?;
        self.same(PTR, ty, e.pos)?;
        let o = self.snap(o);
        Ok(Addr::v(self.reg(T::I64, o)))
    }
    /// Functions that only exist inside `unsafe { }`.
    pub(super) fn raw_call(&mut self, n: Sym, targs: &[TyE], args: &[Arg], pos: Pos) -> Res<Option<Ex>> {
        let (count, typed) = match n.str() {
            "peek" => (1, true),
            "poke" => (2, false),
            "view" => (2, true),
            "zeroed" => (0, true),
            "copy_bytes" => (3, false),
            "allocate" => (1, false),
            "free" => (2, false),
            "syscall" => (args.len().clamp(1, 7), false),
            _ => return Ok(None),
        };
        if !self.fb.raw {
            return err_help(pos, format!("`{n}` only works inside `unsafe {{ }}`"), "in there nothing checks that addresses are right");
        }
        self.arity(n, args, count, pos)?;
        let ty = match targs {
            [t] if typed => self.ty(t)?,
            [] if !typed => UNIT,
            _ if typed => return err_help(pos, format!("`{n}` needs to know the type"), format!("write `{n}::<i32>(...)`")),
            _ => return err(pos, format!("`{n}` takes no type")),
        };
        let l = if typed { self.t.layout(ty) } else { Layout { size: 0, align: 1, copy: true } };
        if !l.copy {
            return err_help(pos, format!("{} owns memory, so its bytes alone are not a value", self.t.name(ty)), "use numbers, `ptr`, and arrays and structs of these");
        }
        Ok(Some(match n.str() {
            "peek" => {
                let a = self.at(&args[0].e)?;
                let v = match self.t.scalar(ty) {
                    Some(t) => {
                        let d = self.v(t);
                        self.ins(I::Peek(d, a));
                        Val::S(O::V(d))
                    }
                    None => {
                        let d = self.slot(ty);
                        self.ins(I::Copy(d, a, l.size));
                        Val::M(d, true)
                    }
                };
                Ex { ty, v }
            }
            "poke" => {
                let a = self.at(&args[0].e)?;
                let ex = self.eval(&args[1].e, None, None)?;
                self.guard_val(ex);
                self.t.value_ty(ex.ty, args[1].e.pos)?;
                let l = self.t.layout(ex.ty);
                match ex.v {
                    Val::S(o) => self.ins(I::Poke(self.t.scalar(ex.ty).unwrap(), a, o)),
                    Val::M(from, _) if l.copy => self.ins(I::Copy(a, from, l.size)),
                    _ => return err(args[1].e.pos, format!("{} owns memory, so its bytes alone are not a value", self.t.name(ex.ty))),
                }
                NOTHING
            }
            "view" => {
                self.fb.f.raw = true;
                let (a, n) = (self.at(&args[0].e)?, self.index(&args[1].e)?);
                let ty = self.t.id(Tk::List(ty));
                let (out, p) = (self.slot(ty), self.lea(a));
                // Capacity 0: storage that belongs to someone else.
                for (i, o) in [p, n, O::C(0)].into_iter().enumerate() {
                    self.ins(I::Store(T::I64, out.plus(i as u32 * 8), o));
                }
                Ex { ty, v: Val::M(out, false) }
            }
            "zeroed" => match self.t.scalar(ty) {
                Some(t) if t.float() => self.float_lit(0.0, Some(ty))?,
                Some(_) => Ex { ty, v: Val::S(O::C(0)) },
                None => {
                    let d = self.slot(ty);
                    self.ins(I::Zero(d, l.size));
                    Ex { ty, v: Val::M(d, true) }
                }
            },
            "copy_bytes" => {
                let (to, from) = (self.at(&args[0].e)?, self.at(&args[1].e)?);
                let n = self.index(&args[2].e)?;
                let (to, from) = (self.lea(to), self.lea(from));
                self.ins(I::MemMove(to, from, n));
                NOTHING
            }
            "allocate" => {
                let n = self.index(&args[0].e)?;
                Ex { ty: PTR, v: Val::S(self.std_call("__alloc", &[n])) }
            }
            "free" => {
                let (p, n) = (self.at(&args[0].e)?, self.index(&args[1].e)?);
                let p = self.lea(p);
                self.std_call("__free", &[p, n]);
                NOTHING
            }
            _ => {
                let mut v = vec![];
                for a in args {
                    let (ty, o) = self.scalar(&a.e, None)?;
                    let o = if ty == PTR { o } else { self.cast(ty, I64, o, a.e.pos)? };
                    v.push(self.snap(o));
                }
                if !matches!(self.m.os, Os::Linux | Os::Arm64) {
                    return err_help(pos, "`syscall` is only for Linux", "on Windows and macOS, use `extern`");
                }
                let d = self.v(T::I64);
                self.ins(I::Sys(d, v));
                Ex { ty: I64, v: Val::S(O::V(d)) }
            }
        }))
    }

    // ---- assembly ----

    pub(super) fn asm(&mut self, a: &Asm, pos: Pos) -> Res<Ex> {
        if !self.fb.raw {
            return err_help(pos, "assembly code only works inside `unsafe { }`", "nothing checks what it does");
        }
        if self.m.os == Os::Wasm {
            return err(pos, "there is no assembly code in WebAssembly");
        }
        let arm = self.m.os.arm();
        let numbered = |n: &str, by: &str, most: u8| n.strip_prefix(by).and_then(|k| k.parse::<u8>().ok()).is_some_and(|k| k <= most && n == format!("{by}{k}"));
        let float = |n: &str| if arm { numbered(n, "d", 31) } else { numbered(n, "xmm", 15) };
        for n in a.ins.iter().map(|x| x.0).chain(a.outs.iter().copied()) {
            // x16 is needed here, macOS wants x18 for itself, and x29 is for debuggers.
            let known = if arm { numbered(n.str(), "x", 28) && !matches!(n.str(), "x16" | "x18") } else { REGS.contains(&n.str()) };
            if !known && !float(n.str()) {
                return err_help(pos, format!("`{n}` is not a register that can be set or read here"), if arm { "for ARM64, use x0 to x28 except x16 and x18, or d0 to d31" } else { "for x86-64, use rax to r15 except rsp, or xmm0 to xmm15" });
            }
        }
        let count = a.ins.len().max(a.outs.len() + a.ins.len()).max(1) as u32;
        let at = self.slot_of(count * 8, 8);
        for (i, (r, e)) in a.ins.iter().enumerate() {
            let to = at.plus(i as u32 * 8);
            if float(r.str()) {
                let (ty, o) = self.scalar(e, Some(F64))?;
                self.same(F64, ty, e.pos)?;
                self.ins(I::Store(T::F64, to, o));
            } else {
                let (ty, o) = self.scalar(e, Some(I64))?;
                let o = if ty == PTR { o } else { self.cast(ty, I64, o, e.pos)? };
                self.ins(I::Store(T::I64, to, o));
            }
        }
        let p = self.lea(at);
        let p = self.reg(T::I64, p);
        let names = |x: Vec<Sym>| x.iter().map(|n| n.str().to_string()).collect();
        let f = AsmFn { code: a.code.clone(), ins: names(a.ins.iter().map(|x| x.0).collect()), outs: names(a.outs.clone()), ready: vec![] };
        self.m.asms.push(f);
        self.ins(I::Asm(self.m.asms.len() as u32 - 1, p));
        let tys: Vec<Ty> = a.outs.iter().map(|n| if float(n.str()) { F64 } else { I64 }).collect();
        let from = at.plus(a.ins.len() as u32 * 8);
        Ok(match tys[..] {
            [] => NOTHING,
            [ty] => Ex { ty, v: self.load_ty(ty, from) },
            // Each is 8 bytes, just like the fields of the tuple.
            _ => Ex { ty: self.t.id(Tk::Tuple(tys)), v: Val::M(from, true) },
        })
    }

    // ---- structs by value, as C passes them ----

    /// The numbers a value is made of, and where each one is.
    fn flat(&mut self, ty: Ty, at: u32, out: &mut Vec<(u32, T)>, pos: Pos) -> Res<()> {
        if let Some(t) = self.t.scalar(ty) {
            out.push((at, t));
            return Ok(());
        }
        let plain = self.t.layout(ty).copy;
        match *self.t.k(ty) {
            Tk::Struct(..) | Tk::Tuple(_) if plain => {
                for (_, t, o) in &self.t.fields(ty).list {
                    self.flat(*t, at + o, out, pos)?;
                }
            }
            Tk::Array(e, n) if plain => {
                let size = self.t.layout(e).size;
                for i in 0..n as u32 {
                    self.flat(e, at + i * size, out, pos)?;
                }
            }
            _ => return err_help(pos, format!("{} cannot be passed to C by value", self.t.name(ty)), "structs with numbers, `ptr` and arrays of these can"),
        }
        Ok(())
    }
    /// The type of each 8 bytes if a value of up to 16 travels in registers.
    fn in_registers(&mut self, ty: Ty, pos: Pos) -> Res<Option<Vec<T>>> {
        let mut parts = vec![];
        self.flat(ty, 0, &mut parts, pos)?;
        let size = self.t.layout(ty).size;
        if size > 16 {
            return Ok(None);
        }
        Ok(Some((0..size.div_ceil(8)).map(|i| {
            let float = parts.iter().filter(|p| p.0 / 8 == i).all(|p| p.1.float());
            match (float, size - i * 8) {
                (true, ..=4) => T::F32,
                (true, _) => T::F64,
                (_, 1) => T::I8,
                (_, 2) => T::I16,
                (_, ..=4) => T::I32,
                _ => T::I64,
            }
        }).collect()))
    }
    /// ARM64: up to four floats of one kind travel in registers for floats.
    fn only_floats(&mut self, ty: Ty, pos: Pos) -> Res<Option<(T, u32)>> {
        let mut parts = vec![];
        self.flat(ty, 0, &mut parts, pos)?;
        // A struct without fields has none.
        let Some(&(_, t)) = parts.first() else { return Ok(None) };
        let n = parts.len() as u32;
        // A union may have several at the same place.
        let alone = parts.iter().enumerate().all(|(i, p)| p.1 == t && p.0 == i as u32 * t.size());
        Ok(if t.float() && n <= 4 && alone { Some((t, n)) } else { None })
    }
    pub(super) fn by_value(&mut self, ty: Ty, at: Addr, c: &mut CArgs, pos: Pos) -> Res<()> {
        let size = self.t.layout(ty).size;
        let parts = self.in_registers(ty, pos)?;
        // A copy with room to read all 8 bytes of the last part.
        let room = size.next_multiple_of(8).max(16);
        let whole = self.slot_of(room, 8);
        self.ins(I::Zero(whole, room));
        self.ins(I::Copy(whole, at, size));
        if self.m.os.arm() {
            if let Some((t, n)) = self.only_floats(ty, pos)? {
                let o = self.lea(whole);
                c.how.push(Pass::Group(t, n));
                c.ops.push(o);
            } else if size > 8 && size <= 16 {
                let o = self.lea(whole);
                c.how.push(Pass::Group(T::I64, 2));
                c.ops.push(o);
            } else {
                let o = if size <= 8 { self.load(T::I64, whole) } else { self.lea(whole) };
                c.push(T::I64, o);
            }
            return Ok(());
        }
        if self.m.os == Os::Windows {
            let o = if matches!(size, 1 | 2 | 4 | 8) { self.load(T::I64, whole) } else { self.lea(whole) };
            c.push(T::I64, o);
            return Ok(());
        }
        if let Some(parts) = parts {
            let floats = parts.iter().filter(|t| t.float()).count();
            if c.floats + floats <= 8 && c.ints + parts.len() - floats <= 6 {
                for (i, t) in parts.into_iter().enumerate() {
                    let o = self.load(t, whole.plus(i as u32 * 8));
                    c.push(t, o);
                }
                return Ok(());
            }
        }
        let o = self.lea(whole);
        c.how.push(Pass::Bytes(size.next_multiple_of(8)));
        c.ops.push(o);
        Ok(())
    }
    /// Prepares for a struct as the result: where C puts it, and where it goes.
    pub(super) fn c_result(&mut self, ty: Ty, c: &mut CArgs, pos: Pos) -> Res<(Addr, Addr)> {
        let a = self.slot(ty);
        let size = self.t.layout(ty).size;
        let each_8 = |p: Vec<T>| p.into_iter().enumerate().map(|(i, t)| (t, i as u32 * 8)).collect();
        let parts: Option<Vec<(T, u32)>> = match self.in_registers(ty, pos)? {
            p if self.m.os.arm() => match (self.only_floats(ty, pos)?, p) {
                (Some((t, n)), _) => Some((0..n).map(|i| (t, i * t.size())).collect()),
                (None, p) => p.map(|p| each_8(vec![T::I64; p.len()])),
            },
            _ if self.m.os == Os::Windows => matches!(size, 1 | 2 | 4 | 8).then(|| vec![(T::I64, 0)]),
            p => p.map(each_8),
        };
        let o = match parts {
            Some(parts) => {
                c.parts = parts;
                // Four doubles are the most.
                let whole = self.slot_of(32, 8);
                let o = self.lea(whole);
                c.ops.push(o);
                return Ok((whole, a));
            }
            None => self.lea(a),
        };
        c.fills = size;
        c.push(T::I64, o);
        Ok((a, a))
    }
    /// One of the arguments for `...`, which C widens.
    pub(super) fn open_arg(&mut self, a: &Arg, c: &mut CArgs) -> Res<()> {
        let ex = self.eval(&a.e, None, None)?;
        let pos = a.e.pos;
        match (ex.v, self.t.k(ex.ty).clone()) {
            (Val::S(o), Tk::Float(_)) => {
                let o = self.cast(ex.ty, F64, o, pos)?;
                let o = self.snap(o);
                c.push(T::F64, o);
            }
            (Val::S(o), Tk::Int(b, s)) => {
                let to = if b == 64 { ex.ty } else if s { I32 } else { U32 };
                let o = self.cast(ex.ty, to, o, pos)?;
                let o = self.snap(o);
                c.push(self.t.scalar(to).unwrap(), o);
            }
            (Val::S(o), Tk::Bool) => {
                let o = self.cast(BOOL, I32, o, pos)?;
                let o = self.snap(o);
                c.push(T::I32, o);
            }
            (Val::S(o), Tk::Ptr) => {
                let o = self.snap(o);
                c.push(T::I64, o);
            }
            (Val::M(..), Tk::Str) => {
                let root = self.root(&a.e);
                self.lock(root, false);
                let at = self.hold(ex);
                let z = self.slot(STR);
                let f = self.std_fn("__c_str");
                let (x, y) = (self.lea(z), self.lea(at));
                self.ins(I::Call(None, f, vec![x, y]));
                self.guard(z, STR);
                let o = self.load(T::I64, z);
                c.push(T::I64, o);
            }
            _ => return err_help(pos, format!("{} cannot be one of the arguments for `...`", self.t.name(ex.ty)), "numbers, bools, strings and `ptr` can; for others pass `address(x)`"),
        }
        Ok(())
    }
}
