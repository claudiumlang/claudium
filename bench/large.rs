// Included by main.rs.
/// The same made-up program in both languages: many small functions with
/// structs, lists, loops, matching and text.
fn large(n: usize) -> (String, String) {
    let (mut c, mut r) = (String::new(), String::new());
    for i in 0..n {
        c += &format!(
            "struct Unit{i} {{ id: i64, name: str, hits: [i64], weight: f64 }}\nenum Order{i} {{\n    Move{i}(i64, i64)\n    Say{i}(str)\n    Wait{i}\n}}\nfn make{i}(id: i64) -> Unit{i} {{\n    var hits: [i64] = []\n    for k in 0..id % 7 + 2 {{ push(mut hits, k * {} + id) }}\n    Unit{i} {{ id: id, name: \"unit {{id}}\", hits: hits, weight: id as f64 * 0.5 }}\n}}\nfn apply{i}(mut u: Unit{i}, o: Order{i}) -> i64 {{\n    match o {{\n        Move{i}(x, y) => {{\n            u.weight += (x * y) as f64\n            push(mut u.hits, x - y)\n            x + y\n        }}\n        Say{i}(t) => {{\n            u.name = u.name + t\n            len(u.name)\n        }}\n        Wait{i} => 0\n    }}\n}}\nfn score{i}(u: Unit{i}) -> i64 {{\n    var best = 0\n    for h in u.hits {{\n        if h % 3 == 0 {{ best = max(best, h) }} else {{ best += 1 }}\n    }}\n    best + len(u.name) + u.weight as i64\n}}\nfn run{i}(n: i64) -> i64 {{\n    var u = make{i}(n)\n    var total = apply{i}(mut u, Move{i}(n, {i}))\n    total += apply{i}(mut u, Say{i}(\"!\"))\n    total += apply{i}(mut u, Wait{i})\n    total + score{i}(u)\n}}\n",
            i % 13
        );
        r += &format!(
            "struct Unit{i} {{ id: i64, name: String, hits: Vec<i64>, weight: f64 }}\nenum Order{i} {{\n    Move(i64, i64),\n    Say(String),\n    Wait,\n}}\nfn make{i}(id: i64) -> Unit{i} {{\n    let mut hits: Vec<i64> = vec![];\n    for k in 0..id % 7 + 2 {{ hits.push(k * {} + id) }}\n    Unit{i} {{ id: id, name: format!(\"unit {{id}}\"), hits: hits, weight: id as f64 * 0.5 }}\n}}\nfn apply{i}(u: &mut Unit{i}, o: &Order{i}) -> i64 {{\n    match o {{\n        Order{i}::Move(x, y) => {{\n            u.weight += (x * y) as f64;\n            u.hits.push(x - y);\n            x + y\n        }}\n        Order{i}::Say(t) => {{\n            u.name.push_str(t);\n            u.name.len() as i64\n        }}\n        Order{i}::Wait => 0,\n    }}\n}}\nfn score{i}(u: &Unit{i}) -> i64 {{\n    let mut best = 0;\n    for &h in &u.hits {{\n        if h % 3 == 0 {{ best = best.max(h) }} else {{ best += 1 }}\n    }}\n    best + u.name.len() as i64 + u.weight as i64\n}}\nfn run{i}(n: i64) -> i64 {{\n    let mut u = make{i}(n);\n    let mut total = apply{i}(&mut u, &Order{i}::Move(n, {i}));\n    total += apply{i}(&mut u, &Order{i}::Say(\"!\".to_string()));\n    total += apply{i}(&mut u, &Order{i}::Wait);\n    total + score{i}(&u)\n}}\n",
            i % 13
        );
    }
    c += "fn main() {\n    var t = 0\n";
    r += "fn main() {\n    let mut t = 0;\n";
    for i in 0..n {
        c += &format!("    t += run{i}({})\n", i % 50);
        r += &format!("    t += run{i}({});\n", i % 50);
    }
    c += "    print(t)\n}\n";
    r += "    println!(\"{t}\");\n}\n";
    (c, r)
}
