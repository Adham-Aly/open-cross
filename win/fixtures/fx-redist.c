/* fx-redist: stands for Microsoft's installer of the Visual C++ runtime that games bring along.
 *
 * Its version details are those of the real one. It writes mfc140u.dll, ours, into the system folder of its architecture.
 * Usage: fx-redist.exe /quiet|/q [/norestart]     anything else ends with 1 and writes nothing: a real one would show a window
 */
#include "fx.h"

int wmain(int argc, wchar_t **argv)
{
    BOOL quiet = FALSE;
    for (int i = 1; i < argc; i++) quiet |= !_wcsicmp(argv[i], L"/quiet") || !_wcsicmp(argv[i], L"/q");
    if (!quiet) {
        say(L"fx-redist: was not told to be quiet");
        return 1;
    }
    HRSRC found = FindResourceW(NULL, L"PAYLOAD", (const wchar_t *)RT_RCDATA);
    const void *bytes = LockResource(LoadResource(NULL, found));
    wchar_t folder[MAX_PATH];
    GetSystemDirectoryW(folder, ARRAYSIZE(folder));
    HANDLE file = CreateFileW(path_of(L"%ls\\mfc140u.dll", folder), GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD size = SizeofResource(NULL, found), written = 0;
    if (file == INVALID_HANDLE_VALUE || !WriteFile(file, bytes, size, &written, NULL) || written != size) {
        say(L"fx-redist: mfc140u.dll could not be written (%lu)", GetLastError());
        return ERROR_INSTALL_FAILURE;
    }
    CloseHandle(file);
    say(L"fx-redist: mfc140u.dll installed");
    return 0;
}
