// Stands in for libSystem on Linux. It is compiled for macOS with Apple's headers,
// so layouts, numbers and the way arguments are passed are the real ones.
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <spawn.h>
#include <stdarg.h>
#include <sys/event.h>
#include <sys/mman.h>
#include <sys/random.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syslimits.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#undef errno
#include "sys.h"
#ifdef __aarch64__
enum { PAGE = 16384 };
#else
enum { PAGE = 4096 };
#endif

// ---- threads ----
typedef struct Block { struct Block *self; char *vars; int err; void *(*code)(void *); void *arg; char *stack; long size; char room[256]; } Block;
static Block first;
static Block *me(void) {
    Block *b;
#ifdef __aarch64__
    __asm__ volatile("mrs %0, tpidr_el0" : "=r"(b));
#else
    __asm__ volatile("movq %%fs:0, %0" : "=r"(b));
#endif
    return b;
}
int *__error(void) { return &me()->err; }
// Finds a variable of this thread; must leave all other registers alone.
#ifdef __aarch64__
__asm__(".globl __tlv_bootstrap\n.p2align 2\n__tlv_bootstrap: ldr x16, [x0, #16]\nmrs x0, tpidr_el0\nldr x0, [x0, #8]\nadd x0, x0, x16\nret");
#else
__asm__(".globl __tlv_bootstrap\n__tlv_bootstrap: movq 16(%rdi), %rax\naddq %fs:8, %rax\nret");
#endif
__attribute__((used)) static void late(void) { stop("called late", ""); }
void binder(void) __asm__("dyld_stub_binder");
void binder(void) { late(); }

static int number(L e) {
    switch (e) {
    case 11: return EAGAIN;
    case 35: return EDEADLK;
    case 36: return ENAMETOOLONG;
    case 38: return ENOSYS;
    case 39: return ENOTEMPTY;
    case 40: return ELOOP;
    case 88: return ENOTSOCK;
    case 90: return EMSGSIZE;
    case 92: return ENOPROTOOPT;
    case 95: return ENOTSUP;
    case 97: return EAFNOSUPPORT;
    case 98: return EADDRINUSE;
    case 99: return EADDRNOTAVAIL;
    case 100: return ENETDOWN;
    case 101: return ENETUNREACH;
    case 103: return ECONNABORTED;
    case 104: return ECONNRESET;
    case 105: return ENOBUFS;
    case 106: return EISCONN;
    case 107: return ENOTCONN;
    case 110: return ETIMEDOUT;
    case 111: return ECONNREFUSED;
    case 113: return EHOSTUNREACH;
    case 114: return EALREADY;
    case 115: return EINPROGRESS;
    }
    if (e > 34) stop("an error number is missing in system.c", "");
    return e;
}
static L give(L r) {
    if (r >= 0 || r < -4095) return r;
    me()->err = number(-r);
    return -1;
}
static L bad(int e) { me()->err = e; return -1; }

int pthread_attr_init(pthread_attr_t *a) { a->__sig = 0x54485441; a->__opaque[0] = 0; *(long *)(a->__opaque + 8) = 524288; return 0; }
int pthread_attr_destroy(pthread_attr_t *a) { a->__sig = 0; return 0; }
int pthread_attr_setdetachstate(pthread_attr_t *a, int how) {
    if (a->__sig != 0x54485441 || (how != PTHREAD_CREATE_DETACHED && how != PTHREAD_CREATE_JOINABLE)) return EINVAL;
    a->__opaque[0] = how == PTHREAD_CREATE_DETACHED;
    return 0;
}
int pthread_attr_setstacksize(pthread_attr_t *a, size_t n) {
    if (a->__sig != 0x54485441 || n % PAGE || n < 16384) return EINVAL;
    *(long *)(a->__opaque + 8) = n;
    return 0;
}
__attribute__((used)) static void thread(Block *b) {
    b->code(b->arg);
    // Nothing may touch the stack once it is gone.
#ifdef __aarch64__
    __asm__ volatile("mov x0, %0\nmov x1, %1\nmov x8, #215\nsvc #0\nmov x0, #0\nmov x8, #93\nsvc #0" :: "r"(b->stack), "r"(b->size) : "x0", "x1", "x8");
#else
    __asm__ volatile("syscall\nmovl $60, %%eax\nxorl %%edi, %%edi\nsyscall" :: "a"(11L), "D"(b->stack), "S"(b->size));
#endif
}
// Only threads of other libraries need these.
int pthread_key_create(pthread_key_t *k, void (*left)(void *)) { *k = 7; return 0; }
int pthread_setspecific(pthread_key_t k, const void *v) { return 0; }
int pthread_create(pthread_t *id, const pthread_attr_t *a, void *(*code)(void *), void *arg) {
    if (!a || a->__sig != 0x54485441 || !a->__opaque[0]) stop("only detached threads", "");
    long size = *(long *)(a->__opaque + 8) + 65536;
    char *stack = (char *)S(mmap, 0, size, 3, 0x4022, -1, 0);
    if ((L)stack < 0 && (L)stack > -4096) return EAGAIN;
    Block *b = (Block *)(stack + size - 1024);
    *b = (Block){ .self = b, .vars = b->room, .code = code, .arg = arg, .stack = stack, .size = size };
    L r;
#ifdef __aarch64__
    register L x0 __asm__("x0") = 0xD0F00, x1 __asm__("x1") = (L)b, x2 __asm__("x2") = 0, x3 __asm__("x3") = (L)b, x4 __asm__("x4") = 0, x8 __asm__("x8") = 220, x9 __asm__("x9") = (L)b;
    __asm__ volatile("svc #0\ncbnz x0, 1f\nmov x0, x9\nmov x29, #0\nbl _thread\n1:" : "+r"(x0) : "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x8), "r"(x9) : "memory", "cc", "x30");
    r = x0;
#else
    register L r10 __asm__("r10") = 0, r8 __asm__("r8") = (L)b, r9 __asm__("r9") = (L)b;
    __asm__ volatile("syscall\ntestq %%rax, %%rax\njnz 1f\nmovq %%r9, %%rdi\nxorl %%ebp, %%ebp\ncallq _thread\n1:" : "=a"(r) : "a"(56L), "D"(0xD0F00L), "S"(b), "d"(0L), "r"(r10), "r"(r8), "r"(r9) : "rcx", "r11", "memory", "cc");
#endif
    if (r < 0) return number(-r);
    *id = (pthread_t)b;
    return 0;
}

// ---- start and end ----
static int argc_;
static char **argv_, **env_;
int *_NSGetArgc(void) { return &argc_; }
char ***_NSGetArgv(void) { return &argv_; }
char ***_NSGetEnviron(void) { return &env_; }
void stand_in_start(int c, char **v, char **e) {
    argc_ = c, argv_ = v, env_ = e;
    first.self = &first, first.vars = first.room;
#ifdef __aarch64__
    __asm__ volatile("msr tpidr_el0, %0" :: "r"(&first));
#else
    S(arch_prctl, 0x1002, &first);
#endif
}
void _exit(int c) { S(exit_group, c); __builtin_unreachable(); }

// ---- memory ----
void *mmap(void *at, size_t n, int may, int flags, int fd, off_t from) {
    if (flags & ~(MAP_PRIVATE | MAP_ANON | MAP_NORESERVE) || !(flags & MAP_ANON) || fd != -1 || !n) return (void *)bad(EINVAL);
    // Pages of ARM64 have 16 KB there.
    n = (n + PAGE - 1) & -PAGE;
    L p = S(mmap, 0, n + PAGE, may, 0x4022, -1, 0);
    if (p < 0 && p > -4096) return (void *)give(p);
    L q = (p + PAGE - 1) & -PAGE;
    if (q > p) S(munmap, p, q - p);
    if (p + PAGE > q) S(munmap, q + n, p + PAGE - q);
    return (void *)q;
}
int munmap(void *at, size_t n) { return (L)at % PAGE || !n ? bad(EINVAL) : give(S(munmap, at, (n + PAGE - 1) & -PAGE)); }
int mprotect(void *at, size_t n, int may) { return (L)at % PAGE ? bad(EINVAL) : give(S(mprotect, at, (n + PAGE - 1) & -PAGE, may)); }
void *memmove(void *to, const void *from, size_t n) {
    volatile char *t = to;
    const char *f = from;
    if ((size_t)(t - f) >= n) for (size_t i = 0; i < n; i++) t[i] = f[i];
    else while (n--) t[n] = f[n];
    return to;
}
int memcmp(const void *a, const void *b, size_t n) {
    const unsigned char *x = a, *y = b;
    for (size_t i = 0; i < n; i++) if (x[i] != y[i]) return x[i] - y[i];
    return 0;
}
int bcmp(const void *a, const void *b, size_t n) { return memcmp(a, b, n); }
#undef bzero
void bzero(void *p, size_t n) { memset(p, 0, n); }
void __bzero(void *p, size_t n) { memset(p, 0, n); }
void memset_pattern16(void *to, const void *what, size_t n) { for (size_t i = 0; i < n; i++) ((volatile char *)to)[i] = ((const char *)what)[i & 15]; }
size_t strlen(const char *s) { return length(s); }
int __ulock_wait(uint32_t op, void *at, uint64_t old, uint32_t us) {
    if ((op & 0xff) != 1 || op & ~0x10000ff) stop("__ulock_wait", "");
    struct timespec t = { us / 1000000, us % 1000000 * 1000 };
    L r = S(futex, at, 128, (uint32_t)old, us ? &t : 0);
    return r < 0 ? -number(-r) : 0;
}
int __ulock_wake(uint32_t op, void *at, uint64_t thread) {
    if ((op & 0xff) != 1 || op & ~0x10001ff) stop("__ulock_wake", "");
    L r = S(futex, at, 129, op & 0x100 ? 0x7fffffff : 1);
    return r > 0 ? 0 : -ENOENT;
}

// ---- files ----
static unsigned char quiet[65536]; // no signal for a pipe that nobody reads
ssize_t read(int fd, void *to, size_t n) { return give(S(read, fd, to, n)); }
ssize_t write(int fd, const void *from, size_t n) {
    if (fd < 0 || !quiet[fd & 65535]) return give(S(write, fd, from, n));
    unsigned long pipe = 4096, old = 0, none[2] = { 0, 0 };
    S(sigprocmask, 0, &pipe, &old, 8);
    L r = S(write, fd, from, n);
    if (r == -32) S(sigtimedwait, &pipe, 0, none, 8);
    S(sigprocmask, 2, &old, 0, 8);
    return give(r);
}
int open(const char *path, int flags, ...) {
    va_list l;
    va_start(l, flags);
    int mode = flags & O_CREAT ? va_arg(l, int) : 0;
    va_end(l);
    if (flags & ~(3 | O_CREAT | O_EXCL | O_TRUNC | O_APPEND | O_DIRECTORY | O_CLOEXEC | O_NONBLOCK) || mode & ~07777) stop("flags of open", "");
#ifdef __aarch64__
    enum { FOLDER = 040000 };
#else
    enum { FOLDER = 0200000 };
#endif
    int f = (flags & 3) | (flags & O_CREAT ? 0100 : 0) | (flags & O_EXCL ? 0200 : 0) | (flags & O_TRUNC ? 01000 : 0) | (flags & O_APPEND ? 02000 : 0)
        | (flags & O_NONBLOCK ? 04000 : 0) | (flags & O_DIRECTORY ? FOLDER : 0) | (flags & O_CLOEXEC ? 02000000 : 0);
    return give(S(openat, -100, path, f, mode));
}
static void forget_queue(int fd);
int close(int fd) { if (fd >= 0) quiet[fd & 65535] = 0, forget_queue(fd); return give(S(close, fd)); }
off_t lseek(int fd, off_t by, int from) { return give(S(lseek, fd, by, from)); }
int fcntl(int fd, int what, ...) {
    va_list l;
    va_start(l, what);
    long v = what == F_GETFL || what == F_GETFD ? 0 : va_arg(l, int);
    va_end(l);
    L r;
    switch (what) {
    case F_SETFD: return give(S(fcntl, fd, 2, v));
    case F_GETFL: return r = give(S(fcntl, fd, 3)), r < 0 ? r : (r & 3) | (r & 04000 ? O_NONBLOCK : 0) | (r & 02000 ? O_APPEND : 0);
    case F_SETFL: return give(S(fcntl, fd, 4, (v & O_NONBLOCK ? 04000 : 0) | (v & O_APPEND ? 02000 : 0)));
    case F_DUPFD_CLOEXEC: return give(S(fcntl, fd, 1030, v));
    case F_SETNOSIGPIPE: r = give(S(fcntl, fd, 3)); if (r >= 0) quiet[fd & 65535] = v != 0; return r < 0 ? -1 : 0;
    }
    stop("fcntl", "");
}
int isatty(int fd) { char room[256]; return S(ioctl, fd, 21505, room) == 0 ? 1 : (bad(ENOTTY), 0); }
int access(const char *path, int how) { return give(S(faccessat, -100, path, how)); }
int rename(const char *a, const char *b) { return give(S(renameat, -100, a, -100, b)); }
int mkdir(const char *path, mode_t mode) { return give(S(mkdirat, -100, path, mode)); }
int rmdir(const char *path) { return give(S(unlinkat, -100, path, 0x200)); }
// Folders are refused with another number there.
int unlink(const char *path) { L r = S(unlinkat, -100, path, 0); return r == -21 ? bad(EPERM) : give(r); }
int chmod(const char *path, mode_t mode) { return give(S(fchmodat, -100, path, mode)); }
int fchmod(int fd, mode_t mode) { return give(S(fchmod, fd, mode)); }
char *getcwd(char *to, size_t n) { return give(S(getcwd, to, n)) < 0 ? 0 : to; }
int fstatat(int folder, const char *path, struct stat *to, int flags) {
    struct { unsigned mask, block; unsigned long attr; unsigned links, uid, gid; unsigned short mode, pad; unsigned long ino, size, blocks, more;
        struct { long s; unsigned ns; int pad; } a, b, c, m; unsigned rmajor, rminor, major, minor; unsigned long rest[32]; } x;
    if (folder != AT_FDCWD || flags & ~AT_SYMLINK_NOFOLLOW) stop("fstatat", "");
    L r = S(statx, -100, path, flags ? 0x100 : 0, 0x7ff, &x);
    if (r < 0) return give(r);
    memset(to, 0xee, sizeof *to);
    to->st_dev = x.major << 24 | x.minor, to->st_ino = x.ino, to->st_mode = x.mode, to->st_size = x.size;
    to->st_mtimespec.tv_sec = x.m.s, to->st_mtimespec.tv_nsec = x.m.ns;
    return 0;
}
typedef struct { int fd; long n, at; struct dirent one; char room[4096]; } Folder;
DIR *fdopendir(int fd) {
    struct { long a, b; } probe;
    L r = S(lseek, fd, 0, 1);
    if (r < 0) return give(r), (DIR *)0;
    Folder *f = mmap(0, sizeof(Folder), 3, MAP_PRIVATE | MAP_ANON, -1, 0);
    f->fd = fd;
    return (DIR *)f;
}
struct dirent *readdir(DIR *d) {
    Folder *f = (Folder *)d;
    if (f->at == f->n) {
        f->n = S(getdents, f->fd, f->room, sizeof f->room), f->at = 0;
        if (f->n <= 0) { give(f->n); f->n = 0; return 0; }
    }
    char *e = f->room + f->at;
    f->at += *(unsigned short *)(e + 16);
    f->one.d_ino = *(unsigned long *)e, f->one.d_type = e[18], f->one.d_namlen = length(e + 19);
    f->one.d_reclen = (21 + f->one.d_namlen + 1 + 3) & -4;
    memcpy(f->one.d_name, e + 19, f->one.d_namlen + 1);
    return &f->one;
}
int closedir(DIR *d) { int r = close(((Folder *)d)->fd); munmap(d, sizeof(Folder)); return r; }

// ---- signals and programs ----
int pthread_sigmask(int how, const sigset_t *new, sigset_t *old) {
    unsigned long n = new ? *new : 0, o = 0;
    if (how < SIG_BLOCK || how > SIG_SETMASK) return EINVAL;
    L r = S(sigprocmask, how - 1, new ? &n : 0, &o, 8);
    if (old) *old = o;
    return r < 0 ? number(-r) : 0;
}
int sigpending(sigset_t *to) { unsigned long s = 0; S(sigpending, &s, 8); *to = s; return 0; }
int sigwait(const sigset_t *set, int *which) { unsigned long s = *set; L r = S(sigtimedwait, &s, 0, 0, 8); return r < 0 ? number(-r) : (*which = r, 0); }
int posix_spawnattr_init(posix_spawnattr_t *a) { *a = 0; return 0; }
int posix_spawnattr_setflags(posix_spawnattr_t *a, short flags) { *a = (void *)(L)flags; return 0; }
int posix_spawnattr_destroy(posix_spawnattr_t *a) { return 0; }
// 16 bits for each of the three.
int posix_spawn_file_actions_init(posix_spawn_file_actions_t *f) { *f = 0; return 0; }
int posix_spawn_file_actions_destroy(posix_spawn_file_actions_t *f) { return 0; }
int posix_spawn_file_actions_adddup2(posix_spawn_file_actions_t *f, int from, int to) {
    if (from < 0 || from > 65535 || to < 0 || to > 2) stop("posix_spawn", "");
    *f = (void *)((L)*f | (L)from << to * 16);
    return 0;
}
static const char *spawn_folder;
int posix_spawn_file_actions_addchdir_np(posix_spawn_file_actions_t *f, const char *path) { spawn_folder = path; return 0; }
int posix_spawn_file_actions_addinherit_np(posix_spawn_file_actions_t *f, int fd) { return posix_spawn_file_actions_adddup2(f, fd, fd); }
int posix_spawn(pid_t *pid, const char *path, const posix_spawn_file_actions_t *f, const posix_spawnattr_t *a, char *const *args, char *const *env) {
    if ((L)*a != POSIX_SPAWN_CLOEXEC_DEFAULT) stop("flags of posix_spawn", "");
    int report[2] = { 0, 0 }, why = 0;
    S(pipe2, report, 02000000);
    L child = S(clone, 17);
    if (!child) {
        for (int i = 0; i < 3; i++) {
            int from = (L)*f >> i * 16 & 65535;
            if (from == i) S(fcntl, i, 2, 0); else S(dup3, from, i, 0);
        }
        // Closes the others when the program starts.
        sys(436, 3, ~0u, 4, 0, 0, 0);
        if (spawn_folder) why = -S(chdir, spawn_folder);
        if (!why) why = -S(execve, path, args, env);
        S(write, report[1], &why, 4);
        S(exit_group, 127);
    }
    spawn_folder = 0;
    S(close, report[1]);
    S(read, report[0], &why, 4);
    S(close, report[0]);
    if (why) S(wait4, child, 0, 0, 0);
    *pid = child;
    return number(why);
}
pid_t wait4(pid_t pid, int *status, int options, struct rusage *u) {
    if (u || options & ~WNOHANG) stop("wait4", "");
    return give(S(wait4, pid, status, options, 0));
}
int pipe(int *to) { return give(S(pipe2, to, 0)); }

// ---- time and the machine ----
int clock_gettime(clockid_t which, struct timespec *to) {
    return which != CLOCK_REALTIME && which != CLOCK_MONOTONIC ? bad(EINVAL) : give(S(clock_gettime, which == CLOCK_REALTIME ? 0 : 1, to));
}
int nanosleep(const struct timespec *t, struct timespec *left) { return give(S(nanosleep, t, left)); }
long sysconf(int what) {
    if (what != _SC_NPROCESSORS_ONLN) stop("sysconf", "");
    unsigned long set[16] = { 0 }, n = 0;
    S(affinity, 0, sizeof set, set);
    for (int i = 0; i < 16; i++) for (unsigned long s = set[i]; s; s &= s - 1) n++;
    return n;
}
int getentropy(void *to, size_t n) { return n > 256 ? bad(EIO) : give(S(getrandom, to, n, 0)) < 0 ? -1 : 0; }
int getrlimit(int which, struct rlimit *to) {
    if (which != RLIMIT_NOFILE) stop("getrlimit", "");
    L r = give(S(prlimit, 0, 7, 0, to));
    to->rlim_max = RLIM_INFINITY;
    return r;
}
int setrlimit(int which, const struct rlimit *from) {
    if (which != RLIMIT_NOFILE) stop("setrlimit", "");
    if (from->rlim_cur > OPEN_MAX) return bad(EINVAL);
    struct rlimit now;
    S(prlimit, 0, 7, 0, &now);
    now.rlim_cur = from->rlim_cur < now.rlim_max ? from->rlim_cur : now.rlim_max;
    return give(S(prlimit, 0, 7, &now, 0));
}
int poll(struct pollfd *list, nfds_t n, int ms) {
    struct timespec t = { ms / 1000, ms % 1000 * 1000000L };
    return give(S(ppoll, list, n, ms < 0 ? 0 : &t, 0, 8));
}

// ---- network ----
static const void *there(const struct sockaddr *a, socklen_t n, unsigned char *room) {
    if (!a) return 0;
    if (n > 128) stop("address", "");
    memcpy(room, a, n);
    *(unsigned short *)room = a->sa_family == AF_INET6 ? 10 : a->sa_family;
    return room;
}
static void back(struct sockaddr *a, socklen_t *n) {
    if (!a) return;
    int f = *(unsigned short *)a;
    a->sa_len = *n, a->sa_family = f == 10 ? AF_INET6 : f;
}
int socket(int family, int kind, int protocol) {
    if ((family != AF_INET && family != AF_INET6) || (kind != SOCK_STREAM && kind != SOCK_DGRAM)) return bad(EAFNOSUPPORT);
    return give(S(socket, family == AF_INET6 ? 10 : 2, kind, protocol));
}
int connect(int fd, const struct sockaddr *a, socklen_t n) { unsigned char r[128]; return give(S(connect, fd, there(a, n, r), n)); }
int bind(int fd, const struct sockaddr *a, socklen_t n) { unsigned char r[128]; return give(S(bind, fd, there(a, n, r), n)); }
int listen(int fd, int waiting) { return give(S(listen, fd, waiting)); }
int shutdown(int fd, int how) { return give(S(shutdown, fd, how)); }
int accept(int fd, struct sockaddr *a, socklen_t *n) {
    // The new one waits or not as the old one does.
    L how = S(fcntl, fd, 3), r = give(S(accept4, fd, a, n, how & 04000));
    if (r >= 0) back(a, n);
    return r;
}
int getsockname(int fd, struct sockaddr *a, socklen_t *n) { L r = give(S(getsockname, fd, a, n)); if (r >= 0) back(a, n); return r; }
ssize_t sendto(int fd, const void *from, size_t n, int flags, const struct sockaddr *a, socklen_t an) {
    unsigned char r[128];
    if (flags) stop("flags of sendto", "");
    return give(S(sendto, fd, from, n, quiet[fd & 65535] ? 0x4000 : 0, there(a, an, r), an));
}
ssize_t recvfrom(int fd, void *to, size_t n, int flags, struct sockaddr *a, socklen_t *an) {
    if (flags & ~MSG_DONTWAIT) stop("flags of recvfrom", "");
    L r = give(S(recvfrom, fd, to, n, flags ? 0x40 : 0, a, an));
    if (r >= 0) back(a, an);
    return r;
}
static int option(int *level, int name) {
    if (*level == IPPROTO_TCP) return name == 1 ? 1 : -1;
    if (*level != SOL_SOCKET) return -1;
    *level = 1;
    return name == SO_REUSEADDR ? 2 : name == SO_ERROR ? 4 : name == SO_RCVTIMEO ? 20 : name == SO_SNDTIMEO ? 21 : -1;
}
int setsockopt(int fd, int level, int name, const void *v, socklen_t n) {
    if (level == SOL_SOCKET && name == SO_NOSIGPIPE) return quiet[fd & 65535] = *(int *)v, 0;
    int k = option(&level, name);
    return k < 0 ? bad(ENOPROTOOPT) : give(S(setsockopt, fd, level, k, v, n));
}
int getsockopt(int fd, int level, int name, void *v, socklen_t *n) {
    int k = option(&level, name);
    if (k < 0) return bad(ENOPROTOOPT);
    L r = give(S(getsockopt, fd, level, k, v, n));
    if (r >= 0 && level == 1 && k == 4) *(int *)v = number(*(int *)v);
    return r;
}

// ---- waiting for many ----
// One epoll for each queue, with a bell; what is watched for a file is in a table.
typedef struct { void *read, *write; char on; } Watched;
typedef struct { int bell; void *user; Watched of[65536]; } Queue;
static Queue *queues[65536];
#ifdef __aarch64__
typedef struct { unsigned events; long data; } Event;
#else
typedef struct { unsigned events; long data; } __attribute__((packed)) Event;
#endif
static L set(int q, long fd, char on) {
    Watched *w = &queues[q]->of[fd];
    Event e = { (on & 1 ? 1 : 0) | (on & 2 ? 4 : 0), fd };
    L r = 0;
    // A closed file has left the queue by itself.
    if (on) { r = S(epoll_ctl, q, 3, fd, &e); if (r == -2) r = S(epoll_ctl, q, 1, fd, &e); }
    else S(epoll_ctl, q, 2, fd, &e);
    w->on = r < 0 ? 0 : on;
    return r;
}
// The bell is a file of its own here. As long as `q` is open nobody else gets its number.
static void forget_queue(int q) {
    if (q > 65535 || !queues[q]) return;
    if (queues[q]->bell >= 0) S(close, queues[q]->bell);
    munmap(queues[q], sizeof(Queue));
    queues[q] = 0;
}
int kqueue(void) {
    L q = give(S(epoll_create, 0));
    if (q < 0) return q;
    if (q > 65535) stop("too many files", "");
    queues[q] = mmap(0, sizeof(Queue), 3, MAP_PRIVATE | MAP_ANON, -1, 0);
    queues[q]->bell = -1;
    return q;
}
int kevent(int q, const struct kevent *new, int n, struct kevent *to, int most, const struct timespec *t) {
    Queue *k = queues[q];
    for (int i = 0; i < n; i++) {
        const struct kevent *c = new + i;
        if (c->filter == EVFILT_USER) {
            if (c->flags & EV_ADD) {
                if (!(c->flags & EV_CLEAR)) stop("bell", "");
                k->bell = S(eventfd, 0, 02000000), k->user = c->udata;
                if (k->bell < 0) stop("no bell", "");
                Event e = { 1 | 1u << 31, -1 };
                S(epoll_ctl, q, 1, k->bell, &e);
            } else if (c->fflags & NOTE_TRIGGER) {
                if (k->bell < 0) return bad(ENOENT);
                long one = 1;
                S(write, k->bell, &one, 8);
            }
            continue;
        }
        if ((c->filter != EVFILT_READ && c->filter != EVFILT_WRITE) || c->ident > 65535 || c->fflags || c->data) stop("kevent", "");
        int bit = c->filter == EVFILT_READ ? 1 : 2;
        Watched *w = k->of + c->ident;
        if (S(fcntl, c->ident, 3) < 0) return bad(EBADF);
        if (c->flags == EV_DELETE) {
            if (!(w->on & bit)) return bad(ENOENT);
            set(q, c->ident, w->on & ~bit);
        } else if (c->flags == (EV_ADD | EV_ONESHOT)) {
            *(bit == 1 ? &w->read : &w->write) = c->udata;
            L r = set(q, c->ident, w->on | bit);
            if (r < 0) return give(r);
        } else stop("flags of kevent", "");
    }
    if (!most) return 0;
    Event e[128];
    L ms = t ? t->tv_sec * 1000 + (t->tv_nsec + 999999) / 1000000 : -1, got = S(epoll_pwait, q, e, most / 2 < 128 ? most / 2 : 128, ms, 0, 8);
    int out = 0;
    for (int i = 0; i < got; i++) {
        if (e[i].data == -1) { to[out++] = (struct kevent){ .filter = EVFILT_USER, .flags = EV_CLEAR, .udata = k->user }; continue; }
        Watched *w = k->of + e[i].data;
        int done = ((e[i].events & (1 | 8 | 16) ? 1 : 0) | (e[i].events & (4 | 8 | 16) ? 2 : 0)) & w->on;
        if (done & 1) to[out++] = (struct kevent){ .ident = e[i].data, .filter = EVFILT_READ, .flags = EV_ONESHOT, .udata = w->read };
        if (done & 2) to[out++] = (struct kevent){ .ident = e[i].data, .filter = EVFILT_WRITE, .flags = EV_ONESHOT, .udata = w->write };
        set(q, e[i].data, w->on & ~done);
    }
    return got < 0 ? give(got) : out;
}
