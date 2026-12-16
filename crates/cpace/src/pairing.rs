//! PIN/PAKE pairing state machine (`aio::pairing`), aio's `server/pairing.ts`:
//! aio's plain mode: the server shows a
//! 6-digit PIN; a new device sends it to `POST /__aio/pair` and gets the
//! app's key. A PIN lives 3 minutes and works once; 8 wrong guesses from one
//! address (one /64 for IPv6) lock that address out, and 20 wrong in all
//! burn the PIN.
//!
//! PAKE mode (`new_pake_pin`, 8 digits, as aio's `pairing: { pake: true }`):
//! the PIN never crosses the network. The two sides run CPace (`aio::cpace`)
//! bound to the TLS leaf the client sees, so a relay with its own certificate
//! learns nothing; a wrong confirmation costs a guess like a wrong PIN.
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const PIN_TTL: Duration = Duration::from_secs(180);
pub const PER_ADDRESS: u32 = 8;
pub const TOTAL: u32 = 20;
pub const OFFER_TTL: Duration = Duration::from_secs(30);
const OFFERS_PER_ADDRESS: usize = 2;
const OFFERS: usize = 64;

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Wrong, expired, used or burnt (one answer for all: no oracle).
    Invalid,
    /// This address guessed wrong too often.
    TooMany,
    /// A PAKE PIN was sent in the clear: refused, and the PIN is burnt.
    PakeOnly,
    /// Too many PAKE exchanges open; try again shortly.
    Busy,
    /// No such PAKE exchange (unknown, expired, answered): nothing charged.
    Unknown,
}

/// The server's answer to CPace message 1.
pub struct Offer {
    pub id: String,
    pub yb: [u8; 32],
    pub adb: Vec<u8>,
}

/// What a confirmed exchange gives: the server's tag and the box key.
pub struct Confirmed {
    pub tb: Vec<u8>,
    pub isk: Vec<u8>,
    pub sid: Vec<u8>,
}

struct Open {
    at: Instant,
    from: IpAddr,
    sid: Vec<u8>,
    keys: crate::Keys,
}

struct Pin {
    code: String,
    pake: bool,
    made: Instant,
    wrong: u32,
    per: HashMap<IpAddr, u32>,
    offers: HashMap<String, Open>,
}

impl Pin {
    fn locked(&self, b: IpAddr) -> bool {
        self.per.get(&b).copied().unwrap_or(0) >= PER_ADDRESS
    }

    /// One wrong guess from `b`; `true` when that burns the PIN.
    fn wrong_guess(&mut self, b: IpAddr) -> bool {
        self.wrong += 1;
        *self.per.entry(b).or_default() += 1;
        self.wrong >= TOTAL
    }
}

#[derive(Default)]
pub struct Pairing {
    pin: Mutex<Option<Pin>>,
}

/// This process's pairing: the app shows `pairing().new_pin()`.
pub fn pairing() -> Arc<Pairing> {
    static P: OnceLock<Arc<Pairing>> = OnceLock::new();
    P.get_or_init(Arc::default).clone()
}

/// An address as aio counts it: IPv6 by its /64, an IPv4 client of a
/// dual-stack listener (`::ffff:a.b.c.d`) as its IPv4 address.
fn bucket(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) if let Some(v4) = v6.to_ipv4_mapped() => IpAddr::V4(v4),
        IpAddr::V6(v6) => {
            let s = v6.segments();
            IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

impl Pairing {
    /// A fresh 6-digit PIN for plain pairing (any older one stops working).
    pub fn new_pin(&self) -> String {
        self.mint(6, false)
    }

    /// A fresh 8-digit PIN for PAKE pairing: the length tells a client never
    /// to send it.
    pub fn new_pake_pin(&self) -> String {
        self.mint(8, true)
    }

    fn mint(&self, digits: u32, pake: bool) -> String {
        let n = u64::from_le_bytes(crate::random::<8>());
        let code = format!("{:0w$}", n % 10u64.pow(digits), w = digits as usize);
        *self.slot() = Some(Pin {
            code: code.clone(),
            pake,
            made: Instant::now(),
            wrong: 0,
            per: HashMap::new(),
            offers: HashMap::new(),
        });
        code
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Pin>> {
        self.pin.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The live PIN at `now` (an expired one is dropped).
    fn live(slot: &mut Option<Pin>, now: Instant) -> Option<&mut Pin> {
        if slot.as_ref().is_some_and(|p| now.duration_since(p.made) > PIN_TTL) {
            *slot = None;
        }
        slot.as_mut()
    }

    /// Check a plain guess from `from` at `now`; a right one uses the PIN up.
    pub fn check(&self, guess: &str, from: IpAddr, now: Instant) -> Result<(), Refused> {
        let mut slot = self.slot();
        let Some(pin) = Self::live(&mut slot, now) else {
            return Err(Refused::Invalid);
        };
        let b = bucket(from);
        if pin.locked(b) {
            return Err(Refused::TooMany);
        }
        let right = same(guess, &pin.code);
        if pin.pake {
            // Sent in the clear: whoever saw it may use it, so it's gone.
            if right || pin.wrong_guess(b) {
                *slot = None;
            }
            return Err(Refused::PakeOnly);
        }
        if right {
            *slot = None;
            return Ok(());
        }
        if pin.wrong_guess(b) {
            *slot = None;
        }
        Err(Refused::Invalid)
    }

    /// CPace message 1 from `from`, on the leaf fingerprint `fp` it was
    /// served with. Costs no guess (Yb says nothing about the PIN).
    pub fn offer(
        &self,
        sid: &[u8; 16],
        ya: &[u8; 32],
        fp: &[u8],
        from: IpAddr,
        now: Instant,
    ) -> Result<Offer, Refused> {
        let mut slot = self.slot();
        let Some(pin) = Self::live(&mut slot, now).filter(|p| p.pake) else {
            return Err(Refused::Invalid);
        };
        let b = bucket(from);
        if pin.locked(b) {
            return Err(Refused::TooMany);
        }
        let r = crate::respond(&pin.code, fp, sid, ya, crate::random()).ok_or(Refused::Invalid)?;
        pin.offers.retain(|_, o| now.duration_since(o.at) <= OFFER_TTL);
        let mut mine: Vec<(Instant, String)> =
            pin.offers.iter().filter(|(_, o)| o.from == b).map(|(k, o)| (o.at, k.clone())).collect();
        mine.sort();
        for (_, k) in mine.iter().take((mine.len() + 1).saturating_sub(OFFERS_PER_ADDRESS)) {
            pin.offers.remove(k);
        }
        if pin.offers.len() >= OFFERS {
            return Err(Refused::Busy);
        }
        let id = crate::b64(&crate::random::<16>());
        pin.offers.insert(id.clone(), Open { at: now, from: b, sid: sid.to_vec(), keys: r.keys });
        Ok(Offer { id, yb: r.yb, adb: r.adb })
    }

    /// CPace message 2: the client's tag. Right → the PIN is used up; wrong →
    /// one wrong guess. One answer per exchange, right or wrong.
    pub fn confirm(&self, id: &str, ta: &[u8], from: IpAddr, now: Instant) -> Result<Confirmed, Refused> {
        let mut slot = self.slot();
        let Some(pin) = Self::live(&mut slot, now) else {
            return Err(Refused::Unknown);
        };
        let Some(o) = pin.offers.remove(id).filter(|o| now.duration_since(o.at) <= OFFER_TTL) else {
            return Err(Refused::Unknown);
        };
        let b = bucket(from);
        if pin.locked(b) {
            return Err(Refused::TooMany);
        }
        if !same_bytes(ta, &o.keys.ta) {
            if pin.wrong_guess(b) {
                *slot = None;
            }
            return Err(Refused::Invalid);
        }
        *slot = None;
        Ok(Confirmed { tb: o.keys.tb, isk: o.keys.isk, sid: o.sid })
    }
}

/// Equal strings, in time that doesn't depend on where they differ (empty
/// never equals anything: no key is no key shown).
fn same(a: &str, b: &str) -> bool {
    !a.is_empty() && same_bytes(a.as_bytes(), b.as_bytes())
}

fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn a_pin_works_once() {
        let p = Pairing::default();
        let pin = p.new_pin();
        assert_eq!(pin.len(), 6);
        assert_eq!(p.check(&pin, ip("10.0.0.2"), Instant::now()), Ok(()));
        assert_eq!(p.check(&pin, ip("10.0.0.2"), Instant::now()), Err(Refused::Invalid));
    }

    #[test]
    fn pake_pairs_without_sending_the_pin() {
        let p = Pairing::default();
        let pin = p.new_pake_pin();
        assert_eq!(pin.len(), 8);
        let (fp, from, now) = (crate::fingerprint(b"leaf"), ip("10.0.0.2"), Instant::now());
        // Right PIN, same certificate view: both sides end with the same keys.
        let st = crate::start(&pin, &fp, crate::random(), crate::random());
        let offer = p.offer(&st.sid, &st.ya, &fp, from, now).unwrap();
        let mine = crate::finish(&st, &offer.yb, &offer.adb).unwrap();
        let ok = p.confirm(&offer.id, &mine.ta, from, now).unwrap();
        assert_eq!((ok.tb, ok.isk), (mine.tb, mine.isk));
        // Used up.
        assert!(p.offer(&st.sid, &st.ya, &fp, from, now).is_err());
    }

    #[test]
    fn pake_refuses_wrong_pins_relays_and_the_pin_in_the_clear() {
        let p = Pairing::default();
        let pin = p.new_pake_pin();
        let (fp, from, now) = (crate::fingerprint(b"leaf"), ip("10.0.0.2"), Instant::now());
        let st = crate::start("00000000", &fp, crate::random(), crate::random());
        let offer = p.offer(&st.sid, &st.ya, &fp, from, now).unwrap();
        let keys = crate::finish(&st, &offer.yb, &offer.adb).unwrap();
        assert!(matches!(p.confirm(&offer.id, &keys.ta, from, now), Err(Refused::Invalid)));
        // One answer per exchange.
        assert!(matches!(p.confirm(&offer.id, &keys.ta, from, now), Err(Refused::Unknown)));
        // A relay that shows the client its own certificate.
        let st = crate::start(&pin, &crate::fingerprint(b"relay"), crate::random(), crate::random());
        let offer = p.offer(&st.sid, &st.ya, &fp, from, now).unwrap();
        let keys = crate::finish(&st, &offer.yb, &offer.adb).unwrap();
        assert!(matches!(p.confirm(&offer.id, &keys.ta, from, now), Err(Refused::Invalid)));
        // Exchanges expire.
        let st = crate::start(&pin, &fp, crate::random(), crate::random());
        let offer = p.offer(&st.sid, &st.ya, &fp, from, now).unwrap();
        let keys = crate::finish(&st, &offer.yb, &offer.adb).unwrap();
        assert!(matches!(
            p.confirm(&offer.id, &keys.ta, from, now + OFFER_TTL + Duration::from_secs(1)),
            Err(Refused::Unknown)
        ));
        // Sent in the clear, it's refused and burnt.
        assert_eq!(p.check(&pin, from, now), Err(Refused::PakeOnly));
        assert!(p.offer(&st.sid, &st.ya, &fp, from, now).is_err());
    }

    #[test]
    fn a_pin_expires() {
        let p = Pairing::default();
        let pin = p.new_pin();
        let later = Instant::now() + PIN_TTL + Duration::from_secs(1);
        assert_eq!(p.check(&pin, ip("10.0.0.2"), later), Err(Refused::Invalid));
    }

    #[test]
    fn guessing_is_limited_per_address_and_in_all() {
        let p = Pairing::default();
        let pin = p.new_pin();
        let wrong = if pin == "000000" { "000001" } else { "000000" };
        for _ in 0..PER_ADDRESS {
            assert_eq!(p.check(wrong, ip("10.0.0.2"), Instant::now()), Err(Refused::Invalid));
        }
        // Locked out, even with the right PIN; the same /64 counts as one.
        assert_eq!(p.check(&pin, ip("10.0.0.2"), Instant::now()), Err(Refused::TooMany));
        for i in 0..PER_ADDRESS {
            _ = p.check(wrong, ip(&format!("fd00::{i}")), Instant::now());
        }
        assert_eq!(p.check(&pin, ip("fd00::99"), Instant::now()), Err(Refused::TooMany));
        // 20 wrong in all burn it for everyone.
        for i in 0..4 {
            _ = p.check(wrong, ip(&format!("10.0.1.{i}")), Instant::now());
        }
        assert_eq!(p.check(&pin, ip("10.0.2.1"), Instant::now()), Err(Refused::Invalid));
    }

    /// On a dual-stack listener (`[::]`) an IPv4 client is `::ffff:a.b.c.d`:
    /// it is its own address, not one /64 with every other IPv4 client.
    #[test]
    fn an_ipv4_client_on_a_dual_stack_listener_is_its_own_address() {
        let p = Pairing::default();
        let pin = p.new_pin();
        let wrong = if pin == "000000" { "000001" } else { "000000" };
        for _ in 0..PER_ADDRESS {
            _ = p.check(wrong, ip("::ffff:10.0.0.2"), Instant::now());
        }
        assert_eq!(p.check(&pin, ip("::ffff:10.0.0.2"), Instant::now()), Err(Refused::TooMany));
        assert_eq!(p.check(&pin, ip("10.0.0.2"), Instant::now()), Err(Refused::TooMany), "one machine");
        assert_eq!(p.check(&pin, ip("::ffff:10.0.0.3"), Instant::now()), Ok(()));
    }
}
