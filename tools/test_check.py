import io
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check  # noqa: E402

PCI = check.load("pci.json")
STATUS = check.load("status.json")["entries"]


def matched(dev):
    """bundle -> True/None for every personality that matches or may match."""
    out = {}
    for e in PCI["entries"]:
        r = check.match(dev, e["match"])
        if r is not False:
            out[e["bundle"]] = r if out.get(e["bundle"]) is not True else True
    return out


def one(text):
    devs = check.parse(text)
    assert len(devs) == 1, devs
    return devs[0]


IOREG = """\
+-o pci-bridge0@0  <class IOPCIDevice, id 0x10000068f, registered, matched, active, busy 0 (12995 ms), retain 12>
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
"""


class CheckTests(unittest.TestCase):
    def test_rtl8125_matched_by_mask(self):
        # 0x812410ec&0xfffcffff covers 8124..8127; class 0200 + prog-if known makes it decidable
        d = one("04:00.0 Ethernet controller [0200]: Realtek RTL8125 2.5GbE [10ec:8125] (rev 05)")
        d.cls = "020000"
        self.assertIs(matched(d).get("com.apple.driver.AppleEthernetRL"), True)
        d2 = one("04:00.0 Ethernet controller [0200]: Realtek RTL8126 [10ec:8126]")
        d2.cls = "020000"
        self.assertIs(matched(d2).get("com.apple.driver.AppleEthernetRL"), True)
        d3 = one("04:00.0 Ethernet controller [0200]: Realtek RTL8128 [10ec:8128]")
        d3.cls = "020000"
        self.assertNotIn("com.apple.driver.AppleEthernetRL", matched(d3))

    def test_rtl8125_class_undecided_without_progif(self):
        d = one("04:00.0 Ethernet controller [0200]: Realtek RTL8125 [10ec:8125]")
        self.assertIsNone(matched(d).get("com.apple.driver.AppleEthernetRL"))

    def test_rtl8111_unmatched(self):
        d = one("03:00.0 Ethernet controller [0200]: Realtek RTL8111/8168 [10ec:8168] (rev 15)")
        self.assertNotIn("com.apple.driver.AppleEthernetRL", matched(d))
        d.cls = "020000"
        specific = [b for b, r in matched(d).items() if b != "com.apple.driver.AppleUIO"]
        self.assertEqual(specific, [])

    def test_xhci_class_match(self):
        d = one("09:00.3 USB controller [0c03]: AMD Matisse USB 3.0 Host Controller [1022:149c]")
        self.assertIsNone(matched(d).get("com.apple.driver.usb.AppleUSBXHCIPCI"))  # prog-if unknown
        d = one("09:00.3 USB controller [0c03]: AMD Matisse USB 3.0 Host Controller [1022:149c] (prog-if 30 [XHCI])")
        self.assertEqual(d.cls, "0c0330")
        self.assertIs(matched(d).get("com.apple.driver.usb.AppleUSBXHCIPCI"), True)
        d = one("00:1d.0 USB controller [0c03]: Foo EHCI [8086:1234] (prog-if 20 [EHCI])")
        self.assertNotIn("com.apple.driver.usb.AppleUSBXHCIPCI", matched(d))

    def test_windows_hardware_id(self):
        d = one(r"PCI\VEN_10EC&DEV_8168&SUBSYS_86771043&REV_15")
        self.assertEqual((d.vendor, d.device), (0x10EC, 0x8168))
        self.assertEqual(d.subsys, 0x86771043)
        d = one(r"PCI\VEN_8086&DEV_A36D&CC_0C0330")
        self.assertEqual(d.cls, "0c0330")
        self.assertIs(matched(d).get("com.apple.driver.usb.AppleUSBXHCIPCI"), True)

    def test_plain_id(self):
        d = one("15ad:07b0")
        self.assertEqual((d.vendor, d.device), (0x15AD, 0x07B0))
        d.cls = "020000"
        self.assertIs(matched(d).get("com.apple.driver.AppleVmxnet3Ethernet"), True)
        d = one("1b36:0010 class=010802")
        self.assertIs(matched(d).get("com.apple.iokit.IONVMeFamily"), True)

    def test_lspci_nnv_subsystem(self):
        d = check.parse("00:1f.2 SATA controller [0106]: Intel [8086:a102] (prog-if 01 [AHCI 1.0])\n"
                        "\tSubsystem: ASUSTeK [1043:8694]\n")[0]
        self.assertEqual(d.cls, "010601")
        self.assertEqual(d.subsys, 0x86941043)

    def test_report_runs(self):
        devs = check.parse("10ec:8168\n")
        buf = io.StringIO()
        check.report(devs, PCI, STATUS, buf)
        self.assertIn("no Apple driver", buf.getvalue())

    def test_thirdparty_driver_listed(self):
        third = check.load("thirdparty.json")["drivers"]
        buf = io.StringIO()
        check.report(check.parse("10ec:8168\n8086:15f3\n"), PCI, STATUS, buf, third)
        out = buf.getvalue()
        self.assertIn("third-party: RealtekRTL8111", out)
        self.assertIn("M27_NET=1", out)
        self.assertIn("third-party: AppleIGC", out)
        self.assertIn("experimental build only", out)

    def test_ioreg_parse(self):
        devs = check.parse(IOREG)
        self.assertEqual([(d.vendor, d.device) for d in devs],
                         [(0x8086, 0x29C0), (0x8086, 0x10C9), (0x10EC, 0x8168), (0x8086, 0xA170), (0x1B36, 0x000D)])
        igb, rtl, audio, xhc = devs[1:]
        self.assertEqual((igb.cls, igb.rev, igb.subsys), ("020000", 1, 0x11001AF4))
        self.assertEqual((rtl.cls, rtl.rev, rtl.subsys), ("020000", 0x15, None))
        self.assertEqual(audio.cls, "040300")
        self.assertEqual((devs[0].cls, xhc.cls), ("060400", "0c0330"))
        self.assertEqual([d.attached for d in devs[1:]], ["AppleIGB", "RealtekRTL8111", "none", "XHC"])
        self.assertEqual(devs[0].attached, "ApplePCIEHostBridge")

    def test_ioreg_report(self):
        buf = io.StringIO()
        check.report(check.parse(IOREG), PCI, STATUS, buf)
        out = buf.getvalue()
        self.assertIn("attached: AppleIGB", out)
        self.assertIn("attached: none", out)

    def test_lspci_report_has_no_attached(self):
        buf = io.StringIO()
        check.report(check.parse("10ec:8168\n"), PCI, STATUS, buf)
        self.assertNotIn("attached", buf.getvalue())

    def test_malformed_terms_are_skipped(self):
        self.assertEqual(check.terms("zz 0x10ec&0xfffc"), [(0x10EC, 0xFFFC)])


if __name__ == "__main__":
    unittest.main()
