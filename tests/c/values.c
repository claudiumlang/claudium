#include <stdint.h>
#include <stdarg.h>
#ifdef _WIN32
#define API __declspec(dllexport)
int _fltused;
#else
#define API
#endif
typedef struct { double a, b, c; int32_t d; } Big;
typedef struct { int64_t n; double x; } Mix;
typedef struct { float x, y, z; } V3;
typedef struct { int8_t a; int16_t b; } Tiny;
typedef union { int32_t i; float f; double d; } Any;
// Compilers count on small numbers filling 32 bits.
API int32_t wide(int8_t a, int16_t b, uint8_t c, uint16_t d) { return a + b + c + d; }
API int32_t late_small(int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, int64_t f, int8_t g, int16_t h) { return g + h; }
API int32_t ask(int8_t (*f)(int16_t), int16_t x) { return f(x); }
API Big big(Big b, int k) { b.a *= k; b.d += k; return b; }
API double take(double p, Big b, Mix m, V3 v, Tiny t) { return p + b.a + b.b + b.c + b.d + m.n + m.x + v.x + v.y + v.z + t.a + t.b; }
API Mix mix(Mix m) { m.n++; m.x /= 2; return m; }
API V3 v3(V3 v, float k) { v.x *= k; v.y *= k; v.z *= k; return v; }
API Tiny tiny(Tiny t) { t.a = -t.a; t.b = -t.b; return t; }
API int64_t late(int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, Mix m, struct { int64_t p, q; } s, int64_t f) { return a+b*2+c*3+d*4+e*5+m.n*6+(int64_t)m.x*7+s.p*8+s.q*9+f*10; }
API double sums(int n, ...) { va_list l; va_start(l, n); double s = 0; for (int i = 0; i < n; i++) s += i % 2 ? va_arg(l, double) : (double)va_arg(l, int64_t); va_end(l); return s; }
API Any any(Any a) { a.d = a.d * 2; return a; }
typedef struct { int32_t quot, rem; } Div;
typedef struct { double re, im; } Complex;
typedef struct { float all[4]; } Four;
API Div split(int32_t a, int32_t b) { return (Div){ a / b, a % b }; }
API Complex root(Complex z) { return (Complex){ z.im, z.re < 0 ? 2 : -2 }; }
API double fours(Four a, Four b, Four c) { double s = 0; for (int i = 0; i < 4; i++) { s = s * 3 + a.all[i] + b.all[i] * 2 + c.all[i]; } return s; }
API Four four(Four a) { for (int i = 0; i < 4; i++) a.all[i] += i; return a; }
