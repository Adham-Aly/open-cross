/* Which of the engine's sets of graphics a program got, and a picture that changes all the time. */
#ifndef FX_GRAPHICS_H
#define FX_GRAPHICS_H

#define COBJMACROS
#include "fx-window.h"
#include <initguid.h>
#include <d3d11.h>

/* The sets present themselves as cards of different makers. */
static UNUSED const wchar_t *graphics(void)
{
    ID3D11Device *device;
    IDXGIDevice *dxgi;
    IDXGIAdapter *adapter;
    DXGI_ADAPTER_DESC about;
    if (FAILED(D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, 0, NULL, 0, D3D11_SDK_VERSION, &device, NULL, NULL))
        || FAILED(ID3D11Device_QueryInterface(device, &IID_IDXGIDevice, (void **)&dxgi))
        || FAILED(IDXGIDevice_GetAdapter(dxgi, &adapter)) || FAILED(IDXGIAdapter_GetDesc(adapter, &about))) return L"nothing";
    return about.VendorId == 0x106b ? L"dxmt" : about.VendorId == 0x1002 ? L"mullion" : L"wined3d";
}

/* Is the program meant to fail on `on`? Its arguments from `first` on name the sets, and "all" stands for each. */
static UNUSED BOOL fails_on(const wchar_t *on, int argc, wchar_t **argv, int first)
{
    for (int i = first; i < argc; i++)
        if (!wcscmp(argv[i], on) || !wcscmp(argv[i], L"all")) return TRUE;
    return FALSE;
}

/* Draws about 60 frames a second until somebody closes the window. */
static UNUSED int draw(HWND window)
{
    DXGI_SWAP_CHAIN_DESC how = {
        .BufferCount = 2, .BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM, .BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT,
        .OutputWindow = window, .SampleDesc.Count = 1, .Windowed = TRUE, .SwapEffect = DXGI_SWAP_EFFECT_DISCARD,
    };
    IDXGISwapChain *chain;
    ID3D11Device *device;
    ID3D11DeviceContext *context;
    ID3D11Texture2D *buffer;
    ID3D11RenderTargetView *target;
    if (FAILED(D3D11CreateDeviceAndSwapChain(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, 0, NULL, 0, D3D11_SDK_VERSION, &how, &chain,
                                             &device, NULL, &context))
        || FAILED(IDXGISwapChain_GetBuffer(chain, 0, &IID_ID3D11Texture2D, (void **)&buffer))
        || FAILED(ID3D11Device_CreateRenderTargetView(device, (ID3D11Resource *)buffer, NULL, &target))) return 1;
    for (DWORD i = 0; IsWindow(window); i++) {
        float colour[4] = { (float)(i % 120) / 120, 0.4f, 0.6f, 1.0f };
        ID3D11DeviceContext_OMSetRenderTargets(context, 1, &target, NULL);
        ID3D11DeviceContext_ClearRenderTargetView(context, target, colour);
        IDXGISwapChain_Present(chain, 1, 0);
        handle_messages();
        Sleep(10);
    }
    return 0;
}

#endif
