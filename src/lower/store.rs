//! Release builds: `if x < d[i] { d[i] = x }` stores `d[i]` in any case, old or new.
//!
//! Whoever may change an item may also write back what is there, but LLVM cannot know that.
//! With a store that depends on a condition it needs a jump, which the CPU guesses wrong, or
//! the instruction for writing some lanes of a vector, which is slow on many CPUs.
use super::*;
use crate::ast::Block;

impl Lower {
    /// The assignment in the only branch of an `if` whose condition has just read the same
    /// item, turned into one that always runs.
    pub(super) fn store_anyway(&mut self, cond: &Expr, then: &Block) -> Option<(Pos, Expr, Expr)> {
        let ExprK::Bin(BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne, a, b) = &cond.k else { return None };
        let ([Stmt { pos, k: StmtK::Assign(None, to, new) }], None, false) = (&then.stmts[..], &then.tail, then.raw) else { return None };
        if !self.m.optimized || self.fb.loops.is_empty() || !matches!(to.k, ExprK::Index(..)) || !(same_code(a, to) || same_code(b, to)) {
            return None;
        }
        let ty = self.simple(to)??;
        self.simple(a)?;
        self.simple(b)?;
        if self.simple(new)?.is_some_and(|t| t != ty) {
            return None;
        }
        let tail = |e: &Expr| Block { stmts: vec![], tail: Some(Box::new(e.clone())), end: e.pos, raw: false };
        let old = Expr::new(to.pos, ExprK::Block(tail(to)));
        Some((*pos, to.clone(), Expr::new(cond.pos, ExprK::If(Box::new(cond.clone()), tail(new), Some(Box::new(old))))))
    }
    /// Whether the answers of both can be worked out at once, which spares the CPU a guess:
    /// `c == ' ' || c == '\n'` as a value.
    pub(super) fn both_quick(&mut self, a: &Expr, b: &Expr) -> bool {
        self.m.optimized && (!self.fb.loops.is_empty() || self.fb.closure) && self.quick(a) && self.quick(b)
    }
    fn quick(&mut self, e: &Expr) -> bool {
        match &e.k {
            ExprK::Name(..) => self.is_place(e) && self.peek(e) == Some(BOOL),
            ExprK::Un(UnOp::Not, x) => self.quick(x),
            ExprK::Bin(BinOp::And | BinOp::Or, a, b) => self.quick(a) && self.quick(b),
            ExprK::Bin(BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne, a, b) => {
                // Comparing two of these and nothing that has to be loaded after a check.
                // A field is always there, and close to the others that are looked at.
                fn in_hand(e: &Expr) -> bool {
                    match &e.k {
                        ExprK::Field(b, _) => matches!(b.k, ExprK::Name(..)),
                        k => matches!(k, ExprK::Name(..) | ExprK::Int(_) | ExprK::Char(_) | ExprK::Float(_)),
                    }
                }
                let (x, y) = (self.simple(a), self.simple(b));
                in_hand(a) && in_hand(b) && x.is_some() && y.is_some() && (x == y || x == Some(None) || y == Some(None))
            }
            _ => false,
        }
    }
    /// The type of a number whose calculation changes nothing and takes next to no time.
    /// For numbers written out, the inner option is None.
    fn simple(&mut self, e: &Expr) -> Option<Option<Ty>> {
        let ty = match &e.k {
            ExprK::Int(_) | ExprK::Char(_) | ExprK::Float(_) => return Some(None),
            ExprK::Name(..) if self.is_place(e) => self.peek(e)?,
            ExprK::Field(b, _) if self.path_only(b) => self.peek(e)?,
            ExprK::Index(b, i) if self.path_only(b) => {
                self.simple(i)?;
                self.peek(e)?
            }
            ExprK::Bin(BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor, a, b) => {
                let (a, b) = (self.simple(a)?, self.simple(b)?);
                if a.is_some() && b.is_some() && a != b {
                    return None;
                }
                return Some(a.or(b));
            }
            ExprK::Cast(x, t) => {
                self.simple(x)?;
                self.ty(t).ok()?
            }
            _ => return None,
        };
        matches!(self.t.k(ty), Tk::Int(..) | Tk::Float(_)).then_some(Some(ty))
    }
    /// A variable, or a part of one that is found without any calls.
    fn path_only(&mut self, e: &Expr) -> bool {
        match &e.k {
            ExprK::Name(..) => self.is_place(e),
            ExprK::Field(b, _) => self.path_only(b),
            ExprK::Index(b, i) => self.path_only(b) && self.simple(i).is_some(),
            _ => false,
        }
    }
}
/// Whether two pieces of code, as `simple` allows them, say the same.
fn same_code(a: &Expr, b: &Expr) -> bool {
    match (&a.k, &b.k) {
        (ExprK::Int(a), ExprK::Int(b)) => a == b,
        (ExprK::Name(a, _), ExprK::Name(b, _)) => a == b,
        (ExprK::Field(a, f), ExprK::Field(b, g)) => f == g && same_code(a, b),
        (ExprK::Index(a, i), ExprK::Index(b, j)) => same_code(a, b) && same_code(i, j),
        (ExprK::Bin(p, a, b), ExprK::Bin(q, c, d)) => p == q && same_code(a, c) && same_code(b, d),
        _ => false,
    }
}
