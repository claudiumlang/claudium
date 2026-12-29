// The same as sorts.cld.
use std::hint::black_box;
use std::time::Instant;
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Item { key: i64, id: i64, a: f64, b: f64 }
fn next(x: &mut u64) -> u64 {
    *x ^= *x << 13;
    *x ^= *x >> 7;
    *x ^= *x << 17;
    *x
}
fn number(kind: &str, v: u64, r: u64, i: i64, n: i64) -> i64 {
    match kind {
        "random" => v as i64,
        "sorted" => i << 20,
        "reversed" => (n - i) << 20,
        "near1" => if r % 100 == 0 { (v % ((n as u64) << 20)) as i64 } else { i << 20 },
        "near5" => if r % 20 == 0 { (v % ((n as u64) << 20)) as i64 } else { i << 20 },
        "far1" => if r % 100 == 0 { v as i64 } else { i << 20 },
        "jitter" => (i << 10) + (v % 8000) as i64,
        "tail" => if i > n - 2 - n / 100 { (v % ((n as u64) << 20)) as i64 } else { i << 20 },
        "saw" => (i % (n / 8 + 1)) << 20,
        "few" => (v % 10) as i64,
        "two" => (v % 2) as i64,
        "skew" => v as i64 >> (r % 64),
        "zipf" => 1000000 / (1 + (v % 1000000) as i64),
        _ => 0,
    }
}
fn word(from: u64, n: i64) -> String {
    let mut x = from | 1;
    let mut s = String::new();
    for _ in 0..n { s.push((b'a' + (next(&mut x) >> 20) as u8 % 26) as char) }
    s
}
fn text(kind: &str, v: u64, r: u64, i: i64, _n: i64) -> String {
    match kind {
        "words" => word(v, 4 + (r % 9) as i64),
        "digits" => format!("{}", v % 1000000000),
        "paths" => format!("/home/shared/projects/{}/source/{}", word(r % 7 + 1, 6), word(v, 8)),
        "fewtexts" => word(v % 10 + 1, 9),
        "long" => format!("The same start of forty letters for all: {}", word(v, 100)),
        "near" => if r % 100 == 0 { format!("{}", v % 90000000 + 10000000) } else { format!("{}", i * 80 + 10000000) },
        "sortedtexts" => format!("{}", i + 10000000),
        _ => String::new(),
    }
}
fn run<T: Clone>(kind: &str, name: &str, n: i64, all: i64, rounds: i64, make: impl Fn(u64, u64, i64) -> T, sort: impl Fn(&mut [T])) {
    let k = (all / n).max(1);
    let mut x: u64 = 88172645463325252;
    let mut lists: Vec<Vec<T>> = vec![];
    for _ in 0..k {
        let mut xs = vec![];
        for i in 0..n {
            let v = next(&mut x);
            let r = next(&mut x) >> 11;
            xs.push(make(v, r, i));
        }
        lists.push(xs);
    }
    let mut best = 1.0e9f64;
    for _ in 0..if n > 100000 { 3 } else { rounds } {
        let mut mine = lists.clone();
        let t = Instant::now();
        for xs in &mut mine { sort(xs) }
        best = best.min(t.elapsed().as_secs_f64());
        black_box(&mine);
    }
    println!("{kind} {name}\t{n}\t{:.2}", best * 1.0e9 / (n * k) as f64);
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let wanted = args.get(1).map_or("", |s| s);
    let on = |name: String| name.contains(wanted);
    for n in [10, 20, 50, 100, 300, 600, 1000, 3000, 10000, 30000, 100000, 1000000] {
        if args.len() > 2 && args[2] != n.to_string() { continue }
        for o in ["random", "sorted", "reversed", "near1", "near5", "far1", "jitter", "tail", "saw", "few", "two", "skew", "zipf"] {
            if on(format!("i64 {o}")) { run("i64", o, n, 20000, 7, |v, r, i| number(o, v, r, i, n), |xs| xs.sort_unstable()) }
            if on(format!("i32 {o}")) {
                run("i32", o, n, 20000, 7, |v, r, i| { let v = number(o, v, r, i, n); if v as i32 as i64 == v { v as i32 } else { (v >> 32) as i32 } }, |xs| xs.sort_unstable())
            }
            if n <= 100000 && on(format!("f64 {o}")) {
                run("f64", o, n, 20000, 7, |v, r, i| {
                    let v = number(o, v, r, i, n);
                    if r % 1000 == 1 { f64::NAN } else if r % 1000 == 2 { -0.0 } else { v as f64 / 1024.0 }
                }, |xs| xs.sort_unstable_by(|a, b| a.total_cmp(b)))
            }
            if n <= 100000 && on(format!("struct {o}")) {
                run("struct", o, n, 20000, 7, |v, r, i| Item { key: number(o, v, r, i, n), id: i, a: 0.5, b: 1.5 }, |xs| xs.sort_unstable_by(|p, q| p.key.cmp(&q.key)))
            }
        }
        for o in ["words", "digits", "paths", "fewtexts", "long", "near", "sortedtexts"] {
            if on(format!("text {o}")) && n <= 100000 { run("text", o, n, 10000, 5, |v, r, i| text(o, v, r, i, n), |xs| xs.sort_unstable()) }
        }
    }
}
