//! The window of a fake program: tiny, in a corner, behind everything else. It never takes the keyboard or the mouse, and its
//! process cannot become the active app.

use objc2::{MainThreadMarker, MainThreadOnly, msg_send, rc::Retained, runtime::AnyObject, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSPanel, NSScreen,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize};
use oc_testkit::machine::Look;
use std::{
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
};

/// More than 50, or the app takes it for no real window.
const SIZE: f64 = 60.0;

/// A window of this size is no message. Nobody sees it: it is as good as transparent.
const LARGE: (f64, f64) = (640.0, 480.0);
const FAINT: f64 = 0.01;

#[link(name = "Metal", kind = "framework")]
unsafe extern "C" {
    fn MTLCreateSystemDefaultDevice() -> *mut AnyObject;
}

/// Connects this process to the graphics chip and, if `draws`, has it do something.
fn use_graphics_chip(draws: bool) {
    // SAFETY: the function gives a new object or null, and the messages are those of Metal's protocols with their types.
    // Both objects live as long as the process.
    unsafe {
        let Some(device) = Retained::from_raw(MTLCreateSystemDefaultDevice()) else {
            crate::log("oc-fake-wine: this Mac has no graphics chip");
            return;
        };
        let queue: Option<Retained<AnyObject>> = msg_send![&device, newCommandQueue];
        if let Some(queue) = queue {
            if draws {
                let size: usize = 1 << 24;
                let memory: Retained<AnyObject> = msg_send![&device, newBufferWithLength: size, options: 0usize];
                let commands: Retained<AnyObject> = msg_send![&queue, commandBuffer];
                let encoder: Retained<AnyObject> = msg_send![&commands, blitCommandEncoder];
                let all = NSRange::new(0, size);
                let _: () = msg_send![&encoder, fillBuffer: &*memory, range: all, value: 1u8];
                let _: () = msg_send![&encoder, endEncoding];
                let _: () = msg_send![&commands, commit];
                let _: () = msg_send![&commands, waitUntilCompleted];
            }
            std::mem::forget(queue);
        }
        std::mem::forget(device);
    }
}

/// The window, once it is there. It lives as long as the process.
static WINDOW: AtomicPtr<AnyObject> = AtomicPtr::new(ptr::null_mut());

/// Takes it off the screen. For any thread; false before the window has come.
pub fn hide() -> bool {
    let window = WINDOW.load(Ordering::Acquire);
    if window.is_null() {
        return false;
    }
    // SAFETY: the object lives as long as the process, any thread may send this message, and it runs the other one, which takes
    // one object or none, on the main thread.
    let () = unsafe {
        msg_send![
            window,
            performSelectorOnMainThread: sel!(orderOut:),
            withObject: ptr::null::<AnyObject>(),
            waitUntilDone: true,
        ]
    };
    true
}

/// Shows it for as long as the process lives. Only for the main thread.
pub fn show(look: Look) -> ! {
    let main = MainThreadMarker::new().expect("windows belong to the main thread");
    let app = NSApplication::sharedApplication(main);
    app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    let (width, height) = if look == Look::Tiny { (SIZE, SIZE) } else { LARGE };
    let mut place = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height));
    if look == Look::Covering {
        place = NSScreen::screens(main)
            .firstObject()
            .map_or(place, |screen| screen.frame());
    }
    let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
    let window = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(main),
        place,
        style,
        NSBackingStoreType::Buffered,
        false,
    );
    window.setBackgroundColor(Some(&NSColor::systemGrayColor()));
    if look != Look::Tiny {
        window.setAlphaValue(FAINT);
    }
    if matches!(look, Look::Empty | Look::Drawn) {
        use_graphics_chip(look == Look::Drawn);
    }
    window.setHidesOnDeactivate(false);
    window.setBecomesKeyOnlyIfNeeded(true);
    window.setIgnoresMouseEvents(true);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    window.orderBack(None);
    WINDOW.store(Retained::into_raw(window).cast(), Ordering::Release);
    app.run();
    unreachable!("the app is never told to end")
}
