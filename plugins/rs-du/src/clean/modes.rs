//! `--ai` and `--rust`: the list narrowed to one kind of leftovers.
use super::*;

/// What to look for: everything, or one kind of leftovers (`--ai`, `--rust`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode { Full, Ai, Rust }
#[derive(Clone, Copy)]
pub struct Opts { pub mode: Mode, pub apply: bool, pub ask: bool, pub all: bool, pub safe_only: bool }

/// The answer that asks for a narrower list instead of picking from this one.
pub(super) fn mode_named(answer: &str) -> Option<Mode> {
    match answer.trim().to_lowercase().as_str() { "ai" => Some(Mode::Ai), "rust" => Some(Mode::Rust), _ => None }
}

/// The items of a mode, and what was left out because it is in use.
pub(super) fn find(recs: &HashMap<u32, Rec>, tot: &HashMap<u32, u64>, drive: char, mode: Mode) -> (Vec<Item>, Vec<String>) {
    match mode {
        Mode::Rust => rust::items(recs, tot, drive),
        _ => {
            let (tools, busy) = ai::items(mode == Mode::Ai);
            let mut v = if mode == Mode::Ai { vec![] } else { everything(recs, tot, drive) };
            v.extend(tools);
            (v, busy.into_iter().map(String::from).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_that_narrow_the_list() {
        assert!(mode_named(" AI\r\n") == Some(Mode::Ai) && mode_named("rust\n") == Some(Mode::Rust));
        for other in ["", "a", "n", "12", "ai 3"] { assert!(mode_named(other).is_none(), "{other}"); }
    }
}
