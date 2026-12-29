//! Release builds: `for c in chars(text)` goes from character to character, without making
//! the list first. The same for the pieces that `words`, `lines` and `split` give.
use super::*;
use crate::ast::Block;

/// What a loop goes over: the library's file, its function for a single step, and the texts.
pub(super) struct Steps<'a> {
    file: u32,
    step: Sym,
    texts: &'a [Arg],
}
impl Lower {
    /// If `list` is a call of one of the four, and `body` leaves its texts alone.
    pub(super) fn steps<'a>(&mut self, list: &'a Expr, body: &Block) -> Option<Steps<'a>> {
        let ExprK::Call(f, texts) = &list.k else { return None };
        let ExprK::Name(n, targs) = &f.k else { return None };
        if !self.m.optimized || !targs.is_empty() || self.find(*n).is_some() {
            return None;
        }
        let step = sym(match (n.str(), texts.len()) {
            ("chars", 1) => "__char_at",
            ("words", 1) => "__word_at",
            ("lines", 1) => "__line_at",
            ("split", 2) => "__part_at",
            _ => return None,
        });
        let Ok(Some(Def::Fn(d))) = self.t.lookup(self.fb.file, *n, f.pos) else { return None };
        let file = self.t.fns[d as usize].1;
        if !self.is_std[file as usize] || !self.t.scopes[file as usize].contains_key(&step) {
            return None;
        }
        for a in texts {
            // The list would not mind if a text changes or is given away meanwhile.
            let root = self.root(&a.e).map(|r| self.fb.vars[r.0].name);
            if a.mutable || self.peek(&a.e) != Some(STR) || root.is_some_and(|r| format!("{body:?}").contains(&format!("{r:?}"))) {
                return None;
            }
        }
        Some(Steps { file, step, texts })
    }
    pub(super) fn over_steps(&mut self, label: Option<Sym>, idx: Option<Sym>, var: Sym, over: Steps, body: &Block) -> Res<()> {
        self.push_scope();
        let locks = self.fb.locks.len();
        let mut texts = vec![];
        for Arg { e, .. } in over.texts {
            let p = if let ExprK::Slice(b, ..) = &e.k {
                let ex = self.eval(e, None, None)?;
                Place { ty: ex.ty, loc: Loc::M(self.hold(ex)), root: self.root(b) }
            } else {
                self.place(e, false)?
            };
            self.lock(p.root, false);
            let Loc::M(a) = p.loc else { return err(e.pos, "expected a text here") };
            texts.push((a, self.lea(a)));
        }
        let (a, whole) = texts[0];
        let Some(Def::Fn(d)) = self.t.scopes[over.file as usize].get(&over.step).copied() else { return Ok(()) };
        let step = self.instance(d, vec![], [vec![STR, I64], vec![STR; texts.len() - 1]].concat())?;
        let answer = self.slot(self.sigs[step as usize].ret);
        let data = self.load(T::I64, a);
        let data = self.reg(T::I64, data);
        let (at, count) = (self.v(T::I64), self.v(T::I64));
        self.fb.changing.extend([at, count]);
        self.ins(I::Mov(at, O::C(0)));
        self.ins(I::Mov(count, O::C(-1)));
        let ask = |s: &mut Self| {
            let to = s.lea(answer);
            let args = [to, whole, O::V(at)].into_iter().chain(texts[1..].iter().map(|t| t.1)).collect();
            s.ins(I::Call(None, step, args));
        };
        let inner = |s: &mut Self, ty: Ty, loc: Loc| {
            s.ins(I::Bin(Op::Add, count, O::V(count), O::C(1)));
            s.push_scope();
            if let Some(i) = idx {
                s.declare(i, I64, Loc::V(count), false, true);
            }
            s.declare(var, ty, loc, false, ty == I64);
            s.block_ex(body, None, None, true)?;
            s.pop_scope();
            Ok(())
        };
        if over.step.str() == "__char_at" {
            let n = self.load(T::I64, a.plus(8));
            let size = self.v(T::I64);
            self.fb.changing.insert(size);
            self.count_loop(label, at, T::I64, n, Cc::Slt, Some((O::V(size), false, false)), |s| {
                let c = s.v(T::I64);
                s.fb.changing.insert(c);
                let from = s.offset(Addr::v(data), O::V(at), 1);
                let first = s.load(T::I8, from);
                let first = s.reg(T::I8, first);
                s.ins(I::Cast(c, first, false));
                s.ins(I::Mov(size, O::C(1)));
                let long = s.cmp(Cc::Uge, T::I64, O::V(c), O::C(0x80));
                s.when(long, |s| {
                    ask(s);
                    let (v, n) = (s.load(T::I64, answer), s.load(T::I64, answer.plus(8)));
                    s.ins(I::Mov(c, v));
                    s.ins(I::Mov(size, n));
                    Ok(())
                })?;
                inner(s, I64, Loc::V(c))
            })?;
        } else {
            let (test, go, end) = (self.block(), self.block(), self.block());
            self.term(Term::Jmp(test));
            self.fb.depth += 1;
            self.switch(test);
            ask(self);
            let from = self.load(T::I64, answer);
            let from = self.reg(T::I64, from);
            let some = self.cmp(Cc::Sge, T::I64, O::V(from), O::C(0));
            self.term(Term::Br(some, go, end));
            self.switch(go);
            // Room 0 says that the piece is only lent.
            let piece = self.slot(STR);
            let (to, next) = (self.load(T::I64, answer.plus(8)), self.load(T::I64, answer.plus(16)));
            let start = self.bin(Op::Add, T::I64, O::V(data), O::V(from));
            let n = self.bin(Op::Sub, T::I64, to, O::V(from));
            self.ins(I::Store(T::I64, piece, start));
            self.ins(I::Store(T::I64, piece.plus(8), n));
            self.ins(I::Store(T::I64, piece.plus(16), O::C(0)));
            self.ins(I::Mov(at, next));
            self.looped(label, end, test, |s| inner(s, STR, Loc::M(piece)))?;
            self.fb.depth -= 1;
            self.switch(end);
        }
        self.fb.locks.truncate(locks);
        self.pop_scope();
        Ok(())
    }
}
