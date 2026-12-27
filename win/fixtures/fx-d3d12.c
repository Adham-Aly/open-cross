/* fx-d3d12: prefers Direct3D 12 and is content with 11, the way Unity's newer games are.
 *
 * d3d12.dll is loaded late and called without a look whether it is there, because every Windows 10 has it. What an old
 * graphics card lacks is a device for it.
 * Prints: "fx-d3d12: Direct3D 12 (0x<result>)", then "fx-d3d12: Direct3D 11 (0x<result>)" if there was none.
 * Exit code: 0 with either device, 1 without. Exception 0xC06D007E when there is no d3d12.dll.
 */
#include "fx.h"
#include <initguid.h>
#include <d3d12.h>
#include <d3d11.h>

int wmain(void)
{
    ID3D12Device *best = NULL;
    HRESULT result = D3D12CreateDevice(NULL, D3D_FEATURE_LEVEL_11_0, &IID_ID3D12Device, (void **)&best);
    say(L"fx-d3d12: Direct3D 12 (0x%08lx)", result);
    if (SUCCEEDED(result)) return 0;
    ID3D11Device *device;
    result = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, 0, NULL, 0, D3D11_SDK_VERSION, &device, NULL, NULL);
    say(L"fx-d3d12: Direct3D 11 (0x%08lx)", result);
    return FAILED(result);
}
