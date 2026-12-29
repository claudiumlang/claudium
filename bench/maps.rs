use std::collections::HashMap;
fn main() {
    let mut seen: HashMap<i64, i64> = HashMap::new();
    let mut x: u64 = 99;
    for _ in 0..3000000 {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let k = (x >> 44) as i64 % 500000;
        *seen.entry(k).or_insert(0) += 1;
    }
    let most = seen.values().max().unwrap();
    let mut names: HashMap<String, i64> = HashMap::new();
    for i in 0..500000 { *names.entry(format!("user{}", i % 50000)).or_insert(0) += i; }
    println!("{} {} {} {:?}", seen.len(), most, names.len(), names.get("user77"));
}
