/* fx-crash-on: works on some graphics and crashes on others, right after it has started Direct3D 11.
 *
 * Usage: fx-crash-on.exe <graphics>...     dxmt, wined3d or mullion; "all" stands for each of them
 * Prints: "fx-crash-on: runs on <graphics>". On one of those named it writes to address 0x10 (0xC0000005), else it draws into
 * a window until somebody closes it.
 */
#include "fx-graphics.h"

int wmain(int argc, wchar_t **argv)
{
    const wchar_t *on = graphics();
    say(L"fx-crash-on: runs on %ls", on);
    if (fails_on(on, argc, argv, 1)) *(volatile int *)0x10 = 1;
    return draw(open_window(L"Fx Crash On"));
}
