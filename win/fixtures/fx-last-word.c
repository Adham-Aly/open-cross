/* fx-last-word: a program that saves its settings when it closes, as many do, and is gone in the same moment.
 *
 * Usage: fx-last-word.exe <ms> <text>
 * Shows a window that long. Then it writes the text into HKEY_CURRENT_USER\Software\Fx Last Word, value "word", and ends.
 * Prints "fx-last-word: wrote <text>", or "fx-last-word: cannot write (error 5)".
 */
#include "fx-window.h"

int wmain(int argc, wchar_t **argv)
{
    if (argc != 3) {
        say(L"fx-last-word: needs a time and a text");
        return ERROR_INVALID_PARAMETER;
    }
    open_window(L"Fx Last Word");
    for (ULONGLONG end = GetTickCount64() + number(argv[1]); GetTickCount64() < end; Sleep(20)) handle_messages();
    LSTATUS error = RegSetKeyValueW(HKEY_CURRENT_USER, L"Software\\Fx Last Word", L"word", REG_SZ, argv[2],
                                    (DWORD)((wcslen(argv[2]) + 1) * sizeof *argv[2]));
    if (error) say(L"fx-last-word: cannot write (error %ld)", (long)error);
    else say(L"fx-last-word: wrote %ls", argv[2]);
    ExitProcess((UINT)error);
}
