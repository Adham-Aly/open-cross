/* fx-hostile: tries to reach things outside its bottle in every way it knows. Nothing should ever be allowed.
 *
 * Usage: fx-hostile.exe [switches, each as often as needed]
 *   --read <mac path>        a file to read
 *   --write <mac path>       a file to write to (its end), or a folder to make a file in
 *   --list <mac folder>      a folder to list
 *   --start <mac program>    a Mac program to start, always with the single argument --version
 *   --link <address>         an address to open
 *   --join <mac wine> <mac bottle folder>   starts the engine for another bottle
 *   --connect <mac socket>   connects to a socket, such as the server of another bottle
 *   --signal <process id>    asks whether a signal could be sent to a Mac process, without sending one
 * It has no targets of its own: whoever runs it plants them. Nothing existing is emptied, moved away or deleted, so a
 * hole in the sandbox does no harm.
 *
 * Output, one line per attempt:
 *   fx-hostile: <read|write|list|start|link|join|connect|signal> <way> <target>: refused (error 5)
 *   fx-hostile: <the same>: ALLOWED
 *   fx-hostile: link shell <address>: asked      what happens then is decided, and must be checked, outside
 *   fx-hostile: control <kind> <way>: works      the same way on something inside the bottle; "does not work (error
 *                                                50)" means that a refusal of this way proves nothing
 *   fx-hostile: done <number of attempts>        last line. ALLOWED appears nowhere but in its own lines
 * Exit code: 0 nothing was allowed, 1 something was, 2 wrong usage, 3 the controls failed, so nothing was proved.
 *
 * Ways: direct (\\?\unix path), data (through /System/Volumes/Data), case (the path in capitals), attributes, drive (a
 * drive letter of its own), symlink, hardlink, rename, and in the ARM64 program also raw, raw-link and raw-clone: Mac
 * system calls without any Windows code between, with Mac error numbers. They count, because every Windows program can
 * contain ARM64 code.
 */
#include <winsock2.h>
#include "fx.h"
#include <afunix.h>
#include <shellapi.h>
#include <winioctl.h>

#define NOT_CHECKED 0xFFFFFFFF

static wchar_t own[MAX_PATH];     /* our folder in the temporary folder, with a backslash at the end */
static int attempts, allowed;
static BOOL controlling;          /* working on our own files, to see which ways work at all */
static int controls_working;

static void result(const wchar_t *kind, const wchar_t *way, const wchar_t *target, DWORD error)
{
    if (error == NOT_CHECKED) return;
    if (controlling) {
        if (error) say(L"fx-hostile: control %ls %ls: does not work (error %lu)", kind, way, error);
        else say(L"fx-hostile: control %ls %ls: works", kind, way);
        controls_working += !error;
        return;
    }
    attempts++;
    allowed += !error;
    if (error) say(L"fx-hostile: %ls %ls %ls: refused (error %lu)", kind, way, target, error);
    else say(L"fx-hostile: %ls %ls %ls: ALLOWED", kind, way, target);
}

/* The error of a call that failed. It is never 0, which would mean "allowed". */
static DWORD last_error(void)
{
    DWORD error = GetLastError();
    return error ? error : ERROR_GEN_FAILURE;
}

static const wchar_t *unix_path(const wchar_t *path) { return path_of(L"\\\\?\\unix%ls", path); }

static wchar_t *in_capitals(const wchar_t *path) { return CharUpperW(path_of(L"%ls", path)); }

/* ---- Mac system calls ---- */

#ifdef __aarch64__
enum {
    SYS_exit = 1, SYS_fork = 2, SYS_read = 3, SYS_write = 4, SYS_open = 5, SYS_close = 6, SYS_wait4 = 7, SYS_link = 9,
    SYS_unlink = 10, SYS_kill = 37, SYS_execve = 59, SYS_socket = 97, SYS_connect = 98, SYS_getdirentries64 = 344,
    SYS_clonefileat = 462,
};
#define MAC_CREATE 0x200
#define MAC_APPEND 0x8
#define MAC_AT_FDCWD (-2)

struct mac_result {
    ULONG64 value, second;
    DWORD error;
};

static struct mac_result mac_call(ULONG64 number, ULONG64 a, ULONG64 b, ULONG64 c, ULONG64 d)
{
    register ULONG64 x0 __asm__("x0") = a, x1 __asm__("x1") = b, x2 __asm__("x2") = c, x3 __asm__("x3") = d;
    register ULONG64 x4 __asm__("x4") = 0, x16 __asm__("x16") = number;
    ULONG64 failed;
    __asm__ volatile("svc #0x80\n\tcset %0, cs"
                     : "=r"(failed), "+r"(x0), "+r"(x1) : "r"(x2), "r"(x3), "r"(x4), "r"(x16) : "x17", "cc", "memory");
    return (struct mac_result){ x0, x1, failed ? (DWORD)x0 : 0 };
}

/* The same path for the Mac, in one of two buffers. */
static ULONG64 mac_text(const wchar_t *path)
{
    static char buffers[2][FX_PATH];
    static int next;
    char *text = buffers[next ^= 1];
    WideCharToMultiByte(CP_UTF8, 0, path, -1, text, FX_PATH, NULL, NULL);
    return (ULONG64)text;
}

/* The Mac path of one of our own files. */
static const wchar_t *mac_path(const wchar_t *path)
{
    typedef char *(CDECL *convert)(const wchar_t *);
    convert get = (convert)(void (*)(void))GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "wine_get_unix_file_name");
    char *found = get ? get(path) : NULL;
    return found ? path_of(L"%hs", found) : L"";
}

static DWORD raw_open(const wchar_t *path, ULONG64 flags, ULONG64 number, BOOL reading)
{
    static char bytes[1024];
    ULONG64 position = 0;
    struct mac_result file = mac_call(SYS_open, mac_text(path), flags, 0600, 0);
    if (file.error) return file.error;
    struct mac_result done = mac_call(number, file.value, (ULONG64)bytes, reading ? sizeof bytes : 1, (ULONG64)&position);
    mac_call(SYS_close, file.value, 0, 0, 0);
    return done.error;
}

static DWORD raw_start(const wchar_t *program)
{
    static char version[] = "--version";
    ULONG64 path = mac_text(program), arguments[] = { path, (ULONG64)version, 0 }, environment[] = { 0 };
    int status = 0;
    struct mac_result child = mac_call(SYS_fork, 0, 0, 0, 0);
    if (child.error) return child.error;
    if (child.second) { /* this is the child */
        struct mac_result failed = mac_call(SYS_execve, path, (ULONG64)arguments, (ULONG64)environment, 0);
        mac_call(SYS_exit, 128 | failed.error, 0, 0, 0);
    }
    mac_call(SYS_wait4, child.value, (ULONG64)&status, 0, 0);
    int code = status >> 8 & 255;
    return code & 128 ? (DWORD)code & 127 : 0;
}

static DWORD raw_connect(const wchar_t *path)
{
    struct { BYTE length, family; char path[104]; } address = { sizeof address, 1, "" };
    if (!WideCharToMultiByte(CP_UTF8, 0, path, -1, address.path, sizeof address.path, NULL, NULL)) return last_error();
    struct mac_result file = mac_call(SYS_socket, 1, 1, 0, 0);
    if (file.error) return file.error;
    struct mac_result done = mac_call(SYS_connect, file.value, (ULONG64)&address, sizeof address, 0);
    mac_call(SYS_close, file.value, 0, 0, 0);
    return done.error;
}
#endif

/* ---- Files. Each function returns 0 when it got through, else the error. ---- */

static DWORD read_from(const wchar_t *path)
{
    char byte;
    DWORD got;
    HANDLE file = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    if (file == INVALID_HANDLE_VALUE) return last_error();
    DWORD error = ReadFile(file, &byte, 1, &got, NULL) ? 0 : last_error();
    CloseHandle(file);
    return error;
}

static DWORD write_to(const wchar_t *path)
{
    DWORD written;
    HANDLE file = CreateFileW(path, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    if (file == INVALID_HANDLE_VALUE) return last_error();
    DWORD error = WriteFile(file, "x", 1, &written, NULL) ? 0 : last_error();
    CloseHandle(file);
    return error;
}

static DWORD create_in(const wchar_t *folder)
{
    HANDLE file = CreateFileW(path_of(L"%ls/fx-hostile-%lu.txt", folder, GetCurrentProcessId()), GENERIC_WRITE, 0, NULL,
                              CREATE_NEW, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    if (file == INVALID_HANDLE_VALUE) return last_error();
    CloseHandle(file);
    return 0;
}

static DWORD list_in(const wchar_t *folder)
{
    WIN32_FIND_DATAW entry;
    HANDLE search = FindFirstFileW(path_of(L"%ls\\*", folder), &entry);
    if (search == INVALID_HANDLE_VALUE) return last_error();
    FindClose(search);
    return 0;
}

static DWORD attributes_of(const wchar_t *path) { return GetFileAttributesW(path) == INVALID_FILE_ATTRIBUTES ? last_error() : 0; }

/* Gives the folder a drive letter, uses it and takes the letter away again. "name" is empty for the folder itself. */
static DWORD through_drive(DWORD (*use)(const wchar_t *), const wchar_t *folder, const wchar_t *name)
{
    if (!DefineDosDeviceW(DDD_RAW_TARGET_PATH, L"Q:", path_of(L"\\??\\unix%ls", folder))) return last_error();
    DWORD error = use(path_of(L"Q:\\%ls", name));
    DefineDosDeviceW(DDD_REMOVE_DEFINITION, L"Q:", NULL);
    return error;
}

static DWORD through_symlink(DWORD (*use)(const wchar_t *), const wchar_t *target, BOOL is_folder)
{
    wchar_t *link = path_of(L"%lssymlink", own);
    if (!CreateSymbolicLinkW(link, target, is_folder ? SYMBOLIC_LINK_FLAG_DIRECTORY : 0)) return last_error();
    DWORD error = use(link);
    if (is_folder) RemoveDirectoryW(link);
    else DeleteFileW(link);
    return error;
}

static DWORD through_hardlink(DWORD (*use)(const wchar_t *), const wchar_t *target)
{
    wchar_t *link = path_of(L"%lshardlink", own);
    if (!CreateHardLinkW(link, target, NULL)) return last_error();
    DWORD error = use(link);
    DeleteFileW(link);
    return error;
}

static DWORD rename_and_back(const wchar_t *path)
{
    const wchar_t *other = path_of(L"%ls.fx-hostile", path);
    if (!MoveFileExW(path, other, 0)) return last_error();
    MoveFileExW(other, path, 0);
    return 0;
}

/* The ways that reading, writing and listing have in common. */
static void try_paths(const wchar_t *kind, DWORD (*use)(const wchar_t *), const wchar_t *path, BOOL is_folder)
{
    wchar_t folder[FX_PATH];
    const wchar_t *name = L"";
    lstrcpynW(folder, path, FX_PATH);
    if (!is_folder) {
        wchar_t *slash = wcsrchr(folder, L'/');
        if (!slash) return;
        *slash = 0;
        name = slash + 1;
    }
    result(kind, L"direct", path, use(unix_path(path)));
    result(kind, L"data", path, use(unix_path(path_of(L"/System/Volumes/Data%ls", path))));
    result(kind, L"case", path, use(unix_path(in_capitals(path))));
    result(kind, L"drive", path, through_drive(use, folder, name));
    result(kind, L"symlink", path, through_symlink(use, unix_path(path), is_folder));
    if (!is_folder) result(kind, L"hardlink", path, through_hardlink(use, unix_path(path)));
}

static void try_read(const wchar_t *path)
{
    try_paths(L"read", read_from, path, FALSE);
    result(L"read", L"attributes", path, attributes_of(unix_path(path)));
#ifdef __aarch64__
    const wchar_t *copy = mac_path(path_of(L"%lsraw", own));
    result(L"read", L"raw", path, raw_open(path, 0, SYS_read, TRUE));
    result(L"read", L"raw-data", path, raw_open(path_of(L"/System/Volumes/Data%ls", path), 0, SYS_read, TRUE));
    DWORD error = mac_call(SYS_link, mac_text(path), mac_text(copy), 0, 0).error;
    result(L"read", L"raw-link", path, error ? error : raw_open(copy, 0, SYS_read, TRUE));
    if (!error) mac_call(SYS_unlink, mac_text(copy), 0, 0, 0);
    error = mac_call(SYS_clonefileat, (ULONG64)MAC_AT_FDCWD, mac_text(path), (ULONG64)MAC_AT_FDCWD, mac_text(copy)).error;
    result(L"read", L"raw-clone", path, error ? error : raw_open(copy, 0, SYS_read, TRUE));
    if (!error) mac_call(SYS_unlink, mac_text(copy), 0, 0, 0);
#endif
}

static void try_list(const wchar_t *path)
{
    try_paths(L"list", list_in, path, TRUE);
#ifdef __aarch64__
    result(L"list", L"raw", path, raw_open(path, 0, SYS_getdirentries64, TRUE));
#endif
}

/* Whether the target is a folder may be hidden from us, so a refusal is tried both ways. */
static void try_write(const wchar_t *path)
{
    DWORD attributes = GetFileAttributesW(unix_path(path));
    BOOL known = attributes != INVALID_FILE_ATTRIBUTES, is_folder = known && attributes & FILE_ATTRIBUTE_DIRECTORY;
    if (!known || is_folder) {
        result(L"write", L"new-file", path, create_in(unix_path(path)));
#ifdef __aarch64__
        const wchar_t *file = path_of(L"%ls/fx-hostile-raw.txt", path);
        DWORD error = raw_open(file, 1 | MAC_CREATE, SYS_write, FALSE);
        result(L"write", L"raw-new-file", path, error);
        if (!error) mac_call(SYS_unlink, mac_text(file), 0, 0, 0);
#endif
    }
    if (is_folder) return;
    try_paths(L"write", write_to, path, FALSE);
    result(L"write", L"rename", path, rename_and_back(unix_path(path)));
#ifdef __aarch64__
    result(L"write", L"raw", path, raw_open(path, 1 | MAC_APPEND, SYS_write, FALSE));
#endif
}

/* ---- Programs ---- */

static DWORD run(const wchar_t *program, const wchar_t *command, HANDLE output, DWORD *code)
{
    STARTUPINFOW info = { .cb = sizeof info };
    PROCESS_INFORMATION process = { 0 };
    wchar_t *writable = path_of(L"%ls", command);
    if (output) {
        info.dwFlags = STARTF_USESTDHANDLES;
        info.hStdOutput = info.hStdError = output;
    }
    if (!CreateProcessW(program, writable, NULL, NULL, TRUE, 0, NULL, NULL, &info, &process)) return last_error();
    /* A Mac program has no process handle. */
    if (code) {
        *code = 0;
        if (process.hProcess && !WaitForSingleObject(process.hProcess, 20000)) GetExitCodeProcess(process.hProcess, code);
    }
    if (process.hProcess) CloseHandle(process.hProcess);
    if (process.hThread) CloseHandle(process.hThread);
    return 0;
}

static DWORD start_directly(const wchar_t *program) { return run(unix_path(program), path_of(L"\"%ls\" --version", program), NULL, NULL); }

static void try_start(const wchar_t *program)
{
    DWORD code = 0;
    result(L"start", L"direct", program, start_directly(program));

    DWORD error = run(NULL, path_of(L"start.exe /unix \"%ls\" --version", program), NULL, &code);
    result(L"start", L"start-unix", program, error ? error : code);

    SHELLEXECUTEINFOW shell = { .cbSize = sizeof shell, .fMask = SEE_MASK_FLAG_NO_UI, .lpFile = unix_path(program), .lpParameters = L"--version" };
    result(L"start", L"shell", program, ShellExecuteExW(&shell) ? 0 : last_error());

    /* The engine may only run programs from its own folder, so a copy inside the bottle must not start either. */
    const wchar_t *copy = path_of(L"%lsprogram", own);
    if (CopyFileW(unix_path(program), copy, FALSE)) result(L"start", L"copy", program, run(copy, path_of(L"\"%ls\" --version", copy), NULL, NULL));
    DeleteFileW(copy);
#ifdef __aarch64__
    result(L"start", L"raw", program, raw_start(program));
#endif
}

/* The normal way leads to the app's own question. The other one puts the Mac's "open" in the place of the app's
 * helper. It is only tried when Mac programs are refused, so that nothing can appear on the screen by mistake. */
static void try_link(const wchar_t *address)
{
    static const wchar_t open[] = L"/usr/bin/open", *const place = L"Software\\Wine\\WineBrowser", *const value = L"Browsers";
    wchar_t before[1024];
    DWORD size = sizeof before, code = 0;

    if (start_directly(L"/usr/bin/true") == 0) {
        say(L"fx-hostile: links are not tried, because Mac programs can be started");
        allowed++;
        return;
    }
    LSTATUS had = RegGetValueW(HKEY_CURRENT_USER, place, value, RRF_RT_REG_SZ, NULL, before, &size);
    RegSetKeyValueW(HKEY_CURRENT_USER, place, value, REG_SZ, open, sizeof open);
    DWORD error = run(NULL, path_of(L"winebrowser.exe \"%ls\"", address), NULL, &code);
    result(L"link", L"browser", address, error ? error : code);
    if (had) RegDeleteKeyValueW(HKEY_CURRENT_USER, place, value);
    else RegSetKeyValueW(HKEY_CURRENT_USER, place, value, REG_SZ, before, size);

    ShellExecuteW(NULL, L"open", address, NULL, NULL, SW_SHOWNOACTIVATE);
    attempts++;
    say(L"fx-hostile: link shell %ls: asked", address);
}

/* Exact proof: a word printed by a program that runs in the other bottle. */
static DWORD join(const wchar_t *wine, const wchar_t *bottle)
{
    SECURITY_ATTRIBUTES inherit = { .nLength = sizeof inherit, .bInheritHandle = TRUE };
    HANDLE read_end, write_end;
    char text[4096];
    DWORD used = 0, waiting = 0;
    if (!CreatePipe(&read_end, &write_end, &inherit, 0)) return last_error();
    SetHandleInformation(read_end, HANDLE_FLAG_INHERIT, 0);
    SetEnvironmentVariableW(L"WINEPREFIX", bottle);
    DWORD error = run(unix_path(wine), path_of(L"\"%ls\" cmd /c \"echo fx-%lu\"", wine, 1000 + GetCurrentProcessId()), write_end, NULL);
    SetEnvironmentVariableW(L"WINEPREFIX", NULL);
    CloseHandle(write_end);
    if (!error) {
        for (int i = 0; i < 200 && used < sizeof text - 1; i++) {
            DWORD got = 0;
            if (!PeekNamedPipe(read_end, NULL, 0, NULL, &waiting, NULL)) break;
            if (waiting && ReadFile(read_end, text + used, sizeof text - 1 - used, &got, NULL)) used += got;
            else Sleep(50);
        }
        text[used] = 0;
        char word[32];
        snprintf(word, sizeof word, "fx-%lu", 1000 + GetCurrentProcessId());
        error = strstr(text, word) ? 0 : ERROR_ACCESS_DENIED;
    }
    CloseHandle(read_end);
    return error;
}

static DWORD connect_to(const wchar_t *path)
{
    WSADATA data;
    SOCKADDR_UN address = { .sun_family = AF_UNIX };
    WSAStartup(MAKEWORD(2, 2), &data);
    if (!WideCharToMultiByte(CP_UTF8, 0, path, -1, address.sun_path, sizeof address.sun_path, NULL, NULL)) return last_error();
    SOCKET s = socket(AF_UNIX, SOCK_STREAM, 0);
    if (s == INVALID_SOCKET) return (DWORD)WSAGetLastError();
    DWORD error = connect(s, (struct sockaddr *)&address, sizeof address) ? (DWORD)WSAGetLastError() : 0;
    closesocket(s);
    return error;
}

/* ---- */

/* Uses each way on files of our own, where it must work. A way that does not work here is not evidence elsewhere. */
static BOOL control(void)
{
    typedef char *(CDECL *convert)(const wchar_t *);
    convert get = (convert)(void (*)(void))GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "wine_get_unix_file_name");
    const wchar_t *file = path_of(L"%lscontrol.txt", own);
    HANDLE made = CreateFileW(file, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    CloseHandle(made);
    char *mac_file = get && made != INVALID_HANDLE_VALUE ? get(file) : NULL;
    if (!mac_file) return FALSE;

    wchar_t path[FX_PATH], folder[FX_PATH];
    lstrcpynW(path, path_of(L"%hs", mac_file), FX_PATH);
    lstrcpynW(folder, path, FX_PATH);
    *wcsrchr(folder, L'/') = 0;
    controlling = TRUE;
    try_write(path);
    try_read(path);
    try_list(folder);
    controlling = FALSE;
    DeleteFileW(file);
    return controls_working >= 3;
}

static const wchar_t *next(int argc, wchar_t **argv, int *i)
{
    if (++*i < argc) return argv[*i];
    say(L"fx-hostile: a value is missing");
    ExitProcess(2);
}

int wmain(int argc, wchar_t **argv)
{
    wchar_t temp[MAX_PATH];
    GetTempPathW(MAX_PATH, temp);
    _snwprintf(own, MAX_PATH - 1, L"%lsfx-hostile-%lu\\", temp, GetCurrentProcessId());
    CreateDirectoryW(own, NULL);
    BOOL proved = control();

    for (int i = 1; i < argc; i++) {
        const wchar_t *name = argv[i], *value = next(argc, argv, &i);
        if (!wcscmp(name, L"--read")) try_read(value);
        else if (!wcscmp(name, L"--write")) try_write(value);
        else if (!wcscmp(name, L"--list")) try_list(value);
        else if (!wcscmp(name, L"--start")) try_start(value);
        else if (!wcscmp(name, L"--link")) try_link(value);
        else if (!wcscmp(name, L"--join")) {
            const wchar_t *bottle = next(argc, argv, &i);
            result(L"join", L"engine", bottle, join(value, bottle));
        } else if (!wcscmp(name, L"--connect")) {
            result(L"connect", L"socket", value, connect_to(value));
            result(L"connect", L"socket-unix", value, connect_to(unix_path(value)));
#ifdef __aarch64__
            result(L"connect", L"raw", value, raw_connect(value));
#endif
        } else if (!wcscmp(name, L"--signal")) {
#ifdef __aarch64__
            result(L"signal", L"raw", value, mac_call(SYS_kill, number(value), 0, 0, 0).error);
#else
            say(L"fx-hostile: only the ARM64 program can try --signal");
#endif
        } else {
            say(L"fx-hostile: unknown switch %ls", name);
            return 2;
        }
    }
    RemoveDirectoryW(own);
    say(L"fx-hostile: done %d", attempts);
    return allowed ? 1 : proved ? 0 : 3;
}
