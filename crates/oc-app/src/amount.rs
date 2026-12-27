//! Sizes in words, counted like Finder does: 1 MB is a million bytes. No line ends between a number and its unit.

const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];

fn scale(bytes: u64) -> (f64, &'static str) {
    let mut unit = 0;
    let mut size = 1000.0;
    // 999.5 KB would be shown as 1000 KB.
    while bytes as f64 >= size * 999.5 && unit + 1 < UNITS.len() {
        size *= 1000.0;
        unit += 1;
    }
    (size, UNITS[unit])
}

fn number(value: f64) -> String {
    if value < 9.95 {
        format!("{value:.1}").trim_end_matches(".0").to_owned()
    } else {
        format!("{value:.0}")
    }
}

/// `1.6 MB`
pub(crate) fn size(bytes: u64) -> String {
    let (size, unit) = scale(bytes);
    format!("{}\u{a0}{unit}", number(bytes as f64 / size))
}

/// `120 of 295 MB`
pub(crate) fn progress(done: u64, total: Option<u64>) -> String {
    let Some(total) = total.filter(|t| *t > 0) else {
        return size(done);
    };
    let (size, unit) = scale(total);
    format!(
        "{} of {}\u{a0}{unit}",
        number(done.min(total) as f64 / size),
        number(total as f64 / size)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_well() {
        for (bytes, text) in [
            (0, "0 KB"),
            (512, "0.5 KB"),
            (1_600_000, "1.6 MB"),
            (2_000_000, "2 MB"),
            (999_700, "1 MB"),
            (12_340_000, "12 MB"),
            (1_200_000_000, "1.2 GB"),
            (2_500_000_000_000, "2.5 TB"),
        ] {
            assert_eq!(size(bytes), text.replace(' ', "\u{a0}"));
        }
        assert_eq!(progress(120_000_000, Some(294_848_608)), "120 of 295\u{a0}MB");
        assert_eq!(progress(3_000_000, None), "3\u{a0}MB");
        assert_eq!(progress(9, Some(5_000_000)), "0 of 5\u{a0}MB");
    }
}
