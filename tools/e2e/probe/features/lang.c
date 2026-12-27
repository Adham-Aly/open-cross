/* Language: code pages and formats a program sees. */
#include <windows.h>
#include <stdio.h>
int main(void)
{
    wchar_t loc[85], buf[128], sys[85];
    static const char sjis[] = "\x93\xfa\x96\x7b"; /* "Japan" in Shift-JIS */
    SYSTEMTIME st = {2026, 3, 0, 9, 14, 5, 6, 0};
    SetConsoleOutputCP(CP_UTF8);
    GetUserDefaultLocaleName(loc, 85);
    GetSystemDefaultLocaleName(sys, 85);
    printf("ACP=%u OEMCP=%u user=%ls system=%ls uilang=%04x\n", GetACP(), GetOEMCP(), loc, sys, GetUserDefaultUILanguage());
    int n = MultiByteToWideChar(CP_ACP, 0, sjis, -1, buf, 128);
    printf("ansi bytes 93 fa 96 7b -> %d chars: U+%04X U+%04X\n", n - 1, buf[0], buf[1]);
    char out[512];
    GetDateFormatEx(NULL, DATE_SHORTDATE, &st, NULL, buf, 128, NULL);
    WideCharToMultiByte(CP_UTF8, 0, buf, -1, out, 512, 0, 0); printf("short date: %s\n", out);
    GetDateFormatEx(NULL, DATE_LONGDATE, &st, NULL, buf, 128, NULL);
    WideCharToMultiByte(CP_UTF8, 0, buf, -1, out, 512, 0, 0); printf("long date: %s\n", out);
    GetTimeFormatEx(NULL, 0, &st, NULL, buf, 128);
    WideCharToMultiByte(CP_UTF8, 0, buf, -1, out, 512, 0, 0); printf("time: %s\n", out);
    GetNumberFormatEx(NULL, 0, L"1234567.891", NULL, buf, 128);
    WideCharToMultiByte(CP_UTF8, 0, buf, -1, out, 512, 0, 0); printf("number: %s\n", out);
    GetCurrencyFormatEx(NULL, 0, L"1234.5", NULL, buf, 128);
    WideCharToMultiByte(CP_UTF8, 0, buf, -1, out, 512, 0, 0); printf("currency: %s\n", out);
    TIME_ZONE_INFORMATION tz; GetTimeZoneInformation(&tz);
    printf("bias=%ld minutes\n", tz.Bias);
    return 0;
}
