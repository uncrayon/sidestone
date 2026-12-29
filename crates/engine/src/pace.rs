//! How moves are checked, and how long a check takes on this computer. A slow one looks at a game
//! in the light way: the same strong network, but few visits first and the normal ones in doubt.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A check that takes longer than this, in seconds, makes the light way worth it.
const SLOW: f64 = 2.0;
/// Back to thorough only below this, so that a computer near the limit does not change all the time.
const FAST_AGAIN: f64 = 1.8;
/// So many checks are remembered. The one in the middle counts: a single slow one says nothing.
const KEPT: usize = 7;
/// So many are needed before the first choice, and so many when they are all far too slow.
const ENOUGH: usize = 3;
const PLAIN: usize = 2;

/// The setting "How moves are checked".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Judging {
    /// Thorough, unless a check takes too long here.
    #[default]
    Automatic,
    Thorough,
    Light,
}

/// The way that is in use for the open game, and what it rests on.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pace {
    pub light: bool,
    /// Seconds for one position at the normal visits. None before enough checks were timed.
    pub seconds: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Known { light: bool, seconds: Option<f64>, #[serde(skip)] times: Vec<f64> }

/// The times by engine and its settings file, network, visits, threads and board size. Nothing has to
/// be forgotten when a setting changes: a time counts only for what it was measured with, and the
/// choice of the most similar settings holds until there is one.
pub(crate) struct Paces { file: PathBuf, known: BTreeMap<String, Known> }

fn key(what: &str, size: u8) -> String { format!("{what}|{size:02}") }

/// What a key was made of: engine, settings file and network, then visits, threads and board size.
fn parts(key: &str) -> Option<(&str, f64, f64, u8)> {
    let mut from_end = key.rsplitn(4, '|');
    let (size, threads, visits) = (from_end.next()?.parse().ok()?, from_end.next()?.parse().ok()?, from_end.next()?.parse().ok()?);
    Some((from_end.next()?, visits, threads, size)).filter(|p| p.1 > 0.0)
}

impl Paces {
    pub fn open(file: PathBuf) -> Self {
        let known = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Paces { file, known }
    }

    pub fn get(&self, what: &str, size: u8) -> Pace {
        if let Some(k) = self.known.get(&key(what, size)) { return Pace { light: k.light, seconds: k.seconds }; }
        // Too slow on a smaller board is too slow on this one as well.
        Pace { light: (2..size).any(|s| self.known.get(&key(what, s)).is_some_and(|k| k.light)) || self.was_slow(what, size), seconds: None }
    }

    /// Whether checks were too slow with the most similar threads and visits that were timed. So one
    /// step of a slider does not turn a slow computer into an unknown one. Time grows with the visits;
    /// what threads do to it differs too much, so they only count for what is similar.
    fn was_slow(&self, what: &str, size: u8) -> bool {
        let here = key(what, size);
        let Some((rest, visits, threads, _)) = parts(&here) else { return false };
        let near = self.known.iter().filter_map(|(key, k)| {
            let (r, v, t, s) = parts(key)?;
            // A smaller board that is fast says nothing about this one.
            let seconds = k.seconds.filter(|_| r == rest && (s == size || s < size && k.light))?;
            Some(((size - s, (t - threads).abs(), (v / visits).ln().abs()), k.light && seconds * visits / v > SLOW))
        });
        near.min_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.total_cmp(&b.2))).is_some_and(|(_, slow)| slow)
    }

    /// Takes the time of one check. True when there is something new to say.
    pub fn add(&mut self, what: &str, size: u8, seconds: f64) -> bool {
        let before = self.get(what, size);
        let k = self.known.entry(key(what, size)).or_insert_with(|| Known { light: before.light, ..Known::default() });
        if k.times.len() == KEPT { k.times.remove(0); }
        k.times.push(seconds);
        let mut sorted = k.times.clone();
        sorted.sort_by(f64::total_cmp);
        let (n, middle) = (sorted.len(), sorted[sorted.len() / 2]);
        // A choice that was only taken over from other settings goes as soon as it can be told.
        let enough = if k.seconds.is_some() { KEPT } else { ENOUGH };
        let light = if k.light { n < enough || middle >= FAST_AGAIN } else { n >= ENOUGH && middle > SLOW || n >= PLAIN && sorted[0] > 2.0 * SLOW };
        if n >= ENOUGH || light != k.light { k.seconds = Some((middle * 10.0).round() / 10.0); }
        // The next choice rests on new times only.
        if light != k.light { k.times.clear(); }
        k.light = light;
        let news = self.get(what, size) != before;
        if news { self.save(); }
        news
    }

    /// When it can't be written, the next start measures again.
    fn save(&self) {
        let part = self.file.with_extension("part");
        let _ = self.file.parent().map(std::fs::create_dir_all);
        if let Ok(text) = serde_json::to_vec_pretty(&self.known) && std::fs::write(&part, text).is_ok() { let _ = std::fs::rename(&part, &self.file); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paces(name: &str) -> Paces {
        let file = std::env::temp_dir().join(format!("sidestone pace {name} {}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        Paces::open(file)
    }

    #[test]
    fn a_slow_computer_is_told_from_a_slow_moment_and_the_choice_is_kept() {
        let mut p = paces("slow");
        assert_eq!(p.get("a", 19), Pace::default());
        // Far too slow: two checks are enough.
        assert!(!p.add("a", 19, 9.0) && p.add("a", 19, 7.0));
        assert_eq!(p.get("a", 19), Pace { light: true, seconds: Some(9.0) });
        assert_eq!(Paces::open(p.file.clone()).get("a", 19), p.get("a", 19), "remembered for the next start");
        // Another network, other visits: nothing is known.
        assert_eq!(p.get("b", 19), Pace::default());
        // One slow check among quick ones changes nothing.
        for s in [1.2, 9.0, 1.3, 1.1, 1.2] { p.add("c", 19, s); }
        assert_eq!(p.get("c", 19), Pace { light: false, seconds: Some(1.2) });
        let _ = std::fs::remove_file(&p.file);
    }

    #[test]
    fn a_computer_near_the_limit_does_not_change_all_the_time() {
        let mut p = paces("near");
        let mut turns = 0;
        let mut was = false;
        for i in 0..200 {
            p.add("a", 19, if i % 2 == 0 { 1.85 } else { 2.15 });
            turns += u32::from(p.get("a", 19).light != was);
            was = p.get("a", 19).light;
        }
        assert!(turns <= 1, "{turns}");
        // Another program that kept the computer busy has ended.
        for _ in 0..KEPT { p.add("a", 19, 1.0); }
        assert!(!p.get("a", 19).light);
        let _ = std::fs::remove_file(&p.file);
    }

    #[test]
    fn one_step_of_a_slider_does_not_make_a_slow_computer_unknown() {
        let mut p = paces("slider");
        for _ in 0..3 { p.add("/a|b/katago|9||net|40|1", 19, 4.9); }
        let light = |p: &Paces, what: &str| p.get(&format!("/a|b/katago|9||{what}"), 19);
        assert_eq!(light(&p, "net|40|3"), Pace { light: true, seconds: None }, "no time is claimed for it");
        assert!(light(&p, "net|80|1").light && light(&p, "net|20|1").light);
        assert!(!light(&p, "net|10|1").light, "a quarter of the visits is fast enough");
        assert!(!light(&p, "other|40|1").light && !p.get("/a|b/katago|9||net|40|1", 13).light);
        // With three threads it is fast after all, and that is soon found out.
        for _ in 0..3 { p.add("/a|b/katago|9||net|40|3", 19, 1.2); }
        assert_eq!(light(&p, "net|40|3"), Pace { light: false, seconds: Some(1.2) });
        assert!(!light(&p, "net|40|4").light && light(&p, "net|40|2").light != light(&p, "net|40|4").light);
        let _ = std::fs::remove_file(&p.file);
    }

    #[test]
    fn a_small_board_has_its_own_time() {
        let mut p = paces("size");
        for _ in 0..3 { p.add("a", 19, 3.0); p.add("a", 9, 1.0); }
        assert!(p.get("a", 19).light && !p.get("a", 9).light && !p.get("a", 13).light);
        for _ in 0..3 { p.add("b", 9, 3.0); }
        assert_eq!(p.get("b", 19), Pace { light: true, seconds: None }, "what is slow on 9x9 is slower on 19x19");
        let _ = std::fs::remove_file(&p.file);
    }
}
