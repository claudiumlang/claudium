fn multiply(a: &[f64], b: &[f64], n: usize) -> Vec<f64> {
    let mut c = vec![0.0; n * n];
    for i in 0..n {
        for k in 0..n {
            let x = a[i * n + k];
            for j in 0..n { c[i * n + j] += x * b[k * n + j]; }
        }
    }
    c
}
fn main() {
    let n = 500;
    let mut a = vec![0.0; n * n];
    let mut b = vec![0.0; n * n];
    for i in 0..n * n {
        a[i] = (i % 7) as f64 + 0.5;
        b[i] = (i % 5) as f64 - 1.0;
    }
    for _ in 0..3 { a = multiply(&a, &b, n); }
    println!("{:?} {:?}", a[0], a[n * n - 1]);
}
