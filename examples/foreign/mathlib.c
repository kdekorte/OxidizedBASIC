#include <stdint.h>

int64_t bas_add(int64_t a, int64_t b) {
    return a + b;
}

double bas_scale(double x, double factor) {
    return x * factor;
}

/* ByRef Long: adds b into a and returns the old a. */
int64_t bas_bump(int64_t *a, int64_t b) {
    int64_t old = *a;
    *a = old + b;
    return old;
}

/* ByRef Double: halves x in place. */
int64_t bas_halve(double *x) {
    *x = *x / 2.0;
    return 0;
}

/* String: returns the length of s. */
int64_t bas_len(const char *s) {
    int64_t n = 0;
    while (s[n]) n++;
    return n;
}

/* ByRef String: writes "hello" over the first five bytes of s (its buffer
   is at least that long). */
int64_t bas_upper(char *s) {
    int64_t n = 0;
    while (s[n]) { if (s[n] >= 'a' && s[n] <= 'z') s[n] -= 32; n++; }
    return n;
}

/* Three arguments of mixed kinds: a Long scaled by a Double, plus a Long. */
double bas_mix3(int64_t a, double x, int64_t b) {
    return (double)a * x + (double)b;
}

/* Six integer-class and eight Double arguments, in declared order. */
double bas_sum14(int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, int64_t f,
                 double x0, double x1, double x2, double x3,
                 double x4, double x5, double x6, double x7) {
    return (double)(a + b + c + d + e + f) + x0 + x1 + x2 + x3 + x4 + x5 + x6 + x7;
}

/* Eight integer-class arguments: the seventh and eighth are passed on the stack. */
int64_t bas_sum8(int64_t a, int64_t b, int64_t c, int64_t d,
                 int64_t e, int64_t f, int64_t g, int64_t h) {
    return a + b + c + d + e + f + g + h;
}

/* Seven integer-class arguments, the seventh on the stack, and a ByRef pointer
   that is the eighth: it receives the sum of the first seven. */
int64_t bas_sumto(int64_t a, int64_t b, int64_t c, int64_t d,
                  int64_t e, int64_t f, int64_t g, int64_t *out) {
    *out = a + b + c + d + e + f + g;
    return 0;
}

/* Nine Double arguments: the ninth is passed on the stack. */
double bas_sum9d(double x0, double x1, double x2, double x3, double x4,
                 double x5, double x6, double x7, double x8) {
    return x0 + x1 + x2 + x3 + x4 + x5 + x6 + x7 + x8;
}

/* A mix of every kind: ByVal Long and Double and String, and ByRef Long, Double
   and String. Returns a + x; writes a*10 to *ri, x*2 to *rd, and 'Z' over the
   first byte of rs. */
double bas_mixall(int64_t a, double x, const char *s, int64_t *ri,
                  double *rd, char *rs) {
    (void)s;
    *ri = a * 10;
    *rd = x * 2.0;
    rs[0] = 'Z';
    return (double)a + x;
}
/* Six integer-class and eight Double arguments in registers, then a Long and a
   Double on the stack, in that order. */
double bas_mixstack(int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, int64_t f,
                    double x0, double x1, double x2, double x3,
                    double x4, double x5, double x6, double x7,
                    int64_t g, double x8) {
    return (double)(a + b + c + d + e + f) + x0 + x1 + x2 + x3 + x4 + x5 + x6 + x7
         + (double)g + x8;
}



