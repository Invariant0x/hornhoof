/// A name as two spellings of it are compared: ends, letter case and "ё" do not tell them apart.
pub fn fold(name: &str) -> String {
    name.trim().to_lowercase().replace('ё', "е")
}

#[cfg(test)]
mod tests {
    use super::fold;

    #[test]
    fn a_name_is_the_same_in_any_case() {
        assert_eq!(fold("  АЛЁНА "), "алена");
        assert_eq!(fold("José"), fold("JOSÉ"));
        assert_ne!(fold("José"), fold("Jose"));
    }
}
