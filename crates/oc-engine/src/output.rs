//! Reading what the engine prints.

/// Does this line report the end of a program by a fault? The engine writes the first kind before anything else, whatever
/// the fault; the second is how a .NET program ends.
pub fn is_crash(line: &str) -> bool {
    (line.contains("wine: ") && line.contains(", starting debugger...")) || line.contains("FATAL UNHANDLED EXCEPTION:")
}

/// Does the engine say that it could not begin a program at all? Then not a single instruction of the program has run.
pub fn is_no_beginning(line: &str) -> bool {
    line.starts_with("wine: failed to load ") && line.contains("/ntdll.dll error ")
}

/// Does the engine say that it has ended a thread of a program because of a fault of its own? The program was not asked, and the
/// rest of it may wait for that thread for ever. The line names the thread and not the program, and it may be cut into another
/// one: everything in a session prints into one log.
pub fn is_lost_thread(line: &str) -> bool {
    line.contains(":err:virtual:virtual_setup_exception nested exception on signal stack ")
}

/// The last part of what the engine's debugger writes about a crash.
pub fn ends_crash_report(line: &str) -> bool {
    line.starts_with("System information:")
}

/// Does the engine say this about itself? Such lines help nobody who reads what a command answers. Errors of programs are
/// not among them.
pub fn is_from_engine(line: &str) -> bool {
    line.starts_with("compatdb:")
        || line.starts_with("msync:")
        || line.contains(":fixme:dbghelp")
        || (line.contains("failed to create driver") && line.contains("winebth"))
        || (line.contains("Error running cmd") && line.contains("winemenubuilder.exe"))
}

/// The DLL a line names as missing, in lower case, for example `x3daudio1_7.dll`.
pub fn missing_dll(line: &str) -> Option<String> {
    let (_, rest) = line.split_once("err:module:import_dll Library ")?;
    let (name, rest) = rest.split_once(" (which is needed by ")?;
    (rest.trim_end().ends_with(") not found") && !name.is_empty()).then(|| name.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_that_the_engine_ended_is_seen() {
        for line in [
            "01a4:err:virtual:virtual_setup_exception nested exception on signal stack addr 0x202f4e864 stack 0x20c45d920",
            // Cut into a line that Steam was printing.
            "[200024:err:virtual:virtual_setup_exception nested exception on signal stack addr 0x20daeb864 stack 0x20e5ae6b0",
        ] {
            assert!(is_lost_thread(line) && !is_crash(line), "{line}");
        }
        for line in [
            "01b4:err:crypt:check_and_store_certs CERT_FIRST_USER_PROP_ID property absent for cert 014C3A90.",
            "[2025-12-26 00:02:31] Shutdown",
            "nested exception on signal stack",
        ] {
            assert!(!is_lost_thread(line), "{line}");
        }
    }
}
