/* Direct3D 8, 32-bit only: draws and presents 60 frames in a window. */
#define COBJMACROS
#include "window.h"
#include <d3d8.h>
int main(void)
{
    HWND h = make_window(); IDirect3D8 *d = Direct3DCreate8(D3D_SDK_VERSION); IDirect3DDevice8 *v; IDirect3DSurface8 *bb, *sys; D3DLOCKED_RECT lock; D3DADAPTER_IDENTIFIER8 id; int ok = 0; DWORD px = 0;
    if (!d) { printf("Direct3DCreate8 failed\n"); return 1; }
    IDirect3D8_GetAdapterIdentifier(d, 0, 0, &id); printf("adapter '%s'\n", id.Description);
    D3DPRESENT_PARAMETERS p = {240, 160, D3DFMT_X8R8G8B8, 1, 0, D3DSWAPEFFECT_DISCARD, h, TRUE};
    TRY("CreateDevice", IDirect3D8_CreateDevice(d, 0, D3DDEVTYPE_HAL, h, D3DCREATE_HARDWARE_VERTEXPROCESSING, &p, &v));
    TRY("system surface", IDirect3DDevice8_CreateImageSurface(v, 240, 160, D3DFMT_X8R8G8B8, &sys));
    for (int i = 0; i < FRAMES; i++) {
        TRY("clear", IDirect3DDevice8_Clear(v, 0, 0, D3DCLEAR_TARGET, 0xff33ff00, 1, 0));
        if (i == FRAMES - 1) {
            TRY("back buffer", IDirect3DDevice8_GetBackBuffer(v, 0, D3DBACKBUFFER_TYPE_MONO, &bb));
            TRY("read", IDirect3DDevice8_CopyRects(v, bb, 0, 0, sys, 0)); TRY("lock", IDirect3DSurface8_LockRect(sys, &lock, 0, D3DLOCK_READONLY)); px = *(DWORD *)lock.pBits;
        }
        ok += SUCCEEDED(IDirect3DDevice8_Present(v, 0, 0, 0, 0)); pump();
    }
    return verdict("d3d8", ok, px >> 16 & 255, px >> 8 & 255, px & 255);
}
