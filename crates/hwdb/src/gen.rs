//! `hwdb gen`: rebuild data/ from the macOS 27.3 (26C5056a) Kernel Debug Kit plus our own kexts.
//!
//! Only 26C5056a is read. Nothing from a Tahoe (26.x) kit goes in. Only ids, names and bundle ids are stored.

use anathema_hwdb::model::{to_json, Db, InKc, Meta, PciEntry, PciFile, ThirdFile, UsbEntry, UsbFile};
use anathema_hwdb::{compat, Verdict};
use plist::Value as P;
use serde_json::Value as J;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

pub const KDK: &str = "26C5056a";
const KDK_REL: &str = "k_26C5056a/kdk_files/System/Library/Extensions";

// What core actually puts in the kernel collection: crates/anathema-core/src/kc.rs (claude/core-cli-b21eff).
// roots = tools/kc-roots.txt + EXTRA_ROOTS + the optional driver kexts that are present + IOAudioFamily when the HDA kext is.
const EXTRA_ROOTS: [&str; 6] = [
    "com.apple.iokit.IOSurface",
    "com.apple.iokit.IOAcceleratorFamily2",
    "com.apple.AppleGPUWrangler",
    "com.apple.AppleGraphicsDeviceControl",
    "net.summyt.anathema.accel",
    "net.summyt.anathema.acpi",
];
/// OPTIONAL_KEXTS in kc.rs
const OWN_ROOTS: [&str; 4] = ["net.summyt.anathema.usbmap", "net.summyt.anathema.gbe", "net.summyt.anathema.hda", "net.summyt.anathema.fb"];
const AUDIO_ROOT: &str = "com.apple.iokit.IOAudioFamily";
/// NET_ROOTS in kc.rs: the network opt-in
const NET_ROOTS: [&str; 3] = ["com.apple.iokit.IONetworkingFamily", "com.apple.driver.usb.cdc.ecm", "com.apple.driver.AppleVirtIO"];
const PCI_KEYS: [&str; 4] = ["IOPCIMatch", "IOPCIPrimaryMatch", "IOPCISecondaryMatch", "IOPCIClassMatch"];
const USB_KEYS: [&str; 8] = ["idVendor", "idProduct", "bcdDevice", "bDeviceClass", "bInterfaceClass", "bInterfaceSubClass", "bInterfaceProtocol", "idProductMask"];

const VENDORS: &[(&str, &str)] = &[
    ("1002", "AMD/ATI"), ("1022", "AMD"), ("10de", "NVIDIA"), ("10ec", "Realtek"), ("14e4", "Broadcom"), ("1b21", "ASMedia"),
    ("1b73", "Fresco Logic"), ("15ad", "VMware"), ("1af4", "Red Hat (virtio)"), ("1b36", "QEMU"), ("1d6a", "Aquantia"),
    ("144d", "Samsung"), ("15b7", "SanDisk/WD"), ("1987", "Phison"), ("126f", "Silicon Motion"), ("8086", "Intel"),
    ("1969", "Qualcomm Atheros"), ("168c", "Qualcomm Atheros"), ("10b5", "PLX/Broadcom"), ("1912", "Renesas"),
    ("1033", "NEC/Renesas"), ("1106", "VIA"), ("1b4b", "Marvell"), ("11ab", "Marvell"), ("1c5c", "SK hynix"),
    ("1e0f", "KIOXIA"), ("1cc1", "ADATA"), ("2646", "Kingston"), ("1344", "Micron"), ("c0a9", "Micron/Crucial"),
    ("1179", "Toshiba"), ("1e95", "Solid State Storage"), ("1d97", "YMTC"), ("10ee", "Xilinx"), ("1415", "Oxford/Asix"),
    ("1283", "ITE"), ("1b4c", "Kingston"), ("106b", "Apple"), ("14c3", "MediaTek"), ("10b7", "3Com"), ("1186", "D-Link"),
    ("1814", "Ralink"), ("11f6", "Compex"), ("1d1d", "CNEX Labs"), ("1bb1", "Seagate"), ("1b85", "OCZ"), ("15b3", "Mellanox"),
    ("19a2", "Emulex"), ("177d", "Cavium"), ("1077", "QLogic"), ("17cb", "Qualcomm"), ("1ae0", "Google"),
    ("1234", "QEMU/Bochs"), ("1b6f", "Etron"), ("1131", "Philips/NXP"), ("1c58", "HGST"), ("1bd4", "Inspur"),
    ("1dbe", "Memblaze"), ("1f40", "Netac"), ("1e49", "Yangtze Memory"), ("1cd2", "Maxio"), ("1e4b", "Maxio"),
    ("1e17", "Arch Memory"), ("10cf", "Fujitsu"),
];

pub struct Opts {
    pub kdk_root: Option<PathBuf>,
    pub ext: Option<PathBuf>,
    pub own: Option<PathBuf>,
    pub kc_roots: PathBuf,
    pub out: PathBuf,
}

type Dict = plist::Dictionary;

fn load_plist(p: &Path) -> Option<Dict> {
    match P::from_file(p).ok()? {
        P::Dictionary(d) => Some(d),
        _ => None,
    }
}

/// Every `*.kext` under `root` (nested plug-ins too) with its Info.plist, sorted by directory name like the Python walk.
fn find_bundles(root: &Path) -> Vec<Dict> {
    let mut out = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<Dict>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut names: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        names.sort_by_key(|e| e.file_name());
        for e in names {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            if p.extension().is_some_and(|x| x == "kext") {
                for ip in [p.join("Contents/Info.plist"), p.join("Info.plist")] {
                    if ip.exists() {
                        if let Some(info) = load_plist(&ip) {
                            if info.get("CFBundleIdentifier").and_then(|v| v.as_string()).is_some() {
                                out.push(info);
                            }
                        }
                        break;
                    }
                }
            }
            walk(&p, out);
        }
    }
    walk(root, &mut out);
    out
}

/// Our own kext sources: one directory per kext with an Info.plist directly inside (tools/m27/kext/*).
fn own_sources(dir: &Path) -> Vec<Dict> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut names: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    names.sort_by_key(|e| e.file_name());
    names.iter().filter_map(|e| load_plist(&e.path().join("Info.plist"))).collect()
}

fn personalities(info: &Dict) -> BTreeMap<String, Dict> {
    let mut out = BTreeMap::new();
    for key in ["IOKitPersonalities", "IOKitPersonalities_x86_64"] {
        if let Some(d) = info.get(key).and_then(|v| v.as_dictionary()) {
            for (n, p) in d {
                if let Some(pd) = p.as_dictionary() {
                    out.insert(n.clone(), pd.clone());
                }
            }
        }
    }
    out
}

fn libs_of(info: &Dict) -> Vec<String> {
    let l = info.get("OSBundleLibraries_x86_64").or_else(|| info.get("OSBundleLibraries"));
    l.and_then(|v| v.as_dictionary()).map(|d| d.keys().cloned().collect()).unwrap_or_default()
}

fn closure(roots: &[String], libs: &HashMap<String, Vec<String>>, pseudo: &BTreeSet<String>) -> BTreeSet<String> {
    fn want(b: &str, libs: &HashMap<String, Vec<String>>, seen: &mut BTreeSet<String>) {
        if seen.contains(b) || !libs.contains_key(b) {
            return;
        }
        seen.insert(b.to_string());
        for l in &libs[b] {
            want(l, libs, seen);
        }
    }
    let mut seen = BTreeSet::new();
    for r in roots {
        want(r, libs, &mut seen);
    }
    for b in pseudo {
        want(b, libs, &mut seen);
    }
    seen
}

/// Match keys can be a string or an array of strings.
fn norm(v: &P) -> String {
    match v {
        P::Array(a) => a.iter().map(norm).collect::<Vec<_>>().join(" "),
        P::String(s) => s.clone(),
        P::Integer(i) => i.as_unsigned().map(|u| u.to_string()).or_else(|| i.as_signed().map(|s| s.to_string())).unwrap_or_default(),
        P::Boolean(b) => if *b { "True".into() } else { "False".into() },
        _ => String::new(),
    }
}

fn to_json_value(v: &P) -> J {
    match v {
        P::Integer(i) => i.as_unsigned().map(J::from).or_else(|| i.as_signed().map(J::from)).unwrap_or(J::Null),
        P::String(s) => J::String(s.clone()),
        P::Boolean(b) => J::Bool(*b),
        P::Array(a) => J::Array(a.iter().map(to_json_value).collect()),
        P::Real(r) => serde_json::Number::from_f64(*r).map(J::Number).unwrap_or(J::Null),
        _ => J::Null,
    }
}

fn str_opt(d: &Dict, k: &str) -> Option<String> {
    d.get(k).and_then(|v| v.as_string()).map(String::from)
}

pub fn run(o: &Opts) -> Result<(), String> {
    let ext = match (&o.ext, &o.kdk_root) {
        (Some(e), _) => e.clone(),
        (None, Some(r)) => r.join(KDK_REL),
        _ => return Err("need --kdk-root DIR (containing k_26C5056a/...) or --ext DIR".into()),
    };
    if !ext.is_dir() {
        return Err(format!("no kext directory at {}", ext.display()));
    }
    let mut kc_roots: Vec<String> = std::fs::read_to_string(&o.kc_roots)
        .map_err(|e| format!("{}: {e}", o.kc_roots.display()))?
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .flat_map(|l| l.split_whitespace().map(String::from).collect::<Vec<_>>())
        .collect();
    kc_roots.extend(EXTRA_ROOTS.map(String::from));
    kc_roots.extend(OWN_ROOTS.map(String::from));
    kc_roots.push(AUDIO_ROOT.to_string());

    let mut bundles: Vec<(Dict, &'static str)> = find_bundles(&ext).into_iter().map(|d| (d, KDK)).collect();
    let apple_count = bundles.len();
    if let Some(own) = &o.own {
        for d in own_sources(own) {
            if str_opt(&d, "CFBundleIdentifier").is_some_and(|b| b.starts_with("net.summyt.anathema.")) {
                bundles.push((d, "anathema"));
            }
        }
    }
    eprintln!("{} Apple kexts from {KDK}, {} of our own", apple_count, bundles.len() - apple_count);

    let mut libs: HashMap<String, Vec<String>> = HashMap::new();
    let mut pseudo: BTreeSet<String> = BTreeSet::new();
    let mut pci: BTreeMap<String, (PciEntry, BTreeSet<String>)> = BTreeMap::new();
    let mut usb: BTreeMap<String, (UsbEntry, BTreeSet<String>)> = BTreeMap::new();
    for (info, src) in &bundles {
        let bid = str_opt(info, "CFBundleIdentifier").unwrap();
        let ls = libs.entry(bid.clone()).or_default();
        for l in libs_of(info) {
            if !ls.contains(&l) {
                ls.push(l);
            }
        }
        if info.get("OSKernelResource").and_then(|v| v.as_boolean()) == Some(true) {
            pseudo.insert(bid.clone());
        }
        for (name, p) in personalities(info) {
            let prov = str_opt(&p, "IOProviderClass");
            let mut matcher: BTreeMap<String, String> = PCI_KEYS.iter().filter_map(|k| p.get(k).map(|v| (k.to_string(), norm(v)))).collect();
            if matcher.is_empty() && prov.as_deref() == Some("IOPCIDevice") {
                // some PCI drivers (Aquantia, Broadcom 57xx) match on the IOPCIDevice name "pciVVVV,DDDD"
                let names: Vec<String> = match p.get("IONameMatch") {
                    Some(P::String(s)) => vec![s.clone()],
                    Some(P::Array(a)) => a.iter().filter_map(|x| x.as_string().map(String::from)).collect(),
                    _ => vec![],
                };
                let mut ids = Vec::new();
                for n in names {
                    if let Some(rest) = n.strip_prefix("pci") {
                        if let Some((v, d)) = rest.split_once(',') {
                            if let (Ok(v), Ok(d)) = (u32::from_str_radix(v, 16), u32::from_str_radix(d, 16)) {
                                ids.push(format!("0x{:04x}{:04x}", d, v));
                            }
                        }
                    }
                }
                if !ids.is_empty() {
                    matcher.insert("IOPCIPrimaryMatch".into(), ids.join(" "));
                }
            }
            if !matcher.is_empty() {
                let ent = PciEntry {
                    bundle: bid.clone(),
                    ids: vec![],
                    in_kc: InKc::No,
                    ioclass: str_opt(&p, "IOClass"),
                    kdk: vec![],
                    matcher,
                    own: *src == "anathema",
                    personality: name.clone(),
                    provider: prov.clone(),
                };
                let key = serde_json::to_string(&ent).unwrap();
                pci.entry(key).or_insert((ent, BTreeSet::new())).1.insert(src.to_string());
            }
            if p.contains_key("idVendor") || p.contains_key("idProduct") || p.contains_key("idProductArray") {
                let mut ent = UsbEntry::new();
                ent.insert("bundle".into(), J::String(bid.clone()));
                ent.insert("personality".into(), J::String(name.clone()));
                ent.insert("ioclass".into(), str_opt(&p, "IOClass").map(J::String).unwrap_or(J::Null));
                ent.insert("provider".into(), prov.clone().map(J::String).unwrap_or(J::Null));
                for k in USB_KEYS {
                    if let Some(v) = p.get(k) {
                        ent.insert(k.into(), to_json_value(v));
                    }
                }
                if let Some(P::Array(a)) = p.get("idProductArray") {
                    let mut v: Vec<i128> = a.iter().filter_map(|x| x.as_unsigned_integer().map(|u| u as i128).or_else(|| x.as_signed_integer().map(|s| s as i128))).collect();
                    v.sort();
                    ent.insert("idProductArray".into(), J::Array(v.into_iter().map(|x| J::from(x as i64)).collect()));
                }
                let key = serde_json::to_string(&ent).unwrap();
                usb.entry(key).or_insert((ent, BTreeSet::new())).1.insert(src.to_string());
            }
        }
    }

    let default = closure(&kc_roots, &libs, &pseudo);
    let net_roots: Vec<String> = NET_ROOTS.map(String::from).to_vec();
    let net: BTreeSet<String> = closure(&net_roots, &libs, &BTreeSet::new()).difference(&default).cloned().collect();
    let in_kc = |b: &str| if default.contains(b) { InKc::Default } else if net.contains(b) { InKc::NetOptin } else { InKc::No };
    for r in &kc_roots {
        if !libs.contains_key(r) {
            eprintln!("note: root {r} is not in the kit or our kexts, skipped");
        }
    }

    let mut pci_out: Vec<PciEntry> = Vec::new();
    for (mut ent, ks) in pci.into_values() {
        ent.kdk = ks.into_iter().collect();
        ent.in_kc = in_kc(&ent.bundle);
        let mut ids = BTreeSet::new();
        for k in ["IOPCIMatch", "IOPCIPrimaryMatch"] {
            if let Some(s) = ent.matcher.get(k) {
                for t in s.split_whitespace() {
                    let (v, m) = t.split_once('&').map(|(v, m)| (v, Some(m))).unwrap_or((t, None));
                    let Ok(vi) = u64::from_str_radix(v.trim_start_matches("0x"), 16) else { continue };
                    let full = match m {
                        None => true,
                        Some(m) => u64::from_str_radix(m.trim_start_matches("0x"), 16).map(|x| x == 0xFFFF_FFFF).unwrap_or(false),
                    };
                    if full {
                        ids.insert(format!("{:04x}:{:04x}", vi & 0xFFFF, (vi >> 16) & 0xFFFF));
                    }
                }
            }
        }
        ent.ids = ids.into_iter().collect();
        pci_out.push(ent);
    }
    pci_out.sort_by_key(|e| (e.bundle.clone(), e.personality.clone(), serde_json::to_string(&e.matcher).unwrap(), e.kdk.clone()));

    let mut usb_out: Vec<UsbEntry> = Vec::new();
    for (mut ent, ks) in usb.into_values() {
        ent.insert("kdk".into(), J::Array(ks.into_iter().map(J::String).collect()));
        let b = ent.get("bundle").and_then(|v| v.as_str()).unwrap_or("").to_string();
        ent.insert("in_kc".into(), serde_json::to_value(in_kc(&b)).unwrap());
        usb_out.push(ent);
    }
    usb_out.sort_by_key(|e| serde_json::to_string(e).unwrap());

    let meta = Meta {
        kdks: vec![KDK.to_string()],
        note: "ids, names and bundle ids only. Apple kexts come from the macOS 27.3 26C5056a KDK only; entries with kdk anathema are our own kexts. in_kc: default = in anathema's default kernel collection, net-optin = only with M27_NET=1, no = not included. A match does not mean it works.".into(),
    };
    let vendors: BTreeMap<String, String> = VENDORS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let pci_file = PciFile { entries: pci_out, meta: meta.clone(), vendors };
    let usb_file = UsbFile { entries: usb_out, meta };

    std::fs::create_dir_all(&o.out).map_err(|e| e.to_string())?;
    write(&o.out.join("pci.json"), &to_json(&pci_file))?;
    write(&o.out.join("usb.json"), &to_json(&usb_file))?;
    let mut csv = String::from("bundle,personality,ioclass,in_kc,kdk,ids,IOPCIMatch,IOPCIPrimaryMatch,IOPCISecondaryMatch,IOPCIClassMatch\n");
    for e in &pci_file.entries {
        let kc = serde_json::to_value(e.in_kc).unwrap();
        let mut row = vec![e.bundle.clone(), e.personality.clone(), e.ioclass.clone().unwrap_or_default(), kc.as_str().unwrap().to_string(), e.kdk.join(" "), e.ids.join(" ")];
        row.extend(PCI_KEYS.iter().map(|k| e.matcher.get(*k).cloned().unwrap_or_default()));
        csv.push_str(&row.iter().map(|c| csv_field(c)).collect::<Vec<_>>().join(","));
        csv.push('\n');
    }
    write(&o.out.join("pci.csv"), &csv)?;
    eprintln!("pci entries: {}  usb entries: {}  default bundles: {}  net-optin bundles: {}", pci_file.entries.len(), usb_file.entries.len(), default.len(), net.len());
    compat_only(&o.out)
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn write(p: &Path, s: &str) -> Result<(), String> {
    std::fs::write(p, s).map_err(|e| format!("{}: {e}", p.display()))
}

pub fn read_db(dir: &Path) -> Result<Db, String> {
    let r = |n: &str| std::fs::read_to_string(dir.join(n)).map_err(|e| format!("{}: {e}", dir.join(n).display()));
    Db::from_json(&r("pci.json")?, &r("usb.json")?, &r("status.json")?, &r("thirdparty.json")?, &r("cpu.json")?).map_err(|e| e.to_string())
}

/// Rebuilds data/compat.json from the other data files.
pub fn compat_only(dir: &Path) -> Result<(), String> {
    let db = read_db(dir)?;
    let c = compat::build(&db);
    let (mut counts, mut total) = (BTreeMap::new(), 0);
    for e in c.pci.values().chain(c.usb.values()) {
        *counts.entry(e.v.as_str()).or_insert(0) += 1;
        total += 1;
    }
    write(&dir.join("compat.json"), &to_json(&c))?;
    eprintln!("compat.json: {} pci ids, {} usb ids, {} class rules, {} cpu rules ({} verdicts: {:?})", c.pci.len(), c.usb.len(), c.classes.len(), c.cpu.len(), total, counts);
    let _ = Verdict::Supported;
    Ok(())
}

/// Refreshes the PCI ids of the third-party drivers in data/thirdparty.json from the Info.plists of the built kexts.
/// The facts that do not come from a plist (author, license, status, stick) stay as they are in the file.
pub fn thirdparty(dir: &Path, kext_dir: &Path) -> Result<(), String> {
    let path = dir.join("thirdparty.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut file: ThirdFile = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut seen = BTreeSet::new();
    let mut names: Vec<_> = std::fs::read_dir(kext_dir).map_err(|e| e.to_string())?.filter_map(|e| e.ok()).collect();
    names.sort_by_key(|e| e.file_name());
    for e in names {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "kext") {
            continue;
        }
        let ip = p.join("Contents/Info.plist");
        let Some(info) = load_plist(&ip) else { continue };
        let bid = str_opt(&info, "CFBundleIdentifier").ok_or("kext without a bundle id")?;
        let Some(d) = file.drivers.iter_mut().find(|d| d.bundle == bid) else {
            return Err(format!("unknown third-party kext {bid}: add it to data/thirdparty.json"));
        };
        seen.insert(bid);
        if d.fixed_ids {
            continue;
        }
        let mut ids = BTreeSet::new();
        if let Some(pd) = info.get("IOKitPersonalities").and_then(|v| v.as_dictionary()) {
            for (_, pv) in pd {
                let Some(pers) = pv.as_dictionary() else { continue };
                for k in ["IOPCIMatch", "IOPCIPrimaryMatch"] {
                    for tok in pers.get(k).map(norm).unwrap_or_default().split_whitespace() {
                        let t = tok.to_ascii_lowercase();
                        if t.len() == 10 && t.starts_with("0x") && t[2..].chars().all(|c| c.is_ascii_hexdigit()) {
                            ids.insert(format!("{}:{}", &t[6..], &t[2..6]));
                        }
                    }
                }
            }
        }
        d.ids = ids.into_iter().collect();
    }
    let missing: Vec<_> = file.drivers.iter().filter(|d| !seen.contains(&d.bundle)).map(|d| d.bundle.clone()).collect();
    if !missing.is_empty() {
        return Err(format!("kexts missing from {}: {} (build with NET3P_EXPERIMENTAL=1)", kext_dir.display(), missing.join(", ")));
    }
    write(&path, &to_json(&file))?;
    eprintln!("{} drivers, {} ids -> {}", file.drivers.len(), file.drivers.iter().map(|d| d.ids.len()).sum::<usize>(), path.display());
    Ok(())
}
