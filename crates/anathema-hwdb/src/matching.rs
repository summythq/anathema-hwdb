//! IOKit-style PCI personality matching, same semantics as the old tools/check.py.
//!
//! Assumptions (see README): every key present on a personality has to pass; `IOPCIMatch` passes if any term matches
//! the primary or the subsystem id; a missing mask means 0xffffffff for ids and 0xffffff00 for class codes.

use std::collections::BTreeMap;

pub const ID_MASK: u64 = 0xFFFF_FFFF;
pub const CLASS_MASK: u64 = 0xFFFF_FF00;

/// One PCI device as far as the input told us.
#[derive(Debug, Clone, Default)]
pub struct Device {
    pub label: String,
    pub vendor: u32,
    pub device: u32,
    /// known class hex digits: empty, 4 (class and subclass) or 6 (plus prog-if)
    pub cls: String,
    /// subsystem id as `device << 16 | vendor`
    pub subsys: Option<u32>,
    /// ioreg only
    pub rev: Option<u32>,
    /// ioreg only: the driver that attached ("none" if nothing did)
    pub attached: Option<String>,
}

impl Device {
    pub fn primary(&self) -> u64 {
        ((self.device as u64) << 16) | self.vendor as u64
    }

    pub fn key(&self) -> String {
        format!("{:04x}:{:04x}", self.vendor, self.device)
    }
}

fn parse_hex(s: &str) -> Option<u64> {
    let t = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    if t.is_empty() {
        return None;
    }
    u64::from_str_radix(t, 16).ok()
}

/// `0xDDDDVVVV[&0xMASK] ...` -> [(value, mask)]; malformed terms are skipped.
pub fn terms(s: &str) -> Vec<(u64, Option<u64>)> {
    let mut out = Vec::new();
    for t in s.split_whitespace() {
        let (v, m) = match t.split_once('&') {
            Some((v, m)) => (v, Some(m)),
            None => (t, None),
        };
        let Some(v) = parse_hex(v) else { continue };
        let m = match m {
            Some(m) => match parse_hex(m) {
                Some(m) => Some(m),
                None => continue,
            },
            None => None,
        };
        out.push((v, m));
    }
    out
}

/// (known value, known mask) of the 0xCCSSPP00 class code of this device.
pub fn class_value(dev: &Device) -> (u64, u64) {
    let c = &dev.cls;
    if c.len() >= 6 {
        (u64::from_str_radix(&c[..6], 16).unwrap_or(0) << 8, 0xFFFF_FF00)
    } else if c.len() >= 4 {
        (u64::from_str_radix(&c[..4], 16).unwrap_or(0) << 16, 0xFFFF_0000)
    } else {
        (0, 0)
    }
}

pub fn eval_ids(tl: &[(u64, Option<u64>)], ident: u64) -> bool {
    tl.iter().any(|&(v, m)| {
        let m = m.unwrap_or(ID_MASK);
        (ident & m) == (v & m)
    })
}

/// true / false / None (undecidable with the ids we have).
pub fn matches(dev: &Device, mt: &BTreeMap<String, String>) -> Option<bool> {
    let mut results: Vec<Option<bool>> = Vec::new();
    if let Some(s) = mt.get("IOPCIMatch") {
        let tl = terms(s);
        let hit = eval_ids(&tl, dev.primary()) || dev.subsys.is_some_and(|s| eval_ids(&tl, s as u64));
        results.push(Some(hit));
    }
    if let Some(s) = mt.get("IOPCIPrimaryMatch") {
        results.push(Some(eval_ids(&terms(s), dev.primary())));
    }
    if let Some(s) = mt.get("IOPCISecondaryMatch") {
        let tl = terms(s);
        results.push(dev.subsys.map(|s| eval_ids(&tl, s as u64)));
    }
    if let Some(s) = mt.get("IOPCIClassMatch") {
        let tl = terms(s);
        let (val, known) = class_value(dev);
        let mut r: Option<bool> = Some(false);
        for (v, m) in tl {
            let m = m.unwrap_or(CLASS_MASK);
            if (val & m & known) != (v & m & known) {
                continue;
            }
            r = if (m & !known & 0xFFFF_FF00) == 0 {
                Some(true)
            } else if r == Some(true) {
                Some(true)
            } else {
                None
            };
            if r == Some(true) {
                break;
            }
        }
        results.push(r);
    }
    if results.is_empty() || results.iter().any(|r| *r == Some(false)) {
        return Some(false);
    }
    if results.iter().any(|r| r.is_none()) {
        None
    } else {
        Some(true)
    }
}

/// Nothing pins a device id: class only, or class plus a vendor-only mask.
pub fn is_generic(mt: &BTreeMap<String, String>) -> bool {
    for k in ["IOPCIMatch", "IOPCIPrimaryMatch"] {
        if let Some(s) = mt.get(k) {
            for (_, m) in terms(s) {
                if m.is_none_or(|m| m & 0xFFFF_0000 != 0) {
                    return false;
                }
            }
        }
    }
    true
}
