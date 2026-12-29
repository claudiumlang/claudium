//! Writes finished Linux executables, with no assembler or linker involved.
use crate::dwarf;
use crate::ir::*;
use crate::x64::{Code, Target};

const BASE: u64 = 0x400000;
const PAGE: u64 = 4096;

fn up(x: u64, a: u64) -> u64 {
    (x + a - 1) & !(a - 1)
}

/// The names a library asks to be loaded by, read from its own header. More than one if
/// it is made of others.
pub fn sonames(name: &str) -> Result<Vec<String>, String> {
    match name {
        "c" => return Ok(vec!["libc.so.6".into()]),
        "m" => return Ok(vec!["libm.so.6".into()]),
        _ => {}
    }
    if name.contains('/') {
        return if std::path::Path::new(name).is_file() { Ok(vec![name.into()]) } else { Err(format!("cannot find the C library {name}")) };
    }
    let file = format!("lib{name}.so");
    for dir in ["/usr/lib", "/usr/lib64", "/usr/lib/x86_64-linux-gnu", "/usr/local/lib", "/lib64", "/lib"] {
        if let Ok(b) = std::fs::read(format!("{dir}/{file}")) {
            return if b.starts_with(b"\x7fELF") { Ok(vec![read_soname(&b).unwrap_or(file)]) } else { script(&b, name) };
        }
    }
    Err(format!("cannot find the C library `{name}` ({file})"))
}
/// Some libraries are a text that tells the linker which others to use instead, such as
/// `INPUT(-lncursesw)`.
fn script(b: &[u8], name: &str) -> Result<Vec<String>, String> {
    let mut text = String::from_utf8_lossy(b).into_owned();
    while let Some((from, len)) = text.find("/*").and_then(|a| Some((a, text[a..].find("*/")? + 2))) {
        text.replace_range(from..from + len, " ");
    }
    let mut all = vec![];
    for w in text.split(|c: char| c.is_whitespace() || "(),".contains(c)) {
        match w.strip_prefix("-l") {
            Some(l) if l == name => {}
            Some(l) => all.extend(sonames(l)?),
            None if w.starts_with('/') && w.contains(".so") => {
                let b = std::fs::read(w).map_err(|e| format!("the C library `{name}` needs {w}: {e}"))?;
                all.push(read_soname(&b).unwrap_or(w.into()));
            }
            // Its code would have to be copied into the program, which takes a real linker.
            None if w.ends_with(".a") => return Err(format!("the C library `{name}` is only there as {w}, which needs a build with --release")),
            None => {}
        }
    }
    if all.is_empty() { Err(format!("the file of the C library `{name}` is not a library")) } else { Ok(all) }
}
fn read_soname(b: &[u8]) -> Option<String> {
    let n = |o: usize, k: usize| b.get(o..o + k).map(|s| s.iter().rev().fold(0u64, |a, x| a << 8 | *x as u64) as usize);
    if b.get(..5)? != b"\x7fELF\x02" {
        return None;
    }
    let (ph, count) = (n(32, 8)?, n(56, 2)?);
    // The file may be damaged, so every number in it is only a claim.
    if ph > b.len() {
        return None;
    }
    let segs: Vec<[usize; 4]> = (0..count).filter_map(|i| Some([n(ph + i * 56, 4)?, n(ph + i * 56 + 8, 8)?, n(ph + i * 56 + 16, 8)?, n(ph + i * 56 + 32, 8)?])).filter(|s| s[1..].iter().all(|x| *x < 1 << 48)).collect();
    let file = |addr: usize| segs.iter().find(|s| s[0] == 1 && addr >= s[2] && addr < s[2] + s[3]).map(|s| addr - s[2] + s[1]);
    let dynamic = segs.iter().find(|s| s[0] == 2)?;
    let (mut name, mut strs) = (None, None);
    for i in 0..dynamic[3] / 16 {
        let at = dynamic[1] + i * 16;
        match n(at, 8)? {
            0 => break,
            14 => name = Some(n(at + 8, 8)?),
            5 => strs = Some(n(at + 8, 8)?),
            _ => {}
        }
    }
    let rest = b.get(file(strs?)?.checked_add(name?)?..)?;
    let end = rest.iter().position(|c| *c == 0)?;
    String::from_utf8(rest[..end].to_vec()).ok()
}

/// A section that describes a part of the program itself.
struct Part {
    name: &'static str,
    kind: u32,
    flags: u64,
    at: u64,
    len: u64,
    /// Which of the parts holds the names this one uses.
    names: Option<usize>,
    info: u32,
    align: u64,
    each: u64,
}
/// Adds sections, which are only for tools: the kernel does not look at them.
fn sections(out: &mut Vec<u8>, parts: Vec<Part>, all: Vec<(&str, u32, Vec<u8>)>, text: u64, len: u64) {
    let mut names = b"\0.text\0.shstrtab\0".to_vec();
    let mut table = vec![0u8; 64];
    let mut add = |name: u64, kind: u32, flags: u64, addr: u64, at: u64, len: u64, link: u32, info: u32, align: u64, each: u64| {
        table.extend((name as u32).to_le_bytes());
        table.extend(kind.to_le_bytes());
        for w in [flags, addr, at, len] {
            table.extend(w.to_le_bytes());
        }
        table.extend(link.to_le_bytes());
        table.extend(info.to_le_bytes());
        table.extend(align.to_le_bytes());
        table.extend(each.to_le_bytes());
    };
    add(1, 1, 6, BASE + text, text, len, 0, 0, 16, 0);
    let count = (all.len() + parts.len()) as u16 + 3;
    let first = all.len() as u32 + 2;
    for (name, kind, b) in all {
        out.resize(up(out.len() as u64, 8) as usize, 0);
        let at = names.len() as u64;
        names.extend(name.bytes());
        names.push(0);
        // Symbols: their names are in the next section, and all are local.
        let (link, info, each) = if kind == 2 { (3, b.len() as u32 / 24, 24) } else { (0, 0, 0) };
        add(at, kind, 0, 0, out.len() as u64, b.len() as u64, link, info, if kind == 2 { 8 } else { 1 }, each);
        out.extend(b);
    }
    for p in parts {
        let link = p.names.map_or(0, |n| first + n as u32);
        add(names.len() as u64, p.kind, p.flags, BASE + p.at, p.at, p.len, link, p.info, p.align, p.each);
        names.extend(p.name.bytes());
        names.push(0);
    }
    add(7, 3, 0, 0, out.len() as u64, names.len() as u64, 0, 0, 1, 0);
    out.extend(names);
    out.resize(up(out.len() as u64, 8) as usize, 0);
    let at = out.len() as u64;
    out[40..48].copy_from_slice(&at.to_le_bytes());
    out[60..62].copy_from_slice(&count.to_le_bytes());
    out[62..64].copy_from_slice(&(count - 1).to_le_bytes());
    out.extend(table);
}

pub fn link(m: &Module, mut c: Code) -> Result<Vec<u8>, String> {
    let dynamic = !m.libs.is_empty();
    let phnum = if dynamic { 6 } else { 4 };
    let text = up(64 + 56 * phnum, 16);
    let ro = up(text + c.b.len() as u64, PAGE);
    let mut rod = m.data.clone();
    rod.resize(up(rod.len() as u64, 8) as usize, 0);
    let calls = rod.len() as u64;
    rod.extend(dwarf::calls(m, &c, BASE + text));
    rod.resize(up(rod.len() as u64, 8) as usize, 0);
    let mut data: Vec<u8> = vec![];
    let mut interp = (0, 0);
    let mut dyn_at = (0, 0);
    let mut got = 0;
    let mut parts: Vec<Part> = vec![];
    let mut part = |name, kind, flags, at, len, names, info, align, each| parts.push(Part { name, kind, flags, at, len, names, info, align, each });
    part(".rodata", 1, 2, ro, rod.len() as u64, None, 0, 16, 0);
    // Constants, then what the loader reads; then, writable, the table of C
    // function addresses it fills in.
    if dynamic {
        let pad = |v: &mut Vec<u8>| v.resize(up(v.len() as u64, 8) as usize, 0);
        interp = (rod.len() as u64, 28);
        rod.extend(b"/lib64/ld-linux-x86-64.so.2\0");
        let mut strs = vec![0u8];
        let mut name = |s: &str| {
            let at = strs.len() as u64;
            strs.extend(s.bytes());
            strs.push(0);
            at
        };
        let mut syms: Vec<u64> = m.exts.iter().map(|e| name(&e.name)).collect();
        syms.push(name("__libc_start_main"));
        // A file of your own is looked for where it was, then next to the program.
        let mut folders = String::new();
        let mut needed = vec![];
        let mut all = vec![];
        for l in &m.libs {
            all.extend(sonames(l)?);
        }
        all.push("libc.so.6".into());
        for l in all {
            let file = match l.rsplit_once('/') {
                Some((dir, file)) => {
                    folders += &format!("{dir}:");
                    std::fs::read(&l).ok().and_then(|b| read_soname(&b)).unwrap_or(file.into())
                }
                None => l,
            };
            needed.push(name(&file));
        }
        let folders = (!folders.is_empty()).then(|| name(&(folders + "$ORIGIN")));
        pad(&mut rod);
        let symtab = rod.len() as u64;
        rod.extend([0; 24]);
        for s in &syms {
            rod.extend((*s as u32).to_le_bytes());
            rod.extend([0x12, 0, 0, 0]); // global function, undefined here
            rod.extend([0; 16]);
        }
        let n = syms.len() as u32 + 1;
        let hash = rod.len() as u64;
        for w in [1, n, 0].into_iter().chain((0..n).map(|_| 0)) {
            rod.extend(w.to_le_bytes());
        }
        pad(&mut rod);
        let strtab = rod.len() as u64;
        rod.extend(&strs);
        pad(&mut rod);
        let rela = rod.len() as u64;
        let rw = up(ro + rela + 24 * syms.len() as u64, PAGE);
        let dyn_len = (needed.len() as u64 + folders.is_some() as u64 + 11) * 16;
        got = BASE + rw + dyn_len;
        for i in 0..syms.len() as u64 {
            for w in [got + i * 8, (i + 1) << 32 | 6, 0] {
                rod.extend(w.to_le_bytes());
            }
        }
        let a = BASE + ro;
        let mut ent = |t: u64, v: u64| {
            data.extend(t.to_le_bytes());
            data.extend(v.to_le_bytes());
        };
        needed.iter().for_each(|x| ent(1, *x));
        folders.iter().for_each(|x| ent(29, *x));
        for (t, v) in [
            (4, a + hash), (5, a + strtab), (6, a + symtab), (10, strs.len() as u64), (11, 24),
            (7, a + rela), (8, 24 * syms.len() as u64), (9, 24),
            (24, 0), // resolve everything at start
            (30, 8), (0, 0),
        ] {
            ent(t, v);
        }
        dyn_at = (rw, data.len() as u64);
        data.resize(data.len() + 8 * syms.len(), 0);
        let count = syms.len() as u64;
        part(".interp", 1, 2, ro + interp.0, interp.1, None, 0, 1, 0);
        part(".dynstr", 3, 2, ro + strtab, strs.len() as u64, None, 0, 1, 0);
        part(".dynsym", 11, 2, ro + symtab, 24 * (count + 1), Some(2), 1, 8, 24);
        part(".hash", 5, 2, ro + hash, 4 * (count + 4), Some(3), 0, 8, 4);
        part(".rela.dyn", 4, 2, ro + rela, 24 * count, Some(3), 0, 8, 24);
        part(".dynamic", 6, 3, rw, dyn_at.1, Some(2), 0, 8, 16);
        part(".got", 1, 3, rw + dyn_at.1, 8 * count, None, 0, 8, 8);
    }
    let rw = up(ro + rod.len() as u64, PAGE);
    let bss = up(rw + data.len() as u64, 64);
    part(".bss", 8, 3, bss, RT_SIZE as u64, None, 0, 64, 0);
    let addr = |t: Target| -> u64 {
        match t {
            Target::Fn(f) => text + c.fns[f as usize] as u64,
            Target::Help(h) => text + c.help[h as usize] as u64,
            Target::Data(o) => ro + o as u64,
            Target::Asm(n) => text + c.asms[n as usize] as u64,
            Target::Calls => ro + calls,
            Target::Rt => bss,
            Target::Ext(e) => got - BASE + e as u64 * 8,
            Target::LibcStart => got - BASE + m.exts.len() as u64 * 8,
        }
    };
    for (at, r) in &m.relocs {
        let to = BASE + addr(match r {
            Rel::Fn(f) => Target::Fn(*f),
            Rel::Data(o) => Target::Data(*o),
        });
        rod[*at as usize..*at as usize + 8].copy_from_slice(&to.to_le_bytes());
    }
    let patches: Vec<(usize, i32)> = c.fix.iter().map(|&(p, t, imm)| (p as usize, (addr(t) as i64 - (text as i64 + p as i64 + 4 + imm as i64)) as i32)).collect();
    for (p, d) in patches {
        c.b[p..p + 4].copy_from_slice(&d.to_le_bytes());
    }

    let mut out: Vec<u8> = vec![];
    out.extend(b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0");
    out.extend([2, 0, 62, 0, 1, 0, 0, 0]);
    for w in [BASE + text, 64, 0] {
        out.extend(w.to_le_bytes());
    }
    out.extend([0, 0, 0, 0, 64, 0, 56, 0, phnum as u8, 0, 64, 0, 0, 0, 0, 0]);
    let mut seg = |kind: u32, flags: u32, off: u64, file: u64, mem: u64, align: u64| {
        out.extend(kind.to_le_bytes());
        out.extend(flags.to_le_bytes());
        for w in [off, BASE + off, BASE + off, file, mem, align] {
            out.extend(w.to_le_bytes());
        }
    };
    if dynamic {
        seg(3, 4, ro + interp.0, interp.1, interp.1, 1);
    }
    seg(1, 5, 0, text + c.b.len() as u64, text + c.b.len() as u64, PAGE);
    seg(1, 4, ro, rod.len() as u64, rod.len() as u64, PAGE);
    seg(1, 6, rw, data.len() as u64, bss - rw + RT_SIZE as u64, PAGE);
    if dynamic {
        seg(2, 6, dyn_at.0, dyn_at.1, dyn_at.1, 8);
    }
    seg(0x6474e551, 6, 0, 0, 0, 16); // the stack is not executable
    out.resize(text as usize, 0);
    out.extend(&c.b);
    out.resize(ro as usize, 0);
    out.extend(&rod);
    if dynamic {
        out.resize(rw as usize, 0);
        out.extend(&data);
    }
    if m.debug {
        sections(&mut out, parts, dwarf::sections(m, &c, BASE + text), text, c.b.len() as u64);
    }
    Ok(out)
}
