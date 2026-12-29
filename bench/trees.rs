struct Tree { kids: Vec<Tree> }
fn grow(depth: i64) -> Tree {
    if depth == 0 { return Tree { kids: vec![] }; }
    Tree { kids: vec![grow(depth - 1), grow(depth - 1)] }
}
fn count(t: &Tree) -> i64 {
    let mut n = 1;
    for k in &t.kids { n += count(k); }
    n
}
fn main() {
    let keep = grow(18);
    let mut total = 0;
    for _ in 0..400 { total += count(&grow(12)); }
    println!("{total} {}", count(&keep));
}
