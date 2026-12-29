//! What debuggers are told about variables and their types.
use super::*;

/// The types wanted so far: each with 0 for itself, `POINTER` for its address, or k + 1 for
/// what variant k holds.
struct Wanted {
    list: Vec<(Ty, u32)>,
    /// Positions of types and of their addresses in there.
    ids: [Vec<u32>; 2],
}
const POINTER: u32 = u32::MAX;
impl Wanted {
    fn id(&mut self, t: Ty, part: u32) -> u32 {
        let new = self.list.len() as u32;
        // An enum asks only once for each of its variants.
        if part == 0 || part == POINTER {
            let ids = &mut self.ids[(part == POINTER) as usize];
            if ids.len() <= t as usize {
                ids.resize(t as usize + 64, u32::MAX);
            }
            let id = &mut ids[t as usize];
            if *id != u32::MAX {
                return *id;
            }
            *id = new;
        }
        self.list.push((t, part));
        new
    }
}

impl Lower {
    fn shown(&self) -> bool {
        self.m.vars && !self.is_std[self.fb.file as usize]
    }
    pub(super) fn mark(&mut self, k: Mark) {
        if !self.shown() {
            return;
        }
        // Most statements open a scope and name nothing in it, so that is written down late.
        match k {
            Mark::Open => {
                self.fb.unnamed += 1;
                return;
            }
            Mark::Close if self.fb.unnamed > 0 => {
                self.fb.unnamed -= 1;
                return;
            }
            _ => {}
        }
        let (f, b) = (&mut self.fb.f, self.fb.cur);
        let at = f.blocks[b as usize].ins.len() as u32;
        let open = if k == Mark::Close { 0 } else { std::mem::take(&mut self.fb.unnamed) };
        f.marks.extend((0..open).map(|_| (b, at, Mark::Open)));
        f.marks.push((b, at, k));
    }
    pub(super) fn show(&mut self, name: Sym, shape: Ty, loc: Loc) {
        let at = match loc {
            Loc::None => return,
            Loc::V(v) => At::V(v),
            Loc::M(a) => At::M(a),
            Loc::Soa(..) => At::Apart,
        };
        if self.shown() {
            self.mark(Mark::Var(self.fb.f.vars.len() as u32));
            self.fb.f.vars.push(crate::ir::Var { name, shape, at, param: false });
        }
    }
    /// The first marks are for everything a closure could use. Leaves only what it does
    /// use, after the `n` instructions that fetch it. Those belong to where the closure
    /// starts, so that gdb stops after them.
    pub(super) fn show_captures(&mut self, entry: B, n: u32, used: &[bool], pos: Pos) {
        if !self.shown() {
            return;
        }
        let mut i = 0;
        self.fb.f.marks.retain_mut(|m| {
            i += 1;
            m.1 += if m.0 == entry { n } else { 0 };
            used.get(i - 1).is_none_or(|u| *u)
        });
        let at = &mut self.fb.f.blocks[entry as usize].at;
        if n > 0 {
            at.iter_mut().for_each(|a| a.0 += n);
            at.insert(0, (0, pos));
        }
    }
    /// Describes the types of all variables, and puts their positions there in place of
    /// ours.
    pub(super) fn shapes(&mut self, m: &mut Module) {
        if !m.vars {
            return;
        }
        let mut w = Wanted { list: vec![], ids: [vec![], vec![]] };
        for f in &mut m.funcs {
            f.gives = f.gives.filter(|_| !f.lib).map(|t| w.id(t, 0));
            for (.., k) in &f.marks {
                if let Mark::Var(v) = k {
                    let v = &mut f.vars[*v as usize];
                    v.shape = w.id(v.shape, 0);
                }
            }
        }
        while m.shapes.len() < w.list.len() {
            let (t, part) = w.list[m.shapes.len()];
            let shape = self.shape(t, part, &mut w);
            m.shapes.push(shape);
        }
    }
    fn shape(&mut self, t: Ty, part: u32, w: &mut Wanted) -> Shape {
        if part == POINTER {
            return Shape { name: String::new(), size: 8, k: ShapeK::Address(Some(w.id(t, 0))) };
        }
        let mut name = self.t.name(t);
        let size = self.t.layout(t).size;
        // Parts without a name of their own, the way Rust's debuggers expect them.
        let nth = |i: usize| sym(&format!("__{i}")).str();
        if part > 0 {
            let (n, list) = &self.t.variants(t).list[part as usize - 1];
            let list = list.iter().enumerate().map(|(i, f)| (nth(i), w.id(f.0, 0), f.1)).collect();
            return Shape { name: n.str().into(), size, k: ShapeK::Fields(list, false) };
        }
        let plain = self.t.scalar(t).is_some();
        let k = match self.t.k(t).clone() {
            Tk::Bool => ShapeK::Number(2),
            Tk::Float(_) => ShapeK::Number(4),
            Tk::Int(_, true) => ShapeK::Number(5),
            Tk::Int(..) => ShapeK::Number(7),
            // gdb shows a struct with two fields of these names as the list it stands for,
            // and as text if this is what it is called. A third would undo that.
            Tk::Str | Tk::List(_) => {
                if t == STR {
                    name = "&str".into();
                }
                let item = self.elem(t).unwrap();
                ShapeK::Fields(vec![("data_ptr", w.id(item, POINTER), 0), ("length", w.id(I64, 0), 8)], false)
            }
            Tk::Soa(_) => ShapeK::Fields(vec![("columns", w.id(PTR, 0), 0), ("length", w.id(I64, 0), 8), ("capacity", w.id(I64, 0), 16)], false),
            Tk::Array(e, n) | Tk::Lanes(e, n) => ShapeK::Array(w.id(e, 0), n),
            Tk::Boxed(e) => ShapeK::Address(Some(w.id(e, 0))),
            Tk::Sig(..) => ShapeK::Fields(vec![("code", w.id(PTR, 0), 0), ("captures", w.id(PTR, 0), 8)], false),
            Tk::Any(_) => ShapeK::Fields(vec![("value", w.id(PTR, 0), 0), ("functions", w.id(PTR, 0), 8)], false),
            Tk::Struct(..) => ShapeK::Fields(self.t.fields(t).list.iter().map(|f| (f.0.str(), w.id(f.1, 0), f.2)).collect(), self.t.is_union(t)),
            Tk::Tuple(_) => ShapeK::Fields(self.t.fields(t).list.iter().enumerate().map(|(i, f)| (nth(i), w.id(f.1, 0), f.2)).collect(), false),
            Tk::Enum(..) if plain => ShapeK::Names(self.t.variants(t).list.iter().map(|v| v.0.str()).collect()),
            Tk::Enum(..) => ShapeK::Variants(w.id(U32, 0), self.t.variants(t).list.iter().enumerate().map(|(i, v)| (v.0.str(), w.id(t, i as u32 + 1))).collect()),
            Tk::Ptr | Tk::Code(..) | Tk::Fn(..) | Tk::Unit | Tk::Never => ShapeK::Address(None),
        };
        Shape { name, size, k }
    }
}
