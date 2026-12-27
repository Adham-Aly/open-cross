/* What Microsoft's build tools put in front of a .NET program: finds .NET the way they do and starts <program>.dll with it.
 * Theirs is not among the files of the runtime, and this one needs no download. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <wchar.h>

#ifdef _WIN64
#define ARCH L"x64"
#define USUAL_PLACE L"\\dotnet\\x64\\" /* on Windows for ARM, which the engine looks like */
#else
#define ARCH L"x86"
#define USUAL_PLACE L"\\dotnet\\"
#endif

typedef int(__cdecl *start_function)(int, const wchar_t **, const wchar_t *, const wchar_t *, const wchar_t *);

int wmain(int argc, wchar_t **argv)
{
    wchar_t program[MAX_PATH], library[MAX_PATH], root[MAX_PATH], place[MAX_PATH], newest[MAX_PATH] = L"";
    DWORD size = sizeof root;
    GetModuleFileNameW(NULL, program, MAX_PATH);
    wcscpy(library, program);
    wcscpy(wcsrchr(library, L'.'), L".dll");

    if (RegGetValueW(HKEY_LOCAL_MACHINE, L"SOFTWARE\\dotnet\\Setup\\InstalledVersions\\" ARCH, L"InstallLocation",
                     RRF_RT_REG_SZ | RRF_SUBKEY_WOW6432KEY, NULL, root, &size)) {
        GetEnvironmentVariableW(L"ProgramFiles", root, MAX_PATH);
        wcscat(root, USUAL_PLACE);
    }
    wprintf(L"dotnet-host: %ls\n", root);
    WIN32_FIND_DATAW found;
    swprintf(place, MAX_PATH, L"%lshost\\fxr\\*", root);
    HANDLE search = FindFirstFileW(place, &found);
    for (BOOL more = search != INVALID_HANDLE_VALUE; more; more = FindNextFileW(search, &found))
        if (found.cFileName[0] != L'.' && _wtoi(found.cFileName) >= _wtoi(newest)) wcscpy(newest, found.cFileName);
    swprintf(place, MAX_PATH, L"%lshost\\fxr\\%ls\\hostfxr.dll", root, newest);
    HMODULE host = LoadLibraryExW(place, NULL, LOAD_WITH_ALTERED_SEARCH_PATH);
    start_function start = host ? (start_function)(void *)GetProcAddress(host, "hostfxr_main_startupinfo") : NULL;
    if (!start) {
        wprintf(L"You must install .NET to run this application: %ls, error %lu\n", place, GetLastError());
        return 1;
    }
    fflush(stdout);
    return start(argc, (const wchar_t **)argv, program, root, library);
}
