//! Signs a test program the way Microsoft signs its installers: `sign <file> "<what the signature calls it>"`. Only debug
//! builds of the app take it for real.

use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    let mut arguments = env::args_os().skip(1);
    let (Some(file), Some(name)) = (arguments.next().map(PathBuf::from), arguments.next()) else {
        return Err(io::Error::other("sign <file> <name>"));
    };
    let signed = oc_inspect::samples::sign_as_microsoft(&fs::read(&file)?, &name.to_string_lossy());
    fs::write(file, signed)
}
