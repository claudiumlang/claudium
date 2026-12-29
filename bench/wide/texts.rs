// Many small measurements, the same in both languages; see run.sh.
use std::collections::*;
use std::time::Instant;
use std::hint::black_box;
fn measure(name: &str, mut work: impl FnMut() -> i64) {
    if let Some(o) = std::env::args().nth(1) { if !name.contains(&o) { return } }
    let (mut best, mut spent, mut sum, mut runs) = (1e9f64, 0.0, 0, 0);
    while runs < 3 || spent < 0.12 && runs < 1000 {
        let t = Instant::now();
        sum = black_box(work());
        let d = t.elapsed().as_secs_f64();
        best = best.min(d); spent += d; runs += 1;
    }
    println!("{name}\t{:.2}\t{sum}", best * 1e6);
}
fn next(x: &mut u64) -> u64 { *x ^= *x << 13; *x ^= *x >> 7; *x ^= *x << 17; *x }
fn sf(xs: &[f64], f: impl Fn(f64) -> f64) -> i64 { let mut s = 0.0; for v in xs { s += f(*v) } (s * 1000.0) as i64 }
use std::io::*; use std::fmt::Write as W2; use std::sync::*;
fn main() {
    let mut x = 88172645463325252u64;
    let mut nums: Vec<i64> = vec![];
    for _ in 0..100000 { nums.push((next(&mut x) >> 1) as i64) }
    let small: Vec<i64> = nums.iter().map(|v| v % 1000).collect();
    let fs: Vec<f64> = nums.iter().map(|v| (v % 1000003) as f64 / 1000.0).collect();
    let mut text = String::new();
    for v in &small { write!(text, "word{v} ").unwrap(); if v % 10 == 0 { text.push('\n') } }
    let mut mixed = String::new();
    for v in &small { if v % 5 == 0 { mixed.push('é') } else if v % 7 == 0 { mixed.push('日') } else { mixed.push((b'a' + (v % 26) as u8) as char) } }
    let ints: Vec<String> = nums.iter().map(|v| v.to_string()).collect();
    let ismall: Vec<String> = small.iter().map(|v| v.to_string()).collect();
    let floats: Vec<String> = fs[..20000].iter().map(|v| v.to_string()).collect();
    let u: Vec<f64> = fs.iter().map(|v| v / 1000.1).collect();
    let (text, mixed, nums, fs) = (black_box(text), black_box(mixed), black_box(nums), black_box(fs));

    measure("text append bytes", || { let mut s = String::new(); for _ in 0..100000 { s.push('a') } black_box(&s).len() as i64 });
    measure("text append str", || { let mut s = String::new(); for _ in 0..100000 { s.push_str("hello") } black_box(&s).len() as i64 });
    measure("text concat 3", || { let mut n = 0; let a = black_box("alpha".to_string()); let b = black_box("beta".to_string()); for _ in 0..50000 { let c = a.clone() + "-" + &b; n += black_box(&c).len() } n as i64 });
    measure("text copy", || { let mut n = 0; for s in &ints { let c = s.clone(); n += black_box(&c).len() } n as i64 });
    measure("text count byte", || { let mut n = 0; for c in text.bytes() { if c == b'w' { n += 1 } } n });
    measure("text find word", || text.find("word1000").is_none() as i64);
    measure("text find rare byte", || text.contains("#") as i64);
    measure("text find common start", || text.contains("word99x") as i64);
    measure("text split", || text.split(" ").map(|s| s.to_string()).collect::<Vec<_>>().len() as i64);
    measure("text words", || text.split_ascii_whitespace().map(|s| s.to_string()).collect::<Vec<_>>().len() as i64);
    measure("text lines", || text.lines().map(|s| s.to_string()).collect::<Vec<_>>().len() as i64);
    measure("text join", || ints.join(", ").len() as i64);
    measure("text replace", || text.replace("word1", "W").len() as i64);
    measure("text upper", || std::hint::black_box(text.to_ascii_uppercase()).len() as i64);
    measure("text trim", || { let mut n = 0; for s in &ints { n += black_box(s.trim().to_string()).len() } n as i64 });
    measure("text repeat", || std::hint::black_box(std::hint::black_box("abc").repeat(100000)).len() as i64);
    measure("text starts_with", || { let mut n = 0; for s in &ints { if s.starts_with("12") { n += 1 } } n });
    measure("text equal", || { let mut n = 0; for i in 1..ints.len() { if ints[i] == ints[i - 1] { n += 1 } } n });
    measure("text less", || { let mut n = 0; for i in 1..ints.len() { if ints[i] < ints[i - 1] { n += 1 } } n });
    measure("num parse int", || { let mut n = 0; for s in &ints { n ^= s.parse::<i64>().unwrap() } n });
    measure("num parse int small", || { let mut n = 0; for s in &ismall { n += s.parse::<i64>().unwrap() } n });
    measure("num parse float", || { let mut n = 0.0; for s in &floats { n += s.parse::<f64>().unwrap() } n as i64 });
    measure("num format int", || { let mut n = 0; for v in &nums { n += black_box(v.to_string()).len() } n as i64 });
    measure("num format small", || { let mut n = 0; for v in &small { n += black_box(v.to_string()).len() } n as i64 });
    measure("num format float", || { let mut n = 0; for v in &fs[..20000] { n += black_box(format!("{v:?}")).len() } n as i64 });
    measure("num format float full", || { let mut n = 0; for v in &u[..20000] { n += black_box(format!("{v}")).len() } n as i64 });
    measure("num format fixed", || { let mut n = 0; for v in &fs[..20000] { n += black_box(format!("{v:.2}")).len() } n as i64 });
    measure("num format hex", || { let mut n = 0; for v in &nums { n += black_box(format!("{v:x}")).len() } n as i64 });
    measure("num format several", || { let mut n = 0; for v in &small { n += black_box(format!("a {v} b {} c {v:>8}", v + 1)).len() } n as i64 });
    measure("uni chars", || { let mut n = 0; let c: Vec<char> = mixed.chars().collect(); for c in &black_box(c) { n += *c as i64 } n });
    measure("uni count", || mixed.chars().count() as i64);
    measure("uni valid", || std::str::from_utf8(black_box(mixed.as_bytes())).is_ok() as i64);
    measure("uni valid ascii", || std::str::from_utf8(black_box(text.as_bytes())).is_ok() as i64);
    measure("uni upper", || mixed.to_uppercase().len() as i64);
    measure("math sin", || sf(&fs, f64::sin));
    measure("math cos", || sf(&fs, f64::cos));
    measure("math tan", || sf(&fs, f64::tan));
    measure("math asin", || sf(&u, f64::asin));
    measure("math acos", || sf(&u, f64::acos));
    measure("math atan", || sf(&fs, f64::atan));
    measure("math exp", || sf(&u, f64::exp));
    measure("math ln", || sf(&u, |v| (v + 0.1).ln()));
    measure("math log2", || sf(&u, |v| (v + 0.1).log2()));
    measure("math log10", || sf(&u, |v| (v + 0.1).log10()));
    measure("math pow", || sf(&u, |v| (v + 1.0).powf(2.7)));
    measure("math hypot", || sf(&fs, |v| v.hypot(3.0)));
    measure("math atan2", || sf(&fs, |v| v.atan2(3.0)));
    measure("math sqrt floor", || sf(&fs, |v| v.sqrt().floor()));
    measure("math round", || sf(&fs, |v| v.round()));
    measure("math float to int", || { let mut n = 0; for v in &fs { n += *v as i64 } n });
    measure("math f64 min max", || { let (mut a, mut b) = (1.0e9f64, 0.0f64); for v in &fs { a = a.min(*v); b = b.max(*v) } (a + b) as i64 });
    measure("math clamp", || { let mut n = 0; for v in &small { n += (*v).clamp(100, 900) } n });
    let path = "data.tmp";
    std::fs::write(path, &text).unwrap();
    measure("file write 1 MB", || { std::fs::write("data.tmp2", &text).unwrap(); text.len() as i64 });
    measure("file read 1 MB", || std::fs::read_to_string(path).unwrap().len() as i64);
    measure("file read lines", || { let f = BufReader::new(std::fs::File::open(path).unwrap()); let mut n = 0; for l in f.lines() { n += l.unwrap().len() } n as i64 });
    measure("file many opens", || { let mut n = 0; for _ in 0..300 { n += std::fs::read_to_string("/proc/self/comm").unwrap().len() } (n > 0) as i64 });
    measure("thread spawn wait", || { let mut n = 0; for i in 0..100 { n += std::thread::spawn(move || i).join().unwrap() } n });
    measure("thread 8 at once", || { let ts: Vec<_> = (0..8i64).map(|i| std::thread::spawn(move || { let mut s = 0; for k in 0..100000 { s ^= k * i } s })).collect(); ts.into_iter().map(|t| t.join().unwrap()).sum() });
    measure("thread channel", || { let (s, r) = mpsc::channel(); let t = std::thread::spawn(move || for i in 0..50000i64 { s.send(i).unwrap() }); let mut n = 0; for v in r { n += v } t.join().unwrap(); n });
    measure("thread lock alone", || { let s = Arc::new(Mutex::new(0i64)); for i in 0..100000 { *s.lock().unwrap() += i } let v = *s.lock().unwrap(); v });
    measure("thread lock 4", || { let s = Arc::new(Mutex::new(0i64)); let ts: Vec<_> = (0..4).map(|_| { let q = s.clone(); std::thread::spawn(move || for k in 0..20000 { *q.lock().unwrap() += k }) }).collect(); for t in ts { t.join().unwrap() } let v = *s.lock().unwrap(); v });
    measure("process run", || std::process::Command::new("/usr/bin/true").output().unwrap().stdout.len() as i64);
}
