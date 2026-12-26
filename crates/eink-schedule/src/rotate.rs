//! Zustandsloser Wechsel: Dieselbe Runde liefert immer dieselbe Stelle.

use eink_core::Order;

/// Stelle (0..n), die in Runde `round` an der Reihe ist. In `n`
/// aufeinanderfolgenden Runden ab einem Vielfachen von `n` kommt jede Stelle
/// genau einmal vor, und nie zweimal hintereinander.
///
/// Die Reihenfolge der Liste selbst (Name, Aufnahmedatum) legt der Aufrufer
/// fest; `Listed` und `Date` zählen sie nur durch.
pub fn rotation_index(seed: &str, round: i64, n: usize, order: Order) -> usize {
    if n < 2 {
        return 0;
    }
    let len = n as i64;
    let pos = round.rem_euclid(len) as usize;
    if order != Order::Shuffle {
        return pos;
    }
    permutation(seed, round.div_euclid(len), n)[pos]
}

/// Gemischte Reihenfolge eines Durchgangs.
pub(crate) fn permutation(seed: &str, cycle: i64, n: usize) -> Vec<usize> {
    // Zwei Elemente ohne Wiederholung können sich nur abwechseln, jeder
    // Durchgang muss dann gleich aussehen.
    if n < 3 {
        return raw(seed, 0, n);
    }
    let mut p = raw(seed, cycle, n);
    // Ab drei Elementen ändert der Tausch das letzte Element nicht, der
    // Vorgänger lässt sich also ohne Rückrechnen bestimmen.
    if raw(seed, cycle.wrapping_sub(1), n).last() == p.first() {
        p.swap(0, 1);
    }
    p
}

/// Fisher-Yates mit SplitMix64, Startwert FNV-1a aus Kennung und Durchgang.
fn raw(seed: &str, cycle: i64, n: usize) -> Vec<usize> {
    let mut state = seed
        .bytes()
        .chain(cycle.to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    let mut p: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        p.swap(i, (z % (i as u64 + 1)) as usize);
    }
    p
}
