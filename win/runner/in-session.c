/* oc-runner.exe --to-window and --let-go: small services for a program that runs already, from inside its session. */
#include "in-session.h"

#include <windows.h>

#include <stdio.h>

#define POLL_MS 50
/* A game makes its picture anew when it changes. */
#define OBEYS_WITHIN_MS 3000
/* So long a game may load without looking at its messages. */
#define ANSWERS_WITHIN_MS 20000
/* So long the window has to stay one. */
#define SETTLED_MS 700
/* Part of the desktop that a window may take, in percent. */
#define PART 90

static BOOL has_title_bar(HWND window)
{
    return (GetWindowLongW(window, GWL_STYLE) & WS_CAPTION) == WS_CAPTION;
}

static MONITORINFO display_of(HWND window)
{
    MONITORINFO display = { .cbSize = sizeof display };
    GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY), &display);
    return display;
}

static BOOL covers_display(HWND window)
{
    RECT place, both;
    MONITORINFO display = display_of(window);
    return GetWindowRect(window, &place) && IntersectRect(&both, &place, &display.rcMonitor) && EqualRect(&both, &display.rcMonitor);
}

/* A layer over other windows, such as the display of a chat program, is no game. */
static BOOL is_in_full_screen(HWND window)
{
    LONG extra = GetWindowLongW(window, GWL_EXSTYLE);
    return IsWindowVisible(window) && !IsIconic(window) && !has_title_bar(window)
        && !(extra & (WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE)) && covers_display(window);
}

static BOOL CALLBACK find_full_screen(HWND window, LPARAM found)
{
    if (!is_in_full_screen(window)) return TRUE;
    *(HWND *)found = window;
    return FALSE;
}

static BOOL is_window_within(HWND window, DWORD patience)
{
    ULONGLONG end = GetTickCount64() + patience;
    do {
        Sleep(POLL_MS);
        if (!IsWindow(window)) return FALSE;
        if (has_title_bar(window) && !is_in_full_screen(window)) return TRUE;
    } while (GetTickCount64() < end);
    return FALSE;
}

/* Alt+Enter is how a person asks a game for a window. As messages it reaches only this window, and no other program hears a key.
 * Some games look for Alt in the messages before, so it comes as well. */
static void press_alt_enter(HWND window)
{
    static const struct { UINT message; WPARAM key; DWORD flags; } keys[] = {
        { WM_SYSKEYDOWN, VK_MENU, KF_ALTDOWN },
        { WM_SYSKEYDOWN, VK_RETURN, KF_ALTDOWN },
        { WM_SYSKEYUP, VK_RETURN, KF_ALTDOWN | KF_REPEAT | KF_UP },
        { WM_KEYUP, VK_MENU, KF_REPEAT | KF_UP },
    };
    for (size_t i = 0; i < sizeof keys / sizeof keys[0]; i++) {
        DWORD high = MapVirtualKeyW((UINT)keys[i].key, MAPVK_VK_TO_VSC) | keys[i].flags;
        PostMessageW(window, keys[i].message, keys[i].key, (LPARAM)(1 | (LONG)(high << 16)));
    }
}

/* Has the program changed the display for itself alone? Then it draws for that, and its window is not to be touched. */
static BOOL owns_display(HWND window)
{
    DEVMODEW now = { .dmSize = sizeof now }, usual = { .dmSize = sizeof usual };
    if (GetWindowLongW(window, GWL_EXSTYLE) & WS_EX_TOPMOST) return TRUE;
    return EnumDisplaySettingsW(NULL, ENUM_CURRENT_SETTINGS, &now) && EnumDisplaySettingsW(NULL, ENUM_REGISTRY_SETTINGS, &usual)
        && (now.dmPelsWidth != usual.dmPelsWidth || now.dmPelsHeight != usual.dmPelsHeight);
}

/* In the middle, with the title bar inside the desktop. `width` and `height` are of the whole window; 0: as large as is good. */
static void place_window(HWND window, LONG width, LONG height)
{
    RECT work = display_of(window).rcWork;
    LONG most_wide = (work.right - work.left) * PART / 100, most_high = (work.bottom - work.top) * PART / 100;
    if (!width || width > most_wide || height > most_high) {
        width = most_wide, height = width * 9 / 16;
        if (height > most_high) height = most_high, width = height * 16 / 9;
    }
    SetWindowPos(window, NULL, work.left + (work.right - work.left - width) / 2, work.top + (work.bottom - work.top - height) / 2,
                 width, height, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
}

/* A window as large as the display has its title bar or its lower edge outside. */
static void keep_inside(HWND window)
{
    RECT place, work = display_of(window).rcWork, both;
    if (IsZoomed(window) || !GetWindowRect(window, &place)) return;
    if (IntersectRect(&both, &place, &work) && EqualRect(&both, &place)) return;
    if (GetWindowLongW(window, GWL_STYLE) & WS_THICKFRAME) {
        place_window(window, place.right - place.left, place.bottom - place.top);
        return;
    }
    /* Its size is the program's own business. The title bar matters more than the lower edge. */
    LONG x = place.left - (place.right > work.right ? place.right - work.right : 0);
    LONG y = place.top - (place.bottom > work.bottom ? place.bottom - work.bottom : 0);
    SetWindowPos(window, NULL, x < work.left ? work.left : x, y < work.top ? work.top : y, 0, 0,
                 SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
}

/* Asks the program that covers the display to go into a window, and gives it one when it does not know how. */
int to_window(void)
{
    HWND window = NULL;
    EnumWindows(find_full_screen, (LPARAM)&window);
    if (!window) {
        puts("nothing covers the display");
        return EXIT_NOTHING_TO_DO;
    }
    DWORD_PTR ignored;
    if (!SendMessageTimeoutW(window, WM_NULL, 0, 0, SMTO_NORMAL, ANSWERS_WITHIN_MS, &ignored) || !is_in_full_screen(window)) {
        puts("the program is busy, or has changed by itself");
        return EXIT_NOTHING_TO_DO;
    }
    LONG style = GetWindowLongW(window, GWL_STYLE);
    press_alt_enter(window);
    BOOL obeyed = is_window_within(window, OBEYS_WITHIN_MS), forced = FALSE;
    if (!obeyed && is_in_full_screen(window) && !owns_display(window)) {
        SetWindowLongW(window, GWL_STYLE, (style & ~(LONG)WS_POPUP) | WS_OVERLAPPEDWINDOW);
        place_window(window, 0, 0);
        forced = is_window_within(window, SETTLED_MS);
        /* Half of a change is worse than none. */
        if (!forced && IsWindow(window) && has_title_bar(window)) SetWindowLongW(window, GWL_STYLE, style);
    }
    Sleep(SETTLED_MS);
    if ((obeyed || forced) && IsWindow(window) && has_title_bar(window) && !is_in_full_screen(window)) {
        keep_inside(window);
        puts(obeyed ? "it went into a window" : "it was given a window");
        return EXIT_DONE;
    }
    if (!IsWindow(window)) {
        puts("it has gone");
        return EXIT_NOTHING_TO_DO;
    }
    puts("it stays in full screen");
    return EXIT_STAYS;
}

/* macOS tells the release of a key only to the app in front. Who lets go of a key after a change to another app leaves it held
 * for Windows, and a game that looks at the keys goes on running when the person comes back. While no Windows window is in front,
 * nobody can hold a key for one. */
int let_go(void)
{
    int count = 0;
    for (UINT key = VK_BACK; key < 0xFF; key++) {
        HWND front = GetForegroundWindow();
        if (front && front != GetDesktopWindow()) {
            puts("a window is in front");
            return EXIT_NOTHING_TO_DO;
        }
        /* The common ones follow from those of the left and the right side. */
        if (key == VK_SHIFT || key == VK_CONTROL || key == VK_MENU || !(GetAsyncKeyState((int)key) & 0x8000)) continue;
        UINT code = MapVirtualKeyW(key, MAPVK_VK_TO_VSC_EX);
        INPUT up = { .type = INPUT_KEYBOARD, .ki = { .wVk = (WORD)key, .wScan = LOBYTE(code), .dwFlags = KEYEVENTF_KEYUP } };
        if (HIBYTE(code)) up.ki.dwFlags |= KEYEVENTF_EXTENDEDKEY;
        SendInput(1, &up, sizeof up);
        count++;
    }
    printf("keys let go: %d\n", count);
    return EXIT_DONE;
}
