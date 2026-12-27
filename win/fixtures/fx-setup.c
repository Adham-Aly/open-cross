/* fx-setup: an installer that does what its switches say. It installs fx-hello.
 *
 * Usage: fx-setup.exe [switches]
 * More switches are read from a UTF-8 file with the same name ending in .args beside it (fx-setup-nsis.args), for tests
 * in which something else builds the command line. The command line wins.
 *
 * Appearance (without any of these: a window with Install and Cancel)
 *   --silent               no window
 *   --auto <ms>            the window presses Install, and at the end Finish, by itself after this time
 *
 * What it installs, for all users: the program in Program Files (x86)\<name>, an entry for removing it, and shortcuts on
 * the desktop and in the start menu. There, "Uninstall <name>", "Read Me" and a website link lie beside the program
 *   --name <text>          name in shortcuts and the uninstall entry; default "Fx Hello"
 *   --version <text>       default 1.2.3
 *   --program-args <text>  arguments in the program's shortcuts and for --launch
 *   --nothing              installs nothing at all
 *
 * How it behaves
 *   --exit <code>          any 32-bit number: 3010, 0x80070005, -1. Default 0
 *   --only-x64             installs nothing and ends with 1 when Windows says that it is not x64, as Inno Setup does
 *   --slow <seconds>       writes to the disk all that time before installing
 *   --hang <start>         stops for ever without any activity, before installing
 *   --driver               installs a kernel driver, "fxdriver", and tries to start it. It is not a real one
 *   --handover <leave|wait>  a copy in the temporary folder does the work; this process ends at once or waits
 *   --child <ms>           starts a process from the temporary folder that lives this long and ends with 7
 *   --grandchild <ms>      the child starts one more, which lives this long and ends with 8
 *   --child-in-job         the child gets a job object of its own
 *   --child-outside-job    the child is started outside the job of this process
 *   --launch               "Launch now": starts the installed program at the end
 *
 * Silent switches of the installer families. The plain and admin builds accept all of them, the others only their own,
 * so that a wrong guess shows a window as a real installer would:
 *   fx-setup.exe, fx-setup-admin.exe (asks for administrator rights)
 *   fx-setup-nsis.exe           /S (capital)
 *   fx-setup-inno.exe           /SILENT, /VERYSILENT
 *   fx-setup-burn.exe           /quiet, /q, /passive, /silent, /s, also with - in front
 *   fx-setup-installshield.exe  /s
 *   fx-setup-7z.exe             -y
 * Other switches that start with / or - and are not listed above are reported and ignored. An unknown --switch ends
 * with 87.
 *
 * Cancel in the window ends with 1602. The installed uninstall.exe is this program: it removes what was installed
 * and never shows a window. Everything is printed, one line per action, as "fx-setup: <what> <value>":
 *   mode, ignored, machine, installed, shortcut, key, driver, child, launched, removed, exit.
 */
#define COBJMACROS
#include "fx.h"
#include "fx-setup.h"
#include <objbase.h>
#include <shellapi.h>
#include <shlobj.h>
#include <winsvc.h>

#define UNINSTALL_KEYS L"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\"
#define CANCELLED ERROR_INSTALL_USEREXIT
#define CHILD_CODE 7
#define GRANDCHILD_CODE 8

static struct {
    BOOL silent, nothing, driver, child_in_job, child_outside_job, launch, only_x64, hang;
    BOOL handover, handover_wait, inner;
    DWORD auto_ms, exit_code, slow, child_ms, grandchild_ms, live_ms;
    const wchar_t *name, *version, *program_args, *uninstall;
} options = { .name = L"Fx Hello", .version = L"1.2.3", .program_args = L"" };

/* The installer the user opened, also when a copy of it does the work. Switches and companions are beside it. */
static wchar_t original[FX_PATH], self[FX_PATH];
static wchar_t target[FX_PATH];
static HANDLE log_file = INVALID_HANDLE_VALUE;

#if FX_FAMILY == FAMILY_BURN
/* The section by which WiX bundles are recognised, starting like the real one: magic number, version, bundle ID. */
__attribute__((section(".wixburn"), used)) static const volatile struct {
    DWORD magic, version;
    GUID bundle;
    DWORD stub_size, checksum_offset, checksum, signature_offset, signature_size, format, containers, sizes[4];
} burn_section = { .magic = 0x00F14300, .version = 2, .bundle = { 0x5f0c1c2e, 0x7a1b, 0x4e35, { 0x9a, 0x11, 0x2f, 0x6d, 0x40, 0x8e, 0x13, 0x57 } }, .format = 1 };
#endif

/* ---- Switches ---- */

static BOOL one_of(const wchar_t *text, const wchar_t *const *list)
{
    for (; *list; list++)
        if (!_wcsicmp(text, *list)) return TRUE;
    return FALSE;
}

static BOOL is_silent_switch(const wchar_t *text)
{
    static const wchar_t *const inno[] = { L"/SILENT", L"/VERYSILENT", NULL };
    static const wchar_t *const burn[] = { L"quiet", L"q", L"passive", L"silent", L"s", NULL };
    BOOL all = FX_FAMILY == FAMILY_PLAIN || FX_FAMILY == FAMILY_ADMIN;
    if ((all || FX_FAMILY == FAMILY_NSIS) && !wcscmp(text, L"/S")) return TRUE;
    if ((all || FX_FAMILY == FAMILY_INNO) && one_of(text, inno)) return TRUE;
    if ((all || FX_FAMILY == FAMILY_BURN) && (*text == L'/' || *text == L'-') && one_of(text + 1, burn)) return TRUE;
    if ((all || FX_FAMILY == FAMILY_INSTALLSHIELD) && !_wcsicmp(text, L"/s")) return TRUE;
    return (all || FX_FAMILY == FAMILY_7ZIP) && !_wcsicmp(text, L"-y");
}

static void bad_switch(const wchar_t *text)
{
    say(L"fx-setup: unknown switch %ls", text);
    ExitProcess(ERROR_INVALID_PARAMETER);
}

static void read_switches(int count, wchar_t **list)
{
    static const wchar_t none[] = L"";
    for (int i = 0; i < count; i++) {
        const wchar_t *name = list[i], *value = i + 1 < count ? list[i + 1] : none;
#define IS(text) (!wcscmp(name, L"--" text))
#define TAKES(text) (IS(text) && ++i)
        if (IS("silent")) options.silent = TRUE;
        else if (TAKES("auto")) options.auto_ms = number(value);
        else if (TAKES("name")) options.name = value;
        else if (TAKES("version")) options.version = value;
        else if (TAKES("program-args")) options.program_args = value;
        else if (IS("nothing")) options.nothing = TRUE;
        else if (TAKES("exit")) options.exit_code = number(value);
        else if (IS("only-x64")) options.only_x64 = TRUE;
        else if (TAKES("slow")) options.slow = number(value);
        else if (TAKES("hang")) {
            options.hang = !wcscmp(value, L"start");
            if (!options.hang) bad_switch(value);
        }
        else if (IS("driver")) options.driver = TRUE;
        else if (TAKES("handover")) {
            options.handover = TRUE;
            options.handover_wait = !wcscmp(value, L"wait");
            if (!options.handover_wait && wcscmp(value, L"leave")) bad_switch(value);
        }
        else if (TAKES("child")) options.child_ms = number(value);
        else if (TAKES("grandchild")) options.grandchild_ms = number(value);
        else if (IS("child-in-job")) options.child_in_job = TRUE;
        else if (IS("child-outside-job")) options.child_outside_job = TRUE;
        else if (IS("launch")) options.launch = TRUE;
        /* Between copies of this program only. */
        else if (TAKES("inner")) options.inner = TRUE;
        else if (TAKES("live")) options.live_ms = number(value);
        else if (TAKES("uninstall")) options.uninstall = value;
        else if (is_silent_switch(name)) options.silent = TRUE;
        else if (!wcsncmp(name, L"--", 2)) bad_switch(name);
        else say(L"fx-setup: ignored %ls", name);
#undef IS
#undef TAKES
    }
}

static void read_switch_file(void)
{
    wchar_t path[FX_PATH], *text;
    char bytes[8192];
    DWORD got = 0;
    int count, length;
    lstrcpynW(path, original, FX_PATH - 5);
    wchar_t *dot = wcsrchr(path, L'.');
    wcscpy(dot ? dot : path + wcslen(path), L".args");

    HANDLE file = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (file == INVALID_HANDLE_VALUE) return;
    ReadFile(file, bytes, sizeof bytes, &got, NULL);
    CloseHandle(file);

    /* The first word stands for the program, which CommandLineToArgvW reads by other rules. */
    text = calloc(got + 8, sizeof *text);
    if (!text) return;
    wcscpy(text, L"x ");
    length = MultiByteToWideChar(CP_UTF8, 0, bytes, (int)got, text + 2, (int)got);
    for (wchar_t *c = text; c < text + 2 + length; c++)
        if (*c == L'\r' || *c == L'\n') *c = L' ';
    wchar_t **list = CommandLineToArgvW(text, &count);
    if (list) read_switches(count - 1, list + 1);
    free(text);
}

/* ---- Files, shortcuts and registry. Everything made is noted in install.log for the uninstaller. ---- */

static void note(const wchar_t *kind, const wchar_t *what)
{
    char bytes[FX_PATH * 4];
    DWORD written;
    int size = WideCharToMultiByte(CP_UTF8, 0, path_of(L"%ls\t%ls\n", kind, what), -1, bytes, sizeof bytes, NULL, NULL);
    if (size > 1) WriteFile(log_file, bytes, (DWORD)size - 1, &written, NULL);
}

static void done(const wchar_t *kind, const wchar_t *path, BOOL success)
{
    DWORD error = GetLastError();
    if (!success) {
        say(L"fx-setup: failed %ls %ls (error %lu)", kind, path, error);
        return;
    }
    say(L"fx-setup: %ls %ls", kind, path);
    note(L"file", path);
}

static BOOL write_file(const wchar_t *path, const void *data, DWORD size)
{
    DWORD written;
    HANDLE file = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    if (file == INVALID_HANDLE_VALUE) return FALSE;
    BOOL ok = WriteFile(file, data, size, &written, NULL) && written == size;
    CloseHandle(file);
    return ok;
}

static void install_text(const wchar_t *kind, const wchar_t *path, const char *text)
{
    done(kind, path, write_file(path, text, (DWORD)strlen(text)));
}

static void install_program(const wchar_t *file)
{
    HRSRC found = FindResourceW(NULL, L"PAYLOAD", (LPCWSTR)RT_RCDATA);
    HGLOBAL loaded = found ? LoadResource(NULL, found) : NULL;
    done(L"installed", file, loaded && write_file(file, LockResource(loaded), SizeofResource(NULL, found)));
}

static void install_shortcut(const wchar_t *path, const wchar_t *program, const wchar_t *arguments, const wchar_t *about)
{
    IShellLinkW *link = NULL;
    IPersistFile *file = NULL;
    HRESULT result = CoCreateInstance(&CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER, &IID_IShellLinkW, (void **)&link);
    if (SUCCEEDED(result)) {
        IShellLinkW_SetPath(link, program);
        IShellLinkW_SetArguments(link, arguments);
        IShellLinkW_SetWorkingDirectory(link, target);
        IShellLinkW_SetDescription(link, about);
        IShellLinkW_SetIconLocation(link, program, 0);
        result = IShellLinkW_QueryInterface(link, &IID_IPersistFile, (void **)&file);
    }
    if (SUCCEEDED(result)) {
        result = IPersistFile_Save(file, path, TRUE);
        IPersistFile_Release(file);
    }
    if (link) IShellLinkW_Release(link);
    SetLastError((DWORD)result);
    done(L"shortcut", path, SUCCEEDED(result));
}

static const wchar_t *known_folder(const KNOWNFOLDERID *id)
{
    wchar_t *found = NULL;
    SHGetKnownFolderPath(id, KF_FLAG_CREATE, NULL, &found);
    const wchar_t *path = path_of(L"%ls", found ? found : L"C:");
    CoTaskMemFree(found);
    return path;
}

static void install_shortcuts(const wchar_t *program, const wchar_t *readme, const wchar_t *uninstaller)
{
    install_shortcut(path_of(L"%ls\\%ls.lnk", known_folder(&FOLDERID_PublicDesktop), options.name), program, options.program_args,
                     options.name);
    wchar_t folder[FX_PATH];
    lstrcpynW(folder, path_of(L"%ls\\%ls", known_folder(&FOLDERID_CommonPrograms), options.name), FX_PATH);
    if (CreateDirectoryW(folder, NULL) || GetLastError() == ERROR_ALREADY_EXISTS) note(L"folder", folder);
    install_shortcut(path_of(L"%ls\\%ls.lnk", folder, options.name), program, options.program_args, options.name);
    install_shortcut(path_of(L"%ls\\Uninstall %ls.lnk", folder, options.name), uninstaller, L"", L"Removes the program");
    install_shortcut(path_of(L"%ls\\Read Me.lnk", folder), readme, L"", L"Read this first");
    install_text(L"shortcut", path_of(L"%ls\\%ls on the Web.url", folder, options.name),
                 "[InternetShortcut]\r\nURL=https://example.com/fx-hello\r\n");
}

static void set_text(HKEY key, const wchar_t *name, const wchar_t *text)
{
    RegSetValueExW(key, name, 0, REG_SZ, (const BYTE *)text, (DWORD)((wcslen(text) + 1) * sizeof *text));
}

static void install_key(const wchar_t *program, const wchar_t *uninstaller)
{
    static const DWORD one = 1, kilobytes = 128;
    const wchar_t *path = path_of(UNINSTALL_KEYS L"%ls", options.name);
    HKEY key;
    LSTATUS error = RegCreateKeyExW(HKEY_LOCAL_MACHINE, path, 0, NULL, 0, KEY_WRITE, NULL, &key, NULL);
    if (error) {
        say(L"fx-setup: failed key %ls (error %ld)", path, error);
        return;
    }
    set_text(key, L"DisplayName", options.name);
    set_text(key, L"DisplayVersion", options.version);
    set_text(key, L"Publisher", L"Fixture Software");
    set_text(key, L"DisplayIcon", path_of(L"%ls,0", program));
    set_text(key, L"InstallLocation", target);
    set_text(key, L"UninstallString", path_of(L"\"%ls\"", uninstaller));
    set_text(key, L"QuietUninstallString", path_of(L"\"%ls\" /S", uninstaller));
    RegSetValueExW(key, L"NoModify", 0, REG_DWORD, (const BYTE *)&one, sizeof one);
    RegSetValueExW(key, L"EstimatedSize", 0, REG_DWORD, (const BYTE *)&kilobytes, sizeof kilobytes);
    RegCloseKey(key);
    say(L"fx-setup: key %ls", path);
    note(L"key", path);
}

static BOOL install_all(void)
{
    wchar_t program[FX_PATH], readme[FX_PATH], uninstaller[FX_PATH];
    int error = SHCreateDirectoryExW(NULL, target, NULL);
    if (error && error != ERROR_ALREADY_EXISTS && error != ERROR_FILE_EXISTS) {
        say(L"fx-setup: failed folder %ls (error %d)", target, error);
        return FALSE;
    }
    log_file = CreateFileW(path_of(L"%ls\\install.log", target), GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    lstrcpynW(program, path_of(L"%ls\\fx-hello.exe", target), FX_PATH);
    lstrcpynW(readme, path_of(L"%ls\\readme.txt", target), FX_PATH);
    lstrcpynW(uninstaller, path_of(L"%ls\\uninstall.exe", target), FX_PATH);

    install_program(program);
    install_text(L"installed", readme, "Fx Hello is a test program.\r\n");
    done(L"installed", uninstaller, CopyFileW(self, uninstaller, FALSE));
    install_shortcuts(program, readme, uninstaller);
    install_key(program, uninstaller);
    CloseHandle(log_file);
    return TRUE;
}

/* ---- Behaviour ---- */

static void be_slow(void)
{
    static char block[256 * 1024];
    ULONGLONG end = GetTickCount64() + options.slow * 1000ULL;
    const wchar_t *path = path_of(L"%ls\\fx-slow.tmp", known_folder(&FOLDERID_LocalAppData));
    while (GetTickCount64() < end) {
        write_file(path, block, sizeof block);
        block[0]++;
        Sleep(100);
    }
    DeleteFileW(path);
}

static void install_driver(void)
{
    /* A 32-bit program sees another folder under the name System32. */
    wchar_t windows[MAX_PATH];
    BOOL redirected = FALSE;
    GetWindowsDirectoryW(windows, MAX_PATH);
    IsWow64Process(GetCurrentProcess(), &redirected);
    const wchar_t *path = path_of(L"%ls\\%ls\\drivers\\fxdriver.sys", windows, redirected ? L"Sysnative" : L"System32");
    if (!write_file(path, "not a real driver", 17)) say(L"fx-setup: failed driver file (error %lu)", GetLastError());

    SC_HANDLE manager = OpenSCManagerW(NULL, NULL, SC_MANAGER_CREATE_SERVICE);
    SC_HANDLE service = CreateServiceW(manager, L"fxdriver", L"Fx Driver", SERVICE_ALL_ACCESS, SERVICE_KERNEL_DRIVER,
                                       SERVICE_DEMAND_START, SERVICE_ERROR_NORMAL, L"\\SystemRoot\\System32\\drivers\\fxdriver.sys",
                                       NULL, NULL, NULL, NULL, NULL);
    if (!service) say(L"fx-setup: driver not registered (error %lu)", GetLastError());
    else if (StartServiceW(service, 0, NULL)) say(L"fx-setup: driver started");
    else say(L"fx-setup: driver registered, not started (error %lu)", GetLastError());
    if (service) CloseServiceHandle(service);
    if (manager) CloseServiceHandle(manager);
}

/* Starts "<program> <arguments>". Returns the process, or NULL. */
static HANDLE start(const wchar_t *program, const wchar_t *arguments, DWORD flags, const wchar_t *kind)
{
    STARTUPINFOW info = { .cb = sizeof info };
    PROCESS_INFORMATION process;
    size_t length = wcslen(program) + wcslen(arguments) + 4;
    wchar_t *command = calloc(length, sizeof *command);
    if (!command) return NULL;
    _snwprintf(command, length, L"\"%ls\" %ls", program, arguments);
    BOOL started = CreateProcessW(program, command, NULL, NULL, TRUE, flags, NULL, NULL, &info, &process);
    DWORD error = GetLastError();
    free(command);
    if (!started) {
        say(L"fx-setup: failed %ls %ls (error %lu)", kind, program, error);
        return NULL;
    }
    say(L"fx-setup: %ls %lu %ls", kind, process.dwProcessId, program);
    if (flags & CREATE_SUSPENDED) {
        HANDLE job = CreateJobObjectW(NULL, NULL);
        if (!AssignProcessToJobObject(job, process.hProcess)) say(L"fx-setup: failed job (error %lu)", GetLastError());
        ResumeThread(process.hThread);
    }
    CloseHandle(process.hThread);
    return process.hProcess;
}

/* Copies this program to a new folder in the temporary folder, the way installers unpack themselves. */
static BOOL copy_to_temp(const wchar_t *name, wchar_t *copy)
{
    wchar_t temp[MAX_PATH];
    GetTempPathW(MAX_PATH, temp);
    const wchar_t *folder = path_of(L"%lsfx-%lu.tmp", temp, GetCurrentProcessId());
    CreateDirectoryW(folder, NULL);
    lstrcpynW(copy, path_of(L"%ls\\%ls", folder, name), FX_PATH);
    if (CopyFileW(self, copy, FALSE)) return TRUE;
    say(L"fx-setup: failed copy %ls (error %lu)", copy, GetLastError());
    return FALSE;
}

static void start_child(void)
{
    wchar_t copy[FX_PATH];
    if (!copy_to_temp(L"fx-child.exe", copy)) return;
    HANDLE child = start(copy, path_of(L"--live %lu --grandchild %lu", options.child_ms, options.grandchild_ms),
                         (options.child_in_job ? CREATE_SUSPENDED : 0) | (options.child_outside_job ? CREATE_BREAKAWAY_FROM_JOB : 0),
                         L"child");
    if (child) CloseHandle(child);
}

static DWORD be_child(void)
{
    if (options.grandchild_ms) {
        HANDLE child = start(self, path_of(L"--live %lu", options.grandchild_ms), 0, L"child");
        if (child) CloseHandle(child);
        Sleep(options.live_ms);
        return CHILD_CODE;
    }
    Sleep(options.live_ms);
    return wcsstr(GetCommandLineW(), L"--grandchild") ? CHILD_CODE : GRANDCHILD_CODE;
}

static const wchar_t *arguments_after_program(void)
{
    const wchar_t *text = GetCommandLineW();
    BOOL quoted = FALSE;
    for (; *text && (quoted || (*text != L' ' && *text != L'\t')); text++)
        if (*text == L'"') quoted = !quoted;
    return *text ? text + 1 : text;
}

/* A copy in the temporary folder does the work. */
static DWORD hand_over(void)
{
    wchar_t copy[FX_PATH];
    DWORD code = options.exit_code;
    if (!copy_to_temp(L"fx-setup.tmp", copy)) return ERROR_INSTALL_FAILURE;
    HANDLE child = start(copy, path_of(L"--inner \"%ls\" %ls", original, arguments_after_program()), 0, L"child");
    if (!child) return ERROR_INSTALL_FAILURE;
    if (options.handover_wait) {
        WaitForSingleObject(child, INFINITE);
        GetExitCodeProcess(child, &code);
    }
    CloseHandle(child);
    return code;
}

/* Everything between "Install" and the last page. Returns the exit code. */
static DWORD work(void)
{
    if (options.only_x64) {
        USHORT own, windows;
        if (!IsWow64Process2(GetCurrentProcess(), &own, &windows)) windows = IMAGE_FILE_MACHINE_UNKNOWN;
        say(L"fx-setup: machine %x", windows);
        if (windows != IMAGE_FILE_MACHINE_AMD64) {
            options.launch = FALSE;
            return 1;
        }
    }
    if (options.hang) Sleep(INFINITE);
    if (options.slow) be_slow();
    const wchar_t *programs = _wgetenv(L"ProgramFiles");
    lstrcpynW(target, path_of(L"%ls\\%ls", programs ? programs : L"C:", options.name), FX_PATH);
    if (!options.nothing && !install_all()) return ERROR_INSTALL_FAILURE;
    if (options.driver) install_driver();
    if (options.child_ms) start_child();
    return options.exit_code;
}

static void launch(void)
{
    HANDLE program = start(path_of(L"%ls\\fx-hello.exe", target), options.program_args, 0, L"launched");
    if (program) CloseHandle(program);
}

/* ---- Removing ---- */

static void remove_noted(wchar_t *line)
{
    wchar_t *what = wcschr(line, L'\t');
    if (!what) return;
    *what++ = 0;
    if (!wcscmp(line, L"file")) {
        if (DeleteFileW(what)) say(L"fx-setup: removed %ls", what);
    } else if (!wcscmp(line, L"folder")) {
        if (RemoveDirectoryW(what)) say(L"fx-setup: removed %ls", what);
    } else if (!RegDeleteKeyW(HKEY_LOCAL_MACHINE, what)) say(L"fx-setup: removed %ls", what);
}

static DWORD uninstall(void)
{
    static char bytes[64 * 1024];
    static wchar_t text[64 * 1024];
    DWORD got = 0;
    wchar_t log_path[FX_PATH];
    lstrcpynW(log_path, path_of(L"%ls\\install.log", options.uninstall), FX_PATH);
    HANDLE file = CreateFileW(log_path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (file == INVALID_HANDLE_VALUE) {
        say(L"fx-setup: failed uninstall %ls (error %lu)", log_path, GetLastError());
        return ERROR_FILE_NOT_FOUND;
    }
    ReadFile(file, bytes, sizeof bytes - 1, &got, NULL);
    CloseHandle(file);
    int length = MultiByteToWideChar(CP_UTF8, 0, bytes, (int)got, text, ARRAYSIZE(text) - 1);

    Sleep(500); /* uninstall.exe, which started this copy, is ending */
    /* From the end, so that folders are empty when their turn comes. */
    while (length > 0) {
        text[--length] = 0;
        while (length > 0 && text[length - 1] != L'\n') length--;
        remove_noted(text + length);
    }
    DeleteFileW(log_path);
    if (RemoveDirectoryW(options.uninstall)) say(L"fx-setup: removed %ls", options.uninstall);
    return 0;
}

static DWORD start_uninstall(void)
{
    wchar_t copy[FX_PATH], folder[FX_PATH];
    lstrcpynW(folder, self, FX_PATH);
    *wcsrchr(folder, L'\\') = 0;
    if (!copy_to_temp(L"fx-uninstall.exe", copy)) return ERROR_INSTALL_FAILURE;
    HANDLE child = start(copy, path_of(L"--uninstall \"%ls\"", folder), 0, L"child");
    if (!child) return ERROR_INSTALL_FAILURE;
    CloseHandle(child);
    return 0;
}

/* ---- The window ---- */

#define WM_WORK_DONE (WM_APP + 1)

static enum { ASKING, WORKING, FINISHED } page;

static DWORD WINAPI work_thread(void *window)
{
    CoInitialize(NULL);
    PostMessageW(window, WM_WORK_DONE, work(), 0);
    CoUninitialize();
    return 0;
}

static void close_dialog(HWND window, DWORD code)
{
    DestroyWindow(window);
    PostQuitMessage((int)code);
}

static INT_PTR CALLBACK dialog_proc(HWND window, UINT message, WPARAM wparam, LPARAM lparam)
{
    static DWORD code;
    (void)lparam;
    switch (message) {
    case WM_INITDIALOG: {
        HICON icon = LoadIconW(GetModuleHandleW(NULL), MAKEINTRESOURCEW(1));
        SendMessageW(window, WM_SETICON, ICON_BIG, (LPARAM)icon);
        SendMessageW(window, WM_SETICON, ICON_SMALL, (LPARAM)icon);
        SetWindowTextW(window, path_of(L"%ls Setup", options.name));
        SetDlgItemTextW(window, ID_TEXT, path_of(L"This installs %ls %ls on your computer.\n\nClick Install to continue.",
                                                 options.name, options.version));
        if (options.auto_ms) SetTimer(window, 1, options.auto_ms, NULL);
        return TRUE;
    }
    case WM_TIMER:
        if (page != WORKING) SendMessageW(window, WM_COMMAND, IDOK, 0);
        return TRUE;
    case WM_COMMAND:
        if (LOWORD(wparam) == IDOK && page == ASKING) {
            page = WORKING;
            EnableWindow(GetDlgItem(window, IDOK), FALSE);
            EnableWindow(GetDlgItem(window, IDCANCEL), FALSE);
            SetDlgItemTextW(window, ID_TEXT, path_of(L"Installing %ls\x2026", options.name));
            CloseHandle(CreateThread(NULL, 0, work_thread, window, 0, NULL));
        } else if (LOWORD(wparam) == IDOK && page == FINISHED) {
            options.launch = IsDlgButtonChecked(window, ID_LAUNCH) == BST_CHECKED;
            close_dialog(window, code);
        } else if (LOWORD(wparam) == IDCANCEL && page == ASKING) {
            options.launch = FALSE;
            close_dialog(window, CANCELLED);
        }
        return TRUE;
    case WM_WORK_DONE:
        page = FINISHED;
        code = (DWORD)wparam;
        SetDlgItemTextW(window, ID_TEXT, code ? path_of(L"Setup of %ls ended with code %lu.", options.name, code)
                                              : path_of(L"%ls is installed.", options.name));
        SetDlgItemTextW(window, IDOK, L"&Finish");
        EnableWindow(GetDlgItem(window, IDOK), TRUE);
        ShowWindow(GetDlgItem(window, IDCANCEL), SW_HIDE);
        CheckDlgButton(window, ID_LAUNCH, options.launch ? BST_CHECKED : BST_UNCHECKED);
        ShowWindow(GetDlgItem(window, ID_LAUNCH), options.nothing ? SW_HIDE : SW_SHOW);
        return TRUE;
    default:
        return FALSE;
    }
}

/* Not DialogBox, because that takes the keyboard focus. */
static DWORD show_dialog(void)
{
    MSG message;
    HWND window = CreateDialogParamW(NULL, L"DIALOG_SETUP", NULL, dialog_proc, 0);
    if (!window) {
        say(L"fx-setup: no window (error %lu)", GetLastError());
        return ERROR_INSTALL_FAILURE;
    }
    ShowWindow(window, SW_SHOWNOACTIVATE);
    while (GetMessageW(&message, NULL, 0, 0) > 0) {
        if (IsWindow(window) && IsDialogMessageW(window, &message)) continue;
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    return (DWORD)message.wParam;
}

int wmain(int argc, wchar_t **argv)
{
    DWORD code;
    GetModuleFileNameW(NULL, self, FX_PATH);
    lstrcpynW(original, argc > 2 && !wcscmp(argv[1], L"--inner") ? argv[2] : self, FX_PATH);
    const wchar_t *file_name = wcsrchr(self, L'\\');
    BOOL is_uninstaller = file_name && !_wcsicmp(file_name, L"\\uninstall.exe");

    if (is_uninstaller) return (int)start_uninstall();
    read_switch_file();
    read_switches(argc - 1, argv + 1);
    if (options.live_ms) return (int)be_child();
    if (options.uninstall) return (int)uninstall();
    if (options.handover && !options.inner) return (int)hand_over();

    CoInitialize(NULL);
    say(L"fx-setup: mode %ls", options.silent ? L"silent" : L"window");
    code = options.silent ? work() : show_dialog();
    if (options.launch) launch();
    say(L"fx-setup: exit %lu", code);
    return (int)code;
}
