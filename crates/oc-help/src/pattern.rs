/// Does one of `patterns` fit `name`? A `*` at the end of a pattern stands for anything. Both are in lower case.
pub fn any(patterns: &[String], name: &str) -> bool {
    patterns.iter().any(|p| match p.strip_suffix('*') {
        Some(start) => name.starts_with(start),
        None => name == p,
    })
}
