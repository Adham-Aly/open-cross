/* Does a program count as it asked to, also after Windows has called back into it?
 *
 *   numbers     For each kind of arithmetic a program can ask for, each work it may have done before and each way in which
 *               Windows calls back: is the arithmetic right when the program asks for its kind again, as games do many times
 *               for each picture? Ends with `numbers: N wrong`, and with how often it was wrong before the program asked again,
 *               for the usual kind, which most programs never change, and for the others.
 *
 * With Mach9 up to 0.9.0 a callback leaves the thread with another kind of arithmetic, see `afp` in engines.toml. */
#include <windows.h>
#include <stdio.h>
#include <xmmintrin.h>

#define TIMES 100

static volatile float zero = 0, one = 1, three = 3, huge = 3e38f, smallest_normal = 1.17549435e-38f, half = 0.5f, sink;
static volatile int whole;

/* Each leaves its trace in the processor's status, as the work of any program does. */
static void nothing(void) {}
static void no_result(void) { sink = zero / zero; }
static void too_large(void) { whole = _mm_cvttss_si32(_mm_set_ss(huge)); }
static void by_zero(void) { sink = one / zero; }
static void overflow(void) { sink = huge * huge; }
static void inexact(void) { sink = one / three; }
static void everything(void) { no_result(); by_zero(); overflow(); sink = smallest_normal * smallest_normal; inexact(); }

static BOOL CALLBACK monitor(HMONITOR m, HDC dc, RECT *place, LPARAM l) { return TRUE; }
static LRESULT CALLBACK proc(HWND w, UINT m, WPARAM a, LPARAM b) { return DefWindowProcW(w, m, a, b); }
static HWND window;

static void no_callback(void) {}
static void one_callback(void) { EnumDisplayMonitors(NULL, NULL, monitor, 0); }
static void window_stays(void) { SetWindowPos(window, NULL, 0, 0, 200, 200, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE); }
static void window_changes(void)
{
    static int size;
    size ^= 1;
    SetWindowPos(window, NULL, 0, 0, 200 + size, 200, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
}

/* 1: the smallest numbers count as zero. 2: results that small become zero. 4, 8, 12: rounds down, up, toward zero. */
static __attribute__((noinline)) int arithmetic(void)
{
    volatile float smallest, product = smallest_normal * half, up = one + 1e-10f, down = -one - 1e-10f;
    int found = 0;
    *(volatile unsigned *)&smallest = 1;
    if (!(zero < smallest)) found |= 1;
    if (!*(volatile unsigned *)&product) found |= 2;
    if (up > 1) found |= 8;
    else if (down < -1) found |= 4;
    else if (one - 1e-10f < 1) found |= 12;
    return found;
}

int main(void)
{
    static const struct { const char *name; unsigned control; int arithmetic; } kinds[] = {
        { "usual", 0x1f80, 0 }, { "small is zero", 0x9fc0, 3 }, { "down", 0x3f80, 4 }, { "up", 0x5f80, 8 }, { "toward zero", 0x7f80, 12 },
    };
    static const struct { const char *name; void (*work)(void); } works[] = {
        { "nothing", nothing }, { "0/0", no_result }, { "too large", too_large }, { "1/0", by_zero }, { "overflow", overflow },
        { "inexact", inexact }, { "everything", everything },
    };
    static const struct { const char *name; void (*call)(void); } calls[] = {
        { "no callback", no_callback }, { "one callback", one_callback }, { "the window stays", window_stays },
        { "the window changes", window_changes },
    };
    WNDCLASSW class = { .lpfnWndProc = proc, .hInstance = GetModuleHandleW(NULL), .lpszClassName = L"numbers" };
    int wrong = 0, before[2] = { 0 }, all[2] = { 0 };

    RegisterClassW(&class);
    window = CreateWindowW(class.lpszClassName, L"numbers", WS_OVERLAPPEDWINDOW, 0, 0, 200, 200, NULL, NULL, class.hInstance, NULL);
    for (int k = 0; k < ARRAYSIZE(kinds); k++)
        for (int c = 0; c < ARRAYSIZE(calls); c++)
            for (int w = 0; w < ARRAYSIZE(works); w++) {
                int bad = 0, found = 0;
                /* Often, because the emulator also sets things right while it translates code for the first time. */
                for (int i = 0; i < TIMES; i++) {
                    int now;
                    _mm_setcsr(kinds[k].control);
                    works[w].work();
                    calls[c].call();
                    all[k > 0]++;
                    if (arithmetic() != kinds[k].arithmetic) before[k > 0]++;
                    _mm_setcsr(kinds[k].control);
                    now = arithmetic();
                    if (now != kinds[k].arithmetic) bad++, found = now;
                }
                _mm_setcsr(0x1f80);
                if (bad) wrong++, printf("wrong: %s, %s, %s: %d of %d, %d\n", kinds[k].name, calls[c].name, works[w].name, bad, TIMES, found);
            }
    DestroyWindow(window);
    printf("numbers: %d wrong; before it asked again: usual %d of %d, others %d of %d\n", wrong, before[0], all[0], before[1], all[1]);
    return wrong != 0;
}
