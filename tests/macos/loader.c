// Runs a program for macOS on Linux: loader LIBSYSTEM PROGRAM ARGUMENTS..
// LIBSYSTEM is made from system.c. Only what claudium and ld64.lld write is known.
#include "sys.h"
typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;
#ifdef __aarch64__
enum { CPU = 0x100000c, PAGE = 16384 };
__asm__(".globl _start\n_start: mov x0, sp\nand sp, x0, #-16\nb begin");
#else
enum { CPU = 0x1000007, PAGE = 4096 };
__asm__(".globl _start\n_start: mov %rsp, %rdi\nand $-16, %rsp\ncall begin");
#endif
typedef struct { u32 magic, cpu, sub, type, count, size, flags, more; } Header;
typedef struct { u32 cmd, size; char name[16]; u64 at, n, from, bytes; u32 most, may, sections, flags; } Segment;
typedef struct { char name[16], segment[16]; u64 at, n; u32 from, align, rel, rels, flags, a, b, c; } Section;
typedef struct { u32 cmd, size, rebase, rebase_n, bind, bind_n, weak, weak_n, lazy, lazy_n, exports, exports_n; } Info;
typedef struct { u32 cmd, size, syms, n, strs, strs_n; } Symtab;
typedef struct { u32 str; u8 type, sect; short desc; u64 value; } Sym;
typedef struct { u8 *file; long slide; Segment *seg[16]; int segs; Info *info; Symtab *syms; u64 entry; int main, lib[8], uses; } Image;
static Image libs[8], prog;
static int loaded;

static u64 uleb(u8 **p) {
    u64 v = 0;
    for (int s = 0;; s += 7) {
        u8 b = *(*p)++;
        v |= (u64)(b & 127) << s;
        if (!(b & 128)) return v;
    }
}
static u64 find(const char *name, int from) {
    if (from >= loaded) stop("no such library for ", name);
    Image *l = libs + from;
    Sym *s = (Sym *)(l->file + l->syms->syms);
    for (u32 i = 0; i < l->syms->n; i++)
        if ((s[i].type & 0xf) == 0xf && same((char *)l->file + l->syms->strs + s[i].str, name)) return s[i].value + l->slide;
    stop("no such function: ", name);
}
static void rebase(Image *m) {
    u8 *p = m->file + m->info->rebase, *end = p + m->info->rebase_n;
    u64 at = 0, n, skip;
    while (p < end) {
        u8 op = *p & 0xf0, k = *p & 15;
        p++;
        n = 0, skip = 0;
        if (op == 0) break;
        else if (op == 0x10) { if (k != 1) stop("rebase type", ""); }
        else if (op == 0x20) at = m->seg[k]->at + m->slide + uleb(&p);
        else if (op == 0x30) at += uleb(&p);
        else if (op == 0x40) at += k * 8;
        else if (op == 0x50) n = k;
        else if (op == 0x60) n = uleb(&p);
        else if (op == 0x70) n = 1, skip = uleb(&p);
        else if (op == 0x80) n = uleb(&p), skip = uleb(&p);
        else stop("rebase code", "");
        while (n--) *(u64 *)at += m->slide, at += 8 + skip;
    }
}
static void bind(Image *m, u32 from, u32 size, int lazy) {
    u8 *p = m->file + from, *end = p + size;
    u64 at = 0, n, skip;
    const char *name = "";
    long add = 0;
    int from_lib = 0;
    while (p < end) {
        u8 op = *p & 0xf0, k = *p & 15;
        p++;
        n = 0, skip = 0;
        if (op == 0) { if (lazy) continue; else break; }
        else if (op == 0x10) from_lib = m->lib[k - 1];
        else if (op == 0x40) { name = (char *)p; p += length(name) + 1; }
        else if (op == 0x50) { if (k != 1) stop("bind type", ""); }
        else if (op == 0x60) add = uleb(&p);
        else if (op == 0x70) at = m->seg[k]->at + m->slide + uleb(&p);
        else if (op == 0x80) at += uleb(&p);
        else if (op == 0x90) n = 1;
        else if (op == 0xa0) n = 1, skip = uleb(&p);
        else if (op == 0xb0) n = 1, skip = k * 8;
        else if (op == 0xc0) n = uleb(&p), skip = uleb(&p);
        else stop("bind code", "");
        while (n--) *(u64 *)at = find(name, from_lib) + add, at += 8 + skip;
    }
}
static void load(Image *m, const char *path);
static void finish(Image *m);
// The number of a library, which is loaded the first time. Only the stand-in for
// libSystem and files next to the program are known.
static int library(const char *name, const char *program) {
    static const char own[] = "@executable_path/";
    static char names[8][256];
    if (same(name, "/usr/lib/libSystem.B.dylib")) return 0;
    for (int i = 1; i < loaded; i++) if (same(names[i], name)) return i;
    unsigned long n = sizeof own - 1, dir = 0;
    for (unsigned long i = 0; i < n; i++) if (name[i] != own[i]) stop("no such library: ", name);
    for (unsigned long i = 0; program[i]; i++) if (program[i] == '/') dir = i + 1;
    static char path[4096];
    if (loaded == 8 || dir + length(name) > 4000 || length(name) > 255) stop("too much: ", name);
    memcpy(names[loaded], name, length(name) + 1);
    memcpy(path, program, dir);
    memcpy(path + dir, name + n, length(name + n) + 1);
    int me = loaded++;
    load(libs + me, path);
    finish(libs + me);
    return me;
}
static void load(Image *m, const char *path) {
    long fd = S(openat, -100, path, 0), size = fd < 0 ? 0 : S(lseek, fd, 0, 2);
    if (size <= 0) stop("cannot read ", path);
    m->file = (u8 *)S(mmap, 0, size, 1, 2, fd, 0);
    S(close, fd);
    Header *h = (Header *)m->file;
    if (h->magic != 0xfeedfacf || h->cpu != CPU) stop("not for macOS on this CPU: ", path);
    if (h->type == 2 && !(h->flags & 0x200000)) stop("not PIE: ", path);
    u64 low = -1, high = 0;
    int system = 0, version = 0, sign = 0;
    u8 *c = (u8 *)(h + 1);
    for (u32 i = 0; i < h->count; i++, c += ((u32 *)c)[1]) {
        u32 cmd = *(u32 *)c;
        if (cmd == 0x19) {
            Segment *s = (Segment *)c;
            m->seg[m->segs++] = s;
            if (same(s->name, "__PAGEZERO")) continue;
            // The rules that the real one has, too.
            if (s->at % PAGE || s->from % PAGE || s->bytes > s->n || s->from + s->bytes > size) stop("bad segment: ", s->name);
            if ((s->may & 6) == 6) stop("writable code: ", s->name);
            if (s->at < low) low = s->at;
            if (s->at + s->n > high) high = s->at + s->n;
        } else if (cmd == 0x80000022) m->info = (Info *)c;
        else if (cmd == 2) m->syms = (Symtab *)c;
        else if (cmd == 0x80000028) m->entry = *(u64 *)(c + 8), m->main = 1;
        else if (cmd == 0x80000034) stop("chained fixups are not known here", "");
        else if (cmd == 0xc) {
            const char *name = (char *)c + ((u32 *)c)[2];
            system |= same(name, "/usr/lib/libSystem.B.dylib");
            if (m->uses == 8) stop("too many libraries: ", path);
            m->lib[m->uses++] = library(name, path);
        }
        else if (cmd == 0x32) version = ((u32 *)c)[2] == 1 && ((u32 *)c)[3] == 11 << 16;
        else if (cmd == 0x1d) sign = 1;
    }
    if (h->type == 2 && (!system || !version || !m->main || (CPU == 0x100000c && !sign))) stop("something is missing in ", path);
    high = (high + PAGE - 1) & -PAGE;
    u64 at = S(mmap, 0, high - low + PAGE, 3, 0x4022, -1, 0);
    m->slide = ((at + PAGE - 1) & -PAGE) - low;
    for (int i = 0; i < m->segs; i++) memcpy((void *)(m->seg[i]->at + m->slide), m->file + m->seg[i]->from, m->seg[i]->bytes);
}
static void finish(Image *m) {
    if (m->info) {
        rebase(m);
        bind(m, m->info->bind, m->info->bind_n, 0);
        bind(m, m->info->lazy, m->info->lazy_n, 1);
        if (m->info->weak_n > 1) stop("weak names are not known here", "");
    }
    for (int i = 0; i < m->segs; i++) {
        Segment *s = m->seg[i];
        Section *x = (Section *)(s + 1);
        // system.c gives every thread 256 zero bytes for its variables.
        for (u32 k = 0; k < s->sections; k++)
            if ((x[k].flags & 255) == 0x11 || ((x[k].flags & 255) == 0x12 && x[k].n > 256)) stop("variables of a thread", "");
        if (s->may) S(mprotect, s->at + m->slide, (s->n + PAGE - 1) & -PAGE, s->may);
    }
}
void begin(long *sp) {
    long argc = *sp;
    char **argv = (char **)sp + 1, **env = argv + argc + 1;
    if (argc < 3) stop("loader LIBSYSTEM PROGRAM ARGUMENTS..", "");
    loaded = 1;
    load(libs, argv[1]);
    finish(libs);
    load(&prog, argv[2]);
    finish(&prog);
    ((void (*)(int, char **, char **))find("_stand_in_start", 0))(argc - 2, argv + 2, env);
    u64 text = 0;
    for (int i = 0; i < prog.segs; i++)
        if (same(prog.seg[i]->name, "__TEXT")) text = prog.seg[i]->at + prog.slide;
    int r = ((int (*)(int, char **, char **))(text + prog.entry))(argc - 2, argv + 2, env);
    S(exit_group, r);
}
