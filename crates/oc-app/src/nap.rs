//! Keeps macOS from slowing Windows programs down in the background.
//!
//! About half a minute after its window was last in front, macOS gives a program a few per cent of a processor ("App Nap").
//! Programs of the engine that have a window run under one bundle ID, whose preferences can forbid that. The person's own
//! choice there always counts, and what we add we take away again.

use crate::disk::mark;
use objc2_core_foundation::{
    CFBoolean, CFPreferencesCopyValue, CFPreferencesSetValue, CFPreferencesSynchronize, CFString,
    kCFPreferencesAnyHost, kCFPreferencesCurrentUser,
};
use oc_bottles::safe_fs;
use oc_model::*;

/// The engine's name for its programs, and the key macOS looks at.
const DOMAIN: &str = oc_engine::IDENTITY;
const KEY: &str = "NSAppSleepDisabled";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nap {
    /// Nobody has said anything: macOS slows programs down.
    Unset,
    Off,
    /// Any other value.
    Other,
}

/// The one preference this is about. Tests have their own, so that they never write the real one.
pub trait NapPreference: Send + Sync {
    fn read(&self) -> Nap;
    fn turn_off(&self) -> Result<()>;
    fn forget(&self) -> Result<()>;
}

/// The real one of this person, on any Mac.
pub(crate) struct EnginePreference;

impl EnginePreference {
    fn write(value: Option<&CFBoolean>) -> Result<()> {
        let (key, domain) = (CFString::from_static_str(KEY), CFString::from_static_str(DOMAIN));
        // SAFETY: constants of the system.
        let (user, host) = unsafe { (kCFPreferencesCurrentUser, kCFPreferencesAnyHost) };
        // SAFETY: a boolean is a value that preferences can hold, and None removes the key.
        unsafe { CFPreferencesSetValue(&key, value.map(AsRef::as_ref), &domain, user, host) };
        if CFPreferencesSynchronize(&domain, user, host) {
            Ok(())
        } else {
            Err(OcError::new(
                Code::Internal,
                format!("macOS did not save the preferences of {DOMAIN}"),
            ))
        }
    }
}

impl NapPreference for EnginePreference {
    fn read(&self) -> Nap {
        let (key, domain) = (CFString::from_static_str(KEY), CFString::from_static_str(DOMAIN));
        // SAFETY: constants of the system.
        let (user, host) = unsafe { (kCFPreferencesCurrentUser, kCFPreferencesAnyHost) };
        match CFPreferencesCopyValue(&key, &domain, user, host) {
            None => Nap::Unset,
            Some(value) if value.downcast_ref::<CFBoolean>().is_some_and(CFBoolean::as_bool) => Nap::Off,
            Some(_) => Nap::Other,
        }
    }
    fn turn_off(&self) -> Result<()> {
        Self::write(Some(CFBoolean::new(true)))
    }
    fn forget(&self) -> Result<()> {
        Self::write(None)
    }
}

/// At every start. Does nothing when there is any value.
pub(crate) fn prevent(l: &Layout, preference: &dyn NapPreference) -> Result<()> {
    if preference.read() != Nap::Unset {
        return Ok(());
    }
    // First: without it nobody would know later that this is ours.
    mark(&l.nap_mark(), "note that App Nap is turned off by us");
    if l.nap_mark().is_file() {
        preference.turn_off()?;
        tracing::info!("macOS no longer slows Windows programs down in the background");
    }
    Ok(())
}

/// Takes away what `prevent` has added, unless the person has changed it since.
pub(crate) fn allow_again(l: &Layout, preference: &dyn NapPreference) -> Result<()> {
    if l.nap_mark().is_file() {
        if preference.read() == Nap::Off {
            preference.forget()?;
        }
        safe_fs::remove(&l.nap_mark())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fake {
        value: Mutex<Nap>,
        fails: bool,
    }
    impl Fake {
        fn new(value: Nap) -> Self {
            Self {
                value: Mutex::new(value),
                fails: false,
            }
        }
        fn set(&self, value: Nap) -> Result<()> {
            if self.fails {
                return Err(OcError::new(Code::Internal, "the test says no"));
            }
            *self.value.lock().unwrap() = value;
            Ok(())
        }
    }
    impl NapPreference for Fake {
        fn read(&self) -> Nap {
            *self.value.lock().unwrap()
        }
        fn turn_off(&self) -> Result<()> {
            self.set(Nap::Off)
        }
        fn forget(&self) -> Result<()> {
            self.set(Nap::Unset)
        }
    }
    fn layout() -> (tempfile::TempDir, Layout) {
        let dir = tempfile::tempdir().unwrap();
        let l = Layout::inside(&dir.path().canonicalize().unwrap());
        std::fs::create_dir_all(&l.support).unwrap();
        (dir, l)
    }

    #[test]
    fn what_we_added_goes_again() {
        let (_dir, l) = layout();
        let p = Fake::new(Nap::Unset);
        for _ in 0..2 {
            prevent(&l, &p).unwrap();
            assert_eq!(p.read(), Nap::Off);
        }
        allow_again(&l, &p).unwrap();
        assert_eq!(p.read(), Nap::Unset);
        assert!(!l.nap_mark().exists());
    }

    #[test]
    fn what_the_person_has_set_stays() {
        for own in [Nap::Off, Nap::Other] {
            let (_dir, l) = layout();
            let p = Fake::new(own);
            prevent(&l, &p).unwrap();
            allow_again(&l, &p).unwrap();
            assert_eq!(p.read(), own);
        }
        // Changed after us.
        let (_dir, l) = layout();
        let p = Fake::new(Nap::Unset);
        prevent(&l, &p).unwrap();
        p.set(Nap::Other).unwrap();
        prevent(&l, &p).unwrap();
        allow_again(&l, &p).unwrap();
        assert_eq!(p.read(), Nap::Other);
    }

    #[test]
    fn nothing_is_added_that_could_not_be_remembered() {
        let (_dir, l) = layout();
        std::fs::create_dir(l.nap_mark()).unwrap();
        let p = Fake::new(Nap::Unset);
        prevent(&l, &p).unwrap();
        assert_eq!(p.read(), Nap::Unset);
    }

    #[test]
    fn a_failure_is_told_and_can_be_repeated() {
        let (_dir, l) = layout();
        let mut p = Fake::new(Nap::Unset);
        p.fails = true;
        assert!(prevent(&l, &p).is_err());
        p.fails = false;
        prevent(&l, &p).unwrap();
        p.fails = true;
        assert!(allow_again(&l, &p).is_err());
        assert!(l.nap_mark().is_file());
    }
}
