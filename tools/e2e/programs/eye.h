/* What hands.exe and the library it loads into a game share. */
#include <windows.h>

#define EYE_MAP L"opencross-eye"
#define EYE_PICTURE L"C:\\opencross\\picture.bmp"

enum { EYE_NOTHING, EYE_WANTED, EYE_TAKING, EYE_TAKEN, EYE_FAILED };

struct eye {
    volatile LONG open; /* the library is ready */
    volatile LONG frames;
    volatile LONG longest; /* wait for a frame, in microseconds; whoever reads it sets it back to 0 */
    volatile LONG picture; /* one of the above */
    volatile LONG sounds;  /* pieces of sound handed to the sound device */
    volatile LONG audible; /* those of them that are not silence */
    volatile POINT pointer; /* where the game finds the pointer. Wine would tell it where the Mac's is. */
};

/* Input as if from a person. SendInput would do, but with it Wine also moves the Mac's own pointer. This is how Wine's Mac
 * driver hands over what a person does, from include/ntuser.h of the engine's Wine: it moves nothing outside the Windows
 * session. */
static inline void as_a_person(HWND window, INPUT *input)
{
    typedef ULONG_PTR(WINAPI * call_window)(HWND, DWORD_PTR, DWORD);
    enum { SEND_HARDWARE_INPUT = 26 };
    struct {
        UINT flags;
        const INPUT *input;
        LPARAM more;
    } hardware = { 0, input, 0 };
    static call_window call;
    if (!call) call = (call_window)(void *)GetProcAddress(LoadLibraryW(L"win32u.dll"), "NtUserCallHwndParam");
    call(window, (DWORD_PTR)&hardware, SEND_HARDWARE_INPUT);
}
