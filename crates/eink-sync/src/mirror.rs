//! „Nur das Gezeigte“: Einer gibt vor, der andere zeigt es. Eine Richtung;
//! Sammlung, Plan und Einstellungen beider Rahmen bleiben, wie sie sind.
//!
//! Der Vorgebende meldet jeden neuen Stand, der andere holt oder bekommt nur die
//! Dateien, die ihm fehlen. Es genügt, wenn einer den anderen erreicht.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use eink_core::{BlobRef, DeviceId, PeerError, PeerMode, Shown};
use serde::{Deserialize, Serialize};

use crate::blob::{valid_sha, Blobs};
use crate::model::Peer;
use crate::node::{Fail, Node, Outcome, PeerLink, State, CALL, RESERVE};
use crate::wire::{PeerMsg, PeerReply, MAX_BLOB, MAX_DOC};

/// Bilder und Schriften einer Seite.
const MOST_BLOBS: usize = 40;

/// `data/spiegel.json`
#[derive(Serialize, Deserialize)]
pub(crate) struct MirrorFile {
    pub me: DeviceId,
    pub peers: Vec<Peer>,
}

fn sound(s: &Shown) -> bool {
    s.rev.len() <= 64
        && s.blobs.len() <= MOST_BLOBS
        && s.blobs.iter().all(|b| valid_sha(&b.sha256) && b.size > 0 && b.size <= MAX_BLOB)
        && serde_json::to_vec(&s.doc).is_ok_and(|b| b.len() <= MAX_DOC)
}

/// Keine Ketten: Wer folgt, gibt nichts weiter, und folgt nur einem.
fn fits(st: &State, id: &str, mode: PeerMode) -> bool {
    !st.file.peers.iter().any(|p| {
        p.id != id
            && match mode {
                PeerMode::All => false,
                PeerMode::Follow => p.mode != PeerMode::All,
                PeerMode::Lead => p.mode == PeerMode::Follow,
            }
    })
}

impl Node {
    /// Ob mit irgendwem Sammlung und Plan geteilt werden.
    pub(crate) fn sharing(st: &State) -> bool {
        st.file.peers.iter().any(|p| p.mode == PeerMode::All)
    }

    /// Stellt auf „Nur das Gezeigte“ um oder dreht die Richtung. `follow`: Dieser
    /// Rahmen zeigt, was der andere zeigt. Zurück zu „Alles gleich“ geht es nur
    /// über neues Koppeln mit Code, denn dabei wird viel mehr geteilt.
    pub fn set_mirror(&self, id: &str, follow: bool, link: &mut dyn PeerLink) -> Result<(), PeerError> {
        let mode = if follow { PeerMode::Follow } else { PeerMode::Lead };
        {
            let st = self.lock();
            let p = st.file.peers.iter().find(|p| p.id == id).ok_or(PeerError::NotFound)?;
            // Wer folgt, macht den anderen nicht zum Folgenden.
            if !fits(&st, id, mode) || (p.mode, mode) == (PeerMode::Follow, PeerMode::Lead) {
                return Err(PeerError::Chain);
            }
            if st.file.joining.is_some() || st.given_at.is_some() {
                return Err(PeerError::Busy);
            }
        }
        self.set_wish(id, Some(mode));
        let lead = if follow { id.to_string() } else { self.me.clone() };
        if let Err(e) = self.call(id, PeerMsg::Mode { lead }, link, CALL) {
            let e = match e {
                // Eine ältere Fassung versteht die Nachricht nicht.
                Fail::Io | Fail::NeedsUpdate => PeerError::NeedsUpdate,
                Fail::Chain => PeerError::Chain,
                Fail::Busy => PeerError::Busy,
                Fail::Unknown => PeerError::Unknown,
                _ => PeerError::Unreachable,
            };
            if e == PeerError::Unreachable {
                // Vielleicht ging nur die Antwort verloren: gleich nachfragen.
                self.link(id, |l| l.next_at = Duration::ZERO);
                self.host.wake();
            } else {
                self.set_wish(id, None);
            }
            return Err(e);
        }
        if !self.set_mode(&mut self.lock(), id, mode) {
            return Err(PeerError::Io);
        }
        self.host.mirror_mode(id, mode);
        self.host.wake();
        Ok(())
    }

    /// Beendet das Folgen oder nimmt es wieder auf. Nur hier, der andere muss
    /// dafür nicht erreichbar sein.
    pub fn set_paused(&self, id: &str, paused: bool) -> Result<(), PeerError> {
        {
            let mut st = self.lock();
            let p = st.file.peers.iter_mut().find(|p| p.id == id).ok_or(PeerError::NotFound)?;
            if p.mode != PeerMode::Follow {
                return Err(PeerError::NotFollowing);
            }
            if p.paused == paused {
                return Ok(());
            }
            p.paused = paused;
            st.dirty = true;
            if !self.save(&mut st) {
                if let Some(p) = st.file.peers.iter_mut().find(|p| p.id == id) {
                    p.paused = !paused;
                }
                return Err(PeerError::Io);
            }
            // Beides soll der andere gleich erfahren; geht das nicht, fragt er nach.
            let l = st.links.entry(id.into()).or_default();
            (l.next_at, l.failures) = (Duration::ZERO, 0);
        }
        self.host.mirror_mode(id, if paused { PeerMode::All } else { PeerMode::Follow });
        self.host.wake();
        Ok(())
    }

    fn follows(&self, id: &str) -> bool {
        self.lock().file.peers.iter().any(|p| p.id == id && p.mode == PeerMode::Follow && !p.paused)
    }

    /// Antwort auf [`PeerMsg::Mode`]; `Err` ist der Grund der Ablehnung.
    pub(crate) fn on_mode(&self, st: &mut State, from: &str, lead: &str) -> Result<PeerMode, &'static str> {
        let mode = match lead {
            l if l == from => PeerMode::Follow,
            l if l == self.me => PeerMode::Lead,
            _ => return Err("bad_message"),
        };
        let p = st.file.peers.iter().find(|p| p.id == from).ok_or("bad_message")?;
        if p.choose {
            return Err("busy");
        }
        // Wer hier nur mitschaut, darf nicht bestimmen, was dieser Rahmen zeigt.
        if (p.mode, mode) == (PeerMode::Lead, PeerMode::Follow) || !fits(st, from, mode) {
            return Err("chain");
        }
        if p.mode != mode && !self.set_mode(st, from, mode) {
            return Err("busy");
        }
        Ok(mode)
    }

    fn set_wish(&self, id: &str, wish: Option<PeerMode>) {
        let mut st = self.lock();
        if let Some(p) = st.file.peers.iter_mut().find(|p| p.id == id && p.wish != wish) {
            p.wish = wish;
            st.dirty = true;
            self.save(&mut st);
        }
    }

    /// Nach jedem Kontakt: Steht der andere schon auf der neuen Art, zieht dieser
    /// Rahmen nach; ging es normal weiter, kam das Umstellen dort nie an.
    pub(crate) fn settle(&self, id: &str, was: PeerMode, r: &Result<Outcome, Fail>) -> bool {
        let theirs = match r {
            Ok(_) => {
                self.set_wish(id, None);
                return false;
            }
            Err(Fail::Mode(m)) => *m,
            Err(_) => return false,
        };
        let mode = if theirs == PeerMode::Lead { PeerMode::Follow } else { PeerMode::Lead };
        {
            let mut st = self.lock();
            let Some(p) = st.file.peers.iter().find(|p| p.id == id && p.mode == was) else { return false };
            // Aus „Alles gleich“ darf der andere umstellen (`on_mode`). Die Richtung
            // dreht nur, wer es hier selbst verlangt hat: Sonst genügte eine Behauptung.
            if !(was.is_all() || p.wish == Some(mode)) || !fits(&st, id, mode) || !self.set_mode(&mut st, id, mode) {
                return false;
            }
        }
        self.host.mirror_mode(id, mode);
        self.host.wake();
        true
    }

    fn set_mode(&self, st: &mut State, id: &str, mode: PeerMode) -> bool {
        let Some(at) = st.file.peers.iter().position(|p| p.id == id) else { return false };
        let before = st.file.peers[at].clone();
        let p = &mut st.file.peers[at];
        (p.mode, p.ready, p.choose, p.same_ms, p.wish, p.paused) = (mode, true, false, None, None, false);
        // Stempel ohne Partner veralten; beim nächsten „Alles gleich“ entstehen sie neu.
        let entries = (!Self::sharing(st)).then(|| std::mem::take(&mut st.file.entries));
        st.dirty = true;
        if !self.save(st) {
            if let Some(p) = st.file.peers.iter_mut().find(|p| p.id == id) {
                *p = before;
            }
            if let Some(e) = entries {
                st.file.entries = e;
            }
            return false;
        }
        if entries.is_some() {
            st.seen.clear();
        }
        st.given_at = None;
        st.served.clear();
        st.expect.clear();
        let l = st.links.entry(id.into()).or_default();
        (l.next_at, l.failures) = (Duration::ZERO, 0);
        (l.sent, l.ended) = (None, false);
        true
    }

    /// Am Display steht etwas Neues. Meldet es nur, wenn es sich vom zuletzt
    /// Gemeldeten unterscheidet.
    pub fn given_changed(&self) {
        let leads = self.lock().file.peers.iter().any(|p| p.mode == PeerMode::Lead);
        let Some(rev) = leads.then(|| self.current().1).flatten() else { return };
        let mono = self.mono();
        let mut st = self.lock();
        let ids: Vec<DeviceId> = st.file.peers.iter().filter(|p| p.mode == PeerMode::Lead).map(|p| p.id.clone()).collect();
        let mut any = false;
        for id in ids {
            let l = st.links.entry(id).or_default();
            if l.sent.as_ref() != Some(&rev) && l.failures == 0 {
                l.next_at = mono;
                any = true;
            }
        }
        drop(st);
        if any {
            self.host.wake();
        }
    }

    /// Stand, Marke für „schon gemeldet“ und Grund, wenn nichts hinausgeht.
    fn current(&self) -> (Option<Shown>, Option<String>, Option<String>) {
        match self.host.given() {
            Some(s) => (Some(s.clone()), Some(s.rev), None),
            None => {
                let kept = self.host.kept();
                (None, kept.as_ref().map(|k| format!("!{k}")), kept)
            }
        }
    }

    fn note(&self, id: &str, kept: Option<String>) {
        let kept = kept.filter(|k| k.len() <= 20 && k.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'));
        self.link(id, |l| l.kept = kept);
        self.host.heard(id);
    }

    /// Was von `shown` hier noch fehlt.
    fn lacking(&self, shown: &Shown) -> Result<Vec<BlobRef>, Fail> {
        let lacks = |b: &&BlobRef| !self.host.mirror_has(&b.sha256) && !self.blobs.complete(&b.sha256, b.size);
        let mut out: Vec<BlobRef> = shown.blobs.iter().filter(lacks).cloned().collect();
        let mut seen = HashSet::new();
        out.retain(|b| seen.insert(b.sha256.clone()));
        if !out.is_empty() && self.host.free_bytes() < RESERVE + out.iter().map(|b| b.size).sum::<u64>() {
            return Err(Fail::NoSpace);
        }
        Ok(out)
    }

    fn accept(&self, from: &str, shown: &Shown) -> Result<(), Fail> {
        if !self.follows(from) || self.host.mirrored(from).as_ref() == Some(&shown.rev) {
            return Ok(());
        }
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        for b in shown.blobs.iter().filter(|b| !self.host.mirror_has(&b.sha256)) {
            if !files.iter().any(|(s, _)| *s == b.sha256) {
                files.push((b.sha256.clone(), self.blobs.path(&b.sha256)));
            }
        }
        let r = self.host.mirror(from, shown, &files);
        files.iter().for_each(|(sha, _)| self.blobs.forget(sha));
        // Mitten im Übernehmen beendet: Dann gilt das Ende.
        if !self.follows(from) {
            self.host.mirror_mode(from, PeerMode::All);
        }
        Ok(r?)
    }

    /// Der Vorgebende meldet seinen Stand.
    pub(crate) fn on_shown(&self, from: &str, shown: Option<Shown>, kept: Option<String>) -> Result<PeerReply, &'static str> {
        self.note(from, kept);
        // Beendet: annehmen und liegen lassen. Beim Wiederaufnehmen holt er es sich.
        let Some(shown) = shown.filter(|_| self.follows(from)) else { return Ok(PeerReply::Ok) };
        if !sound(&shown) {
            return Err("bad_message");
        }
        let blobs = self.lacking(&shown).map_err(|_| "no_space")?;
        if !blobs.is_empty() {
            self.lock().expect = blobs.iter().map(|b| b.sha256.clone()).collect();
            return Ok(PeerReply::Want { blobs });
        }
        self.lock().expect.clear();
        self.accept(from, &shown).map_err(|_| "io")?;
        Ok(PeerReply::Ok)
    }

    /// Ein Durchgang mit diesem Partner, in seiner Richtung.
    pub(crate) fn mirror_turn(&self, id: &str, mode: PeerMode, link: &mut dyn PeerLink) -> Result<Outcome, Fail> {
        self.rekey(id, link)?;
        // Wechselt das Bild währenddessen, zählt nur noch das neue.
        for _ in 0..3 {
            let done = if mode == PeerMode::Lead { self.give(id, link) } else { self.follow(id, link) };
            match done {
                Err(Fail::Gone) => {}
                r => return r.map(|()| Outcome::Same),
            }
        }
        Ok(Outcome::Stuck)
    }

    fn give(&self, id: &str, link: &mut dyn PeerLink) -> Result<(), Fail> {
        let (mut shown, rev, kept) = self.current();
        // Wer nicht mehr folgt, bekommt kein Bild, nur ein Lebenszeichen.
        let ended = self.link(id, |l| l.ended);
        if ended {
            shown = None;
        }
        let ask = |link: &mut dyn PeerLink| self.call(id, PeerMsg::Shown { shown: shown.clone(), kept: kept.clone() }, link, CALL).map(|r| r.reply);
        if let PeerReply::Want { blobs } = ask(link)? {
            for b in &blobs {
                let known = shown.as_ref().is_some_and(|s| s.blobs.contains(b));
                let path = self.host.given_file(&b.sha256).filter(|_| known).ok_or(Fail::Gone)?;
                self.push_file(id, b, &path, link)?;
            }
            if !matches!(ask(link)?, PeerReply::Ok) {
                return Err(Fail::Gone);
            }
        }
        self.link(id, |l| {
            l.sent = rev;
            // Er folgt wieder: jetzt mit Bild.
            if ended && !l.ended { Err(Fail::Gone) } else { Ok(()) }
        })
    }

    fn follow(&self, id: &str, link: &mut dyn PeerLink) -> Result<(), Fail> {
        let rev = self.host.mirrored(id);
        let PeerReply::Shown { shown, kept } = self.call(id, PeerMsg::Given { rev }, link, CALL)?.reply else {
            return Err(Fail::Io);
        };
        self.note(id, kept);
        let Some(shown) = shown.filter(|_| self.follows(id)) else { return Ok(()) };
        if !sound(&shown) {
            return Err(Fail::Io);
        }
        for b in self.lacking(&shown)? {
            self.pull_blob(id, &b, link)?;
        }
        self.accept(id, &shown)
    }

    /// Ein Stück einer Datei, die gerade gezeigt wird, und sonst nichts.
    pub(crate) fn given_blob(&self, sha: &str, offset: u64) -> Option<(Vec<u8>, bool)> {
        self.host.given()?.blobs.iter().find(|b| b.sha256 == sha)?;
        Blobs::read(&self.host.given_file(sha)?, offset).ok()
    }
}
