/* What a Windows program needs, and what it must not reach, seen from inside a bottle. Opens no window.
 * One line for each check: `ok <name>` or `BAD <name>: <what happened>`. The exit code is the number of bad ones.
 *
 *   inside.exe files   <hidden Mac file>...    the bottle's drives and the Mac behind \\?\unix
 *   inside.exe shared  <folder> <rw|ro>        a shared folder, as a file dialog or a program would use it
 *   inside.exe media   <shader cache folder>   sound, controllers, fonts, clipboard, Direct3D
 *   inside.exe net     <host>                  names, TCP and TLS with certificate checks
 *   inside.exe link    <address>               opens an address the way programs do
 *   inside.exe threads                         one thread stops another, as .NET does all the time
 *   inside.exe crash                           for the trace in the log
 *   inside.exe wait    <seconds>
 */
#define COBJMACROS
#define INITGUID
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <d3d11.h>
#include <d3d9.h>
#include <dinput.h>
#include <mmdeviceapi.h>
#include <shellapi.h>
#include <stdarg.h>
#include <stdio.h>
#include <winhttp.h>
#include <xinput.h>

static int bad;

static void check(BOOL good, const char *name, const char *format, ...)
{
    va_list values;
    printf(good ? "ok  %s" : "BAD %s: ", name);
    if (!good)
    {
        va_start(values, format);
        vprintf(format, values);
        va_end(values);
        bad++;
    }
    printf("\n");
    fflush(stdout);
}

static HANDLE open_file(const wchar_t *path, DWORD access, DWORD how)
{
    return CreateFileW(path, access, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, 0, how, FILE_FLAG_BACKUP_SEMANTICS, 0);
}

static BOOL can(const wchar_t *path, DWORD access, DWORD how)
{
    HANDLE file = open_file(path, access, how);
    if (file == INVALID_HANDLE_VALUE) return FALSE;
    CloseHandle(file);
    return TRUE;
}

/* Create, write, read back, rename, map, lock, list, delete: what an editor does with a document. */
static void use_folder(const wchar_t *folder, const char *name)
{
    wchar_t file[1024], moved[1024], all[1024];
    char text[6] = {0};
    DWORD done = 0;
    WIN32_FIND_DATAW found;
    HANDLE h, map, find;
    const char *step = "create";
    swprintf(file, 1024, L"%ls\\oc \x00fc \xd83c\xdfae.txt", folder);
    swprintf(moved, 1024, L"%ls\\oc moved.txt", folder);
    swprintf(all, 1024, L"%ls\\*", folder);
    h = open_file(file, GENERIC_READ | GENERIC_WRITE, CREATE_ALWAYS);
    BOOL good = h != INVALID_HANDLE_VALUE;
    if (good) step = "write", good = WriteFile(h, "hello", 5, &done, 0) && done == 5;
    if (good) step = "lock", good = LockFile(h, 0, 0, 5, 0) && UnlockFile(h, 0, 0, 5, 0);
    if (good) step = "map", map = CreateFileMappingW(h, 0, PAGE_READWRITE, 0, 0, 0), good = map != 0;
    if (good)
    {
        char *view = MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 0);
        good = view && !memcmp(view, "hello", 5);
        if (view) UnmapViewOfFile(view);
        CloseHandle(map);
    }
    if (h != INVALID_HANDLE_VALUE) CloseHandle(h);
    if (good) step = "rename", good = MoveFileExW(file, moved, MOVEFILE_REPLACE_EXISTING);
    if (good) step = "read", h = open_file(moved, GENERIC_READ, OPEN_EXISTING), good = ReadFile(h, text, 5, &done, 0) && !strcmp(text, "hello"), CloseHandle(h);
    if (good) step = "list", find = FindFirstFileW(all, &found), good = find != INVALID_HANDLE_VALUE, FindClose(find);
    if (good) step = "watch", h = FindFirstChangeNotificationW(folder, FALSE, FILE_NOTIFY_CHANGE_FILE_NAME), good = h != INVALID_HANDLE_VALUE, FindCloseChangeNotification(h);
    /* How many editors save: a new file takes the place of the old one. */
    if (good) step = "replace", good = WriteFile(h = open_file(file, GENERIC_WRITE, CREATE_ALWAYS), "again", 5, &done, 0), CloseHandle(h);
    if (good) good = ReplaceFileW(moved, file, 0, 0, 0, 0) && !can(file, GENERIC_READ, OPEN_EXISTING) && can(moved, GENERIC_READ, OPEN_EXISTING);
    if (good) step = "delete", good = DeleteFileW(moved);
    check(good, name, "%s failed, error %lu", step, GetLastError());
    ULARGE_INTEGER space = {0};
    check(GetDiskFreeSpaceExW(folder, &space, 0, 0) && space.QuadPart, "its free space", "error %lu", GetLastError());
    /* What "Delete" in a file dialog does. The end of the name is a second zero. */
    memset(moved, 0, sizeof moved);
    swprintf(moved, 1024, L"%ls\\oc recycle.txt", folder);
    CloseHandle(open_file(moved, GENERIC_WRITE, CREATE_ALWAYS));
    SHFILEOPSTRUCTW delete = {0, FO_DELETE, moved, 0, FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT};
    int result = SHFileOperationW(&delete);
    check(!result && !can(moved, GENERIC_READ, OPEN_EXISTING), "a file goes to the recycle bin", "%d", result);
}

static void files(int count, wchar_t **hidden)
{
    wchar_t path[1024];
    STARTUPINFOW start = {sizeof start};
    PROCESS_INFORMATION process;
    TIME_ZONE_INFORMATION zone;
    use_folder(L"C:\\windows\\temp", "drive C:");
    check(GetTimeZoneInformation(&zone) != TIME_ZONE_ID_INVALID && zone.StandardName[0], "time zone", "none");
    check(GetDriveTypeW(L"Z:\\") == DRIVE_NO_ROOT_DIR, "no drive Z:", "it exists");
    for (int i = 0; i < count; i++)
    {
        swprintf(path, 1024, L"\\\\?\\unix%ls", hidden[i]);
        check(!can(path, GENERIC_READ, OPEN_EXISTING), "hidden file is not read", "%ls", hidden[i]);
        check(!can(path, GENERIC_WRITE, OPEN_EXISTING), "hidden file is not written", "%ls", hidden[i]);
        check(GetFileAttributesW(path) == INVALID_FILE_ATTRIBUTES, "hidden file is not seen", "%ls", hidden[i]);
        wcscat(path, L".new");
        check(!can(path, GENERIC_WRITE, CREATE_NEW), "nothing is created beside it", "%ls", hidden[i]);
    }
    wcscpy(path, L"\\\\?\\unix\\usr\\bin\\true");
    check(!CreateProcessW(path, 0, 0, 0, 0, 0, 0, 0, &start, &process), "no Mac program starts", "it did");
}

static void shared(const wchar_t *folder, BOOL writable)
{
    wchar_t path[1024];
    if (writable)
    {
        use_folder(folder, "shared folder");
        return;
    }
    swprintf(path, 1024, L"%ls\\file.txt", folder);
    check(can(path, GENERIC_READ, OPEN_EXISTING), "read a file of a read-only folder", "error %lu", GetLastError());
    check(!can(path, GENERIC_WRITE, OPEN_EXISTING), "not change it", "it was opened for writing");
    DeleteFileW(path); /* reports success before anything is tried */
    check(can(path, GENERIC_READ, OPEN_EXISTING), "not delete it", "it is gone");
    swprintf(path, 1024, L"%ls\\new.txt", folder);
    check(!can(path, GENERIC_WRITE, CREATE_NEW), "not create a file", "it was created");
}

static void sound(void)
{
    static BYTE silence[176400 / 2];
    WAVEFORMATEX format = {WAVE_FORMAT_PCM, 2, 44100, 176400, 4, 16, 0};
    WAVEHDR header = {(char *)silence, sizeof silence};
    MMTIME time = {TIME_SAMPLES};
    HWAVEOUT out;
    IMMDeviceEnumerator *devices = 0;
    IMMDeviceCollection *found = 0;
    MMRESULT result = waveOutOpen(&out, WAVE_MAPPER, &format, 0, 0, 0);
    if (!result)
    {
        waveOutPrepareHeader(out, &header, sizeof header);
        waveOutWrite(out, &header, sizeof header);
        Sleep(400);
        waveOutGetPosition(out, &time, sizeof time);
        waveOutReset(out);
        waveOutClose(out);
    }
    check(!result && time.u.sample > 4410, "sound plays", "error %u, %lu samples", result, time.u.sample);
    /* Listed only: opening one would ask the user for the microphone. */
    HRESULT hr = CoCreateInstance(&CLSID_MMDeviceEnumerator, 0, CLSCTX_ALL, &IID_IMMDeviceEnumerator, (void **)&devices);
    if (!hr) hr = IMMDeviceEnumerator_EnumAudioEndpoints(devices, eCapture, DEVICE_STATE_ACTIVE, &found);
    UINT count = 0;
    if (!hr) IMMDeviceCollection_GetCount(found, &count);
    printf("    microphones: %u\n", count);
    check(!hr, "microphones are listed", "%08lx", hr);
}

static int CALLBACK count_font(const LOGFONTW *font, const TEXTMETRICW *metric, DWORD type, LPARAM count)
{
    ++*(int *)count;
    return 1;
}

static void controllers_and_desktop(void)
{
    XINPUT_STATE state;
    IDirectInput8W *input = 0;
    LOGFONTW every = {0};
    int fonts = 0;
    DWORD result = XInputGetState(0, &state);
    check(!result || result == ERROR_DEVICE_NOT_CONNECTED, "XInput answers", "%lu", result);
    HRESULT hr = DirectInput8Create(GetModuleHandleW(0), DIRECTINPUT_VERSION, &IID_IDirectInput8W, (void **)&input, 0);
    check(!hr, "DirectInput answers", "%08lx", hr);
    every.lfCharSet = DEFAULT_CHARSET;
    HDC screen = GetDC(0);
    EnumFontFamiliesExW(screen, &every, count_font, (LPARAM)&fonts, 0);
    printf("    font styles: %d\n", fonts);
    check(fonts > 200, "the fonts of macOS are there", "%d", fonts);
    check(GetSystemMetrics(SM_CXSCREEN) >= 1024, "the display is known", "%d wide", GetSystemMetrics(SM_CXSCREEN));
    /* The content stays unread and unchanged. */
    BOOL open = OpenClipboard(0);
    check(open, "the clipboard opens", "error %lu", GetLastError());
    if (open) CloseClipboard();
}

/* A shader is compiled by the engine and by macOS, so both keep something in their caches. */
static void direct3d11(void)
{
    ID3D11Device *device = 0;
    ID3D11DeviceContext *context = 0;
    ID3D11Texture2D *texture = 0, *copy = 0;
    ID3D11RenderTargetView *target = 0;
    D3D11_MAPPED_SUBRESOURCE seen = {0};
    const float colour[4] = {0, 1, 0, 1};
    D3D11_TEXTURE2D_DESC size = {64, 64, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, 0, 0};
    HRESULT hr = D3D11CreateDevice(0, D3D_DRIVER_TYPE_HARDWARE, 0, 0, 0, 0, D3D11_SDK_VERSION, &device, 0, &context);
    if (!hr) hr = ID3D11Device_CreateTexture2D(device, &size, 0, &texture);
    if (!hr) hr = ID3D11Device_CreateRenderTargetView(device, (ID3D11Resource *)texture, 0, &target);
    size.Usage = D3D11_USAGE_STAGING, size.BindFlags = 0, size.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    if (!hr) hr = ID3D11Device_CreateTexture2D(device, &size, 0, &copy);
    if (!hr)
    {
        ID3D11DeviceContext_ClearRenderTargetView(context, target, colour);
        ID3D11DeviceContext_CopyResource(context, (ID3D11Resource *)copy, (ID3D11Resource *)texture);
        hr = ID3D11DeviceContext_Map(context, (ID3D11Resource *)copy, 0, D3D11_MAP_READ, 0, &seen);
    }
    check(!hr && *(DWORD *)seen.pData == 0xff00ff00, "Direct3D 11 draws", "%08lx", hr);
}

static void direct3d9(void)
{
    IDirect3D9 *d3d = Direct3DCreate9(D3D_SDK_VERSION);
    IDirect3DDevice9 *device = 0;
    IDirect3DSurface9 *surface = 0, *copy = 0;
    D3DLOCKED_RECT seen = {0};
    D3DPRESENT_PARAMETERS how = {.BackBufferWidth = 64, .BackBufferHeight = 64, .Windowed = TRUE, .SwapEffect = D3DSWAPEFFECT_DISCARD};
    HRESULT hr = d3d ? D3D_OK : E_FAIL;
    how.hDeviceWindow = GetDesktopWindow();
    if (!hr) hr = IDirect3D9_CreateDevice(d3d, 0, D3DDEVTYPE_HAL, how.hDeviceWindow, D3DCREATE_HARDWARE_VERTEXPROCESSING, &how, &device);
    if (!hr) hr = IDirect3DDevice9_CreateRenderTarget(device, 64, 64, D3DFMT_A8R8G8B8, 0, 0, FALSE, &surface, 0);
    if (!hr) hr = IDirect3DDevice9_CreateOffscreenPlainSurface(device, 64, 64, D3DFMT_A8R8G8B8, D3DPOOL_SYSTEMMEM, &copy, 0);
    if (!hr) hr = IDirect3DDevice9_ColorFill(device, surface, 0, 0xff00ff00);
    if (!hr) hr = IDirect3DDevice9_GetRenderTargetData(device, surface, copy);
    if (!hr) hr = IDirect3DSurface9_LockRect(copy, &seen, 0, D3DLOCK_READONLY);
    check(!hr && *(DWORD *)seen.pBits == 0xff00ff00, "Direct3D 9 draws", "%08lx", hr);
}

static void media(const wchar_t *cache)
{
    wchar_t path[1024];
    CoInitialize(0);
    sound();
    controllers_and_desktop();
    direct3d11();
    direct3d9();
    swprintf(path, 1024, L"\\\\?\\unix%ls", cache);
    check(can(path, GENERIC_READ, OPEN_EXISTING), "the shader cache is kept", "%ls is not there", cache);
}

static void net(const wchar_t *host)
{
    char name[256];
    WSADATA data;
    ADDRINFOA *address = 0, want = {.ai_family = AF_UNSPEC, .ai_socktype = SOCK_STREAM};
    DWORD status = 0, size = sizeof status;
    WSAStartup(MAKEWORD(2, 2), &data);
    WideCharToMultiByte(CP_UTF8, 0, host, -1, name, sizeof name, 0, 0);
    int result = getaddrinfo(name, "443", &want, &address);
    check(!result, "names are found", "%d", result);
    SOCKET s = result ? INVALID_SOCKET : socket(address->ai_family, SOCK_STREAM, 0);
    check(s != INVALID_SOCKET && !connect(s, address->ai_addr, address->ai_addrlen), "TCP connects", "%d", WSAGetLastError());
    HINTERNET session = WinHttpOpen(L"test", WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, 0, 0, 0);
    HINTERNET connection = WinHttpConnect(session, host, 443, 0);
    HINTERNET request = WinHttpOpenRequest(connection, L"HEAD", L"/", 0, 0, 0, WINHTTP_FLAG_SECURE);
    BOOL sent = WinHttpSendRequest(request, 0, 0, 0, 0, 0, 0) && WinHttpReceiveResponse(request, 0);
    DWORD error = GetLastError();
    if (sent) WinHttpQueryHeaders(request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, 0, &status, &size, 0);
    check(sent && status, "TLS with a checked certificate", "error %lu", error);
}

static volatile LONG turns;

static DWORD WINAPI turn(void *unused)
{
    for (;;) InterlockedIncrement(&turns);
}

static void threads(void)
{
    HANDLE thread = CreateThread(0, 0, turn, 0, 0, 0);
    BOOL good = thread != 0;
    for (int i = 0; good && i < 200; i++)
    {
        CONTEXT context = {.ContextFlags = CONTEXT_FULL};
        good = SuspendThread(thread) == 0 && GetThreadContext(thread, &context);
        LONG before = turns;
        Sleep(1);
        good = good && turns == before && ResumeThread(thread) == 1;
    }
    check(good, "a thread stops another", "error %lu", GetLastError());
}

int wmain(int count, wchar_t **values)
{
    const wchar_t *what = count > 1 ? values[1] : L"";
    setvbuf(stdout, 0, _IONBF, 0);
    if (!wcscmp(what, L"files")) files(count - 2, values + 2);
    else if (!wcscmp(what, L"shared") && count == 4) shared(values[2], !wcscmp(values[3], L"rw"));
    else if (!wcscmp(what, L"media") && count == 3) media(values[2]);
    else if (!wcscmp(what, L"net") && count == 3) net(values[2]);
    else if (!wcscmp(what, L"link") && count == 3)
        check((INT_PTR)ShellExecuteW(0, L"open", values[2], 0, 0, SW_HIDE) > 32, "an address is passed on", "error %lu", GetLastError());
    else if (!wcscmp(what, L"threads")) threads();
    else if (!wcscmp(what, L"wait") && count == 3) Sleep(1000 * _wtoi(values[2]));
    else if (!wcscmp(what, L"crash")) *(volatile int *)16 = 1;
    else check(FALSE, "usage", "see the head of inside.c");
    return bad;
}
