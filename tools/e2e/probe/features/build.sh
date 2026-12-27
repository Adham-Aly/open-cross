#!/bin/bash
# Builds the probe programs into $1 as <name>-x86.exe and <name>-x64.exe. Needs tools/env.sh first.
# Vulkan needs the Khronos headers: VULKAN_HEADERS=<folder>/include (1.4.309 was used), else vk.c is skipped.
set -eu
here=$(cd "$(dirname "$0")" && pwd); out=$1; mkdir -p "$out"
build() { # <name> <libraries...>
  local n=$1 a t; shift
  for a in x86 x64; do
    t=i686; [ $a = x64 ] && t=x86_64
    "$OC_LLVM_MINGW/bin/$t-w64-mingw32-clang" -O1 -Wall -Wno-unused-value -o "$out/$n-$a.exe" "$here/$n.c" "$@"
  done
}
build scale -lgdi32; build gfx; build lang; build x87; build numbers; build sync
build dpi -lgdi32; for a in x86 x64; do mv "$out/dpi-$a.exe" "$out/dpi-plain-$a.exe"; done
build dpi -lgdi32 -DAWARE; for a in x86 x64; do mv "$out/dpi-$a.exe" "$out/dpi-aware-$a.exe"; done
build browser -lole32 -lgdi32 -luuid
build present -ld3d9 -ld3d11 -ldxgi -lopengl32 -lgdi32
[ -z "${VULKAN_HEADERS:-}" ] || build vk -I"$VULKAN_HEADERS"
"$OC_LLVM_MINGW/bin/i686-w64-mingw32-clang" -O1 -Wall -o "$out/present8-x86.exe" "$here/present8.c" -ld3d8
build input -ldinput8 -ldxguid -lsetupapi -lwinmm -lhid -lruntimeobject -lgdi32
build html -lole32 -loleaut32 -lurlmon -luuid
build sound -lole32 -lwinmm -ldsound
"$OC_LLVM_MINGW/bin/i686-w64-mingw32-clang" -O1 -Wall -Wl,--disable-nxcompat -o "$out/nx-x86.exe" "$here/nx.c"

# loader: programs whose libraries are missing in different ways, in $out/loader-<arch>/
for a in x86 x64; do
  t=i686; [ $a = x64 ] && t=x86_64
  cc="$OC_LLVM_MINGW/bin/$t-w64-mingw32-clang" d="$out/loader-$a"; mkdir -p "$d"
  "$cc" -O1 -Wall -o "$d/load.exe" "$here/loader.c"
  imports() { # <program> <library name, as in the import table>
    printf 'LIBRARY %s\nEXPORTS\nprobe\n' "$2" >"$d/$1.def"
    "$OC_LLVM_MINGW/bin/$t-w64-mingw32-dlltool" -d "$d/$1.def" -l "$d/$1.a"
    "$cc" -O1 -Wall -DIMPORTS -o "$d/$1.exe" "$here/loader.c" "$d/$1.a"
  }
  imports direct ocmissing.dll       # the program's own library is missing
  imports mfc mfc140u.dll            # a Microsoft component the engine lacks
  imports d3d12 d3d12.dll            # 32-bit programs have no Direct3D 12
  imports entry msvcp140.dll         # the library exists, the function does not
  imports arch ocarch.dll            # the library is for the other architecture
  printf 'LIBRARY ocmiddle.dll\nEXPORTS\nprobe=probe2\n' >"$d/dep.def"
  "$cc" -O1 -Wall -shared -DNEEDS -o "$d/ocmiddle.dll" "$here/dll.c" "$d/direct.a" "$d/dep.def"
  "$OC_LLVM_MINGW/bin/$t-w64-mingw32-dlltool" -d "$d/dep.def" -l "$d/dep.a"
  "$cc" -O1 -Wall -DIMPORTS -o "$d/dep.exe" "$here/loader.c" "$d/dep.a"   # a library's library is missing
done
"$OC_LLVM_MINGW/bin/i686-w64-mingw32-clang" -shared -o "$out/loader-x64/ocarch.dll" "$here/dll.c"
"$OC_LLVM_MINGW/bin/x86_64-w64-mingw32-clang" -shared -o "$out/loader-x86/ocarch.dll" "$here/dll.c"
rm -f "$out"/loader-*/*.a "$out"/loader-*/*.def
