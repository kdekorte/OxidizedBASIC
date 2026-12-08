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
