/* Draws and presents 60 frames in a window and reads the back buffer: present 9 | 11 | 12 | gl [borderless | exclusive]
 * Borderless and exclusive cover the screen and take the front for about 2.5 seconds; exclusive is for 9 and 11. */
#define COBJMACROS
#define INITGUID
#define WIDL_C_INLINE_WRAPPERS
#include "window.h"
#include <d3d9.h>
#include <d3d11.h>
#include <d3d12.h>
#include <dxgi1_4.h>
#include <GL/gl.h>
#include <stdlib.h>
static const float colour[4] = {0.2f, 1.0f, 0.0f, 1.0f};
static int d9(void)
{
    HWND h = make_window(); IDirect3D9 *d = Direct3DCreate9(D3D_SDK_VERSION); IDirect3DDevice9 *v; IDirect3DSurface9 *bb, *sys; D3DLOCKED_RECT lock; D3DADAPTER_IDENTIFIER9 id; int ok = 0;
    if (!d) { printf("Direct3DCreate9 failed\n"); return 1; }
    IDirect3D9_GetAdapterIdentifier(d, 0, 0, &id); printf("adapter '%s'\n", id.Description);
    D3DPRESENT_PARAMETERS p = {width, height, D3DFMT_X8R8G8B8, 1, 0, 0, D3DSWAPEFFECT_DISCARD, h, mode != EXCLUSIVE};
    TRY("CreateDevice", IDirect3D9_CreateDevice(d, 0, D3DDEVTYPE_HAL, h, D3DCREATE_HARDWARE_VERTEXPROCESSING, &p, &v));
    TRY("system surface", IDirect3DDevice9_CreateOffscreenPlainSurface(v, width, height, D3DFMT_X8R8G8B8, D3DPOOL_SYSTEMMEM, &sys, 0));
    DWORD px = 0;
    for (int i = 0; i < FRAMES; i++) {
        TRY("clear", IDirect3DDevice9_Clear(v, 0, 0, D3DCLEAR_TARGET, 0xff33ff00, 1, 0));
        if (i == FRAMES - 1) {
            TRY("back buffer", IDirect3DDevice9_GetBackBuffer(v, 0, 0, D3DBACKBUFFER_TYPE_MONO, &bb));
            TRY("read", IDirect3DDevice9_GetRenderTargetData(v, bb, sys)); TRY("lock", IDirect3DSurface9_LockRect(sys, &lock, 0, D3DLOCK_READONLY)); px = *(DWORD *)lock.pBits;
        }
        ok += SUCCEEDED(IDirect3DDevice9_Present(v, 0, 0, 0, 0)); pump();
    }
    return verdict("d3d9", ok, px >> 16 & 255, px >> 8 & 255, px & 255);
}
static int d11(void)
{
    HWND h = make_window(); IDXGISwapChain *s; ID3D11Device *d; ID3D11DeviceContext *c; D3D_FEATURE_LEVEL fl; ID3D11Texture2D *bb, *st; ID3D11RenderTargetView *v; D3D11_MAPPED_SUBRESOURCE map; int ok = 0; UINT32 px = 0;
    DXGI_SWAP_CHAIN_DESC sd = {{width, height, {0, 0}, DXGI_FORMAT_R8G8B8A8_UNORM}, {1, 0}, DXGI_USAGE_RENDER_TARGET_OUTPUT, 2, h, TRUE, DXGI_SWAP_EFFECT_DISCARD};
    TRY("D3D11CreateDeviceAndSwapChain", D3D11CreateDeviceAndSwapChain(0, D3D_DRIVER_TYPE_HARDWARE, 0, 0, 0, 0, D3D11_SDK_VERSION, &sd, &s, &d, &fl, &c));
    if (mode == EXCLUSIVE) TRY("SetFullscreenState", IDXGISwapChain_SetFullscreenState(s, TRUE, 0));
    TRY("GetBuffer", IDXGISwapChain_GetBuffer(s, 0, &IID_ID3D11Texture2D, (void **)&bb)); TRY("view", ID3D11Device_CreateRenderTargetView(d, (ID3D11Resource *)bb, 0, &v));
    D3D11_TEXTURE2D_DESC t; ID3D11Texture2D_GetDesc(bb, &t); t.Usage = D3D11_USAGE_STAGING; t.BindFlags = 0; t.MiscFlags = 0; t.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    TRY("staging", ID3D11Device_CreateTexture2D(d, &t, 0, &st));
    for (int i = 0; i < FRAMES; i++) {
        ID3D11DeviceContext_ClearRenderTargetView(c, v, colour);
        if (i == FRAMES - 1) { ID3D11DeviceContext_CopyResource(c, (ID3D11Resource *)st, (ID3D11Resource *)bb); TRY("map", ID3D11DeviceContext_Map(c, (ID3D11Resource *)st, 0, D3D11_MAP_READ, 0, &map)); px = *(UINT32 *)map.pData; }
        ok += SUCCEEDED(IDXGISwapChain_Present(s, 1, 0)); pump();
    }
    if (mode == EXCLUSIVE) IDXGISwapChain_SetFullscreenState(s, FALSE, 0);
    return verdict("d3d11", ok, px & 255, px >> 8 & 255, px >> 16 & 255);
}
static int d12(void)
{
    HMODULE m = LoadLibraryA("d3d12.dll"); if (!m) { printf("d3d12.dll failed %lu\n", GetLastError()); return 1; }
    PFN_D3D12_CREATE_DEVICE create = (void *)GetProcAddress(m, "D3D12CreateDevice");
    HWND h = make_window(); ID3D12Device *d; ID3D12CommandQueue *q; ID3D12CommandAllocator *al; ID3D12GraphicsCommandList *l; ID3D12DescriptorHeap *dh; ID3D12Resource *bb[2], *rb; ID3D12Fence *f; IDXGIFactory4 *fac; IDXGISwapChain1 *s1; IDXGISwapChain3 *s; int ok = 0;
    UINT pitch = (width * 4 + 255) & ~255u;
    TRY("D3D12CreateDevice", create(0, D3D_FEATURE_LEVEL_11_0, &IID_ID3D12Device, (void **)&d));
    D3D12_COMMAND_QUEUE_DESC qd = {D3D12_COMMAND_LIST_TYPE_DIRECT}; TRY("queue", ID3D12Device_CreateCommandQueue(d, &qd, &IID_ID3D12CommandQueue, (void **)&q));
    TRY("factory", CreateDXGIFactory1(&IID_IDXGIFactory4, (void **)&fac));
    DXGI_SWAP_CHAIN_DESC1 sd = {width, height, DXGI_FORMAT_R8G8B8A8_UNORM, 0, {1, 0}, DXGI_USAGE_RENDER_TARGET_OUTPUT, 2, DXGI_SCALING_STRETCH, DXGI_SWAP_EFFECT_FLIP_DISCARD};
    TRY("swap chain", IDXGIFactory4_CreateSwapChainForHwnd(fac, (IUnknown *)q, h, &sd, 0, 0, &s1)); TRY("swap chain 3", IDXGISwapChain1_QueryInterface(s1, &IID_IDXGISwapChain3, (void **)&s));
    D3D12_DESCRIPTOR_HEAP_DESC hd = {D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 2}; TRY("heap", ID3D12Device_CreateDescriptorHeap(d, &hd, &IID_ID3D12DescriptorHeap, (void **)&dh));
    D3D12_CPU_DESCRIPTOR_HANDLE base = ID3D12DescriptorHeap_GetCPUDescriptorHandleForHeapStart(dh); UINT step = ID3D12Device_GetDescriptorHandleIncrementSize(d, hd.Type);
    for (UINT i = 0; i < 2; i++) { TRY("GetBuffer", IDXGISwapChain3_GetBuffer(s, i, &IID_ID3D12Resource, (void **)&bb[i])); ID3D12Device_CreateRenderTargetView(d, bb[i], 0, (D3D12_CPU_DESCRIPTOR_HANDLE){base.ptr + i * step}); }
    D3D12_HEAP_PROPERTIES back = {D3D12_HEAP_TYPE_READBACK}; D3D12_RESOURCE_DESC b = {D3D12_RESOURCE_DIMENSION_BUFFER, 0, (UINT64)pitch * height, 1, 1, 1, DXGI_FORMAT_UNKNOWN, {1, 0}, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, 0};
    TRY("buffer", ID3D12Device_CreateCommittedResource(d, &back, 0, &b, D3D12_RESOURCE_STATE_COPY_DEST, 0, &IID_ID3D12Resource, (void **)&rb));
    TRY("allocator", ID3D12Device_CreateCommandAllocator(d, qd.Type, &IID_ID3D12CommandAllocator, (void **)&al)); TRY("list", ID3D12Device_CreateCommandList(d, 0, qd.Type, al, 0, &IID_ID3D12GraphicsCommandList, (void **)&l));
    TRY("fence", ID3D12Device_CreateFence(d, 0, 0, &IID_ID3D12Fence, (void **)&f));
    for (int i = 0; i < FRAMES; i++) {
        UINT n = IDXGISwapChain3_GetCurrentBackBufferIndex(s); D3D12_RESOURCE_BARRIER r = {D3D12_RESOURCE_BARRIER_TYPE_TRANSITION};
        r.Transition.pResource = bb[n]; r.Transition.StateBefore = D3D12_RESOURCE_STATE_PRESENT; r.Transition.StateAfter = D3D12_RESOURCE_STATE_RENDER_TARGET; ID3D12GraphicsCommandList_ResourceBarrier(l, 1, &r);
        ID3D12GraphicsCommandList_ClearRenderTargetView(l, (D3D12_CPU_DESCRIPTOR_HANDLE){base.ptr + n * step}, colour, 0, 0);
        if (i == FRAMES - 1) {
            r.Transition.StateBefore = D3D12_RESOURCE_STATE_RENDER_TARGET; r.Transition.StateAfter = D3D12_RESOURCE_STATE_COPY_SOURCE; ID3D12GraphicsCommandList_ResourceBarrier(l, 1, &r);
            D3D12_TEXTURE_COPY_LOCATION src = {bb[n], D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX}, dst = {rb, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT};
            dst.PlacedFootprint.Footprint = (D3D12_SUBRESOURCE_FOOTPRINT){DXGI_FORMAT_R8G8B8A8_UNORM, width, height, 1, pitch}; ID3D12GraphicsCommandList_CopyTextureRegion(l, &dst, 0, 0, 0, &src, 0);
            r.Transition.StateBefore = D3D12_RESOURCE_STATE_COPY_SOURCE;
        } else r.Transition.StateBefore = D3D12_RESOURCE_STATE_RENDER_TARGET;
        r.Transition.StateAfter = D3D12_RESOURCE_STATE_PRESENT; ID3D12GraphicsCommandList_ResourceBarrier(l, 1, &r);
        TRY("close", ID3D12GraphicsCommandList_Close(l)); ID3D12CommandQueue_ExecuteCommandLists(q, 1, (ID3D12CommandList **)&l);
        ok += SUCCEEDED(IDXGISwapChain3_Present(s, 1, 0)); ID3D12CommandQueue_Signal(q, f, i + 1);
        for (int w = 0; w < 5000 && ID3D12Fence_GetCompletedValue(f) < (UINT64)i + 1; w++) Sleep(1);
        ID3D12CommandAllocator_Reset(al); ID3D12GraphicsCommandList_Reset(l, al, 0); pump();
    }
    UINT32 *p; TRY("map", ID3D12Resource_Map(rb, 0, 0, (void **)&p));
    return verdict("d3d12", ok, *p & 255, *p >> 8 & 255, *p >> 16 & 255);
}
static int gl(void)
{
    HWND h = make_window(); HDC dc = GetDC(h); PIXELFORMATDESCRIPTOR p = {sizeof p, 1, PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER, PFD_TYPE_RGBA, 32}; int ok = 0; unsigned char px[4] = {0};
    if (!SetPixelFormat(dc, ChoosePixelFormat(dc, &p), &p)) { printf("SetPixelFormat failed %lu\n", GetLastError()); return 1; }
    HGLRC g = wglCreateContext(dc); if (!g || !wglMakeCurrent(dc, g)) { printf("no OpenGL context %lu\n", GetLastError()); return 1; }
    printf("OpenGL '%s' on '%s'\n", glGetString(GL_VERSION), glGetString(GL_RENDERER));
    HGLRC(WINAPI * attribs)(HDC, HGLRC, const int *) = (void *)wglGetProcAddress("wglCreateContextAttribsARB");
    if (attribs) for (int minor = 6; minor >= 0; minor--) {
        int want[] = {0x2091, 4, 0x2092, minor, 0x9126, 1, 0}; HGLRC core = attribs(dc, 0, want); /* version 4.minor, core profile */
        if (core) { printf("newest core profile 4.%d\n", minor); wglDeleteContext(core); break; }
    }
    for (int i = 0; i < FRAMES; i++) { glClearColor(0.2f, 1, 0, 1); glClear(GL_COLOR_BUFFER_BIT); if (i == FRAMES - 1) glReadPixels(5, 5, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, px); ok += SwapBuffers(dc); pump(); }
    return verdict("opengl", ok, px[0], px[1], px[2]);
}
int main(int c, char **v)
{
    if (c > 2) mode = !strcmp(v[2], "exclusive") ? EXCLUSIVE : !strcmp(v[2], "borderless") ? BORDERLESS : WINDOW;
    if (c > 1 && !strcmp(v[1], "gl")) return gl();
    switch (c > 1 ? atoi(v[1]) : 0) { case 9: return d9(); case 11: return d11(); case 12: return d12(); }
    printf("present 9 | 11 | 12 | gl\n"); return 64;
}
