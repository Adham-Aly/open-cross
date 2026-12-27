/* A web page through the Windows HTML component, without showing it.
 *   html           a page from a string
 *   html <URL>     a page from the network */
#define COBJMACROS
#include <initguid.h>
#include <windows.h>
#include <urlmon.h>
#include <mshtml.h>
#include <stdio.h>
int main(int c, char **v)
{
    IHTMLDocument2 *d; IHTMLElement *b = 0; BSTR t = 0, state = 0; wchar_t url[1024];
    CoInitialize(0);
    HRESULT hr = CoCreateInstance(&CLSID_HTMLDocument, 0, CLSCTX_INPROC_SERVER, &IID_IHTMLDocument2, (void **)&d);
    if (hr) { printf("%d-bit: no HTML document %08lx\n", (int)sizeof(void *) * 8, hr); return 1; }
    if (c > 1) {
        IMoniker *m; IPersistMoniker *p; IBindCtx *x; MSG g;
        MultiByteToWideChar(CP_ACP, 0, v[1], -1, url, 1024);
        CreateURLMoniker(0, url, &m); CreateBindCtx(0, &x);
        IHTMLDocument2_QueryInterface(d, &IID_IPersistMoniker, (void **)&p);
        hr = IPersistMoniker_Load(p, FALSE, m, x, STGM_READ);
        for (DWORD start = GetTickCount(); GetTickCount() - start < 15000;) {
            while (PeekMessageW(&g, 0, 0, 0, PM_REMOVE)) DispatchMessageW(&g);
            IHTMLDocument2_get_readyState(d, &state); if (state && !wcscmp(state, L"complete")) break;
            Sleep(20);
        }
    } else {
        SAFEARRAY *a = SafeArrayCreateVector(VT_VARIANT, 0, 1); VARIANT *e;
        SafeArrayAccessData(a, (void **)&e); V_VT(e) = VT_BSTR;
        V_BSTR(e) = SysAllocString(L"<html><body><p id='x'>before</p><script>document.getElementById('x').innerText = 'script ran ' + (6 * 7);</script></body></html>");
        SafeArrayUnaccessData(a); hr = IHTMLDocument2_write(d, a);
    }
    IHTMLDocument2_get_body(d, &b); if (b) IHTMLElement_get_innerText(b, &t);
    printf("%d-bit: load %08lx state %ls text '%.60ls'\n", (int)sizeof(void *) * 8, hr, state ? state : L"-", t ? t : L"(none)");
    return t ? 0 : 2;
}
