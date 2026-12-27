/* Runs code from memory that was never made executable, as some old programs do. Build without NX_COMPAT. */
#include <windows.h>
#include <stdio.h>
int main(void)
{
    unsigned char *p = VirtualAlloc(NULL, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    p[0] = 0xb8; p[1] = 42; p[2] = p[3] = p[4] = 0; p[5] = 0xc3; /* mov eax,42; ret */
    printf("calling code in read-write memory\n"); fflush(stdout);
    printf("returned %d\n", ((int (*)(void))p)());
    return 0;
}
