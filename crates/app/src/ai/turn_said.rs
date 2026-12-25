#[derive(Debug, Default)]
pub(super) struct TurnSaid(Vec<(Option<usize>, String)>);

impl TurnSaid {
    pub(super) fn at(row: Option<usize>, text: String) -> Self {
        Self(vec![(row, text)])
    }

    pub(super) fn from_user(text: Option<String>) -> Self {
        Self(text.into_iter().map(|text| (None, text)).collect())
    }

    pub(super) fn hear(&mut self, row: Option<usize>, text: &str) {
        let mut heard = self.0.iter_mut();
        match heard.find(|(at, _)| row.is_some() && *at == row) {
            Some((_, said)) => text.clone_into(said),
            None => self.0.push((row, text.to_owned())),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn text(&self) -> String {
        let said: Vec<&str> = self.0.iter().map(|(_, said)| &**said).collect();
        said.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "吾輩は猫である。";
    const SECOND: &str = "名前はまだ無い。";
    const THIRD: &str = "どこで生れたか";

    #[test]
    fn a_rewrite_replaces_the_message_on_its_row_among_equal_messages() {
        let mut heard = TurnSaid::at(Some(0), FIRST.into());
        heard.hear(Some(1), SECOND);
        heard.hear(Some(2), FIRST);
        heard.hear(Some(2), THIRD);
        assert_eq!(heard.text(), [FIRST, SECOND, THIRD].join("\n"));
    }

    #[test]
    fn messages_without_a_row_are_added_in_order() {
        let mut heard = TurnSaid::from_user(Some(FIRST.into()));
        heard.hear(None, SECOND);
        assert_eq!(heard.text(), [FIRST, SECOND].join("\n"));
        heard.clear();
        assert!(heard.is_empty());
    }
}
