// Linux system calls without a C library, on both CPUs.
#pragma once
typedef long L;
#ifdef __aarch64__
enum { N_read = 63, N_write = 64, N_openat = 56, N_close = 57, N_statx = 291, N_lseek = 62, N_mmap = 222, N_mprotect = 226, N_munmap = 215,
    N_sigprocmask = 135, N_sigpending = 136, N_sigtimedwait = 137, N_ioctl = 29, N_faccessat = 48, N_dup3 = 24, N_nanosleep = 101, N_socket = 198,
    N_connect = 203, N_accept4 = 242, N_sendto = 206, N_recvfrom = 207, N_shutdown = 210, N_bind = 200, N_listen = 201, N_getsockname = 204,
    N_setsockopt = 208, N_getsockopt = 209, N_clone = 220, N_execve = 221, N_chdir = 49, N_exit = 93, N_exit_group = 94, N_wait4 = 260, N_fcntl = 25,
    N_getdents = 61, N_getcwd = 17, N_renameat = 38, N_mkdirat = 34, N_unlinkat = 35, N_fchmodat = 53, N_fchmod = 52, N_clock_gettime = 113,
    N_affinity = 123, N_epoll_create = 20, N_epoll_ctl = 21, N_epoll_pwait = 22, N_eventfd = 19, N_pipe2 = 59, N_prlimit = 261, N_getrandom = 278,
    N_futex = 98, N_ppoll = 73 };
static inline L sys(L n, L a, L b, L c, L d, L e, L f) {
    register L x8 __asm__("x8") = n, x0 __asm__("x0") = a, x1 __asm__("x1") = b, x2 __asm__("x2") = c, x3 __asm__("x3") = d, x4 __asm__("x4") = e, x5 __asm__("x5") = f;
    __asm__ volatile("svc #0" : "+r"(x0) : "r"(x8), "r"(x1), "r"(x2), "r"(x3), "r"(x4), "r"(x5) : "memory", "cc");
    return x0;
}
#else
enum { N_read = 0, N_write = 1, N_openat = 257, N_close = 3, N_statx = 332, N_lseek = 8, N_mmap = 9, N_mprotect = 10, N_munmap = 11,
    N_sigprocmask = 14, N_sigpending = 127, N_sigtimedwait = 128, N_ioctl = 16, N_faccessat = 269, N_dup3 = 292, N_nanosleep = 35, N_socket = 41,
    N_connect = 42, N_accept4 = 288, N_sendto = 44, N_recvfrom = 45, N_shutdown = 48, N_bind = 49, N_listen = 50, N_getsockname = 51,
    N_setsockopt = 54, N_getsockopt = 55, N_clone = 56, N_execve = 59, N_chdir = 80, N_exit = 60, N_exit_group = 231, N_wait4 = 61, N_fcntl = 72,
    N_getdents = 217, N_getcwd = 79, N_renameat = 264, N_mkdirat = 258, N_unlinkat = 263, N_fchmodat = 268, N_fchmod = 91, N_clock_gettime = 228,
    N_affinity = 204, N_epoll_create = 291, N_epoll_ctl = 233, N_epoll_pwait = 281, N_eventfd = 290, N_pipe2 = 293, N_prlimit = 302, N_getrandom = 318,
    N_futex = 202, N_ppoll = 271, N_arch_prctl = 158 };
static inline L sys(L n, L a, L b, L c, L d, L e, L f) {
    register L r10 __asm__("r10") = d, r8 __asm__("r8") = e, r9 __asm__("r9") = f;
    __asm__ volatile("syscall" : "+a"(n) : "D"(a), "S"(b), "d"(c), "r"(r10), "r"(r8), "r"(r9) : "rcx", "r11", "memory", "cc");
    return n;
}
#endif
#define S(n, ...) S_(n, ##__VA_ARGS__, 0, 0, 0, 0, 0, 0)
#define S_(n, a, b, c, d, e, f, ...) sys(N_##n, (L)(a), (L)(b), (L)(c), (L)(d), (L)(e), (L)(f))
void *memcpy(void *to, const void *from, unsigned long n) {
    for (unsigned long i = 0; i < n; i++) ((volatile char *)to)[i] = ((const char *)from)[i];
    return to;
}
void *memset(void *to, int c, unsigned long n) {
    for (unsigned long i = 0; i < n; i++) ((volatile char *)to)[i] = c;
    return to;
}
static int same(const char *a, const char *b) {
    while (*a && *a == *b) a++, b++;
    return *a == *b;
}
static unsigned long length(const char *s) {
    unsigned long n = 0;
    while (s[n]) n++;
    return n;
}
_Noreturn static void stop(const char *why, const char *what) {
    S(write, 2, "macos stand-in: ", 16);
    S(write, 2, why, length(why));
    S(write, 2, what, length(what));
    S(write, 2, "\n", 1);
    S(exit_group, 99);
    __builtin_unreachable();
}
