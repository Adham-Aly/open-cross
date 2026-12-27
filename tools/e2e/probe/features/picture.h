/* Saves what a window of this program shows, and returns how many different colours it has (at most 1000). */
#include <windows.h>
#include <stdlib.h>
static int compare(const void *a, const void *b) { DWORD x = *(const DWORD *)a, y = *(const DWORD *)b; return x < y ? -1 : x > y; }
static int save_picture(HWND h, const wchar_t *path)
{
    RECT r; GetClientRect(h, &r);
    HDC d = GetDC(h), m = CreateCompatibleDC(d); DWORD *pixels, size = r.right * r.bottom * 4, n; int colours = 1;
    BITMAPINFO b = {{sizeof b.bmiHeader, r.right, r.bottom, 1, 32}};
    BITMAPFILEHEADER f = {0x4d42, sizeof f + sizeof b.bmiHeader + size, 0, 0, sizeof f + sizeof b.bmiHeader};
    SelectObject(m, CreateDIBSection(m, &b, DIB_RGB_COLORS, (void **)&pixels, 0, 0));
    BitBlt(m, 0, 0, r.right, r.bottom, d, 0, 0, SRCCOPY); GdiFlush();
    HANDLE o = CreateFileW(path, GENERIC_WRITE, 0, 0, CREATE_ALWAYS, 0, 0);
    WriteFile(o, &f, sizeof f, &n, 0); WriteFile(o, &b.bmiHeader, sizeof b.bmiHeader, &n, 0); WriteFile(o, pixels, size, &n, 0); CloseHandle(o);
    qsort(pixels, size / 4, 4, compare);
    for (DWORD i = 1; i < size / 4 && colours < 1000; i++) colours += pixels[i] != pixels[i - 1];
    return colours;
}
