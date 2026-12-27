/* What a program sees, and what the engine writes, when a library cannot be loaded.
 *   -DIMPORTS   the program itself needs function `probe` from the library it is linked with
 *   otherwise   loads each library named on the command line */
#include <windows.h>
#include <stdio.h>
#ifdef IMPORTS
__declspec(dllimport) int probe(void);
int main(void) { printf("started, probe=%d\n", probe()); return 0; }
#else
int main(int c, char **v)
{
    for (int i = 1; i < c; i++) {
        SetLastError(0);
        HMODULE m = LoadLibraryA(v[i]); DWORD e = GetLastError(); char path[MAX_PATH] = "";
        if (m) GetModuleFileNameA(m, path, sizeof path);
        printf("LoadLibrary %s -> %s error %lu %s\n", v[i], m ? "ok" : "failed", m ? 0 : e, path); fflush(stdout);
    }
    return 0;
}
#endif
