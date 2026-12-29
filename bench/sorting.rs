#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Item { key: i64, id: i64, weight: f64 }
fn main() {
    let mut x: u64 = 12345;
    let mut xs: Vec<i64> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    for i in 0..3000000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        xs.push((x >> 20) as i64);
        if i % 10 == 0 { items.push(Item { key: i, id: i, weight: (x % 1000) as f64 }); }
    }
    xs.sort_unstable();
    items.sort_unstable_by(|a, b| b.weight.partial_cmp(&a.weight).unwrap().then(a.id.cmp(&b.id)));
    println!("{} {} {} {} {}", xs[0], xs[1500000], xs[2999999], items[0].id, items[299999].id);
}
