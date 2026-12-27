/* fx-no-frames: works on some graphics, and on others its window stays without a picture.
 *
 * Usage: fx-no-frames.exe <graphics>...    dxmt, wined3d or mullion; "all" stands for each of them
 * Prints: "fx-no-frames: runs on <graphics>". On one of those named it shows a window, answers messages and never draws. Else it
 * draws until somebody closes the window.
 */
#include "fx-graphics.h"

int wmain(int argc, wchar_t **argv)
{
    const wchar_t *on = graphics();
    say(L"fx-no-frames: runs on %ls", on);
    HWND window = open_window(L"Fx No Frames");
    if (!fails_on(on, argc, argv, 1)) return draw(window);
    while (IsWindow(window)) {
        handle_messages();
        Sleep(10);
    }
    return 0;
}
