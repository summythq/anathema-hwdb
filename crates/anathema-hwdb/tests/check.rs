//! Port of tools/test_check.py plus tests for the verdicts and the issue URL.

use anathema_hwdb::matching::{matches, terms, Device};
use anathema_hwdb::parse::parse;
use anathema_hwdb::{compat, report, Db, Detected, InKc, MachineInfo, Verdict};
use std::collections::BTreeMap;

fn db() -> &'static Db {
    use std::sync::OnceLock;
    static D: OnceLock<Db> = OnceLock::new();
    D.get_or_init(Db::embedded)
}

/// bundle -> Some(true) / None for every personality that matches or may match.
fn matched(dev: &Device) -> BTreeMap<String, Option<bool>> {
    let mut out: BTreeMap<String, Option<bool>> = BTreeMap::new();
    for e in &db().pci.entries {
        let r = matches(dev, &e.matcher);
        if r != Some(false) {
            let prev = out.get(&e.bundle).copied();
            out.insert(e.bundle.clone(), if prev == Some(Some(true)) { Some(true) } else { r });
        }
    }
    out
}

fn one(text: &str) -> Device {
    let d = parse(text);
    assert_eq!(d.len(), 1, "{d:?}");
    d.into_iter().next().unwrap()
}

const IOREG: &str = r#"+-o pci-bridge0@0  <class IOPCIDevice, id 0x10000068f, registered, matched, active, busy 0 (12995 ms), retain 12>
  |   "class-code" = <00040600>
  |   "revision-id" = <01000000>
  |   "device-id" = <c0290000>
  |   "vendor-id" = <86800000>
  +-o IOPP  <class ApplePCIEHostBridge, id 0x10000069e, registered, matched, active, busy 0 (12983 ms), retain 17>
    +-o ethernet@1  <class IOPCIDevice, id 0x100000b47, registered, matched, active, busy 0 (12941 ms), retain 22>
    | |   "vendor-id" = <86800000>
    | |   "class-code" = <00000200>
    | |   "subsystem-vendor-id" = <f41a0000>
    | |   "subsystem-id" = <00110000>
    | |   "device-id" = <c9100000>
    | |   "revision-id" = <01000000>
    | +-o AppleIGB  <class AppleIGB, id 0x100000dd7, registered, matched, active, busy 0 (6144 ms), retain 22>
    |   |   "vendor-id" = "USI"
    |   +-o CCPipe  <class CCIOService, id 0x100000dd8, registered, matched, active, busy 0 (1 ms), retain 8>
    +-o ethernet@2  <class IOPCIDevice, id 0x100000b48, registered, matched, active, busy 0 (12941 ms), retain 22>
    | |   "vendor-id" = <ec100000>
    | |   "class-code" = <00000200>
    | |   "device-id" = <68810000>
    | |   "revision-id" = <15000000>
    | +-o RealtekRTL8111  <class RealtekRTL8111, id 0x100000dd9, registered, matched, active, busy 0 (6144 ms), retain 22>
    +-o audio@1f  <class IOPCIDevice, id 0x100000b49, registered, matched, active, busy 0 (12941 ms), retain 22>
    | |   "vendor-id" = <86800000>
    | |   "class-code" = <00030400>
    | |   "device-id" = <70a10000>
    +-o usb@3  <class IOPCIDevice, id 0x100000b4a, registered, matched, active, busy 0 (12941 ms), retain 22>
      |   "vendor-id" = <361b0000>
      |   "class-code" = <30030c00>
      |   "device-id" = <0d000000>
      +-o XHC  <class IOUserService, id 0x100000dda, registered, matched, active, busy 0 (6144 ms), retain 22>
"#;

#[test]
fn rtl8125_matched_by_mask() {
    // 0x812410ec&0xfffcffff covers 8124..8127; class 0200 + prog-if known makes it decidable
    let mut d = one("04:00.0 Ethernet controller [0200]: Realtek RTL8125 2.5GbE [10ec:8125] (rev 05)");
    d.cls = "020000".into();
    assert_eq!(matched(&d).get("com.apple.driver.AppleEthernetRL"), Some(&Some(true)));
    let mut d2 = one("04:00.0 Ethernet controller [0200]: Realtek RTL8126 [10ec:8126]");
    d2.cls = "020000".into();
    assert_eq!(matched(&d2).get("com.apple.driver.AppleEthernetRL"), Some(&Some(true)));
    let mut d3 = one("04:00.0 Ethernet controller [0200]: Realtek RTL8128 [10ec:8128]");
    d3.cls = "020000".into();
    assert!(!matched(&d3).contains_key("com.apple.driver.AppleEthernetRL"));
}

#[test]
fn rtl8125_class_undecided_without_progif() {
    let d = one("04:00.0 Ethernet controller [0200]: Realtek RTL8125 [10ec:8125]");
    assert_eq!(matched(&d).get("com.apple.driver.AppleEthernetRL"), Some(&None));
}

#[test]
fn rtl8111_unmatched() {
    let mut d = one("03:00.0 Ethernet controller [0200]: Realtek RTL8111/8168 [10ec:8168] (rev 15)");
    assert!(!matched(&d).contains_key("com.apple.driver.AppleEthernetRL"));
    d.cls = "020000".into();
    let specific: Vec<String> = matched(&d).into_keys().filter(|b| b != "com.apple.driver.AppleUIO").collect();
    assert!(specific.is_empty(), "{specific:?}");
}

#[test]
fn xhci_class_match() {
    let d = one("09:00.3 USB controller [0c03]: AMD Matisse USB 3.0 Host Controller [1022:149c]");
    assert_eq!(matched(&d).get("com.apple.driver.usb.AppleUSBXHCIPCI"), Some(&None)); // prog-if unknown
    let d = one("09:00.3 USB controller [0c03]: AMD Matisse USB 3.0 Host Controller [1022:149c] (prog-if 30 [XHCI])");
    assert_eq!(d.cls, "0c0330");
    assert_eq!(matched(&d).get("com.apple.driver.usb.AppleUSBXHCIPCI"), Some(&Some(true)));
    let d = one("00:1d.0 USB controller [0c03]: Foo EHCI [8086:1234] (prog-if 20 [EHCI])");
    assert!(!matched(&d).contains_key("com.apple.driver.usb.AppleUSBXHCIPCI"));
}

#[test]
fn windows_hardware_id() {
    let d = one(r"PCI\VEN_10EC&DEV_8168&SUBSYS_86771043&REV_15");
    assert_eq!((d.vendor, d.device), (0x10EC, 0x8168));
    assert_eq!(d.subsys, Some(0x86771043));
    let d = one(r"PCI\VEN_8086&DEV_A36D&CC_0C0330");
    assert_eq!(d.cls, "0c0330");
    assert_eq!(matched(&d).get("com.apple.driver.usb.AppleUSBXHCIPCI"), Some(&Some(true)));
}

#[test]
fn plain_id() {
    let d = one("15ad:07b0");
    assert_eq!((d.vendor, d.device), (0x15AD, 0x07B0));
    // the vmxnet3 kext only existed in the Tahoe KDK, so nothing in the 27.3 data may claim this id by name
    assert!(!matched(&d).contains_key("com.apple.driver.AppleVmxnet3Ethernet"));
    let d = one("1b36:0010 class=010802");
    assert_eq!(matched(&d).get("com.apple.iokit.IONVMeFamily"), Some(&Some(true)));
}

#[test]
fn lspci_nnv_subsystem() {
    let d = &parse("00:1f.2 SATA controller [0106]: Intel [8086:a102] (prog-if 01 [AHCI 1.0])\n\tSubsystem: ASUSTeK [1043:8694]\n")[0];
    assert_eq!(d.cls, "010601");
    assert_eq!(d.subsys, Some(0x86941043));
}

#[test]
fn report_runs() {
    let out = report::report(&parse("10ec:8168\n"), db());
    assert!(out.contains("no Apple driver"), "{out}");
}

#[test]
fn thirdparty_driver_listed() {
    let out = report::report(&parse("10ec:8168\n8086:15f3\n"), db());
    assert!(out.contains("third-party: RealtekRTL8111"));
    assert!(out.contains("M27_NET=1"));
    assert!(out.contains("third-party: AppleIGC"));
    assert!(out.contains("experimental build only"));
}

#[test]
fn ioreg_parse() {
    let devs = parse(IOREG);
    let ids: Vec<(u32, u32)> = devs.iter().map(|d| (d.vendor, d.device)).collect();
    assert_eq!(ids, vec![(0x8086, 0x29C0), (0x8086, 0x10C9), (0x10EC, 0x8168), (0x8086, 0xA170), (0x1B36, 0x000D)]);
    let (igb, rtl, audio, xhc) = (&devs[1], &devs[2], &devs[3], &devs[4]);
    assert_eq!((igb.cls.as_str(), igb.rev, igb.subsys), ("020000", Some(1), Some(0x11001AF4)));
    assert_eq!((rtl.cls.as_str(), rtl.rev, rtl.subsys), ("020000", Some(0x15), None));
    assert_eq!(audio.cls, "040300");
    assert_eq!((devs[0].cls.as_str(), xhc.cls.as_str()), ("060400", "0c0330"));
    let att: Vec<&str> = devs[1..].iter().map(|d| d.attached.as_deref().unwrap()).collect();
    assert_eq!(att, ["AppleIGB", "RealtekRTL8111", "none", "XHC"]);
    assert_eq!(devs[0].attached.as_deref(), Some("ApplePCIEHostBridge"));
}

#[test]
fn ioreg_report() {
    let out = report::report(&parse(IOREG), db());
    assert!(out.contains("attached: AppleIGB"));
    assert!(out.contains("attached: none"));
}

#[test]
fn lspci_report_has_no_attached() {
    assert!(!report::report(&parse("10ec:8168\n"), db()).contains("attached"));
}

#[test]
fn malformed_terms_are_skipped() {
    assert_eq!(terms("zz 0x10ec&0xfffc"), vec![(0x10EC, Some(0xFFFC))]);
}

#[test]
fn no_tahoe_in_the_data() {
    let d = db();
    assert_eq!(d.pci.meta.kdks, ["26C5056a"]);
    assert!(d.pci.entries.iter().all(|e| e.kdk.iter().all(|k| k == "26C5056a" || k == "anathema")));
    assert!(d.usb.entries.iter().all(|e| e["kdk"].as_array().unwrap().iter().all(|k| k == "26C5056a" || k == "anathema")));
}

#[test]
fn own_kexts_are_in_the_kernel_collection() {
    let d = db();
    for b in ["net.summyt.anathema.usbmap", "net.summyt.anathema.gbe", "net.summyt.anathema.hda", "net.summyt.anathema.fb", "net.summyt.anathema.accel"] {
        let e = d.pci.entries.iter().find(|e| e.bundle == b && e.own).unwrap_or_else(|| panic!("{b} missing"));
        assert_eq!(e.in_kc, InKc::Default, "{b}");
    }
}

// ---- compat.json verdicts

fn compat() -> compat::Compat {
    compat::build(db())
}

fn pci(v: u16, d: u16, class: Option<&str>) -> Detected {
    Detected::Pci { vendor: v, device: d, subsys: None, class: class.map(String::from), name: None }
}

#[test]
fn compat_matches_the_committed_file() {
    let committed = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/compat.json")).unwrap().replace("\r\n", "\n");
    let rebuilt = anathema_hwdb::model::to_json(&compat());
    assert!(committed == rebuilt, "data/compat.json is stale: run `hwdb compat`");
    assert!(compat::Compat::from_json(&committed).is_ok());
}

#[test]
fn verdicts_never_overclaim() {
    // a class-wide rule is never better than partial, however good one machine's result was
    let c = compat();
    assert!(c.classes.iter().all(|r| r.v != Verdict::Supported));
    // an exact id is only `supported` when a status entry lists that id with result "works"
    for (id, e) in &c.pci {
        if e.v == Verdict::Supported {
            assert!(db().status.iter().any(|s| s.result.as_deref() == Some("works") && s.ids.contains(id)), "{id}");
        }
    }
    assert!(c.usb.values().all(|e| e.v != Verdict::Supported));
}

#[test]
fn pci_lookup() {
    let c = compat();
    // Intel I219-V class part claimed by AnathemaGbE
    let v = c.verdict(&pci(0x8086, 0x15b8, Some("020000")));
    assert_eq!(v.verdict, Verdict::Untested);
    assert_eq!(v.kext.as_deref(), Some("net.summyt.anathema.gbe"));
    // virtio-net works in QEMU only with the network opt-in; vmxnet3 has no 27.3 driver
    assert_eq!(c.verdict(&pci(0x1af4, 0x1000, Some("020000"))).verdict, Verdict::Partial);
    assert_eq!(c.verdict(&pci(0x15ad, 0x07b0, Some("020000"))).verdict, Verdict::Unsupported);
    // RTL8168: only the third-party driver on the opt-in stick, nothing Apple
    let v = c.verdict(&pci(0x10ec, 0x8168, Some("020000")));
    assert_eq!(v.verdict, Verdict::Untested);
    assert!(v.detail.contains("RealtekRTL8111"), "{}", v.detail);
    assert!(v.note.contains("switched off"), "{}", v.note);
    // an experimental-only driver is not support
    assert_eq!(c.verdict(&pci(0x8086, 0x15f3, None)).verdict, Verdict::Unsupported);
    // unknown id, unknown class
    let v = c.verdict(&pci(0x1234, 0xabcd, None));
    assert_eq!(v.verdict, Verdict::Unsupported);
    assert!(v.kext.is_none());
}

#[test]
fn class_rules() {
    let c = compat();
    // an xHCI controller no id lists: the generic class match
    let v = c.verdict(&pci(0x1022, 0x149c, Some("0c0330")));
    assert_eq!(v.verdict, Verdict::Partial);
    assert!(v.note.contains("not widely tested") || v.note.contains("worked on a PC like yours"), "{}", v.note);
    assert!(v.detail.contains("one machine"), "{}", v.detail);
    assert_eq!(v.kext.as_deref(), Some("com.apple.driver.usb.AppleUSBXHCIPCI"));
    // a display class device gets the basic framebuffer, not a claim of acceleration
    let v = c.verdict(&pci(0x8086, 0x0412, Some("030000")));
    assert_eq!(v.kext.as_deref(), Some("net.summyt.anathema.fb"));
    assert!(v.note.contains("no graphics acceleration"), "{}", v.note);
    // class only partly known: still offered, but flagged
    let v = c.verdict(&pci(0x1022, 0x149c, Some("0c03")));
    assert!(v.detail.contains("partly known"), "{}", v.detail);
    // HD audio
    assert_eq!(c.verdict(&pci(0x8086, 0x8c20, Some("040300"))).kext.as_deref(), Some("net.summyt.anathema.hda"));
}

#[test]
fn cpu_and_usb() {
    let c = compat();
    let v = c.verdict(&Detected::Cpu { vendor: "GenuineIntel".into(), family: 6, model: 0x3c, name: None });
    assert_eq!(v.verdict, Verdict::Supported); // the Dell OptiPlex 9020 reached the desktop natively
    assert!(v.note.contains("processor is supported"));
    assert!(v.detail.contains("Haswell"));
    let v = c.verdict(&Detected::Cpu { vendor: "AuthenticAMD".into(), family: 25, model: 0x21, name: None });
    assert!(v.note.contains("AMD"));
    let v = c.verdict(&Detected::Cpu { vendor: "GenuineIntel".into(), family: 15, model: 1, name: None });
    assert!(v.detail.contains("not in the database"));
    let v = c.verdict(&Detected::Usb { vid: 0x1234, pid: 0x5678, name: None });
    assert_eq!(v.verdict, Verdict::Untested);
    assert!(v.detail.contains("class drivers"));
}

#[test]
fn issue_url_fills_the_template() {
    let c = compat();
    let parts = c.verdicts(&[
        Detected::Cpu { vendor: "GenuineIntel".into(), family: 6, model: 0x3c, name: Some("Intel Core i5-4590".into()) },
        pci(0x8086, 0x15b8, Some("020000")),
    ]);
    let url = compat::issue_url(compat::REPO_URL, &MachineInfo { machine: Some("Dell OptiPlex 9020".into()), board: None }, &parts);
    assert!(url.starts_with("https://github.com/summythq/anathema-hwdb/issues/new?template=hardware-report.md&labels=hardware-report&title=%5Bhw%5D%208086%3A15b8"), "{url}");
    assert!(url.contains("Dell%20OptiPlex%209020"));
    assert!(url.contains("Intel%20Core%20i5-4590"));
    assert!(url.contains("pci%208086%3A15b8"));
    assert!(!url.contains(' ') && !url.contains('\n'));
    assert_eq!(compat::url_encode("a b/c\n~"), "a%20b%2Fc%0A~");
}

#[test]
fn issue_url_stays_short() {
    let c = compat();
    let devs: Vec<Detected> = (0..400u16).map(|i| pci(0x8086, 0x1000 + i, None)).collect();
    let parts = c.verdicts(&devs);
    let url = compat::issue_url(compat::REPO_URL, &MachineInfo::default(), &parts);
    assert!(url.len() <= 7000, "{}", url.len());
}

#[test]
fn notes_are_plain_words() {
    let c = compat();
    let all = c.pci.values().map(|e| &e.note).chain(c.usb.values().map(|e| &e.note)).chain(c.classes.iter().map(|r| &r.note)).chain(c.cpu.iter().map(|r| &r.note));
    for n in all {
        for bad in ["qemu", "kext", "xHCI", "AHCI", "framebuffer", "0x", "com.apple", "net.summyt", "hub #"] {
            assert!(!n.to_ascii_lowercase().contains(&bad.to_ascii_lowercase()), "{bad} in note: {n}");
        }
    }
}
