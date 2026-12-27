/* fx-d3d9: shows blue frames through Direct3D 9.
 *
 * Prints: "fx-d3d9: arch x64", "fx-d3d9: adapter <name>", "fx-d3d9: presented 60/60".
 * Exit code: 0 when all frames were presented, 1 without a device, 2 when frames are missing.
 */
#define COBJMACROS
#include "fx-window.h"
#include <d3d9.h>

int wmain(void)
{
    DWORD presented = 0;
    HWND window = open_window(L"Fx Direct3D 9 (" FX_ARCH L")");
    say(L"fx-d3d9: arch " FX_ARCH);

    IDirect3D9 *d3d = Direct3DCreate9(D3D_SDK_VERSION);
    if (!d3d) {
        say(L"fx-d3d9: no Direct3D");
        return 1;
    }
    D3DADAPTER_IDENTIFIER9 adapter = { 0 };
    IDirect3D9_GetAdapterIdentifier(d3d, D3DADAPTER_DEFAULT, 0, &adapter);
    say(L"fx-d3d9: adapter %hs", adapter.Description);

    D3DPRESENT_PARAMETERS how = { .Windowed = TRUE, .SwapEffect = D3DSWAPEFFECT_DISCARD, .hDeviceWindow = window };
    IDirect3DDevice9 *device = NULL;
    HRESULT result = IDirect3D9_CreateDevice(d3d, D3DADAPTER_DEFAULT, D3DDEVTYPE_HAL, window,
                                             D3DCREATE_HARDWARE_VERTEXPROCESSING, &how, &device);
    if (FAILED(result)) {
        say(L"fx-d3d9: no device (0x%08lx)", result);
        return 1;
    }
    for (DWORD i = 0; i < FRAMES; i++) {
        IDirect3DDevice9_Clear(device, 0, NULL, D3DCLEAR_TARGET, D3DCOLOR_XRGB(32, 96, 255), 1.0f, 0);
        if (SUCCEEDED(IDirect3DDevice9_Present(device, NULL, NULL, NULL, NULL))) presented++;
        handle_messages();
    }
    say(L"fx-d3d9: presented %lu/%d", presented, FRAMES);
    IDirect3DDevice9_Release(device);
    IDirect3D9_Release(d3d);
    return presented == FRAMES ? 0 : 2;
}
