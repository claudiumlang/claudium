fn main() {
    let mut a: Vec<f64> = Vec::new();
    let mut b: Vec<f64> = Vec::new();
    for i in 0..100000 {
        a.push((i % 100) as f64 * 0.25);
        b.push((i % 9) as f64);
    }
    let mut total = 0.0;
    for round in 0..2000 {
        a[round] += 1.0;
        total += a.iter().sum::<f64>() + a.iter().zip(&b).map(|(x, y)| x * y).sum::<f64>();
    }
    println!("{total:?}");
}
