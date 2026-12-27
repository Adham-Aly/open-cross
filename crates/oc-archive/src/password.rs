//! The password of a locked archive, on its way from the person to the reader of the archive and nowhere else.

use oc_model::*;
use std::fmt;
use zeroize::Zeroizing;

/// It is overwritten in memory when it is dropped, and cannot be printed, copied or saved.
pub struct Password(Zeroizing<String>);

impl Password {
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    pub(crate) fn text(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password")
    }
}

/// Whoever can ask the person.
pub trait AskPassword: Sync {
    /// May take as long as the person does. `archive` is the name of the file, and `again` says that the last answer was
    /// wrong. An error, such as `cancelled`, ends the work.
    fn password(&self, archive: &str, again: bool) -> Result<Password>;
}

/// For work that nobody watches.
pub(crate) struct NobodyThere;

impl AskPassword for NobodyThere {
    fn password(&self, archive: &str, _again: bool) -> Result<Password> {
        Err(OcError::new(Code::ArchiveLocked, format!("{archive} needs a password")))
    }
}

/// Why an archive could not be opened.
pub(crate) enum Fault {
    /// Without a password, or with this one.
    Locked {
        /// The size of what it holds, when it tells.
        unpacked: Option<u64>,
    },
    /// It goes on where the file ends.
    CutOff(OcError),
    Other(OcError),
}

impl From<OcError> for Fault {
    fn from(e: OcError) -> Self {
        Self::Other(e)
    }
}

/// The person is asked only for what is locked, and once for archives in each other that share a password.
pub(crate) struct Keys<'a> {
    ask: &'a dyn AskPassword,
    known: Option<Password>,
}

impl<'a> Keys<'a> {
    pub fn new(ask: &'a dyn AskPassword) -> Self {
        Self { ask, known: None }
    }

    pub fn open<T>(&mut self, archive: &str, open: impl Fn(Option<&Password>) -> Result<T, Fault>) -> Result<T, Fault> {
        let is_locked = |opened: &Result<T, Fault>| matches!(opened, Err(Fault::Locked { .. }));
        let mut opened = open(None);
        if is_locked(&opened) && self.known.is_some() {
            opened = open(self.known.as_ref());
        }
        let mut again = false;
        while is_locked(&opened) {
            let password = self.ask.password(archive, again)?;
            opened = open(Some(&password));
            self.known = Some(password);
            again = true;
        }
        opened
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Answers(Mutex<Vec<&'static str>>, Mutex<Vec<(String, bool)>>);

    impl AskPassword for Answers {
        fn password(&self, archive: &str, again: bool) -> Result<Password> {
            self.1.lock().unwrap().push((archive.into(), again));
            let next = self.0.lock().unwrap().pop();
            next.map(|text| Password::new(text.into()))
                .ok_or_else(|| OcError::new(Code::Cancelled, "enough"))
        }
    }

    #[test]
    fn it_is_asked_for_until_it_is_right_and_only_once() {
        let person = Answers(Mutex::new(vec!["other", "right", "wrong"]), Mutex::default());
        let mut keys = Keys::new(&person);
        let locked = |right: &'static str| {
            move |password: Option<&Password>| match password {
                Some(given) if given.text() == right => Ok(()),
                _ => Err(Fault::Locked { unpacked: None }),
            }
        };
        assert!(keys.open("outer.rar", locked("right")).is_ok());
        assert!(keys.open("inner.7z", locked("right")).is_ok());
        assert!(keys.open("open.zip", |_| Ok(())).is_ok());
        assert!(keys.open("other.7z", locked("other")).is_ok());
        let cancelled = keys.open("last.7z", locked("never"));
        assert!(matches!(cancelled, Err(Fault::Other(e)) if e.code == Code::Cancelled));
        let asked = person.1.lock().unwrap().clone();
        let asked: Vec<_> = asked.iter().map(|(name, again)| (&**name, *again)).collect();
        let expected = [
            ("outer.rar", false),
            ("outer.rar", true),
            ("other.7z", false),
            ("last.7z", false),
        ];
        assert_eq!(asked, expected);
    }

    #[test]
    fn it_never_shows() {
        assert_eq!(format!("{:?}", Password::new("secret".into())), "Password");
    }
}
