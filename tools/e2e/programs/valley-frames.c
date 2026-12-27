/* Starts Valley's renderer, measures how often it draws, for every graphics interface in the same way, and ends it.
 *
 *   valley-frames <seconds> <width> <height> <Valley.exe> <argument>...
 *
 * Prints for each second, from the moment its window is there, the frames drawn and the longest wait for one of them in
 * milliseconds, as "120:9". At the end it presses F12 in Valley's window, with which Valley saves a picture of itself.
 *
 * Valley calls PeekMessage and GetFocus once per frame, through the import table of its engine library. This program puts
 * a counter in front of the first. The second it answers itself: Valley draws only while it has the keyboard, and a test
 * must leave the keyboard with whatever the user of this Mac is doing. So Valley is only told so. No window is brought
 * forward.
 *
 * An ordinary window never gets larger than the screen. So that Valley draws the size asked for on every Mac, its window
 * becomes a pop-up window first; it then reaches beyond the screen.
 *
 * Has to be a 32-bit program, like Valley. Ends with 0, or with 1 when something was not there.
 */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <tlhelp32.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

#define PATIENCE 40000
#define PAUSE 100
#define LOOK 4 /* milliseconds: fine enough to see a wait that a person would notice */
#define SAVING 15000 /* a slow run draws one frame in several seconds */

static HANDLE valley;

static BOOL get(DWORD from, void *into, SIZE_T size)
{
    return ReadProcessMemory(valley, (void *)from, into, size, NULL);
}

static DWORD library(DWORD process)
{
    MODULEENTRY32W module = {.dwSize = sizeof(module)};
    HANDLE list = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, process);
    DWORD base = 0;
    for (BOOL more = Module32FirstW(list, &module); more && !base; more = Module32NextW(list, &module))
        if (!wcsicmp(module.szModule, L"Unigine_x86.dll")) base = (DWORD)module.modBaseAddr;
    CloseHandle(list);
    return base;
}

/* The place in the import table that holds the address of a function. */
static DWORD import(DWORD base, const char *function)
{
    IMAGE_DOS_HEADER dos;
    IMAGE_NT_HEADERS32 nt;
    IMAGE_IMPORT_DESCRIPTOR from;
    DWORD at, name;
    char text[64];

    if (!get(base, &dos, sizeof(dos)) || !get(base + dos.e_lfanew, &nt, sizeof(nt))) return 0;
    at = base + nt.OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT].VirtualAddress;
    for (; get(at, &from, sizeof(from)) && from.Name; at += sizeof(from))
        for (DWORD i = 0; get(base + from.OriginalFirstThunk + i, &name, 4) && name; i += 4)
            if (!(name & IMAGE_ORDINAL_FLAG32) && get(base + name + 2, text, sizeof(text)) && !strcmp(text, function))
                return base + from.FirstThunk + i;
    return 0;
}

/* Leads the calls to a function into some code of ours that follows four bytes for a counter. Returns their address. */
static DWORD lead_into(DWORD place, BYTE *code, DWORD size)
{
    DWORD function, protection, own = (DWORD)VirtualAllocEx(valley, NULL, size, MEM_COMMIT, PAGE_EXECUTE_READWRITE);
    DWORD start = own + 4;

    if (!own || !get(place, &function, 4)) return 0;
    if (code[4] == 0xff) { /* inc [counter]; jmp function */
        DWORD distance = function - (own + size);
        memcpy(code + 6, &own, 4);
        memcpy(code + 11, &distance, 4);
    }
    if (!WriteProcessMemory(valley, (void *)own, code, size, NULL)
        || !VirtualProtectEx(valley, (void *)place, 4, PAGE_READWRITE, &protection)
        || !WriteProcessMemory(valley, (void *)place, &start, 4, NULL)) return 0;
    return own;
}

/* Without quotes and backslashes at the end of a word this is all that a command line needs. */
static HANDLE start(int count, wchar_t **words, DWORD *process)
{
    static wchar_t line[32768];
    STARTUPINFOW how = {.cb = sizeof(how)};
    PROCESS_INFORMATION started;

    for (int i = 0; i < count; i++) {
        size_t used = wcslen(line);
        swprintf(line + used, sizeof(line) / sizeof(*line) - used, L"\"%ls\" ", words[i]);
    }
    if (!CreateProcessW(words[0], line, NULL, NULL, FALSE, 0, NULL, NULL, &how, &started)) return NULL;
    CloseHandle(started.hThread);
    *process = started.dwProcessId;
    return started.hProcess;
}

static BOOL resize(HWND window, int width, int height)
{
    RECT size = {0, 0, width, height};
    LONG style = (GetWindowLongW(window, GWL_STYLE) & ~(WS_THICKFRAME | WS_MAXIMIZEBOX)) | WS_POPUP;

    SetWindowLongW(window, GWL_STYLE, style);
    if (!AdjustWindowRect(&size, style, FALSE)
        || !SetWindowPos(window, NULL, 0, 0, size.right - size.left, size.bottom - size.top,
                         SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED)
        || !GetClientRect(window, &size)) return FALSE;
    if (size.right == width && size.bottom == height) return TRUE;
    printf("The window became %ldx%ld.\n", size.right, size.bottom);
    return FALSE;
}

static BOOL measure(DWORD process, DWORD seconds, int width, int height)
{
    HWND window;
    DWORD base, peek, focus, counter, before = 0, now = 0, drawn, begun = GetTickCount();
    BYTE counting[15] = {0, 0, 0, 0, 0xff, 0x05, 0, 0, 0, 0, 0xe9};
    BYTE focused[10] = {0, 0, 0, 0, 0xb8, 0, 0, 0, 0, 0xc3}; /* mov eax, window; ret */

    while (!(window = FindWindowW(L"AppWindow", NULL)) || !IsWindowVisible(window)) {
        if (GetTickCount() - begun > PATIENCE) return FALSE;
        Sleep(PAUSE);
    }
    base = library(process);
    peek = base ? import(base, "PeekMessageA") : 0;
    focus = base ? import(base, "GetFocus") : 0;
    memcpy(focused + 5, &window, 4);
    if (!peek || !focus || !lead_into(focus, focused, sizeof(focused))) return FALSE;
    if (!(counter = lead_into(peek, counting, sizeof(counting)))) return FALSE;
    PostMessageW(window, WM_SETFOCUS, 0, 0);
    while (!now) { /* before it draws it takes no notice of its new size */
        if (GetTickCount() - begun > PATIENCE || !get(counter, &now, 4)) return FALSE;
        Sleep(PAUSE);
    }
    before = now;
    if (!resize(window, width, height)) return FALSE;
    begun = drawn = GetTickCount();
    for (DWORD second = 1; second <= seconds; second++) {
        DWORD longest = 0, time;
        do {
            DWORD last = now;
            Sleep(LOOK);
            if (!get(counter, &now, 4)) return FALSE;
            time = GetTickCount();
            if (time - drawn > longest) longest = time - drawn;
            if (now != last) drawn = time;
        } while (time - begun < second * 1000);
        printf("%lu:%lu ", now - before, longest);
        before = now;
    }
    puts("");
    PostMessageW(window, WM_KEYDOWN, VK_F12, 0x00580001);
    PostMessageW(window, WM_KEYUP, VK_F12, 0xc0580001);
    Sleep(SAVING);
    return TRUE;
}

int wmain(int count, wchar_t **words)
{
    DWORD process;
    BOOL done;

    if (count < 5) return 2;
    if (!(valley = start(count - 4, words + 4, &process))) return 1;
    done = measure(process, wcstoul(words[1], NULL, 10), _wtoi(words[2]), _wtoi(words[3]));
    TerminateProcess(valley, 0);
    return done ? 0 : 1;
}
