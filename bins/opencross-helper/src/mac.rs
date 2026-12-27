//! What the watcher shows to the person and hands to other Mac programs.

use crate::links::{Answer, Desk};
use objc2_core_foundation::{
    CFOptionFlags, CFString, CFUserNotification, kCFUserNotificationDefaultResponse, kCFUserNotificationOtherResponse,
    kCFUserNotificationPlainAlertLevel,
};
use std::process::{Command, Stdio};
use url::Url;

/// An unanswered question counts as no.
const PATIENCE_SECONDS: f64 = 120.0;
const SHOWN_ADDRESS: usize = 200;

pub struct Mac;

impl Desk for Mac {
    fn ask(&mut self, program: &str, url: &Url) -> Answer {
        let title = format!("{program} wants to open {}", url.host_str().unwrap_or_default());
        let address = url.as_str();
        // The parser leaves only ASCII, so any place is a good place to cut.
        let message = match address.get(..SHOWN_ADDRESS) {
            Some(start) if start.len() < address.len() => format!("{start}…"),
            _ => address.to_owned(),
        };
        match alert(&title, &message, ["Open", "Don’t Open", "Always Open"].map(Some)) {
            Some(r) if r == kCFUserNotificationDefaultResponse => Answer::Open,
            Some(r) if r == kCFUserNotificationOtherResponse => Answer::Always,
            _ => Answer::No,
        }
    }

    fn open(&mut self, url: &Url) -> std::io::Result<()> {
        open(&["-u", url.as_str()])
    }
}

/// Shows a message until it is read.
pub fn tell(title: &str, message: &str) {
    alert(title, message, [None; 3]);
}

/// Returns which button was chosen. Without a name for the first button macOS calls it OK.
fn alert(title: &str, message: &str, buttons: [Option<&str>; 3]) -> Option<CFOptionFlags> {
    let [first, second, third] = buttons.map(|b| b.map(CFString::from_str));
    let mut response: CFOptionFlags = 0;
    // SAFETY: every argument is a valid string or absent, and `response` is a valid place for the result.
    let status = unsafe {
        CFUserNotification::display_alert(
            PATIENCE_SECONDS,
            kCFUserNotificationPlainAlertLevel,
            None,
            None,
            None,
            Some(&CFString::from_str(title)),
            Some(&CFString::from_str(message)),
            first.as_deref(),
            second.as_deref(),
            third.as_deref(),
            &raw mut response,
        )
    };
    if status != 0 {
        tracing::error!("macOS did not show a message: {status}");
        return None;
    }
    // The two lowest bits name the button.
    Some(response & 3)
}

/// Runs `/usr/bin/open` and waits until it has handed the request on.
pub fn open(args: &[&str]) -> std::io::Result<()> {
    let status = Command::new("/usr/bin/open")
        .args(oc_model::offline_to_open())
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("open ended with {status}")))
    }
}
