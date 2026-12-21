const PICTURE_KINDS: [&str; 5] = [".png", ".jpg", ".jpeg", ".gif", ".webp"];

pub fn is_picture_name(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    PICTURE_KINDS.iter().any(|kind| lower.ends_with(kind))
}
