/* Looks out of a game: takes pictures of what it draws, times its frames and hears whether it plays sound, from inside.
 *
 * hands.exe loads this library into the game. It then sees every frame of OpenGL and Direct3D 11 and every piece of sound
 * just before the game hands it over. Nothing is read from the Mac's screen or recorded, so it needs no permission, and the
 * window may be behind others.
 *
 * It also gives the game a pointer of its own. A game that catches the pointer or puts it somewhere else would do that with
 * the Mac's, even from a window at the back, and take it away from the person who works on this Mac.
 */
#define WIN32_LEAN_AND_MEAN
#define COBJMACROS
#define INITGUID
#include "eye.h"
#include <d3d11.h>
#include <dxgi1_2.h>
#include <audioclient.h>
#include <mmdeviceapi.h>
#include <GL/gl.h>
#include <GL/glext.h>
#include <psapi.h>
#include <stdio.h>
#include <string.h>

#define MODULES 1024
#define PRESENT 8 /* places in the table of IDXGISwapChain1 */
#define PRESENT1 22
#define GET_BUFFER 3 /* and in that of IAudioRenderClient */
#define RELEASE_BUFFER 4

static struct eye *eye;
static BOOL(WINAPI *swap_buffers)(HDC);
static HRESULT(STDMETHODCALLTYPE *present)(IDXGISwapChain *, UINT, UINT);
static HRESULT(STDMETHODCALLTYPE *present1)(IDXGISwapChain1 *, UINT, UINT, const DXGI_PRESENT_PARAMETERS *);

/* `rows` begins with the top one when `down`. Red comes first when `red_first`. */
static BOOL save(const BYTE *rows, int width, int height, int pitch, BOOL down, BOOL red_first)
{
    BITMAPFILEHEADER file = { 0x4d42, 54 + (DWORD)width * height * 4, 0, 0, 54 };
    BITMAPINFOHEADER info = { sizeof(info), width, down ? -height : height, 1, 32, BI_RGB, 0, 0, 0, 0, 0 };
    BYTE *row = HeapAlloc(GetProcessHeap(), 0, width * 4);
    FILE *picture = _wfopen(EYE_PICTURE, L"wb");
    BOOL good = row && picture && fwrite(&file, sizeof(file), 1, picture) && fwrite(&info, sizeof(info), 1, picture);
    for (int y = 0; good && y < height; y++) {
        memcpy(row, rows + (size_t)y * pitch, width * 4);
        for (int x = 0; x < width * 4; x += 4) {
            BYTE first = row[x];
            if (red_first) row[x] = row[x + 2], row[x + 2] = first;
            row[x + 3] = 255;
        }
        good = fwrite(row, width * 4, 1, picture) == 1;
    }
    if (picture && fclose(picture)) good = FALSE;
    if (row) HeapFree(GetProcessHeap(), 0, row);
    return good;
}

/* ---- OpenGL ---- */

static BOOL look_opengl(HDC dc)
{
    PFNGLBINDFRAMEBUFFERPROC bind_framebuffer;
    PFNGLBINDBUFFERPROC bind_buffer;
    GLint framebuffer = 0, buffer = 0, source = 0, alignment = 4, length = 0;
    HMODULE library = GetModuleHandleW(L"opengl32.dll");
    PROC(WINAPI * find)(LPCSTR);
    void(WINAPI * read)(GLint, GLint, GLsizei, GLsizei, GLenum, GLenum, void *);
    void(WINAPI * get)(GLenum, GLint *);
    void(WINAPI * from)(GLenum);
    void(WINAPI * store)(GLenum, GLint);
    BYTE *rows;
    RECT size;
    BOOL good;

    if (!library || !GetClientRect(WindowFromDC(dc), &size) || !size.right || !size.bottom) return FALSE;
    find = (void *)GetProcAddress(library, "wglGetProcAddress");
    read = (void *)GetProcAddress(library, "glReadPixels");
    get = (void *)GetProcAddress(library, "glGetIntegerv");
    from = (void *)GetProcAddress(library, "glReadBuffer");
    store = (void *)GetProcAddress(library, "glPixelStorei");
    bind_framebuffer = (void *)find("glBindFramebuffer");
    bind_buffer = (void *)find("glBindBuffer");
    if (!(rows = HeapAlloc(GetProcessHeap(), 0, (size_t)size.right * size.bottom * 4))) return FALSE;
    /* The game goes on afterwards and has to find everything as it left it. */
    if (bind_framebuffer) get(GL_READ_FRAMEBUFFER_BINDING, &framebuffer), bind_framebuffer(GL_READ_FRAMEBUFFER, 0);
    if (bind_buffer) get(GL_PIXEL_PACK_BUFFER_BINDING, &buffer), bind_buffer(GL_PIXEL_PACK_BUFFER, 0);
    get(GL_READ_BUFFER, &source), get(GL_PACK_ALIGNMENT, &alignment), get(GL_PACK_ROW_LENGTH, &length);
    from(GL_BACK), store(GL_PACK_ALIGNMENT, 4), store(GL_PACK_ROW_LENGTH, 0);
    read(0, 0, size.right, size.bottom, GL_RGBA, GL_UNSIGNED_BYTE, rows);
    from(source), store(GL_PACK_ALIGNMENT, alignment), store(GL_PACK_ROW_LENGTH, length);
    if (bind_buffer) bind_buffer(GL_PIXEL_PACK_BUFFER, buffer);
    if (bind_framebuffer) bind_framebuffer(GL_READ_FRAMEBUFFER, framebuffer);
    good = save(rows, size.right, size.bottom, size.right * 4, FALSE, TRUE);
    HeapFree(GetProcessHeap(), 0, rows);
    return good;
}

/* ---- Direct3D 11 ---- */

static BOOL read_texture(ID3D11Device *device, ID3D11DeviceContext *context, ID3D11Texture2D *drawn)
{
    D3D11_TEXTURE2D_DESC like;
    D3D11_MAPPED_SUBRESOURCE rows;
    ID3D11Texture2D *single = NULL, *copy = NULL;
    BOOL good = FALSE, red_first;

    ID3D11Texture2D_GetDesc(drawn, &like);
    red_first = like.Format == DXGI_FORMAT_R8G8B8A8_UNORM || like.Format == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB;
    if (!red_first && like.Format != DXGI_FORMAT_B8G8R8A8_UNORM && like.Format != DXGI_FORMAT_B8G8R8A8_UNORM_SRGB) return FALSE;
    like.MiscFlags = like.BindFlags = 0;
    if (like.SampleDesc.Count > 1) {
        like.SampleDesc.Count = 1, like.SampleDesc.Quality = 0;
        if (FAILED(ID3D11Device_CreateTexture2D(device, &like, NULL, &single))) return FALSE;
        ID3D11DeviceContext_ResolveSubresource(context, (ID3D11Resource *)single, 0, (ID3D11Resource *)drawn, 0, like.Format);
        drawn = single;
    }
    like.Usage = D3D11_USAGE_STAGING, like.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    if (SUCCEEDED(ID3D11Device_CreateTexture2D(device, &like, NULL, &copy))) {
        ID3D11DeviceContext_CopyResource(context, (ID3D11Resource *)copy, (ID3D11Resource *)drawn);
        if (SUCCEEDED(ID3D11DeviceContext_Map(context, (ID3D11Resource *)copy, 0, D3D11_MAP_READ, 0, &rows))) {
            good = save(rows.pData, like.Width, like.Height, rows.RowPitch, TRUE, red_first);
            ID3D11DeviceContext_Unmap(context, (ID3D11Resource *)copy, 0);
        }
        ID3D11Texture2D_Release(copy);
    }
    if (single) ID3D11Texture2D_Release(single);
    return good;
}

static BOOL look_direct3d(IDXGISwapChain *chain)
{
    ID3D11Device *device;
    ID3D11DeviceContext *context;
    ID3D11Texture2D *drawn;
    BOOL good = FALSE;
    if (FAILED(IDXGISwapChain_GetDevice(chain, &IID_ID3D11Device, (void **)&device))) return FALSE;
    ID3D11Device_GetImmediateContext(device, &context);
    if (SUCCEEDED(IDXGISwapChain_GetBuffer(chain, 0, &IID_ID3D11Texture2D, (void **)&drawn))) {
        good = read_texture(device, context, drawn);
        ID3D11Texture2D_Release(drawn);
    }
    ID3D11DeviceContext_Release(context);
    ID3D11Device_Release(device);
    return good;
}

/* ---- in the game's way ---- */

static void count_frame(void)
{
    static LARGE_INTEGER before;
    LARGE_INTEGER now, second;
    LONG waited;
    QueryPerformanceCounter(&now);
    QueryPerformanceFrequency(&second);
    waited = (LONG)((now.QuadPart - before.QuadPart) * 1000000 / second.QuadPart);
    if (before.QuadPart && waited > eye->longest) eye->longest = waited;
    before = now;
    InterlockedIncrement(&eye->frames);
}

static BOOL is_picture_wanted(void) { return InterlockedCompareExchange(&eye->picture, EYE_TAKING, EYE_WANTED) == EYE_WANTED; }

static BOOL WINAPI our_swap_buffers(HDC dc)
{
    count_frame();
    if (is_picture_wanted()) eye->picture = look_opengl(dc) ? EYE_TAKEN : EYE_FAILED;
    return swap_buffers(dc);
}

static HRESULT STDMETHODCALLTYPE our_present(IDXGISwapChain *chain, UINT interval, UINT flags)
{
    if (!(flags & DXGI_PRESENT_TEST)) {
        count_frame();
        if (is_picture_wanted()) eye->picture = look_direct3d(chain) ? EYE_TAKEN : EYE_FAILED;
    }
    return present(chain, interval, flags);
}

static HRESULT STDMETHODCALLTYPE our_present1(IDXGISwapChain1 *chain, UINT interval, UINT flags, const DXGI_PRESENT_PARAMETERS *how)
{
    if (!(flags & DXGI_PRESENT_TEST)) {
        count_frame();
        if (is_picture_wanted()) eye->picture = look_direct3d((IDXGISwapChain *)chain) ? EYE_TAKEN : EYE_FAILED;
    }
    return present1(chain, interval, flags, how);
}

/* ---- sound ---- */

#define CLIENTS 16

static HRESULT(STDMETHODCALLTYPE *get_buffer)(IAudioRenderClient *, UINT32, BYTE **);
static HRESULT(STDMETHODCALLTYPE *release_buffer)(IAudioRenderClient *, UINT32, DWORD);
static struct {
    IAudioRenderClient *client;
    BYTE *piece;
} pieces[CLIENTS];

/* Which formats a game has chosen is not known here. In all of them silence is nothing but zeros, and no frame is smaller
 * than two bytes. */
static BOOL is_silent(const BYTE *piece, UINT32 frames)
{
    for (UINT32 i = 0; i < frames * 2; i++)
        if (piece[i]) return FALSE;
    return TRUE;
}

static HRESULT STDMETHODCALLTYPE our_get_buffer(IAudioRenderClient *client, UINT32 frames, BYTE **piece)
{
    HRESULT result = get_buffer(client, frames, piece);
    for (int i = 0; SUCCEEDED(result) && i < CLIENTS; i++) {
        IAudioRenderClient *owner = InterlockedCompareExchangePointer((void **)&pieces[i].client, client, NULL);
        if (owner && owner != client) continue;
        pieces[i].piece = *piece;
        break;
    }
    return result;
}

static HRESULT STDMETHODCALLTYPE our_release_buffer(IAudioRenderClient *client, UINT32 frames, DWORD flags)
{
    for (int i = 0; frames && i < CLIENTS; i++) {
        if (pieces[i].client != client || !pieces[i].piece) continue;
        InterlockedIncrement(&eye->sounds);
        if (!(flags & AUDCLNT_BUFFERFLAGS_SILENT) && !is_silent(pieces[i].piece, frames)) InterlockedIncrement(&eye->audible);
        pieces[i].piece = NULL;
    }
    return release_buffer(client, frames, flags);
}

/* ---- the pointer ---- */

static BOOL WINAPI our_get_cursor_pos(POINT *place)
{
    place->x = eye->pointer.x, place->y = eye->pointer.y;
    return TRUE;
}

static BOOL WINAPI our_set_cursor_pos(int x, int y)
{
    eye->pointer.x = x, eye->pointer.y = y;
    return TRUE;
}

static BOOL WINAPI our_clip_cursor(const RECT *area) { return (void)area, TRUE; }

static void replace(void **place, void *with)
{
    DWORD before;
    if (!VirtualProtect(place, sizeof(*place), PAGE_READWRITE, &before)) return;
    InterlockedExchangePointer(place, with);
    VirtualProtect(place, sizeof(*place), before, &before);
}

/* Changes where one module's calls of these functions go. */
static void step_between(BYTE *base)
{
    static const struct {
        const char *name;
        void *ours, **original;
    } functions[] = {
        { "SwapBuffers", our_swap_buffers, (void **)&swap_buffers },
        { "GetCursorPos", our_get_cursor_pos, NULL },
        { "SetCursorPos", our_set_cursor_pos, NULL },
        { "ClipCursor", our_clip_cursor, NULL },
    };
    const IMAGE_NT_HEADERS *nt = (void *)(base + ((IMAGE_DOS_HEADER *)base)->e_lfanew);
    DWORD imports = nt->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT].VirtualAddress;
    const IMAGE_IMPORT_DESCRIPTOR *library = (void *)(base + imports);

    for (; imports && library->Name; library++) {
        const IMAGE_THUNK_DATA *name = (void *)(base + library->OriginalFirstThunk);
        IMAGE_THUNK_DATA *place = (void *)(base + library->FirstThunk);
        for (; library->OriginalFirstThunk && name->u1.AddressOfData; name++, place++) {
            const char *text = (char *)((IMAGE_IMPORT_BY_NAME *)(base + name->u1.AddressOfData))->Name;
            if (IMAGE_SNAP_BY_ORDINAL(name->u1.Ordinal)) continue;
            for (size_t i = 0; i < ARRAYSIZE(functions); i++) {
                void **function = (void **)&place->u1.Function;
                if (strcmp(text, functions[i].name) || *function == functions[i].ours) continue;
                if (functions[i].original) *functions[i].original = *function;
                replace(function, functions[i].ours);
            }
        }
    }
}

/* All chains of Direct3D share one table of functions. One of our own shows where it is. */
static void step_into_direct3d(void)
{
    DXGI_SWAP_CHAIN_DESC like = { .BufferDesc = { .Width = 16, .Height = 16, .Format = DXGI_FORMAT_R8G8B8A8_UNORM },
        .SampleDesc = { .Count = 1 }, .BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT, .BufferCount = 1, .Windowed = TRUE };
    PFN_D3D11_CREATE_DEVICE_AND_SWAP_CHAIN create;
    HMODULE library = GetModuleHandleW(L"d3d11.dll");
    IDXGISwapChain *chain;
    IDXGISwapChain1 *newer;
    ID3D11Device *device;
    void **table;

    if (!library || !(create = (void *)GetProcAddress(library, "D3D11CreateDeviceAndSwapChain"))) return;
    like.OutputWindow = CreateWindowW(L"Static", L"", WS_POPUP, 0, 0, 16, 16, NULL, NULL, NULL, NULL);
    if (SUCCEEDED(create(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, 0, NULL, 0, D3D11_SDK_VERSION, &like, &chain, &device, NULL, NULL))) {
        table = *(void ***)chain;
        if (table[PRESENT] != our_present) present = table[PRESENT], replace(&table[PRESENT], our_present);
        if (SUCCEEDED(IDXGISwapChain_QueryInterface(chain, &IID_IDXGISwapChain1, (void **)&newer))) {
            table = *(void ***)newer;
            if (table[PRESENT1] != our_present1) present1 = table[PRESENT1], replace(&table[PRESENT1], our_present1);
            IDXGISwapChain1_Release(newer);
        }
        IDXGISwapChain_Release(chain);
        ID3D11Device_Release(device);
    }
    DestroyWindow(like.OutputWindow);
}

/* Every sound interface of Windows ends here. Nothing is played: the stream of our own is never started. */
static void step_into_sound(void)
{
    IMMDeviceEnumerator *devices;
    IMMDevice *device;
    IAudioClient *stream;
    IAudioRenderClient *client;
    WAVEFORMATEX *format;
    void **table;

    if (FAILED(CoCreateInstance(&CLSID_MMDeviceEnumerator, NULL, CLSCTX_ALL, &IID_IMMDeviceEnumerator, (void **)&devices))) return;
    if (SUCCEEDED(IMMDeviceEnumerator_GetDefaultAudioEndpoint(devices, eRender, eMultimedia, &device))) {
        if (SUCCEEDED(IMMDevice_Activate(device, &IID_IAudioClient, CLSCTX_ALL, NULL, (void **)&stream))) {
            if (SUCCEEDED(IAudioClient_GetMixFormat(stream, &format))) {
                if (SUCCEEDED(IAudioClient_Initialize(stream, AUDCLNT_SHAREMODE_SHARED, 0, 1000000, 0, format, NULL))
                    && SUCCEEDED(IAudioClient_GetService(stream, &IID_IAudioRenderClient, (void **)&client))) {
                    table = *(void ***)client;
                    get_buffer = table[GET_BUFFER], replace(&table[GET_BUFFER], our_get_buffer);
                    release_buffer = table[RELEASE_BUFFER], replace(&table[RELEASE_BUFFER], our_release_buffer);
                    IAudioRenderClient_Release(client);
                }
                CoTaskMemFree(format);
            }
            IAudioClient_Release(stream);
        }
        IMMDevice_Release(device);
    }
    IMMDeviceEnumerator_Release(devices);
}

static DWORD WINAPI begin(void *own)
{
    HMODULE modules[MODULES];
    DWORD size;
    HANDLE map = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, sizeof(*eye), EYE_MAP);
    if (!map || !(eye = MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, sizeof(*eye)))) return 1;
    if (!EnumProcessModules(GetCurrentProcess(), modules, sizeof(modules), &size)) return 1;
    for (DWORD i = 0; i < min(size / sizeof(*modules), MODULES); i++)
        if (modules[i] != own) step_between((BYTE *)modules[i]);
    step_into_direct3d();
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    step_into_sound();
    CoUninitialize();
    eye->open = TRUE;
    return 0;
}

BOOL WINAPI DllMain(HINSTANCE own, DWORD reason, void *unused)
{
    (void)unused;
    if (reason == DLL_PROCESS_ATTACH) {
        DisableThreadLibraryCalls(own);
        CloseHandle(CreateThread(NULL, 0, begin, own, 0, NULL));
    }
    return TRUE;
}
