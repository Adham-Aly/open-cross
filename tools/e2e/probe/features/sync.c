/* Two threads hand an event back and forth. */
#include <windows.h>
#include <stdio.h>
static HANDLE a, b;
static DWORD WINAPI other(void *p) { for (int i = 0; i < 20000; i++) { WaitForSingleObject(a, INFINITE); SetEvent(b); } return 0; }
int main(void)
{
    a = CreateEventW(0, 0, 0, 0); b = CreateEventW(0, 0, 0, 0);
    HANDLE t = CreateThread(0, 0, other, 0, 0, 0);
    LARGE_INTEGER f, s, e; QueryPerformanceFrequency(&f); QueryPerformanceCounter(&s);
    for (int i = 0; i < 20000; i++) { SetEvent(a); WaitForSingleObject(b, INFINITE); }
    QueryPerformanceCounter(&e); WaitForSingleObject(t, INFINITE);
    printf("20000 round trips: %.0f ms\n", 1000.0 * (e.QuadPart - s.QuadPart) / f.QuadPart);
    return 0;
}
