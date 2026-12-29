fn main() {
    let n = 20000000usize;
    let mut composite = vec![false; n + 1];
    let mut count = 0;
    for i in 2..n + 1 {
        if composite[i] { continue; }
        count += 1;
        let mut j = i * i;
        while j <= n {
            composite[j] = true;
            j += i;
        }
    }
    println!("{count}");
}
