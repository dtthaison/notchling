pub fn crate_name() -> &'static str {
    "work"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_itself() {
        assert_eq!(crate_name(), "work");
    }
}
