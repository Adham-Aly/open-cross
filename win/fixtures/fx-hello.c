/* fx-hello: the smallest normal program. Shows a window with its architecture, writes a file, opens a file.
 * The window opens behind what the tester is doing.
 *
 * Usage: fx-hello.exe [file] [--close-after <ms>]
 *   file            its path and first 200 characters (UTF-8) are shown and its size is printed
 *   --close-after   closes the window by itself
 *
 * Writes Documents\fx-hello.txt: "arch=x64", then "file=<path>" when a file was given.
 * Prints: "fx-hello: arch x64", "fx-hello: wrote <path>", "fx-hello: opened <path> (12 bytes)" or
 * "fx-hello: cannot open <path> (error 2)", "fx-hello: window", "fx-hello: closed".
 */
#include "fx.h"
#include <shlobj.h>

static wchar_t details[FX_PATH * 2];

static LRESULT CALLBACK window_proc(HWND window, UINT message, WPARAM wparam, LPARAM lparam)
{
    switch (message) {
    case WM_PAINT: {
        PAINTSTRUCT paint;
        RECT area;
        HDC dc = BeginPaint(window, &paint);
        int dpi = GetDeviceCaps(dc, LOGPIXELSY), margin = MulDiv(24, dpi, 96);
        HFONT big = CreateFontW(-MulDiv(26, dpi, 72), 0, 0, 0, FW_SEMIBOLD, 0, 0, 0, DEFAULT_CHARSET, 0, 0, 0, 0, L"Tahoma");
        HFONT small = CreateFontW(-MulDiv(10, dpi, 72), 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, 0, 0, L"Tahoma");
        GetClientRect(window, &area);
        InflateRect(&area, -margin, -margin);
        SetTextColor(dc, RGB(30, 30, 34));
        SetBkMode(dc, TRANSPARENT);
        HGDIOBJ before = SelectObject(dc, big);
        area.top += DrawTextW(dc, L"Fx Hello (" FX_ARCH L")", -1, &area, DT_NOPREFIX) + margin / 2;
        SelectObject(dc, small);
        DrawTextW(dc, details, -1, &area, DT_NOPREFIX | DT_WORDBREAK | DT_EDITCONTROL);
        SelectObject(dc, before);
        DeleteObject(big);
        DeleteObject(small);
        EndPaint(window, &paint);
        return 0;
    }
    case WM_TIMER:
        DestroyWindow(window);
        return 0;
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    default:
        return DefWindowProcW(window, message, wparam, lparam);
    }
}

static void open_file(const wchar_t *path)
{
    char bytes[200];
    DWORD got = 0;
    LARGE_INTEGER size = { 0 };
    HANDLE file = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    if (file == INVALID_HANDLE_VALUE) {
        DWORD error = GetLastError();
        say(L"fx-hello: cannot open %ls (error %lu)", path, error);
        _snwprintf(details, ARRAYSIZE(details) - 1, L"Cannot open %ls\nError %lu", path, error);
        return;
    }
    GetFileSizeEx(file, &size);
    ReadFile(file, bytes, sizeof bytes, &got, NULL);
    CloseHandle(file);
    say(L"fx-hello: opened %ls (%lld bytes)", path, size.QuadPart);
    int used = _snwprintf(details, FX_PATH, L"%ls\n\n", path);
    if (used < 0) used = FX_PATH;
    used += MultiByteToWideChar(CP_UTF8, 0, bytes, (int)got, details + used, FX_PATH - 1);
    details[used] = 0;
}

static void write_note(const wchar_t *opened)
{
    wchar_t *documents = NULL, *path;
    char bytes[FX_PATH * 4];
    DWORD written;
    SHGetKnownFolderPath(&FOLDERID_Documents, 0, NULL, &documents);
    path = path_of(L"%ls\\fx-hello.txt", documents ? documents : L"C:");
    CoTaskMemFree(documents);
    const wchar_t *text = opened ? path_of(L"arch=" FX_ARCH L"\r\nfile=%ls\r\n", opened) : L"arch=" FX_ARCH L"\r\n";
    int size = WideCharToMultiByte(CP_UTF8, 0, text, -1, bytes, sizeof bytes, NULL, NULL) - 1;
    HANDLE file = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    BOOL done = file != INVALID_HANDLE_VALUE && size > 0 && WriteFile(file, bytes, (DWORD)size, &written, NULL);
    if (done) say(L"fx-hello: wrote %ls", path);
    else say(L"fx-hello: cannot write %ls (error %lu)", path, GetLastError());
    if (file != INVALID_HANDLE_VALUE) CloseHandle(file);
}

int wmain(int argc, wchar_t **argv)
{
    const wchar_t *opened = NULL;
    DWORD close_after = 0;

    for (int i = 1; i < argc; i++) {
        if (!wcscmp(argv[i], L"--close-after")) close_after = number(argv[++i]); /* the list ends with NULL */
        else opened = argv[i];
    }

    say(L"fx-hello: arch " FX_ARCH);
    wcscpy(details, L"This program runs. It wrote fx-hello.txt into Documents.");
    write_note(opened);
    if (opened) open_file(opened);

    HMODULE self = GetModuleHandleW(NULL);
    WNDCLASSEXW class = {
        .cbSize = sizeof class, .lpfnWndProc = window_proc, .hInstance = self, .lpszClassName = L"FxHello",
        .hIcon = LoadIconW(self, MAKEINTRESOURCEW(1)), .hCursor = LoadCursorW(NULL, IDC_ARROW),
        .hbrBackground = GetStockObject(WHITE_BRUSH),
        .hIconSm = LoadImageW(self, MAKEINTRESOURCEW(1), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), 0),
    };
    RegisterClassExW(&class);
    HDC screen = GetDC(NULL);
    int dpi = GetDeviceCaps(screen, LOGPIXELSY);
    ReleaseDC(NULL, screen);
    HWND window = CreateWindowExW(0, class.lpszClassName, L"Fx Hello (" FX_ARCH L")", WS_OVERLAPPEDWINDOW,
                                  CW_USEDEFAULT, CW_USEDEFAULT, MulDiv(480, dpi, 96), MulDiv(260, dpi, 96), NULL, NULL, self, NULL);
    if (!window) {
        say(L"fx-hello: no window (error %lu)", GetLastError());
        return 1;
    }
    ShowWindow(window, SW_SHOWNOACTIVATE);
    UpdateWindow(window);
    say(L"fx-hello: window");
    if (close_after) SetTimer(window, 1, close_after, NULL);

    MSG message;
    while (GetMessageW(&message, NULL, 0, 0) > 0) {
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    say(L"fx-hello: closed");
    return 0;
}
