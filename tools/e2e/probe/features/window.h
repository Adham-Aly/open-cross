/* A small window that does not ask to be active, for programs that draw in it. */
#include <windows.h>
#include <stdio.h>
#define TRY(what, call) do { HRESULT hr_ = (call); if (FAILED(hr_)) { printf("%s failed %08lx\n", what, hr_); return 1; } } while (0)
static const int bits = (int)sizeof(void *) * 8;
static int FRAMES = 60, width = 240, height = 160;
static enum { WINDOW, BORDERLESS, EXCLUSIVE } mode; /* the last two take the front */
static DWORD began;
static inline HWND make_window(void)
{
    WNDCLASSW c = {.lpfnWndProc = DefWindowProcW, .lpszClassName = L"ocpresent", .hCursor = LoadCursorW(0, (void *)IDC_ARROW)};
    RegisterClassW(&c);
    if (mode) {
        FRAMES = 150; width = GetSystemMetrics(SM_CXSCREEN); height = GetSystemMetrics(SM_CYSCREEN); began = GetTickCount();
        return CreateWindowExW(0, L"ocpresent", L"OC present", WS_POPUP | WS_VISIBLE, 0, 0, width, height, 0, 0, 0, 0);
    }
    HWND h = CreateWindowExW(WS_EX_NOACTIVATE, L"ocpresent", L"OC present", WS_OVERLAPPEDWINDOW, 40, 40, 260, 200, 0, 0, 0, 0);
    ShowWindow(h, SW_SHOWNOACTIVATE);
    began = GetTickCount();
    return h;
}
static inline void pump(void) { MSG m; while (PeekMessageW(&m, 0, 0, 0, PM_REMOVE)) DispatchMessageW(&m); }
/* The colour drawn is red 51, green 255, blue 0. */
static inline int verdict(const char *api, int presented, int r, int g, int b)
{
    int right = presented == FRAMES && abs(r - 51) < 3 && g > 252 && b < 3;
    printf("%s %d-bit: presented %d/%d in %lu ms, back buffer %d,%d,%d %s\n", api, bits, presented, FRAMES, GetTickCount() - began, r, g, b, right ? "right" : "WRONG");
    return right ? 0 : 2;
}
