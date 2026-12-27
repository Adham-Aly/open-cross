/* fx-debug-crt: a development build. It imports from msvcp140d.dll, which only Visual Studio has, so Windows refuses to
 * start it (0xC0000135). With the DLL it prints "fx-debug-crt: the DLL is there" and ends with code 0.
 */
#include "fx.h"

__declspec(dllimport) void debug_only(void);

/* Volatile, because the compiler would otherwise see that the address is never null and drop the import. */
static void (*volatile keep)(void);

int wmain(void)
{
    keep = debug_only;
    if (keep) say(L"fx-debug-crt: the DLL is there");
    return 0;
}
