/* fx-missing-dll: needs a DLL that does not exist, so Windows refuses to start it (0xC0000135).
 *
 * The Makefile lets it import from fx-absent.dll, which nothing can supply. Scenarios build it with the names of real DLLs.
 * If the DLL is there, it prints "fx-missing-dll: the DLL is there" and ends with code 0.
 */
#include "fx.h"

__declspec(dllimport) void absent(void);

/* Volatile, because the compiler would otherwise see that the address is never null and drop the import. */
static void (*volatile keep)(void);

int wmain(void)
{
    /* Nothing is known about the function, so it is not called. */
    keep = absent;
    if (keep) say(L"fx-missing-dll: the DLL is there");
    return 0;
}
