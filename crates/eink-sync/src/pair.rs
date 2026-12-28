//! Koppeln: Dieser Rahmen fragt an (B) oder zeigt den Code (A).

use std::time::Duration;

use eink_core::*;
use jiff::Timestamp;

use crate::crypto::{hex, new_code, random, unhex, valid_id, Once, Proofs, Transcript};
use crate::model::{Peer, MAX_PEERS};
use crate::node::{Fail, Finder, LinkError, Node, PeerLink, State, RESERVE};
use crate::wire::{common_proto, PeerMsg, PeerReply};

const VALID: Duration = Duration::from_secs(10 * 60);
const TRIES: u8 = 3;
const HOUR: Duration = Duration::from_secs(3600);
const DAY: Duration = Duration::from_secs(24 * 3600);
/// So oft darf jemand im WLAN einen Code auslösen, ohne ihn einzulösen. Ein
/// Neustart oder eine geglückte Kopplung setzt die Zählung zurück.
const PER_HOUR: usize = 3;
const PER_DAY: usize = 6;
/// Holt der andere so lange nichts ab, erreicht er diesen Rahmen nicht.
pub(crate) const GIVE_UP: Duration = Duration::from_secs(90);
const PATH: &str = "/api/peer/pair";
const SHORT: Duration = Duration::from_secs(10);

/// Auf Seite A: Ein Code steht auf dem Display.
#[derive(Clone)]
pub(crate) struct Guest {
    session: String,
    code: String,
    k0: [u8; 32],
    t: [u8; 32],
    from: FrameCard,
    tries: u8,
    pub until: Duration,
}

/// Auf Seite B: Der Code wird eingetippt.
#[derive(Clone)]
pub(crate) struct Asking {
    session: String,
    k0: [u8; 32],
    t: [u8; 32],
    to: FrameCard,
    fixed_addr: bool,
    left: u8,
    until: Duration,
    until_at: Timestamp,
}

impl Node {
    pub fn on_pair(&self, body: PairRequest) -> Result<PairResponse, PeerError> {
        match body {
            PairRequest::Start { proto, from, pk } => self.on_start(proto, from, &pk),
            PairRequest::Finish { session, proof } => self.on_finish(&session, &proof),
            PairRequest::Cancel { session } => {
                let mut st = self.lock();
                if st.guest.as_ref().is_some_and(|g| g.session == session) {
                    st.guest = None;
                    drop(st);
                    self.host.show_code(None);
                }
                Ok(PairResponse::Cancelled)
            }
        }
    }

    /// „Verbinden erlauben“ und „Nicht mehr erlauben“. Antwort: Restzeit in Sekunden.
    pub fn allow(&self, on: bool) -> u32 {
        let mut st = self.lock();
        st.allowed = on.then(|| self.mono() + VALID);
        let shown = !on && st.guest.take().is_some();
        let left = self.allowed_s(&st);
        drop(st);
        if shown {
            self.host.show_code(None);
        }
        left
    }

    pub(crate) fn allowed_s(&self, st: &State) -> u32 {
        st.allowed.map_or(0, |until| until.saturating_sub(self.mono()).as_secs_f64().ceil() as u32)
    }

    fn on_start(&self, proto: u32, from: FrameCard, pk: &str) -> Result<PairResponse, PeerError> {
        let proto = common_proto(proto).ok_or(PeerError::NeedsUpdate)?;
        let pk_b: [u8; 32] = unhex(pk).ok_or(PeerError::Unknown)?;
        if !valid_id(&from.id) || from.id == self.me || !valid_card(&from) {
            return Err(PeerError::Unknown);
        }
        let mono = self.mono();
        let mut st = self.lock();
        if st.allowed.is_none_or(|until| until <= mono) {
            return Err(PeerError::NotAllowed);
        }
        if st.file.joining.is_some() || st.asking.as_ref().is_some_and(|a| a.until > mono) {
            return Err(PeerError::Busy);
        }
        st.codes.retain(|t| mono.saturating_sub(*t) < DAY);
        let lately = st.codes.iter().filter(|t| mono.saturating_sub(**t) < HOUR).count();
        let full = st.file.peers.len() >= MAX_PEERS && !st.file.peers.iter().any(|p| p.id == from.id);
        if st.guest.as_ref().is_some_and(|g| g.until > mono) || lately >= PER_HOUR || st.codes.len() >= PER_DAY {
            return Err(PeerError::TooMany);
        }
        if full {
            return Err(PeerError::Full);
        }
        let once = Once::new().ok_or(PeerError::Io)?;
        let (pk_a, session) = (once.public, hex(&random::<16>()));
        let k0 = once.agree(&pk_b).ok_or(PeerError::Unknown)?;
        let mut me = self.host.card();
        me.addr.clear();
        let t = Transcript {
            proto,
            id_b: &from.id,
            name_b: &from.name,
            pk_b: &pk_b,
            id_a: &me.id,
            name_a: &me.name,
            pk_a: &pk_a,
            session: &session,
        }
        .hash();
        let code = new_code();
        st.codes.push(mono);
        st.guest = Some(Guest {
            session: session.clone(),
            code: code.clone(),
            k0,
            t,
            from: from.clone(),
            tries: TRIES,
            until: mono + VALID,
        });
        drop(st);
        self.host.show_code(Some((&format!("{} {}", &code[..4], &code[4..]), &from.name)));
        self.host.wake();
        Ok(PairResponse::Started { proto, me, pk: hex(&pk_a), session })
    }

    fn on_finish(&self, session: &str, proof: &str) -> Result<PairResponse, PeerError> {
        let mono = self.mono();
        // Erst zählen, dann rechnen: Auch gleichzeitig gibt es nur 3 Versuche.
        let guest = {
            let mut st = self.lock();
            let g = st
                .guest
                .as_mut()
                .filter(|g| g.session == session && g.until > mono && g.tries > 0)
                .ok_or(PeerError::Expired)?;
            g.tries -= 1;
            g.clone()
        };
        let proofs = Proofs::new(guest.k0, guest.t, &guest.code);
        let good = unhex::<32>(proof).is_some_and(|p| proofs.check(b"b", &p));
        let mut st = self.lock();
        let current = st.guest.as_ref().is_some_and(|g| g.session == session);
        if !current {
            return Err(PeerError::Expired);
        }
        if !good {
            let left = st.guest.as_ref().map_or(0, |g| g.tries);
            if left == 0 {
                st.guest = None;
                drop(st);
                self.host.show_code(None);
            }
            return Err(PeerError::WrongCode { left });
        }
        st.guest = None;
        self.add_peer(&mut st, &guest.from, &proofs.key(), false, false)?;
        st.codes.clear();
        st.allowed = None;
        drop(st);
        self.host.show_code(None);
        Ok(PairResponse::Finished { proof: hex(&proofs.make(b"a")) })
    }

    fn add_peer(
        &self,
        st: &mut State,
        card: &FrameCard,
        key: &[u8; 32],
        fixed_addr: bool,
        choose: bool,
    ) -> Result<(), PeerError> {
        self.host.paired();
        // Neu gekoppelt wird immer erst für alles; ein altes Folgen ist damit zu Ende.
        self.host.mirror_mode(&card.id, PeerMode::All);
        st.file.peers.retain(|p| p.id != card.id);
        st.links.remove(&card.id);
        st.file.peers.push(Peer {
            id: card.id.clone(),
            name: card.name.clone(),
            addr: card.addr.clone(),
            key: hex(key),
            panel: card.panel.clone(),
            fixed_addr,
            ready: false,
            choose,
            renew: false,
            pending: None,
            mine: false,
            proto: 1,
            same_ms: None,
            wish: None,
            mode: PeerMode::All,
            paused: false,
        });
        st.failed = None;
        st.dirty = true;
        st.change_now(self.mono());
        self.host.wake();
        if self.save(st) { Ok(()) } else { Err(PeerError::Io) }
    }

    // --- Seite B ---

    pub fn search(&self, link: &mut dyn PeerLink, finder: &mut dyn Finder) -> Vec<FrameCard> {
        let mut out: Vec<FrameCard> = Vec::new();
        for addr in finder.find(Duration::from_secs(3)).into_iter().take(32) {
            let addr = addr.to_string();
            let Ok(mut card) = link.hello(&addr) else { continue };
            if card.id != self.me && valid_id(&card.id) && valid_card(&card) && !out.iter().any(|c| c.id == card.id) {
                card.addr = addr;
                card.paired = self.lock().file.peers.iter().any(|p| p.id == card.id && p.ready);
                out.push(card);
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// `typed`: Adresse von Hand eingegeben, sie bleibt dann fest.
    pub fn pair(&self, addr: &str, typed: bool, link: &mut dyn PeerLink) -> Result<Pairing, PeerError> {
        let addr = normal_addr(addr).ok_or(PeerError::NotFound)?;
        self.pair_cancel(link);
        {
            let st = self.lock();
            if st.file.joining.is_some() || st.guest.as_ref().is_some_and(|g| g.until > self.mono()) {
                return Err(PeerError::Busy);
            }
        }
        let once = Once::new().ok_or(PeerError::Io)?;
        let (me, pk_b) = (self.host.card(), once.public);
        let start = PairRequest::Start { proto: crate::PROTO, from: me.clone(), pk: hex(&pk_b) };
        let PairResponse::Started { proto, me: mut to, pk, session } = self.pair_post(&addr, &start, link)? else {
            return Err(PeerError::NotFound);
        };
        let proto = common_proto(proto).ok_or(PeerError::NeedsUpdate)?;
        if !valid_id(&to.id) || to.id == self.me || !valid_card(&to) || session.len() > 64 {
            return Err(PeerError::NotFound);
        }
        let st = self.lock();
        if st.file.peers.len() >= MAX_PEERS && !st.file.peers.iter().any(|p| p.id == to.id) {
            return Err(PeerError::Full);
        }
        drop(st);
        let pk_a: [u8; 32] = unhex(&pk).ok_or(PeerError::NotFound)?;
        let t = Transcript {
            proto,
            id_b: &me.id,
            name_b: &me.name,
            pk_b: &pk_b,
            id_a: &to.id,
            name_a: &to.name,
            pk_a: &pk_a,
            session: &session,
        }
        .hash();
        let k0 = once.agree(&pk_a).ok_or(PeerError::NotFound)?;
        to.addr = addr;
        let until_at = self.host.clock().now() + jiff::SignedDuration::try_from(VALID).unwrap_or_default();
        let waiting = Pairing::Waiting { name: to.name.clone(), takes_s: to.panel.takes_s, until: until_at };
        let until = self.mono() + VALID;
        self.lock().asking =
            Some(Asking { session, k0, t, to, fixed_addr: typed, left: TRIES, until, until_at });
        Ok(waiting)
    }

    fn pair_post(&self, addr: &str, body: &PairRequest, link: &mut dyn PeerLink) -> Result<PairResponse, PeerError> {
        let bytes = serde_json::to_vec(body).map_err(|_| PeerError::Io)?;
        // Der andere rechnet eine bcrypt-Runde, auf dem Pi Zero einige Sekunden.
        let limit = if matches!(body, PairRequest::Finish { .. }) { 3 * SHORT } else { SHORT };
        let r = link.post(addr, PATH, None, &bytes, limit).map_err(|e| match e {
            LinkError::Unreachable => PeerError::Unreachable,
            LinkError::Status(401) => PeerError::WrongCode { left: 0 },
            LinkError::Status(403) => PeerError::NotAllowed,
            LinkError::Status(409) => PeerError::NeedsUpdate,
            LinkError::Status(410) => PeerError::Expired,
            LinkError::Status(429) => PeerError::TooMany,
            LinkError::Status(423) => PeerError::Full,
            LinkError::Status(503) => PeerError::Busy,
            LinkError::Status(_) => PeerError::NotFound,
        })?;
        serde_json::from_slice(&r).map_err(|_| PeerError::NotFound)
    }

    pub fn pair_code(&self, code: &str, link: &mut dyn PeerLink) -> Result<Pairing, PeerError> {
        let mono = self.mono();
        let ask = {
            let mut st = self.lock();
            if st.asking.as_ref().is_some_and(|a| a.until <= mono) {
                st.asking = None;
            }
            st.asking.clone().ok_or(PeerError::Expired)?
        };
        let digits: String = code.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
        if digits.len() != 8 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            // Ein Tippfehler, den schon dieser Rahmen erkennt, kostet nichts.
            return Err(PeerError::WrongCode { left: ask.left });
        }
        let proofs = Proofs::new(ask.k0, ask.t, &digits);
        let finish = PairRequest::Finish { session: ask.session.clone(), proof: hex(&proofs.make(b"b")) };
        let answer = self.pair_post(&ask.to.addr, &finish, link);
        let mut st = self.lock();
        let proof = match answer {
            Ok(PairResponse::Finished { proof }) => proof,
            Ok(_) => return Err(PeerError::NotFound),
            Err(PeerError::WrongCode { .. }) => {
                let left = st.asking.as_mut().map_or(0, |a| {
                    a.left = a.left.saturating_sub(1);
                    a.left
                });
                if left == 0 {
                    st.asking = None;
                }
                return Err(PeerError::WrongCode { left });
            }
            Err(PeerError::Expired) => {
                st.asking = None;
                return Err(PeerError::Expired);
            }
            Err(e) => return Err(e),
        };
        st.asking = None;
        // Ohne diesen Beweis hätte jemand anders als der Rahmen geantwortet.
        if !unhex::<32>(&proof).is_some_and(|p| proofs.check(b"a", &p)) {
            return Err(PeerError::Unknown);
        }
        self.add_peer(&mut st, &ask.to, &proofs.key(), ask.fixed_addr, true)?;
        st.theirs = None;
        drop(st);
        if let Ok(r) = self.call(&ask.to.id, PeerMsg::Index, link, SHORT * 6) {
            if let PeerReply::Index { amount, .. } = r.reply {
                self.lock().theirs = Some(amount);
            }
        }
        self.pairing(&self.lock()).ok_or(PeerError::Expired)
    }

    pub fn pair_keep(&self, keep: Keep, link: &mut dyn PeerLink) -> Result<Pairing, PeerError> {
        let id = {
            let st = self.lock();
            st.file.peers.iter().find(|p| p.choose).map(|p| p.id.clone()).ok_or(PeerError::Expired)?
        };
        match keep {
            Keep::Theirs => {
                if self.host.free_bytes() < RESERVE + self.host.backup_bytes() {
                    return Err(PeerError::NoSpace);
                }
                self.lock().file.joining = Some(id.clone());
            }
            Keep::Mine => {
                // Nach einem Stromausfall fragt der Mensch noch einmal, dabei
                // hat der andere längst übernommen.
                let asked = match self.call(&id, PeerMsg::Adopt, link, SHORT) {
                    Err(Fail::Late) => Ok(()),
                    r => r.map(drop),
                };
                asked.map_err(|e| match e {
                    Fail::NoSpace => PeerError::NoSpace,
                    Fail::Unknown => PeerError::Expired,
                    Fail::NeedsUpdate => PeerError::NeedsUpdate,
                    Fail::Busy => PeerError::Busy,
                    _ => PeerError::Unreachable,
                })?;
                let mono = self.mono();
                self.lock().given_at = Some(mono);
            }
        }
        let mut st = self.lock();
        for p in st.file.peers.iter_mut().filter(|p| p.id == id) {
            p.choose = false;
        }
        (st.join, st.join_at, st.join_failures) = ((0, 0), Duration::ZERO, 0);
        st.dirty = true;
        self.save(&mut st);
        self.host.wake();
        self.pairing(&st).ok_or(PeerError::Expired)
    }

    /// Bricht ab, solange noch nichts übernommen ist.
    pub fn pair_cancel(&self, link: &mut dyn PeerLink) {
        let (ask, half) = {
            let mut st = self.lock();
            st.failed = None;
            let half: Vec<DeviceId> = st.file.peers.iter().filter(|p| !p.ready).map(|p| p.id.clone()).collect();
            (st.asking.take(), half)
        };
        if let Some(a) = ask {
            let _ = self.pair_post(&a.to.addr, &PairRequest::Cancel { session: a.session }, link);
        }
        for id in half {
            self.unpair(&id, link);
        }
    }

    /// Meldet sich ab, wenn der andere erreichbar ist, und vergisst ihn.
    pub fn unpair(&self, id: &str, link: &mut dyn PeerLink) -> bool {
        if !self.knows(id) {
            return false;
        }
        let _ = self.call(id, PeerMsg::Bye, link, Duration::from_secs(5));
        let mut st = self.lock();
        st.given_at = None;
        st.served.clear();
        self.drop_peer(&mut st, id);
        true
    }

    /// Vor dem Werksreset.
    pub fn leave(&self, link: &mut dyn PeerLink) {
        let ids: Vec<DeviceId> = self.lock().file.peers.iter().map(|p| p.id.clone()).collect();
        for id in ids {
            self.unpair(&id, link);
        }
    }

    /// Abgelaufene Codes und Kopplungen, die nicht vorankommen.
    pub(crate) fn expire(&self, link: &mut dyn PeerLink) {
        let mono = self.mono();
        let mut st = self.lock();
        if st.guest.as_ref().is_some_and(|g| g.until <= mono) {
            st.guest = None;
            self.host.show_code(None);
        }
        let waiting = st.file.peers.iter().find(|p| !p.ready && !p.choose).map(|p| (p.id.clone(), p.name.clone()));
        let (Some(since), Some((id, name))) = (st.given_at, waiting) else { return };
        let last = st.links.get(&id).and_then(|l| l.heard).unwrap_or_default().max(since);
        if mono.saturating_sub(last) < GIVE_UP {
            st.given_at = Some(last);
            return;
        }
        drop(st);
        self.unpair(&id, link);
        self.lock().failed = Some(say!(
            de: "„{name}“ erreicht diesen Rahmen nicht. Starte das Verbinden bitte an „{name}“.",
            en: "“{name}” can’t reach this frame. Please start connecting on “{name}”."
        ));
    }

    /// Ein Versuch, alles zu übernehmen.
    pub(crate) fn join_turn(&self, id: &str, link: &mut dyn PeerLink) {
        let result = self.join(id, link);
        let mono = self.mono();
        let mut st = self.lock();
        let why = match result {
            Ok(()) => {
                st.links.entry(id.into()).or_default().next_at = Duration::ZERO;
                return;
            }
            Err(Fail::NoSpace) => say!(de: "Auf der Speicherkarte ist zu wenig Platz. Es wurde nichts geändert.", en: "There isn’t enough space on the memory card. Nothing was changed."),
            Err(Fail::Unknown) => say!(de: "Der andere Rahmen kennt diese Verbindung nicht mehr. Es wurde nichts geändert.", en: "The other frame no longer knows this connection. Nothing was changed."),
            Err(Fail::NeedsUpdate) => say!(de: "Einer der Rahmen braucht erst ein Update. Es wurde nichts geändert.", en: "One of the frames needs an update first. Nothing was changed."),
            Err(Fail::Io) if st.join_failures >= 5 => {
                say!(de: "Das Übernehmen hat nicht geklappt. Es wurde nichts geändert.", en: "Copying didn’t work. Nothing was changed.")
            }
            Err(_) => {
                // Angefangene Dateien bleiben, es geht dort weiter.
                let wait = [2, 5, 10, 30, 60].get(st.join_failures).copied().unwrap_or(300);
                st.join_at = mono + Duration::from_secs(wait);
                st.join_failures += 1;
                return;
            }
        };
        drop(st);
        self.unpair(id, link);
        self.lock().failed = Some(why);
    }

    pub(crate) fn pairing(&self, st: &State) -> Option<Pairing> {
        if let Some(a) = st.asking.as_ref().filter(|a| a.until > self.mono()) {
            return Some(Pairing::Waiting {
                name: a.to.name.clone(),
                takes_s: a.to.panel.takes_s,
                until: a.until_at,
            });
        }
        if st.file.joining.is_some() {
            return Some(Pairing::Joining { done: st.join.0, total: st.join.1 });
        }
        if let Some(p) = st.file.peers.iter().find(|p| p.choose) {
            let mine = self.host.items().map(|i| Self::amount(&i)).unwrap_or_default();
            return Some(Pairing::Choose { id: p.id.clone(), mine, theirs: st.theirs, name: p.name.clone() });
        }
        if st.given_at.is_some() {
            let total = st.file.entries.values().filter(|e| e.blob.is_some()).count() as u32;
            return Some(Pairing::Joining { done: (st.served.len() as u32).min(total), total });
        }
        st.failed.clone().map(|message| Pairing::Failed { message })
    }
}

pub(crate) fn valid_card(c: &FrameCard) -> bool {
    let plain = |s: &str, max: usize| s.len() <= max && !s.chars().any(char::is_control);
    !c.name.is_empty() && plain(&c.name, 200) && plain(&c.addr, 255) && plain(&c.version, 64) && plain(&c.panel.model, 64)
}

/// `host`, `host:port` oder eine aus dem Browser kopierte Adresse.
fn normal_addr(s: &str) -> Option<String> {
    let s = s.trim();
    let s = s.strip_prefix("http://").unwrap_or(s);
    let s = s.split('/').next().unwrap_or_default();
    let ok = |c: char| c.is_ascii_alphanumeric() || ".-_:[]".contains(c);
    if s.is_empty() || s.len() > 255 || !s.chars().all(ok) {
        return None;
    }
    let has_port = s.rsplit_once(':').is_some_and(|(h, p)| {
        !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && (!h.contains(':') || h.ends_with(']'))
    });
    let bare_v6 = !s.starts_with('[') && s.matches(':').count() > 1;
    Some(if bare_v6 {
        format!("[{s}]:80")
    } else if has_port {
        s.into()
    } else {
        format!("{s}:80")
    })
}
