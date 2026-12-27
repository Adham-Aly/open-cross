/* Direct3D without any window: creates a device, clears a texture, reads one pixel back.
 *   gfx 9 | 11 | 12 */
#define COBJMACROS
#define INITGUID
#define WIDL_C_INLINE_WRAPPERS
#include <windows.h>
#include <d3d9.h>
#include <d3d11.h>
#include <d3d12.h>
#include <dxgi1_4.h>
#include <stdio.h>
#include <stdlib.h>
#define TRY(what, call) do { HRESULT hr_ = (call); if (FAILED(hr_)) { printf("%s failed %08lx\n", what, hr_); return 1; } } while (0)
static const float colour[4] = {0.0f, 1.0f, 0.2f, 1.0f};
static int verdict(const char *api, UINT32 pixel)
{
    printf("%s %d-bit: pixel %08x %s\n", api, (int)sizeof(void *) * 8, pixel, pixel == 0xff33ff00 ? "right" : "WRONG");
    return pixel == 0xff33ff00 ? 0 : 2;
}
static int d9(void)
{
    /* A Direct3D 9 device needs a window, so only the adapter is asked. */
    HMODULE m = LoadLibraryA("d3d9.dll"); if (!m) { printf("d3d9.dll failed %lu\n", GetLastError()); return 1; }
    IDirect3D9 *(WINAPI *create)(UINT) = (void *)GetProcAddress(m, "Direct3DCreate9");
    IDirect3D9 *d = create ? create(D3D_SDK_VERSION) : NULL; D3DADAPTER_IDENTIFIER9 id; D3DCAPS9 caps;
    if (!d) { printf("Direct3DCreate9 failed\n"); return 1; }
    TRY("identifier", IDirect3D9_GetAdapterIdentifier(d, 0, 0, &id));
    TRY("caps", IDirect3D9_GetDeviceCaps(d, 0, D3DDEVTYPE_HAL, &caps));
    printf("d3d9 %d-bit: '%s' driver '%s' vendor %04lx, shaders %lx/%lx\n", (int)sizeof(void *) * 8, id.Description, id.Driver, id.VendorId, caps.VertexShaderVersion & 0xffff, caps.PixelShaderVersion & 0xffff);
    return 0;
}
static int d11(void)
{
    HMODULE m = LoadLibraryA("d3d11.dll"); if (!m) { printf("d3d11.dll failed %lu\n", GetLastError()); return 1; }
    PFN_D3D11_CREATE_DEVICE create = (void *)GetProcAddress(m, "D3D11CreateDevice");
    ID3D11Device *d; ID3D11DeviceContext *c; D3D_FEATURE_LEVEL fl; IDXGIDevice *gd; IDXGIAdapter *a; DXGI_ADAPTER_DESC ad;
    TRY("D3D11CreateDevice", create(0, D3D_DRIVER_TYPE_HARDWARE, 0, 0, 0, 0, D3D11_SDK_VERSION, &d, &fl, &c));
    TRY("IDXGIDevice", ID3D11Device_QueryInterface(d, &IID_IDXGIDevice, (void **)&gd));
    TRY("GetAdapter", IDXGIDevice_GetAdapter(gd, &a)); IDXGIAdapter_GetDesc(a, &ad);
    printf("adapter '%ls' vendor %04x, feature level %x\n", ad.Description, ad.VendorId, fl);
    D3D11_TEXTURE2D_DESC t = {64, 64, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, 0, 0};
    ID3D11Texture2D *rt, *st; ID3D11RenderTargetView *v; D3D11_MAPPED_SUBRESOURCE map;
    TRY("texture", ID3D11Device_CreateTexture2D(d, &t, 0, &rt));
    TRY("view", ID3D11Device_CreateRenderTargetView(d, (ID3D11Resource *)rt, 0, &v));
    t.Usage = D3D11_USAGE_STAGING; t.BindFlags = 0; t.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    TRY("staging", ID3D11Device_CreateTexture2D(d, &t, 0, &st));
    ID3D11DeviceContext_ClearRenderTargetView(c, v, colour);
    ID3D11DeviceContext_CopyResource(c, (ID3D11Resource *)st, (ID3D11Resource *)rt);
    TRY("map", ID3D11DeviceContext_Map(c, (ID3D11Resource *)st, 0, D3D11_MAP_READ, 0, &map));
    return verdict("d3d11", *(UINT32 *)map.pData);
}
static int d12(void)
{
    HMODULE m = LoadLibraryA("d3d12.dll"); if (!m) { printf("d3d12.dll failed %lu\n", GetLastError()); return 1; }
    PFN_D3D12_CREATE_DEVICE create = (void *)GetProcAddress(m, "D3D12CreateDevice");
    ID3D12Device *d; ID3D12CommandQueue *q; ID3D12CommandAllocator *al; ID3D12GraphicsCommandList *l; ID3D12DescriptorHeap *h; ID3D12Resource *rt, *rb; ID3D12Fence *f;
    TRY("D3D12CreateDevice", create(0, D3D_FEATURE_LEVEL_11_0, &IID_ID3D12Device, (void **)&d));
    D3D_FEATURE_LEVEL want[] = {D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_12_0, D3D_FEATURE_LEVEL_12_1, D3D_FEATURE_LEVEL_12_2};
    D3D12_FEATURE_DATA_FEATURE_LEVELS levels = {4, want, 0}; ID3D12Device_CheckFeatureSupport(d, D3D12_FEATURE_FEATURE_LEVELS, &levels, sizeof levels);
    printf("feature level %x\n", levels.MaxSupportedFeatureLevel);
    D3D12_COMMAND_QUEUE_DESC qd = {D3D12_COMMAND_LIST_TYPE_DIRECT};
    TRY("queue", ID3D12Device_CreateCommandQueue(d, &qd, &IID_ID3D12CommandQueue, (void **)&q));
    TRY("allocator", ID3D12Device_CreateCommandAllocator(d, qd.Type, &IID_ID3D12CommandAllocator, (void **)&al));
    TRY("list", ID3D12Device_CreateCommandList(d, 0, qd.Type, al, 0, &IID_ID3D12GraphicsCommandList, (void **)&l));
    D3D12_DESCRIPTOR_HEAP_DESC hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
    TRY("heap", ID3D12Device_CreateDescriptorHeap(d, &hd, &IID_ID3D12DescriptorHeap, (void **)&h));
    D3D12_HEAP_PROPERTIES gpu = {D3D12_HEAP_TYPE_DEFAULT}, back = {D3D12_HEAP_TYPE_READBACK};
    D3D12_RESOURCE_DESC t = {D3D12_RESOURCE_DIMENSION_TEXTURE2D, 0, 64, 64, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D12_TEXTURE_LAYOUT_UNKNOWN, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET};
    D3D12_RESOURCE_DESC b = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, 256 * 64, 1, 1, 1, DXGI_FORMAT_UNKNOWN, {1, 0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, 0};
    TRY("texture", ID3D12Device_CreateCommittedResource(d, &gpu, 0, &t, D3D12_RESOURCE_STATE_RENDER_TARGET, 0, &IID_ID3D12Resource, (void **)&rt));
    TRY("buffer", ID3D12Device_CreateCommittedResource(d, &back, 0, &b, D3D12_RESOURCE_STATE_COPY_DEST, 0, &IID_ID3D12Resource, (void **)&rb));
    D3D12_CPU_DESCRIPTOR_HANDLE v = ID3D12DescriptorHeap_GetCPUDescriptorHandleForHeapStart(h);
    ID3D12Device_CreateRenderTargetView(d, rt, 0, v);
    ID3D12GraphicsCommandList_ClearRenderTargetView(l, v, colour, 0, 0);
    D3D12_RESOURCE_BARRIER br = {D3D12_RESOURCE_BARRIER_TYPE_TRANSITION};
    br.Transition.pResource = rt; br.Transition.StateBefore = D3D12_RESOURCE_STATE_RENDER_TARGET; br.Transition.StateAfter = D3D12_RESOURCE_STATE_COPY_SOURCE;
    ID3D12GraphicsCommandList_ResourceBarrier(l, 1, &br);
    D3D12_TEXTURE_COPY_LOCATION src = {rt, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX}, dst = {rb, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
    dst.PlacedFootprint.Footprint = (D3D12_SUBRESOURCE_FOOTPRINT){DXGI_FORMAT_R8G8B8A8_UNORM, 64, 64, 1, 256};
    ID3D12GraphicsCommandList_CopyTextureRegion(l, &dst, 0, 0, 0, &src, 0);
    TRY("close", ID3D12GraphicsCommandList_Close(l));
    ID3D12CommandQueue_ExecuteCommandLists(q, 1, (ID3D12CommandList **)&l);
    TRY("fence", ID3D12Device_CreateFence(d, 0, 0, &IID_ID3D12Fence, (void **)&f));
    ID3D12CommandQueue_Signal(q, f, 1);
    for (int i = 0; i < 5000 && ID3D12Fence_GetCompletedValue(f) < 1; i++) Sleep(1);
    UINT32 *p; TRY("map", ID3D12Resource_Map(rb, 0, 0, (void **)&p));
    return verdict("d3d12", *p);
}
int main(int c, char **v)
{
    switch (c > 1 ? atoi(v[1]) : 11) { case 9: return d9(); case 12: return d12(); default: return d11(); }
}
