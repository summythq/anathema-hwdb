//! compat.json: a compact per-device verdict that installers fetch, plus the lookup for a list of detected parts
//! and a prefilled-issue URL for "add my hardware".
//!
//! Verdicts never claim more than the data supports. `supported` needs a hand-entered `result: "works"` in
//! status.json (real hardware); a kext that merely matches and sits in the kernel collection is `untested`.

use crate::matching::{is_generic, terms};
use crate::model::{CpuRule, Db, InKc, Status, Verdict};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// raw.githubusercontent URL installers fetch compat.json from.
pub const COMPAT_URL: &str = "https://raw.githubusercontent.com/summythq/anathema-hwdb/main/data/compat.json";
pub const REPO_URL: &str = "https://github.com/summythq/anathema-hwdb";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    /// the kext (bundle id) that would drive it, if any
    pub kext: Option<String>,
    /// what it means for a person, in plain words
    pub note: String,
    /// the technical story (kexts, qemu, ids), shown under Details
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    pub v: Verdict,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ClassRule {
    /// 2, 4 or 6 hex digits of the PCI class code (class, subclass, prog-if)
    pub class: String,
    pub kext: Option<String>,
    pub note: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    pub v: Verdict,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatMeta {
    pub kdk: String,
    pub note: String,
    pub schema: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Compat {
    /// generic PCI class matches, longest class first
    pub classes: Vec<ClassRule>,
    pub cpu: Vec<CpuRule>,
    pub meta: CompatMeta,
    /// `vvvv:dddd` -> verdict. Ids with no entry are `unsupported`.
    pub pci: BTreeMap<String, Entry>,
    /// `vvvv:pppp` -> verdict
    pub usb: BTreeMap<String, Entry>,
}

fn rank(v: Verdict) -> u8 {
    match v {
        Verdict::Supported => 3,
        Verdict::Partial => 2,
        Verdict::Untested => 1,
        Verdict::Unsupported => 0,
    }
}

fn from_result(r: &str) -> Option<Verdict> {
    match r {
        "works" => Some(Verdict::Supported),
        "partial" => Some(Verdict::Partial),
        "fails" => Some(Verdict::Unsupported),
        _ => None,
    }
}

fn status_note(s: &Status) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (label, v) in [("qemu", &s.qemu), ("hardware", &s.hardware), ("notes", &s.notes)] {
        if let Some(v) = v.as_deref().filter(|v| !v.is_empty()) {
            parts.push(format!("{label}: {v}"));
        }
    }
    parts.join("; ")
}

/// The sentence a person reads for a verdict. Technical text never goes here: it is the entry's `detail`.
pub fn plain(v: Verdict, kext: Option<&str>, technical: &str) -> String {
    let k = kext.unwrap_or("");
    let s = match (v, k) {
        (Verdict::Partial, k) if k.ends_with(".fb") => "Shows the desktop, but there is no graphics acceleration yet",
        (_, k) if k.ends_with(".hda") => "No sound on real hardware yet",
        (Verdict::Partial, k) if k.contains("XHCI") => "Keyboard and mouse worked on a PC like yours. Some USB ports may not work",
        (Verdict::Supported, k) if k.contains("XHCI") => "USB works",
        (Verdict::Partial, k) if k.contains("AHCI") => "Works on at least one PC like yours, not widely tested",
        (Verdict::Untested, _) if technical.contains("third-party") => "A driver exists but is switched off in this release",
        (Verdict::Unsupported, _) if technical.contains("third-party") => "Not available in this release yet",
        (Verdict::Supported, _) => "Works",
        (Verdict::Partial, _) => "Works, with some limits",
        (Verdict::Untested, _) => "Not tested on real hardware yet",
        (Verdict::Unsupported, _) => "Not supported yet",
    };
    s.to_string()
}

fn plain_cpu(r: &CpuRule) -> String {
    match r.verdict {
        Verdict::Supported if r.detail.contains("Single cpu") => "Your processor is supported. It runs on one core for now".into(),
        Verdict::Supported => "Your processor is supported".into(),
        Verdict::Partial => "Your processor mostly works".into(),
        Verdict::Untested if norm_vendor(&r.vendor) == "amd" => "Should work, but no AMD PC has been tested yet".into(),
        Verdict::Untested => "Not tested yet".into(),
        Verdict::Unsupported => "Your processor is too old for macOS 27".into(),
    }
}

fn kc_note(k: InKc) -> &'static str {
    match k {
        InKc::Default => "kext is in the default kernel collection; untested on hardware",
        InKc::NetOptin => "kext is only in the network opt-in collection (M27_NET=1); untested on hardware",
        InKc::No => "",
    }
}

fn better(map: &mut BTreeMap<String, Entry>, key: String, e: Entry) {
    match map.get(&key) {
        Some(old) if rank(old.v) >= rank(e.v) => {}
        _ => {
            map.insert(key, e);
        }
    }
}

/// The class digits a class-match term pins: value 0xCCSSPP00 with a mask of 0xffffff00 (6 digits), 0xffff0000 (4) or
/// 0xff000000 (2). Anything looser is not worth a rule.
fn class_digits(v: u64, m: Option<u64>) -> Option<String> {
    let m = m.unwrap_or(0xFFFF_FF00);
    let n = match m & 0xFFFF_FF00 {
        0xFFFF_FF00 => 6,
        0xFFFF_0000 => 4,
        0xFF00_0000 => 2,
        _ => return None,
    };
    Some(format!("{:06x}", (v >> 8) & 0xFF_FFFF)[..n].to_string())
}

pub fn build(db: &Db) -> Compat {
    let mut pci: BTreeMap<String, Entry> = BTreeMap::new();
    let mut classes: BTreeMap<String, ClassRule> = BTreeMap::new();
    let statuses = &db.status;

    for e in &db.pci.entries {
        if e.in_kc == InKc::No {
            continue;
        }
        let result = statuses.iter().find(|s| s.result.is_some() && e.ids.iter().any(|i| s.ids.contains(i))).and_then(|s| from_result(s.result.as_deref().unwrap()).map(|v| (v, status_note(s))));
        let base = |note: &str| -> (Verdict, String) { result.clone().unwrap_or((Verdict::Untested, note.to_string())) };
        if !e.ids.is_empty() && !is_generic(&e.matcher) {
            let (v, note) = base(kc_note(e.in_kc));
            for id in &e.ids {
                better(&mut pci, id.clone(), Entry { kext: Some(e.bundle.clone()), note: plain(v, Some(&e.bundle), &note), detail: note.clone(), v });
            }
        }
        if let Some(s) = e.matcher.get("IOPCIClassMatch") {
            if e.matcher.len() == 1 || is_generic(&e.matcher) {
                for (v, m) in terms(s) {
                    let Some(class) = class_digits(v, m) else { continue };
                    let st = statuses.iter().find(|s| !s.classes.is_empty() && s.bundles.iter().any(|b| *b == e.bundle) && s.classes.iter().any(|c| c.starts_with(&class) || class.starts_with(c.as_str())));
                    let (verdict, note) = match st {
                        // one machine proves one machine: a class-wide rule never claims more than `partial`
                        Some(st) => match st.result.as_deref().and_then(from_result) {
                            Some(Verdict::Supported) => (Verdict::Partial, format!("verified on one machine only; {}", status_note(st))),
                            Some(v) => (v, status_note(st)),
                            None => (Verdict::Untested, status_note(st)),
                        },
                        None => (Verdict::Untested, format!("generic class match; {}", kc_note(e.in_kc))),
                    };
                    let key = format!("{}|{}", class, e.bundle);
                    classes.entry(key).or_insert(ClassRule { class, kext: Some(e.bundle.clone()), note: plain(verdict, Some(&e.bundle), &note), detail: note, v: verdict });
                }
            }
        }
    }

    // third-party drivers Anathema can build: only the ones on the network opt-in stick count as "in the collection"
    for t in &db.third {
        for id in &t.ids {
            let (v, note) = if t.stick == "net-optin" {
                (Verdict::Untested, format!("third-party {} ({}) on the network opt-in stick; {}", t.name, t.license, t.status))
            } else {
                (Verdict::Unsupported, format!("third-party {} builds, but only in the experimental build, not on any stick; {}", t.name, t.status))
            };
            better(&mut pci, id.clone(), Entry { kext: Some(t.bundle.clone()), note: plain(v, Some(&t.bundle), &note), detail: note, v });
        }
    }
    // hand-entered results on ids that no kext claims (virtual devices that a driver outside the KDK serves, known failures)
    for s in statuses {
        if let Some(v) = s.result.as_deref().and_then(from_result) {
            for id in &s.ids {
                let tech = status_note(s);
                better(&mut pci, id.clone(), Entry { kext: s.bundles.first().cloned(), note: plain(v, s.bundles.first().map(|b| b.as_str()), &tech), detail: tech, v });
            }
        }
    }

    let mut usb: BTreeMap<String, Entry> = BTreeMap::new();
    for e in &db.usb.entries {
        let kc = match e.get("in_kc").and_then(|v| v.as_str()) {
            Some("default") => InKc::Default,
            Some("net-optin") => InKc::NetOptin,
            _ => continue,
        };
        let (Some(vid), bundle) = (e.get("idVendor").and_then(|v| v.as_u64()), e.get("bundle").and_then(|v| v.as_str())) else { continue };
        let mut pids: Vec<u64> = Vec::new();
        if let Some(p) = e.get("idProduct").and_then(|v| v.as_u64()) {
            pids.push(p);
        }
        if let Some(a) = e.get("idProductArray").and_then(|v| v.as_array()) {
            pids.extend(a.iter().filter_map(|x| x.as_u64()));
        }
        // idProductMask makes the product id a family, which a single key cannot say
        if e.contains_key("idProductMask") {
            continue;
        }
        for p in pids {
            better(&mut usb, format!("{:04x}:{:04x}", vid, p), Entry { kext: bundle.map(String::from), note: plain(Verdict::Untested, bundle, ""), detail: kc_note(kc).to_string(), v: Verdict::Untested });
        }
    }

    let mut classes: Vec<ClassRule> = classes.into_values().collect();
    classes.sort_by(|a, b| b.class.len().cmp(&a.class.len()).then(a.class.cmp(&b.class)).then(a.kext.cmp(&b.kext)));

    Compat {
        classes,
        cpu: db.cpu.iter().cloned().map(|mut r| { r.detail = std::mem::take(&mut r.note); r.note = plain_cpu(&r); r }).collect(),
        meta: CompatMeta {
            kdk: db.pci.meta.kdks.join(","),
            note: "verdicts: supported = verified on real hardware, partial = works with caveats, untested = a driver is in the kernel collection but nothing is verified, unsupported = nothing drives it. A kext matching does not mean it works.".into(),
            schema: 1,
        },
        pci,
        usb,
    }
}

/// A detected part, as an installer reads it from the machine.
#[derive(Debug, Clone, PartialEq)]
pub enum Detected {
    Pci { vendor: u16, device: u16, subsys: Option<u32>, class: Option<String>, name: Option<String> },
    Usb { vid: u16, pid: u16, name: Option<String> },
    Cpu { vendor: String, family: u32, model: u32, name: Option<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PartKind {
    Pci,
    Usb,
    Cpu,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartVerdict {
    pub id: String,
    pub kext: Option<String>,
    pub kind: PartKind,
    pub name: String,
    /// plain outcome for a person
    pub note: String,
    /// technical detail, for a Details disclosure and the hardware issue
    pub detail: String,
    pub verdict: Verdict,
}

fn best_class(it: Vec<&ClassRule>) -> Option<&ClassRule> {
    let len = it.iter().map(|r| r.class.len()).max()?;
    it.into_iter().filter(|r| r.class.len() == len).max_by_key(|r| (rank(r.v), !r.detail.starts_with("generic class match")))
}

fn norm_vendor(v: &str) -> &'static str {
    let l = v.to_ascii_lowercase();
    if l.contains("intel") {
        "intel"
    } else if l.contains("amd") || l.contains("authenticamd") {
        "amd"
    } else {
        "other"
    }
}

impl Compat {
    pub fn from_json(s: &str) -> Result<Compat, serde_json::Error> {
        serde_json::from_str(s)
    }

    /// The most specific class rule that fits; among equally specific ones a hand-written note beats a generic one.
    fn pci_class(&self, class: &str) -> Option<&ClassRule> {
        let class = class.to_ascii_lowercase();
        best_class(self.classes.iter().filter(|r| class.starts_with(&r.class)).collect()).or_else(|| {
            // we know only 2 or 4 digits and the rule needs more: it may apply
            best_class(self.classes.iter().filter(|r| !class.is_empty() && r.class.starts_with(&class)).collect())
        })
    }

    pub fn verdict(&self, d: &Detected) -> PartVerdict {
        match d {
            Detected::Pci { vendor, device, subsys, class, name } => {
                let id = format!("{:04x}:{:04x}", vendor, device);
                let full = subsys.map(|s| format!("{}:{:04x}:{:04x}", id, s & 0xFFFF, s >> 16));
                let name = name.clone().unwrap_or_default();
                let hit = full.as_ref().and_then(|k| self.pci.get(k)).or_else(|| self.pci.get(&id));
                if let Some(e) = hit {
                    return PartVerdict { id, kext: e.kext.clone(), kind: PartKind::Pci, name, note: e.note.clone(), detail: e.detail.clone(), verdict: e.v };
                }
                if let Some(r) = class.as_deref().and_then(|c| self.pci_class(c)) {
                    let partial = class.as_deref().is_some_and(|c| c.len() < r.class.len());
                    let detail = if partial { format!("{} (class code only partly known, may not apply)", r.detail) } else { r.detail.clone() };
                    return PartVerdict { id, kext: r.kext.clone(), kind: PartKind::Pci, name, note: r.note.clone(), detail, verdict: r.v };
                }
                PartVerdict { id, kext: None, kind: PartKind::Pci, name, note: "Not supported yet".into(), detail: "no kext in Anathema's kernel collection matches this device".into(), verdict: Verdict::Unsupported }
            }
            Detected::Usb { vid, pid, name } => {
                let id = format!("{:04x}:{:04x}", vid, pid);
                let name = name.clone().unwrap_or_default();
                match self.usb.get(&id) {
                    Some(e) => PartVerdict { id, kext: e.kext.clone(), kind: PartKind::Usb, name, note: e.note.clone(), detail: e.detail.clone(), verdict: e.v },
                    None => PartVerdict {
                        id,
                        kext: None,
                        kind: PartKind::Usb,
                        name,
                        note: "Basic USB devices such as keyboards, mice and sticks usually work".into(),
                        detail: "no vid:pid entry; the class drivers in the collection (HID, hub, mass storage) may still bind it".into(),
                        verdict: Verdict::Untested,
                    },
                }
            }
            Detected::Cpu { vendor, family, model, name } => {
                let id = format!("{}:{}:0x{:x}", norm_vendor(vendor), family, model);
                let name = name.clone().unwrap_or_default();
                let rule = self.cpu.iter().find(|r| norm_vendor(&r.vendor) == norm_vendor(vendor) && r.family == *family && (r.models.is_empty() || r.models.contains(model)));
                match rule {
                    Some(r) => PartVerdict { id, kext: None, kind: PartKind::Cpu, name: if name.is_empty() { r.name.clone() } else { name }, note: r.note.clone(), detail: r.detail.clone(), verdict: r.verdict },
                    None => PartVerdict { id, kext: None, kind: PartKind::Cpu, name, note: "Not tested yet".into(), detail: "this cpu family and model are not in the database".into(), verdict: Verdict::Untested },
                }
            }
        }
    }

    pub fn verdicts(&self, devs: &[Detected]) -> Vec<PartVerdict> {
        devs.iter().map(|d| self.verdict(d)).collect()
    }
}

/// What the "add my hardware" body can prefill besides the parts.
#[derive(Debug, Clone, Default)]
pub struct MachineInfo {
    pub machine: Option<String>,
    pub board: Option<String>,
}

/// Percent-encodes everything except RFC 3986 unreserved characters.
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

const MAX_BODY_PARTS: usize = 40;
const MAX_URL: usize = 7000;

/// A GitHub new-issue URL for the "Hardware report" template (.github/ISSUE_TEMPLATE/hardware-report.md) with the
/// machine, CPU and device-id fields filled from `parts`. The result, tests and logs stay for the person to write.
pub fn issue_url(repo: &str, machine: &MachineInfo, parts: &[PartVerdict]) -> String {
    let cpu = parts.iter().find(|p| p.kind == PartKind::Cpu).map(|p| if p.name.is_empty() { p.id.clone() } else { p.name.clone() });
    let focus = parts.iter().find(|p| p.kind != PartKind::Cpu && p.verdict != Verdict::Supported).or_else(|| parts.iter().find(|p| p.kind != PartKind::Cpu));
    let title = match focus {
        Some(p) => format!("[hw] {}{}: works / partial / fails", p.id, if p.name.is_empty() { String::new() } else { format!(" {}", p.name) }),
        None => "[hw] <vendor:device> <name>: works / partial / fails".to_string(),
    };
    let mut n = MAX_BODY_PARTS.min(parts.len());
    loop {
        let url = build_url(repo, &title, &body(machine, cpu.as_deref(), parts, n));
        if url.len() <= MAX_URL || n == 0 {
            return url;
        }
        n = n.saturating_sub(5);
    }
}

fn body(machine: &MachineInfo, cpu: Option<&str>, parts: &[PartVerdict], n: usize) -> String {
    let mut lines = String::new();
    for p in parts.iter().take(n) {
        let kind = match p.kind {
            PartKind::Pci => "pci",
            PartKind::Usb => "usb",
            PartKind::Cpu => "cpu",
        };
        lines.push_str(&format!("{} {}{}{}: hwdb says {}{}\n", kind, p.id, if p.name.is_empty() { "" } else { " " }, p.name, p.verdict.as_str(), p.kext.as_ref().map(|k| format!(" ({k})")).unwrap_or_default()));
    }
    if parts.len() > n {
        lines.push_str(&format!("(+{} more not listed)\n", parts.len() - n));
    }
    format!(
        "**Machine** (make and model, or \"custom build\"):\n{}\n\n**Board and BIOS/UEFI version**:\n{}\n\n**CPU**:\n{}\n\n**Device and ids** (output of `lspci -nn` / `lspci -nnv`, or the Windows Hardware Ids):\n\n```\n{}```\n\n**What you tested** (for example: detected, link up, DHCP, sustained transfer, sleep):\n\n**Result** (works / partly works / does not work / not tried), with the Anathema version or commit:\n\n**Logs** (boot log, `ioreg -l` excerpt, `kextstat`, serial output):\n\n```\n```\n",
        machine.machine.as_deref().unwrap_or(""),
        machine.board.as_deref().unwrap_or(""),
        cpu.unwrap_or(""),
        lines
    )
}

fn build_url(repo: &str, title: &str, body: &str) -> String {
    format!("{}/issues/new?template=hardware-report.md&labels=hardware-report&title={}&body={}", repo.trim_end_matches('/'), url_encode(title), url_encode(body))
}
