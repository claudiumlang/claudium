//! `claudium doc`: what a file offers, as Markdown. Comments that start with
//! `///` and stand before a declaration describe it.
use crate::ast::*;
use crate::lex::{self, K};

pub struct Item {
    pub name: String,
    /// Where the name is.
    pub at: Pos,
    /// Where the declaration begins.
    pub line: u32,
    /// As the language server protocol numbers them.
    pub kind: u32,
    /// The declaration, for functions without the body.
    pub text: String,
    pub notes: String,
}
/// Everything declared outside of functions.
pub fn items(src: &str) -> Res<Vec<Item>> {
    let toks = lex::spans(src, 0)?;
    let mut out = vec![];
    let (mut depth, mut i) = (0, 0);
    while i < toks.len() {
        let (t, from, _) = &toks[i];
        match t.k {
            K::LBrace | K::LParen | K::LBracket => depth += 1,
            K::RBrace | K::RParen | K::RBracket => depth -= 1,
            _ => {}
        }
        let kind = match t.k {
            _ if depth != 0 || !t.nl => 0,
            K::Fn => 12,
            K::Struct => 23,
            K::Enum => 10,
            K::Const => 14,
            K::Ident(n) => match n.str() {
                "export" => 12,
                "union" => 23,
                "interface" => 11,
                _ => 0,
            },
            _ => 0,
        };
        // `fn +(a: V, b: V) -> V` is called `+`.
        let name = match &toks[i + 1..] {
            [op, ..] if t.k == K::Fn && !matches!(op.0.k, K::Ident(_)) => Some((&src[op.1..op.2], op.0.pos)),
            rest => rest.iter().find_map(|t| if let K::Ident(n) = t.0.k { Some((n.str(), t.0.pos)) } else { None }),
        };
        let Some((name, at)) = name.filter(|_| kind != 0) else {
            i += 1;
            continue;
        };
        let (mut level, mut j, mut end) = (0, i, *from);
        loop {
            let (t, _, b) = &toks[j];
            if t.k == K::Eof || (j > i && level <= 0 && t.nl) || (kind == 12 && level == 0 && t.k == K::LBrace) {
                break;
            }
            match t.k {
                K::LBrace | K::LParen | K::LBracket => level += 1,
                K::RBrace | K::RParen | K::RBracket => level -= 1,
                _ => {}
            }
            end = *b;
            j += 1;
        }
        let mut notes: Vec<&str> = src[..*from].lines().rev().take_while(|l| l.starts_with("///")).map(|l| l[3..].strip_prefix(' ').unwrap_or(&l[3..])).collect();
        notes.reverse();
        out.push(Item { name: name.into(), at, line: t.pos.line, kind, text: src[*from..end].into(), notes: notes.join("\n") });
        // On to what comes after, which for a function is its body.
        i = j.max(i + 1);
    }
    Ok(out)
}
pub fn markdown(title: &str, src: &str) -> Res<String> {
    crate::parse::parse(src, 0, false)?;
    let mut o = format!("# {title}\n");
    let intro: Vec<&str> = src.lines().take_while(|l| l.starts_with("//") && !l.starts_with("///")).map(|l| l[2..].trim_start()).collect();
    if !intro.is_empty() {
        o += &format!("\n{}\n", intro.join("\n"));
    }
    // Names with two underscores are inner workings.
    for i in items(src)?.iter().filter(|i| !i.name.starts_with("__")) {
        o += &format!("\n```claudium\n{}\n```\n", i.text);
        if !i.notes.is_empty() {
            o += &format!("\n{}\n", i.notes);
        }
    }
    Ok(o)
}
