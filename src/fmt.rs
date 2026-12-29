//! `claudium fmt`: puts spaces, indentation and blank lines the usual way. Where
//! lines end stays the author's choice, because line breaks end statements.
use crate::ast::*;
use crate::lex::{self, K};

/// Words that are ordinary names elsewhere.
const WORDS: [&str; 4] = ["is", "by", "where", "box"];

pub fn format(src: &str, file: u32) -> Res<String> {
    // What some Windows editors add at the start and to every line. Inside of texts over
    // several lines it means nothing either.
    let src = &src.strip_prefix('\u{feff}').unwrap_or(src).replace("\r\n", "\n");
    // Also makes sure that all brackets match.
    crate::parse::parse(src, file, false)?;
    let toks = lex::spans(src, file)?;
    let kinds = angles(&toks);
    let mut o = String::with_capacity(src.len());
    // For every open bracket: the indentation of what is inside, and of its end.
    let mut open: Vec<(usize, usize)> = vec![];
    let mut here = 0;
    let mut end = 0;
    for (i, (t, from, to)) in toks.iter().enumerate() {
        let gap = &src[end..*from];
        let last = i == toks.len() - 1;
        let before = i.checked_sub(1).map(|p| &toks[p].0.k);
        let closes = matches!(t.k, K::RParen | K::RBrace | K::RBracket);
        let opened = matches!(before, Some(K::LParen | K::LBrace | K::LBracket));
        if gap.contains('\n') || gap.contains("//") || i == 0 || last {
            let inner = open.last().map_or(0, |b| b.0);
            let mut blank = false;
            for (n, line) in gap.split('\n').enumerate() {
                let text = line.trim();
                if n == 0 && i > 0 {
                    if !text.is_empty() {
                        // Kept where it is, as comments may be lined up.
                        let space = line.len() - line.trim_start().len();
                        o.extend(std::iter::repeat_n(' ', space.max(1)));
                        o += text;
                    }
                    continue;
                }
                if text.is_empty() {
                    blank = true;
                    continue;
                }
                blank_line(&mut o, blank && !(opened && n == 1));
                blank = false;
                indent(&mut o, inner);
                o += text;
            }
            // The last piece is what stands before the token on its own line.
            let blank = gap.matches('\n').count() > 1 && gap.rsplit('\n').nth(1).is_some_and(|l| l.trim().is_empty()) && !(opened && !gap.contains("//"));
            if last {
                if !o.is_empty() {
                    o.push('\n');
                }
                break;
            }
            blank_line(&mut o, blank && !closes);
            here = if closes { open.last().map_or(0, |b| b.1) } else { inner + (kinds[i] != Role::Unary && (i == 0 || kinds[i - 1] != Role::More) && continues(before, &t.k)) as usize };
            indent(&mut o, here);
        } else if space(&toks, &kinds, i, !gap.is_empty()) {
            o.push(' ');
        }
        o += &src[*from..*to];
        end = *to;
        match t.k {
            K::LParen | K::LBrace | K::LBracket => open.push((here + 1, here)),
            K::RParen | K::RBrace | K::RBracket => drop(open.pop()),
            _ => {}
        }
    }
    // Only space may have changed. Anything else would be a bug in here.
    let again = lex::spans(&o, file)?;
    let same = again.len() == toks.len() && again.iter().zip(&toks).all(|(a, b)| a.0.nl == b.0.nl && o[a.1..a.2] == src[b.1..b.2]);
    if !same {
        return err(Pos { file, line: 0, col: 0 }, "this file cannot be formatted without changing it, which is a bug in the compiler");
    }
    Ok(o)
}
fn blank_line(o: &mut String, yes: bool) {
    if yes && !o.is_empty() {
        o.push('\n');
    }
}
fn indent(o: &mut String, n: usize) {
    if !o.is_empty() {
        o.push('\n');
    }
    o.extend(std::iter::repeat_n("    ", n));
}
/// Whether a line goes on with the expression of the line before.
fn continues(before: Option<&K>, now: &K) -> bool {
    matches!(before, Some(K::Op(_) | K::Assign | K::OpAssign(_) | K::FatArrow | K::Arrow | K::Colon)) || matches!(now, K::Dot | K::Op(_) | K::DotDot | K::Question)
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Usual,
    /// Around type parameters.
    Less,
    More,
    /// Before its only operand.
    Unary,
}
/// Tells `a < b` from `Map<a, b>`, and `a - b` from `-b`.
fn angles(toks: &[(lex::Tok, usize, usize)]) -> Vec<Role> {
    let mut r = vec![Role::Usual; toks.len()];
    for i in 0..toks.len() {
        match toks[i].0.k {
            K::Bang => r[i] = Role::Unary,
            K::Op(BinOp::Sub) if i == 0 || !ends_value(toks, i - 1) => r[i] = Role::Unary,
            // A new statement, `-1` on its own.
            K::Op(BinOp::Sub) if toks[i].0.nl && toks[i + 1].1 == toks[i].2 => r[i] = Role::Unary,
            K::Op(BinOp::Lt) if r[i] == Role::Usual && i > 0 && (matches!(toks[i - 1].0.k, K::Ident(_) | K::ColonColon | K::Fn) || i > 1 && toks[i - 2].0.k == K::Fn) => {
                let mut depth = 1;
                let mut j = i + 1;
                while depth > 0 && j < toks.len() {
                    match toks[j].0.k {
                        K::Op(BinOp::Lt) => depth += 1,
                        K::Op(BinOp::Gt) => depth -= 1,
                        K::Op(BinOp::Shr) => depth -= 2,
                        K::Ident(_) | K::Comma | K::Colon | K::ColonColon | K::LBracket | K::RBracket | K::LParen | K::RParen | K::Semi | K::Int(_) | K::Fn | K::Arrow | K::Mut | K::Move | K::Soa | K::Op(BinOp::Add) => {}
                        _ => break,
                    }
                    j += 1;
                }
                // `a < b` written with spaces is a comparison even if a `>` follows.
                if depth == 0 && (toks[i - 1].2 == toks[i].1 || matches!(toks[i - 1].0.k, K::ColonColon | K::Fn)) {
                    for k in i..j {
                        match toks[k].0.k {
                            K::Op(BinOp::Lt) => r[k] = Role::Less,
                            K::Op(BinOp::Gt | BinOp::Shr) => r[k] = Role::More,
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    r
}
fn word(toks: &[(lex::Tok, usize, usize)], i: usize) -> bool {
    match toks[i].0.k {
        // Between two values. Anywhere else someone called a variable that.
        K::Ident(n) if matches!(n.str(), "is" | "by") => i > 0 && !toks[i].0.nl && ends_value(toks, i - 1),
        K::Ident(n) => WORDS.contains(&n.str()),
        _ => false,
    }
}
fn ends_value(toks: &[(lex::Tok, usize, usize)], i: usize) -> bool {
    match toks[i].0.k {
        K::Ident(_) => !word(toks, i),
        K::Int(_) | K::Float(_) | K::Char(_) | K::Str(_) | K::True | K::False | K::RParen | K::RBracket | K::RBrace | K::Question => true,
        _ => false,
    }
}
/// Whether a space goes before token `i`, which had one or not.
fn space(toks: &[(lex::Tok, usize, usize)], r: &[Role], i: usize, had: bool) -> bool {
    let (a, b) = (&toks[i - 1].0.k, &toks[i].0.k);
    if r[i - 1] == Role::Unary || r[i - 1] == Role::Less || r[i] == Role::Less || r[i] == Role::More {
        return false;
    }
    match (a, b) {
        (K::LBrace, K::RBrace) => false,
        (_, K::RParen | K::RBracket | K::Comma | K::Semi | K::Colon | K::ColonColon | K::Question) => false,
        (K::LParen | K::LBracket | K::ColonColon | K::Dot, _) => false,
        // `1..5`, `xs[..3]` and `...`, but `in ..5`
        (K::DotDot | K::DotDotEq, _) => false,
        (K::Comma | K::Assign | K::In | K::LBrace, K::DotDot | K::DotDotEq) => true,
        (_, K::Dot | K::DotDot | K::DotDotEq) => false,
        (K::Fn, K::LParen) => false,
        (_, K::LParen | K::LBracket) if r[i - 1] == Role::More => false,
        (K::Ident(_), K::LParen | K::LBracket) => had && word(toks, i - 1),
        (K::RParen | K::RBracket | K::Question | K::Str(_), K::LParen | K::LBracket) => false,
        // fn +(a: Vec2, b: Vec2)
        (K::Op(_), K::LParen) if i > 1 && toks[i - 2].0.k == K::Fn => false,
        (K::RBrace, K::LParen) => had,
        _ => true,
    }
}
