//! Small valid Windows programs.

use oc_model::Arch;

const HEADERS: u32 = 0x400;
const SECTION: u32 = 0x1000;

/// A program that would do nothing on Windows: a header, one section with a `ret`, and imports when asked for.
#[derive(Clone, Debug)]
pub struct Pe {
    arch: Arch,
    gui: bool,
    dll: bool,
    builtin: bool,
    imports: Vec<String>,
}

impl Pe {
    pub fn new(arch: Arch) -> Self {
        Self {
            arch,
            gui: true,
            dll: false,
            builtin: false,
            imports: Vec::new(),
        }
    }
    pub fn console(mut self) -> Self {
        self.gui = false;
        self
    }
    pub fn dll(mut self) -> Self {
        self.dll = true;
        self
    }
    /// With the mark of the engine's own stand-ins.
    pub fn builtin(mut self) -> Self {
        self.builtin = true;
        self
    }
    /// Imports one function of this DLL.
    pub fn imports(mut self, dll: &str) -> Self {
        self.imports.push(dll.into());
        self
    }

    pub fn build(&self) -> Vec<u8> {
        let wide = self.arch != Arch::X86;
        let (machine, optional_size) = match self.arch {
            Arch::X86 => (0x14c_u16, 224_u16),
            Arch::X64 => (0x8664, 240),
            Arch::Arm64 => (0xaa64, 240),
        };
        let content = self.section(if wide { 8 } else { 4 });
        let raw_size = (content.len() as u32).next_multiple_of(0x200);

        let mut out = vec![0; 0x80];
        out[..2].copy_from_slice(b"MZ");
        out[0x3c] = 0x80;
        if self.builtin {
            out[0x40..0x50].copy_from_slice(b"Wine builtin DLL");
        }
        out.extend(b"PE\0\0");
        out.extend(machine.to_le_bytes());
        out.extend(1_u16.to_le_bytes());
        out.extend([0; 12]);
        out.extend(optional_size.to_le_bytes());
        let characteristics = 0x2 | if wide { 0x20 } else { 0x100 } | if self.dll { 0x2000 } else { 0 };
        out.extend((characteristics as u16).to_le_bytes());

        let start = out.len();
        let mut u32s = |values: &[u32]| values.iter().for_each(|v| out.extend(v.to_le_bytes()));
        // Magic and linker version, sizes of code and data, entry point, start of code.
        u32s(&[if wide { 0x20b } else { 0x10b }, raw_size, 0, 0, SECTION, SECTION]);
        // Base address, alignments, versions, size of the image and of the headers, checksum.
        if wide {
            u32s(&[0x4000_0000, 1])
        } else {
            u32s(&[0, 0x40_0000])
        }
        u32s(&[SECTION, 0x200, 6, 0, 6, 0, SECTION * 2, HEADERS, 0]);
        u32s(&[if self.gui { 2 } else { 3 }]);
        // Stack and heap: 1 MB and 4 KB each.
        for size in [0x10_0000, 0x1000, 0x10_0000, 0x1000] {
            if wide { u32s(&[size, 0]) } else { u32s(&[size]) }
        }
        u32s(&[0, 16, 0, 0]);
        if self.imports.is_empty() {
            u32s(&[0, 0]);
        } else {
            u32s(&[SECTION + 0x10, (self.imports.len() as u32 + 1) * 20]);
        }
        out.resize(start + usize::from(optional_size), 0);

        out.extend(b".text\0\0\0");
        for value in [content.len() as u32, SECTION, raw_size, HEADERS, 0, 0, 0, 0xe000_0020] {
            out.extend(value.to_le_bytes());
        }
        out.resize(HEADERS as usize, 0);
        out.extend(content);
        out.resize((HEADERS + raw_size) as usize, 0);
        out
    }

    /// Code, then the import table, whose entries each have one function called `f`.
    fn section(&self, pointer: usize) -> Vec<u8> {
        let mut out = vec![0xc3];
        out.resize(0x10, 0);
        if self.imports.is_empty() {
            return out;
        }
        let table = out.len();
        out.resize(table + (self.imports.len() + 1) * 20, 0);
        for (i, dll) in self.imports.iter().enumerate() {
            let place = |out: &Vec<u8>| SECTION + out.len() as u32;
            let function = place(&out);
            out.extend(b"\0\0f\0");
            let name = place(&out);
            out.extend(dll.as_bytes());
            out.push(0);
            out.resize(out.len().next_multiple_of(8), 0);
            let lookup = place(&out);
            // The same list twice: names, and where Windows puts the addresses.
            for value in [function, 0, function, 0] {
                let end = out.len() + pointer;
                out.extend(value.to_le_bytes());
                out.resize(end, 0);
            }
            let entry = table + i * 20;
            for (at, value) in [(0, lookup), (12, name), (16, lookup + 2 * pointer as u32)] {
                out[entry + at..entry + at + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        out
    }
}

/// The architecture in a program's header; None when it is no Windows program.
pub fn arch_of(program: &[u8]) -> Option<Arch> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(program.get(at..at + 2)?.try_into().ok()?));
    let header = u32::from_le_bytes(program.get(0x3c..0x40)?.try_into().ok()?) as usize;
    if !program.starts_with(b"MZ") || program.get(header..header + 4)? != b"PE\0\0" {
        return None;
    }
    match u16_at(header + 4)? {
        0x14c => Some(Arch::X86),
        0x8664 => Some(Arch::X64),
        0xaa64 => Some(Arch::Arm64),
        _ => None,
    }
}
