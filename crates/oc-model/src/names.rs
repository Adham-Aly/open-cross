use crate::{Code, FixId, Graphics, Maths};
use serde::de::{IntoDeserializer, value::Error};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// Prints and parses a plain enum with the spelling it has in files.
macro_rules! names {
    ($($t:ty),*) => { $(
        impl fmt::Display for $t {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.serialize(f)
            }
        }
        impl FromStr for $t {
            type Err = Error;
            fn from_str(s: &str) -> Result<Self, Error> {
                Self::deserialize(s.into_deserializer())
            }
        }
    )* };
}
names!(Code, FixId, Graphics, Maths);
