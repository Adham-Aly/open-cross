/* What all test programs share: output, numbers and paths. Everything is Unicode, and output is UTF-8. */
#ifndef FX_H
#define FX_H

#include <windows.h>

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#if defined(__i386__)
#define FX_ARCH L"x86"
#elif defined(__x86_64__)
#define FX_ARCH L"x64"
#elif defined(__aarch64__)
#define FX_ARCH L"arm64"
#endif

/* Long enough for every path the fixtures make. Longer ones are cut, and then the call that uses them fails. */
#define FX_PATH 2048
#define FX_FORMAT __attribute__((format(wprintf, 1, 2)))
#define UNUSED __attribute__((unused))

/* Writes one line to standard output in one piece, also from programs without a console. */
static UNUSED void say(const wchar_t *format, ...)
{
    wchar_t text[FX_PATH * 2];
    char bytes[FX_PATH * 6];
    DWORD written;
    va_list args;
    va_start(args, format);
    int length = _vsnwprintf(text, ARRAYSIZE(text) - 1, format, args);
    va_end(args);
    if (length < 0) length = ARRAYSIZE(text) - 1;
    text[length] = L'\n';
    int size = WideCharToMultiByte(CP_UTF8, 0, text, length + 1, bytes, sizeof bytes, NULL, NULL);
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), bytes, (DWORD)size, &written, NULL);
}

/* A formatted path in one of a few buffers that are used in turn. */
static UNUSED wchar_t *path_of(const wchar_t *format, ...)
{
    static wchar_t buffers[8][FX_PATH];
    static LONG next;
    wchar_t *path = buffers[(ULONG)InterlockedIncrement(&next) % ARRAYSIZE(buffers)];
    va_list args;
    va_start(args, format);
    _vsnwprintf(path, FX_PATH - 1, format, args);
    va_end(args);
    path[FX_PATH - 1] = 0;
    return path;
}

/* Decimal, negative or 0x numbers. Anything else ends the program, so that a wrong test does not pass unseen. */
static UNUSED DWORD number(const wchar_t *text)
{
    wchar_t *end = NULL;
    long long value = text ? wcstoll(text, &end, 0) : 0;
    if (!text || end == text || *end || value < -2147483648LL || value > 4294967295LL) {
        say(L"not a number: %ls", text ? text : L"(nothing)");
        ExitProcess(ERROR_INVALID_PARAMETER);
    }
    return (DWORD)value;
}

#endif
