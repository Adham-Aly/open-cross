/* fx-crash: prints "fx-crash: writing to address 0x10" and does that, which ends it with exception 0xC0000005.
 *
 * Usage: fx-crash.exe [ms]      waits that long first
 */
#include "fx.h"

int wmain(int argc, wchar_t **argv)
{
    if (argc > 1) Sleep(number(argv[1]));
    say(L"fx-crash: writing to address 0x10");
    *(volatile int *)0x10 = 1;
    return 0;
}
