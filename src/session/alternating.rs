//! Optional QWERTY label order. Keep the user's priority within each hand.
use super::alphabet_keys;
use anyhow::{Result, ensure};

fn is_left(c: char) -> bool {
    "QWERTASDFGZXCVB".contains(c)
}

pub(crate) fn check(alphabet: &str) -> Result<()> {
    let keys = alphabet_keys(alphabet)?;
    let left = keys.iter().filter(|&&c| is_left(c)).count();
    ensure!(
        left >= 2 && keys.len() - left >= 2,
        "alternate hands requires at least two different QWERTY letters per hand"
    );
    Ok(())
}

pub(super) fn codes(alphabet: &str, count: usize, reverse: bool) -> Result<Vec<String>> {
    check(alphabet)?;
    let keys = alphabet_keys(alphabet)?;
    let mut layer: Vec<_> = keys.iter().map(char::to_string).collect();
    let (left, right): (Vec<_>, Vec<_>) = keys.into_iter().partition(|&c| is_left(c));
    let next = |prefix: &str| {
        if is_left(char::from(prefix.as_bytes()[prefix.len() - 1])) {
            &right
        } else {
            &left
        }
    };
    let mut result = Vec::with_capacity(count);
    while result.len() + layer.len() < count {
        // Expand the fewest trailing prefixes needed. The two hands need
        // not have the same number of keys, so each expansion has its own cost.
        if !reverse {
            let mut needed = count - result.len() - layer.len();
            let mut keep = layer.len();
            while needed > 0 && keep > 0 {
                keep -= 1;
                needed = needed.saturating_sub(next(&layer[keep]).len() - 1);
            }
            result.extend(layer.drain(..keep));
        }
        layer = layer
            .into_iter()
            .flat_map(|prefix| next(&prefix).iter().map(move |c| format!("{prefix}{c}")))
            .collect();
    }
    for code in layer.into_iter().take(count - result.len()) {
        // Reversal is prefix-free only for equal-length labels.
        result.push(if reverse {
            code.chars().rev().collect()
        } else {
            code
        });
    }
    Ok(result)
}
