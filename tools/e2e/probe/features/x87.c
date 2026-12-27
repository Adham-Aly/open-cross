/* x87 arithmetic: 80-bit or reduced to 64-bit, and how long it takes. */
#include <windows.h>
#include <stdio.h>
int main(void)
{
    volatile long double one = 1.0L, eps = 1.0L;
    int bits = 0;
    while (one + eps / 2 != one) { eps /= 2; bits++; }
    LARGE_INTEGER f, a, b;
    QueryPerformanceFrequency(&f); QueryPerformanceCounter(&a);
    long double x = 1.0L;
    for (int i = 1; i < 20000000; i++) x += 1.0L / ((long double)i * i);
    QueryPerformanceCounter(&b);
    char v[32] = "";
    GetEnvironmentVariableA("FEX_X87REDUCEDPRECISION", v, sizeof v);
    printf("x87 mantissa bits=%d sum=%.17f time=%.0f ms FEX_X87REDUCEDPRECISION='%s'\n", bits + 1, (double)x, 1000.0 * (b.QuadPart - a.QuadPart) / f.QuadPart, v);
    return 0;
}
