/* Controllers: every way a game looks for one. No device needed. */
#define INITGUID
#define COBJMACROS
#define DIRECTINPUT_VERSION 0x0800
#include <windows.h>
#include <dinput.h>
#include <xinput.h>
#include <setupapi.h>
#include <mmsystem.h>
#include <stdio.h>
static BOOL CALLBACK found(const DIDEVICEINSTANCEW *d, void *n) { printf("  dinput: '%ls' type %08lx\n", d->tszInstanceName, d->dwDevType); ++*(int *)n; return DIENUM_CONTINUE; }
int main(void)
{
    static const char *dlls[] = {"xinput1_1.dll", "xinput1_2.dll", "xinput1_3.dll", "xinput1_4.dll", "xinput9_1_0.dll"};
    for (int i = 0; i < 5; i++) {
        HMODULE m = LoadLibraryA(dlls[i]);
        DWORD(WINAPI * get)(DWORD, XINPUT_STATE *) = m ? (void *)GetProcAddress(m, "XInputGetState") : NULL;
        printf("%s:", dlls[i]);
        if (!get) { printf(" missing (%lu)\n", GetLastError()); continue; }
        for (DWORD p = 0; p < 4; p++) { XINPUT_STATE s; printf(" pad%lu=%lu", p, get(p, &s)); }
        printf(" (1167 = not connected)\n");
    }
    IDirectInput8W *di;
    HRESULT hr = DirectInput8Create(GetModuleHandleW(0), 0x0800, &IID_IDirectInput8W, (void **)&di, 0);
    printf("DirectInput8Create=%08lx\n", hr);
    if (!hr) {
        int n = 0; hr = IDirectInput8_EnumDevices(di, DI8DEVCLASS_GAMECTRL, found, &n, DIEDFL_ATTACHEDONLY); printf("game controllers=%d hr=%08lx\n", n, hr);
        n = 0; hr = IDirectInput8_EnumDevices(di, DI8DEVCLASS_ALL, found, &n, DIEDFL_ATTACHEDONLY); printf("all input devices=%d hr=%08lx\n", n, hr);
    }
    GUID hid = {0x4d1e55b2, 0xf16f, 0x11cf, {0x88, 0xcb, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30}};
    HDEVINFO set = SetupDiGetClassDevsW(&hid, 0, 0, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
    SP_DEVICE_INTERFACE_DATA d = {sizeof d}; int n = 0;
    while (SetupDiEnumDeviceInterfaces(set, 0, &hid, n, &d)) n++;
    printf("HID interfaces=%d\n", n);
    JOYINFO j; printf("winmm joyGetNumDevs=%u joyGetPos(0)=%u\n", joyGetNumDevs(), joyGetPos(0, &j));
    return 0;
}
