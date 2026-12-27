/* Looks at the windows of a Windows session and presses their buttons with messages, from inside that session. The Mac's
 * mouse and keyboard are not involved.
 *
 *   hands windows                     every visible window: class, title, and the texts of its controls
 *   hands press <seconds> <text>...   for each text in turn: waits for a button with it and presses that
 *   hands close <seconds> <title>     asks the window with this in its title to close, and waits until it is gone
 *   hands play <seconds> <title> <step>...   plays in the window with this in its title. It waits at most so long for the
 *       window, and then for each `until:` and `button:`. Steps, one after the other:
 *       move:X,Y  click:X,Y  double:X,Y  right:X,Y   the mouse, in pixels from the corner of what the window shows
 *       drag:X,Y,X,Y                      with the left button
 *       look:DX,DY                        moves the mouse by so much, in small steps, as when one looks around
 *       wheel:N                           N notches, up when positive
 *       key:NAME  hold:NAME,MS            a letter, a digit, or one of the names in `keys`; several with + between them
 *       type:TEXT                         on a US keyboard
 *       size:WIDTH,HEIGHT                 gives the window that size, as when one drags its edge
 *       wait:MS
 *       until:X,Y,RRGGBB                  waits until the game draws about this colour there
 *       button:X,Y,RRGGBB                 the same, then clicks there until that colour is gone
 *       picture:                          what the game draws, into C:\opencross\picture.bmp
 *       frames:SECONDS                    how often it draws
 *       sound:SECONDS                     how many pieces of sound it plays, and how many of them are not silence
 *
 * The games get this as if it came from a mouse and a keyboard, also through raw input and DirectInput.
 *
 * Prints UTF-8. Ends with 0, or with 1 when something did not appear in time.
 */
#define WIN32_LEAN_AND_MEAN
#include "eye.h"
#include <stdio.h>
#include <wchar.h>

#define LENGTH 512
#define BUTTONS 16
#define PAUSE 100
#define PATIENCE 1000
#define ALIKE 40 /* in each of red, green and blue */

static void print(const wchar_t *text)
{
    char bytes[LENGTH * 3];
    WideCharToMultiByte(CP_UTF8, 0, text, -1, bytes, sizeof(bytes), NULL, NULL);
    fputs(bytes, stdout);
}

/* The windows belong to other programs, which may be busy. */
static void text_of(HWND window, wchar_t *text)
{
    text[0] = 0;
    SendMessageTimeoutW(window, WM_GETTEXT, LENGTH, (LPARAM)text, SMTO_ABORTIFHUNG, PATIENCE, NULL);
    text[LENGTH - 1] = 0;
}

static void describe(HWND window, const char *indent)
{
    wchar_t text[LENGTH], class[LENGTH];
    RECT place;
    text_of(window, text);
    GetClassNameW(window, class, LENGTH);
    GetWindowRect(window, &place);
    if (indent[0] && !text[0]) return;
    printf("%s[", indent);
    print(class);
    printf("] %ldx%ld%s \"", place.right - place.left, place.bottom - place.top, IsWindowEnabled(window) ? "" : " off");
    print(text);
    puts("\"");
}

static BOOL CALLBACK describe_control(HWND window, LPARAM unused)
{
    (void)unused;
    if (IsWindowVisible(window)) describe(window, "    ");
    return TRUE;
}

static BOOL CALLBACK describe_window(HWND window, LPARAM unused)
{
    if (!IsWindowVisible(window)) return TRUE;
    describe(window, "");
    EnumChildWindows(window, describe_control, unused);
    return TRUE;
}

struct wanted {
    const wchar_t *text;
    HWND found;
};

/* "&Install >" is "Install" to the person who reads it. */
static BOOL same_label(const wchar_t *label, const wchar_t *wanted)
{
    wchar_t plain[LENGTH];
    int length = 0;
    for (; *label; label++)
        if (*label != '&') plain[length++] = *label;
    while (length && (plain[length - 1] == ' ' || plain[length - 1] == '>')) length--;
    plain[length] = 0;
    return !_wcsicmp(plain, wanted);
}

static BOOL CALLBACK find_button(HWND window, LPARAM parameter)
{
    struct wanted *wanted = (struct wanted *)parameter;
    wchar_t text[LENGTH], class[LENGTH];
    GetClassNameW(window, class, LENGTH);
    if (!IsWindowVisible(window) || !IsWindowEnabled(window) || !wcsstr(_wcslwr(class), L"button")) return TRUE;
    text_of(window, text);
    if (!same_label(text, wanted->text)) return TRUE;
    wanted->found = window;
    return FALSE;
}

static BOOL CALLBACK find_button_in(HWND window, LPARAM parameter)
{
    if (IsWindowVisible(window)) EnumChildWindows(window, find_button, parameter);
    return !((struct wanted *)parameter)->found;
}

static BOOL CALLBACK find_title(HWND window, LPARAM parameter)
{
    struct wanted *wanted = (struct wanted *)parameter;
    wchar_t text[LENGTH];
    text_of(window, text);
    if (!IsWindowVisible(window) || !wcsstr(text, wanted->text)) return TRUE;
    wanted->found = window;
    return FALSE;
}

/* Null when it did not appear before `end`. */
static HWND wait_for(WNDENUMPROC find, const wchar_t *text, ULONGLONG end)
{
    struct wanted wanted = { text, NULL };
    for (;;) {
        EnumWindows(find, (LPARAM)&wanted);
        if (wanted.found) return wanted.found;
        if (GetTickCount64() > end) {
            fputs("not found: ", stdout);
            print(text);
            puts("\nwhat is there:");
            EnumWindows(describe_window, 0);
            return NULL;
        }
        Sleep(PAUSE);
    }
}

/* ---- playing ---- */

/* The engine keeps a mere movement back until something else happens, unless told not to. */
#define MOVED (MOUSEEVENTF_MOVE | MOUSEEVENTF_MOVE_NOCOALESCE)

static void mouse(HWND window, DWORD flags, int x, int y, int data)
{
    INPUT input = { .type = INPUT_MOUSE, .mi = { .dx = x, .dy = y, .mouseData = data, .dwFlags = flags } };
    as_a_person(window, &input);
}

static struct eye *eye; /* what is shared with the game that is played */

static void move_to(HWND window, int x, int y)
{
    POINT point = { x, y };
    ClientToScreen(window, &point);
    eye->pointer.x = point.x, eye->pointer.y = point.y;
    mouse(window, MOVED | MOUSEEVENTF_ABSOLUTE, point.x, point.y, 0);
}

static void click(HWND window, DWORD down, DWORD up, int x, int y)
{
    int i;
    move_to(window, x - 1, y); /* where nothing moves, some games do not notice the pointer */
    Sleep(PAUSE);
    move_to(window, x, y);
    Sleep(PAUSE);
    mouse(window, down, 0, 0, 0);
    /* Without fresh movement Wine tells programs that ask where the Mac's pointer is. */
    for (i = 0; i < 4; i++) {
        Sleep(PAUSE / 4);
        move_to(window, x, y);
    }
    mouse(window, up, 0, 0, 0);
}

static void double_click(HWND window, int x, int y)
{
    click(window, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, x, y);
    Sleep(PAUSE / 2);
    mouse(window, MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    Sleep(PAUSE / 2);
    mouse(window, MOUSEEVENTF_LEFTUP, 0, 0, 0);
}

static void drag(HWND window, const int *place)
{
    int i, steps = 20;
    move_to(window, place[0], place[1]);
    Sleep(PAUSE);
    mouse(window, MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    for (i = 1; i <= steps; i++) {
        Sleep(PAUSE / 4);
        move_to(window, place[0] + (place[2] - place[0]) * i / steps, place[1] + (place[3] - place[1]) * i / steps);
    }
    Sleep(PAUSE);
    mouse(window, MOUSEEVENTF_LEFTUP, 0, 0, 0);
}

static void look(HWND window, int x, int y)
{
    int i, steps = 20;
    for (i = 0; i < steps; i++) {
        int across = x * (i + 1) / steps - x * i / steps, down = y * (i + 1) / steps - y * i / steps;
        eye->pointer.x += across, eye->pointer.y += down;
        mouse(window, MOVED, across, down, 0);
        Sleep(16);
    }
}

static void key(HWND window, WORD code, BOOL up)
{
    INPUT input = { .type = INPUT_KEYBOARD, .ki = { .wVk = code, .dwFlags = up ? KEYEVENTF_KEYUP : 0 } };
    input.ki.wScan = (WORD)MapVirtualKeyW(code, MAPVK_VK_TO_VSC);
    if ((code >= VK_PRIOR && code <= VK_DOWN) || code == VK_INSERT || code == VK_DELETE) input.ki.dwFlags |= KEYEVENTF_EXTENDEDKEY;
    as_a_person(window, &input);
}

static void press_key(HWND window, WORD code, DWORD milliseconds)
{
    key(window, code, FALSE);
    Sleep(milliseconds);
    key(window, code, TRUE);
}

static void type_text(HWND window, const wchar_t *text)
{
    for (; *text; text++) {
        SHORT code = VkKeyScanW(*text);
        if (HIBYTE(code) & 1) key(window, VK_SHIFT, FALSE);
        press_key(window, LOBYTE(code), PAUSE / 2);
        if (HIBYTE(code) & 1) key(window, VK_SHIFT, TRUE);
        Sleep(PAUSE / 2);
    }
}

/* 0 when there is no such key. */
static WORD key_named(const wchar_t *name)
{
    static const struct {
        const wchar_t *name;
        WORD code;
    } keys[] = {
        { L"enter", VK_RETURN }, { L"escape", VK_ESCAPE }, { L"space", VK_SPACE }, { L"tab", VK_TAB }, { L"back", VK_BACK },
        { L"delete", VK_DELETE }, { L"left", VK_LEFT }, { L"right", VK_RIGHT }, { L"up", VK_UP }, { L"down", VK_DOWN },
        { L"shift", VK_SHIFT }, { L"control", VK_CONTROL }, { L"alt", VK_MENU }, { L"home", VK_HOME }, { L"end", VK_END },
        { L"print", VK_SNAPSHOT }, { L"grave", VK_OEM_3 },
    };
    size_t i;
    int number = 0;
    if (swscanf(name, L"f%d", &number) == 1 && number >= 1 && number <= 12) return (WORD)(VK_F1 + number - 1);
    if (wcslen(name) == 1 && iswalnum(name[0])) return (WORD)towupper(name[0]);
    for (i = 0; i < sizeof(keys) / sizeof(keys[0]); i++)
        if (!wcscmp(name, keys[i].name)) return keys[i].code;
    return 0;
}

/* Presses "control+s" and the like: down in this order, up in the other. FALSE when it names no keys. */
static BOOL press_keys(HWND window, wchar_t *names, DWORD milliseconds)
{
    WORD codes[4];
    int count = 0;
    wchar_t *rest, *name;
    for (name = wcstok(names, L"+", &rest); name; name = wcstok(NULL, L"+", &rest))
        if (count == 4 || !(codes[count++] = key_named(name))) return FALSE;
    if (!count) return FALSE;
    for (int i = 0; i < count; i++) {
        key(window, codes[i], FALSE);
        Sleep(PAUSE / 4);
    }
    Sleep(milliseconds);
    while (count) key(window, codes[--count], TRUE);
    return TRUE;
}

/* ---- looking into a game: eye.c ---- */

/* Loads eye.dll, which has to lie beside this program, into the game, unless it is there. */
static BOOL open_eye(HWND window)
{
    HANDLE map = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, sizeof(struct eye), EYE_MAP);
    ULONGLONG end = GetTickCount64() + PATIENCE * 20;
    wchar_t path[MAX_PATH];
    HANDLE process;
    DWORD id;
    void *there;

    eye = map ? MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, sizeof(*eye)) : NULL;
    if (!eye || eye->open) return eye != NULL;
    GetModuleFileNameW(NULL, path, MAX_PATH);
    wcscpy(wcsrchr(path, '\\') + 1, L"eye.dll");
    GetWindowThreadProcessId(window, &id);
    if (!(process = OpenProcess(PROCESS_ALL_ACCESS, FALSE, id))) return FALSE;
    there = VirtualAllocEx(process, NULL, sizeof(path), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    WriteProcessMemory(process, there, path, sizeof(path), NULL);
    CreateRemoteThread(process, NULL, 0, (LPTHREAD_START_ROUTINE)(void *)LoadLibraryW, there, 0, NULL);
    while (!eye->open && GetTickCount64() < end) Sleep(PAUSE);
    CloseHandle(process);
    return eye->open;
}

static BOOL take_picture(void)
{
    ULONGLONG end = GetTickCount64() + PATIENCE * 20;
    eye->picture = EYE_WANTED;
    while (eye->picture == EYE_WANTED || eye->picture == EYE_TAKING) {
        if (GetTickCount64() > end) break;
        Sleep(PAUSE / 10);
    }
    return eye->picture == EYE_TAKEN;
}

/* The colour in the picture taken last, 0xRRGGBB, or -1. */
static int colour_at(int x, int y)
{
    BITMAPFILEHEADER file;
    BITMAPINFOHEADER info;
    BYTE colour[4];
    int height, row, result = -1;
    FILE *picture = _wfopen(EYE_PICTURE, L"rb");
    if (!picture) return -1;
    if (fread(&file, sizeof(file), 1, picture) && fread(&info, sizeof(info), 1, picture)) {
        height = abs(info.biHeight), row = info.biHeight < 0 ? y : height - 1 - y;
        if (x >= 0 && x < info.biWidth && y >= 0 && y < height
            && !fseek(picture, file.bfOffBits + (row * info.biWidth + x) * 4, SEEK_SET) && fread(colour, 4, 1, picture))
            result = colour[2] << 16 | colour[1] << 8 | colour[0];
    }
    fclose(picture);
    return result;
}

static BOOL is_like(int colour, int wanted)
{
    for (int shift = 0; shift < 24; shift += 8)
        if (abs((colour >> shift & 255) - (wanted >> shift & 255)) > ALIKE) return FALSE;
    return colour >= 0;
}

static BOOL wait_for_colour(int x, int y, int wanted, DWORD patience)
{
    ULONGLONG end = GetTickCount64() + patience;
    int colour = -1;
    do {
        if (take_picture()) colour = colour_at(x, y);
        if (is_like(colour, wanted)) return TRUE;
        Sleep(PAUSE * 2);
    } while (GetTickCount64() < end);
    printf("at %d,%d there is %06x, not %06x\n", x, y, colour & 0xffffff, wanted);
    return FALSE;
}

/* A game that has just drawn its first page may not listen yet. A person would click once more as well. */
static BOOL click_away(HWND window, int x, int y, int colour, DWORD patience)
{
    ULONGLONG end = GetTickCount64() + patience;
    if (!wait_for_colour(x, y, colour, patience)) return FALSE;
    do {
        click(window, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, x, y);
        Sleep(PATIENCE * 3);
        if (take_picture() && !is_like(colour_at(x, y), colour)) return TRUE;
    } while (GetTickCount64() < end);
    printf("at %d,%d there is still %06x\n", x, y, colour);
    return FALSE;
}

/* For each second the frames drawn and the longest wait for one in milliseconds, as "60:17". */
static void count_frames(int seconds)
{
    eye->longest = 0;
    while (seconds--) {
        LONG before = eye->frames;
        ULONGLONG begun = GetTickCount64(), took;
        Sleep(1000);
        took = GetTickCount64() - begun;
        printf("%llu:%ld ", (eye->frames - before) * 1000ULL / took, InterlockedExchange(&eye->longest, 0) / 1000);
    }
    puts("");
}

static void count_sounds(int seconds)
{
    LONG sounds = eye->sounds, audible = eye->audible;
    Sleep(seconds * 1000);
    printf("sound: %ld pieces, %ld of them audible\n", eye->sounds - sounds, eye->audible - audible);
}

/* FALSE when it is no step, or did not work. */
static BOOL play_step(HWND window, const wchar_t *step, DWORD patience)
{
    const wchar_t *text = wcschr(step, ':');
    wchar_t name[LENGTH] = { 0 };
    int n[4] = { 0 }, count, milliseconds = PAUSE;
    if (!text || wcslen(++text) >= LENGTH) return FALSE;
    if (!wcsncmp(step, L"type:", 5)) {
        type_text(window, text);
        return TRUE;
    }
    if (!wcsncmp(step, L"key:", 4) || !wcsncmp(step, L"hold:", 5)) {
        return swscanf(text, L"%[^,],%d", name, &milliseconds) >= 1 && press_keys(window, name, milliseconds);
    }
    if (!wcscmp(step, L"picture:")) return take_picture() || (puts("no picture"), FALSE);
    if (!wcsncmp(step, L"until:", 6))
        return swscanf(text, L"%d,%d,%x", &n[0], &n[1], &n[2]) == 3 && wait_for_colour(n[0], n[1], n[2], patience);
    if (!wcsncmp(step, L"button:", 7))
        return swscanf(text, L"%d,%d,%x", &n[0], &n[1], &n[2]) == 3 && click_away(window, n[0], n[1], n[2], patience);
    count = swscanf(text, L"%d,%d,%d,%d", &n[0], &n[1], &n[2], &n[3]);
    if (!wcsncmp(step, L"wait:", 5) && count == 1) Sleep(n[0]);
    else if (!wcsncmp(step, L"frames:", 7) && count == 1) count_frames(n[0]);
    else if (!wcsncmp(step, L"sound:", 6) && count == 1) count_sounds(n[0]);
    else if (!wcsncmp(step, L"wheel:", 6) && count == 1) mouse(window, MOUSEEVENTF_WHEEL, 0, 0, n[0] * WHEEL_DELTA);
    else if (!wcsncmp(step, L"move:", 5) && count == 2) move_to(window, n[0], n[1]);
    else if (!wcsncmp(step, L"click:", 6) && count == 2) click(window, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, n[0], n[1]);
    else if (!wcsncmp(step, L"double:", 7) && count == 2) double_click(window, n[0], n[1]);
    else if (!wcsncmp(step, L"right:", 6) && count == 2) click(window, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, n[0], n[1]);
    else if (!wcsncmp(step, L"look:", 5) && count == 2) look(window, n[0], n[1]);
    else if (!wcsncmp(step, L"drag:", 5) && count == 4) drag(window, n);
    else if (!wcsncmp(step, L"size:", 5) && count == 2)
        SetWindowPos(window, NULL, 0, 0, n[0], n[1], SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    else return FALSE;
    return TRUE;
}

int wmain(int count, wchar_t **words)
{
    ULONGLONG end = 0;
    HWND window;
    int i;

    if (count == 2 && !wcscmp(words[1], L"windows")) {
        EnumWindows(describe_window, 0);
        return 0;
    }
    if (count < 4) return 2;
    end = GetTickCount64() + wcstoul(words[2], NULL, 10) * 1000ULL;
    if (!wcscmp(words[1], L"press")) {
        for (i = 3; i < count; i++) {
            if (!(window = wait_for(find_button_in, words[i], end))) return 1;
            Sleep(PAUSE); /* a dialog that has just appeared may still be filling itself in */
            PostMessageW(window, BM_CLICK, 0, 0);
            fputs("pressed: ", stdout);
            print(words[i]);
            puts("");
            fflush(stdout);
            Sleep(PAUSE * 5);
        }
        return 0;
    }
    if (!wcscmp(words[1], L"close")) {
        if (!(window = wait_for(find_title, words[3], end))) return 1;
        PostMessageW(window, WM_CLOSE, 0, 0);
        while (IsWindow(window)) {
            if (GetTickCount64() > end) {
                puts("still open; what is there:");
                EnumWindows(describe_window, 0);
                return 1;
            }
            Sleep(PAUSE);
        }
        return 0;
    }
    if (!wcscmp(words[1], L"play")) {
        if (!(window = wait_for(find_title, words[3], end))) return 1;
        if (!open_eye(window)) {
            puts("eye.dll did not get into the game");
            return 1;
        }
        for (i = 4; i < count; i++) {
            if (!play_step(window, words[i], wcstoul(words[2], NULL, 10) * 1000)) {
                fputs("this step did not work: ", stdout);
                print(words[i]);
                puts("");
                return 2;
            }
            Sleep(PAUSE);
        }
        describe(window, "");
        return 0;
    }
    return 2;
}
