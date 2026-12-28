/* oc-runner.exe: runs one Windows command and reports every process it starts, one JSON object per line.
 *
 * Usage: oc-runner.exe C:\opencross\job.txt [--as-x64]
 *        oc-runner.exe --to-window | --let-go       for a program that runs already, see in-session.c. Exit code: 0 when it was
 *                                                   done, 3 when the program stays in full screen, 4 with nothing to do
 *
 * --as-x64 is for Inno Setup installers, which may refuse to run or choose other files when Windows says that it is made
 * for ARM. The command and the first process it starts are told that Windows is x64. What the installer starts later,
 * and the installed programs, see the truth. Where that is not possible, the installer runs without it and a line on
 * standard error says why.
 *
 * The job file is UTF-8 without a byte order mark. It has exactly three lines ending in LF (optional after the last):
 *   working directory, full Windows command line, path of the report file.
 *
 * Report lines ("t" is milliseconds since the start; "image" is empty when it cannot be read):
 *   {"t":0,"ev":"start","pid":240,"image":"C:\\opencross\\setup.exe"}       the command itself
 *   {"t":367,"ev":"new","pid":252,"image":"C:\\...\\is-1.tmp"}               a process it started, directly or not. One
 *                                                                            outside the job is seen within a second
 *   {"t":385,"ev":"exit","pid":240,"code":3010,"main":true}                  "main" is true for the command itself.
 *                                                                            "code" is left out when it is unknown,
 *                                                                            which cannot happen for the main process
 *   {"t":386,"ev":"alive","mark":"1dc7f0a1.1","procs":[{"pid":252,"image":"C:\\...\\app.exe"}]}
 *                                                                            who is left when the command has ended, then
 *                                                                            again every second
 *   {"t":2901,"ev":"end","mark":"1dc7f0a1.4","code":3010}                    all have ended; the command's exit code
 *   {"t":0,"ev":"failed","error":740}                                        the command could not be started. Wine gives
 *                                                                            error 2 for a program whose path is longer
 *                                                                            than 259 characters
 *
 * "mark" is what the value Saved in Software\Wine\OpenCross says since just before the line, below HKEY_LOCAL_MACHINE and
 * below HKEY_CURRENT_USER. Wine's server keeps the registry in memory and writes each part as a whole: when this mark, or one
 * with a higher number after the dot, is in both files, so is everything that was written before the line. It is left out when
 * the registry did not take it.
 *
 * Exit code: 0 when "end" was written, 1 for "failed", 2 for a bad job file or a report that cannot be written.
 *
 * Each line is one write, so a report cut off by a kill has only complete lines. Processes that the runner leaves
 * behind when it is killed keep running; whoever killed it stops the session.
 */
#include "in-session.h"

#include <windows.h>
#include <tlhelp32.h>

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { EXIT_REPORTED = 0, EXIT_NOT_STARTED = 1, EXIT_BAD_JOB = 2 };

#define TICK_MS 1000
#define MAX_JOB_FILE (1024 * 1024)

static void die(const char *what, DWORD error)
{
    fprintf(stderr, "oc-runner: %s (error %lu)\n", what, error);
    exit(EXIT_BAD_JOB);
}

static void *grow(void *memory, size_t count, size_t size)
{
    void *bigger = count > SIZE_MAX / size ? NULL : realloc(memory, count * size);
    if (!bigger) die("out of memory", ERROR_NOT_ENOUGH_MEMORY);
    return bigger;
}

/* ---- The report ---- */

static struct {
    HANDLE file;
    ULONGLONG started;
    char *line;
    size_t used, room;
} report = { .file = INVALID_HANDLE_VALUE };

static void put(char c)
{
    if (report.used == report.room) {
        report.room = report.room ? report.room * 2 : 1024;
        report.line = grow(report.line, report.room, 1);
    }
    report.line[report.used++] = c;
}

static void __attribute__((format(printf, 1, 2))) putf(const char *format, ...)
{
    char text[128];
    va_list args;
    va_start(args, format);
    vsnprintf(text, sizeof text, format, args);
    va_end(args);
    for (const char *c = text; *c; c++) put(*c);
}

/* Windows names are any 16-bit values. Half a surrogate pair is not text, so it becomes U+FFFD. */
static void put_string(const wchar_t *text)
{
    put('"');
    for (; *text; text++) {
        unsigned c = *text;
        if (c >= 0xD800 && c <= 0xDBFF && text[1] >= 0xDC00 && text[1] <= 0xDFFF)
            c = 0x10000 + ((c - 0xD800) << 10) + (*++text - 0xDC00u);
        else if (c >= 0xD800 && c <= 0xDFFF)
            c = 0xFFFD;

        if (c == '"' || c == '\\') { put('\\'); put((char)c); }
        else if (c < 0x20 || c == 0x7F) putf("\\u%04x", c);
        else if (c < 0x80) put((char)c);
        else if (c < 0x800) { put((char)(0xC0 | c >> 6)); put((char)(0x80 | (c & 63))); }
        else if (c < 0x10000) {
            put((char)(0xE0 | c >> 12)); put((char)(0x80 | (c >> 6 & 63))); put((char)(0x80 | (c & 63)));
        } else {
            put((char)(0xF0 | c >> 18)); put((char)(0x80 | (c >> 12 & 63)));
            put((char)(0x80 | (c >> 6 & 63))); put((char)(0x80 | (c & 63)));
        }
    }
    put('"');
}

static ULONGLONG elapsed(void) { return GetTickCount64() - report.started; }

static void begin_line(const char *event)
{
    report.used = 0;
    putf("{\"t\":%llu,\"ev\":\"%s\"", elapsed(), event);
}

static void end_line(void)
{
    DWORD written;
    put('}');
    put('\n');
    if (!WriteFile(report.file, report.line, (DWORD)report.used, &written, NULL) || written != report.used)
        die("cannot write the report", GetLastError());
    FlushFileBuffers(report.file);
}

/* ---- Processes of the job ---- */

struct process {
    DWORD pid;
    HANDLE handle;   /* NULL when it could not be opened. While open, Windows cannot give the ID to another process */
    wchar_t *image;  /* NULL when unknown */
    BOOL exited;     /* reported as ended, but the job's own message about it has not come yet */
};

static struct process *processes;
static size_t process_count, process_room;
static DWORD main_pid; /* the command itself */

static wchar_t *read_image(HANDLE process)
{
    for (DWORD room = MAX_PATH; process && room <= 32768; room *= 2) {
        wchar_t *path = grow(NULL, room, sizeof *path);
        DWORD length = room;
        if (QueryFullProcessImageNameW(process, 0, path, &length)) return path;
        DWORD error = GetLastError();
        free(path);
        if (error != ERROR_INSUFFICIENT_BUFFER) break;
    }
    return NULL;
}

static void put_process(struct process *p)
{
    if (!p->image) p->image = read_image(p->handle);
    putf("\"pid\":%lu,\"image\":", p->pid);
    put_string(p->image ? p->image : L"");
}

/* A process is announced before its image is known, usually a few milliseconds. */
static void wait_for_image(struct process *p)
{
    for (int tries = 0; p->handle && !p->image && tries < 20; tries++) {
        if (tries && WaitForSingleObject(p->handle, 5) == WAIT_OBJECT_0) return;
        p->image = read_image(p->handle);
    }
}

static struct process *find(DWORD pid)
{
    for (size_t i = 0; i < process_count; i++)
        if (processes[i].pid == pid) return &processes[i];
    return NULL;
}

static struct process *add(DWORD pid, HANDLE handle)
{
    if (process_count == process_room) {
        process_room = process_room ? process_room * 2 : 16;
        processes = grow(processes, process_room, sizeof *processes);
    }
    struct process *p = &processes[process_count++];
    *p = (struct process){ .pid = pid, .handle = handle };
    return p;
}

static void forget(struct process *p)
{
    if (p->handle) CloseHandle(p->handle);
    free(p->image);
    *p = processes[--process_count];
}

static BOOL has_ended(const struct process *p, DWORD wait) { return p->handle && WaitForSingleObject(p->handle, wait) == WAIT_OBJECT_0; }

static void report_new(DWORD pid)
{
    struct process *known = find(pid);
    if (known && (known->handle || !known->exited)) return;
    if (known) forget(known); /* could not be opened, has ended, and its ID is in use again */
    struct process *p = add(pid, OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, FALSE, pid));
    wait_for_image(p);
    begin_line("new");
    put(',');
    put_process(p);
    end_line();
}

static void report_exit(struct process *p)
{
    DWORD code;
    if (p->exited) return;
    p->exited = TRUE;
    begin_line("exit");
    putf(",\"pid\":%lu", p->pid);
    /* The job's message can come just before the process object is finished. */
    if (has_ended(p, 5000) && GetExitCodeProcess(p->handle, &code)) putf(",\"code\":%lu", code);
    putf(",\"main\":%s", p->pid == main_pid ? "true" : "false");
    end_line();
}

/* The IDs of all processes in the job now, or NULL. Windows does not promise to deliver every message, so this list
 * is compared with ours each second. */
static JOBOBJECT_BASIC_PROCESS_ID_LIST *job_members(HANDLE job)
{
    for (size_t room = 64; room <= 65536; room *= 4) {
        size_t size = sizeof(JOBOBJECT_BASIC_PROCESS_ID_LIST) + room * sizeof(ULONG_PTR);
        JOBOBJECT_BASIC_PROCESS_ID_LIST *list = grow(NULL, size, 1);
        if (QueryInformationJobObject(job, JobObjectBasicProcessIdList, list, (DWORD)size, NULL)) return list;
        DWORD error = GetLastError();
        free(list);
        if (error != ERROR_MORE_DATA) break;
    }
    return NULL;
}

/* When a process began, or 0 when nobody knows. */
static ULONGLONG beginning(HANDLE process)
{
    FILETIME began, ended, kernel, user;
    if (!process || !GetProcessTimes(process, &began, &ended, &kernel, &user)) return 0;
    return (ULONGLONG)began.dwHighDateTime << 32 | began.dwLowDateTime;
}

/* A process keeps its parent's ID after the parent has ended. When one of ours gets that ID, it is the younger of the two:
 * Windows' services would seem to be its children, and they never end. */
static BOOL is_child(DWORD pid, const struct process *parent)
{
    HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    ULONGLONG began = beginning(process), parent_began = beginning(parent->handle);
    if (process) CloseHandle(process);
    return parent_began && began >= parent_began;
}

/* A process may be started outside the job. It is one of ours because of its parent. This has to run before a process is
 * forgotten: while we have a handle, its ID stays its own. */
static void find_outside_job(void)
{
    PROCESSENTRY32W entry = { .dwSize = sizeof entry };
    HANDLE all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (all == INVALID_HANDLE_VALUE) return;
    for (BOOL more = Process32FirstW(all, &entry); more; more = Process32NextW(all, &entry)) {
        const struct process *parent = find(entry.th32ParentProcessID);
        if (parent && !find(entry.th32ProcessID) && is_child(entry.th32ProcessID, parent)) report_new(entry.th32ProcessID);
    }
    CloseHandle(all);
}

/* Reports whatever the messages missed. Returns whether the job is known to be empty. */
static BOOL compare_with_job(HANDLE job)
{
    find_outside_job();
    JOBOBJECT_BASIC_PROCESS_ID_LIST *list = job_members(job);
    BOOL empty = list && list->NumberOfProcessIdsInList == 0;

    for (size_t i = 0; i < process_count; i++) {
        struct process *p = &processes[i];
        BOOL listed = !list || p->handle;
        for (DWORD j = 0; !listed && j < list->NumberOfProcessIdsInList; j++) listed = list->ProcessIdList[j] == p->pid;
        if (!listed || has_ended(p, 0)) report_exit(p);
    }
    for (DWORD i = 0; list && i < list->NumberOfProcessIdsInList; i++) report_new((DWORD)list->ProcessIdList[i]);

    free(list);
    return empty;
}

/* Leaves a new mark in the registry and names it in the line that was begun. It is in the engine's own key, because every
 * other key is taken for something that a program has saved. */
static void put_mark(void)
{
    static const HKEY parts[] = { HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER };
    static FILETIME run;
    static unsigned count;
    wchar_t mark[32];
    if (!count) GetSystemTimeAsFileTime(&run);
    int length = swprintf(mark, 32, L"%lx%08lx.%u", run.dwHighDateTime, run.dwLowDateTime, ++count);
    for (size_t i = 0; i < sizeof parts / sizeof parts[0]; i++) {
        LSTATUS error = RegSetKeyValueW(parts[i], L"Software\\Wine\\OpenCross", L"Saved", REG_SZ, mark, (DWORD)(length + 1) * sizeof *mark);
        if (error) {
            fprintf(stderr, "oc-runner: the registry takes no mark (error %ld)\n", error);
            return;
        }
    }
    putf(",\"mark\":\"%ls\"", mark);
}

static BOOL any_runs(void)
{
    for (size_t i = 0; i < process_count; i++)
        if (!processes[i].exited) return TRUE;
    return FALSE;
}

static void report_alive(void)
{
    BOOL any = FALSE;
    begin_line("alive");
    put_mark();
    putf(",\"procs\":[");
    for (size_t i = 0; i < process_count; i++) {
        if (processes[i].exited) continue;
        if (any) put(',');
        any = TRUE;
        put('{');
        put_process(&processes[i]);
        put('}');
    }
    put(']');
    end_line();
}

/* ---- The job file ---- */

struct job {
    wchar_t *folder, *command, *report;
};

static wchar_t *read_text(const wchar_t *path)
{
    LARGE_INTEGER size;
    DWORD got;
    HANDLE file = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (file == INVALID_HANDLE_VALUE) die("cannot open the job file", GetLastError());
    if (!GetFileSizeEx(file, &size)) die("cannot read the job file", GetLastError());
    if (size.QuadPart == 0 || size.QuadPart > MAX_JOB_FILE) die("the job file has a wrong size", ERROR_BAD_LENGTH);

    int bytes = (int)size.QuadPart;
    char *raw = grow(NULL, (size_t)bytes, 1);
    if (!ReadFile(file, raw, (DWORD)bytes, &got, NULL) || got != (DWORD)bytes) die("cannot read the job file", GetLastError());
    CloseHandle(file);
    if (memchr(raw, 0, (size_t)bytes) || memchr(raw, '\r', (size_t)bytes)) die("the job file has a wrong character", ERROR_INVALID_DATA);

    int length = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, raw, bytes, NULL, 0);
    if (length <= 0) die("the job file is not UTF-8", GetLastError());
    wchar_t *text = grow(NULL, (size_t)length + 1, sizeof *text);
    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, raw, bytes, text, length);
    text[length] = 0;
    free(raw);
    if (text[0] == 0xFEFF) die("the job file starts with a byte order mark", ERROR_INVALID_DATA);
    return text;
}

static struct job read_job(const wchar_t *path)
{
    wchar_t *lines[3], *rest = read_text(path);
    for (int i = 0; i < 3; i++) {
        lines[i] = rest;
        wchar_t *end = rest ? wcschr(rest, L'\n') : NULL;
        if (end) *end = 0;
        rest = end ? end + 1 : NULL;
        if (!lines[i] || !*lines[i]) die("the job file needs three lines", ERROR_INVALID_DATA);
    }
    if (rest && *rest) die("the job file has more than three lines", ERROR_INVALID_DATA);
    return (struct job){ lines[0], lines[1], lines[2] };
}

/* ---- Running ---- */

/* Starts the command inside a new job, which tells of every process. Returns a Windows error, 0 on success. */
static DWORD start(const struct job *work, DWORD flags, HANDLE *job, HANDLE *port, PROCESS_INFORMATION *main_process)
{
    STARTUPINFOW info = { .cb = sizeof info };

    *job = CreateJobObjectW(NULL, NULL);
    if (!*job) return GetLastError();
    *port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 1);
    if (!*port) return GetLastError();
    JOBOBJECT_ASSOCIATE_COMPLETION_PORT link = { .CompletionKey = NULL, .CompletionPort = *port };
    if (!SetInformationJobObject(*job, JobObjectAssociateCompletionPortInformation, &link, sizeof link)) return GetLastError();
    /* Programs that ask for a child outside the job would fail otherwise, and not everybody tries again without. */
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits = { .BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK };
    if (!SetInformationJobObject(*job, JobObjectExtendedLimitInformation, &limits, sizeof limits)) return GetLastError();

    /* Handles are inherited so that the command's console output reaches our own standard output. */
    if (!CreateProcessW(NULL, work->command, NULL, NULL, TRUE, CREATE_SUSPENDED | flags, NULL, work->folder, &info, main_process))
        return GetLastError();
    if (!AssignProcessToJobObject(*job, main_process->hProcess)) {
        DWORD error = GetLastError();
        TerminateProcess(main_process->hProcess, 1);
        return error;
    }
    return ERROR_SUCCESS;
}

/* ---- Telling the installer that Windows is x64 ---- */

static void not_told(const char *why, DWORD error)
{
    fprintf(stderr, "oc-runner: the installer is not told that Windows is x64: %s (error %lu)\n", why, error);
}

static BOOL read_memory(HANDLE process, const BYTE *from, void *to, size_t size)
{
    SIZE_T got;
    return ReadProcessMemory(process, from, to, size, &got) && got == size;
}

/* Where a function begins, counted from the start of its module, or 0. `exports` is the module's whole export section. */
static DWORD find_export(const BYTE *exports, IMAGE_DATA_DIRECTORY place, const char *name)
{
    const IMAGE_EXPORT_DIRECTORY *all = (const void *)exports;
#define AT(rva, count, type) \
    ((rva) >= place.VirtualAddress && (ULONGLONG)(rva) - place.VirtualAddress + (ULONGLONG)(count) * sizeof(type) <= place.Size \
         ? (const type *)(exports + ((rva) - place.VirtualAddress)) : NULL)
    const DWORD *names = AT(all->AddressOfNames, all->NumberOfNames, DWORD);
    const WORD *places = AT(all->AddressOfNameOrdinals, all->NumberOfNames, WORD);
    const DWORD *functions = AT(all->AddressOfFunctions, all->NumberOfFunctions, DWORD);
    for (DWORD i = 0; names && places && functions && i < all->NumberOfNames; i++) {
        const char *own = AT(names[i], strlen(name) + 1, char);
        if (own && !strcmp(own, name) && places[i] < all->NumberOfFunctions) return functions[places[i]];
    }
#undef AT
    return 0;
}

/* Changes IsWow64Process2 in a 32-bit process, whichever way a program finds the function. Only this process's copy of
 * the page changes. Returns whether the module was the right one, kernelbase.dll. */
static BOOL say_x64(HANDLE process, const BYTE *module)
{
    static const BYTE code[] = {
        0x8B, 0x44, 0x24, 0x08,       /*     mov  eax, [esp+8]        the process's own machine */
        0x85, 0xC0,                   /*     test eax, eax */
        0x74, 0x05,                   /*     jz   1f */
        0x66, 0xC7, 0x00, 0x4C, 0x01, /*     mov  word [eax], IMAGE_FILE_MACHINE_I386 */
        0x8B, 0x44, 0x24, 0x0C,       /* 1:  mov  eax, [esp+12]       that of Windows */
        0x85, 0xC0,                   /*     test eax, eax */
        0x74, 0x05,                   /*     jz   2f */
        0x66, 0xC7, 0x00, 0x64, 0x86, /*     mov  word [eax], IMAGE_FILE_MACHINE_AMD64 */
        0xB8, 0x01, 0x00, 0x00, 0x00, /* 2:  mov  eax, TRUE */
        0xC2, 0x0C, 0x00,             /*     ret  12 */
    };
    IMAGE_DOS_HEADER dos;
    IMAGE_NT_HEADERS32 nt;
    char name[sizeof "kernelbase.dll"];
    if (!read_memory(process, module, &dos, sizeof dos) || dos.e_magic != IMAGE_DOS_SIGNATURE) return FALSE;
    if (!read_memory(process, module + dos.e_lfanew, &nt, sizeof nt) || nt.Signature != IMAGE_NT_SIGNATURE) return FALSE;
    if (nt.OptionalHeader.Magic != IMAGE_NT_OPTIONAL_HDR32_MAGIC) return FALSE;

    IMAGE_EXPORT_DIRECTORY head;
    IMAGE_DATA_DIRECTORY place = nt.OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_EXPORT];
    if (place.Size < sizeof head || !read_memory(process, module + place.VirtualAddress, &head, sizeof head)) return FALSE;
    if (!read_memory(process, module + head.Name, name, sizeof name)) return FALSE;
    if (name[sizeof name - 1] || _stricmp(name, "kernelbase.dll")) return FALSE;

    BYTE *exports = grow(NULL, place.Size, 1);
    BOOL known = read_memory(process, module + place.VirtualAddress, exports, place.Size);
    DWORD function = known ? find_export(exports, place, "IsWow64Process2") : 0;
    free(exports);
    if (!function) not_told("IsWow64Process2 was not found", GetLastError());
    else if (!WriteProcessMemory(process, (BYTE *)module + function, code, sizeof code, NULL))
        not_told("IsWow64Process2 cannot be changed", GetLastError());
    return TRUE;
}

/* Inno's program unpacks the real installer and starts it, so two processes have to be told, each as soon as it has
 * kernelbase.dll and before it runs any code of its own. For that they are started as if in a debugger, which lets go of
 * them once the second one knows. Wine's own programs, such as its desktop, are 64-bit and are let go at once. */
static void tell_installer(void)
{
    static const DWORD breakpoint_32_bit = 0x4000001F;
    struct { DWORD pid; HANDLE handle; } told[2];
    int count = 0, alive = 0;
    DEBUG_EVENT event;

    DebugSetProcessKillOnExit(FALSE);
    for (BOOL done = FALSE; !done;) {
        if (!WaitForDebugEvent(&event, INFINITE)) {
            not_told("it cannot be followed", GetLastError());
            break;
        }
        DWORD answer = DBG_CONTINUE;
        BOOL let_go = FALSE, is_32_bit;
        int which = count - 1;
        while (which >= 0 && told[which].pid != event.dwProcessId) which--;

        switch (event.dwDebugEventCode) {
        case CREATE_PROCESS_DEBUG_EVENT: {
            HANDLE process = event.u.CreateProcessInfo.hProcess;
            CloseHandle(event.u.CreateProcessInfo.hFile);
            let_go = count == 2 || !IsWow64Process(process, &is_32_bit) || !is_32_bit;
            if (!let_go) {
                told[count].pid = event.dwProcessId;
                told[count++].handle = process;
                alive++;
            } else if (!count) {
                not_told("it is not a 32-bit program", ERROR_SUCCESS);
                done = TRUE;
            }
            break;
        }
        case LOAD_DLL_DEBUG_EVENT:
            CloseHandle(event.u.LoadDll.hFile);
            done = say_x64(told[which].handle, event.u.LoadDll.lpBaseOfDll) && which == 1;
            break;
        case EXIT_PROCESS_DEBUG_EVENT:
            done = --alive == 0;
            break;
        case EXCEPTION_DEBUG_EVENT: {
            /* Each process begins with breakpoints for its debugger. */
            DWORD code = event.u.Exception.ExceptionRecord.ExceptionCode;
            if (code != EXCEPTION_BREAKPOINT && code != breakpoint_32_bit) answer = DBG_EXCEPTION_NOT_HANDLED;
            break;
        }
        }
        /* Letting go also lets a process run on that waits for our answer. */
        if (let_go) DebugActiveProcessStop(event.dwProcessId);
        else if (!done || !alive) ContinueDebugEvent(event.dwProcessId, event.dwThreadId, answer);
    }
    for (int i = 0; i < count; i++) DebugActiveProcessStop(told[i].pid);
}

/* Waits for one message of the job and reports it. Returns whether it said that the job is empty. */
static BOOL take_message(HANDLE job, HANDLE port, DWORD wait)
{
    DWORD message;
    ULONG_PTR key;
    OVERLAPPED *detail = NULL;
    if (!GetQueuedCompletionStatus(port, &message, &key, &detail, wait)) return FALSE;

    DWORD pid = (DWORD)(ULONG_PTR)detail;
    struct process *p = find(pid);
    switch (message) {
    case JOB_OBJECT_MSG_NEW_PROCESS:
        report_new(pid);
        break;
    case JOB_OBJECT_MSG_EXIT_PROCESS:
    case JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS:
        if (!p) break;
        report_exit(p);
        find_outside_job();
        /* The main process stays in the list: its handle keeps its ID from being used again. */
        if (pid != main_pid) forget(find(pid));
        break;
    case JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO:
        compare_with_job(job);
        return TRUE;
    }
    return FALSE;
}

int wmain(int argc, wchar_t **argv)
{
    HANDLE job, port;
    PROCESS_INFORMATION main_process;

    if (argc == 2 && !wcscmp(argv[1], L"--to-window")) return to_window();
    if (argc == 2 && !wcscmp(argv[1], L"--let-go")) return let_go();
    BOOL as_x64 = argc == 3 && !wcscmp(argv[2], L"--as-x64");
    if (argc != 2 && !as_x64) die("usage: oc-runner.exe <job file> [--as-x64]", ERROR_INVALID_PARAMETER);
    struct job work = read_job(argv[1]);
    report.file = CreateFileW(work.report, GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_DELETE, NULL, CREATE_ALWAYS,
                              FILE_ATTRIBUTE_NORMAL, NULL);
    if (report.file == INVALID_HANDLE_VALUE) die("cannot create the report", GetLastError());

    DWORD error = start(&work, as_x64 ? DEBUG_PROCESS : 0, &job, &port, &main_process);
    report.started = GetTickCount64();
    if (error) {
        begin_line("failed");
        putf(",\"error\":%lu", error);
        end_line();
        return EXIT_NOT_STARTED;
    }

    main_pid = main_process.dwProcessId;
    begin_line("start");
    put(',');
    put_process(add(main_pid, main_process.hProcess));
    end_line();
    ResumeThread(main_process.hThread);
    CloseHandle(main_process.hThread);
    if (as_x64) tell_installer();

    BOOL main_ended = FALSE, empty = FALSE;
    ULONGLONG next_tick = elapsed() + TICK_MS;
    while (!empty || !main_ended || any_runs()) {
        ULONGLONG now = elapsed();
        empty |= take_message(job, port, now < next_tick ? (DWORD)(next_tick - now) : 0);
        if (elapsed() >= next_tick) {
            empty |= compare_with_job(job);
            if (main_ended && any_runs()) report_alive();
            next_tick += TICK_MS;
            if (next_tick < elapsed()) next_tick = elapsed() + TICK_MS; /* the Mac slept */
        }

        if (!main_ended && find(main_pid)->exited) {
            main_ended = TRUE;
            next_tick = elapsed(); /* who is left is what our reader waits for */
        }
    }

    DWORD code = 0;
    GetExitCodeProcess(main_process.hProcess, &code);
    begin_line("end");
    put_mark();
    putf(",\"code\":%lu", code);
    end_line();
    return EXIT_REPORTED;
}
