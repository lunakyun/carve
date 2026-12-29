//! PVault as the economy: the setting, the messages and what scripts see,
//! against a fake PVault that speaks the protocol.

use carve_core::config::Config;
use carve_core::pvault::{EcoMode, NOT_LOADED, to_minor};
use carve_core::*;
use std::collections::HashMap;

#[derive(Default)]
struct Mock {
    sent: Vec<String>,
    errors: Vec<String>,
    now: u64,
    installed: bool,
    digits: u32,
    accounts: HashMap<Vec<u8>, u64>,
    /// The request field numbers PVault was asked for.
    asked: Vec<u64>,
}

fn varint(d: &mut &[u8]) -> u64 {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let b = d[0];
        *d = &d[1..];
        n |= u64::from(b & 0x7f) << shift;
        if b < 0x80 {
            break;
        }
    }
    n
}

/// Fields as (number, integer, bytes).
fn fields(mut d: &[u8]) -> Vec<(u64, u64, Vec<u8>)> {
    let mut out = Vec::new();
    while !d.is_empty() {
        let key = varint(&mut d);
        if key & 7 == 0 {
            out.push((key >> 3, varint(&mut d), Vec::new()));
        } else {
            let n = varint(&mut d) as usize;
            out.push((key >> 3, 0, d[..n].to_vec()));
            d = &d[n..];
        }
    }
    out
}

fn put(out: &mut Vec<u8>, mut n: u64) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        out.push(if n == 0 { b } else { b | 0x80 });
        if n == 0 {
            return;
        }
    }
}

fn int(field: u64, n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    put(&mut out, field << 3);
    put(&mut out, n);
    out
}

fn msg(field: u64, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    put(&mut out, field << 3 | 2);
    put(&mut out, body.len() as u64);
    out.extend_from_slice(body);
    out
}

impl Host for Mock {
    fn send_message(&mut self, _: &Recipient, m: &str) {
        self.sent.push(m.to_string());
    }
    fn broadcast(&mut self, _: &str) {}
    fn send_title(&mut self, _: &PlayerRef, _: &str, _: Option<&str>) {}
    fn send_action_bar(&mut self, _: &PlayerRef, _: &str) {}
    fn heal(&mut self, _: &PlayerRef) {}
    fn set_health(&mut self, _: &PlayerRef, _: f64) {}
    fn kill(&mut self, _: &PlayerRef) {}
    fn teleport(&mut self, _: &PlayerRef, _: f64, _: f64, _: f64) {}
    fn execute_command(&mut self, _: &str) {}
    fn resolve_player(&mut self, uuid: &str) -> Option<String> {
        (uuid == STEVE).then(|| "Steve".to_string())
    }
    fn find_player(&mut self, name: &str) -> Option<PlayerRef> {
        name.eq_ignore_ascii_case("steve").then(steve)
    }
    fn has_permission(&mut self, _: &PlayerRef, _: &str) -> bool {
        true
    }
    fn schedule_wait(&mut self, _: u64, _: u64) {}
    fn now(&mut self) -> u64 {
        self.now
    }
    fn log(&mut self, level: LogLevel, m: &str) {
        if level == LogLevel::Error {
            self.errors.push(m.to_string());
        }
    }
    fn pvault_call(&mut self, request: &[u8]) -> Result<Vec<u8>, String> {
        if !self.installed {
            return Err(NOT_LOADED.into());
        }
        let top = fields(request);
        let version = fields(&top[0].2);
        assert_eq!(version[0].1, 1, "protocol major");
        let (kind, _, body) = top[1].clone();
        self.asked.push(kind);
        let mut reply = msg(1, &[int(1, 1), int(2, 1)].concat());
        if kind == 16 {
            reply.extend(msg(16, &int(4, u64::from(self.digits))));
            return Ok(reply);
        }
        let body = fields(&body);
        let id = fields(&body[0].2)[0].2.clone();
        assert_eq!(id.len(), 16);
        let amount = body.iter().find(|f| f.0 == 2).map_or(0, |f| f.1);
        let has = self.accounts.entry(id).or_insert(0);
        match kind {
            19 => *has += amount,
            20 if *has < amount => {
                let error = [int(1, 7), msg(2, b"insufficient funds"), int(3, *has)].concat();
                reply.extend(msg(2, &error));
                return Ok(reply);
            }
            20 => *has -= amount,
            22 => *has = amount,
            _ => assert_eq!(kind, 17),
        }
        reply.extend(msg(17, &int(2, *has)));
        Ok(reply)
    }
}

const STEVE: &str = "00000000-0000-0000-0000-000000000001";

fn steve() -> PlayerRef {
    PlayerRef {
        uuid: STEVE.into(),
        name: "Steve".into(),
    }
}

const SCRIPT: &str = r#"command /set:
    trigger:
        set player's balance to 100.555
        add 50 to player's balance
        remove 20 from balance of player
        send "%player's balance%"
        reset player's money
        send "%player's balance%"

command /buy:
    trigger:
        if player has at least 30 money:
            send "rich"
        if player doesn't have 30 money:
            send "poor"
        remove 30 from player's balance
        send "bought"

command /bad:
    trigger:
        add -5 to player's balance
        send "no"

command /huge:
    trigger:
        set player's balance to 100000000000000000000
        send "no"

command /get:
    trigger:
        send "%player's balance%"

command /off <offline player>:
    trigger:
        add 5 to arg-1's balance
        send "%arg-1's balance%"
"#;

fn setup(mode: EcoMode, installed: bool) -> (Engine, Mock) {
    let mut e = Engine::default();
    let (_, errs) = e.load(&[("t.carve".into(), SCRIPT.into())]);
    assert!(errs.is_empty(), "{errs:?}");
    e.set_economy_mode(mode);
    let h = Mock {
        installed,
        digits: 2,
        ..Default::default()
    };
    (e, h)
}

fn run(e: &mut Engine, h: &mut Mock, name: &str, args: &str) -> Vec<String> {
    h.sent.clear();
    e.run_command(name, Recipient::Player(steve()), args, h);
    std::mem::take(&mut h.sent)
}

#[test]
fn every_read_and_change_goes_to_pvault() {
    let (mut e, mut h) = setup(EcoMode::PVault, true);
    // 100.555 is rounded to the currency's two digits.
    assert_eq!(run(&mut e, &mut h, "set", ""), ["130.56", "0"]);
    assert_eq!(h.asked, [16, 22, 19, 20, 17, 22, 17]);
    assert!(h.errors.is_empty(), "{:?}", h.errors);
    assert_eq!(e.balances.get(STEVE), 0.0, "Carve's own economy is not used");
}

#[test]
fn not_enough_money_stops_the_script() {
    let (mut e, mut h) = setup(EcoMode::PVault, true);
    assert_eq!(run(&mut e, &mut h, "buy", ""), ["poor"]);
    assert!(
        h.errors[0].contains("not enough money: the balance is 0, 30 is needed"),
        "{:?}",
        h.errors
    );
    h.accounts.values_mut().for_each(|v| *v = 5000);
    h.errors.clear();
    assert_eq!(run(&mut e, &mut h, "buy", ""), ["rich", "bought"]);
    assert_eq!(run(&mut e, &mut h, "get", ""), ["20"]);
}

#[test]
fn negative_and_too_large_amounts_are_errors() {
    let (mut e, mut h) = setup(EcoMode::PVault, true);
    for name in ["bad", "huge"] {
        assert!(run(&mut e, &mut h, name, "").is_empty(), "{name}");
    }
    assert!(h.errors[0].contains("can't be negative"), "{:?}", h.errors);
    assert!(h.errors[1].contains("too much money"), "{:?}", h.errors);
    assert_eq!(h.asked, [16], "nothing was changed");
}

#[test]
fn offline_players_have_accounts_too() {
    let (mut e, mut h) = setup(EcoMode::PVault, true);
    assert_eq!(run(&mut e, &mut h, "off", "Nobody"), ["5"]);
    assert_eq!(h.accounts.len(), 1);
}

#[test]
fn a_missing_pvault_is_an_error() {
    let (mut e, mut h) = setup(EcoMode::PVault, false);
    assert!(run(&mut e, &mut h, "get", "").is_empty());
    assert!(run(&mut e, &mut h, "set", "").is_empty());
    assert_eq!(h.errors.len(), 2);
    assert!(h.errors.iter().all(|m| m.contains("PVault is not loaded")));
}

#[test]
fn auto_uses_carve_without_pvault_and_stays_with_pvault_once_seen() {
    let (mut e, mut h) = setup(EcoMode::Auto, false);
    assert_eq!(run(&mut e, &mut h, "set", ""), ["130.555", "0"]);
    h.installed = true;
    assert_eq!(run(&mut e, &mut h, "set", ""), ["130.56", "0"]);
    // Gone again: no silent change to Carve's balances.
    h.installed = false;
    h.now += 5_000;
    h.errors.clear();
    assert!(run(&mut e, &mut h, "get", "").is_empty());
    assert!(h.errors[0].contains("PVault is not loaded"), "{:?}", h.errors);
}

#[test]
fn carve_is_the_default_and_never_asks() {
    let (mut e, mut h) = setup(EcoMode::default(), true);
    assert_eq!(run(&mut e, &mut h, "buy", ""), ["poor", "bought"]);
    assert!(h.asked.is_empty());
}

#[test]
fn the_setting_is_read_from_config_sk() {
    let mode = |text| Config::parse(text).0.economy;
    assert_eq!(mode(carve_core::config::DEFAULT), EcoMode::Carve);
    assert_eq!(mode("# economy: pvault\n"), EcoMode::Carve);
    assert_eq!(mode("economy: PVault # ok\n"), EcoMode::PVault);
    assert_eq!(mode("economy: 'auto'"), EcoMode::Auto);
    let (c, warnings) = Config::parse("economy: vault");
    assert_eq!((c.economy, warnings.len()), (EcoMode::Carve, 1));
}

#[test]
fn amounts_round_to_the_smallest_unit() {
    assert_eq!(to_minor(0.005, 2), Ok(1));
    assert_eq!(to_minor(0.1 + 0.2, 2), Ok(30));
    assert_eq!(to_minor(7.0, 0), Ok(7));
    assert!(to_minor(f64::NAN, 2).is_err());
    assert!(to_minor(f64::INFINITY, 2).is_err());
    assert!(to_minor(1e18, 2).is_err());
}
