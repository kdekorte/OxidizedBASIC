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
