//! PVault as the economy: the `economy:` setting and the protocol.
//!
//! PVault (<https://github.com/vyPal/PVault>) is a plugin that keeps one
//! economy for the whole server and answers protobuf messages over IPC. The
//! protocol is 0BSD (`proto/pvault/economy/v1/economy.proto`); the few
//! messages Carve needs are written by hand here. PVault fires no events while
//! it answers, so a script line can wait for the answer.

use crate::compile::{CmpOp, Cond};
use crate::economy::EcoOp;
use crate::engine::Engine;
use crate::expr::{Env, Expr, Prop, Ty, parse_expr};
use crate::host::Host;
use crate::lexer::Tok;

/// The error when PVault isn't there. The host answers with exactly this.
pub const NOT_LOADED: &str = "PVault is not loaded";
/// The major version of the protocol this file speaks.
const MAJOR: u64 = 1;
/// How long the currency's digits are trusted before PVault is asked again.
const CURRENCY_MS: u64 = 1_000;

/// Where balances are kept: the `economy:` line of `config.yml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EcoMode {
    #[default]
    Carve,
    PVault,
    /// PVault when it is installed, else Carve's own.
    Auto,
}

/// The economy setting in the text of `config.yml`.
pub fn parse_config(text: &str) -> Result<EcoMode, String> {
    let mut mode = EcoMode::Carve;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.trim() != "economy" {
            continue;
        }
        let value = value.trim().trim_matches(['"', '\'']);
        mode = match value.to_ascii_lowercase().as_str() {
            "carve" => EcoMode::Carve,
            "pvault" => EcoMode::PVault,
            "auto" => EcoMode::Auto,
            _ => return Err(format!("economy: '{value}' is not carve, pvault or auto")),
        };
    }
    Ok(mode)
}

#[derive(Debug, Default)]
pub(crate) struct State {
    mode: EcoMode,
    /// `auto` saw PVault answer once: from then on it is the economy.
    found: bool,
    /// Fraction digits and when they were read.
    digits: Option<(u32, u64)>,
}

// ---------- protobuf ----------

fn varint(out: &mut Vec<u8>, mut n: u64) {
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        out.push(if n == 0 { byte } else { byte | 0x80 });
        if n == 0 {
            return;
        }
    }
}

fn int(out: &mut Vec<u8>, field: u32, n: u64) {
    varint(out, u64::from(field) << 3);
    varint(out, n);
}

fn bytes(out: &mut Vec<u8>, field: u32, data: &[u8]) {
    varint(out, u64::from(field) << 3 | 2);
    varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

/// A `Request` with `body` in field `field`.
fn request(field: u32, body: &[u8]) -> Vec<u8> {
    let mut version = Vec::new();
    int(&mut version, 1, MAJOR);
    int(&mut version, 2, 1);
    let mut out = Vec::new();
    bytes(&mut out, 1, &version);
    bytes(&mut out, field, body);
    out
}

/// `GetBalance`, or with an amount `Deposit`, `Withdraw` and `SetBalance`.
fn account_request(field: u32, uuid: [u8; 16], amount: Option<u64>) -> Vec<u8> {
    let mut account = Vec::new();
    bytes(&mut account, 1, &uuid);
    let mut body = Vec::new();
    bytes(&mut body, 1, &account);
    if let Some(n) = amount {
        int(&mut body, 2, n);
        bytes(&mut body, 3, b"Carve script");
    }
    request(field, &body)
}

enum Field<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

/// The fields of a message.
fn fields(mut data: &[u8]) -> Option<Vec<(u64, Field<'_>)>> {
    fn read(data: &mut &[u8]) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let (&b, rest) = data.split_first()?;
            *data = rest;
            n |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                return Some(n);
            }
        }
        None
    }
    let mut out = Vec::new();
    while !data.is_empty() {
        let key = read(&mut data)?;
        let value = match key & 7 {
            0 => Field::Int(read(&mut data)?),
            2 => {
                let n = usize::try_from(read(&mut data)?).ok()?;
                let (head, tail) = data.split_at_checked(n)?;
                data = tail;
                Field::Bytes(head)
            }
            _ => return None,
        };
        out.push((key >> 3, value));
    }
    Some(out)
}

fn int_of(f: &[(u64, Field)], field: u64) -> i64 {
    f.iter()
        .find_map(|(k, v)| match v {
            Field::Int(n) if *k == field => Some(*n as i64),
            _ => None,
        })
        .unwrap_or(0)
}

fn msg_of<'a>(f: &[(u64, Field<'a>)], field: u64) -> Option<&'a [u8]> {
    f.iter().find_map(|(k, v)| match v {
        Field::Bytes(b) if *k == field => Some(*b),
        _ => None,
    })
}

#[derive(Debug, PartialEq)]
enum Reply {
    Balance(i64),
    Currency(u32),
    /// Code, message and the balance for "insufficient funds".
    Error(i64, String, i64),
}

fn reply(data: &[u8]) -> Option<Reply> {
    let f = fields(data)?;
    if let Some(e) = msg_of(&f, 2) {
        let e = fields(e)?;
        let text = msg_of(&e, 2).map(String::from_utf8_lossy).unwrap_or_default();
        return Some(Reply::Error(int_of(&e, 1), text.into_owned(), int_of(&e, 3)));
    }
    if let Some(c) = msg_of(&f, 16) {
        let digits = u32::try_from(int_of(&fields(c)?, 4)).ok()?;
        return (digits <= 18).then_some(Reply::Currency(digits));
    }
    let b = msg_of(&f, 17)?;
    Some(Reply::Balance(int_of(&fields(b)?, 2)))
}

// ---------- amounts ----------

/// The 16 bytes of a uuid written with or without `-`.
fn uuid_bytes(uuid: &str) -> Result<[u8; 16], String> {
    let hex: String = uuid.chars().filter(|c| *c != '-').collect();
    u128::from_str_radix(&hex, 16)
        .ok()
        .filter(|_| hex.len() == 32)
        .map(u128::to_be_bytes)
        .ok_or_else(|| format!("'{uuid}' is not a player id"))
}

/// A script's number in PVault's smallest unit, rounded to the nearest one.
pub fn to_minor(n: f64, digits: u32) -> Result<i64, String> {
    if !n.is_finite() {
        return Err(format!("a balance must be a number, got {n}"));
    }
    if n < 0.0 {
        return Err(format!("an amount of money can't be negative, got {n}"));
    }
    let minor = (n * 10f64.powi(digits as i32)).round();
    // The largest value that still is below 2^63.
    if minor >= 9_223_372_036_854_775_000.0 {
        return Err(format!("{n} is too much money"));
    }
    Ok(minor as i64)
}

pub fn from_minor(n: i64, digits: u32) -> f64 {
    n as f64 / 10f64.powi(digits as i32)
}

// ---------- the engine ----------

impl Engine {
    /// Set where balances are kept (from `config.yml`).
    pub fn set_economy_mode(&mut self, mode: EcoMode) {
        self.pvault = State {
            mode,
            ..State::default()
        };
    }

    pub fn economy_mode(&self) -> EcoMode {
        self.pvault.mode
    }

    fn pvault_ask(&mut self, message: &[u8], host: &mut dyn Host) -> Result<Reply, String> {
        let data = host.pvault_call(message)?;
        match reply(&data).ok_or("PVault sent a reply Carve can't read")? {
            Reply::Error(code, text, _) if code != 7 => Err(format!("PVault: {text}")),
            r => Ok(r),
        }
    }

    /// The currency's fraction digits when PVault keeps the balances, `None`
    /// when Carve does.
    fn pvault_digits(&mut self, host: &mut dyn Host) -> Result<Option<u32>, String> {
        let mode = self.pvault.mode;
        if mode == EcoMode::Carve {
            return Ok(None);
        }
        let now = host.now();
        if let Some((d, at)) = self.pvault.digits
            && now.saturating_sub(at) < CURRENCY_MS
        {
            return Ok(Some(d));
        }
        match self.pvault_ask(&request(16, &[]), host) {
            Ok(Reply::Currency(d)) => {
                self.pvault.found = true;
                self.pvault.digits = Some((d, now));
                Ok(Some(d))
            }
            Ok(_) => Err("PVault sent a reply Carve can't read".into()),
            Err(e) if mode == EcoMode::Auto && !self.pvault.found && e == NOT_LOADED => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The balance of a uuid, from whoever keeps the balances.
    pub(crate) fn balance_of(&mut self, uuid: &str, host: &mut dyn Host) -> Result<f64, String> {
        let Some(digits) = self.pvault_digits(host)? else {
            return Ok(self.balances.get(uuid));
        };
        match self.pvault_ask(&account_request(17, uuid_bytes(uuid)?, None), host)? {
            Reply::Balance(n) => Ok(from_minor(n, digits)),
            _ => Err("PVault sent a reply Carve can't read".into()),
        }
    }

    /// `set`, `add`, `remove` or `reset` a balance.
    pub(crate) fn change_balance(
        &mut self,
        op: EcoOp,
        uuid: &str,
        n: f64,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let Some(digits) = self.pvault_digits(host)? else {
            let now = host.now();
            return self.balances.apply(op, uuid, n, now);
        };
        let (field, amount) = match op {
            EcoOp::Add => (19, to_minor(n, digits)?),
            EcoOp::Remove => (20, to_minor(n, digits)?),
            EcoOp::Set => (22, to_minor(n, digits)?),
            EcoOp::Reset => (22, 0),
        };
        let message = account_request(field, uuid_bytes(uuid)?, Some(amount as u64));
        match self.pvault_ask(&message, host)? {
            Reply::Balance(_) => Ok(()),
            // Only insufficient funds comes back as a reply.
            Reply::Error(_, _, has) => Err(format!(
                "not enough money: the balance is {}, {} is needed",
                from_minor(has, digits),
                from_minor(amount, digits)
            )),
            Reply::Currency(_) => Err("PVault sent a reply Carve can't read".into()),
        }
    }
}

/// `player has [at least] 50 money`, `player doesn't have 50 money`.
pub fn parse_cond(toks: &[Tok], env: &Env) -> Option<Cond> {
    let [head @ .., last] = toks else { return None };
    if !last.is_lit("money") {
        return None;
    }
    let h = head.iter().position(|t| t.is_lit("has") || t.is_lit("have"))?;
    let (mut who, mut amount) = (&head[..h], &head[h + 1..]);
    let mut negate = false;
    if let [w @ .., a, b] = who
        && a.is_lit("does")
        && b.is_lit("not")
    {
        (who, negate) = (w, true);
    } else if let [w @ .., a] = who
        && a.is_lit("doesn't")
    {
        (who, negate) = (w, true);
    }
    if let [a, b, rest @ ..] = amount
        && a.is_lit("at")
        && b.is_lit("least")
    {
        amount = rest;
    }
    let who: Expr = parse_expr(who, env).ok()?;
    let amount = parse_expr(amount, env).ok()?;
    if who.ty(env) != Ty::Player || !Ty::Number.accepts(amount.ty(env)) {
        return None;
    }
    let balance = Expr::Prop(Prop::Balance, Box::new(who));
    let op = if negate { CmpOp::Lt } else { CmpOp::Ge };
    Some(Cond::Cmp(balance, op, amount))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_the_protobuf_of_the_proto_file() {
        // version {1: 1, 2: 1}, get_currency (16) empty.
        assert_eq!(request(16, &[]), [0x0a, 4, 8, 1, 16, 1, 0x82, 1, 0]);
        let dep = account_request(19, [7; 16], Some(300));
        let f = fields(&dep).unwrap();
        let body = fields(msg_of(&f, 19).unwrap()).unwrap();
        assert_eq!(int_of(&body, 2), 300);
        let account = fields(msg_of(&body, 1).unwrap()).unwrap();
        assert_eq!(msg_of(&account, 1).unwrap(), [7; 16]);
    }

    #[test]
    fn replies_that_are_cut_off_are_refused() {
        assert_eq!(reply(&[0x8a, 1, 99, 1]), None);
        assert_eq!(reply(&[]), None);
    }
}
