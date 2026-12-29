//! Runs IR while compiling, to work out constants. Memory is the machine's own:
//! addresses are numbers that say which area they are in, and every access is
//! checked, so nothing a constant does can reach the compiler itself.
use crate::ir::*;

/// The top bits of an address say which area it is in.
pub const DATA: u64 = 1 << 40;
const STATE: u64 = 2 << 40;
const STACK: u64 = 3 << 40;
const HEAP: u64 = 4 << 40;
pub const CODE: u64 = 5 << 40;
const STACK_SIZE: usize = 8 << 20;
const HEAP_MAX: usize = 1 << 30;
/// How many blocks of code may run for one constant.
const STEPS: u64 = 100_000_000;
const DEPTH: u32 = 20_000;

pub struct Memory {
    areas: [Vec<u8>; 4],
}
impl Memory {
    fn find(&self, at: u64, n: u64) -> Option<(usize, usize)> {
        let (area, off) = ((at >> 40).wrapping_sub(1) as usize, at & ((1 << 40) - 1));
        (area < 4 && off.checked_add(n).is_some_and(|end| end <= self.areas[area].len() as u64)).then_some((area, off as usize))
    }
    /// Panics on addresses outside; only for values known to be sound.
    pub fn bytes(&self, at: u64, n: u64) -> &[u8] {
        let (a, o) = self.find(at, n).expect("a constant points outside its memory");
        &self.areas[a][o..o + n as usize]
    }
    /// Up to 8 bytes; fewer at the end of an area.
    pub fn word(&self, at: u64) -> u64 {
        let mut w = [0; 8];
        for (i, b) in w.iter_mut().enumerate() {
            if let Some((a, o)) = self.find(at + i as u64, 1) {
                *b = self.areas[a][o];
            }
        }
        u64::from_le_bytes(w)
    }
}

pub struct Machine<'a> {
    m: &'a Module,
    pub memory: Memory,
    sp: u64,
    pub steps: u64,
    depth: u32,
    /// What it wrote to its error output, which is where panics go.
    said: Vec<u8>,
    /// The function it had to call, if that is not made yet.
    pub missing: Option<u32>,
}
type Run<T> = Result<T, String>;

fn mask(t: T) -> u64 {
    match t {
        T::I8 => 0xFF,
        T::I16 => 0xFFFF,
        T::I32 | T::F32 => 0xFFFF_FFFF,
        _ => u64::MAX,
    }
}
fn signed(x: u64, t: T) -> i64 {
    match t {
        T::I8 => x as i8 as i64,
        T::I16 => x as i16 as i64,
        T::I32 => x as i32 as i64,
        _ => x as i64,
    }
}
fn test<X: PartialOrd>(c: Cc, a: X, b: X) -> bool {
    match c {
        Cc::Eq => a == b,
        Cc::Ne => a != b,
        Cc::Slt | Cc::Ult => a < b,
        Cc::Sle | Cc::Ule => a <= b,
        Cc::Sgt | Cc::Ugt => a > b,
        Cc::Sge | Cc::Uge => a >= b,
    }
}

impl<'a> Machine<'a> {
    pub fn new(m: &'a Module) -> Machine<'a> {
        let mut data = m.data.clone();
        for (at, r) in &m.relocs {
            let v = match r {
                Rel::Fn(f) => CODE + *f as u64,
                Rel::Data(o) => DATA + *o as u64,
            };
            data[*at as usize..*at as usize + 8].copy_from_slice(&v.to_le_bytes());
        }
        // `__eight` in the library may read this far past the end of a text.
        data.extend([0; 8]);
        let mut state = vec![0; RT_SIZE as usize];
        // Maps made here always hash alike, so that builds are the same; see `__map_seed`.
        state[3120..3128].copy_from_slice(&0x9E3779B97F4A7C15u64.to_le_bytes());
        // No lists with room for 32 MB here, see `__tight`.
        state[3128] = 2;
        let memory = Memory { areas: [data, state, vec![], vec![0; 16]] };
        Machine { m, memory, sp: 0, steps: STEPS, depth: 0, said: vec![], missing: None }
    }
    /// Calls a function without parameters: gives its result, or the address of
    /// a result with `size` bytes that does not fit in a register.
    pub fn run(&mut self, f: u32, size: u32) -> Run<u64> {
        let place = STACK;
        self.sp = (size as u64).next_multiple_of(16);
        self.memory.areas[2].resize(self.sp as usize, 0);
        let small = self.m.funcs[f as usize].ret.is_some();
        let args = [place];
        let r = self.call(f, if small { &[] } else { &args });
        if self.memory.word(STATE + 1112) != 0 && r.is_ok() {
            return Err("it prints something, but the program is not running yet".into());
        }
        r.map(|v| if small { v } else { place })
    }
    fn at(&mut self, at: u64, n: u64) -> Run<&mut [u8]> {
        match self.memory.find(at, n) {
            Some((a, o)) => Ok(&mut self.memory.areas[a][o..o + n as usize]),
            None => Err("it uses memory that is not its own".into()),
        }
    }
    fn load(&mut self, at: u64, t: T) -> Run<u64> {
        // How many arguments there are, and where they and the variables are.
        if (STATE + 16..STATE + 32).contains(&at) {
            return Err("it needs the running system".into());
        }
        let b = self.at(at, t.size() as u64)?;
        let mut w = [0; 8];
        w[..b.len()].copy_from_slice(b);
        Ok(u64::from_le_bytes(w))
    }
    fn store(&mut self, at: u64, t: T, v: u64) -> Run<()> {
        if at >> 40 == 1 {
            return Err("it changes something that is read-only".into());
        }
        let n = t.size() as usize;
        self.at(at, n as u64)?.copy_from_slice(&v.to_le_bytes()[..n]);
        Ok(())
    }
    fn copy(&mut self, to: u64, from: u64, n: u64) -> Run<()> {
        if n > 0 {
            let b = self.at(from, n)?.to_vec();
            self.at(to, n)?.copy_from_slice(&b);
        }
        Ok(())
    }
    fn call(&mut self, id: u32, args: &[u64]) -> Run<u64> {
        let m = self.m;
        let f = &m.funcs[id as usize];
        if f.order.is_empty() {
            self.missing = Some(id);
            return Err("it calls a function that needs this constant itself".into());
        }
        let base = self.sp;
        let mut slots = Vec::with_capacity(f.slots.len());
        for (size, _) in &f.slots {
            slots.push(STACK + self.sp);
            self.sp += (*size as u64).next_multiple_of(16);
        }
        self.depth += 1;
        if self.sp > STACK_SIZE as u64 || self.depth > DEPTH {
            return Err("it ran out of stack, probably from endless recursion".into());
        }
        // Grows as needed: most constants use little of it, and there can be many.
        if self.sp > self.memory.areas[2].len() as u64 {
            self.memory.areas[2].resize(self.sp as usize, 0);
        }
        let mut r = vec![0u64; f.vt.len()];
        for ((p, _), v) in f.params.iter().zip(args) {
            r[*p as usize] = *v & mask(f.vt[*p as usize]);
        }
        let mut b = f.order[0];
        let out = loop {
            self.steps -= 1;
            if self.steps == 0 {
                return Err("it takes too long, more than 100 million steps".into());
            }
            let block = &f.blocks[b as usize];
            for i in &block.ins {
                self.ins(f, &mut r, &slots, i)?;
            }
            match &block.term {
                Term::Jmp(t) => b = *t,
                Term::Br(c, y, n) => b = if r[*c as usize] != 0 { *y } else { *n },
                Term::Ret(o) => break o.map_or(0, |o| get(&r, o)),
                _ => return Err("it reached code that cannot run".into()),
            }
        };
        self.sp = base;
        self.depth -= 1;
        Ok(f.ret.map_or(0, |t| out & mask(t)))
    }
    fn ins(&mut self, f: &Func, r: &mut [u64], slots: &[u64], i: &I) -> Run<()> {
        let ty = |v: V| f.vt[v as usize];
        let addr = |r: &[u64], a: &Addr| {
            let base = match a.base {
                Base::V(v) => r[v as usize],
                Base::Slot(s) => slots[s as usize],
            };
            let idx = a.idx.map_or(0, |(v, s)| r[v as usize].wrapping_mul(s as u64));
            base.wrapping_add(idx).wrapping_add(a.off as i64 as u64)
        };
        let set = |r: &mut [u64], d: V, v: u64| r[d as usize] = v & mask(ty(d));
        match i {
            I::Mov(d, o) => set(r, *d, get(r, *o)),
            I::FConst(d, b) => set(r, *d, *b),
            I::Bin(op, d, a, b) => {
                let t = ty(*d);
                let (a, b) = (get(r, *a) & mask(t), get(r, *b) & mask(t));
                let (x, y) = (signed(a, t), signed(b, t));
                let far = b as u32 & (t.size() * 8 - 1);
                let v = match op {
                    Op::Add => a.wrapping_add(b),
                    Op::Sub => a.wrapping_sub(b),
                    Op::Mul => a.wrapping_mul(b),
                    Op::And | Op::Pick => a & b,
                    Op::Or => a | b,
                    Op::Xor => a ^ b,
                    Op::Shl => a << far,
                    Op::LShr => a >> far,
                    Op::AShr => (x >> far) as u64,
                    Op::MulHi => ((a as u128 * b as u128) >> 64) as u64,
                    Op::Low0 => a.trailing_zeros() as u64,
                    Op::High0 => a.leading_zeros() as u64,
                    _ if b == 0 => return Err("it divides by zero".into()),
                    Op::SDiv => x.wrapping_div(y) as u64,
                    Op::SRem => x.wrapping_rem(y) as u64,
                    Op::UDiv => a / b,
                    Op::URem => a % b,
                };
                set(r, *d, v);
            }
            I::FBin(op, d, a, b) => {
                let (a, b) = (r[*a as usize], r[*b as usize]);
                macro_rules! go {
                    ($f:ident, $b:ty) => {{
                        let (a, b) = ($f::from_bits(a as $b), $f::from_bits(b as $b));
                        (match op {
                            FOp::Add => a + b,
                            FOp::Sub => a - b,
                            FOp::Mul => a * b,
                            FOp::Div => a / b,
                        })
                        .to_bits() as u64
                    }};
                }
                let v = if ty(*d) == T::F32 { go!(f32, u32) } else { go!(f64, u64) };
                set(r, *d, v);
            }
            I::FUn(op, d, a) => {
                let a = r[*a as usize];
                macro_rules! go {
                    ($f:ident, $b:ty) => {{
                        let a = $f::from_bits(a as $b);
                        (match op {
                            FUn::Neg => -a,
                            FUn::Abs => a.abs(),
                            FUn::Sqrt => a.sqrt(),
                            FUn::Floor => a.floor(),
                            FUn::Ceil => a.ceil(),
                            FUn::Trunc => a.trunc(),
                        })
                        .to_bits() as u64
                    }};
                }
                let v = if ty(*d) == T::F32 { go!(f32, u32) } else { go!(f64, u64) };
                set(r, *d, v);
            }
            I::Cmp(c, t, d, a, b) => {
                let (a, b) = (get(r, *a) & mask(*t), get(r, *b) & mask(*t));
                let yes = match c {
                    Cc::Slt | Cc::Sle | Cc::Sgt | Cc::Sge => test(*c, signed(a, *t), signed(b, *t)),
                    _ => test(*c, a, b),
                };
                set(r, *d, yes as u64);
            }
            I::FCmp(c, d, a, b) => {
                let (x, y) = (r[*a as usize], r[*b as usize]);
                let yes = if ty(*a) == T::F32 { test(*c, f32::from_bits(x as u32), f32::from_bits(y as u32)) } else { test(*c, f64::from_bits(x), f64::from_bits(y)) };
                set(r, *d, yes as u64);
            }
            I::Cast(d, a, sg) => {
                let (from, to, x) = (ty(*a), ty(*d), r[*a as usize]);
                let v = match (from.float(), to) {
                    (false, T::F32) => (if *sg { signed(x, from) as f32 } else { x as f32 }).to_bits() as u64,
                    (false, T::F64) => (if *sg { signed(x, from) as f64 } else { x as f64 }).to_bits(),
                    (false, _) => if *sg { signed(x, from) as u64 } else { x },
                    (true, _) => {
                        let f = if from == T::F32 { f32::from_bits(x as u32) as f64 } else { f64::from_bits(x) };
                        match (to, sg) {
                            (T::F32, _) => (f as f32).to_bits() as u64,
                            (T::F64, _) => f.to_bits(),
                            (T::I8, true) => f as i8 as u64,
                            (T::I16, true) => f as i16 as u64,
                            (T::I32, true) => f as i32 as u64,
                            (_, true) => f as i64 as u64,
                            (T::I8, _) => f as u8 as u64,
                            (T::I16, _) => f as u16 as u64,
                            (T::I32, _) => f as u32 as u64,
                            _ => f as u64,
                        }
                    }
                };
                set(r, *d, v);
            }
            I::Bits(d, a) => set(r, *d, r[*a as usize]),
            I::Load(d, a) | I::Peek(d, a) => {
                let v = self.load(addr(r, a), ty(*d))?;
                set(r, *d, v);
            }
            I::Store(t, a, o) | I::Poke(t, a, o) => self.store(addr(r, a), *t, get(r, *o))?,
            I::Fill(t, n, a, o) => {
                for k in 0..*n {
                    self.store(addr(r, a) + (k * t.size()) as u64, *t, get(r, *o))?;
                }
            }
            I::Mask(d, t, n, a) => {
                let mut bits = 0;
                for k in 0..*n {
                    bits |= (self.load(addr(r, a) + (k * t.size()) as u64, *t)? >> (t.size() * 8 - 1)) << k;
                }
                set(r, *d, bits);
            }
            I::Lea(d, a) => set(r, *d, addr(r, a)),
            // Constants with vectors are rare: as in the everyday backend,
            // each lane is worked on by itself.
            I::Vec(..) => {
                let mut one = Func { vt: f.vt.clone(), ..Func::default() };
                one.blocks.push(Block { ins: vec![i.clone()], at: vec![], term: Term::Ret(None), cold: false, depth: 0 });
                split_lanes(&mut one, |_, _| false);
                let mut regs = r.to_vec();
                regs.resize(one.vt.len(), 0);
                for i in &one.blocks[0].ins {
                    self.ins(&one, &mut regs, slots, i)?;
                }
            }
            I::Data(d, o) => set(r, *d, DATA + *o as u64),
            I::SetTls(_) => {}
            I::Frame(d) | I::Calls(d) => set(r, *d, 0),
            I::Rt(d) | I::Tls(d) => set(r, *d, STATE),
            I::Copy(a, b, n) => self.copy(addr(r, a), addr(r, b), *n as u64)?,
            I::Fetch(_) => {}
            I::Zero(a, n) => self.at(addr(r, a), *n as u64)?.fill(0),
            I::MemCpy(a, b, n) | I::MemMove(a, b, n) => self.copy(get(r, *a), get(r, *b), get(r, *n))?,
            I::MemSet(a, v, n) => {
                let (v, n) = (get(r, *v) as u8, get(r, *n));
                if n > 0 {
                    self.at(get(r, *a), n)?.fill(v);
                }
            }
            I::Call(d, g, args) => {
                let args: Vec<u64> = args.iter().map(|o| get(r, *o)).collect();
                // Constants are the same everywhere: other systems are not asked.
                let v = match self.m.os {
                    Os::Linux => self.call(*g, &args)?,
                    _ if self.m.funcs[*g as usize].name.starts_with("__system.") => self.system(&args)?,
                    _ => self.call(*g, &args)?,
                };
                if let Some(d) = d {
                    set(r, *d, v);
                }
            }
            I::FnAddr(d, g) => set(r, *d, CODE + *g as u64),
            I::CallPtr(d, g, args) => {
                let g = r[*g as usize].wrapping_sub(CODE);
                if g >= self.m.funcs.len() as u64 {
                    return Err("it calls something that is not a function".into());
                }
                let args: Vec<u64> = args.iter().map(|o| get(r, o.0)).collect();
                let v = self.call(g as u32, &args)?;
                if let Some(d) = d {
                    set(r, *d, v);
                }
            }
            I::Atomic(op, d, p, a, b) => {
                let (at, a, b) = (r[*p as usize], get(r, *a), get(r, *b));
                let old = self.load(at, T::I64)?;
                let new = match op {
                    AOp::Load => old,
                    AOp::Add => old.wrapping_add(a),
                    AOp::Swap => a,
                    AOp::Cas => if old == a { b } else { old },
                };
                if new != old {
                    self.store(at, T::I64, new)?;
                }
                set(r, *d, old);
            }
            I::Sys(d, v) => {
                let v: Vec<u64> = v.iter().map(|o| get(r, *o)).collect();
                let x = self.system(&v)?;
                set(r, *d, x);
            }
            I::Ext(..) => return Err("it calls a C function".into()),
            I::Asm(..) => return Err("it runs assembly code".into()),
            I::Switch(..) => return Err("it runs tasks".into()),
            I::Clone(..) => return Err("it starts a thread".into()),
        }
        Ok(())
    }
    /// The few requests to the system that memory and panics are made of.
    fn system(&mut self, v: &[u64]) -> Run<u64> {
        match v[0] {
            1 if v[1] == 2 => {
                let b = self.at(v[2], v[3])?.to_vec();
                self.said.extend(b);
                Ok(v[3])
            }
            9 => self.map(v[2]),
            11 => Ok(0),
            25 => {
                let new = self.map(v[3])?;
                self.copy(new, v[1], v[2].min(v[3]))?;
                Ok(new)
            }
            60 | 231 => Err(match String::from_utf8_lossy(&self.said).trim() {
                "" => "it ends the program".into(),
                s => s.to_string(),
            }),
            _ => Err("it needs the running system".into()),
        }
    }
    fn map(&mut self, n: u64) -> Run<u64> {
        let heap = &mut self.memory.areas[3];
        let at = heap.len();
        if at as u64 + n > HEAP_MAX as u64 {
            return Err("it needs more than 1 GB of memory".into());
        }
        heap.resize(at + n as usize, 0);
        Ok(HEAP + at as u64)
    }
}
fn get(r: &[u64], o: O) -> u64 {
    match o {
        O::V(v) => r[v as usize],
        O::C(c) => c as u64,
    }
}
