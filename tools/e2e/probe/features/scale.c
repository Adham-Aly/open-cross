/* The scaling a program is told, without opening a window. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
int main(void)
{
    HDC d = GetDC(0);
    printf("%d-bit: system dpi %u, LOGPIXELSX %d, screen %dx%d, awareness %d, caption %d, icon %d\n", (int)sizeof(void *) * 8, GetDpiForSystem(),
           GetDeviceCaps(d, LOGPIXELSX), GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN),
           GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()), GetSystemMetrics(SM_CYCAPTION), GetSystemMetrics(SM_CXICON));
    return 0;
}
