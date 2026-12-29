fn escape(cx: f64, cy: f64) -> i64 {
    let mut x = 0.0;
    let mut y = 0.0;
    for i in 0..200 {
        let x2 = x * x;
        let y2 = y * y;
        if x2 + y2 > 4.0 { return i; }
        y = 2.0 * x * y + cy;
        x = x2 - y2 + cx;
    }
    200
}
fn main() {
    let mut total = 0;
    for row in 0..800 {
        for col in 0..800 {
            total += escape(col as f64 / 320.0 - 2.0, row as f64 / 400.0 - 1.0);
        }
    }
    println!("{total}");
}
