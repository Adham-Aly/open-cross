/* The HTML component in a window, as programs embed it: browser [URL]. Saves what the window shows in C:\t\browser.bmp. */
#define COBJMACROS
#include <initguid.h>
#include "window.h"
#include <exdisp.h>
#include <mshtml.h>
#include "picture.h"
int main(int c, char **v)
{
    HMODULE a = LoadLibraryA("atl.dll"); BOOL(WINAPI * init)(void) = a ? (void *)GetProcAddress(a, "AtlAxWinInit") : NULL; wchar_t page[2048] = L"https://example.com/";
    if (c > 1) MultiByteToWideChar(CP_ACP, 0, v[1], -1, page, 2048);
    CoInitialize(0); if (!init || !init()) { printf("no ATL host\n"); return 1; }
    HWND h = make_window(); RECT r; SetWindowPos(h, 0, 40, 40, 460, 340, SWP_NOZORDER | SWP_NOACTIVATE); GetClientRect(h, &r);
    HWND b = CreateWindowExW(0, L"AtlAxWin", page, WS_CHILD | WS_VISIBLE, 0, 0, r.right, r.bottom, h, 0, 0, 0);
    if (!b) { printf("no control window %lu\n", GetLastError()); return 1; }
    HRESULT(WINAPI * control)(HWND, IUnknown **) = (void *)GetProcAddress(a, "AtlAxGetControl"); IUnknown *u = 0; IHTMLDocument2 *d = 0; IWebBrowser2 *w; IHTMLElement *e = 0; BSTR t = 0, state = 0; IDispatch *p = 0;
    HRESULT hr = control(b, &u); DWORD ready = 0;
    while (GetTickCount() - began < 25000 && (!ready || GetTickCount() - ready < 1500)) {
        pump(); Sleep(10);
        if (!d && u && !IUnknown_QueryInterface(u, &IID_IWebBrowser2, (void **)&w) && !IWebBrowser2_get_Document(w, &p) && p) IDispatch_QueryInterface(p, &IID_IHTMLDocument2, (void **)&d);
        if (!d && u) IUnknown_QueryInterface(u, &IID_IHTMLDocument2, (void **)&d);
        if (d && !ready) { IHTMLDocument2_get_readyState(d, &state); if (state && !wcscmp(state, L"complete")) ready = GetTickCount(); }
    }
    if (d) IHTMLDocument2_get_body(d, &e);
    if (e) IHTMLElement_get_innerText(e, &t);
    printf("%d-bit: control %08lx, state %ls, ready after %ld ms, text '%.50ls'\n", bits, hr, state ? state : L"-", ready ? (long)(ready - began) : -1L, t ? t : L"(none)");
    HWND deepest = b, next; while ((next = GetWindow(deepest, GW_CHILD))) deepest = next;
    printf("colours: window %d, deepest child %d\n", save_picture(h, L"C:\\t\\browser.bmp"), save_picture(deepest, L"C:\\t\\browser-child.bmp")); return 0;
}
