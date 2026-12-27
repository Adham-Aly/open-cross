/* A made-up game, or the library of one. _games.py compiles this file with other names, icons and needs each time.
 *
 * -DDATA=L"..."    the game ends with code 3 when this file is not there, seen from its own folder
 * -DSTARTS=L"..."  it only starts this program, seen from its own folder, and waits for it
 * -DARGUMENTS=L"." it ends with code 5 when it is started with other arguments
 * -DNEEDS_ENGINE   it calls the library that is linked with it
 * -DAS_ENGINE      this is that library
 * -DWRAPPED        it has the section that Steam adds, with nothing in it
 *
 * Otherwise it shows a window, behind what the tester is doing, for two seconds.
 */
#include <windows.h>
#include <stdio.h>

#ifdef AS_ENGINE
__declspec(dllexport) int engine_number(void) { return 7; }
#else

#ifdef WRAPPED
__attribute__((section(".bind"), used)) static const int nothing = 1;
#endif

__declspec(dllimport) int engine_number(void);

static void say(const wchar_t *text)
{
    DWORD written;
    char line[2048];
    int size = WideCharToMultiByte(CP_UTF8, 0, text, -1, line, sizeof line - 2, NULL, NULL) - 1;
    lstrcpyA(line + size, "\r\n");
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), line, (DWORD)size + 2, &written, NULL);
}

#if defined(DATA) || defined(STARTS)
static const wchar_t *beside(const wchar_t *name)
{
    static wchar_t path[2048];
    GetModuleFileNameW(NULL, path, 1024);
    lstrcpyW(wcsrchr(path, L'\\') + 1, name);
    return path;
}
#endif

int WINAPI wWinMain(HINSTANCE self, HINSTANCE before, PWSTR line, int show)
{
    (void)self, (void)before, (void)line, (void)show;
#ifdef STARTS
    /* What the other one says has to reach the log as well. */
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    STARTUPINFOW how = { .cb = sizeof how, .dwFlags = STARTF_USESTDHANDLES, .hStdOutput = out, .hStdError = out };
    PROCESS_INFORMATION child;
    SetHandleInformation(out, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
    if (!CreateProcessW(beside(STARTS), NULL, NULL, NULL, TRUE, 0, NULL, NULL, &how, &child)) {
        say(L"game: cannot start " STARTS);
        return 2;
    }
    WaitForSingleObject(child.hProcess, INFINITE);
    return 0;
#else
#ifdef DATA
    if (GetFileAttributesW(beside(DATA)) == INVALID_FILE_ATTRIBUTES) {
        say(L"game: missing " DATA);
        return 3;
    }
#endif
#ifdef ARGUMENTS
    if (lstrcmpW(line, ARGUMENTS)) {
        say(L"game: not started with " ARGUMENTS);
        return 5;
    }
#endif
#ifdef NEEDS_ENGINE
    if (engine_number() != 7) return 4;
#endif
    WNDCLASSW kind = { .lpfnWndProc = DefWindowProcW, .hInstance = self, .lpszClassName = L"Game",
                       .hbrBackground = (HBRUSH)(COLOR_WINDOW + 1) };
    RegisterClassW(&kind);
    HWND window = CreateWindowExW(0, L"Game", L"" TITLE, WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 320, 200,
                                  NULL, NULL, self, NULL);
    ShowWindow(window, SW_SHOWNOACTIVATE);
    say(L"game: has everything");
    SetTimer(window, 1, 2000, NULL);
    for (MSG message; GetMessageW(&message, NULL, 0, 0) > 0 && message.message != WM_TIMER;) DispatchMessageW(&message);
    return 0;
#endif
}
#endif
