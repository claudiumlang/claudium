//! Tokens to syntax tree. Stops at the first syntax error in a file.
use crate::ast::*;
use crate::lex::{lex, StrPart, Tok, K};

struct Parser {
    t: Vec<Tok>,
    i: usize,
    /// Inside () or []: line breaks do not end the expression.
    nest: u32,
    /// In `if`/`while`/`for`/`match` heads `Name {` starts the body, not a struct.
    no_struct: bool,
    depth: u32,
    /// How many times `else if` in a row.
    chain: u32,
    /// What `Self` stands for, inside `interface` and `impl`.
    this: Option<TyE>,
}

/// `library`: leave the bodies of functions for `body`.
pub fn parse(src: &str, file: u32, library: bool) -> Res<File> {
    Parser::new(lex(src, file, library)?).file()
}
pub fn body(at: crate::lex::Later, src: &str, file: u32) -> Res<Block> {
    Parser::new(at.lex(src, file)?).block()
}

fn describe(k: &K) -> String {
    match k {
        K::Ident(s) => format!("`{s}`"),
        K::Int(_) | K::Float(_) => "a number".into(),
        K::Str(_) => "a string".into(),
        K::Char(_) => "a character".into(),
        K::Eof => "the end of the file".into(),
        K::LParen => "`(`".into(),
        K::RParen => "`)`".into(),
        K::LBrace => "`{`".into(),
        K::RBrace => "`}`".into(),
        K::LBracket => "`[`".into(),
        K::RBracket => "`]`".into(),
        K::Comma => "`,`".into(),
        K::Colon => "`:`".into(),
        K::ColonColon => "`::`".into(),
        K::Semi => "`;`".into(),
        K::Dot => "`.`".into(),
        K::DotDot => "`..`".into(),
        K::DotDotEq => "`..=`".into(),
        K::Arrow => "`->`".into(),
        K::FatArrow => "`=>`".into(),
        K::Question => "`?`".into(),
        K::Assign => "`=`".into(),
        K::Bang => "`!`".into(),
        K::Op(o) => format!("`{}`", op_str(*o)),
        K::OpAssign(o) => format!("`{}=`", op_str(*o)),
        k => format!("`{}`", format!("{k:?}").to_lowercase()),
    }
}
pub fn op_str(o: BinOp) -> &'static str {
    use BinOp::*;
    match o {
        Add => "+", Sub => "-", Mul => "*", Div => "/", Rem => "%",
        BitAnd => "&", BitOr => "|", BitXor => "^", Shl => "<<", Shr => ">>",
        Eq => "==", Ne => "!=", Lt => "<", Le => "<=", Gt => ">", Ge => ">=",
        And => "&&", Or => "||",
    }
}
fn prec(o: BinOp) -> u8 {
    use BinOp::*;
    match o {
        Or => 1,
        And => 2,
        Eq | Ne | Lt | Le | Gt | Ge => 3,
        BitOr => 4,
        BitXor => 5,
        BitAnd => 6,
        Shl | Shr => 7,
        Add | Sub => 8,
        Mul | Div | Rem => 9,
    }
}

impl Parser {
    fn new(t: Vec<Tok>) -> Parser {
        Parser { t, i: 0, nest: 0, no_struct: false, depth: 0, chain: 0, this: None }
    }
    fn k(&self) -> &K {
        &self.t[self.i].k
    }
    fn pos(&self) -> Pos {
        self.t[self.i].pos
    }
    fn nl(&self) -> bool {
        self.t[self.i].nl && self.nest == 0
    }
    fn bump(&mut self) -> K {
        let k = self.t[self.i].k.clone();
        if self.i + 1 < self.t.len() {
            self.i += 1;
        }
        k
    }
    fn eat(&mut self, k: K) -> bool {
        if *self.k() == k {
            self.bump();
            return true;
        }
        false
    }
    fn want(&mut self, k: K, ctx: &str) -> Res<()> {
        if self.eat(k.clone()) {
            return Ok(());
        }
        err(self.pos(), format!("expected {} {ctx}, found {}", describe(&k), describe(self.k())))
    }
    fn ident(&mut self, what: &str) -> Res<Sym> {
        if let K::Ident(s) = *self.k() {
            self.bump();
            return Ok(s);
        }
        err(self.pos(), format!("expected {what}, found {}", describe(self.k())))
    }
    fn plain_str(&mut self, what: &str) -> Res<String> {
        let pos = self.pos();
        if let K::Str(parts) = self.k() {
            if let [StrPart::Lit(b)] = &parts[..] {
                let s = String::from_utf8_lossy(b).into_owned();
                self.bump();
                return Ok(s);
            }
        }
        err(pos, format!("expected {what} in quotes"))
    }
    fn deeper(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > 200 {
            return err(self.pos(), "code is nested too deeply");
        }
        Ok(())
    }

    fn file(&mut self) -> Res<File> {
        let mut f = File::default();
        loop {
            let pos = self.pos();
            match self.k() {
                K::Eof => return Ok(f),
                K::Semi => {
                    self.bump();
                }
                K::Import => {
                    self.bump();
                    f.imports.push((pos, self.plain_str("a file name")?));
                }
                K::Fn => {
                    let d = self.func(true)?;
                    let op = !d.name.str().starts_with(|c: char| c == '_' || c.is_ascii_alphabetic());
                    if op { f.ops.push(d) } else { f.fns.push(d) }
                }
                K::Ident(n) if n.str() == "export" && *self.ahead(1) == K::Fn => {
                    self.bump();
                    f.fns.push(FnDecl { export: true, ..self.func(true)? });
                }
                K::Ident(n) if n.str() == "interface" => f.ifaces.push(self.interface()?),
                K::Ident(n) if n.str() == "impl" => f.impls.push(self.implement()?),
                K::Struct | K::Ident(_) if *self.k() == K::Struct || matches!(self.k(), K::Ident(n) if n.str() == "union") => {
                    let union = self.bump() != K::Struct;
                    let name = self.ident("a struct name")?;
                    let generics = self.plain_generics()?;
                    self.want(K::LBrace, "after the struct name")?;
                    let mut fields: Vec<(Sym, TyE)> = vec![];
                    let (mut drop, mut copy) = (None, None);
                    while !self.eat(K::RBrace) {
                        let p = self.pos();
                        let n = self.ident("a field name")?;
                        if let (K::Ident(f), "drop" | "copy") = (self.k().clone(), n.str()) {
                            self.bump();
                            let to = if n.str() == "drop" { &mut drop } else { &mut copy };
                            if to.replace(f).is_some() {
                                return err(p, format!("`{n}` is given twice"));
                            }
                            self.sep(K::RBrace, "between fields")?;
                            continue;
                        }
                        if fields.iter().any(|x| x.0 == n) {
                            return err(p, format!("field `{n}` is declared twice"));
                        }
                        self.want(K::Colon, "after the field name")?;
                        fields.push((n, self.ty()?));
                        self.sep(K::RBrace, "between fields")?;
                    }
                    if copy.is_some() && drop.is_none() {
                        return err_help(pos, "`copy` only makes sense together with `drop`", "without a clean-up function, copying each field is right");
                    }
                    if union && (fields.is_empty() || drop.is_some()) {
                        return err(pos, "a union needs fields, and cannot have a clean-up function");
                    }
                    f.structs.push(StructDecl { pos, name, generics, fields, drop, copy, union });
                }
                K::Enum => {
                    self.bump();
                    let name = self.ident("an enum name")?;
                    let generics = self.plain_generics()?;
                    self.want(K::LBrace, "after the enum name")?;
                    let mut variants: Vec<(Sym, Vec<TyE>)> = vec![];
                    while !self.eat(K::RBrace) {
                        let p = self.pos();
                        let n = self.ident("a variant name")?;
                        if variants.iter().any(|x| x.0 == n) {
                            return err(p, format!("variant `{n}` is declared twice"));
                        }
                        let mut tys = vec![];
                        if self.eat(K::LParen) {
                            while !self.eat(K::RParen) {
                                tys.push(self.ty()?);
                                self.sep(K::RParen, "between types")?;
                            }
                        }
                        variants.push((n, tys));
                        self.sep(K::RBrace, "between variants")?;
                    }
                    if variants.is_empty() {
                        return err(pos, "an enum needs at least one variant");
                    }
                    f.enums.push(EnumDecl { pos, name, generics, variants });
                }
                K::Const => {
                    self.bump();
                    let name = self.ident("a constant name")?;
                    self.want(K::Colon, "and a type after the constant name")?;
                    let ty = self.ty()?;
                    self.want(K::Assign, "after the constant's type")?;
                    f.consts.push(ConstDecl { pos, name, ty, init: self.expr()? });
                }
                K::Extern => {
                    self.bump();
                    let lib = self.plain_str("a library name")?;
                    self.want(K::LBrace, "after the library name")?;
                    let mut fns = vec![];
                    while !self.eat(K::RBrace) {
                        fns.push(self.func(false)?);
                    }
                    f.externs.push((lib, fns));
                }
                k if *k == K::Test || matches!((&k, self.ahead(1)), (K::Ident(n), K::Str(_)) if n.str() == "bench") => {
                    let bench = *k != K::Test;
                    self.bump();
                    let name = self.plain_str("a test name")?;
                    let b = self.block()?;
                    f.tests.push((pos, name, b, bench));
                }
                k => {
                    let m = format!("expected fn, struct, union, enum, const, import, interface, impl, extern, test or bench, found {}", describe(k));
                    return err_help(pos, m, "statements must be inside a function");
                }
            }
        }
    }

    /// After an item in a list: a comma, a line break, or the closing token.
    fn sep(&mut self, close: K, ctx: &str) -> Res<()> {
        if self.eat(K::Comma) || *self.k() == close || (self.t[self.i].nl && close == K::RBrace) {
            return Ok(());
        }
        err(self.pos(), format!("expected `,` {ctx}, found {}", describe(self.k())))
    }
    fn plain_generics(&mut self) -> Res<Vec<Sym>> {
        let (g, bounds) = self.generics()?;
        match bounds.first() {
            Some(b) => err_help(b.pos, "types do not ask for interfaces, functions do", "write it on the functions that need it"),
            None => Ok(g),
        }
    }
    /// `<T, U: Interface + Interface>`
    fn generics(&mut self) -> Res<(Vec<Sym>, Vec<Bound>)> {
        let mut g = vec![];
        let mut bounds = vec![];
        if self.eat(K::Op(BinOp::Lt)) {
            loop {
                let pos = self.pos();
                let ty = self.ident("a type parameter")?;
                if g.contains(&ty) {
                    return err(pos, format!("type parameter `{ty}` is declared twice"));
                }
                g.push(ty);
                if self.eat(K::Colon) {
                    loop {
                        bounds.push(Bound { pos: self.pos(), ty, iface: self.ident("the name of an interface")? });
                        if !self.eat(K::Op(BinOp::Add)) {
                            break;
                        }
                    }
                }
                if !self.eat(K::Comma) {
                    break;
                }
            }
            self.want(K::Op(BinOp::Gt), "after the type parameters")?;
        }
        Ok((g, bounds))
    }
    fn interface(&mut self) -> Res<IfaceDecl> {
        self.bump();
        let pos = self.pos();
        let name = self.ident("the name of the interface")?;
        self.want(K::LBrace, "after the name of the interface")?;
        let me = sym("Self");
        self.this = Some(TyE { pos, k: TyK::Name(me, vec![]) });
        let mut fns: Vec<FnDecl> = vec![];
        while !self.eat(K::RBrace) {
            let mut d = self.func_head()?;
            if fns.iter().any(|x| x.name == d.name && x.params.len() == d.params.len()) {
                return err(d.pos, format!("`{}` is declared twice", d.name));
            }
            d.generics.insert(0, me);
            // What it does for types that do not say otherwise.
            if *self.k() == K::LBrace {
                d.body = Some(self.block()?);
            }
            fns.push(d);
        }
        self.this = None;
        Ok(IfaceDecl { pos, name, fns })
    }
    fn implement(&mut self) -> Res<ImplDecl> {
        self.bump();
        let (generics, bounds) = self.generics()?;
        let pos = self.pos();
        let iface = self.ident("the name of an interface")?;
        self.want(K::For, "and a type after the name of the interface")?;
        let ty = self.ty()?;
        self.this = Some(ty.clone());
        self.want(K::LBrace, "after the type")?;
        let mut fns: Vec<FnDecl> = vec![];
        while !self.eat(K::RBrace) {
            let mut d = self.func(true)?;
            if fns.iter().any(|x| x.name == d.name) {
                return err(d.pos, format!("`{}` is declared twice", d.name));
            }
            if let Some(g) = d.generics.iter().find(|g| generics.contains(g)) {
                return err(d.pos, format!("type parameter `{g}` is declared twice"));
            }
            d.generics.splice(0..0, generics.iter().copied());
            d.bounds.splice(0..0, bounds.iter().copied());
            fns.push(d);
        }
        self.this = None;
        Ok(ImplDecl { pos, iface, generics, bounds, ty, fns })
    }
    fn mode(&mut self) -> Mode {
        if self.eat(K::Mut) {
            Mode::Mut
        } else if self.eat(K::Move) {
            Mode::Move
        } else {
            Mode::Read
        }
    }
    /// `fn(a, mut b: T) -> R { ... }` as a value.
    fn closure(&mut self) -> Res<ExprK> {
        self.bump();
        if let K::Ident(n) = self.k() {
            let help = format!("write `let {n} = fn(...) {{ ... }}`, or move it out of this function");
            return err_help(self.pos(), "a named function cannot be declared inside another", help);
        }
        self.want(K::LParen, "after `fn`")?;
        let nest = std::mem::replace(&mut self.nest, 1);
        let mut params: Vec<(Pos, Sym, Mode, Option<TyE>)> = vec![];
        while !self.eat(K::RParen) {
            let mode = self.mode();
            let pos = self.pos();
            let name = self.ident("a parameter name")?;
            if name.str() != "_" && params.iter().any(|p| p.1 == name) {
                return err(pos, format!("parameter `{name}` is declared twice"));
            }
            let ty = if self.eat(K::Colon) { Some(self.ty()?) } else { None };
            params.push((pos, name, mode, ty));
            self.sep(K::RParen, "between parameters")?;
        }
        self.nest = nest;
        let ret = if self.eat(K::Arrow) { Some(self.ty()?) } else { None };
        Ok(ExprK::Closure(std::rc::Rc::new(Closure { params, ret, body: self.block()? })))
    }
    fn func(&mut self, body: bool) -> Res<FnDecl> {
        let mut d = self.func_head()?;
        if body && d.open {
            return err_help(d.pos, "only C functions can take `...`", "take a list instead");
        }
        if let K::Later(at) = *self.k() {
            self.bump();
            d.later = Some(at);
        } else if body {
            d.body = Some(self.block()?);
        }
        Ok(d)
    }
    fn func_head(&mut self) -> Res<FnDecl> {
        self.want(K::Fn, "here")?;
        let pos = self.pos();
        let name = match *self.k() {
            K::Op(o @ (BinOp::Ne | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::And | BinOp::Or)) => {
                let help = match o {
                    BinOp::Ne => "declare `==`, and `!=` works too",
                    BinOp::And | BinOp::Or => "these only work on bools",
                    _ => "declare `<`, and the others work too",
                };
                return err_help(pos, format!("`{}` cannot be declared", op_str(o)), help);
            }
            K::Op(o) => {
                self.bump();
                sym(op_str(o))
            }
            K::Bang => {
                self.bump();
                sym("!")
            }
            _ => self.ident("a function name")?,
        };
        let (generics, bounds) = self.generics()?;
        self.want(K::LParen, "after the function name")?;
        let mut params: Vec<Param> = vec![];
        let mut open = false;
        while !self.eat(K::RParen) {
            if self.eat(K::DotDot) {
                self.want(K::Dot, "for further arguments of any kind, as in `...`")?;
                self.want(K::RParen, "after `...`")?;
                open = true;
                break;
            }
            let mode = self.mode();
            let pos = self.pos();
            let name = self.ident("a parameter name")?;
            if params.iter().any(|p| p.name == name) {
                return err(pos, format!("parameter `{name}` is declared twice"));
            }
            if let (Some(t), "self", true) = (&self.this, name.str(), *self.k() != K::Colon) {
                params.push(Param { pos, name, mode, ty: TyE { pos, k: t.k.clone() } });
                self.sep(K::RParen, "between parameters")?;
                continue;
            }
            self.want(K::Colon, "and a type after the parameter name")?;
            params.push(Param { pos, name, mode, ty: self.ty()? });
            self.sep(K::RParen, "between parameters")?;
        }
        let ret = if self.eat(K::Arrow) { self.ty()? } else { TyE { pos, k: TyK::Unit } };
        Ok(FnDecl { pos, name, generics, bounds, params, ret, body: None, later: None, open, export: false })
    }

    fn ty(&mut self) -> Res<TyE> {
        self.deeper()?;
        let pos = self.pos();
        let mut par = false;
        if matches!(self.k(), K::Ident(n) if n.str() == "par") && self.t[(self.i + 1).min(self.t.len() - 1)].k == K::Fn {
            self.bump();
            par = true;
        }
        let next = self.ahead(1).clone();
        let k = match self.bump() {
            K::Ident(n) if n.str() == "box" && matches!(next, K::Ident(_) | K::LBracket | K::LParen | K::Fn | K::Soa) => TyK::Boxed(Box::new(self.ty()?)),
            K::Ident(n) if n.str() == "any" && matches!(next, K::Ident(_)) => TyK::Any(self.ident("the name of an interface")?),
            K::Ident(n) if n.str() == "Self" && self.this.is_some() => self.this.clone().unwrap().k,
            K::Ident(n) => {
                let args = if *self.k() == K::Op(BinOp::Lt) { self.ty_args()? } else { vec![] };
                TyK::Name(n, args)
            }
            K::Soa => {
                self.want(K::LBracket, "after `soa`")?;
                let t = self.ty()?;
                self.want(K::RBracket, "after the element type")?;
                TyK::Soa(Box::new(t))
            }
            K::LBracket => {
                let t = self.ty()?;
                if self.eat(K::Semi) {
                    let n = self.expr()?;
                    self.want(K::RBracket, "after the array length")?;
                    TyK::Array(Box::new(t), Box::new(n))
                } else {
                    self.want(K::RBracket, "after the element type")?;
                    TyK::List(Box::new(t))
                }
            }
            K::Fn => {
                self.want(K::LParen, "after `fn`")?;
                let mut a = vec![];
                while !self.eat(K::RParen) {
                    let mode = self.mode();
                    a.push((mode, self.ty()?));
                    self.sep(K::RParen, "between types")?;
                }
                let r = if self.eat(K::Arrow) { self.ty()? } else { TyE { pos, k: TyK::Unit } };
                TyK::Fn(a, Box::new(r), par)
            }
            K::LParen if *self.k() == K::RParen => {
                self.bump();
                TyK::Unit
            }
            K::LParen => {
                let mut a = vec![];
                while !self.eat(K::RParen) {
                    a.push(self.ty()?);
                    self.sep(K::RParen, "between types")?;
                }
                if a.len() == 1 {
                    self.depth -= 1;
                    return Ok(a.pop().unwrap());
                }
                TyK::Tuple(a)
            }
            k => return err(pos, format!("expected a type, found {}", describe(&k))),
        };
        self.depth -= 1;
        Ok(TyE { pos, k })
    }
    fn ty_args(&mut self) -> Res<Vec<TyE>> {
        self.want(K::Op(BinOp::Lt), "before type arguments")?;
        let mut a = vec![];
        loop {
            a.push(self.ty()?);
            if !self.eat(K::Comma) {
                break;
            }
        }
        if *self.k() == K::Op(BinOp::Shr) {
            self.t[self.i].k = K::Op(BinOp::Gt); // split `>>` closing two lists
            return Ok(a);
        }
        // `Option<i64>= None`, and two lists closing before the `=`.
        for (joined, left) in [(K::Op(BinOp::Ge), K::Assign), (K::OpAssign(BinOp::Shr), K::Op(BinOp::Ge))] {
            if *self.k() == joined {
                self.t[self.i].k = left;
                return Ok(a);
            }
        }
        self.want(K::Op(BinOp::Gt), "after type arguments")?;
        Ok(a)
    }

    fn block(&mut self) -> Res<Block> {
        self.deeper()?;
        let from = self.pos();
        self.want(K::LBrace, "to start a block")?;
        let (nest, ns) = (std::mem::take(&mut self.nest), std::mem::take(&mut self.no_struct));
        let mut stmts = vec![];
        loop {
            while self.eat(K::Semi) {}
            let end = self.pos();
            if self.eat(K::RBrace) {
                let tail = match stmts.last() {
                    Some(Stmt { k: StmtK::Expr(_), .. }) => match stmts.pop() {
                        Some(Stmt { k: StmtK::Expr(e), .. }) => Some(Box::new(e)),
                        _ => unreachable!(),
                    },
                    _ => None,
                };
                self.nest = nest;
                self.no_struct = ns;
                self.depth -= 1;
                return Ok(Block { stmts, tail, end, raw: false });
            }
            if *self.k() == K::Eof {
                return err(from, "block is missing its closing `}`");
            }
            stmts.push(self.stmt()?);
            if !self.t[self.i].nl && !matches!(self.k(), K::Semi | K::RBrace | K::Eof) {
                return err_help(self.pos(), format!("unexpected {} after a statement", describe(self.k())), "put each statement on its own line, or separate them with `;`");
            }
        }
    }

    /// Parses the head of `if`, `while`, `for` or `match`.
    fn head(&mut self) -> Res<Expr> {
        let ns = std::mem::replace(&mut self.no_struct, true);
        let e = self.expr();
        self.no_struct = ns;
        e
    }

    /// Whether the name `box` here makes a box, and is not a variable.
    fn boxes(&self) -> bool {
        !self.t[(self.i + 1).min(self.t.len() - 1)].nl
            && match self.ahead(1) {
                K::Ident(n) => !matches!(n.str(), "is" | "by"),
                K::Int(_) | K::Float(_) | K::Str(_) | K::Char(_) | K::True | K::False => true,
                _ => false,
            }
    }
    /// The token `n` places further on.
    fn ahead(&self, n: usize) -> &K {
        &self.t[(self.i + n).min(self.t.len() - 1)].k
    }
    /// Whether `a <` starts something like `Map<str, i64>(`, as other languages write it.
    /// Names of types start with a capital letter, and constants have no small ones.
    fn type_and_more(&self, a: &Expr) -> bool {
        let ExprK::Name(n, _) = &a.k else { return false };
        if !n.str().starts_with(|c: char| c.is_ascii_uppercase()) || !n.str().contains(|c: char| c.is_ascii_lowercase()) {
            return false;
        }
        let mut open = 0;
        for i in 0.. {
            match self.ahead(i) {
                K::Op(BinOp::Lt) => open += 1,
                K::Op(BinOp::Shr) => open -= 2,
                K::Op(BinOp::Gt) => open -= 1,
                K::Ident(_) | K::Comma | K::LBracket | K::RBracket => {}
                _ => return false,
            }
            if open <= 0 {
                return matches!(self.ahead(i + 1), K::LParen | K::LBrace | K::Dot | K::Colon);
            }
        }
        false
    }
    /// The loop named after `break` or `continue`.
    fn label(&mut self) -> Option<Sym> {
        match *self.k() {
            K::Ident(n) if !self.t[self.i].nl => {
                self.bump();
                Some(n)
            }
            _ => None,
        }
    }
    fn stmt(&mut self) -> Res<Stmt> {
        let pos = self.pos();
        let k = match self.k() {
            K::Let | K::Var => {
                let mutable = self.bump() == K::Var;
                let more = matches!(self.k(), K::Ident(_)) && matches!(self.ahead(1), K::LParen | K::Dot);
                if *self.k() == K::LParen || more {
                    let pat = self.one_pat()?;
                    self.want(K::Assign, "and a value")?;
                    let init = self.expr()?;
                    let other = if self.eat(K::Else) { Some(self.block()?) } else { None };
                    return Ok(Stmt { pos, k: StmtK::LetPat { pat, init, mutable, other } });
                }
                let npos = self.pos();
                let name = self.ident("a variable name")?;
                let ty = if self.eat(K::Colon) { Some(self.ty()?) } else { None };
                self.want(K::Assign, "and a starting value")?;
                let init = self.expr()?;
                if ty.is_none() && self.eat(K::Else) {
                    let pat = Pat { pos: npos, k: PatK::Name(name) };
                    return Ok(Stmt { pos, k: StmtK::LetPat { pat, init, mutable, other: Some(self.block()?) } });
                }
                StmtK::Let { name, ty, init, mutable }
            }
            K::While => {
                self.bump();
                let c = self.head()?;
                StmtK::While(c, self.block()?)
            }
            K::For => {
                self.bump();
                let mutable = self.eat(K::Mut);
                let mut var = self.ident("a loop variable")?;
                let mut idx = None;
                let mut m2 = false;
                if self.eat(K::Comma) {
                    if mutable {
                        return err(pos, "the position cannot be `mut`; write `for i, mut x in xs`");
                    }
                    m2 = self.eat(K::Mut);
                    idx = Some(var);
                    var = self.ident("a loop variable")?;
                }
                self.want(K::In, "after the loop variable")?;
                let e = self.head()?;
                let incl = *self.k() == K::DotDotEq;
                if incl || *self.k() == K::DotDot {
                    self.bump();
                    let to = self.head()?;
                    if mutable || idx.is_some() {
                        return err(pos, "a loop over a range has one plain variable");
                    }
                    let mut by = None;
                    if matches!(self.k(), K::Ident(n) if n.str() == "by") {
                        self.bump();
                        by = Some((self.eat(K::Op(BinOp::Sub)), self.head()?));
                    }
                    StmtK::ForRange { var, from: e, to, incl, by, body: self.block()? }
                } else {
                    StmtK::ForIn { idx, var, mutable: mutable || m2, list: e, body: self.block()? }
                }
            }
            K::Return => {
                self.bump();
                let none = self.t[self.i].nl || matches!(self.k(), K::RBrace | K::Semi | K::Eof | K::Comma);
                StmtK::Return(if none { None } else { Some(self.expr()?) })
            }
            K::Break => {
                self.bump();
                StmtK::Break(self.label())
            }
            K::Continue => {
                self.bump();
                StmtK::Continue(self.label())
            }
            K::Ident(n) if *self.ahead(1) == K::Colon && matches!(self.ahead(2), K::For | K::While) => {
                let n = *n;
                self.bump();
                self.bump();
                StmtK::Label(n, Box::new(self.stmt()?))
            }
            _ => {
                let e = self.expr()?;
                match *self.k() {
                    K::Assign if !self.nl() => {
                        self.bump();
                        StmtK::Assign(None, e, self.expr()?)
                    }
                    K::OpAssign(o) if !self.nl() => {
                        self.bump();
                        StmtK::Assign(Some(o), e, self.expr()?)
                    }
                    _ => StmtK::Expr(e),
                }
            }
        };
        Ok(Stmt { pos, k })
    }

    fn expr(&mut self) -> Res<Expr> {
        self.binary(1)
    }
    fn binary(&mut self, min: u8) -> Res<Expr> {
        self.deeper()?;
        let start = self.pos();
        let mutable = min <= 3 && self.eat(K::Mut);
        let mut a = self.unary()?;
        let mut tested = false;
        loop {
            if min <= 3 && !self.nl() && matches!(self.k(), K::Ident(n) if n.str() == "is") {
                let pos = self.pos();
                if tested {
                    return err_help(pos, "comparisons cannot be chained", "join them with `&&`");
                }
                self.bump();
                a = Expr::new(pos, ExprK::Is(Box::new(a), mutable, Box::new(self.pat()?)));
                tested = true;
                continue;
            }
            let K::Op(o) = *self.k() else { break };
            let p = prec(o);
            // A leading && or || continues the line above; `-` and `*` do not.
            if p < min || (self.nl() && !matches!(o, BinOp::And | BinOp::Or)) {
                break;
            }
            let pos = self.pos();
            if o == BinOp::Lt && self.type_and_more(&a) {
                return err_help(a.pos, "a type with `<...>` is no value", "a function makes the value, and the type goes after the name: `let m: Map<str, i64> = new_map()`");
            }
            self.bump();
            let b = self.binary(p + 1)?;
            if p == 3 && matches!(self.k(), K::Op(o) if prec(*o) == 3) && !self.nl() || (tested && p == 3) {
                return err_help(self.pos(), "comparisons cannot be chained", "join them with `&&`");
            }
            a = Expr::new(pos, ExprK::Bin(o, Box::new(a), Box::new(b)));
        }
        if mutable && !tested {
            return err_help(start, "expected an expression, found `mut`", "`mut` goes before an argument, or a value tested with `is`");
        }
        self.depth -= 1;
        Ok(a)
    }
    /// Prefix operators bind tighter than `as`: `-x as u16` negates, then converts.
    fn unary(&mut self) -> Res<Expr> {
        let mut e = self.prefix()?;
        while *self.k() == K::As && !self.nl() {
            let pos = self.pos();
            self.bump();
            // Only plain types can be converted to, so a `<` here compares.
            let p = self.pos();
            let n = self.ident("a number type")?;
            e = Expr::new(pos, ExprK::Cast(Box::new(e), TyE { pos: p, k: TyK::Name(n, vec![]) }));
        }
        Ok(e)
    }
    fn prefix(&mut self) -> Res<Expr> {
        self.deeper()?;
        let pos = self.pos();
        let op: fn(Box<Expr>) -> ExprK = match self.k() {
            K::Op(BinOp::Sub) => |e| ExprK::Un(UnOp::Neg, e),
            K::Bang => |e| ExprK::Un(UnOp::Not, e),
            K::Move => ExprK::Move,
            _ => {
                let e = self.postfix();
                self.depth -= 1;
                return e;
            }
        };
        self.bump();
        let e = Expr::new(pos, op(Box::new(self.prefix()?)));
        self.depth -= 1;
        Ok(e)
    }
    fn postfix(&mut self) -> Res<Expr> {
        let mut e = self.primary()?;
        loop {
            let pos = self.pos();
            match self.k() {
                K::Dot => {
                    self.bump();
                    let f = self.ident("a field name")?;
                    if self.eat(K::ColonColon) {
                        e = Expr::new(pos, ExprK::Dot(Box::new(e), f, self.ty_args()?));
                        if *self.k() != K::LParen {
                            return err(self.pos(), format!("expected `(` after the type arguments, found {}", describe(self.k())));
                        }
                        continue;
                    }
                    e = Expr::new(pos, ExprK::Field(Box::new(e), f));
                }
                K::LParen if !self.nl() => {
                    self.bump();
                    let (nest, ns) = (self.nest, std::mem::take(&mut self.no_struct));
                    self.nest += 1;
                    let mut args = vec![];
                    while !self.eat(K::RParen) {
                        let mutable = self.eat(K::Mut);
                        args.push(Arg { mutable, e: self.expr()? });
                        self.sep(K::RParen, "between arguments")?;
                    }
                    self.nest = nest;
                    self.no_struct = ns;
                    e = Expr::new(e.pos, ExprK::Call(Box::new(e), args));
                }
                K::LBracket if !self.nl() => {
                    self.bump();
                    let (nest, ns) = (self.nest, std::mem::take(&mut self.no_struct));
                    self.nest += 1;
                    let from = if matches!(self.k(), K::DotDot | K::DotDotEq) { None } else { Some(Box::new(self.expr()?)) };
                    let k = if self.eat(K::DotDotEq) {
                        // xs[a..=b] is xs[a..b + 1]
                        let p = self.pos();
                        let one = Expr::new(p, ExprK::Int(1));
                        let to = Expr::new(p, ExprK::Bin(BinOp::Add, Box::new(self.expr()?), Box::new(one)));
                        ExprK::Slice(Box::new(e), from, Some(Box::new(to)))
                    } else if self.eat(K::DotDot) {
                        let to = if *self.k() == K::RBracket { None } else { Some(Box::new(self.expr()?)) };
                        ExprK::Slice(Box::new(e), from, to)
                    } else {
                        ExprK::Index(Box::new(e), from.unwrap())
                    };
                    self.want(K::RBracket, "after the index")?;
                    self.nest = nest;
                    self.no_struct = ns;
                    e = Expr::new(pos, k);
                }
                K::Question if !self.nl() => {
                    self.bump();
                    e = Expr::new(pos, ExprK::Try(Box::new(e)));
                }
                _ => return Ok(e),
            }
        }
    }
    fn primary(&mut self) -> Res<Expr> {
        let pos = self.pos();
        let k = match self.k() {
            K::If => return self.if_expr(),
            K::Match => return self.match_expr(),
            K::LBrace => ExprK::Block(self.block()?),
            K::Fn => self.closure()?,
            K::Ident(n) if n.str() == "unsafe" && *self.ahead(1) == K::LBrace => {
                self.bump();
                ExprK::Block(Block { raw: true, ..self.block()? })
            }
            K::Ident(n) if n.str() == "asm" && *self.ahead(1) == K::LParen && matches!(self.ahead(2), K::Str(_)) => self.asm()?,
            K::Ident(n) if n.str() == "box" && self.boxes() => {
                self.bump();
                ExprK::Boxed(Box::new(self.prefix()?))
            }
            _ => match self.bump() {
                K::Int(v) => ExprK::Int(v),
                K::Float(v) => ExprK::Float(v),
                K::Char(c) => ExprK::Char(c),
                K::True => ExprK::Bool(true),
                K::False => ExprK::Bool(false),
                K::Str(parts) => {
                    let mut out = vec![];
                    for p in parts {
                        out.push(match p {
                            StrPart::Lit(b) => Part::Lit(b),
                            StrPart::Toks(t, spec) => {
                                let mut sub = Parser { t, i: 0, nest: 1, no_struct: false, depth: self.depth, chain: 0, this: self.this.clone() };
                                let e = sub.expr()?;
                                if *sub.k() != K::Eof {
                                    return err(sub.pos(), format!("unexpected {} in a string's `{{}}`", describe(sub.k())));
                                }
                                Part::Expr(e, spec)
                            }
                        });
                    }
                    match &mut out[..] {
                        [] => ExprK::Str(vec![]),
                        [Part::Lit(b)] => ExprK::Str(std::mem::take(b)),
                        _ => ExprK::Interp(out),
                    }
                }
                K::Ident(n) => {
                    let mut n = n;
                    let mut targs = if self.eat(K::ColonColon) { self.ty_args()? } else { vec![] };
                    if let (Some(TyE { k: TyK::Name(m, a), .. }), "Self") = (&self.this, n.str()) {
                        (n, targs) = (*m, a.clone());
                    }
                    if *self.k() == K::LBrace && !self.no_struct && !self.nl() {
                        self.bump();
                        let nest = std::mem::take(&mut self.nest);
                        let mut fields: Vec<(Pos, Sym, Expr)> = vec![];
                        while !self.eat(K::RBrace) {
                            let p = self.pos();
                            let f = self.ident("a field name")?;
                            if fields.iter().any(|x| x.1 == f) {
                                return err(p, format!("field `{f}` is set twice"));
                            }
                            self.want(K::Colon, "after the field name")?;
                            let v = self.expr()?;
                            fields.push((p, f, v));
                            self.sep(K::RBrace, "between fields")?;
                        }
                        self.nest = nest;
                        ExprK::Struct(n, targs, fields)
                    } else {
                        ExprK::Name(n, targs)
                    }
                }
                K::LParen => {
                    if self.eat(K::RParen) {
                        ExprK::Unit
                    } else {
                        let ns = std::mem::take(&mut self.no_struct);
                        self.nest += 1;
                        let e = self.expr()?;
                        let mut items = vec![];
                        if self.eat(K::Comma) {
                            items.push(e);
                            while !self.eat(K::RParen) {
                                items.push(self.expr()?);
                                self.sep(K::RParen, "between values")?;
                            }
                            if items.len() == 1 {
                                return err(pos, "a tuple needs at least two values");
                            }
                            self.nest -= 1;
                            self.no_struct = ns;
                            return Ok(Expr::new(pos, ExprK::Tuple(items)));
                        }
                        self.want(K::RParen, "to match `(`")?;
                        self.nest -= 1;
                        self.no_struct = ns;
                        return Ok(e);
                    }
                }
                K::LBracket => {
                    let ns = std::mem::take(&mut self.no_struct);
                    self.nest += 1;
                    let mut items = vec![];
                    let mut rep = None;
                    while !self.eat(K::RBracket) {
                        items.push(self.expr()?);
                        if items.len() == 1 && self.eat(K::Semi) {
                            rep = Some(self.expr()?);
                            self.want(K::RBracket, "after the array length")?;
                            break;
                        }
                        self.sep(K::RBracket, "between items")?;
                    }
                    self.nest -= 1;
                    self.no_struct = ns;
                    match rep {
                        Some(n) => ExprK::Repeat(Box::new(items.pop().unwrap()), Box::new(n)),
                        None => ExprK::List(items),
                    }
                }
                K::Let => return err_help(pos, "expected a condition, found `let`", "test and take apart with `is`: `if x is Some(n) { }`, `while pop(mut xs) is Some(x) { }`"),
                k => return err(pos, format!("expected an expression, found {}", describe(&k))),
            },
        };
        Ok(Expr::new(pos, k))
    }
    fn asm(&mut self) -> Res<ExprK> {
        self.bump();
        self.bump();
        let code = self.plain_str("assembly code")?;
        self.nest += 1;
        let (mut ins, mut outs): (Vec<(Sym, Expr)>, Vec<Sym>) = (vec![], vec![]);
        self.sep(K::RParen, "after the code")?;
        while !self.eat(K::RParen) {
            let pos = self.pos();
            let r = self.ident("a register")?;
            if ins.iter().any(|x| x.0 == r) {
                return err(pos, format!("`{r}` is set twice"));
            }
            self.want(K::Assign, "and a value after the register")?;
            ins.push((r, self.expr()?));
            self.sep(K::RParen, "between registers")?;
        }
        self.nest -= 1;
        if self.eat(K::Arrow) {
            if self.eat(K::LParen) {
                while !self.eat(K::RParen) {
                    outs.push(self.ident("a register")?);
                    self.sep(K::RParen, "between registers")?;
                }
            } else {
                outs.push(self.ident("a register")?);
            }
        }
        Ok(ExprK::Asm(std::rc::Rc::new(Asm { code, ins, outs })))
    }
    fn if_expr(&mut self) -> Res<Expr> {
        self.deeper()?;
        let pos = self.pos();
        self.bump();
        let c = self.head()?;
        let t = self.block()?;
        let e = if self.eat(K::Else) {
            Some(Box::new(if *self.k() == K::If {
                // To whoever reads it, a chain is not deeper at its end.
                self.depth -= 1;
                self.chain += 1;
                if self.chain > 1000 {
                    return err(self.pos(), "more than 1000 times `else if` in a row; a `match` or a map does this better");
                }
                let e = self.if_expr()?;
                self.chain -= 1;
                self.depth += 1;
                e
            } else {
                let p = self.pos();
                Expr::new(p, ExprK::Block(self.block()?))
            }))
        } else {
            None
        };
        self.depth -= 1;
        Ok(Expr::new(pos, ExprK::If(Box::new(c), t, e)))
    }
    fn match_expr(&mut self) -> Res<Expr> {
        let pos = self.pos();
        self.bump();
        let mutable = self.eat(K::Mut);
        let e = self.head()?;
        self.want(K::LBrace, "after the matched value")?;
        let (nest, ns) = (std::mem::take(&mut self.nest), std::mem::take(&mut self.no_struct));
        let mut arms = vec![];
        while !self.eat(K::RBrace) {
            let apos = self.pos();
            let pat = self.pat()?;
            let cond = if self.eat(K::If) { Some(self.expr()?) } else { None };
            self.want(K::FatArrow, "after the pattern")?;
            let s = self.stmt()?;
            let body = match s.k {
                StmtK::Expr(e) => e,
                k => Expr::new(s.pos, ExprK::Block(Block { end: s.pos, stmts: vec![Stmt { pos: s.pos, k }], tail: None, raw: false })),
            };
            arms.push(Arm { pos: apos, pat, cond, body });
            self.sep(K::RBrace, "between match arms")?;
        }
        self.nest = nest;
        self.no_struct = ns;
        Ok(Expr::new(pos, ExprK::Match(Box::new(e), mutable, arms)))
    }
    /// Patterns joined with `|`.
    fn pat(&mut self) -> Res<Pat> {
        let pos = self.pos();
        let mut all = vec![self.one_pat()?];
        while self.eat(K::Op(BinOp::BitOr)) {
            all.push(self.one_pat()?);
        }
        Ok(if all.len() == 1 { all.pop().unwrap() } else { Pat { pos, k: PatK::Or(all) } })
    }
    fn pats(&mut self) -> Res<Vec<Pat>> {
        let nest = std::mem::replace(&mut self.nest, 1);
        let mut all = vec![];
        while !self.eat(K::RParen) {
            all.push(self.pat()?);
            self.sep(K::RParen, "between patterns")?;
        }
        self.nest = nest;
        Ok(all)
    }
    fn one_pat(&mut self) -> Res<Pat> {
        self.deeper()?;
        let pos = self.pos();
        let k = match *self.k() {
            K::Ident(n) => {
                self.bump();
                let dot = self.eat(K::Dot);
                let (q, n) = if dot { (Some(n), self.ident("a variant name")?) } else { (None, n) };
                if self.eat(K::LParen) {
                    PatK::Variant(q, n, self.pats()?)
                } else if dot {
                    PatK::Variant(q, n, vec![])
                } else if n.str() == "_" {
                    PatK::Wild
                } else {
                    PatK::Name(n)
                }
            }
            K::LParen => {
                self.bump();
                let mut all = self.pats()?;
                match all.len() {
                    0 => return err(pos, "expected a pattern inside `()`"),
                    1 => all.pop().unwrap().k,
                    _ => PatK::Tuple(all),
                }
            }
            _ => {
                let from = self.literal()?;
                let incl = *self.k() == K::DotDotEq;
                if incl || *self.k() == K::DotDot {
                    self.bump();
                    PatK::Range(from, self.literal()?, incl)
                } else {
                    PatK::Lit(from)
                }
            }
        };
        self.depth -= 1;
        Ok(Pat { pos, k })
    }
    fn literal(&mut self) -> Res<Expr> {
        let e = self.prefix()?;
        match &e.k {
            ExprK::Int(_) | ExprK::Char(_) | ExprK::Bool(_) | ExprK::Str(_) => Ok(e),
            ExprK::Un(UnOp::Neg, x) if matches!(x.k, ExprK::Int(_)) => Ok(e),
            _ => err_help(e.pos, "this cannot be used as a pattern", "patterns are names, variants, tuples, numbers, characters, strings, bools and `_`"),
        }
    }
}

#[cfg(test)]
mod tests {
    /// Bodies that are read later must be the same as if read at once.
    #[test]
    fn library_bodies_are_found() {
        for folder in ["std", "std/os"] {
            for f in std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "cld")) {
                let text = std::fs::read_to_string(&f).unwrap();
                let (now, later) = (super::parse(&text, 0, false).unwrap(), super::parse(&text, 0, true).unwrap());
                assert_eq!(now.fns.len(), later.fns.len(), "{}", f.display());
                for (a, b) in now.fns.iter().zip(&later.fns) {
                    let body = b.later.map(|at| super::body(at, &text, 0).unwrap()).or(b.body.clone());
                    assert_eq!(format!("{:?}", a.body), format!("{body:?}"), "{} in {}", a.name, f.display());
                }
            }
        }
    }
}
