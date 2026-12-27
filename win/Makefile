# Called by build.sh, which sets LLVM_MINGW and OUT.

ARCHES := x86 x64 arm64
TARGET_x86 := i686
TARGET_x64 := x86_64
TARGET_arm64 := aarch64

FAMILIES := admin nsis inno burn installshield 7z
FAMILY_admin := 1
FAMILY_nsis := 2
FAMILY_inno := 3
FAMILY_burn := 4
FAMILY_installshield := 5
FAMILY_7z := 6

# Programs that import from a DLL of our own making, or from none at all.
IMPORTING := fx-missing-dll fx-delay-dll fx-debug-crt fx-needs-mfc
BOTH := fx-d3d9 fx-d3d11 fx-crash fx-crash-on fx-no-frames fx-slow-start fx-nowindow fx-last-word fx-hostile fx-redist \
	$(IMPORTING)
PROGRAMS_x86 := fx-hello $(BOTH) fx-setup $(FAMILIES:%=fx-setup-%)
PROGRAMS_x64 := fx-hello fx-d3d12 fx-slow-d3d12 $(BOTH)
PROGRAMS_arm64 := fx-hello fx-hostile

# No debug data, build folder or time in the result: the same source gives the same file.
CFLAGS := -std=gnu17 -Os -Wall -Wextra -Wshadow -Wvla -Wundef -Wstrict-prototypes -Wmissing-prototypes -Wformat=2 -Werror \
	-DUNICODE -D_UNICODE -DWIN32_LEAN_AND_MEAN -DNOMINMAX -D_WIN32_WINNT=0x0A00 \
	-ffunction-sections -fdata-sections -ffile-prefix-map=$(CURDIR)=.
LDFLAGS := -municode -s -Wl,--gc-sections -Wl,--no-insert-timestamp -Wl,--fatal-warnings
CONSOLE := -Wl,--subsystem,console
WINDOWED := -Wl,--subsystem,windows

# Extra settings by program.
SUBSYSTEM_fx-hostile := $(CONSOLE)
LIBS_fx-hello := -lgdi32 -lshell32 -lole32 -luuid
LIBS_fx-setup := -lshell32 -lole32 -luuid -ladvapi32
LIBS_fx-d3d9 := -ld3d9
LIBS_fx-d3d11 := -ld3d11 -ldxgi
LIBS_fx-crash-on := -ld3d11 -ldxgi
LIBS_fx-no-frames := -ld3d11 -ldxgi
LIBS_fx-slow-start := -ld3d11 -ldxgi
# Looked for only when they are called, as Microsoft's linker does it with /DELAYLOAD.
LIBS_fx-d3d12 := -ld3d11 -ld3d12 -ldelayimp -Wl,-Xlink=-delayload:d3d12.dll
LIBS_fx-slow-d3d12 := -ld3d12 -ldxgi
LIBS_fx-delay-dll := -ldelayimp -Wl,-Xlink=-delayload:fx-absent.dll
LIBS_fx-last-word := -ladvapi32
LIBS_fx-hostile := -lshell32 -ladvapi32 -lws2_32

.PHONY: all runner clean
.DELETE_ON_ERROR:
.SECONDARY:
all: runner $(foreach a,$(ARCHES),$(PROGRAMS_$(a):%=$(OUT)/$(a)/%.exe)) $(OUT)/x64/fx-hello.msi \
	$(OUT)/x86/fx-absent.dll $(OUT)/x64/fx-absent.dll
runner: $(OUT)/oc-runner.exe
clean:
	rm -rf $(ARCHES:%=$(OUT)/%) $(OUT)/tmp $(OUT)/oc-runner.exe

# Results are written beside their place and then renamed, so that a program in use is never half written.
CC = $(LLVM_MINGW)/bin/$(TARGET_$(1))-w64-mingw32-clang
RC = $(LLVM_MINGW)/bin/$(TARGET_$(1))-w64-mingw32-windres
under = $(subst -,_,$(1))

$(OUT)/tmp/%.ico: icon/make-icon.py
	@mkdir -p $(@D)
	@/usr/bin/python3 $< $* $@

$(OUT)/oc-runner.exe: runner/oc-runner.c runner/in-session.c runner/in-session.h fixtures/fixtures.rc fixtures/fx-setup.h Makefile
	@mkdir -p $(OUT)/tmp
	@$(call RC,x64) -Doc_runner fixtures/fixtures.rc -O coff -o $(OUT)/tmp/oc-runner.res
	@$(call CC,x64) $(CFLAGS) $(filter %.c,$^) $(OUT)/tmp/oc-runner.res $(LDFLAGS) $(CONSOLE) -o $(OUT)/tmp/oc-runner.exe
	@mv -f $(OUT)/tmp/oc-runner.exe $@ && echo "  $(@F)"

# $(1) architecture, $(2) program, $(3) source name, $(4) extra compiler settings, $(5) extra resource settings,
# $(6) extra files, $(7) commands on the unfinished file
define program
$(OUT)/$(1)/$(2).exe: fixtures/$(3).c $(wildcard fixtures/*.h) fixtures/fixtures.rc $(OUT)/tmp/$(3).ico Makefile $(6)
	@mkdir -p $(OUT)/$(1) $(OUT)/tmp/$(1)
	@$(call RC,$(1)) -D$(call under,$(3)) -I $(OUT) -I $(OUT)/tmp $(5) fixtures/fixtures.rc -O coff -o $(OUT)/tmp/$(1)/$(2).res
	@$(call CC,$(1)) $(CFLAGS) $(4) $$< $(OUT)/tmp/$(1)/$(2).res $(filter %.a,$(6)) $(LDFLAGS) \
		$(or $(SUBSYSTEM_$(3)),$(WINDOWED)) $(LIBS_$(3)) -o $(OUT)/tmp/$(1)/$(2).exe
	$(if $(7),@$(7))
	@mv -f $(OUT)/tmp/$(1)/$(2).exe $$@ && echo "  $(1)/$(2).exe"
endef

plain = $(filter-out fx-setup% fx-redist $(IMPORTING),$(PROGRAMS_$(1)))
$(foreach a,$(ARCHES),$(foreach p,$(call plain,$(a)),$(eval $(call program,$(a),$(p),$(p)))))

# Import libraries for DLLs that are not there: $(1) DLL without its ending, $(2) its only function. For x86, -k takes the
# decoration from the name.
DLLTOOL_x86 := -k
define library
$(OUT)/tmp/%/$(1).a: Makefile
	@mkdir -p $$(@D)
	@printf 'LIBRARY $(1).dll\nEXPORTS\n$(2)\n' > $$(@:.a=.def)
	@$(LLVM_MINGW)/bin/$$(TARGET_$$*)-w64-mingw32-dlltool $$(DLLTOOL_$$*) -d $$(@:.a=.def) -l $$@
endef
$(eval $(call library,fx-absent,absent))
$(eval $(call library,mfc140u,fx_brought))
$(eval $(call library,msvcp140d,debug_only))
IMPORT_fx-missing-dll := fx-absent
IMPORT_fx-delay-dll := fx-absent
IMPORT_fx-debug-crt := msvcp140d
IMPORT_fx-needs-mfc := mfc140u
$(foreach a,x86 x64,$(foreach p,$(IMPORTING),$(eval $(call program,$(a),$(p),$(p),,,$(OUT)/tmp/$(a)/$(IMPORT_$(p)).a))))

# The DLLs themselves, of our own making: fx-absent.dll is what a person adds, mfc140u.dll what fx-redist brings.
# $(1) architecture, $(2) file, $(3) function, $(4) what it answers
define dll
$(2): fixtures/fx-absent.c fixtures/fx.h fixtures/fixtures.rc Makefile
	@mkdir -p $$(@D) $(OUT)/tmp/$(1)
	@$(call RC,$(1)) -Dfx_absent -DFILE_NAME='\"$(notdir $(2))\"' fixtures/fixtures.rc -O coff -o $(OUT)/tmp/$(1)/$(notdir $(2)).res
	@$(call CC,$(1)) $(CFLAGS) -DFX_EXPORT=$(3) -DFX_ANSWER='L"$(4)"' $$< $(OUT)/tmp/$(1)/$(notdir $(2)).res -shared \
		$(filter-out -municode,$(LDFLAGS)) -o $$@.new
	@mv -f $$@.new $$@ && echo "  $(1)/$(notdir $(2))"
endef
$(foreach a,x86 x64,$(eval $(call dll,$(a),$(OUT)/$(a)/fx-absent.dll,absent,the added DLL answers)))
$(foreach a,x86 x64,$(eval $(call dll,$(a),$(OUT)/tmp/$(a)/mfc140u.dll,fx_brought,the brought DLL answers)))
$(foreach a,x86 x64,$(eval $(call program,$(a),fx-redist,fx-redist,,-I $(OUT)/tmp/$(a) -DFX_BITS='\"$(a)\"',$(OUT)/tmp/$(a)/mfc140u.dll)))

# Installers. What is added at the end is what the real makers' files have there.
PAYLOAD := $(OUT)/x86/fx-hello.exe
unfinished = $(OUT)/tmp/x86/fx-setup-$(1).exe

# Flags, the marks, size of the header, size of all that follows; then the compressed data.
FINISH_nsis = printf '\000\000\000\000\357\276\255\336NullsoftInst\000\020\000\000\000\100\000\000' >> $(call unfinished,nsis); \
	head -c 16356 /dev/zero >> $(call unfinished,nsis)
FINISH_inno = printf 'Inno Setup Setup Data (6.4.3) (u)' >> $(call unfinished,inno); head -c 8159 /dev/zero >> $(call unfinished,inno)
# A real 7-Zip archive that holds setup.exe, after the settings block of the self-extractor.
FINISH_7z = printf ';!@Install@!UTF-8!\nTitle="Fx Hello"\nRunProgram="setup.exe"\n;!@InstallEnd@!' >> $(call unfinished,7z); \
	cat $(OUT)/tmp/setup.7z >> $(call unfinished,7z)

$(OUT)/tmp/setup.7z: $(OUT)/x86/fx-setup.exe
	@rm -rf $(OUT)/tmp/7z && mkdir -p $(OUT)/tmp/7z
	@cp $< $(OUT)/tmp/7z/setup.exe
	@TZ=UTC touch -t 202001010000 $(OUT)/tmp/7z/setup.exe
	@# Through ustar, which has no place for the times of access and creation: they differ from build to build.
	@COPYFILE_DISABLE=1 /usr/bin/tar -C $(OUT)/tmp/7z --format ustar --uid 0 --gid 0 -cf $(OUT)/tmp/setup.tar setup.exe
	@/usr/bin/tar --format 7zip -cf $@ @$(OUT)/tmp/setup.tar

$(eval $(call program,x86,fx-setup,fx-setup,-DFX_FAMILY=0,-DFX_FAMILY=0,$(PAYLOAD)))
$(foreach f,$(FAMILIES),$(eval $(call program,x86,fx-setup-$(f),fx-setup,-DFX_FAMILY=$(FAMILY_$(f)),-DFX_FAMILY=$(FAMILY_$(f)),\
	$(PAYLOAD) $(if $(filter 7z,$(f)),$(OUT)/tmp/setup.7z),$(FINISH_$(f)))))

$(OUT)/x64/fx-hello.msi: msi/make-msi.py $(OUT)/x64/fx-hello.exe $(OUT)/tmp/fx-hello.ico
	@/usr/bin/python3 $^ $(OUT)/tmp/fx-hello.msi
	@mv -f $(OUT)/tmp/fx-hello.msi $@ && echo "  x64/$(@F)"
