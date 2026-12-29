use std::fmt::Write;
fn main() {
    let mut text = String::new();
    for i in 0..1000000i64 { write!(text, "item {}, ", i * 7919 % 100003).unwrap(); }
    // Owned pieces, as in the Claudium version.
    let parts: Vec<String> = text.split(", ").map(|s| s.to_string()).collect();
    let mut total = 0;
    let mut longest = 0;
    for p in &parts {
        longest = longest.max(p.len());
        if p.starts_with("item ") { total += p[5..].parse::<i64>().unwrap(); }
    }
    println!("{} {} {} {} {}", text.len(), parts.len(), total, longest, text.to_ascii_uppercase().len());
}
