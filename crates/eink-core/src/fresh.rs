//! Neue Fotos zuerst: die eine Regel für Planung und Zeichner. Zustandslos,
//! damit gekoppelte Rahmen, Vorschau und Neustart dasselbe Foto treffen.
//! Die Oberfläche rechnet in `diashow/rotation.js` genauso.

use std::collections::VecDeque;

/// Von vielen auf einmal kommen nur die neuesten vorab.
const FRESH_MAX: usize = 10;

/// Wann ein Foto dazukam: Runde und Zeitpunkt.
pub type Added = (i64, i64);

/// Runden bis `last`, die neuen Fotos gehören. Jedes kommt ab der Runde nach
/// seinem Hinzufügen dran, der Reihe nach, eines je Runde.
fn turns(photos: &[(Added, usize)], last: i64) -> Vec<(i64, usize)> {
    let (mut out, mut queue) = (Vec::new(), VecDeque::new());
    let (mut next, mut turn) = (0, i64::MIN);
    loop {
        if queue.is_empty() {
            let Some(((round, _), _)) = photos.get(next) else { return out };
            turn = turn.max(round + 1);
        }
        while let Some(((_, _), i)) = photos.get(next).filter(|((round, _), _)| *round < turn) {
            queue.push_back(*i);
            next += 1;
        }
        while queue.len() > FRESH_MAX {
            queue.pop_front();
        }
        if turn > last {
            return out;
        }
        out.extend(queue.pop_front().map(|i| (turn, i)));
        turn += 1;
    }
}

/// Stelle des Fotos, das in Runde `round` dran ist. `added` steht in der
/// Reihenfolge der Liste. `ahead` zählt weitere Felder mit demselben Album,
/// sie zeigen schon das Foto späterer Runden. `mixed(n, runde)` ist die
/// gemischte Reihenfolge ohne neue Fotos.
pub fn fresh_first(added: &[Added], round: i64, ahead: i64, mixed: impl Fn(usize, i64) -> usize) -> usize {
    // Was erst in dieser Runde dazukam, wartet auf den nächsten Wechsel. Ein
    // Datum in der Zukunft kommt von einer falschen Uhr und gilt als alt.
    let known: Vec<usize> = (0..added.len()).filter(|&i| added[i].0 != round).collect();
    let slot = round + ahead;
    if known.is_empty() {
        // Ganz neue Sammlung: Das neueste zuerst, so wiederholt sich danach nichts.
        let mut all: Vec<usize> = (0..added.len()).collect();
        all.sort_by_key(|&i| (added[i].1, i));
        let back = ahead.rem_euclid(all.len().max(1) as i64) as usize;
        return all.iter().rev().nth(back).copied().unwrap_or(0);
    }
    let mut photos: Vec<(Added, usize)> = known.iter().filter(|&&i| added[i].0 < round).map(|&i| (added[i], i)).collect();
    photos.sort_by_key(|&((_, at), i)| (at, i));
    let turns = turns(&photos, slot);
    if let Some((_, i)) = turns.last().filter(|(t, _)| *t == slot) {
        return *i;
    }
    let n = known.len();
    let at = |slot| known[mixed(n, slot)];
    let mut pick = at(slot);
    // War das Foto gerade erst als neues dran, kommt jetzt das, das ihm da
    // Platz gemacht hat. So fällt keines aus und keines steht zweimal da.
    for _ in 0..n {
        let recent = turns.iter().rev().take_while(|(t, _)| slot - t < n as i64);
        match recent.clone().find(|(_, i)| *i == pick) {
            Some((t, _)) => pick = at(*t),
            None => break,
        }
    }
    pick
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(n: usize, round: i64) -> usize {
        round.rem_euclid(n as i64) as usize
    }
    fn run(added: &[Added], rounds: std::ops::Range<i64>) -> Vec<usize> {
        // Jede Runde kennt nur, was bis dahin da war. Neues steht hinten.
        let there = |r| added.iter().take_while(|a| a.0 <= r).copied().collect::<Vec<_>>();
        rounds.map(|r| fresh_first(&there(r), r, 0, plain)).collect()
    }
    fn old(n: usize) -> Vec<Added> {
        (0..n).map(|i| (-1000 + i as i64, i as i64 - 1000)).collect()
    }

    #[test]
    fn one_new_among_many_comes_next_and_then_all_goes_on() {
        let mut a = old(200);
        let before = run(&a, 0..11);
        a.push((10, 1));
        assert_eq!(run(&a, 0..11), before, "die laufende Runde bleibt stehen");
        assert_eq!(fresh_first(&a, 11, 0, plain), 200);
        let mut rest = run(&a, 12..212);
        assert!(rest.windows(2).all(|w| w[0] != w[1]));
        rest.sort_unstable();
        rest.dedup();
        assert!(rest.len() >= 199, "danach kommen alle wieder dran: {}", rest.len());
    }

    #[test]
    fn several_new_ones_keep_their_order_and_an_import_favours_ten() {
        let mut a = old(5);
        a.extend([(10, 30), (10, 10), (11, 40), (10, 20)]);
        assert_eq!(run(&a, 11..15), [6, 8, 5, 7]);
        let mut a = old(3);
        a.extend((0..200).map(|i| (10, i)));
        assert_eq!(run(&a, 11..21), (193..203).collect::<Vec<_>>());
        assert_ne!(fresh_first(&a, 21, 0, plain), 202);
    }

    #[test]
    fn dates_from_a_wrong_clock_do_not_stop_the_change() {
        let a: Vec<Added> = (0..4).map(|i| (900 + i, i)).collect();
        assert_eq!((0..8).map(|r| fresh_first(&a, r, 0, plain)).collect::<Vec<_>>(), [0, 1, 2, 3, 0, 1, 2, 3]);
    }

    #[test]
    fn small_and_brand_new_albums() {
        assert_eq!(run(&[(5, 1)], 3..9), [0; 6]);
        assert_eq!(run(&[(-9, 1), (5, 2)], 4..7), [0, 0, 1]);
        // Alles eben erst hinzugefügt: Nie leer, nie zweimal dasselbe.
        let a: Vec<Added> = (0..4).map(|i| (7, i)).collect();
        assert_eq!(run(&a, 7..12), [3, 0, 1, 2, 3]);
        assert_eq!(fresh_first(&a, 7, 1, plain), 2);
    }

    #[test]
    fn two_fields_show_different_new_photos() {
        let mut a = old(20);
        a.extend([(10, 1), (10, 2), (11, 3)]);
        let both = |r| [0, 1].map(|s| fresh_first(&a, r, s, plain));
        assert_eq!(both(11), [20, 21]);
        assert_eq!(both(12), [21, 22]);
        assert_eq!(both(13)[0], 22);
        assert_ne!(both(13)[0], both(13)[1]);
    }
}
