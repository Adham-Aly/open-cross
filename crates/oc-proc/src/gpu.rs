//! What the graphics driver has noted about processes. It needs no permission, and of other processes only the number is seen.

use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    ptr::{self, NonNull},
};

/// One object of the kernel's registry of devices, or a list of them.
struct Object(u32);
impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: the number is one the functions below gave us, and nobody uses it after this.
        unsafe { IOObjectRelease(self.0) };
    }
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(class: *const c_char) -> *mut c_void;
    /// Takes the dictionary over.
    fn IOServiceGetMatchingService(port: u32, matching: *mut c_void) -> u32;
    fn IORegistryEntryGetChildIterator(entry: u32, plane: *const c_char, list: *mut u32) -> c_int;
    fn IOIteratorNext(list: u32) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: &CFString,
        allocator: *const c_void,
        options: u32,
    ) -> *mut CFType;
    fn IOObjectRelease(object: u32) -> c_int;
}

/// The graphics chip. Its children are the connections of the processes that use it.
const CHIP: &CStr = c"IOAccelerator";
const PLANE: &CStr = c"IOService";

/// How long the graphics chip has worked for these processes since they started, in nanoseconds. None when none of them has
/// made a device to draw with, as programs that draw with the processor only, or when macOS does not say.
///
/// Every interface goes through this driver: Direct3D in each of the engine's sets, OpenGL and Vulkan. 0 means that there is a
/// device and nothing was ever drawn with it. A single frame counts already, and a program that draws all the time grows by
/// milliseconds each second.
pub fn graphics_time(pids: &[i32]) -> Option<u64> {
    // SAFETY: the name is a C string. The dictionary this makes is taken over by the second function.
    let chip = unsafe { IOServiceGetMatchingService(0, IOServiceMatching(CHIP.as_ptr())) };
    let chip = object(chip)?;
    let mut list = 0;
    // SAFETY: the object is alive, the name is a C string, and the number is written to `list`.
    unsafe { IORegistryEntryGetChildIterator(chip.0, PLANE.as_ptr(), &raw mut list) };
    let list = object(list)?;
    // SAFETY: the list is alive.
    let connections = std::iter::from_fn(|| object(unsafe { IOIteratorNext(list.0) }));
    connections
        .filter(|c| owner(c).is_some_and(|pid| pids.contains(&pid)))
        .filter_map(|c| time(&c))
        .reduce(u64::saturating_add)
}

fn object(number: u32) -> Option<Object> {
    (number != 0).then_some(Object(number))
}

fn property(entry: &Object, key: &'static str) -> Option<CFRetained<CFType>> {
    // SAFETY: the object is alive. The value is ours to release, which `CFRetained` does.
    unsafe {
        let value = IORegistryEntryCreateCFProperty(entry.0, &CFString::from_static_str(key), ptr::null(), 0);
        NonNull::new(value).map(|v| CFRetained::from_raw(v))
    }
}

/// `pid 1234, name`
fn owner(connection: &Object) -> Option<i32> {
    let text = property(connection, "IOUserClientCreator")?
        .downcast::<CFString>()
        .ok()?;
    let text = text.to_string();
    text.strip_prefix("pid ")?.split(',').next()?.parse().ok()
}

/// One entry for each device. The engine is connected without any, for its windows.
fn time(connection: &Object) -> Option<u64> {
    let uses = property(connection, "AppUsage")?.downcast::<CFArray>().ok()?;
    // SAFETY: every element of a list from the registry is a value of Core Foundation.
    let uses = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(uses) };
    let key = CFString::from_static_str("accumulatedGPUTime");
    let times = uses.iter().filter_map(|one| {
        let one = one.downcast::<CFDictionary>().ok()?;
        // SAFETY: the registry's dictionaries go from strings to values of Core Foundation.
        let one = unsafe { CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(one) };
        let time = one.get(&key)?.downcast::<CFNumber>().ok()?;
        u64::try_from(time.as_i64()?).ok()
    });
    times.reduce(u64::saturating_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_without_graphics_is_told_from_all_others() {
        assert_eq!(graphics_time(&[std::process::id() as i32]), None);
        assert_eq!(graphics_time(&[]), None);
    }
}
