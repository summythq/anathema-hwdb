//! The data files as types. Field order is alphabetical on purpose: serde writes struct fields in declaration order,
//! and the generated JSON is sorted by key so a diff shows only real changes.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Where a kext sits relative to Anathema's kernel collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InKc {
    /// in the default kernel collection
    #[serde(rename = "default")]
    Default,
    /// only with the network opt-in (M27_NET=1)
    #[serde(rename = "net-optin")]
    NetOptin,
    /// the kext exists in the KDK but is not in the collection
    #[serde(rename = "no")]
    No,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PciEntry {
    pub bundle: String,
    /// ids matched exactly (no mask or a full mask), as `vvvv:dddd`
    pub ids: Vec<String>,
    pub in_kc: InKc,
    pub ioclass: Option<String>,
    pub kdk: Vec<String>,
    #[serde(rename = "match")]
    pub matcher: BTreeMap<String, String>,
    /// true for the kexts Anathema ships itself (read from this repo's own Info.plists, not a KDK)
    #[serde(default, skip_serializing_if = "is_false")]
    pub own: bool,
    pub personality: String,
    pub provider: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default)]
    pub kdks: Vec<String>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PciFile {
    pub entries: Vec<PciEntry>,
    pub meta: Meta,
    pub vendors: BTreeMap<String, String>,
}

/// A USB personality: bundle, personality, ioclass, provider, kdk, in_kc plus whatever id keys it carries
/// (idVendor, idProduct, idProductArray, bDeviceClass, ...). Kept as a JSON object so no key is lost.
pub type UsbEntry = serde_json::Map<String, serde_json::Value>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbFile {
    pub entries: Vec<UsbEntry>,
    pub meta: Meta,
}

/// A hand-curated test result. `result` is the real-hardware outcome and is what compat.json verdicts follow:
/// "works" -> supported, "partial" -> partial, "fails" -> unsupported. Absent means nobody tried on hardware.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Status {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bundles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub general: bool,
    pub hardware: Option<String>,
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    pub in_kc: Option<String>,
    pub notes: Option<String>,
    pub qemu: Option<String>,
    pub result: Option<String>,
    pub source: Option<String>,
    pub title: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StatusFile {
    pub entries: Vec<Status>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Third {
    pub author: String,
    pub bundle: String,
    /// true when the kext's plist does not list the ids (it matches broadly and probe() filters), so `ids` is kept by hand
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed_ids: bool,
    pub ids: Vec<String>,
    pub license: String,
    pub name: String,
    pub source: String,
    pub status: String,
    /// "net-optin" (on a stick built with the network opt-in) or "experimental" (experimental build only)
    pub stick: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThirdFile {
    pub drivers: Vec<Third>,
    #[serde(default)]
    pub meta: serde_json::Value,
}

/// Everything the checker and the verdict builder read.
#[derive(Debug, Clone)]
pub struct Db {
    pub pci: PciFile,
    pub usb: UsbFile,
    pub status: Vec<Status>,
    pub third: Vec<Third>,
    pub cpu: Vec<CpuRule>,
}

/// A CPU rule from data/cpu.json: family/model as printed by `cpuid`-style tools (decimal or 0x hex in the file).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuRule {
    pub family: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<u32>,
    pub name: String,
    pub note: String,
    /// technical detail (set when compat.json is built: the data file's own note moves here)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    pub vendor: String,
    pub verdict: Verdict,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CpuFile {
    pub rules: Vec<CpuRule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// verified working on real hardware
    Supported,
    /// works with caveats (opt-in, partly working, class match only)
    Partial,
    /// a driver is in the collection but nothing is verified on hardware
    Untested,
    /// nothing in the collection drives it
    Unsupported,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Supported => "supported",
            Verdict::Partial => "partial",
            Verdict::Untested => "untested",
            Verdict::Unsupported => "unsupported",
        }
    }
}

const PCI_JSON: &str = include_str!("../../../data/pci.json");
const USB_JSON: &str = include_str!("../../../data/usb.json");
const STATUS_JSON: &str = include_str!("../../../data/status.json");
const THIRD_JSON: &str = include_str!("../../../data/thirdparty.json");
const CPU_JSON: &str = include_str!("../../../data/cpu.json");

impl Db {
    /// The data files compiled into this crate (the checkout the crate was built from).
    pub fn embedded() -> Db {
        Db::from_json(PCI_JSON, USB_JSON, STATUS_JSON, THIRD_JSON, CPU_JSON).expect("embedded hwdb data is valid")
    }

    pub fn from_json(pci: &str, usb: &str, status: &str, third: &str, cpu: &str) -> Result<Db, serde_json::Error> {
        Ok(Db {
            pci: serde_json::from_str(pci)?,
            usb: serde_json::from_str(usb)?,
            status: serde_json::from_str::<StatusFile>(status)?.entries,
            third: serde_json::from_str::<ThirdFile>(third)?.drivers,
            cpu: serde_json::from_str::<CpuFile>(cpu)?.rules,
        })
    }
}

/// Pretty JSON with one-space indent and a trailing newline, like the Python generator wrote.
pub fn to_json<T: Serialize>(v: &T) -> String {
    let mut buf = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
    v.serialize(&mut ser).expect("serialize");
    let mut s = String::from_utf8(buf).expect("utf8");
    s.push('\n');
    s
}
