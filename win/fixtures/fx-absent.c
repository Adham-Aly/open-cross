/* A DLL of ours. The Makefile gives it the name and the text that its answer has. */
#include "fx.h"

__declspec(dllexport) const wchar_t *FX_EXPORT(void);

const wchar_t *FX_EXPORT(void)
{
    return FX_ANSWER;
}
