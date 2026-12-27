/* fx-delay-dll: shows a window, then calls into a DLL that is only looked for at that moment, and does not exist.
 *
 * Without fx-absent.dll it ends with exception 0xC06D007E, like every program that Microsoft's compiler made this way.
 * With it, it prints "fx-delay-dll: <what the DLL says>" and ends with code 0.
 * Usage: fx-delay-dll.exe [ms]     how long the window is there first; 0 shows none, 200 is usual
 */
#include "fx-window.h"

__declspec(dllimport) const wchar_t *absent(void);

int wmain(int argc, wchar_t **argv)
{
    DWORD wait = argc > 1 ? number(argv[1]) : 200;
    if (wait) open_window(L"Fx Delay DLL");
    for (DWORD i = 0; i < wait; i += 10) {
        handle_messages();
        Sleep(10);
    }
    say(L"fx-delay-dll: calling fx-absent.dll");
    say(L"fx-delay-dll: %ls", absent());
    return 0;
}
