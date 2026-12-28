/* fx-crash: prints "fx-crash: writing to address 0x10" and does that, which ends it with exception 0xC0000005.
 *
 * Usage: fx-crash.exe [ms [text]]      waits that long first, and says the text in a message box
 *
 * The box is gone at once, as with games that give up: they want to end already, and Windows closes a box then.
 */
#include "fx.h"

int wmain(int argc, wchar_t **argv)
{
    if (argc > 1) Sleep(number(argv[1]));
    if (argc > 2) {
        PostQuitMessage(0);
        MessageBoxW(NULL, argv[2], L"Fx Crash", MB_ICONERROR);
    }
    say(L"fx-crash: writing to address 0x10");
    *(volatile int *)0x10 = 1;
    return 0;
}
