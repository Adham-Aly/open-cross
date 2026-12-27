/* fx-needs-mfc: imports from mfc140u.dll, which the engine does not have. fx-redist brings it.
 *
 * Without it Windows refuses to start it (0xC0000135). With it, it prints "fx-needs-mfc: <what the DLL says>" and shows a
 * window until somebody closes it.
 */
#include "fx-window.h"

__declspec(dllimport) const wchar_t *fx_brought(void);

int wmain(void)
{
    HWND window = open_window(L"Fx Needs MFC");
    say(L"fx-needs-mfc: %ls", fx_brought());
    while (IsWindow(window)) {
        handle_messages();
        Sleep(10);
    }
    return 0;
}
