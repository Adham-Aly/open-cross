use objc2::{MainThreadMarker, rc::autoreleasepool};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication,
};
use objc2_core_foundation::{
    CFBoolean, CFDictionary, CFNumber, CFRetained, CFRunLoop, CFString, CFType, CGRect, kCFRunLoopDefaultMode,
};
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayBounds, CGError, CGEventSource, CGEventSourceStateID, CGEventType,
    CGGetActiveDisplayList, CGMainDisplayID, CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo,
    CGWindowListOption, kCGWindowAlpha, kCGWindowBounds, kCGWindowIsOnscreen, kCGWindowLayer, kCGWindowOwnerPID,
};
use std::{
    thread,
    time::{Duration, Instant},
};

/// Smaller ones are splash dots, tool tips and helper windows.
const LEAST_SIDE: f64 = 50.0;

/// Every Mac app with a Dock icon owns one window of this size that is never on the screen. macOS makes it, not the program.
const APPKIT_SIDE: f64 = 500.0;

/// How long a window may take to appear after its app was activated: a change of Space or an unfolding from the Dock.
const APPEARING: Duration = Duration::from_secs(2);

/// Titles and names are left out on purpose: they are nobody's business here.
#[derive(Clone, Copy, Debug)]
struct Window {
    owner: i32,
    /// 0 for ordinary windows, more for those that stay above others, as many games do. The desktop is below 0.
    layer: i32,
    width: f64,
    height: f64,
    alpha: f64,
    on_screen: bool,
}

/// Has one of these processes shown a window? It may be minimised, behind others or on another Space, or hidden by now: Wine
/// gives a window to macOS when it is first shown and takes it back when the program destroys it. Needs no permission.
pub fn has_window(pids: &[i32]) -> bool {
    window_owner(pids).is_some()
}

/// Is one of their windows on the screen now? Not one that is minimised, on another Space, or hidden by the program.
pub fn is_on_screen(pids: &[i32]) -> bool {
    !pids.is_empty() && windows().iter().any(|w| w.on_screen && counts(w, pids))
}

/// Does the frontmost window belong to one of them? The menu bar, the Dock and messages of macOS lie above all windows and do not
/// count.
pub fn is_in_front(pids: &[i32]) -> bool {
    !pids.is_empty() && has_front(&windows(), pids)
}

fn has_front(windows: &[Window], pids: &[i32]) -> bool {
    let mut visible = windows.iter().filter(|w| w.on_screen && counts(w, &[w.owner]));
    visible
        .find(|w| w.layer == 0 || pids.contains(&w.owner))
        .is_some_and(|w| pids.contains(&w.owner))
}

/// How long ago somebody pressed a key on this Mac. Which one, and in which app, is not known.
pub fn since_key() -> Duration {
    since(&[CGEventType::KeyDown, CGEventType::FlagsChanged])
}

/// The same for Command, Option, Control, Shift and fn.
pub fn since_modifier() -> Duration {
    since(&[CGEventType::FlagsChanged])
}

/// The same for keys and the buttons of the mouse.
pub fn since_press() -> Duration {
    since(&[
        CGEventType::KeyDown,
        CGEventType::LeftMouseDown,
        CGEventType::RightMouseDown,
        CGEventType::OtherMouseDown,
    ])
}

fn since(kinds: &[CGEventType]) -> Duration {
    let ago = |kind: &CGEventType| {
        let seconds = CGEventSource::seconds_since_last_event_type(CGEventSourceStateID::HIDSystemState, *kind);
        Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX)
    };
    kinds.iter().map(ago).min().unwrap_or(Duration::MAX)
}

/// Is one of their windows at least this large? Width and height in points.
pub fn has_window_of(pids: &[i32], width: f64, height: f64) -> bool {
    !pids.is_empty()
        && windows()
            .iter()
            .any(|w| counts(w, pids) && w.width >= width && w.height >= height)
}

/// Smaller ones tell nothing about full screen: messages, title pictures, and the small pictures that Stage Manager shows in
/// place of windows. In points.
const TELLING: (f64, f64) = (480.0, 360.0);

/// Does one of these processes cover a whole display? None when nobody can tell: it shows no window now, or only a small one.
pub fn covers_screen(pids: &[i32]) -> Option<bool> {
    if pids.is_empty() {
        return None;
    }
    covers(&windows(), pids, &screens())
}

fn covers(windows: &[Window], pids: &[i32], screens: &[(f64, f64)]) -> Option<bool> {
    let telling = |w: &&Window| w.on_screen && counts(w, pids) && w.width >= TELLING.0 && w.height >= TELLING.1;
    let mut own = windows.iter().filter(telling).peekable();
    own.peek()?;
    Some(own.any(|w| {
        screens
            .iter()
            .any(|(width, height)| w.width >= *width && w.height >= *height)
    }))
}

/// Width and height of every display, in points.
fn screens() -> Vec<(f64, f64)> {
    let (mut displays, mut count) = ([0; 32], 0);
    // SAFETY: both are valid places for the results, and the first has as much room as the call is told.
    let status = unsafe { CGGetActiveDisplayList(displays.len() as u32, displays.as_mut_ptr(), &raw mut count) };
    if status != CGError::Success {
        return Vec::new();
    }
    displays
        .iter()
        .take(count as usize)
        .map(|id| size_of_display(*id))
        .collect()
}

fn size_of_display(id: CGDirectDisplayID) -> (f64, f64) {
    let size = CGDisplayBounds(id).size;
    (size.width, size.height)
}

/// Width and height of the display with the menu bar, in points.
pub fn main_screen() -> (f64, f64) {
    size_of_display(CGMainDisplayID())
}

/// Which of these processes should come to the front: the owner of the frontmost window on the screen, else of any window.
/// macOS does not tell a window that is minimised or on another Space from one the program has hidden; `activate` finds out.
pub fn window_owner(pids: &[i32]) -> Option<i32> {
    if pids.is_empty() {
        return None;
    }
    choose_owner(&windows(), pids)
}

/// Brings a process to the front: macOS goes to its Space, and Wine takes a minimised window out of the Dock. False when the
/// process is in front but shows nothing within two seconds, because the program itself has hidden its window, for example
/// in the tray, or because macOS takes longer. macOS may refuse; nobody can tell then what kind of window it is, and the
/// answer is true. A process that macOS never lets come to the front is not tried, and the answer is false.
///
/// Only the active app may pass the front on to another, so this process becomes active for that moment. That needs the main
/// thread: false on any other.
pub fn activate(pid: i32) -> bool {
    autoreleasepool(|_| {
        let (Some(main), Some(app)) = (
            MainThreadMarker::new(),
            NSRunningApplication::runningApplicationWithProcessIdentifier(pid),
        ) else {
            return false;
        };
        if app.activationPolicy() == NSApplicationActivationPolicy::Prohibited {
            return false;
        }
        if app.isHidden() {
            app.unhide();
        }
        let own = NSApplication::sharedApplication(main);
        // A process that LaunchServices has started has the policy of an app from its first moment, but is none yet.
        let policy = own.activationPolicy();
        let is_app = own.isRunning();
        if !is_app {
            own.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            own.finishLaunching();
        }
        own.activate();
        wait_until(Duration::from_secs(1), || own.isActive());
        own.yieldActivationToApplication(&app);
        app.activateFromApplication_options(
            &NSRunningApplication::currentApplication(),
            NSApplicationActivationOptions::empty(),
        );
        let on_screen = || windows().iter().any(|w| w.on_screen && counts(w, &[pid]));
        let shown = wait_until(APPEARING, || app.isActive() && on_screen()) || !app.isActive() || on_screen();
        if !shown && !is_app {
            // The caller may start the program in this process next, which then needs its Dock icon.
            own.setActivationPolicy(policy);
        }
        shown
    })
}

/// False when `done` does not become true within `limit`. Lets this thread receive messages of macOS meanwhile.
fn wait_until(limit: Duration, done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + limit;
    while !done() {
        if Instant::now() >= end {
            return false;
        }
        // SAFETY: a constant of the system library.
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, 0.02, false);
        // A thread without anything to receive returns at once from the call above.
        thread::sleep(Duration::from_millis(10));
    }
    true
}

fn counts(window: &Window, pids: &[i32]) -> bool {
    let made_by_macos = !window.on_screen && window.width == APPKIT_SIDE && window.height == APPKIT_SIDE;
    window.layer >= 0
        && window.width > LEAST_SIDE
        && window.height > LEAST_SIDE
        && window.alpha > 0.0
        && !made_by_macos
        && pids.contains(&window.owner)
}

/// `windows` in the order of the screen, front to back.
fn choose_owner(windows: &[Window], pids: &[i32]) -> Option<i32> {
    let mut own = windows.iter().filter(|w| counts(w, pids));
    let first = own.clone().next();
    own.find(|w| w.on_screen).or(first).map(|w| w.owner)
}

/// Front to back. Empty without a window server, for example over SSH.
fn windows() -> Vec<Window> {
    let options = CGWindowListOption::OptionAll | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, 0) else {
        return Vec::new();
    };
    // SAFETY: the function is documented to return dictionaries with strings as keys and property list values.
    let list =
        unsafe { CFRetained::cast_unchecked::<objc2_core_foundation::CFArray<CFDictionary<CFString, CFType>>>(list) };
    list.iter().filter_map(|entry| read_window(&entry)).collect()
}

fn read_window(entry: &CFDictionary<CFString, CFType>) -> Option<Window> {
    // SAFETY: these are constants of the system library.
    let (owner, layer, bounds, alpha, on_screen) = unsafe {
        (
            kCGWindowOwnerPID,
            kCGWindowLayer,
            kCGWindowBounds,
            kCGWindowAlpha,
            kCGWindowIsOnscreen,
        )
    };
    let number = |key: &CFString| entry.get(key)?.downcast::<CFNumber>().ok();
    let bounds = entry.get(bounds)?.downcast::<CFDictionary>().ok()?;
    let mut frame = CGRect::default();
    // SAFETY: `frame` is a valid place for the result.
    if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &raw mut frame) } {
        return None;
    }
    Some(Window {
        owner: number(owner)?.as_i32()?,
        layer: number(layer)?.as_i32()?,
        width: frame.size.width,
        height: frame.size.height,
        alpha: number(alpha)?.as_f64()?,
        // The key is missing when the window is not on the screen.
        on_screen: entry
            .get(on_screen)
            .and_then(|v| v.downcast::<CFBoolean>().ok())
            .is_some_and(|v| v.as_bool()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Window = Window {
        owner: 7,
        layer: 0,
        width: 640.0,
        height: 480.0,
        alpha: 1.0,
        on_screen: true,
    };

    #[test]
    fn only_real_windows_of_the_given_processes_count() {
        assert!(counts(&WINDOW, &[3, 7]));
        assert!(!counts(&WINDOW, &[3]));
        // Wine puts windows that stay on top above the Dock.
        assert!(counts(&Window { layer: 21, ..WINDOW }, &[7]));
        assert!(!counts(&Window { layer: -1, ..WINDOW }, &[7]));
        assert!(!counts(&Window { alpha: 0.0, ..WINDOW }, &[7]));
        assert!(!counts(&Window { width: 50.0, ..WINDOW }, &[7]));
        assert!(!counts(&Window { height: 1.0, ..WINDOW }, &[7]));
    }

    #[test]
    fn a_window_off_the_screen_counts_but_not_the_one_macos_makes() {
        let hidden = Window {
            on_screen: false,
            ..WINDOW
        };
        assert!(counts(&hidden, &[7]));
        let macos = Window {
            width: 500.0,
            height: 500.0,
            ..hidden
        };
        assert!(!counts(&macos, &[7]));
        assert!(counts(
            &Window {
                on_screen: true,
                ..macos
            },
            &[7]
        ));
    }

    #[test]
    fn the_frontmost_visible_window_decides() {
        let hidden = Window {
            owner: 1,
            on_screen: false,
            ..WINDOW
        };
        let front = Window { owner: 2, ..WINDOW };
        let back = Window { owner: 3, ..WINDOW };
        assert_eq!(choose_owner(&[hidden, front, back], &[1, 2, 3]), Some(2));
        assert_eq!(choose_owner(&[hidden, front, back], &[1, 3]), Some(3));
        assert_eq!(choose_owner(&[hidden, front, back], &[1]), Some(1));
        assert_eq!(choose_owner(&[hidden, front, back], &[4]), None);
    }

    #[test]
    fn the_first_ordinary_window_is_in_front() {
        let of = |owner, layer| Window { owner, layer, ..WINDOW };
        let hidden = Window {
            on_screen: false,
            ..of(7, 0)
        };
        assert!(has_front(&[of(1, 25), hidden, of(7, 0), of(2, 0)], &[7]));
        assert!(!has_front(&[of(2, 0), of(7, 0)], &[7]));
        // A game that stays above all others is in front of what macOS shows there.
        assert!(has_front(&[of(1, 25), of(7, 21), of(2, 0)], &[7]));
        assert!(!has_front(&[of(1, 25)], &[7]) && !has_front(&[], &[7]));
        // The desktop has layers of its own.
        assert!(!has_front(&[of(1, -2_147_483_603), hidden], &[7]));
    }

    #[test]
    fn only_a_window_as_large_as_a_display_covers_it() {
        let screens = [(1512.0, 982.0), (2560.0, 1440.0)];
        let of = |width, height| Window {
            width,
            height,
            ..WINDOW
        };
        let all = |windows: &[Window]| covers(windows, &[7], &screens);
        assert_eq!(all(&[of(1512.0, 982.0)]), Some(true));
        assert_eq!(all(&[of(640.0, 480.0), of(2560.0, 1440.0)]), Some(true));
        // One that fills all the room below the menu bar.
        assert_eq!(all(&[of(1512.0, 949.0)]), Some(false));
        assert_eq!(all(&[of(155.0, 101.0)]), None);
        let hidden = Window {
            on_screen: false,
            ..of(1512.0, 982.0)
        };
        assert_eq!(all(&[hidden]), None);
        let another = Window {
            owner: 8,
            ..of(1512.0, 982.0)
        };
        assert_eq!(all(&[another]), None);
    }

    #[test]
    fn a_process_without_windows_has_none() {
        for pids in [&[std::process::id() as i32][..], &[]] {
            assert!(!has_window(pids));
            assert_eq!(window_owner(pids), None);
        }
        assert!(!activate(-1));
    }
}
