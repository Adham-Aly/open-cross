/* Everything a game can ask about the keyboard and controllers, without a window: what is there, and what is held down although
 * nobody touches anything.
 *
 *   input <seconds> [behind | front [cover | hold]]
 *
 * It looks once a second for so long. Controllers may be found only after a moment. `behind` and `front` show a window, which
 * hears the keyboard and the mouse as well; the second takes the front. With `cover` it fills the whole screen without a title
 * bar after three seconds, as games do that apply their own settings. With `hold` Down is pressed after three seconds, and then
 * the desktop comes to the front without a release: so it is when a person turns to another Mac app while holding a key.
 *
 * Each line starts with the interface. A line with HELD is something a game takes for a pressed key, button or direction. What
 * anybody types is not told: only arrows and modifiers are named, every other key is "another key". */
#define COBJMACROS
#define DIRECTINPUT_VERSION 0x0800
#define WIDL_using_Windows_Foundation
#define WIDL_using_Windows_Foundation_Collections
#define WIDL_using_Windows_Gaming_Input
#include <initguid.h>
#include <windows.h>
#include <dinput.h>
#include <xinput.h>
#include <mmsystem.h>
#include <setupapi.h>
#include <hidsdi.h>
#include <hidpi.h>
#include <roapi.h>
#include <winstring.h>
#include <windows.gaming.input.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

/* So far a direction has to be from the middle before games act on it. */
#define TOUCHED 0.25
#define MOST 16

static int held;

static const char *mark(int is_held)
{
    held += is_held != 0;
    return is_held ? "  HELD" : "";
}

/* ---- keyboard ---- */

static void keyboard(IDirectInput8W *di)
{
    static IDirectInputDevice8W *device;
    BYTE state[256] = {0};
    for (int key = 1; key < 256; key++)
        if (GetAsyncKeyState(key) & 0x8000) printf("GetAsyncKeyState: key %02x%s\n", key, mark(1));
    GetKeyState(0);
    if (GetKeyboardState(state))
        for (int key = 1; key < 256; key++)
            if (state[key] & 0x80) printf("GetKeyboardState: key %02x%s\n", key, mark(1));
    if (!di) return;
    if (!device) {
        if (FAILED(IDirectInput8_CreateDevice(di, &GUID_SysKeyboard, &device, NULL))) return;
        IDirectInputDevice8_SetDataFormat(device, &c_dfDIKeyboard);
        IDirectInputDevice8_SetCooperativeLevel(device, GetDesktopWindow(), DISCL_BACKGROUND | DISCL_NONEXCLUSIVE);
        IDirectInputDevice8_Acquire(device);
    }
    memset(state, 0, sizeof state);
    IDirectInputDevice8_Poll(device);
    if (SUCCEEDED(IDirectInputDevice8_GetDeviceState(device, sizeof state, state)))
        for (int key = 1; key < 256; key++)
            if (state[key] & 0x80) printf("DirectInput keyboard: key %02x%s\n", key, mark(1));
}

/* ---- XInput ---- */

static double part(int value) { return value / 32768.0; }

static void xinput(void)
{
    static const char *const dlls[] = {"xinput1_1.dll", "xinput1_2.dll", "xinput1_3.dll", "xinput1_4.dll", "xinput9_1_0.dll"};
    for (int i = 0; i < 5; i++) {
        HMODULE dll = LoadLibraryA(dlls[i]);
        DWORD(WINAPI * get)(DWORD, XINPUT_STATE *) = dll ? (void *)GetProcAddress(dll, "XInputGetState") : NULL;
        if (!get) {
            printf("XInput: %s is missing\n", dlls[i]);
            continue;
        }
        for (DWORD pad = 0; pad < 4; pad++) {
            XINPUT_STATE s = {0};
            if (get(pad, &s)) continue;
            XINPUT_GAMEPAD *g = &s.Gamepad;
            int touched = g->wButtons || g->bLeftTrigger > 63 || g->bRightTrigger > 63 || fabs(part(g->sThumbLX)) > TOUCHED ||
                          fabs(part(g->sThumbLY)) > TOUCHED || fabs(part(g->sThumbRX)) > TOUCHED || fabs(part(g->sThumbRY)) > TOUCHED;
            printf("XInput: %s pad %lu buttons %04x triggers %d %d left %d %d right %d %d%s\n", dlls[i], pad, g->wButtons,
                   g->bLeftTrigger, g->bRightTrigger, g->sThumbLX, g->sThumbLY, g->sThumbRX, g->sThumbRY, mark(touched));
        }
    }
}

/* ---- DirectInput ---- */

struct stick {
    IDirectInputDevice8W *device;
    DIDEVICEINSTANCEW about;
};
static struct stick sticks[MOST];
static int stick_count;

static BOOL CALLBACK found(const DIDEVICEINSTANCEW *about, void *context)
{
    IDirectInput8W *di = context;
    struct stick *s = &sticks[stick_count];
    DIPROPRANGE range = {{sizeof range, sizeof(DIPROPHEADER), 0, DIPH_DEVICE}, -32768, 32767};
    if (FAILED(IDirectInput8_CreateDevice(di, &about->guidInstance, &s->device, NULL))) return DIENUM_CONTINUE;
    s->about = *about;
    IDirectInputDevice8_SetDataFormat(s->device, &c_dfDIJoystick2);
    IDirectInputDevice8_SetCooperativeLevel(s->device, GetDesktopWindow(), DISCL_BACKGROUND | DISCL_NONEXCLUSIVE);
    IDirectInputDevice8_SetProperty(s->device, DIPROP_RANGE, &range.diph);
    IDirectInputDevice8_Acquire(s->device);
    return ++stick_count < MOST ? DIENUM_CONTINUE : DIENUM_STOP;
}

static void directinput(IDirectInput8W *di)
{
    for (int i = 0; i < stick_count; i++) IDirectInputDevice8_Release(sticks[i].device);
    stick_count = 0;
    IDirectInput8_EnumDevices(di, DI8DEVCLASS_GAMECTRL, found, di, DIEDFL_ATTACHEDONLY);
    for (int i = 0; i < stick_count; i++) {
        DIJOYSTATE2 s = {0};
        DIDEVCAPS caps = {sizeof caps};
        IDirectInputDevice8_GetCapabilities(sticks[i].device, &caps);
        IDirectInputDevice8_Poll(sticks[i].device);
        HRESULT hr = IDirectInputDevice8_GetDeviceState(sticks[i].device, sizeof s, &s);
        LONG axes[] = {s.lX, s.lY, s.lZ, s.lRx, s.lRy, s.lRz, s.rglSlider[0], s.rglSlider[1]};
        int touched = 0;
        printf("DirectInput: \"%ls\" type %08lx product %08lx axes %lu buttons %lu hats %lu hr %08lx:", sticks[i].about.tszProductName,
               sticks[i].about.dwDevType, sticks[i].about.guidProduct.Data1, caps.dwAxes, caps.dwButtons, caps.dwPOVs, hr);
        for (int a = 0; a < 8; a++) printf(" %ld", axes[a]);
        for (int a = 0; a < 8; a++) touched |= axes[a] && fabs(part(axes[a])) > TOUCHED;
        for (int b = 0; b < 128; b++)
            if (s.rgbButtons[b] & 0x80) printf(" button%d", b), touched = 1;
        for (DWORD h = 0; h < caps.dwPOVs && h < 4; h++)
            if (LOWORD(s.rgdwPOV[h]) != 0xffff) printf(" hat%lu=%lu", h, s.rgdwPOV[h]), touched = 1;
        printf("%s\n", mark(touched));
    }
}

/* ---- the oldest one ---- */

static void winmm(void)
{
    for (UINT i = 0; i < joyGetNumDevs(); i++) {
        JOYINFOEX info = {sizeof info, JOY_RETURNALL};
        JOYCAPSW caps = {0};
        if (joyGetPosEx(i, &info)) continue;
        joyGetDevCapsW(i, &caps, sizeof caps);
        double x = (info.dwXpos - 32767.5) / 32767.5, y = (info.dwYpos - 32767.5) / 32767.5;
        int touched = fabs(x) > TOUCHED || fabs(y) > TOUCHED || info.dwButtons || info.dwPOV != JOY_POVCENTERED;
        printf("winmm: %u \"%ls\" %04x:%04x axes %u of %u buttons %u: %lu %lu %lu %lu %lu %lu buttons %lx hat %lu%s\n", i, caps.szPname, caps.wMid,
               caps.wPid, caps.wNumAxes, caps.wMaxAxes, caps.wNumButtons, info.dwXpos, info.dwYpos, info.dwZpos, info.dwRpos, info.dwUpos, info.dwVpos,
               info.dwButtons, info.dwPOV, mark(touched));
    }
}

/* ---- raw input and HID ---- */

static void raw(void)
{
    RAWINPUTDEVICELIST list[64];
    UINT count = 64;
    UINT got = GetRawInputDeviceList(list, &count, sizeof *list);
    for (UINT i = 0; got != (UINT)-1 && i < got; i++) {
        RID_DEVICE_INFO info = {sizeof info};
        WCHAR name[260] = {0};
        UINT size = sizeof info, length = 260;
        GetRawInputDeviceInfoW(list[i].hDevice, RIDI_DEVICEINFO, &info, &size);
        GetRawInputDeviceInfoW(list[i].hDevice, RIDI_DEVICENAME, name, &length);
        if (info.dwType == RIM_TYPEHID)
            printf("raw input: HID %04lx:%04lx usage %02x:%02x %ls\n", info.hid.dwVendorId, info.hid.dwProductId, info.hid.usUsagePage,
                   info.hid.usUsage, name);
        else
            printf("raw input: %s %ls\n", info.dwType == RIM_TYPEMOUSE ? "mouse" : "keyboard", name);
    }
}

static void describe_hid(const WCHAR *path)
{
    HANDLE file = CreateFileW(path, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    HIDD_ATTRIBUTES about = {sizeof about};
    PHIDP_PREPARSED_DATA data = NULL;
    HIDP_CAPS caps = {0};
    WCHAR product[128] = {0};
    if (file == INVALID_HANDLE_VALUE) {
        printf("HID: cannot open %ls: %lu\n", path, GetLastError());
        return;
    }
    HidD_GetAttributes(file, &about);
    HidD_GetProductString(file, product, sizeof product);
    if (HidD_GetPreparsedData(file, &data)) HidP_GetCaps(data, &caps);
    printf("HID: \"%ls\" %04x:%04x usage %02x:%02x report %u buttons %u values %u\n", product, about.VendorID, about.ProductID, caps.UsagePage, caps.Usage,
           caps.InputReportByteLength, caps.NumberInputButtonCaps, caps.NumberInputValueCaps);
    if (data) {
        HIDP_VALUE_CAPS values[64];
        USHORT count = 64;
        HidP_GetValueCaps(HidP_Input, values, &count, data);
        for (USHORT i = 0; i < count; i++)
            printf("HID:   value %02x:%02x logical %ld..%ld physical %ld..%ld bits %u\n", values[i].UsagePage, values[i].NotRange.Usage, values[i].LogicalMin,
                   values[i].LogicalMax, values[i].PhysicalMin, values[i].PhysicalMax, values[i].BitSize);
        HidD_FreePreparsedData(data);
    }
    if (caps.InputReportByteLength) {
        BYTE *report = calloc(1, caps.InputReportByteLength);
        OVERLAPPED wait = {.hEvent = CreateEventW(NULL, TRUE, FALSE, NULL)};
        DWORD length = 0;
        ReadFile(file, report, caps.InputReportByteLength, NULL, &wait);
        if (WaitForSingleObject(wait.hEvent, 300) == WAIT_OBJECT_0 && GetOverlappedResult(file, &wait, &length, FALSE)) {
            printf("HID:   report:");
            for (DWORD i = 0; i < length; i++) printf(" %02x", report[i]);
            printf("\n");
        } else {
            CancelIo(file);
            printf("HID:   no report within 0.3 s\n");
        }
        CloseHandle(wait.hEvent);
        free(report);
    }
    CloseHandle(file);
}

static void hid(void)
{
    GUID class;
    HidD_GetHidGuid(&class);
    HDEVINFO set = SetupDiGetClassDevsW(&class, NULL, NULL, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
    SP_DEVICE_INTERFACE_DATA item = {sizeof item};
    int count = 0;
    for (; SetupDiEnumDeviceInterfaces(set, NULL, &class, count, &item); count++) {
        char buffer[sizeof(SP_DEVICE_INTERFACE_DETAIL_DATA_W) + 520 * sizeof(WCHAR)];
        SP_DEVICE_INTERFACE_DETAIL_DATA_W *detail = (void *)buffer;
        detail->cbSize = sizeof *detail;
        if (SetupDiGetDeviceInterfaceDetailW(set, &item, detail, sizeof buffer, NULL, NULL)) describe_hid(detail->DevicePath);
    }
    SetupDiDestroyDeviceInfoList(set);
    printf("HID: %d interfaces\n", count);
}

/* ---- Windows.Gaming.Input ---- */

static HRESULT factory(const WCHAR *name, const IID *iid, void **out)
{
    HSTRING text;
    HRESULT hr = WindowsCreateString(name, wcslen(name), &text);
    if (SUCCEEDED(hr)) hr = RoGetActivationFactory(text, iid, out);
    return hr;
}

static void gaming_input(void)
{
    static IGamepadStatics *pads;
    static IRawGameControllerStatics *controllers;
    static int asked;
    UINT32 count = 0;
    if (!asked++) {
        HRESULT a = factory(L"Windows.Gaming.Input.Gamepad", &IID_IGamepadStatics, (void **)&pads);
        HRESULT b = factory(L"Windows.Gaming.Input.RawGameController", &IID_IRawGameControllerStatics, (void **)&controllers);
        printf("Windows.Gaming.Input: Gamepad %08lx RawGameController %08lx\n", a, b);
    }
    IVectorView_Gamepad *all = NULL;
    if (pads && SUCCEEDED(IGamepadStatics_get_Gamepads(pads, &all))) {
        IVectorView_Gamepad_get_Size(all, &count);
        for (UINT32 i = 0; i < count; i++) {
            IGamepad *pad = NULL;
            GamepadReading r = {0};
            if (FAILED(IVectorView_Gamepad_GetAt(all, i, &pad))) continue;
            HRESULT hr = IGamepad_GetCurrentReading(pad, &r);
            int touched = r.Buttons || r.LeftTrigger > TOUCHED || r.RightTrigger > TOUCHED || fabs(r.LeftThumbstickX) > TOUCHED ||
                          fabs(r.LeftThumbstickY) > TOUCHED || fabs(r.RightThumbstickX) > TOUCHED || fabs(r.RightThumbstickY) > TOUCHED;
            printf("Windows.Gaming.Input: pad %u hr %08lx buttons %x triggers %.2f %.2f left %.2f %.2f right %.2f %.2f%s\n", i, hr, r.Buttons,
                   r.LeftTrigger, r.RightTrigger, r.LeftThumbstickX, r.LeftThumbstickY, r.RightThumbstickX, r.RightThumbstickY, mark(touched));
            IGamepad_Release(pad);
        }
        IVectorView_Gamepad_Release(all);
    }
    IVectorView_RawGameController *list = NULL;
    if (controllers && SUCCEEDED(IRawGameControllerStatics_get_RawGameControllers(controllers, &list))) {
        IVectorView_RawGameController_get_Size(list, &count);
        for (UINT32 i = 0; i < count; i++) {
            IRawGameController *c = NULL;
            INT32 axes = 0, buttons = 0, switches = 0;
            UINT16 vendor = 0, product = 0;
            if (FAILED(IVectorView_RawGameController_GetAt(list, i, &c))) continue;
            IRawGameController_get_AxisCount(c, &axes);
            IRawGameController_get_ButtonCount(c, &buttons);
            IRawGameController_get_SwitchCount(c, &switches);
            IRawGameController_get_HardwareVendorId(c, &vendor);
            IRawGameController_get_HardwareProductId(c, &product);
            DOUBLE *axis = calloc(axes + 1, sizeof *axis);
            boolean *button = calloc(buttons + 1, 1);
            GameControllerSwitchPosition *at = calloc(switches + 1, sizeof *at);
            UINT64 time;
            HRESULT hr = IRawGameController_GetCurrentReading(c, buttons, button, switches, at, axes, axis, &time);
            int touched = 0;
            printf("Windows.Gaming.Input: controller %u %04x:%04x hr %08lx axes %d:", i, vendor, product, hr, axes);
            for (int a = 0; a < axes; a++) printf(" %.2f", axis[a]), touched |= fabs(axis[a] - 0.5) * 2 > TOUCHED;
            printf(" buttons %d:", buttons);
            for (int b = 0; b < buttons; b++)
                if (button[b]) printf(" %d", b), touched = 1;
            printf(" switches %d:", switches);
            for (int s = 0; s < switches; s++) printf(" %d", at[s]), touched |= at[s] != 0;
            printf("%s\n", mark(touched));
            free(axis), free(button), free(at);
            IRawGameController_Release(c);
        }
        IVectorView_RawGameController_Release(list);
    }
}

/* ---- a window ---- */

static ULONGLONG begun;

static double now(void) { return (GetTickCount64() - begun) / 1000.0; }

static const char *name_of(int key)
{
    static char text[16];
    switch (key) {
    case VK_LEFT: return "Left";
    case VK_RIGHT: return "Right";
    case VK_UP: return "Up";
    case VK_DOWN: return "Down";
    case VK_SHIFT: case VK_LSHIFT: case VK_RSHIFT: return "Shift";
    case VK_CONTROL: case VK_LCONTROL: case VK_RCONTROL: return "Control";
    case VK_MENU: case VK_LMENU: case VK_RMENU: return "Alt";
    case VK_LWIN: case VK_RWIN: return "Windows";
    case VK_CAPITAL: return "Caps Lock";
    case VK_NUMLOCK: return "Num Lock";
    case VK_LBUTTON: return "left button";
    case VK_RBUTTON: return "right button";
    case 0: return "no key";
    }
    snprintf(text, sizeof text, "another key");
    return text;
}

static void look(void)
{
    static BYTE async_before[256], state_before[256];
    BYTE state[256] = {0};
    GetKeyState(0);
    GetKeyboardState(state);
    for (int key = 1; key < 256; key++) {
        BYTE down = (GetAsyncKeyState(key) & 0x8000) != 0;
        if (down != async_before[key]) printf("%6.2f GetAsyncKeyState: %s %s\n", now(), name_of(key), down ? "DOWN" : "up");
        if ((state[key] ^ state_before[key]) & 0x80) printf("%6.2f GetKeyboardState: %s %s\n", now(), name_of(key), state[key] & 0x80 ? "DOWN" : "up");
        async_before[key] = down, state_before[key] = state[key];
    }
}

static LRESULT CALLBACK heard(HWND window, UINT message, WPARAM w, LPARAM l)
{
    switch (message) {
    case WM_KEYDOWN: case WM_KEYUP: case WM_SYSKEYDOWN: case WM_SYSKEYUP:
        printf("%6.2f message %s: %s%s\n", now(), message & 1 ? "up" : "DOWN", name_of(w), !(message & 1) && l & 0x40000000 ? " again" : "");
        break;
    case WM_INPUT: {
        RAWINPUT input;
        UINT size = sizeof input;
        if (GetRawInputData((HRAWINPUT)l, RID_INPUT, &input, &size, sizeof input.header) == (UINT)-1) break;
        if (input.header.dwType == RIM_TYPEMOUSE) {
            RAWMOUSE *m = &input.data.mouse;
            printf("%6.2f raw mouse: by %ld,%ld buttons %x data %d\n", now(), m->lLastX, m->lLastY, m->usButtonFlags, (short)m->usButtonData);
        } else if (input.header.dwType == RIM_TYPEKEYBOARD)
            printf("%6.2f raw input %s: %s device %p\n", now(), input.data.keyboard.Flags & RI_KEY_BREAK ? "up" : "DOWN", name_of(input.data.keyboard.VKey), input.header.hDevice);
        else if (input.header.dwType == RIM_TYPEHID)
            printf("%6.2f raw input: a report of %lu bytes from a controller\n", now(), input.data.hid.dwSizeHid * input.data.hid.dwCount);
        break;
    }
    case WM_MOUSEWHEEL: case WM_MOUSEHWHEEL: printf("%6.2f message %s wheel %d\n", now(), message == WM_MOUSEWHEEL ? "vertical" : "horizontal", GET_WHEEL_DELTA_WPARAM(w)); break;
    case WM_MOUSEMOVE: printf("%6.2f message mouse at %d,%d\n", now(), (short)LOWORD(l), (short)HIWORD(l)); break;
    case WM_ACTIVATE: printf("%6.2f window %s\n", now(), LOWORD(w) ? "active" : "not active"); break;
    case WM_ACTIVATEAPP: printf("%6.2f program %s\n", now(), w ? "active" : "not active"); break;
    case WM_SETFOCUS: printf("%6.2f focus\n", now()); break;
    case WM_KILLFOCUS: printf("%6.2f no focus\n", now()); break;
    case WM_WINDOWPOSCHANGED: {
        WINDOWPOS *p = (WINDOWPOS *)l;
        printf("%6.2f place %d,%d %dx%d flags %x style %08lx\n", now(), p->x, p->y, p->cx, p->cy, p->flags, GetWindowLongW(window, GWL_STYLE));
        break;
    }
    case WM_DESTROY: PostQuitMessage(0); break;
    }
    return DefWindowProcW(window, message, w, l);
}

static HWND make_window(BOOL front)
{
    WNDCLASSW class = {.lpfnWndProc = heard, .hInstance = GetModuleHandleW(NULL), .lpszClassName = L"oc-input", .hbrBackground = GetStockObject(BLACK_BRUSH)};
    RegisterClassW(&class);
    HWND window = CreateWindowExW(0, L"oc-input", L"OpenCross input test", WS_OVERLAPPEDWINDOW, 60, 60, 480, 270, NULL, NULL, class.hInstance, NULL);
    RAWINPUTDEVICE devices[] = {{1, 2, RIDEV_INPUTSINK, window}, {1, 6, RIDEV_INPUTSINK, window}, {1, 4, RIDEV_INPUTSINK, window}, {1, 5, RIDEV_INPUTSINK, window}};
    if (!RegisterRawInputDevices(devices, 4, sizeof *devices)) printf("RegisterRawInputDevices failed: %lu\n", GetLastError());
    ShowWindow(window, front ? SW_SHOW : SW_SHOWNOACTIVATE);
    return window;
}

static void cover_screen(HWND window)
{
    SetWindowLongW(window, GWL_STYLE, WS_POPUP | WS_VISIBLE);
    SetWindowPos(window, HWND_TOP, 0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), SWP_FRAMECHANGED);
}

/* Both as the engine's driver does it. */
static void hold_down(HWND window)
{
    enum { FOREGROUND = 14, HARDWARE_INPUT = 26 };
    typedef ULONG_PTR(WINAPI * call_window)(HWND, DWORD);
    typedef ULONG_PTR(WINAPI * call_window_with)(HWND, DWORD_PTR, DWORD);
    INPUT down = {.type = INPUT_KEYBOARD, .ki = {.wVk = VK_DOWN, .wScan = 0x50, .dwFlags = KEYEVENTF_EXTENDEDKEY}};
    struct { UINT flags; const INPUT *input; LPARAM more; } hardware = {0, &down, 0};
    HMODULE win32u = LoadLibraryW(L"win32u.dll");
    call_window call = (void *)GetProcAddress(win32u, "NtUserCallHwnd");
    call(window, FOREGROUND);
    ((call_window_with)(void *)GetProcAddress(win32u, "NtUserCallHwndParam"))(window, (DWORD_PTR)&hardware, HARDWARE_INPUT);
    call(GetDesktopWindow(), FOREGROUND);
}

int main(int argc, char **argv)
{
    int seconds = argc > 1 ? atoi(argv[1]) : 3, second = -1;
    const char *place = argc > 2 ? argv[2] : "", *then = argc > 3 ? argv[3] : "";
    BOOL front = !strcmp(place, "front"), behind = !strcmp(place, "behind"), cover = !strcmp(then, "cover"), hold = !strcmp(then, "hold");
    HWND window = NULL;
    IDirectInput8W *di = NULL;
    MSG message;
    setvbuf(stdout, NULL, _IONBF, 0);
    begun = GetTickCount64();
    RoInitialize(RO_INIT_MULTITHREADED);
    HRESULT hr = DirectInput8Create(GetModuleHandleW(NULL), DIRECTINPUT_VERSION, &IID_IDirectInput8W, (void **)&di, NULL);
    printf("DirectInput8Create %08lx\n", hr);
    gaming_input();
    if (front || behind) window = make_window(front);
    begun = GetTickCount64();
    while (now() < seconds) {
        while (PeekMessageW(&message, NULL, 0, 0, PM_REMOVE)) {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        look();
        if ((int)now() > second) {
            second = now();
            printf("---- second %d\n", second);
            if (!second || second == seconds - 1) raw(), hid();
            keyboard(di);
            xinput();
            if (di) directinput(di);
            winmm();
            gaming_input();
            if (cover && second == 3) cover_screen(window);
            if (hold && second == 3) hold_down(window);
        }
        Sleep(10);
    }
    printf("input: %d held\n", held);
    return 0;
}
