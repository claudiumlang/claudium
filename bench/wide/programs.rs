// Small typical programs, the same in both languages; see run.sh.
use std::cmp::Reverse;
use std::collections::*;
use std::hint::black_box;
use std::io::{BufRead, BufReader, Write};
use std::ops::{Add, Mul, Sub};
use std::sync::mpsc;
use std::time::Instant;
fn measure(name: &str, mut work: impl FnMut() -> i64) {
    if let Some(o) = std::env::args().nth(1) { if !name.contains(&o) { return } }
    let (mut best, mut spent, mut sum, mut runs) = (1e9f64, 0.0, 0, 0);
    while runs < 3 || spent < 0.06 && runs < 1000 {
        let t = Instant::now();
        sum = black_box(work());
        let d = t.elapsed().as_secs_f64();
        best = best.min(d); spent += d; runs += 1;
    }
    eprintln!("{name}\t{:.2}\t{sum}", best * 1e6);
}
fn next(x: &mut u64) -> u64 { *x ^= *x << 13; *x ^= *x >> 7; *x ^= *x << 17; *x }
// The hash of lists.rs, so that maps are compared and not hashes against attacks.
#[derive(Default, Clone, Copy)] struct Fx(u64);
impl std::hash::Hasher for Fx {
    fn finish(&self) -> u64 { self.0 ^ self.0 >> 32 }
    fn write(&mut self, b: &[u8]) { let mut c = b.chunks_exact(8); for w in &mut c { self.write_u64(u64::from_le_bytes(w.try_into().unwrap())) } let mut l = 0; for x in c.remainder() { l = l << 8 | *x as u64 } self.write_u64(l) }
    fn write_u8(&mut self, x: u8) { self.write_u64(x as u64) }
    fn write_u64(&mut self, x: u64) { self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x9E3779B97F4A7C15) }
    fn write_i64(&mut self, x: i64) { self.write_u64(x as u64) }
}
type M<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<Fx>>;

// ---- numbers ----
fn cell(i: usize, j: usize) -> f64 { 1.0 / ((i + j) * (i + j + 1) / 2 + i + 1) as f64 }
fn times(v: &[f64], out: &mut [f64], turned: bool) {
    for i in 0..out.len() {
        let mut s = 0.0;
        for j in 0..v.len() { s += if turned { cell(j, i) } else { cell(i, j) } * v[j] }
        out[i] = s;
    }
}
fn spectral(n: usize) -> f64 {
    let (mut u, mut v, mut t) = (vec![1.0; n], vec![0.0; n], vec![0.0; n]);
    for _ in 0..5 {
        times(&u, &mut t, false);
        times(&t, &mut v, true);
        times(&v, &mut t, false);
        times(&t, &mut u, true);
    }
    let (mut a, mut b) = (0.0, 0.0);
    for i in 0..n { a += u[i] * v[i]; b += v[i] * v[i] }
    (a / b).sqrt()
}
fn lu(m: &Vec<Vec<f64>>) -> f64 {
    let mut a = m.clone();
    let n = a.len();
    for k in 0..n {
        for i in k + 1..n {
            let f = a[i][k] / a[k][k];
            a[i][k] = f;
            for j in k + 1..n { a[i][j] = a[i][j] - f * a[k][j] }
        }
    }
    let mut d = 1.0;
    for k in 0..n { d *= a[k][k] / 100.0 }
    d
}
fn lu_flat(m: &[f64], n: usize) -> f64 {
    let mut a = m.to_vec();
    for k in 0..n {
        for i in k + 1..n {
            let f = a[i * n + k] / a[k * n + k];
            a[i * n + k] = f;
            for j in k + 1..n { a[i * n + j] -= f * a[k * n + j] }
        }
    }
    let mut d = 1.0;
    for k in 0..n { d *= a[k * n + k] / 100.0 }
    d
}
fn floyd(d0: &[i32], n: usize) -> i64 {
    let mut d = d0.to_vec();
    for k in 0..n { for i in 0..n { for j in 0..n {
        let t = d[i * n + k] + d[k * n + j];
        if t < d[i * n + j] { d[i * n + j] = t }
    } } }
    let mut s = 0;
    for v in &d { s += *v as i64 }
    s
}
fn dot8(a: &[i8], b: &[i8]) -> i32 {
    let mut s = 0;
    for i in 0..a.len() { s += a[i] as i32 * b[i] as i32 }
    s
}
fn matvec8(m: &[i8], v: &[i8], out: &mut [i32]) {
    let n = v.len();
    for r in 0..out.len() { out[r] = dot8(&m[r * n..r * n + n], v) }
}
fn matvec32(m: &[f32], v: &[f32], out: &mut [f32]) {
    for i in 0..out.len() { out[i] = 0.0 }
    for c in 0..v.len() { for r in 0..out.len() { out[r] += m[c * out.len() + r] * v[c] } }
}
#[derive(Clone, Copy)] struct M4 { m: [[f32; 4]; 4] }
impl Mul for M4 {
    type Output = M4;
    fn mul(self, b: M4) -> M4 {
        let mut o = M4 { m: [[0.0; 4]; 4] };
        for i in 0..4 { for j in 0..4 { for k in 0..4 { o.m[i][j] += self.m[i][k] * b.m[k][j] } } }
        o
    }
}
#[derive(Clone, Copy)] struct V3 { x: f64, y: f64, z: f64 }
impl Add for V3 { type Output = V3; fn add(self, b: V3) -> V3 { V3 { x: self.x + b.x, y: self.y + b.y, z: self.z + b.z } } }
impl Sub for V3 { type Output = V3; fn sub(self, b: V3) -> V3 { V3 { x: self.x - b.x, y: self.y - b.y, z: self.z - b.z } } }
impl Mul<f64> for V3 { type Output = V3; fn mul(self, k: f64) -> V3 { V3 { x: self.x * k, y: self.y * k, z: self.z * k } } }
fn dot3(a: V3, b: V3) -> f64 { a.x * b.x + a.y * b.y + a.z * b.z }
fn unit3(a: V3) -> V3 { a * (1.0 / dot3(a, a).sqrt()) }
struct Ball { at: V3, r: f64, light: f64 }
fn strike(b: &Ball, from: V3, to: V3) -> Option<f64> {
    let l = b.at - from;
    let t = dot3(l, to);
    let d = dot3(l, l) - t * t;
    if d > b.r * b.r { return None }
    let h = (b.r * b.r - d).sqrt();
    if t - h > 0.001 { Some(t - h) } else { None }
}
fn trace(balls: &[Ball], from: V3, to: V3, depth: i64) -> f64 {
    let mut best = 1.0e30;
    let mut hit = -1;
    for (i, b) in balls.iter().enumerate() { if let Some(t) = strike(b, from, to) { if t < best { best = t; hit = i as i64 } } }
    if hit < 0 { return 0.1 }
    let hit = hit as usize;
    let p = from + to * best;
    let n = unit3(p - balls[hit].at);
    let c = dot3(n, unit3(V3 { x: 1.0, y: 1.0, z: -1.0 })).max(0.0) * balls[hit].light;
    if depth == 0 { return c }
    c * 0.7 + 0.3 * trace(balls, p, unit3(to - n * (2.0 * dot3(to, n))), depth - 1)
}
fn rays(balls: &[Ball]) -> f64 {
    let mut s = 0.0;
    for y in 0..60 { for x in 0..60 { s += trace(balls, V3 { x: 0.0, y: 0.0, z: -5.0 }, unit3(V3 { x: (x - 30) as f64 / 30.0, y: (y - 30) as f64 / 30.0, z: 1.0 }), 3) } }
    s
}
fn fft(re: &mut [f64], im: &mut [f64], cs: &[f64], sn: &[f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 { j ^= bit; bit >>= 1 }
        j ^= bit;
        if i < j { re.swap(i, j); im.swap(i, j) }
    }
    let mut size = 2;
    while size <= n {
        let half = size / 2;
        let step = n / size;
        for at in (0..n).step_by(size) {
            for k in 0..half {
                let (c, s) = (cs[k * step], sn[k * step]);
                let (a, b) = (at + k, at + k + half);
                let x = re[b] * c - im[b] * s;
                let y = re[b] * s + im[b] * c;
                re[b] = re[a] - x;
                im[b] = im[a] - y;
                re[a] += x;
                im[a] += y;
            }
        }
        size *= 2;
    }
}
fn mandel32(n: i64) -> i64 {
    let mut s = 0;
    for y in 0..n { for x in 0..n {
        let cr = x as f32 * 3.0 / n as f32 - 2.0;
        let ci = y as f32 * 2.0 / n as f32 - 1.0;
        let (mut zr, mut zi, mut k) = (0.0f32, 0.0f32, 0);
        while k < 100 && zr * zr + zi * zi < 4.0 { let t = zr * zr - zi * zi + cr; zi = 2.0 * zr * zi + ci; zr = t; k += 1 }
        s += k;
    } }
    s
}
fn powmod(b: u64, mut e: u64, m: u64) -> u64 {
    let (mut b, mut r) = (b % m, 1);
    while e > 0 { if e & 1 == 1 { r = r * b % m } b = b * b % m; e >>= 1 }
    r
}
fn factors(mut n: i64) -> i64 {
    let (mut d, mut s) = (2, 0);
    while d * d <= n { while n % d == 0 { s += d; n /= d } d += 1 }
    if n > 1 { s += n }
    s
}

// ---- puzzles ----
fn fannkuch(n: usize) -> i64 {
    let mut p: Vec<i64> = (0..n as i64).collect();
    let mut q = vec![0i64; n];
    let mut count = vec![0i64; n];
    let (mut most, mut sum, mut sign, mut r) = (0i64, 0i64, 1i64, n);
    loop {
        while r != 1 { count[r - 1] = r as i64; r -= 1 }
        for i in 0..n { q[i] = p[i] }
        let mut flips = 0;
        while q[0] != 0 {
            let k = q[0] as usize + 1;
            for i in 0..k / 2 { q.swap(i, k - 1 - i) }
            flips += 1;
        }
        most = most.max(flips);
        sum += sign * flips;
        sign = -sign;
        loop {
            if r == n { return sum * 100 + most }
            let first = p[0];
            for i in 0..r { p[i] = p[i + 1] }
            p[r] = first;
            count[r] -= 1;
            if count[r] > 0 { break }
            r += 1;
        }
    }
}
fn queens(cols: &mut [bool], up: &mut [bool], down: &mut [bool], row: usize, n: usize) -> i64 {
    if row == n { return 1 }
    let mut c = 0;
    for i in 0..n {
        if !cols[i] && !up[row + i] && !down[row + n - i] {
            cols[i] = true;
            up[row + i] = true;
            down[row + n - i] = true;
            c += queens(cols, up, down, row + 1, n);
            cols[i] = false;
            up[row + i] = false;
            down[row + n - i] = false;
        }
    }
    c
}
fn sudoku_ok(b: &[u8], at: usize, v: u8) -> bool {
    let (r, c) = (at / 9, at % 9);
    for i in 0..9 {
        if b[r * 9 + i] == v || b[i * 9 + c] == v || b[(r / 3 * 3 + i / 3) * 9 + c / 3 * 3 + i % 3] == v { return false }
    }
    true
}
fn sudoku(b: &mut [u8], from: usize, steps: &mut i64) -> bool {
    let mut at = from;
    while at < 81 && b[at] != 0 { at += 1 }
    if at == 81 { return true }
    for v in 1..10 {
        *steps += 1;
        if sudoku_ok(b, at, v) {
            b[at] = v;
            if sudoku(b, at + 1, steps) { return true }
            b[at] = 0;
        }
    }
    false
}
fn permute(xs: &mut [i64], k: usize, f: &mut impl FnMut(&[i64])) {
    if k == xs.len() { f(xs); return }
    for i in k..xs.len() {
        xs.swap(k, i);
        permute(xs, k + 1, f);
        xs.swap(k, i);
    }
}
fn life(g: &Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let (h, w) = (g.len(), g[0].len());
    let mut out = vec![vec![0u8; w]; h];
    for y in 0..h { for x in 0..w {
        let mut n = 0;
        for dy in [h - 1, 0, 1] { for dx in [w - 1, 0, 1] {
            if dx != 0 || dy != 0 { n += g[(y + dy) % h][(x + dx) % w] }
        } }
        out[y][x] = if n == 3 || n == 2 && g[y][x] == 1 { 1 } else { 0 };
    } }
    out
}
fn life_inner(g: &Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let mut out = g.clone();
    for y in 1..g.len() - 1 { for x in 1..g[y].len() - 1 {
        let n = g[y - 1][x - 1] + g[y - 1][x] + g[y - 1][x + 1] + g[y][x - 1] + g[y][x + 1] + g[y + 1][x - 1] + g[y + 1][x] + g[y + 1][x + 1];
        out[y][x] = (n == 3 || n == 2 && g[y][x] == 1) as u8;
    } }
    out
}
fn total8(g: &Vec<Vec<u8>>) -> i64 { let mut s = 0; for r in g { for v in r { s += *v as i64 } } s }
fn levenshtein(a: &[u8], b: &[u8]) -> i64 {
    let mut row: Vec<i64> = (0..=b.len() as i64).collect();
    for i in 0..a.len() {
        let mut last = row[0];
        row[0] = i as i64 + 1;
        for j in 0..b.len() {
            let old = row[j + 1];
            row[j + 1] = (row[j].min(old) + 1).min(last + (a[i] != b[j]) as i64);
            last = old;
        }
    }
    row[b.len()]
}
fn common_part(a: &[u8], b: &[u8]) -> i64 {
    let mut t = vec![vec![0i32; b.len() + 1]; a.len() + 1];
    for i in 1..=a.len() { for j in 1..=b.len() {
        t[i][j] = if a[i - 1] == b[j - 1] { t[i - 1][j - 1] + 1 } else { t[i - 1][j].max(t[i][j - 1]) };
    } }
    t[a.len()][b.len()] as i64
}
fn knapsack(w: &[usize], v: &[i64], room: usize) -> i64 {
    let mut best = vec![0; room + 1];
    for i in 0..w.len() { for r in w[i]..=room { let k = room - (r - w[i]); best[k] = best[k].max(best[k - w[i]] + v[i]) } }
    best[room]
}
fn sieve_bits(n: usize) -> i64 {
    let mut b = vec![!0u64; n / 64 + 1];
    let mut c = 0;
    for i in 2..n {
        if b[i >> 6] >> (i & 63) & 1 == 1 {
            c += 1;
            let mut j = i * i;
            while j < n { b[j >> 6] &= !(1 << (j & 63)); j += i }
        }
    }
    c
}

// ---- text ----
enum Token { Num(f64), Name(String), Sign(u8) }
fn is_digit(c: u8) -> bool { c >= b'0' && c <= b'9' }
fn is_name(c: u8) -> bool { c >= b'a' && c <= b'z' || c >= b'A' && c <= b'Z' || c == b'_' }
fn tokens(text: &str) -> Vec<Token> {
    let s = text.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == b' ' || c == b'\n' { i += 1; continue }
        let from = i;
        if is_digit(c) {
            let mut v = 0.0;
            while i < s.len() && is_digit(s[i]) { v = v * 10.0 + (s[i] - b'0') as f64; i += 1 }
            out.push(Token::Num(v));
        } else if is_name(c) {
            while i < s.len() && (is_name(s[i]) || is_digit(s[i])) { i += 1 }
            out.push(Token::Name(text[from..i].to_string()));
        } else { out.push(Token::Sign(c)); i += 1 }
    }
    out
}
struct Reader { s: String, at: usize }
fn look_at(r: &Reader) -> u8 { if r.at < r.s.len() { r.s.as_bytes()[r.at] } else { 0 } }
fn skip(r: &mut Reader) { while look_at(r) == b' ' || look_at(r) == b'\n' { r.at += 1 } }
fn factor(r: &mut Reader) -> Result<i64, String> {
    skip(r);
    if look_at(r) == b'(' {
        r.at += 1;
        let v = expression(r)?;
        skip(r);
        if look_at(r) != b')' { return Err("expected )".to_string()) }
        r.at += 1;
        return Ok(v);
    }
    if !is_digit(look_at(r)) { return Err(format!("expected a number at {}", r.at)) }
    let mut v = 0i64;
    while is_digit(look_at(r)) { v = v * 10 + (look_at(r) - b'0') as i64; r.at += 1 }
    Ok(v)
}
fn term(r: &mut Reader) -> Result<i64, String> {
    let mut v = factor(r)?;
    loop {
        skip(r);
        let c = look_at(r);
        if c != b'*' && c != b'/' { return Ok(v) }
        r.at += 1;
        let w = factor(r)?;
        if c == b'*' { v *= w } else { if w == 0 { return Err("divided by zero".to_string()) } v /= w }
    }
}
fn expression(r: &mut Reader) -> Result<i64, String> {
    let mut v = term(r)?;
    loop {
        skip(r);
        let c = look_at(r);
        if c != b'+' && c != b'-' { return Ok(v) }
        r.at += 1;
        let w = term(r)?;
        if c == b'+' { v += w } else { v -= w }
    }
}
enum Ex { Val(i64), Var(usize), Add(Box<Ex>, Box<Ex>), Mul(Box<Ex>, Box<Ex>), If(Box<Ex>, Box<Ex>, Box<Ex>) }
fn grow_ex(depth: i64, x: &mut u64) -> Ex {
    let r = next(x) % 8;
    if depth == 0 { return if r < 4 { Ex::Val(r as i64) } else { Ex::Var(r as usize - 4) } }
    let d = depth - 1;
    if r < 4 { Ex::Add(Box::new(grow_ex(d, x)), Box::new(grow_ex(d, x))) } else if r < 7 { Ex::Mul(Box::new(grow_ex(d, x)), Box::new(grow_ex(d, x))) } else { Ex::If(Box::new(grow_ex(d, x)), Box::new(grow_ex(d, x)), Box::new(grow_ex(d, x))) }
}
fn eval(e: &Ex, vars: &[i64]) -> i64 {
    match e {
        Ex::Val(v) => *v,
        Ex::Var(i) => vars[*i],
        Ex::Add(a, b) => eval(a, vars).wrapping_add(eval(b, vars)),
        Ex::Mul(a, b) => eval(a, vars).wrapping_mul(eval(b, vars)),
        Ex::If(c, a, b) => if eval(c, vars) > 0 { eval(a, vars) } else { eval(b, vars) },
    }
}
enum Json { Nul, Boo(bool), Number(f64), Txt(String), Arr(Vec<Json>), Obj(Vec<(String, Json)>) }
fn json_string(r: &mut Reader) -> Option<String> {
    r.at += 1;
    let mut out = vec![];
    loop {
        let c = look_at(r);
        r.at += 1;
        if c == b'"' { return String::from_utf8(out).ok() }
        if c == 0 { return None }
        if c == b'\\' {
            let e = look_at(r);
            r.at += 1;
            out.push(match e { b'n' => b'\n', b't' => b'\t', _ => e });
        } else { out.push(c) }
    }
}
fn json_value(r: &mut Reader) -> Option<Json> {
    skip(r);
    let c = look_at(r);
    if c == b'{' {
        let mut out = vec![];
        r.at += 1;
        skip(r);
        if look_at(r) == b'}' { r.at += 1; return Some(Json::Obj(out)) }
        loop {
            skip(r);
            if look_at(r) != b'"' { return None }
            let k = json_string(r)?;
            skip(r);
            if look_at(r) != b':' { return None }
            r.at += 1;
            out.push((k, json_value(r)?));
            skip(r);
            let d = look_at(r);
            r.at += 1;
            if d == b'}' { return Some(Json::Obj(out)) }
            if d != b',' { return None }
        }
    }
    if c == b'[' {
        let mut out = vec![];
        r.at += 1;
        skip(r);
        if look_at(r) == b']' { r.at += 1; return Some(Json::Arr(out)) }
        loop {
            out.push(json_value(r)?);
            skip(r);
            let d = look_at(r);
            r.at += 1;
            if d == b']' { return Some(Json::Arr(out)) }
            if d != b',' { return None }
        }
    }
    if c == b'"' { return Some(Json::Txt(json_string(r)?)) }
    for w in ["null", "true", "false"] {
        if r.s[r.at..].starts_with(w) { r.at += w.len(); return Some(if w == "null" { Json::Nul } else { Json::Boo(w == "true") }) }
    }
    let from = r.at;
    while is_digit(look_at(r)) || look_at(r) == b'-' || look_at(r) == b'.' { r.at += 1 }
    Some(Json::Number(r.s[from..r.at].parse().ok()?))
}
fn json_quote(o: &mut Vec<u8>, s: &str) {
    o.push(b'"');
    for c in s.bytes() { match c { b'"' => o.extend_from_slice(b"\\\""), b'\\' => o.extend_from_slice(b"\\\\"), b'\n' => o.extend_from_slice(b"\\n"), _ => o.push(c) } }
    o.push(b'"');
}
fn json_write(o: &mut Vec<u8>, j: &Json) {
    match j {
        Json::Nul => o.extend_from_slice(b"null"),
        Json::Boo(b) => o.extend_from_slice(if *b { b"true" } else { b"false" }),
        Json::Number(v) => write!(o, "{v:?}").unwrap(),
        Json::Txt(s) => json_quote(o, s),
        Json::Arr(xs) => {
            o.push(b'[');
            for (i, x) in xs.iter().enumerate() { if i > 0 { o.push(b',') } json_write(o, x) }
            o.push(b']');
        }
        Json::Obj(xs) => {
            o.push(b'{');
            for (i, x) in xs.iter().enumerate() { if i > 0 { o.push(b',') } json_quote(o, &x.0); o.push(b':'); json_write(o, &x.1) }
            o.push(b'}');
        }
    }
}
fn json_size(j: &Json) -> i64 {
    match j { Json::Nul => 1, Json::Boo(_) => 1, Json::Number(v) => *v as i64 & 7, Json::Txt(s) => s.len() as i64, Json::Arr(xs) => { let mut n = 0; for x in xs { n += json_size(x) } n } Json::Obj(xs) => { let mut n = 0; for x in xs { n += x.0.len() as i64 + json_size(&x.1) } n } }
}
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2];
fn sha_block(h: &mut [u32; 8], b: &[u8]) {
    let mut w = [0u32; 64];
    for i in 0..16 { w[i] = (b[i * 4] as u32) << 24 | (b[i * 4 + 1] as u32) << 16 | (b[i * 4 + 2] as u32) << 8 | b[i * 4 + 3] as u32 }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ w[i - 15] >> 3;
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ w[i - 2] >> 10;
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }
    let mut s = *h;
    for i in 0..64 {
        let t1 = s[7].wrapping_add(s[4].rotate_right(6) ^ s[4].rotate_right(11) ^ s[4].rotate_right(25)).wrapping_add(s[4] & s[5] ^ !s[4] & s[6]).wrapping_add(K[i]).wrapping_add(w[i]);
        let t2 = (s[0].rotate_right(2) ^ s[0].rotate_right(13) ^ s[0].rotate_right(22)).wrapping_add(s[0] & s[1] ^ s[0] & s[2] ^ s[1] & s[2]);
        s[7] = s[6];
        s[6] = s[5];
        s[5] = s[4];
        s[4] = s[3].wrapping_add(t1);
        s[3] = s[2];
        s[2] = s[1];
        s[1] = s[0];
        s[0] = t1.wrapping_add(t2);
    }
    for i in 0..8 { h[i] = h[i].wrapping_add(s[i]) }
}
const fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 { let mut c = i as u32; let mut k = 0; while k < 8 { c = if c & 1 == 1 { 0xEDB88320 ^ c >> 1 } else { c >> 1 }; k += 1 } t[i] = c; i += 1 }
    t
}
static CRC: [u32; 256] = crc_table();
const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn to_base64(s: &[u8]) -> Vec<u8> {
    let mut o = vec![];
    for i in (0..s.len() - 2).step_by(3) {
        let v = (s[i] as usize) << 16 | (s[i + 1] as usize) << 8 | s[i + 2] as usize;
        o.push(B64[v >> 18]);
        o.push(B64[v >> 12 & 63]);
        o.push(B64[v >> 6 & 63]);
        o.push(B64[v & 63]);
    }
    o
}
fn from_base64(s: &[u8]) -> Vec<u8> {
    let mut back = [255u8; 256];
    for (i, c) in B64.iter().enumerate() { back[*c as usize] = i as u8 }
    let mut o = vec![];
    let mut v = 0u32;
    let mut bits = 0;
    for c in s {
        let d = back[*c as usize];
        if d == 255 { continue }
        v = v << 6 | d as u32;
        bits += 6;
        if bits >= 8 { bits -= 8; o.push((v >> bits) as u8) }
    }
    o
}
fn roman(mut n: i64) -> String {
    let mut o = String::new();
    for p in [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
        while n >= p.0 { o.push_str(p.1); n -= p.0 }
    }
    o
}
fn runs(s: &[u8]) -> Vec<u8> {
    let mut o = vec![];
    let mut i = 0;
    while i < s.len() {
        let mut j = i;
        while j < s.len() && s[j] == s[i] { j += 1 }
        o.push(s[i]);
        write!(o, "{}", j - i).unwrap();
        i = j;
    }
    o
}

// ---- data ----
fn bfs(g: &Vec<Vec<usize>>, from: usize) -> i64 {
    let mut far = vec![-1i64; g.len()];
    let mut q = VecDeque::new();
    far[from] = 0;
    q.push_back(from);
    let mut s = 0;
    while let Some(v) = q.pop_front() {
        s += far[v];
        for w in &g[v] { if far[*w] < 0 { far[*w] = far[v] + 1; q.push_back(*w) } }
    }
    s
}
fn dfs(g: &Vec<Vec<usize>>, v: usize, seen: &mut [bool], out: &mut Vec<i64>) {
    if seen[v] { return }
    seen[v] = true;
    for w in &g[v] { dfs(g, *w, seen, out) }
    out.push(v as i64);
}
fn dijkstra(g: &Vec<Vec<usize>>, from: usize) -> i64 {
    let mut far = vec![1i64 << 60; g.len()];
    let mut h = BinaryHeap::new();
    far[from] = 0;
    h.push(Reverse((0i64, from)));
    let mut s = 0;
    while let Some(Reverse((d, v))) = h.pop() {
        if d > far[v] { continue }
        s += d;
        for w in &g[v] {
            let e = d + ((v * 7 + w * 13) % 100) as i64 + 1;
            if e < far[*w] { far[*w] = e; h.push(Reverse((e, *w))) }
        }
    }
    s
}
#[derive(Clone, Copy)] struct Link { key: i64, val: i64, prev: i64, next: i64 }
struct Lru { at: M<i64, i64>, links: Vec<Link>, first: i64, last: i64, room: usize }
impl Lru {
    fn unlink(&mut self, i: i64) {
        let l = self.links[i as usize];
        if l.prev >= 0 { self.links[l.prev as usize].next = l.next } else { self.first = l.next }
        if l.next >= 0 { self.links[l.next as usize].prev = l.prev } else { self.last = l.prev }
    }
    fn to_front(&mut self, i: i64) {
        self.links[i as usize].prev = -1;
        self.links[i as usize].next = self.first;
        if self.first >= 0 { self.links[self.first as usize].prev = i } else { self.last = i }
        self.first = i;
    }
    fn get(&mut self, k: i64) -> Option<i64> {
        let i = *self.at.get(&k)?;
        self.unlink(i);
        self.to_front(i);
        Some(self.links[i as usize].val)
    }
    fn put(&mut self, k: i64, v: i64) {
        if self.links.len() < self.room {
            self.links.push(Link { key: k, val: v, prev: -1, next: -1 });
            let i = self.links.len() as i64 - 1;
            self.at.insert(k, i);
            self.to_front(i);
            return;
        }
        let i = self.last;
        self.unlink(i);
        self.at.remove(&self.links[i as usize].key);
        self.links[i as usize].key = k;
        self.links[i as usize].val = v;
        self.at.insert(k, i);
        self.to_front(i);
    }
}
#[derive(Clone, Copy)] enum Op { Push(i64), Load(usize), Store(usize), Plus, Minus, Less, Jump(usize), Unless(usize), Stop }
fn run_ops(code: &[Op], n: i64) -> i64 {
    let mut stack: Vec<i64> = vec![];
    let mut vars = [n, 0, 0, 0];
    let mut at = 0;
    loop {
        let op = code[at];
        at += 1;
        match op {
            Op::Push(v) => stack.push(v),
            Op::Load(i) => stack.push(vars[i]),
            Op::Store(i) => vars[i] = stack.pop().unwrap(),
            Op::Plus => { let b = stack.pop().unwrap(); let a = stack.pop().unwrap(); stack.push(a + b) }
            Op::Minus => { let b = stack.pop().unwrap(); let a = stack.pop().unwrap(); stack.push(a - b) }
            Op::Less => { let b = stack.pop().unwrap(); let a = stack.pop().unwrap(); stack.push((a < b) as i64) }
            Op::Jump(t) => at = t,
            Op::Unless(t) => if stack.pop().unwrap() == 0 { at = t },
            Op::Stop => return vars[1],
        }
    }
}
fn run_bytes(code: &[u8], n: i64) -> i64 {
    let mut r = [0i64; 16];
    r[0] = n;
    let mut at = 0;
    loop {
        let (op, a, b) = (code[at], (code[at + 1] & 15) as usize, (code[at + 2] & 15) as usize);
        at += 3;
        match op {
            0 => r[a] = r[a].wrapping_add(r[b]),
            1 => r[a] = r[a].wrapping_sub(r[b]),
            2 => r[a] = b as i64,
            3 => if r[a] != 0 { at = b * 3 },
            4 => r[a] ^= r[b],
            5 => r[a] = r[a].wrapping_mul(r[b]),
            6 => r[a] = r[a] >> 1,
            _ => return r[a],
        }
    }
}
#[derive(Clone)] struct Person { name: String, age: i64, city: String }
struct Node { key: i64, left: Option<Box<Node>>, right: Option<Box<Node>> }
fn add_node(t: &mut Option<Box<Node>>, k: i64) {
    match t {
        Some(n) => if k < n.key { add_node(&mut n.left, k) } else { add_node(&mut n.right, k) },
        None => *t = Some(Box::new(Node { key: k, left: None, right: None })),
    }
}
fn has_node(t: &Option<Box<Node>>, k: i64) -> bool {
    match t { Some(n) => if k == n.key { true } else if k < n.key { has_node(&n.left, k) } else { has_node(&n.right, k) }, None => false }
}
fn depth_of(t: &Option<Box<Node>>) -> i64 { match t { Some(n) => 1 + depth_of(&n.left).max(depth_of(&n.right)), None => 0 } }
#[derive(Clone, Copy)] struct Big { a: [i64; 32], n: i64 }
fn change(mut b: Big, k: i64) -> Big { b.a[(k & 31) as usize] += k; b.n += 1; b }
trait Group { fn none() -> Self; fn both(&self, other: &Self) -> Self; }
#[derive(Clone, Copy)] struct Most { v: i64 }
#[derive(Clone, Copy)] struct Sum { v: i64 }
impl Group for Most { fn none() -> Most { Most { v: -1 } } fn both(&self, o: &Most) -> Most { Most { v: self.v.max(o.v) } } }
impl Group for Sum { fn none() -> Sum { Sum { v: 0 } } fn both(&self, o: &Sum) -> Sum { Sum { v: self.v + o.v } } }
impl<A: Group, B: Group> Group for (A, B) { fn none() -> (A, B) { (A::none(), B::none()) } fn both(&self, o: &(A, B)) -> (A, B) { (self.0.both(&o.0), self.1.both(&o.1)) } }
fn fold_all<T: Group>(xs: &[T]) -> T { let mut s = T::none(); for x in xs { s = s.both(x) } s }
fn filter<T: Clone>(xs: &[T], f: impl Fn(&T) -> bool) -> Vec<T> { let mut o = vec![]; for x in xs { if f(x) { o.push(x.clone()) } } o }
fn map_all<T, R>(xs: &[T], f: impl Fn(&T) -> R) -> Vec<R> { let mut o = vec![]; for x in xs { o.push(f(x)) } o }
fn half(x: i64) -> Option<i64> { if x % 2 == 0 { Some(x / 2) } else { None } }
fn eighth(x: i64) -> Option<i64> { let a = half(x)?; let b = half(a)?; half(b) }
fn checked(x: i64) -> Result<i64, String> { if x % 1000 == 999 { Err(format!("bad number {x}")) } else { Ok(x + 1) } }
fn three(x: i64) -> Result<i64, String> { let a = checked(x)?; let b = checked(a)?; Ok(a + b) }
fn sum_halves(xs: &[i64]) -> i64 { if xs.len() <= 4 { let mut s = 0; for x in xs { s += x } return s } let m = xs.len() / 2; sum_halves(&xs[..m]) + sum_halves(&xs[m..]) }
fn merge_sort(xs: &mut [i64], room: &mut [i64], from: usize, to: usize) {
    if to - from <= 1 { return }
    let m = (from + to) / 2;
    merge_sort(xs, room, from, m);
    merge_sort(xs, room, m, to);
    let (mut i, mut j) = (from, m);
    for k in from..to {
        if j >= to || i < m && xs[i] <= xs[j] { room[k] = xs[i]; i += 1 } else { room[k] = xs[j]; j += 1 }
    }
    for k in from..to { xs[k] = room[k] }
}
fn quick(xs: &mut [i64], lo: i64, hi: i64) {
    if lo >= hi { return }
    let p = xs[((lo + hi) / 2) as usize];
    let (mut i, mut j) = (lo, hi);
    while i <= j {
        while xs[i as usize] < p { i += 1 }
        while xs[j as usize] > p { j -= 1 }
        if i <= j { xs.swap(i as usize, j as usize); i += 1; j -= 1 }
    }
    quick(xs, lo, j);
    quick(xs, i, hi);
}
fn insertion(xs: &mut [i64]) { for i in 1..xs.len() { let v = xs[i]; let mut j = i; while j > 0 && xs[j - 1] > v { xs[j] = xs[j - 1]; j -= 1 } xs[j] = v } }
fn root(p: &mut [usize], i: usize) -> usize { let mut x = i; while p[x] != x { p[x] = p[p[x]]; x = p[x] } x }
struct Trie { kids: [i32; 26], end: bool }
trait Beast { fn step(&mut self, by: i64) -> i64; }
struct Fast { at: i64 }
struct Slow { at: i64, tired: i64 }
impl Beast for Fast { fn step(&mut self, by: i64) -> i64 { self.at += by * 2; self.at } }
impl Beast for Slow { fn step(&mut self, by: i64) -> i64 { self.tired += 1; self.at += by - self.tired % 2; self.at } }

fn main() {
    let mut x = 88172645463325252u64;
    let nums: Vec<i64> = (0..100000).map(|_| (next(&mut x) >> 1) as i64).collect();
    let small: Vec<i64> = nums.iter().map(|v| v % 1000).collect();
    let bytes: Vec<u8> = nums.iter().map(|v| (v >> 8) as u8).collect();
    let letters: String = nums.iter().map(|v| (b'a' + (v % 26) as u8) as char).collect();
    let mut text = String::new();
    let some = ["the", "quick", "brown", "fox", "jumps", "over", "lazy", "dog"];
    for i in 0..20000 { if nums[i] % 9 == 8 { text += &format!("word{}", small[i]) } else { text += some[(nums[i] % 9) as usize] } text.push(if i % 12 == 11 { '\n' } else { ' ' }) }
    let (nums, small, bytes, letters, text) = (black_box(nums), black_box(small), black_box(bytes), black_box(letters), black_box(text));

    // ---- numbers ----
    measure("spectral norm", || (spectral(black_box(100)) * 1.0e9) as i64);
    let mut m: Vec<Vec<f64>> = vec![];
    for r in 0..100 { m.push((0..100).map(|c| if r == c { 100.0 } else { small[r * 100 + c] as f64 / 100.0 }).collect()) }
    let flat: Vec<f64> = black_box(m.concat());
    measure("lu lists of lists", || (lu(&m) * 1.0e6) as i64);
    measure("lu flat", || (lu_flat(&flat, black_box(100)) * 1.0e6) as i64);
    let far: Vec<i32> = small[..6400].iter().map(|v| *v as i32 + 1).collect();
    let far = black_box(far);
    measure("floyd warshall", || floyd(&far, black_box(80)));
    let m8: Vec<i8> = nums[..65536].iter().map(|v| (v >> 9) as i8).collect();
    let m8 = black_box(m8);
    measure("matrix vector i8", || { let mut o = vec![0; 256]; matvec8(&m8, &m8[..256], &mut o); let mut s = 0; for v in &o { s += *v as i64 } s });
    let mf: Vec<f32> = small[..65536].iter().map(|v| *v as f32).collect();
    let mf = black_box(mf);
    measure("matrix vector f32", || { let mut o = vec![0.0; 256]; matvec32(&mf, &mf[..256], &mut o); o[7] as i64 });
    measure("matrix 4x4 product", || { let mut a = M4 { m: [[0.5; 4]; 4] }; let mut b = a; for i in 0..4 { for j in 0..4 { a.m[i][j] = small[i * 4 + j] as f32 / 4000.0 } } for i in 0..5000 { b = b * a; b.m[i & 3][1] += 1.0 } (b.m[2][3] * 1000.0) as i64 });
    let balls: Vec<Ball> = (0..8).map(|i| Ball { at: V3 { x: small[i] as f64 / 200.0 - 2.5, y: small[i + 10] as f64 / 200.0 - 2.5, z: small[i + 20] as f64 / 200.0 }, r: 0.5 + i as f64 / 10.0, light: 1.0 }).collect();
    measure("ray tracing", || (rays(&balls) * 1.0e6) as i64);
    let cs: Vec<f64> = small[..2048].iter().map(|v| *v as f64 / 1000.0).collect();
    let sn: Vec<f64> = small[4000..6048].iter().map(|v| *v as f64 / 1000.0).collect();
    let (cs, sn) = (black_box(cs), black_box(sn));
    measure("fft 4096", || { let mut re = vec![]; for i in 0..4096 { re.push(small[i] as f64) } let mut im = vec![0.0; 4096]; fft(&mut re, &mut im, &cs, &sn); (re[5] + im[9]) as i64 });
    measure("mandelbrot f32", || mandel32(black_box(100)));
    measure("power mod", || { let mut s = 0; for v in &small[..2000] { s += powmod(*v as u64 + 2, 1000000005, 1000000007) } s as i64 });
    measure("factors", || { let mut s = 0; for i in 100000..black_box(101000) { s += factors(i) } s });
    measure("wrapping hash", || { let mut h = 0xcbf29ce484222325u64; for b in &bytes { h = (h ^ *b as u64).wrapping_mul(0x100000001b3) } (h >> 1) as i64 });
    measure("mix random", || { let (mut z, mut s) = (1u64, 0u64); for _ in 0..100000 { z = z.wrapping_add(0x9E3779B97F4A7C15); let mut y = z; y = (y ^ y >> 30).wrapping_mul(0xBF58476D1CE4E5B9); y = (y ^ y >> 27).wrapping_mul(0x94D049BB133111EB); s ^= y ^ y >> 31 } (s >> 1) as i64 });
    measure("convert numbers", || { let mut s = 0; for v in &small { let f = *v as f64 * 1.7; let g = f as f32; let i = g as i32; let b = i as u8; s += b as i64 + i as i16 as i64 } s });
    measure("convert f32 to u8", || { let mut o: Vec<u8> = Vec::with_capacity(65536); for v in &mf { o.push((v * 0.3).clamp(0.0, 255.0) as u8) } o[100] as i64 + o[65535] as i64 });

    // ---- puzzles ----
    measure("fannkuch 8", || fannkuch(black_box(8)));
    measure("queens 8", || { let n = black_box(8); let (mut a, mut b, mut c) = (vec![false; n], vec![false; 2 * n], vec![false; 2 * n + 1]); queens(&mut a, &mut b, &mut c, 0, n) });
    measure("sudoku", || { let mut b: Vec<u8> = "530070000600195000098000060800060003400803001700020006060000280000419005000080079".bytes().map(|c| c - b'0').collect(); let mut s = 0; sudoku(&mut b, 0, &mut s); s * 10 + b[80] as i64 });
    measure("permutations", || { let mut s = 0; let mut p = [1, 2, 3, 4, 5, 6, 7, 8]; permute(black_box(&mut p), 0, &mut |q| if q[0] < q[7] { s += q[3] }); s });
    let g: Vec<Vec<u8>> = (0..100).map(|r| (0..100).map(|c| (small[r * 100 + c] % 3 == 0) as u8).collect()).collect();
    measure("life wrapped", || { let mut o = g.clone(); for _ in 0..5 { o = life(&o) } total8(&o) });
    measure("life inner", || { let mut o = g.clone(); for _ in 0..20 { o = life_inner(&o) } total8(&o) });
    measure("levenshtein", || levenshtein(&letters.as_bytes()[..500], &letters.as_bytes()[500..1000]));
    measure("longest common part", || common_part(&letters.as_bytes()[..500], &letters.as_bytes()[500..1000]));
    measure("knapsack", || { let w: Vec<usize> = small[..100].iter().map(|v| (v % 50 + 1) as usize).collect(); knapsack(&w, &small[100..200], 1000) });
    measure("sieve bits", || sieve_bits(black_box(200000)));
    measure("hanoi", || hanoi(black_box(16), 0, 1, 2));
    measure("ackermann", || ack(2, black_box(300)));

    // ---- text ----
    let mut source = String::new();
    for i in 0..4000 { source += &format!("x{} = foo_{} * ({} + y) ", small[i], i % 10, small[i + 1]) }
    measure("tokenizer", || { let mut n = 0; for t in &tokens(&source) { n += match t { Token::Num(v) => *v as i64, Token::Name(s) => s.len() as i64, Token::Sign(c) => *c as i64 } } n });
    let mut sums = String::new();
    for i in 0..3000 { sums += &format!("{} * ({} + {i} * 3) / {} - ", small[i], small[i + 1], small[i + 2] + 1) }
    sums += "1";
    measure("expression parser", || { let mut r = Reader { s: sums.clone(), at: 0 }; match expression(&mut r) { Ok(v) => v, Err(_) => -1 } });
    let ex = grow_ex(11, &mut x);
    measure("expression tree", || { let mut s = 0; for i in 0..10 { s ^= eval(&ex, &[i, 2, 3, 4]) } s });
    let mut js = "[".to_string();
    for i in 0..1000 { js += &format!("{{\"id\": {i}, \"name\": \"item {}\", \"tags\": [\"a\", \"bc\\n\"], \"price\": {}.5, \"ok\": true, \"none\": null}},", small[i], small[i]) }
    js += "0]";
    measure("json read", || { let mut r = Reader { s: js.clone(), at: 0 }; json_size(&json_value(&mut r).unwrap()) });
    let tree = json_value(&mut Reader { s: js.clone(), at: 0 }).unwrap();
    measure("json write", || { let mut o = vec![]; json_write(&mut o, &tree); black_box(&o).len() as i64 });
    measure("sha256", || { let mut h = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19]; for i in 0..bytes.len() / 64 { sha_block(&mut h, &bytes[i * 64..i * 64 + 64]) } h[3] as i64 });
    measure("crc32 table", || { let mut c = 0xFFFFFFFFu32; for b in &bytes { c = CRC[((c ^ *b as u32) & 255) as usize] ^ c >> 8 } c as i64 });
    measure("base64 write", || { let o = to_base64(letters.as_bytes()); (o.len() + o[5] as usize) as i64 });
    let coded = to_base64(letters.as_bytes());
    measure("base64 read", || { let o = from_base64(&coded); (o.len() + o[5] as usize) as i64 });
    measure("caesar", || { let mut o = letters.as_bytes().to_vec(); for c in &mut o { if *c >= b'a' && *c <= b'z' { *c = (*c - b'a' + 3) % 26 + b'a' } } o[9] as i64 });
    measure("roman numbers", || { let mut n = 0; for i in 1..2000 { n += roman(i).len() } n as i64 });
    measure("run lengths", || runs(&letters.as_bytes()[..30000]).len() as i64);
    let lb = letters.as_bytes();
    measure("palindromes", || { let mut n = 0; for i in 0..50000 { let (mut a, mut b) = (i, i + 9); while a < b && lb[a] % 4 == lb[b] % 4 { a += 1; b -= 1 } if a >= b { n += 1 } } n });
    measure("word count map", || { let mut m: M<String, i64> = M::default(); for w in text.split_whitespace() { *m.entry(w.to_string()).or_insert(0) += 1 } let mut s = 0; for (k, v) in &m { s += k.len() as i64 * v } s });
    measure("letter counts", || { let mut c = [0i64; 256]; for b in text.bytes() { c[b as usize] += 1 } c[b'o' as usize] * 1000 + c[b'e' as usize] });
    measure("text classes", || { let (mut l, mut w, mut s) = (0, 0, false); for b in text.bytes() { if b == b'\n' { l += 1 } let sp = b == b' ' || b == b'\n'; if !sp && !s { w += 1 } s = !sp } l * 100000 + w });
    measure("count pieces of text", || { let mut m: M<String, i64> = M::default(); for i in 0..20000 { *m.entry(letters[i..i + 3].to_string()).or_insert(0) += 1 } m.len() as i64 });
    measure("walk characters", || { let mut n = 0; for c in text.chars() { if c.is_alphabetic() { n += c as i64 } } n });
    measure("text backwards", || { let b = text.as_bytes(); let mut o = vec![]; for i in 0..b.len() { o.push(b[b.len() - 1 - i]) } o[7] as i64 + o.len() as i64 });
    measure("format structs", || { let mut o = String::new(); for i in 0..3000 { let p = Person { name: "Ada".to_string(), age: i, city: "London".to_string() }; o += &format!("{} ({}) from {}: {}\n", p.name, p.age, p.city, i * 7) } o.len() as i64 });
    measure("sum of columns", || { let mut s = 0; for l in table_of(&nums).lines() { let p: Vec<&str> = l.split(',').collect(); s += p[1].parse::<i64>().unwrap() + p[2].len() as i64 } s });

    // ---- data ----
    let graph: Vec<Vec<usize>> = (0..5000).map(|i| (0..5).map(|k| (nums[i * 5 + k] % 5000) as usize).collect()).collect();
    measure("breadth first", || bfs(&graph, 0));
    measure("depth first", || { let mut seen = vec![false; 5000]; let mut o = vec![]; dfs(&graph, 0, &mut seen, &mut o); o[o.len() / 2] + o.len() as i64 });
    measure("dijkstra", || dijkstra(&graph, 0));
    measure("lru cache", || { let mut c = Lru { at: M::default(), links: vec![], first: -1, last: -1, room: 500 }; let mut s = 0; for v in &small[..50000] { if let Some(k) = c.get(*v) { s += k } else { c.put(*v, v * 2) } } s });
    let code = black_box(vec![Op::Push(0), Op::Store(1), Op::Load(2), Op::Load(0), Op::Less, Op::Unless(15), Op::Load(1), Op::Load(2), Op::Plus, Op::Store(1), Op::Load(2), Op::Push(1), Op::Plus, Op::Store(2), Op::Jump(2), Op::Stop, Op::Minus]);
    measure("stack machine", || run_ops(&code, 10000 + small[0] % 2));
    let byte_code: Vec<u8> = black_box(vec![2, 1, 1, 2, 2, 3, 0, 2, 0, 5, 2, 1, 4, 2, 0, 6, 2, 0, 1, 0, 1, 3, 0, 2, 7, 2, 0]);
    measure("byte code machine", || run_bytes(&byte_code, 20000 + small[0] % 2) & 0xffff);
    let people: Vec<Person> = (0..5000).map(|i| Person { name: format!("p{}", small[i]), age: small[i + 9] % 90, city: format!("c{}", i % 7) }).collect();
    measure("sort by name", || { let mut o = people.clone(); o.sort_unstable_by(|a, b| a.name.cmp(&b.name)); o[77].name.len() as i64 });
    measure("sort by age", || { let mut o: Vec<usize> = (0..5000).collect(); o.sort_unstable_by(|a, b| people[*a].age.cmp(&people[*b].age).then(a.cmp(b))); o[77] as i64 });
    measure("group by city", || { let mut m: M<String, Vec<i64>> = M::default(); for p in &people { m.entry(p.city.clone()).or_default().push(p.age) } let mut s = 0i64; for i in [0, 1, 2, 3, 4, 5, 6] { s = s * 31 + m[&format!("c{i}")].iter().sum::<i64>() } s });
    measure("box tree", || { let mut t = None; for v in &nums[..3000] { add_node(&mut t, *v) } let mut s = depth_of(&t); for v in &nums[1500..4500] { if has_node(&t, *v) { s += 100 } } s });
    measure("move big structs", || { let mut b = Big { a: [1; 32], n: 0 }; for v in &small[..20000] { b = change(b, *v) } b.a[3] + b.n });
    measure("copy big structs", || { let mut o = vec![]; for v in &small[..2000] { o.push(Big { a: [*v; 32], n: *v }) } let mut s = 0; for i in 0..2000 { let c = o[small[i] as usize]; s += c.a[(small[i] & 31) as usize] + c.n } s });
    let pairs: Vec<(Most, Sum)> = small.iter().map(|v| (Most { v: *v }, Sum { v: *v })).collect();
    measure("generic fold", || { let r = fold_all(&pairs); r.0.v + r.1.v });
    measure("filter and map", || { let o = map_all(&filter(&small, |v| v % 3 == 0), |v| v * 2); o.iter().sum() });
    let plus = small[1];
    let steps: Vec<Box<dyn Fn(i64) -> i64>> = black_box(vec![Box::new(move |v| v + plus), Box::new(|v| v.wrapping_mul(3)), Box::new(|v| v ^ 5), Box::new(|v| v - 1)]);
    measure("list of functions", || { let mut v = 1; for i in 0..100000 { v = steps[i & 3](v) } v });
    measure("option chain", || { let mut s = 0; for v in &small { s += eighth(*v).unwrap_or(1) } s });
    measure("result chain", || { let mut s = 0; for v in &small { match three(*v) { Ok(k) => s += k, Err(e) => s += e.len() as i64 } } s });
    measure("slices recursive", || sum_halves(&small));
    measure("merge sort", || { let mut o = nums[..black_box(20000)].to_vec(); let mut room = vec![0; 20000]; merge_sort(&mut o, &mut room, 0, 20000); o[77] & 0xffff });
    measure("quick sort", || { let mut o = nums[..black_box(20000)].to_vec(); quick(&mut o, 0, 19999); o[77] & 0xffff });
    measure("insertion sort", || { let mut o = nums[..black_box(1000)].to_vec(); insertion(&mut o); o[77] & 0xffff });
    measure("first match", || { let mut s = 0; for k in 0..500 { for (i, v) in small[k..].iter().enumerate() { if *v == k as i64 { s += i as i64; break } } } s });
    measure("two sum map", || { let mut m: M<i64, i64> = M::default(); let mut s = 0; for (i, v) in small[..20000].iter().enumerate() { if let Some(k) = m.get(&(1000 - v)) { s += i as i64 - k } m.insert(*v, i as i64); } s });
    measure("union find", || { let mut p: Vec<usize> = (0..20000).collect(); let mut c = 20000; for i in 0..20000 { let a = root(&mut p, (nums[i] % 20000) as usize); let b = root(&mut p, (nums[i + 20000] % 20000) as usize); if a != b { p[a] = b; c -= 1 } } c });
    measure("trie", || { let mut t = vec![Trie { kids: [0; 26], end: false }]; for i in 0..3000 { let mut at = 0; for c in &lb[i * 5..i * 5 + 5] { let k = (c - b'a') as usize; if t[at].kids[k] == 0 { t[at].kids[k] = t.len() as i32; t.push(Trie { kids: [0; 26], end: false }) } at = t[at].kids[k] as usize } t[at].end = true } t.len() as i64 });
    measure("change through interface", || { let mut s = 0; let mut b: Vec<Box<dyn Beast>> = vec![]; for v in &small[..1000] { if v % 2 == 0 { b.push(Box::new(Fast { at: *v })) } else { b.push(Box::new(Slow { at: *v, tired: 0 })) } } for k in 0..20 { for a in &mut b { s += a.step(k) } } s });
    measure("points in a map", || { let mut m: M<(i64, i64), i64> = M::default(); for i in 0..20000 { *m.entry((small[i] % 100, small[i + 1] % 100)).or_insert(0) += 1 } let mut s = 0; for p in [(1, 1), (2, 5), (99, 98)] { s = s * 100 + *m.get(&p).unwrap_or(&7) } s });
    measure("transpose", || { let mut o = vec![0.0f32; 65536]; for r in 0..256 { for c in 0..256 { o[c * 256 + r] = mf[r * 256 + c] } } o[257] as i64 });
    measure("blur bytes", || { let mut o = bytes.clone(); for i in 1..bytes.len() - 1 { o[i] = ((bytes[i - 1] as i32 + bytes[i] as i32 * 2 + bytes[i + 1] as i32) / 4) as u8 } o[77] as i64 });
    measure("grey picture", || { let mut o = vec![0u8; bytes.len() / 4]; for i in 0..o.len() { o[i] = ((bytes[i * 4] as u32 * 77 + bytes[i * 4 + 1] as u32 * 150 + bytes[i * 4 + 2] as u32 * 29) >> 8) as u8 } o[77] as i64 });

    // ---- output, files and threads ----
    let out = || std::io::BufWriter::new(std::io::stdout().lock());
    measure("many small prints", || { let mut w = out(); for i in 0..20000 { writeln!(w, "{}", small[i]).unwrap() } w.flush().unwrap(); 0 });
    measure("many formatted prints", || { let mut w = out(); for i in 0..10000 { writeln!(w, "line {i}: {} of {}", small[i], nums[i]).unwrap() } w.flush().unwrap(); 0 });
    let path = "programs.tmp";
    std::fs::write(path, &text).unwrap();
    measure("numbers from lines", || { let f = BufReader::new(std::fs::File::open(path).unwrap()); let mut n = 0; for l in f.lines() { for w in l.unwrap().split_whitespace() { n += w.len() } } n as i64 });
    measure("many small messages", || { let (s, r) = mpsc::channel(); let t = std::thread::spawn(move || for i in 0..20000 { s.send(format!("m{i}")).unwrap() }); let mut n = 0; for v in r { n += v.len() } t.join().unwrap(); n as i64 });
    measure("ask and answer", || { let (q, q2) = mpsc::channel(); let (a2, a) = mpsc::channel(); let t = std::thread::spawn(move || for v in q2 { a2.send(v + 1).unwrap() }); let mut n = 0; for i in 0..2000i64 { q.send(i).unwrap(); n += a.recv().unwrap() } drop(q); t.join().unwrap(); n });
}
fn hanoi(n: i64, a: i64, b: i64, c: i64) -> i64 { if n == 0 { 0 } else { hanoi(n - 1, a, c, b) + (a * 3 + b) + hanoi(n - 1, c, b, a) } }
fn ack(m: i64, n: i64) -> i64 { if m == 0 { n + 1 } else if n == 0 { ack(m - 1, 1) } else { ack(m - 1, ack(m, n - 1)) } }
fn table_of(nums: &[i64]) -> String { let mut o = String::new(); for i in 0..3000 { o += &format!("{i},{},abc\n", nums[i] % 100000) } o }
