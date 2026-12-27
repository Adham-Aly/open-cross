/* fx-d3d11: shows green frames through Direct3D 11.
 *
 * Prints: "fx-d3d11: arch x64", "fx-d3d11: adapter <name>", "fx-d3d11: feature level 0xb000",
 *         "fx-d3d11: presented 60/60".
 * Exit code: 0 when all frames were presented, 1 without a device, 2 when frames are missing.
 */
#define COBJMACROS
#include "fx-window.h"
#include <initguid.h>
#include <d3d11.h>

static int failed(const wchar_t *what, HRESULT result)
{
    say(L"fx-d3d11: no %ls (0x%08lx)", what, result);
    return 1;
}

int wmain(void)
{
    static const float green[4] = { 0.1f, 0.6f, 0.2f, 1.0f };
    DWORD presented = 0;
    HWND window = open_window(L"Fx Direct3D 11 (" FX_ARCH L")");
    say(L"fx-d3d11: arch " FX_ARCH);

    DXGI_SWAP_CHAIN_DESC how = {
        .BufferCount = 2, .BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM, .BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT,
        .OutputWindow = window, .SampleDesc.Count = 1, .Windowed = TRUE, .SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD,
    };
    IDXGISwapChain *chain;
    ID3D11Device *device;
    ID3D11DeviceContext *context;
    D3D_FEATURE_LEVEL level;
    HRESULT result = D3D11CreateDeviceAndSwapChain(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, 0, NULL, 0, D3D11_SDK_VERSION,
                                                   &how, &chain, &device, &level, &context);
    if (FAILED(result)) return failed(L"device", result);

    IDXGIDevice *dxgi;
    IDXGIAdapter *adapter;
    DXGI_ADAPTER_DESC about = { 0 };
    result = ID3D11Device_QueryInterface(device, &IID_IDXGIDevice, (void **)&dxgi);
    if (SUCCEEDED(result)) result = IDXGIDevice_GetAdapter(dxgi, &adapter);
    if (FAILED(result)) return failed(L"adapter", result);
    IDXGIAdapter_GetDesc(adapter, &about);
    say(L"fx-d3d11: adapter %ls", about.Description);
    say(L"fx-d3d11: feature level 0x%x", level);

    ID3D11Texture2D *buffer;
    ID3D11RenderTargetView *target;
    result = IDXGISwapChain_GetBuffer(chain, 0, &IID_ID3D11Texture2D, (void **)&buffer);
    if (SUCCEEDED(result)) result = ID3D11Device_CreateRenderTargetView(device, (ID3D11Resource *)buffer, NULL, &target);
    if (FAILED(result)) return failed(L"render target", result);

    for (DWORD i = 0; i < FRAMES; i++) {
        ID3D11DeviceContext_OMSetRenderTargets(context, 1, &target, NULL);
        ID3D11DeviceContext_ClearRenderTargetView(context, target, green);
        if (SUCCEEDED(IDXGISwapChain_Present(chain, 1, 0))) presented++;
        handle_messages();
    }
    say(L"fx-d3d11: presented %lu/%d", presented, FRAMES);
    return presented == FRAMES ? 0 : 2;
}
