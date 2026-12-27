//! This Mac: can it run Windows programs, and what a report says about it. Nothing here names the person or the Mac.

use objc2::{msg_send, rc::Retained, runtime::AnyObject};
use oc_model::{Code, OcError, Result, brand};
use std::ffi::{CStr, c_void};

/// Set in the environment of a debug build, it answers for the Mac, as in `26.5.1 arm64 missing`: version, processor
/// (`arm64` or `intel`) and what macOS says about Windows programs (`yes`, `no` or `missing`).
pub const TEST_MAC: &str = "OPENCROSS_TEST_MAC";

/// What `os_cross_arch_is_supported` says for x86-64: "the kernel provides the set of cross-architecture features required by a
/// user-space compatibility layer". Newer than some versions of macOS, so it is looked up and not linked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Support {
    Yes,
    No,
    /// This macOS does not have the question.
    Missing,
}

struct Facts {
    version: String,
    apple_silicon: bool,
    support: Support,
}

/// The first thing every start does. Takes microseconds.
pub fn check() -> Result<()> {
    judge(&facts())
}

fn judge(mac: &Facts) -> Result<()> {
    let refuse = |code, detail: String| Err(OcError::new(code, detail).with("macos", mac.version.clone()));
    if !mac.apple_silicon {
        return refuse(Code::NotAppleSilicon, "this Mac has an Intel processor".into());
    }
    if is_older(&mac.version, brand::MINIMUM_MACOS) {
        return refuse(Code::MacTooOld, format!("this is macOS {}", mac.version));
    }
    // Without the question nothing is known against this Mac.
    if mac.support == Support::No {
        return refuse(
            Code::MacUnsuitable,
            format!("macOS {} does not support x86-64 programs here", mac.version),
        );
    }
    Ok(())
}

fn facts() -> Facts {
    let given = if cfg!(debug_assertions) {
        std::env::var(TEST_MAC).ok()
    } else {
        None
    };
    given.as_deref().and_then(facts_from).unwrap_or_else(|| Facts {
        version: text(c"kern.osproductversion").unwrap_or_default(),
        apple_silicon: number(c"hw.optional.arm64") == Some(1),
        support: support(),
    })
}

fn facts_from(given: &str) -> Option<Facts> {
    let [version, processor, support] = given.split_whitespace().collect::<Vec<_>>()[..] else {
        return None;
    };
    Some(Facts {
        version: version.into(),
        apple_silicon: processor == "arm64",
        support: match support {
            "yes" => Support::Yes,
            "no" => Support::No,
            _ => Support::Missing,
        },
    })
}

/// Of two versions like `26.6.1`. What is no version is not older.
pub fn is_older(version: &str, than: &str) -> bool {
    let numbers = |text: &str| -> Option<Vec<u32>> { text.split('.').map(|n| n.parse().ok()).collect() };
    match (numbers(version), numbers(than)) {
        (Some(version), Some(than)) => version < than,
        _ => false,
    }
}

fn support() -> Support {
    const X86_64: u32 = 1;
    // SAFETY: a name that ends with a zero byte, looked up in what every process has loaded.
    let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"os_cross_arch_is_supported".as_ptr()) };
    if found.is_null() {
        return Support::Missing;
    }
    // SAFETY: this is its declaration in os/arch/arm64.h.
    let ask: extern "C" fn(u32) -> bool = unsafe { std::mem::transmute::<*mut c_void, _>(found) };
    if ask(X86_64) { Support::Yes } else { Support::No }
}

/// Like `27.2.1`.
pub fn version() -> String {
    facts().version
}

/// Can the processor count the smallest numbers as zero without the program's wish, by a switch of its own (Arm calls the
/// feature AFP)? An M4 has it. `crates/oc-engine/data/engines.toml` says what follows from it.
pub fn has_afp() -> bool {
    number(c"hw.optional.arm.FEAT_AFP") == Some(1)
}

/// Lines for a report: key and value.
pub fn description() -> Vec<(&'static str, String)> {
    let known = |name| text(name).unwrap_or_else(|| "unknown".into());
    let mac = facts();
    let memory = number(c"hw.memsize").unwrap_or_default() >> 30;
    let support = match mac.support {
        Support::Yes => "yes",
        Support::No => "no",
        Support::Missing => "this macOS cannot tell",
    };
    vec![
        ("macOS", format!("{} ({})", mac.version, known(c"kern.osversion"))),
        (
            "Mac",
            format!(
                "{}, {}, {memory} GB",
                known(c"hw.model"),
                known(c"machdep.cpu.brand_string")
            ),
        ),
        ("macOS supports x86-64 programs", support.into()),
        ("Metal", metal().unwrap_or_else(|| "not available".into())),
    ]
}

/// What the graphics processor can do, in Apple's words: `Metal 4, Apple 9`.
fn metal() -> Option<String> {
    const METAL: &CStr = c"/System/Library/Frameworks/Metal.framework/Metal";
    /// `MTLGPUFamily`: Metal 3 and 4 are 5001 and 5002, Apple 1 is 1001.
    const VERSIONS: std::ops::RangeInclusive<isize> = 5001..=5009;
    const APPLE: std::ops::RangeInclusive<isize> = 1001..=1029;
    // Only a report needs it, so programs that start do not wait for it.
    // SAFETY: a library of macOS, by its full path. It stays loaded.
    let library = unsafe { libc::dlopen(METAL.as_ptr(), libc::RTLD_LAZY) };
    if library.is_null() {
        return None;
    }
    // SAFETY: a name that ends with a zero byte, in the library from above.
    let found = unsafe { libc::dlsym(library, c"MTLCreateSystemDefaultDevice".as_ptr()) };
    if found.is_null() {
        return None;
    }
    // SAFETY: this is its declaration in MTLDevice.h. It gives a new object or null.
    let create: extern "C" fn() -> *mut AnyObject = unsafe { std::mem::transmute::<*mut c_void, _>(found) };
    // SAFETY: the object is ours.
    let device = unsafe { Retained::from_raw(create()) }?;
    let newest = |mut families: std::ops::RangeInclusive<isize>, first: isize| {
        // SAFETY: a method of every MTLDevice, with a number and a yes or no.
        families
            .rfind(|family| unsafe { msg_send![&*device, supportsFamily: *family] })
            .map(|f| f - first)
    };
    let version = newest(VERSIONS, 4998)?;
    let apple = newest(APPLE, 1000).map_or(String::new(), |n| format!(", Apple {n}"));
    Some(format!("Metal {version}{apple}"))
}

fn text(name: &CStr) -> Option<String> {
    let mut value = [0u8; 256];
    let length = sysctl(name, &mut value)?;
    let text = String::from_utf8_lossy(&value[..length])
        .trim_end_matches('\0')
        .trim()
        .to_owned();
    (!text.is_empty()).then_some(text)
}

/// Numbers have four or eight bytes.
fn number(name: &CStr) -> Option<u64> {
    let mut value = [0u8; 8];
    sysctl(name, &mut value).map(|_| u64::from_ne_bytes(value))
}

fn sysctl(name: &CStr, value: &mut [u8]) -> Option<usize> {
    let mut length = value.len();
    let to = value.as_mut_ptr().cast();
    // SAFETY: the name ends with a zero byte, and `length` is the size of `value`.
    let status = unsafe { libc::sysctlbyname(name.as_ptr(), to, &mut length, std::ptr::null_mut(), 0) };
    (status == 0).then_some(length)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(given: &str) -> Option<(Code, Option<String>)> {
        let refusal = judge(&facts_from(given).unwrap()).err()?;
        Some((refusal.code, refusal.params.get("macos").cloned()))
    }

    #[test]
    fn every_kind_of_mac_gets_its_answer() {
        let old = |version: &str| Some((Code::MacTooOld, Some(version.to_owned())));
        assert_eq!(answer("26.6 arm64 yes"), None);
        assert_eq!(answer("26.6.0 arm64 yes"), None);
        assert_eq!(answer("26.7.3 arm64 yes"), None);
        assert_eq!(answer("27.0 arm64 yes"), None);
        assert_eq!(answer("26.10 arm64 yes"), None);
        assert_eq!(answer("26.5.9 arm64 missing"), old("26.5.9"));
        assert_eq!(answer("15.7 arm64 missing"), old("15.7"));
        assert_eq!(
            answer("26.7 arm64 no"),
            Some((Code::MacUnsuitable, Some("26.7".into())))
        );
        // Only a later macOS that has dropped the question.
        assert_eq!(answer("31.0 arm64 missing"), None);
        assert_eq!(answer("26.4 intel missing").unwrap().0, Code::NotAppleSilicon);
        assert_eq!(answer("? arm64 yes"), None);
    }

    /// These tests run on a Mac that can run Windows programs.
    #[test]
    fn this_mac_is_described() {
        let mac = facts();
        assert!(mac.apple_silicon && !is_older(&mac.version, brand::MINIMUM_MACOS));
        assert_ne!(mac.support, Support::Missing);
        let lines = description();
        let value = |key| lines.iter().find(|(k, _)| *k == key).unwrap().1.clone();
        assert!(value("macOS").starts_with(&format!("{} (", mac.version)), "{lines:?}");
        assert!(
            value("Mac").contains("Apple M") && !value("Mac").contains(" 0 GB"),
            "{lines:?}"
        );
        assert!(value("Metal").starts_with("Metal "), "{lines:?}");
    }

    #[test]
    fn a_name_macos_does_not_know_is_no_answer() {
        assert_eq!((text(c"kern.nothing"), number(c"hw.nothing")), (None, None));
    }
}
