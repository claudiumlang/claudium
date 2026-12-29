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
#[allow(dead_code)] #[derive(Clone)] struct P { a: i64, b: f64, name: String }
#[allow(dead_code)] #[derive(Clone, Copy)] struct Q { a: i64, b: i64, c: i64, d: i64 }
enum Shape { Circle(f64), Square(f64), Rect(f64, f64), Empty }
use Shape::*;
fn area(s: &Shape) -> f64 { match s { Circle(r) => r * r * 3.0, Square(a) => a * a, Rect(a, b) => a * b, Empty => 0.0 } }
trait Animal { fn weight(&self) -> i64; }
struct Cat { w: i64 } struct Dog { w: i64 }
impl Animal for Cat { fn weight(&self) -> i64 { self.w + 1 } }
impl Animal for Dog { fn weight(&self) -> i64 { self.w * 2 } }
enum Tree { Leaf, Node(Box<Tree>, i64, Box<Tree>) }
fn tree_add(t: &mut Tree, v: i64) {
    if let Tree::Node(l, x, r) = t { if v < *x { tree_add(l, v) } else { tree_add(r, v) } return }
    *t = Tree::Node(Box::new(Tree::Leaf), v, Box::new(Tree::Leaf));
}
fn tree_sum(t: &Tree) -> i64 { match t { Tree::Leaf => 0, Tree::Node(l, x, r) => tree_sum(l).wrapping_add(*x).wrapping_add(tree_sum(r)) } }
fn fib(n: i64) -> i64 { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }
fn gcd(mut a: i64, mut b: i64) -> i64 { while b != 0 { let t = a % b; a = b; b = t } a }
#[derive(Default, Clone, Copy)] struct Fx(u64);
impl std::hash::Hasher for Fx {
    fn finish(&self) -> u64 { self.0 ^ self.0 >> 32 }
    fn write(&mut self, b: &[u8]) { let mut c = b.chunks_exact(8); for w in &mut c { self.write_u64(u64::from_le_bytes(w.try_into().unwrap())) } let mut l = 0; for x in c.remainder() { l = l << 8 | *x as u64 } self.write_u64(l) }
    fn write_u8(&mut self, x: u8) { self.write_u64(x as u64) }
    fn write_u64(&mut self, x: u64) { self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x9E3779B97F4A7C15) }
    fn write_i64(&mut self, x: i64) { self.write_u64(x as u64) }
}
type M<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<Fx>>;
fn main() {
    let mut x = 88172645463325252u64;
    let mut nums: Vec<i64> = vec![];
    for _ in 0..100000 { nums.push((next(&mut x) >> 1) as i64) }
    let small: Vec<i64> = nums.iter().map(|v| v % 1000).collect();
    let fs: Vec<f64> = nums.iter().map(|v| (v % 1000003) as f64 / 1000.0).collect();
    let bytes: String = nums.iter().map(|v| (b'a' + (v % 26) as u8) as char).collect();
    let (nums, small, fs, bytes) = (black_box(nums), black_box(small), black_box(fs), black_box(bytes));

    measure("list push 100k", || { let mut o = vec![]; for i in 0..100000i64 { o.push(i) } black_box(&o); o.len() as i64 });
    measure("list push reserved 100k", || { let mut o = Vec::with_capacity(100000); for i in 0..100000i64 { o.push(i) } black_box(&o); o.len() as i64 });
    measure("list push pop", || { let mut o = vec![]; let mut s = 0; for i in 0..100000i64 { o.push(i); if i % 3 == 0 { s += o.pop().unwrap() } } s + o.len() as i64 });
    measure("list push struct 40k", || { let mut o = vec![]; for i in 0..40000i64 { o.push(Q { a: i, b: 1, c: 2, d: 3 }) } black_box(&o); o.len() as i64 });
    measure("list copy 100k", || { let o = nums.clone(); black_box(&o)[77] });
    measure("list copy of strings", || { let w: Vec<String> = "the quick brown fox jumps over the lazy dog again and again and again".split_whitespace().map(|s| s.to_string()).collect(); let mut n = 0; for _ in 0..500 { n += black_box(w.clone()).len() } n as i64 });
    measure("list sum ints", || nums.iter().fold(0i64, |a, b| a.wrapping_add(*b)));
    measure("list loop sum", || { let mut s = 0i64; for v in &nums { s = s.wrapping_add(*v) } s });
    measure("list index sum", || { let mut s = 0i64; for i in 0..nums.len() { s = s.wrapping_add(nums[i]) } s });
    measure("list loop filter", || { let mut s = 0i64; for v in &nums { if v & 1 == 0 { s = s.wrapping_add(*v) } } s });
    measure("list max", || { let mut m = 0; for v in &nums { m = m.max(*v) } m });
    measure("list index_of last", || nums.iter().position(|v| *v == nums[99999]).unwrap() as i64);
    measure("list contains bytes", || bytes.contains("#") as i64);
    measure("list reverse 100k", || { let mut o = nums.clone(); for _ in 0..10 { o.reverse(); black_box(&mut o); } o[0] });
    measure("list insert front 3k", || { let mut o = vec![]; for i in 0..3000i64 { o.insert(0, i) } o[0] });
    measure("list remove front 3k", || { let mut o = nums[..3000].to_vec(); let mut s = 0; while o.len() > 0 { s ^= o.remove(0) } s });
    measure("list extend", || { let mut o: Vec<i64> = vec![]; for i in 0..1000 { o.extend_from_slice(&nums[i..i + 100]) } black_box(&o); o.len() as i64 });
    measure("list equal", || { let o = nums.clone(); let mut n = 0; for _ in 0..10 { if *black_box(&o) == nums { n += 1 } } n });
    measure("list new filled", || { let mut n = 0; for i in 0..100i64 { let o = vec![i; 10000]; n += black_box(&o)[5] } n });
    measure("list of lists", || { let mut o: Vec<Vec<i64>> = vec![]; for i in 0..1000 { o.push(vec![i; 100]) } let mut s = 0; for r in &o { for v in r { s += v } } s });
    measure("list window max", || { let mut m = 0; for i in 1..nums.len() - 1 { m = m.max(nums[i - 1] / 2 + nums[i] / 4 + nums[i + 1] / 8) } m });
    measure("list prefix sums", || { let mut o = small.clone(); for i in 1..o.len() { o[i] += o[i - 1] } o[99999] });
    measure("list binary search", || { let mut s = 0; for q in 0..20000 { let want = q * 5; let (mut lo, mut hi) = (0usize, 100000usize); while lo < hi { let m = (lo + hi) / 2; if small[m] + (m as i64) * 1000 < want { lo = m + 1 } else { hi = m } } s += lo as i64 } s });
    measure("list histogram", || { let mut h = vec![0i64; 1000]; for v in &small { h[*v as usize] += 1 } h[7] });
    measure("list sort 1000 small ones", || { let mut s = 0; for i in 0..1000 { let mut o = nums[i * 20..i * 20 + 20].to_vec(); o.sort_unstable(); s ^= o[3] } s });
    measure("list sort_by struct", || { let mut o: Vec<Q> = nums[..20000].iter().map(|v| Q { a: *v, b: 1, c: 2, d: 3 }).collect(); o.sort_unstable_by(|p, q| p.a.cmp(&q.a)); o[100].a });
    measure("list sort strings", || { let mut o: Vec<String> = nums[..10000].iter().map(|v| format!("{v}")).collect(); o.sort_unstable(); o[5].len() as i64 });
    measure("list dot f64", || fs.iter().zip(&fs).map(|(a, b)| a * b).sum::<f64>() as i64);
    measure("list f64 scale", || { let mut o = fs.clone(); for _ in 0..10 { for v in &mut o { *v = *v * 1.0001 + 0.5 } black_box(&mut o); } o[9] as i64 });
    measure("list clear and refill", || { let mut o = vec![]; for _ in 0..100 { o.clear(); for i in 0..1000i64 { o.push(i) } black_box(&o); } o.len() as i64 });
    measure("matrix 2d index", || { let mut g = vec![vec![1i64; 200]; 200]; for r in 1..199 { for c in 1..199 { g[r][c] = g[r - 1][c] + g[r][c - 1] & 0xffff } } g[198][198] });

    measure("map int insert 100k", || { let mut m: M<i64, i64> = M::default(); for v in &nums { m.insert(*v, 1); } m.len() as i64 });
    let mut big: M<i64, i64> = M::default();
    for (i, v) in nums.iter().enumerate() { big.insert(*v, i as i64); }
    measure("map int get hit", || { let mut s = 0; for v in &nums { if let Some(i) = big.get(v) { s += i } } s });
    measure("map int get miss", || { let mut s = 0; for v in &nums { if big.contains_key(&(v.wrapping_add(1))) { s += 1 } } s });
    measure("map int count", || { let mut m: M<i64, i64> = M::default(); for v in &small { *m.entry(*v).or_insert(0) += 1 } m.len() as i64 });
    measure("map int delete", || { let mut m = big.clone(); let mut s = 0; for v in &nums[..50000] { if let Some(i) = m.remove(v) { s += i } } s });
    measure("map iterate", || { let mut s = 0; for v in big.values() { s += v } s });
    let keys: Vec<String> = nums[..20000].iter().map(|v| format!("key/{}", v % 100000)).collect();
    let mut bs: M<String, i64> = M::default();
    for k in &keys { bs.insert(k.clone(), 1); }
    measure("map str insert", || { let mut m: M<String, i64> = M::default(); for k in &keys { m.insert(k.clone(), 1); } m.len() as i64 });
    measure("map str get", || { let mut s = 0; for k in &keys { s += bs.get(k).copied().unwrap_or(0) } s });
    measure("set add 100k", || { let mut m: HashSet<i64, std::hash::BuildHasherDefault<Fx>> = Default::default(); for v in &small { m.insert(*v); } m.len() as i64 });
    measure("sorted insert 100k", || { let mut m = BTreeMap::new(); for v in &nums { m.insert(*v, 1i64); } m.len() as i64 });
    let mut so = BTreeMap::new();
    for (i, v) in nums.iter().enumerate() { so.insert(*v, i as i64); }
    measure("sorted get", || { let mut s = 0; for v in &nums { if let Some(i) = so.get(v) { s += i } } s });
    measure("sorted iterate", || { let mut s = 0i64; for (k, v) in &so { s = s.wrapping_add(k ^ v) } s });
    measure("sorted next after", || { let mut s = 0; for v in &nums[..20000] { if let Some(p) = so.range(v + 1..).next() { s ^= p.0 } } s });
    measure("sorted insert ascending", || { let mut m = BTreeMap::new(); for i in 0..100000i64 { m.insert(i, 1i64); } m.len() as i64 });
    measure("sorted delete", || { let mut m = so.clone(); let mut s = 0; for v in &nums[..50000] { if let Some(i) = m.remove(v) { s += i } } s });
    measure("sorted copy", || { let m = so.clone(); black_box(&m).len() as i64 });
    measure("sorted str insert", || { let mut m = BTreeMap::new(); for k in &keys { m.insert(k.clone(), 1i64); } m.len() as i64 });
    measure("queue in out", || { let mut q = VecDeque::new(); let mut s = 0; for i in 0..100000i64 { q.push_back(i); if i > 50 { s += q.pop_front().unwrap() } } s });
    measure("heap push pop", || { let mut h = BinaryHeap::new(); for v in &nums[..50000] { h.push(std::cmp::Reverse(*v)) } let mut s = 0i64; while let Some(v) = h.pop() { s = s.wrapping_mul(3) ^ v.0 } s });

    measure("fib 27", || fib(black_box(27)));
    measure("gcd", || { let mut s = 0; for i in 1..50000 { s += gcd(nums[i], nums[i - 1]) } s });
    measure("collatz", || { let mut s = 0; for i in 1..10000i64 { let mut n = i; while n != 1 { n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 }; s += 1 } } s });
    measure("div by constant", || { let mut s = 0i64; for v in &nums { s = s.wrapping_add(v / 7 + v % 10) } s });
    measure("div by variable", || { let mut s = 0; for v in &small { s += 1000000007 / (v + 1) } s });
    let shapes: Vec<Shape> = small.iter().map(|v| match v % 4 { 0 => Circle(*v as f64), 1 => Square(2.0), 2 => Rect(1.0, *v as f64), _ => Empty }).collect();
    measure("enum match", || { let mut s = 0.0; for p in &shapes { s += area(p) } s as i64 });
    let zoo: Vec<Box<dyn Animal>> = small.iter().map(|v| if v % 2 == 0 { Box::new(Cat { w: *v }) as Box<dyn Animal> } else { Box::new(Dog { w: *v }) }).collect();
    measure("interface calls", || { let mut s = 0; for a in &zoo { s += a.weight() } s });
    measure("tree insert", || { let mut t = Tree::Leaf; for v in &nums[..10000] { tree_add(&mut t, *v) } tree_sum(&t) });
    measure("alloc small", || { let mut s = 0; for i in 0..100000i64 { let o = vec![i, i + 1]; s += black_box(&o)[(i & 1) as usize] } s });
    measure("alloc mixed", || { let mut k: Vec<Vec<u8>> = vec![vec![]; 1000]; for v in &nums { k[(v % 1000) as usize] = vec![1u8; (v % 500 + 1) as usize] } let mut s = 0; for o in &k { s += o.len() } s as i64 });
    measure("closure calls", || { let f = |v: i64| v.wrapping_mul(3).wrapping_add(1); let mut s = 0; for v in &nums { s ^= f(*v) } s });
    measure("struct copies", || { let mut o = vec![]; for i in 0..5000 { o.push(P { a: i, b: 1.0, name: "name".to_string() }) } let c = o.clone(); c[4999].a });
    measure("bits popcount", || { let mut s = 0; for v in &nums { s += v.count_ones() as i64 } s });
}
