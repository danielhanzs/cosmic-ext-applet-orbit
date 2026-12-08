// SPDX-License-Identifier: GPL-3.0-only

//! The note's to-do lines, "- [ ] milk", "* [ ] eggs" and "- [x] bread",
//! ticked off with a click.

/// A to-do line's state and what's to do; None for other lines.
fn item(line: &str) -> Option<(bool, &str)> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix("- [").or_else(|| trimmed.strip_prefix("* ["))?;
    let done = match rest.chars().next()? {
        ' ' => false,
        'x' | 'X' => true,
        _ => return None,
    };
    let rest = rest[1..].strip_prefix(']')?;
    // "- [ ]milk" is no to-do; "- [ ]" alone is an empty one.
    (rest.trim_end().is_empty() || rest.starts_with(' ')).then(|| (done, rest.trim()))
}

/// The note's to-dos: (line number, done, what's to do).
pub fn items(text: &str) -> Vec<(usize, bool, &str)> {
    text.split('\n').enumerate().filter_map(|(i, line)| item(line).map(|(done, what)| (i, done, what))).collect()
}

/// How many to-do lines are ticked and how many there are in total.
#[cfg(test)]
pub fn counts(text: &str) -> (usize, usize) {
    let mut done_count = 0;
    let mut total = 0;
    for line in text.split('\n') {
        if let Some((done, _)) = item(line) {
            total += 1;
            if done {
                done_count += 1;
            }
        }
    }
    (done_count, total)
}

/// The note with completed to-do lines removed; None if none were completed.
pub fn clear_done(text: &str) -> Option<String> {
    let mut removed = false;
    let kept: Vec<&str> = text
        .split('\n')
        .filter(|line| {
            let is_done = item(line).is_some_and(|(done, _)| done);
            removed |= is_done;
            !is_done
        })
        .collect();
    removed.then(|| kept.join("\n"))
}

/// The note with that line's to-do ticked, or unticked. The box's mark is
/// one character either way: the cursor stays where it was.
pub fn toggle(text: &str, line: usize) -> Option<String> {
    let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
    let target = lines.get_mut(line)?;
    let (done, _) = item(target)?;
    let trimmed_offset = target.len() - target.trim_start().len();
    let at = trimmed_offset + 3;
    target.replace_range(at..at + 1, if done { " " } else { "x" });
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::{clear_done, counts, items, toggle};

    #[test]
    fn ticking() {
        let note = "Shopping\n- [ ] milk\n  - [x] bread\n- [ ]\n- [ ]eggs\n-[ ] tea";
        assert_eq!(items(note), vec![(1, false, "milk"), (2, true, "bread"), (3, false, "")]);
        assert_eq!(counts(note), (1, 3));
        assert_eq!(toggle(note, 1).unwrap(), "Shopping\n- [x] milk\n  - [x] bread\n- [ ]\n- [ ]eggs\n-[ ] tea");
        assert_eq!(toggle(note, 2).unwrap(), "Shopping\n- [ ] milk\n  - [ ] bread\n- [ ]\n- [ ]eggs\n-[ ] tea");
        assert_eq!(toggle("- [X] done\r\nnext", 0).unwrap(), "- [ ] done\r\nnext");
        // Not a to-do line, or past the end.
        assert_eq!(toggle(note, 0), None);
        assert_eq!(toggle(note, 4), None);
        assert_eq!(toggle(note, 9), None);
    }

    #[test]
    fn star_syntax_utf8_and_clearing() {
        let note = "Bevásárlás\n* [ ] kenyér 🥖\n* [x] tej\n  * [X] vaj\nMegjegyzés";
        assert_eq!(items(note), vec![(1, false, "kenyér 🥖"), (2, true, "tej"), (3, true, "vaj")]);
        assert_eq!(counts(note), (2, 3));

        let toggled = toggle(note, 1).unwrap();
        let toggled_back = toggle(&toggled, 1).unwrap();
        assert_eq!(toggled_back, note);

        let cleared = clear_done(note).unwrap();
        assert_eq!(cleared, "Bevásárlás\n* [ ] kenyér 🥖\nMegjegyzés");
        assert_eq!(clear_done(&cleared), None);
        assert_eq!(counts(&cleared), (0, 1));
    }
}
