/* fx-slow-start: a healthy game that needs long before it shows anything.
 *
 * Usage: fx-slow-start.exe <seconds> [<seconds>]
 * Works that long without a window, then as long as the second number says with a window that is still empty, and then draws
 * until somebody closes the window. Prints "fx-slow-start: ready" when it begins to draw.
 */
#include "fx-graphics.h"

static void work(DWORD seconds)
{
    static volatile unsigned long long sum;
    for (ULONGLONG end = GetTickCount64() + seconds * 1000ULL; GetTickCount64() < end;) {
        for (int i = 0; i < 1000000; i++) sum = sum * 31 + (unsigned)i;
        handle_messages();
    }
}

int wmain(int argc, wchar_t **argv)
{
    work(number(argc > 1 ? argv[1] : L"30"));
    HWND window = open_window(L"Fx Slow Start");
    if (argc > 2) work(number(argv[2]));
    say(L"fx-slow-start: ready");
    return draw(window);
}
