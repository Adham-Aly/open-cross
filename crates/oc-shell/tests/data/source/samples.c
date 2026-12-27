// Wrote the files in ../lnk and the uninstall keys in ../tree, run in a bottle of the engine. It opens no window.
// x86_64-w64-mingw32-clang -o samples.exe samples.c -lole32 -luuid -ladvapi32 -lshell32 -luser32
// "Fx Hello", "Read Me" and the Gecko and Mono keys come from real installers. All other keys were removed from the
// registry files, and the paths of the Mac that made them.
#define UNICODE
#define _UNICODE
#define COBJMACROS
#include <windows.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <stdio.h>
static void lnk(const WCHAR *out, const WCHAR *target, const WCHAR *args, const WCHAR *dir, const WCHAR *icon, int idx, const WCHAR *desc, const WCHAR *rel) {
  IShellLinkW *l; IPersistFile *p; HRESULT h, h2 = 0; WCHAR path[600];
  h = CoCreateInstance(&CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER, &IID_IShellLinkW, (void**)&l);
  if (FAILED(h)) { printf("create %lx\n", h); return; }
  if (target) h2 = IShellLinkW_SetPath(l, target);
  if (args) IShellLinkW_SetArguments(l, args);
  if (dir) IShellLinkW_SetWorkingDirectory(l, dir);
  if (icon) IShellLinkW_SetIconLocation(l, icon, idx);
  if (desc) IShellLinkW_SetDescription(l, desc);
  if (rel) IShellLinkW_SetRelativePath(l, rel, 0);
  IShellLinkW_QueryInterface(l, &IID_IPersistFile, (void**)&p);
  wsprintfW(path, L"C:\\out\\%s", out);
  h = IPersistFile_Save(p, path, TRUE);
  printf("%ls setpath %lx save %lx\n", out, h2, h);
  IPersistFile_Release(p); IShellLinkW_Release(l);
}
static void sz(HKEY k, const WCHAR *n, DWORD t, const WCHAR *v) { RegSetValueExW(k, n, 0, t, (BYTE*)v, (lstrlenW(v)+1)*2); }
static HKEY key(HKEY root, const WCHAR *p, REGSAM view) { HKEY k = 0; LONG r = RegCreateKeyExW(root, p, 0, NULL, 0, KEY_ALL_ACCESS|view, NULL, &k, NULL); if (r) printf("key %ld\n", r); return k; }
#define U L"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\"
int main(void) {
  HKEY k; BYTE b[200]; int i; DWORD d; ULONGLONG q = 0x1122334455667788ull;
  CoInitializeEx(NULL, COINIT_MULTITHREADED);
  CreateDirectoryW(L"C:\\out", 0); CreateDirectoryW(L"C:\\Program Files\\Zo\u00eb \u65e5\u672c\u8a9e", 0);
  CopyFileW(L"C:\\windows\\notepad.exe", L"C:\\Program Files\\Zo\u00eb \u65e5\u672c\u8a9e\\\u30b2\u30fc\u30e0.exe", FALSE);
  lnk(L"full.lnk", L"C:\\windows\\notepad.exe", L"/p \"C:\\My Files\\a b.txt\" -x", L"C:\\My Files", L"C:\\windows\\system32\\shell32.dll", -16, L"Caf\u00e9 \u65e5\u672c \U0001F3AE", NULL);
  lnk(L"unicode.lnk", L"C:\\Program Files\\Zo\u00eb \u65e5\u672c\u8a9e\\\u30b2\u30fc\u30e0.exe", L"", L"C:\\Program Files\\Zo\u00eb \u65e5\u672c\u8a9e", NULL, 0, NULL, NULL);
  lnk(L"folder.lnk", L"C:\\Program Files", NULL, NULL, NULL, 0, L"A folder", NULL);
  lnk(L"root.lnk", L"C:\\", NULL, NULL, NULL, 0, NULL, NULL);
  lnk(L"env.lnk", L"%windir%\\notepad.exe", NULL, L"%USERPROFILE%", L"%SystemRoot%\\system32\\shell32.dll", 3, NULL, NULL);
  lnk(L"missing.lnk", L"C:\\Not There\\Program.exe", L"-a", NULL, NULL, 0, NULL, NULL);
  lnk(L"relative.lnk", NULL, NULL, NULL, NULL, 0, NULL, L"C:\\out\\sub\\tool.exe");
  lnk(L"empty.lnk", NULL, NULL, NULL, NULL, 0, NULL, NULL);
  lnk(L"advertised.lnk", L"::{9db1186e-40df-11d1-aa8c-00c04fb67863}:26,Kr!!g!!!!!!!!!!!!Sample>M5KDYSUnf(HA*L[xeX)y", NULL, NULL, NULL, 0, NULL, NULL);
  lnk(L"control.lnk", L"::{20D04FE0-3AEA-1069-A2D8-08002B30309D}\\::{21EC2020-3AEA-1069-A2DD-08002B30309D}", NULL, NULL, NULL, 0, NULL, NULL);

  k = key(HKEY_LOCAL_MACHINE, U L"Every [Kind] \u65e5\u672c", KEY_WOW64_64KEY); if (!k) return 1;
  sz(k, L"DisplayName", REG_SZ, L"Caf\u00e9 \"Quoted\" \\ back\ttab\nline \x01\x1b" L"7 \u65e5\u672c\u8a9eab \U0001F3AE");
  sz(k, L"Publisher", REG_SZ, L"\u00c9diteur 1");
  sz(k, L"DisplayVersion", REG_SZ, L"1.0 \u00e9" L"0f");
  sz(k, L"InstallLocation", REG_EXPAND_SZ, L"%ProgramFiles%\\Every Kind");
  sz(k, L"UninstallString", REG_EXPAND_SZ, L"\"%ProgramFiles%\\Every Kind\\un.exe\" /x %unknown% 100%");
  sz(k, L"DisplayIcon", REG_SZ, L"C:\\Program Files\\Every Kind\\every.exe,-101");
  for (i = 0; i < 200; i++) b[i] = i;
  RegSetValueExW(k, L"Binary", 0, REG_BINARY, b, 200);
  RegSetValueExW(k, L"Multi", 0, REG_MULTI_SZ, (BYTE*)L"one\0two \u65e5\0", 9*2 + 2);
  RegSetValueExW(k, L"Quad", 0, REG_QWORD, (BYTE*)&q, 8);
  RegSetValueExW(k, L"OddText", 0, REG_SZ, (BYTE*)L"no end", 12);
  RegSetValueExW(k, L"None", 0, REG_NONE, b, 3);
  RegSetValueExW(k, L"Empty", 0, REG_BINARY, b, 0);
  RegSetValueExW(k, L"BadDword", 0, REG_DWORD, b, 3);
  sz(k, NULL, REG_SZ, L"the default"); sz(k, L"name \"with\" \\ = quotes", REG_SZ, L"");
  d = 0xfffffffe; RegSetValueExW(k, L"Dword", 0, REG_DWORD, (BYTE*)&d, 4);
  k = key(HKEY_LOCAL_MACHINE, U L"Thirty Two", KEY_WOW64_32KEY);
  sz(k, L"DisplayName", REG_SZ, L"Thirty Two"); sz(k, L"InstallLocation", REG_EXPAND_SZ, L"%ProgramFiles%\\Thirty Two"); sz(k, L"UninstallString", REG_SZ, L"%ProgramFiles%\\plain text.exe");
  k = key(HKEY_LOCAL_MACHINE, U L"Hidden", KEY_WOW64_64KEY); sz(k, L"DisplayName", REG_SZ, L"Hidden Part"); d = 1; RegSetValueExW(k, L"SystemComponent", 0, REG_DWORD, (BYTE*)&d, 4);
  k = key(HKEY_LOCAL_MACHINE, U L"Nameless", KEY_WOW64_64KEY); sz(k, L"UninstallString", REG_SZ, L"x.exe");
  k = key(HKEY_CURRENT_USER, U L"PerUser", KEY_WOW64_64KEY); sz(k, L"DisplayName", REG_SZ, L"Per User"); sz(k, L"InstallLocation", REG_EXPAND_SZ, L"%LocalAppData%\\Programs\\Per User");
  sz(k, L"UninstallString", REG_SZ, L"C:\\users\\user\\AppData\\Local\\Programs\\Per User\\un.exe"); sz(k, L"QuietUninstallString", REG_SZ, L"q");
  k = key(HKEY_CURRENT_USER, L"Software\\Wow6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\PerUser32", KEY_WOW64_64KEY); sz(k, L"DisplayName", REG_SZ, L"Per User 32");
  k = key(HKEY_CURRENT_USER, U L"PerUser\\Sub", KEY_WOW64_64KEY); sz(k, L"DisplayName", REG_SZ, L"Not an entry");
  return 0;
}
