/* Window sizes and scaling as a program sees them. Build with -DAWARE for a program that says it handles scaling. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include "picture.h"
static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_PAINT) {
        PAINTSTRUCT p; HDC d = BeginPaint(h, &p); RECT r; GetClientRect(h, &r);
        /* one-pixel stripes: sharp only when program pixels are screen pixels */
        for (int x = 0; x < r.right; x += 2) { RECT s = {x, 0, x + 1, 40}; FillRect(d, &s, GetStockObject(BLACK_BRUSH)); }
        SetBkMode(d, TRANSPARENT); SelectObject(d, GetStockObject(DEFAULT_GUI_FONT));
        TextOutW(d, 10, 60, L"The quick brown fox jumps over the lazy dog", 43); EndPaint(h, &p); return 0;
    }
    if (m == WM_DESTROY) PostQuitMessage(0);
    if (m == WM_TIMER) { RECT r; GetWindowRect(h, &r); printf("after 2 s: window %ldx%ld at %ld,%ld\n", r.right - r.left, r.bottom - r.top, r.left, r.top); save_picture(h, L"C:\\t\\dpi.bmp"); DestroyWindow(h); }
    return DefWindowProcW(h, m, w, l);
}
int main(void)
{
#ifdef AWARE
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
#endif
    HDC d = GetDC(0);
    printf("system dpi %u, LOGPIXELSX %d, screen %dx%d, physical %dx%d, awareness %d\n", GetDpiForSystem(), GetDeviceCaps(d, LOGPIXELSX),
           GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), GetDeviceCaps(d, DESKTOPHORZRES), GetDeviceCaps(d, DESKTOPVERTRES),
           GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()));
    printf("caption %d, menu %d, icon %d\n", GetSystemMetrics(SM_CYCAPTION), GetSystemMetrics(SM_CYMENU), GetSystemMetrics(SM_CXICON));
    WNDCLASSW c = {.lpfnWndProc = proc, .lpszClassName = L"ocdpi", .hbrBackground = GetStockObject(WHITE_BRUSH), .hCursor = LoadCursorW(0, (void *)IDC_ARROW)};
    RegisterClassW(&c);
    HWND h = CreateWindowW(L"ocdpi", L"OC dpi", WS_OVERLAPPEDWINDOW, 80, 80, 500, 300, 0, 0, 0, 0);
    CreateWindowW(L"BUTTON", L"A button", WS_CHILD | WS_VISIBLE, 10, 100, 120, 30, h, 0, 0, 0);
    ShowWindow(h, SW_SHOWNOACTIVATE); UpdateWindow(h);
    RECT r, k; GetWindowRect(h, &r); GetClientRect(h, &k);
    printf("asked 500x300, window %ldx%ld, client %ldx%ld, window dpi %u\n", r.right - r.left, r.bottom - r.top, k.right, k.bottom, GetDpiForWindow(h));
    fflush(stdout); SetTimer(h, 1, 2000, 0);
    MSG m; while (GetMessageW(&m, 0, 0, 0) > 0) { TranslateMessage(&m); DispatchMessageW(&m); }
    return 0;
}
