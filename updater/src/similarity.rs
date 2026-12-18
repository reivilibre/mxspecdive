//! Grouping similar texts: each is a bag of words weighted by TF-IDF, and
//! texts are compared by the cosine of their weights.

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(texts: &[&str]) -> Vec<Vec<String>> {
        texts.iter().map(|t| words(t)).collect()
    }

    #[test]
    fn words_are_lowercase_and_skip_short_ones() {
        assert_eq!(
            words("Sliding-sync: the m.room.member ID is OK"),
            ["sliding", "sync", "the", "room", "member"]
        );
    }

    #[test]
    fn similar_texts_go_together() {
        let texts = terms(&[
            "Sliding sync drops timeline events when the limit is hit",
            "Push rules ignore encrypted rooms",
            "Timeline events go missing over sliding sync",
            "Encrypted rooms never match push rules for mentions",
        ]);
        assert_eq!(group(&texts, 2), [vec![0, 2], vec![1, 3]]);
    }

    #[test]
    fn unrelated_texts_are_grouped_in_order() {
        let texts = terms(&["alpha", "bravo", "charlie", "delta", "echo"]);
        assert_eq!(group(&texts, 2), [vec![0, 1], vec![2, 3], vec![4]]);
    }
}
