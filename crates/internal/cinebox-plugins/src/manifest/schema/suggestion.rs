//! Which known name a mistyped one was meant to be.

use super::field::Field;

const MAX_TYPED_CHARS: usize = 32;
const CHARS_PER_TYPO: usize = 3;

fn ends_with_swapped_pair(typed: &[char], name: &[char]) -> bool {
    let [.., typed_first, typed_second] = typed else { return false };

    let [.., first, second] = name else { return false };

    typed_first == second && typed_second == first
}

fn edit_distance(typed: &[char], name: &str) -> usize {
    let name: Vec<char> = name.chars().collect();
    let mut before_last: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=name.len()).collect();

    for (row, letter) in typed.iter().enumerate() {
        let mut current = vec![row + 1];

        for (column, expected) in name.iter().enumerate() {
            let replaced = last[column] + usize::from(letter != expected);
            let dropped = last[column + 1] + 1;
            let inserted = current[column] + 1;
            let mut best = replaced.min(dropped).min(inserted);

            // Two neighbours in the wrong order are one typo, though plain edit distance counts two.
            if ends_with_swapped_pair(&typed[..=row], &name[..=column]) {
                let swapped = before_last[column - 1] + 1;
                best = best.min(swapped);
            }

            current.push(best);
        }

        before_last = std::mem::replace(&mut last, current);
    }

    last[name.len()]
}

/// `None` when no known name is close enough for `name` to be a typo of it.
pub(super) fn closest(name: &str, known: &[Field]) -> Option<&'static str> {
    let typed: Vec<char> = name.chars().collect();

    if typed.len() > MAX_TYPED_CHARS {
        return None;
    }

    let allowed = (typed.len() / CHARS_PER_TYPO).max(1);
    let distances = known.iter().map(|field| (edit_distance(&typed, field.name), field.name));
    let (distance, best) = distances.min_by_key(|(distance, _)| *distance)?;

    (distance <= allowed).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::super::ROOT_FIELDS;
    use super::*;

    #[test]
    fn unrelated_names_are_not_suggested() {
        assert_eq!(closest("homepage", &ROOT_FIELDS), None);
        assert_eq!(closest("run", &[Field::new("url")]), None);
        assert_eq!(closest("extentions", &ROOT_FIELDS), Some("extensions"));
        assert_eq!(closest("onprogress", &[Field::new("onProgress")]), Some("onProgress"));
    }
}
