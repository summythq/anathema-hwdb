//! The text report `hwdb check` prints (same wording as the old tools/check.py).

use crate::matching::{is_generic, matches, Device};
use crate::model::{Db, InKc, PciEntry, Status};
use std::collections::BTreeMap;
use std::fmt::Write;

pub fn kc_text(k: InKc) -> &'static str {
    match k {
        InKc::Default => "in the default kernel collection",
        InKc::NetOptin => "only with the network opt-in (M27_NET=1)",
        InKc::No => "kext exists in the KDK but is NOT in anathema's kernel collection",
    }
}

/// Status entries that cover this device, with whether the coverage is certain.
pub fn status_hits<'a>(dev: &Device, statuses: &'a [Status]) -> Vec<(&'a Status, bool)> {
    let mut out = Vec::new();
    for s in statuses {
        if s.ids.iter().any(|i| *i == dev.key()) {
            out.push((s, true));
        } else if !s.classes.is_empty() && !dev.cls.is_empty() {
            for c in &s.classes {
                if c.starts_with(&dev.cls) || dev.cls.starts_with(c.as_str()) {
                    out.push((s, dev.cls.len() >= c.len()));
                    break;
                }
            }
        }
    }
    out
}

/// Every PCI personality that matches (true) or may match (undecidable) this device, first entry per bundle.
pub fn bundle_matches<'a>(dev: &Device, ents: &'a [PciEntry]) -> (BTreeMap<&'a str, &'a PciEntry>, BTreeMap<&'a str, &'a PciEntry>) {
    let mut yes: BTreeMap<&str, &PciEntry> = BTreeMap::new();
    let mut maybe: BTreeMap<&str, &PciEntry> = BTreeMap::new();
    for e in ents {
        match matches(dev, &e.matcher) {
            Some(true) => {
                yes.entry(e.bundle.as_str()).or_insert(e);
            }
            None => {
                maybe.entry(e.bundle.as_str()).or_insert(e);
            }
            Some(false) => {}
        }
    }
    (yes, maybe)
}

pub fn report(devs: &[Device], db: &Db) -> String {
    let mut out = String::new();
    let mut partial = false;
    for dev in devs {
        let vn = db.pci.vendors.get(&format!("{:04x}", dev.vendor)).cloned().unwrap_or_default();
        let head = dev.key();
        let name = dev.label.replace(&head, "");
        let name = name.trim();
        let _ = writeln!(
            out,
            "{}  {}{}{}",
            head,
            if name.is_empty() { "(no name)" } else { name },
            if vn.is_empty() { String::new() } else { format!("  [vendor: {vn}]") },
            if dev.cls.is_empty() { String::new() } else { format!("  class {}", dev.cls) }
        );
        if let Some(a) = &dev.attached {
            let _ = writeln!(out, "  attached: {a}");
        }
        let (yes, maybe) = bundle_matches(dev, &db.pci.entries);
        for (b, e) in &yes {
            let _ = writeln!(
                out,
                "  matched: {} ({}{}) -> {}",
                b,
                e.personality,
                if is_generic(&e.matcher) { ", class match only" } else { "" },
                kc_text(e.in_kc)
            );
        }
        let mut lines: Vec<(bool, String)> = Vec::new();
        let mut generic_maybe = 0;
        for (b, e) in &maybe {
            if yes.contains_key(b) {
                continue;
            }
            partial = true;
            let rest: BTreeMap<String, String> = e.matcher.iter().filter(|(k, _)| k.as_str() != "IOPCIClassMatch").map(|(k, v)| (k.clone(), v.clone())).collect();
            let why = if e.matcher.contains_key("IOPCIClassMatch") && !rest.is_empty() && matches(dev, &rest) == Some(true) {
                "ids match, only the class prog-if byte is unknown".to_string()
            } else {
                format!("needs the full class code{}", if e.matcher.contains_key("IOPCISecondaryMatch") { " or subsystem id" } else { "" })
            };
            lines.push((is_generic(&e.matcher), format!("  possible: {} ({}) -> {}; {}\n", b, e.personality, kc_text(e.in_kc), why)));
        }
        // when something already pins this device's ids, class-only guesses are noise: count them instead
        let pinned = yes.values().any(|e| !is_generic(&e.matcher)) || lines.iter().any(|(g, _)| !g);
        for (g, line) in &lines {
            if pinned && *g {
                generic_maybe += 1;
            } else {
                out.push_str(line);
            }
        }
        if generic_maybe > 0 {
            let _ = writeln!(out, "  ({} class-only match{} hidden: give the class code to check them)", generic_maybe, if generic_maybe == 1 { "" } else { "es" });
        }
        if yes.is_empty() && maybe.is_empty() {
            out.push_str("  no Apple kext in either KDK matches this device\n");
        }
        for t in &db.third {
            if t.ids.iter().any(|i| *i == head) {
                let wh = if t.stick == "net-optin" { "on the stick with the network opt-in (M27_NET=1)" } else { "experimental build only, not on any stick" };
                let _ = writeln!(out, "  third-party: {} ({}, {}) -> {}\n    status: {}\n    source: {}", t.name, t.license, t.author, wh, t.status, t.source);
            }
        }
        let specific: Vec<&&PciEntry> = yes.values().filter(|e| !is_generic(&e.matcher)).collect();
        if !specific.is_empty() {
            let best = if specific.iter().any(|e| e.in_kc == InKc::Default) {
                InKc::Default
            } else if specific.iter().any(|e| e.in_kc == InKc::NetOptin) {
                InKc::NetOptin
            } else {
                InKc::No
            };
            let _ = writeln!(out, "  verdict: a device-specific kext matches, {} (a match is not a working driver)", kc_text(best));
        } else if !yes.is_empty() {
            out.push_str("  verdict: only generic class matches, no device-specific Apple kext\n");
        }
        for (s, certain) in status_hits(dev, &db.status) {
            let _ = writeln!(out, "  status: {}{}", s.title, if certain { "" } else { " (class only partly known, may not apply)" });
            for (k, v) in [("qemu", &s.qemu), ("hardware", &s.hardware), ("notes", &s.notes)] {
                if let Some(v) = v.as_ref().filter(|v| !v.is_empty()) {
                    let _ = writeln!(out, "    {k}: {v}");
                }
            }
            let _ = writeln!(out, "    ({}, {})", s.date.as_deref().unwrap_or("?"), s.source.as_deref().unwrap_or("?"));
        }
        out.push('\n');
    }
    let general: Vec<&Status> = db.status.iter().filter(|s| s.general).collect();
    if !general.is_empty() {
        out.push_str("general notes\n");
        for s in general {
            let t = s.notes.as_deref().filter(|x| !x.is_empty()).or(s.hardware.as_deref()).unwrap_or("");
            let _ = writeln!(out, "  {}: {}", s.title, t);
        }
    }
    if partial {
        out.push_str("note: some class matches could not be decided. Use `lspci -nnv` (shows prog-if) or Windows ids with CC_xxxxxx.\n");
    }
    out.push_str("note: subsystem ids are only used when given (`lspci -nnv`, Windows SUBSYS_). Real hardware is mostly untested.\n");
    out
}
