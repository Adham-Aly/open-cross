/* A plain window for the graphics programs. It does not ask for the keyboard focus. */
#ifndef FX_WINDOW_H
#define FX_WINDOW_H

#include "fx.h"

#define FRAMES 60

static HWND open_window(const wchar_t *title)
{
    HMODULE self = GetModuleHandleW(NULL);
    WNDCLASSW class = {
        .lpfnWndProc = DefWindowProcW, .hInstance = self, .lpszClassName = L"FxGraphics",
        .hIcon = LoadIconW(self, MAKEINTRESOURCEW(1)), .hCursor = LoadCursorW(NULL, IDC_ARROW),
    };
    RegisterClassW(&class);
    HWND window = CreateWindowW(class.lpszClassName, title, WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 640, 480,
                                NULL, NULL, self, NULL);
    ShowWindow(window, SW_SHOWNOACTIVATE);
    return window;
}

static void handle_messages(void)
{
    MSG message;
    while (PeekMessageW(&message, NULL, 0, 0, PM_REMOVE)) DispatchMessageW(&message);
}

#endif
