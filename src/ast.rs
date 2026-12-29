//! Syntax tree, source positions, interned names, and the shared error type.
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Pos {
    pub file: u32,
    pub line: u32,
    pub col: u32,
}

#[derive(Debug)]
pub struct Error {
    pub pos: Pos,
    pub msg: String,
    pub help: Option<String>,
}
pub type Res<T> = Result<T, Error>;

pub fn err<T>(pos: Pos, msg: impl Into<String>) -> Res<T> {
    Err(Error { pos, msg: msg.into(), help: None })
}
pub fn err_help<T>(pos: Pos, msg: impl Into<String>, help: impl Into<String>) -> Res<T> {
    Err(Error { pos, msg: msg.into(), help: Some(help.into()) })
}

/// An interned name: comparing two is comparing two integers.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Sym(pub u32);

#[derive(Default)]
struct Interner {
    map: HashMap<&'static str, u32>,
    names: Vec<&'static str>,
}
thread_local!(static NAMES: RefCell<Interner> = RefCell::default());

pub fn sym(s: &str) -> Sym {
    NAMES.with(|n| {
        let mut n = n.borrow_mut();
        if let Some(&i) = n.map.get(s) {
            return Sym(i);
        }
        let s: &'static str = Box::leak(s.to_string().into_boxed_str());
        let i = n.names.len() as u32;
        n.names.push(s);
        n.map.insert(s, i);
        Sym(i)
    })
}
impl Sym {
    pub fn str(self) -> &'static str {
        NAMES.with(|n| n.borrow().names[self.0 as usize])
    }
}
impl std::fmt::Display for Sym {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.str())
    }
}

#[derive(Clone, Debug)]
pub struct TyE {
    pub pos: Pos,
    pub k: TyK,
}
#[derive(Clone, Debug)]
pub enum TyK {
    Name(Sym, Vec<TyE>),
    List(Box<TyE>),
    Soa(Box<TyE>),
    Array(Box<TyE>, Box<Expr>),
    /// The flag marks `par fn`, which may run on several threads at once.
    Fn(Vec<(Mode, TyE)>, Box<TyE>, bool),
    Tuple(Vec<TyE>),
    Unit,
    /// `box T`: a T in memory of its own.
    Boxed(Box<TyE>),
    /// `any I`: a value of any type that has the interface I.
    Any(Sym),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add, Sub, Mul, Div, Rem, BitAnd, BitOr, BitXor, Shl, Shr,
    Eq, Ne, Lt, Le, Gt, Ge, And, Or,
}
impl BinOp {
    /// Gives true or false, whatever it is given.
    pub fn is_cmp(self) -> bool {
        use BinOp::*;
        matches!(self, Eq | Ne | Lt | Le | Gt | Ge | And | Or)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub pos: Pos,
    pub k: ExprK,
    /// Made of numbers alone, which take whatever type is wanted. Kept because a long sum
    /// asks at every one of its levels.
    pub untyped: bool,
}
impl Expr {
    pub fn new(pos: Pos, k: ExprK) -> Expr {
        let untyped = match &k {
            ExprK::Int(_) | ExprK::Float(_) => true,
            ExprK::Un(UnOp::Neg, e) => e.untyped,
            ExprK::Bin(o, a, b) => !o.is_cmp() && a.untyped && b.untyped,
            _ => false,
        };
        Expr { pos, k, untyped }
    }
}
#[derive(Clone, Debug)]
pub enum Part {
    Lit(Vec<u8>),
    Expr(Expr, Spec),
}
/// How to print a value in a string: what follows the `:` in `{x:>8.2}`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spec {
    /// Fill up to this many characters.
    pub width: u32,
    /// Digits after the point.
    pub places: Option<u32>,
    /// Put the space after the value; by default only numbers have it before.
    pub left: Option<bool>,
    pub zeros: bool,
    /// Bits per digit: 4 for hexadecimal, 1 for binary, 0 for ordinary numbers.
    pub bits: u32,
}
#[derive(Clone, Debug)]
pub struct Arg {
    pub mutable: bool,
    pub e: Expr,
}
#[derive(Clone, Debug)]
pub enum ExprK {
    Unit,
    Int(u64),
    Char(u8),
    Float(f64),
    Bool(bool),
    Str(Vec<u8>),
    Interp(Vec<Part>),
    Name(Sym, Vec<TyE>),
    List(Vec<Expr>),
    Repeat(Box<Expr>, Box<Expr>),
    Struct(Sym, Vec<TyE>, Vec<(Pos, Sym, Expr)>),
    Field(Box<Expr>, Sym),
    Index(Box<Expr>, Box<Expr>),
    Slice(Box<Expr>, Option<Box<Expr>>, Option<Box<Expr>>),
    Call(Box<Expr>, Vec<Arg>),
    Un(UnOp, Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Cast(Box<Expr>, TyE),
    If(Box<Expr>, Block, Option<Box<Expr>>),
    /// The flag marks `match mut`.
    Match(Box<Expr>, bool, Vec<Arm>),
    /// `value is pattern`, or with the flag `mut value is pattern`
    Is(Box<Expr>, bool, Box<Pat>),
    /// The `x.f::<T>` of a call.
    Dot(Box<Expr>, Sym, Vec<TyE>),
    Block(Block),
    Try(Box<Expr>),
    Move(Box<Expr>),
    Tuple(Vec<Expr>),
    Closure(std::rc::Rc<Closure>),
    Boxed(Box<Expr>),
    /// `asm("code", rax = x) -> (rax, rdx)`
    Asm(std::rc::Rc<Asm>),
}
#[derive(Clone, Debug)]
pub struct Asm {
    pub code: String,
    pub ins: Vec<(Sym, Expr)>,
    pub outs: Vec<Sym>,
}
/// `fn(a, b) { ... }` used as a value.
#[derive(Clone, Debug)]
pub struct Closure {
    pub params: Vec<(Pos, Sym, Mode, Option<TyE>)>,
    pub ret: Option<TyE>,
    pub body: Block,
}
impl ExprK {
    pub fn is_null(&self) -> bool {
        matches!(self, ExprK::Name(n, _) if n.str() == "null")
    }
}
#[derive(Clone, Debug)]
pub struct Arm {
    pub pos: Pos,
    pub pat: Pat,
    pub cond: Option<Expr>,
    pub body: Expr,
}
#[derive(Clone, Debug)]
pub struct Pat {
    pub pos: Pos,
    pub k: PatK,
}
#[derive(Clone, Debug)]
pub enum PatK {
    Wild,
    /// A variant without values, or else a name for the value.
    Name(Sym),
    Variant(Option<Sym>, Sym, Vec<Pat>),
    Tuple(Vec<Pat>),
    Lit(Expr),
    /// `a..b`, or with the flag `a..=b`
    Range(Expr, Expr, bool),
    Or(Vec<Pat>),
}
#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub end: Pos,
    /// `unsafe { ... }`
    pub raw: bool,
}
#[derive(Clone, Debug)]
pub struct Stmt {
    pub pos: Pos,
    pub k: StmtK,
}
#[derive(Clone, Debug)]
pub enum StmtK {
    Let { name: Sym, ty: Option<TyE>, init: Expr, mutable: bool },
    /// `let (a, _, c) = value`, `let Some(x) = value else { ... }`
    LetPat { pat: Pat, init: Expr, mutable: bool, other: Option<Block> },
    Assign(Option<BinOp>, Expr, Expr),
    Expr(Expr),
    While(Expr, Block),
    /// `by` holds whether the loop counts down, and the size of a step.
    ForRange { var: Sym, from: Expr, to: Expr, incl: bool, by: Option<(bool, Expr)>, body: Block },
    ForIn { idx: Option<Sym>, var: Sym, mutable: bool, list: Expr, body: Block },
    Return(Option<Expr>),
    /// With the name of the loop to leave or go on with.
    Break(Option<Sym>),
    Continue(Option<Sym>),
    /// `name: for ...`
    Label(Sym, Box<Stmt>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Read,
    Mut,
    Move,
}
#[derive(Clone, Debug)]
pub struct Param {
    pub pos: Pos,
    pub name: Sym,
    pub mode: Mode,
    pub ty: TyE,
}
#[derive(Clone, Debug)]
pub struct FnDecl {
    pub pos: Pos,
    pub name: Sym,
    pub generics: Vec<Sym>,
    pub bounds: Vec<Bound>,
    pub params: Vec<Param>,
    pub ret: TyE,
    pub body: Option<Block>,
    /// For library functions, in place of `body`.
    pub later: Option<crate::lex::Later>,
    /// A C function that takes any further arguments: `...`
    pub open: bool,
    /// `export fn`: C can call it when this is built as a library.
    pub export: bool,
}
/// `T: Interface`
#[derive(Clone, Copy, Debug)]
pub struct Bound {
    pub pos: Pos,
    pub ty: Sym,
    pub iface: Sym,
}
/// Functions a type can have. In them `Self` is the first type parameter.
/// Functions named after an operator ask for that operator.
#[derive(Clone, Debug)]
pub struct IfaceDecl {
    pub pos: Pos,
    pub name: Sym,
    pub fns: Vec<FnDecl>,
}
/// `impl Interface for Type { ... }`. Each function also has these generics.
#[derive(Clone, Debug)]
pub struct ImplDecl {
    pub pos: Pos,
    pub iface: Sym,
    pub generics: Vec<Sym>,
    pub bounds: Vec<Bound>,
    pub ty: TyE,
    pub fns: Vec<FnDecl>,
}
#[derive(Clone, Debug)]
pub struct StructDecl {
    pub pos: Pos,
    pub name: Sym,
    pub generics: Vec<Sym>,
    pub fields: Vec<(Sym, TyE)>,
    /// Functions that run when a value is freed, and instead of a plain copy.
    pub drop: Option<Sym>,
    pub copy: Option<Sym>,
    /// All fields share the same memory.
    pub union: bool,
}
#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub pos: Pos,
    pub name: Sym,
    pub generics: Vec<Sym>,
    pub variants: Vec<(Sym, Vec<TyE>)>,
}
#[derive(Clone, Debug)]
pub struct ConstDecl {
    pub pos: Pos,
    pub name: Sym,
    pub ty: TyE,
    pub init: Expr,
}
#[derive(Default)]
pub struct File {
    pub imports: Vec<(Pos, String)>,
    pub fns: Vec<FnDecl>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
    pub consts: Vec<ConstDecl>,
    pub externs: Vec<(String, Vec<FnDecl>)>,
    /// Position, name, what to run, and whether it is a benchmark.
    pub tests: Vec<(Pos, String, Block, bool)>,
    pub ifaces: Vec<IfaceDecl>,
    pub impls: Vec<ImplDecl>,
    /// Operators for the program's own types, named after the operator.
    pub ops: Vec<FnDecl>,
}
