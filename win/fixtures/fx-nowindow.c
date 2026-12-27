/* fx-nowindow: a windowed program (by its header) that ends without ever showing a window.
 *
 * Prints: "fx-nowindow: ending without a window".
 */
#include "fx.h"

int wmain(void)
{
    say(L"fx-nowindow: ending without a window");
    return 0;
}
