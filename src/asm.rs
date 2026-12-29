//! Turns `asm(...)` into machine code, with clang as the assembler. Each one
//! becomes a function of its own that sets the registers, runs the code, and
//! reads the registers again. That works the same in both kinds of builds.
use crate::ir::*;
use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, Stdio};

const KEPT: [&str; 6] = ["rbx", "rbp", "r12", "r13", "r14", "r15"];

fn wrap(o: &mut String, i: usize, a: &AsmFn) {
    let mov = |r: &str| if r.starts_with("xmm") { "movsd" } else { "mov" };
    let _ = writeln!(o, ".p2align 4\ncl_asm_{i}:");
    KEPT.iter().for_each(|r| *o += &format!("push {r}\n"));
    o.push_str("push rdi\n");
    let mut sets: Vec<(usize, &String)> = a.ins.iter().enumerate().collect();
    // rdi holds the address of the values until it is set itself.
    sets.sort_by_key(|s| s.1 == "rdi");
    for (k, r) in sets {
        let _ = writeln!(o, "{} {r}, qword ptr [rdi + {}]", mov(r), k * 8);
    }
    let _ = writeln!(o, "{}\nxchg rdi, qword ptr [rsp]", a.code);
    let out = |k: usize| (a.ins.len() + k) * 8;
    for (k, r) in a.outs.iter().enumerate().filter(|r| r.1 != "rdi") {
        let _ = writeln!(o, "{} qword ptr [rdi + {}], {r}", mov(r), out(k));
    }
    o.push_str("pop rax\n");
    if let Some(k) = a.outs.iter().position(|r| r == "rdi") {
        let _ = writeln!(o, "mov qword ptr [rdi + {}], rax", out(k));
    }
    KEPT.iter().rev().for_each(|r| *o += &format!("pop {r}\n"));
    // Code may leave the direction flag set, which nobody else expects.
    o.push_str("cld\nret\n");
}

/// The same for ARM64, where x16 is free for this.
fn wrap_arm(o: &mut String, i: usize, a: &AsmFn) {
    let _ = writeln!(o, ".p2align 4\ncl_asm_{i}:\nsub sp, sp, #176");
    let kept = ["d8, d9", "d10, d11", "d12, d13", "d14, d15", "x19, x20", "x21, x22", "x23, x24", "x25, x26", "x27, x28", "x29, x30"];
    let all = |op: &str| kept.iter().enumerate().map(|(i, p)| format!("{op} {p}, [sp, #{}]\n", i * 16 + 16)).collect::<String>();
    let _ = write!(o, "{}str x0, [sp]\nmov x16, x0\n", all("stp"));
    for (k, r) in a.ins.iter().enumerate() {
        let _ = writeln!(o, "ldr {r}, [x16, #{}]", k * 8);
    }
    let _ = writeln!(o, "{}\nldr x16, [sp]", a.code);
    for (k, r) in a.outs.iter().enumerate() {
        let _ = writeln!(o, "str {r}, [x16, #{}]", (a.ins.len() + k) * 8);
    }
    let _ = write!(o, "{}add sp, sp, #176\nret\n", all("ldp"));
}

pub fn assemble(m: &mut Module) -> Result<(), String> {
    if m.asms.is_empty() {
        return Ok(());
    }
    let arm = m.os.arm();
    let mut text = String::from(if arm { ".text\n" } else { ".intel_syntax noprefix\n.text\n" });
    m.asms.iter().enumerate().for_each(|(i, a)| if arm { wrap_arm(&mut text, i, a) } else { wrap(&mut text, i, a) });
    text.push_str("cl_asm_end:\n.section .cl_at,\"\",@progbits\n");
    (0..m.asms.len()).for_each(|i| text += &format!(".long cl_asm_{i} - cl_asm_0\n"));
    text.push_str(".long cl_asm_end - cl_asm_0\n");
    let mut p = Command::new("clang");
    p.args([if arm { "--target=aarch64-linux-gnu" } else { "--target=x86_64-linux-gnu" }, "-x", "assembler", "-c", "-", "-o", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut p = p.spawn().map_err(|e| format!("programs with `asm` need clang to be installed: {e}"))?;
    p.stdin.take().unwrap().write_all(text.as_bytes()).map_err(|e| format!("cannot reach clang: {e}"))?;
    let r = p.wait_with_output().map_err(|e| format!("cannot run clang: {e}"))?;
    if !r.status.success() {
        let shown: Vec<&str> = std::str::from_utf8(&r.stderr).unwrap_or("").lines().filter(|l| !l.is_empty()).map(|l| l.strip_prefix("<stdin>:").unwrap_or(l)).collect();
        return Err(format!("the assembly code has an error (clang counts lines from before the code):\n{}", shown.join("\n")));
    }
    let (Some(code), Some(at)) = (section(&r.stdout, ".text"), section(&r.stdout, ".cl_at")) else {
        return Err("clang gave something that is not an object file".into());
    };
    if section(&r.stdout, ".rela.text").is_some() {
        return Err("assembly code can only use labels of its own".into());
    }
    let at: Vec<usize> = at.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap()) as usize).collect();
    for (a, w) in m.asms.iter_mut().zip(at.windows(2)) {
        a.ready = code[w[0]..w[1]].to_vec();
    }
    Ok(())
}
/// The contents of a section of a 64-bit ELF object file.
fn section<'a>(b: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let n = |o: usize, k: usize| b.get(o..o + k).map(|s| s.iter().rev().fold(0usize, |a, x| a << 8 | *x as usize));
    let (table, count, names) = (n(40, 8)?, n(60, 2)?, n(62, 2)?);
    let head = |i: usize| table + i * 64;
    let strs = n(head(names) + 24, 8)?;
    (0..count).find_map(|i| {
        let s = strs + n(head(i), 4)?;
        let found = b.get(s..s + name.len())? == name.as_bytes() && b.get(s + name.len()) == Some(&0);
        let (from, len) = (n(head(i) + 24, 8)?, n(head(i) + 32, 8)?);
        if found { b.get(from..from + len) } else { None }
    })
}
