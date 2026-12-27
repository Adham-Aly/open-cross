# rar-reader

Reads RAR archives in safe Rust. A copy of [rar-reader](https://github.com/centrevilletech/rar-reader) 0.1.0, which is a
port of libarchive's RAR readers, with additions from rardecode and rarfile. [NOTICE](NOTICE) says what comes from where and
what was changed; [LICENSE](LICENSE) has the terms (2-clause BSD, and ISC for a small part). Nothing in it comes from
RARLAB's unRAR.

| | Reads | Does not read |
|---|---|---|
| Compression | RAR 2.0 to 6, solid or not, with all standard filters | RAR 1.5 and before, filters written for one archive, RAR 7's dictionaries over 4 GB |
| Passwords | RAR 3 to 7, names encrypted or not | RAR 2 and before |
| Volumes | `.part1.rar`, `.part2.rar`; `.rar`, `.r00` | Rebuilding a missing one from recovery records |
| Links | Reported, never followed or made | |

`cargo test --release` runs it on the test archives of libarchive and rarfile, whole and damaged.
