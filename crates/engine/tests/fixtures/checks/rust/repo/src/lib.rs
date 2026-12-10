pub fn half(n: u32) -> u32 {
    debug_assert!(n % 2 == 0);
    n / 2
}

#[cfg(test)]
mod tests {
    #[test]
    fn halves() {
        assert_eq!(super::half(4), 2);
    }
}
