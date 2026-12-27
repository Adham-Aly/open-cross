/* fx-slow-d3d12: a healthy Direct3D 12 game whose first picture comes late, as when macOS prepares its graphics the first time.
 *
 * Usage: fx-slow-d3d12.exe <seconds> <seconds>
 * Opens its window and a device, works for as long as the first number says, waits without working for as long as the second one
 * says, and then draws until somebody closes the window. Prints "fx-slow-d3d12: ready" with the first picture.
 */
#define COBJMACROS
#define WIDL_C_INLINE_WRAPPERS
#include "fx-window.h"
#include <initguid.h>
#include <d3d12.h>
#include <dxgi1_4.h>

#define TRY(call) do { HRESULT r_ = (call); if (FAILED(r_)) { say(L"fx-slow-d3d12: 0x%08lx in line %d", r_, __LINE__); return 1; } } while (0)

static void pass(DWORD seconds, BOOL works)
{
    static volatile unsigned long long sum;
    for (ULONGLONG end = GetTickCount64() + seconds * 1000ULL; GetTickCount64() < end;) {
        if (works) for (int i = 0; i < 1000000; i++) sum = sum * 31 + (unsigned)i;
        else Sleep(100);
        handle_messages();
    }
}

static D3D12_RESOURCE_BARRIER change(ID3D12Resource *buffer, D3D12_RESOURCE_STATES before, D3D12_RESOURCE_STATES after)
{
    D3D12_RESOURCE_BARRIER barrier = { .Type = D3D12_RESOURCE_BARRIER_TYPE_TRANSITION };
    barrier.Transition.pResource = buffer;
    barrier.Transition.StateBefore = before;
    barrier.Transition.StateAfter = after;
    return barrier;
}

int wmain(int argc, wchar_t **argv)
{
    HWND window = open_window(L"Fx Slow Direct3D 12");
    ID3D12Device *device;
    TRY(D3D12CreateDevice(NULL, D3D_FEATURE_LEVEL_11_0, &IID_ID3D12Device, (void **)&device));
    pass(number(argc > 1 ? argv[1] : L"60"), TRUE);
    pass(number(argc > 2 ? argv[2] : L"0"), FALSE);

    ID3D12CommandQueue *queue;
    ID3D12CommandAllocator *allocator;
    ID3D12GraphicsCommandList *list;
    ID3D12DescriptorHeap *heap;
    ID3D12Fence *fence;
    IDXGIFactory4 *factory;
    IDXGISwapChain1 *first;
    IDXGISwapChain3 *chain;
    D3D12_COMMAND_QUEUE_DESC direct = { .Type = D3D12_COMMAND_LIST_TYPE_DIRECT };
    D3D12_DESCRIPTOR_HEAP_DESC one = { .Type = D3D12_DESCRIPTOR_HEAP_TYPE_RTV, .NumDescriptors = 1 };
    DXGI_SWAP_CHAIN_DESC1 how = {
        .Format = DXGI_FORMAT_R8G8B8A8_UNORM, .SampleDesc.Count = 1, .BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT,
        .BufferCount = 2, .SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD,
    };
    TRY(ID3D12Device_CreateCommandQueue(device, &direct, &IID_ID3D12CommandQueue, (void **)&queue));
    TRY(CreateDXGIFactory1(&IID_IDXGIFactory4, (void **)&factory));
    TRY(IDXGIFactory4_CreateSwapChainForHwnd(factory, (IUnknown *)queue, window, &how, NULL, NULL, &first));
    TRY(IDXGISwapChain1_QueryInterface(first, &IID_IDXGISwapChain3, (void **)&chain));
    TRY(ID3D12Device_CreateDescriptorHeap(device, &one, &IID_ID3D12DescriptorHeap, (void **)&heap));
    TRY(ID3D12Device_CreateCommandAllocator(device, direct.Type, &IID_ID3D12CommandAllocator, (void **)&allocator));
    TRY(ID3D12Device_CreateCommandList(device, 0, direct.Type, allocator, NULL, &IID_ID3D12GraphicsCommandList, (void **)&list));
    TRY(ID3D12Device_CreateFence(device, 0, D3D12_FENCE_FLAG_NONE, &IID_ID3D12Fence, (void **)&fence));
    D3D12_CPU_DESCRIPTOR_HANDLE target = ID3D12DescriptorHeap_GetCPUDescriptorHandleForHeapStart(heap);
    for (UINT64 i = 1; IsWindow(window); i++) {
        ID3D12Resource *buffer;
        TRY(IDXGISwapChain3_GetBuffer(chain, IDXGISwapChain3_GetCurrentBackBufferIndex(chain), &IID_ID3D12Resource, (void **)&buffer));
        float colour[4] = { (float)(i % 120) / 120, 0.4f, 0.6f, 1.0f };
        D3D12_RESOURCE_BARRIER draws = change(buffer, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET);
        D3D12_RESOURCE_BARRIER shows = change(buffer, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_PRESENT);
        ID3D12Device_CreateRenderTargetView(device, buffer, NULL, target);
        ID3D12GraphicsCommandList_ResourceBarrier(list, 1, &draws);
        ID3D12GraphicsCommandList_ClearRenderTargetView(list, target, colour, 0, NULL);
        ID3D12GraphicsCommandList_ResourceBarrier(list, 1, &shows);
        TRY(ID3D12GraphicsCommandList_Close(list));
        ID3D12CommandList *lists[] = { (ID3D12CommandList *)list };
        ID3D12CommandQueue_ExecuteCommandLists(queue, 1, lists);
        TRY(IDXGISwapChain3_Present(chain, 1, 0));
        TRY(ID3D12CommandQueue_Signal(queue, fence, i));
        TRY(ID3D12Fence_SetEventOnCompletion(fence, i, NULL));
        ID3D12Resource_Release(buffer);
        TRY(ID3D12CommandAllocator_Reset(allocator));
        TRY(ID3D12GraphicsCommandList_Reset(list, allocator, NULL));
        if (i == 1) say(L"fx-slow-d3d12: ready");
        handle_messages();
        Sleep(10);
    }
    return 0;
}
