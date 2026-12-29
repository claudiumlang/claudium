fn count(limit: i64) -> i64 {
    let mut found = 0;
    for n in 2..limit {
        let mut prime = true;
        let mut d = 2;
        while d * d <= n {
            if n % d == 0 { prime = false; break; }
            d += 1;
        }
        if prime { found += 1; }
    }
    found
}
fn main() { println!("{}", count(500000)); }
