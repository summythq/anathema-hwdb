#!/usr/bin/env python3
"""Check PCI hardware ids against the Anathema hardware database.

Reads `lspci -nn` / `lspci -nnv` output, Windows hardware ids
(PCI\\VEN_xxxx&DEV_xxxx...), macOS `ioreg -r -c IOPCIDevice -l -w0` output
(also reports which driver attached) or plain `vvvv:dddd` lists, from files or stdin.

  python3 tools/check.py devices.txt
  lspci -nnv | python3 tools/check.py

Stdlib only, Python 3.9+. "A kext matches" does not mean "works".
"""
import argparse
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "..", "data")

# IOKit matching assumptions (see README): all keys present on a personality must pass;
# IOPCIMatch passes if any term matches the primary or the subsystem id;
# a missing mask means 0xffffffff for ids and 0xffffff00 for class codes.
ID_MASK = 0xFFFFFFFF
CLASS_MASK = 0xFFFFFF00

LSPCI_HEAD = re.compile(r"^(?P<slot>(?:[0-9a-fA-F]{4}:)?[0-9a-fA-F]{2}:[0-9a-fA-F]{2}\.[0-7])\s+(?P<rest>.*)$")
LSPCI_IDS = re.compile(r"\[([0-9a-fA-F]{4}):([0-9a-fA-F]{4})\]")
LSPCI_CLASS = re.compile(r"\[([0-9a-fA-F]{4})\]:")
LSPCI_N_CLASS = re.compile(r"^([0-9a-fA-F]{4}):\s+([0-9a-fA-F]{4}):([0-9a-fA-F]{4})")
PROGIF = re.compile(r"prog-if\s+([0-9a-fA-F]{2})")
WIN_VEN = re.compile(r"PCI\\VEN_([0-9A-Fa-f]{4})&DEV_([0-9A-Fa-f]{4})")
WIN_SUB = re.compile(r"&SUBSYS_([0-9A-Fa-f]{8})")
WIN_CC = re.compile(r"&CC_([0-9A-Fa-f]{4,6})")
IOREG_NODE = re.compile(r"^(?P<prefix>[\s|]*)\+-o\s+(?P<name>.+?)\s+<class\s+(?P<cls>[^,>\s]+)")
IOREG_DATA = re.compile(r'^[\s|]*"([^"]+)"\s*=\s*<([0-9a-fA-F]+)>\s*$')
IOREG_GENERIC = ("IOUserService", "IOService")
PLAIN = re.compile(r"^\s*([0-9a-fA-F]{4}):([0-9a-fA-F]{4})(?:\s+class[= ]([0-9a-fA-F]{4,6}))?\s*$")


class Device:
    def __init__(self, label=""):
        self.label = label
        self.vendor = self.device = None
        self.cls = ""          # known class hex digits: "", 4 (cc ss) or 6 (cc ss pp)
        self.subsys = None     # device<<16 | vendor
        self.rev = None        # ioreg only
        self.attached = None   # ioreg only: driver that attached ("none" if nothing did)

    @property
    def primary(self):
        return (self.device << 16) | self.vendor

    def key(self):
        return (self.vendor, self.device)


def le_value(hexdata):
    """ioreg data like '6b100000' is little-endian bytes."""
    return int.from_bytes(bytes.fromhex(hexdata), "little")


def parse_ioreg(text):
    nodes = []
    for line in text.splitlines():
        m = IOREG_NODE.match(line)
        if m:
            nodes.append({"depth": len(m.group("prefix")), "name": m.group("name"), "cls": m.group("cls"), "props": {}})
            continue
        m = IOREG_DATA.match(line)
        if m and nodes:
            nodes[-1]["props"][m.group(1)] = m.group(2)
    devs = []
    for i, n in enumerate(nodes):
        p = n["props"]
        if n["cls"] != "IOPCIDevice" or "vendor-id" not in p or "device-id" not in p:
            continue
        try:
            dev = Device(n["name"])
            dev.vendor, dev.device = le_value(p["vendor-id"]) & 0xFFFF, le_value(p["device-id"]) & 0xFFFF
            if "class-code" in p:
                dev.cls = "%06x" % (le_value(p["class-code"]) & 0xFFFFFF)
            if "subsystem-vendor-id" in p and "subsystem-id" in p:
                dev.subsys = ((le_value(p["subsystem-id"]) & 0xFFFF) << 16) | (le_value(p["subsystem-vendor-id"]) & 0xFFFF)
            if "revision-id" in p:
                dev.rev = le_value(p["revision-id"]) & 0xFF
        except ValueError:
            continue
        dev.attached = "none"
        child_depth = None
        for c in nodes[i + 1:]:
            if c["depth"] <= n["depth"]:
                break
            if child_depth is None:
                child_depth = c["depth"]
            if c["depth"] == child_depth and c["cls"] != "IOPCIDevice":
                dev.attached = c["name"] if c["cls"] in IOREG_GENERIC else c["cls"]
                dev.attached_name, dev.attached_class = c["name"], c["cls"]
                break
        devs.append(dev)
    return devs


def parse(text):
    if "<class IOPCIDevice" in text:
        return parse_ioreg(text)
    devs, cur = [], None
    win = {}
    for line in text.splitlines():
        if not line.strip():
            continue
        m = WIN_VEN.search(line)
        if m:
            v, d = int(m.group(1), 16), int(m.group(2), 16)
            dev = win.get((v, d))
            if dev is None:
                dev = Device()
                dev.vendor, dev.device = v, d
                dev.label = "PCI\\VEN_%04X&DEV_%04X" % (v, d)
                win[(v, d)] = dev
                devs.append(dev)
            s = WIN_SUB.search(line)
            if s:
                dev.subsys = int(s.group(1), 16)
            c = WIN_CC.search(line)
            if c and len(c.group(1)) > len(dev.cls):
                dev.cls = c.group(1).lower()
            cur = None
            continue
        if line[0] in " \t" and cur is not None:
            s = re.match(r"\s+Subsystem:.*\[([0-9a-fA-F]{4}):([0-9a-fA-F]{4})\]\s*$", line)
            if s:
                cur.subsys = (int(s.group(2), 16) << 16) | int(s.group(1), 16)
            continue
        m = LSPCI_HEAD.match(line)
        if m:
            rest = m.group("rest")
            dev = Device(m.group("slot"))
            n = LSPCI_N_CLASS.match(rest)           # lspci -n:  "0200: 10ec:8168 (rev 15)"
            if n:
                dev.cls = n.group(1).lower()
                dev.vendor, dev.device = int(n.group(2), 16), int(n.group(3), 16)
            else:
                ids = LSPCI_IDS.findall(rest)
                if not ids:
                    cur = None
                    continue
                dev.vendor, dev.device = int(ids[-1][0], 16), int(ids[-1][1], 16)
                c = LSPCI_CLASS.search(rest)
                if c:
                    dev.cls = c.group(1).lower()
                dev.label = m.group("slot") + " " + re.sub(r"\s*\[[0-9a-fA-F]{4}:[0-9a-fA-F]{4}\].*$", "", rest.split("]: ", 1)[-1])
            p = PROGIF.search(rest)
            if p and len(dev.cls) == 4:
                dev.cls += p.group(1).lower()
            devs.append(dev)
            cur = dev
            continue
        m = PLAIN.match(line)
        if m:
            dev = Device(m.group(1).lower() + ":" + m.group(2).lower())
            dev.vendor, dev.device = int(m.group(1), 16), int(m.group(2), 16)
            if m.group(3):
                dev.cls = m.group(3).lower()
            devs.append(dev)
            cur = dev
    # lspci -nnv puts "(prog-if XX ...)" on the header line; handled above.
    return devs


def terms(s):
    """'0xDDDDVVVV[&0xMASK] ...' -> [(value, mask)]; malformed terms are skipped."""
    out = []
    for t in s.split():
        v, _, m = t.partition("&")
        try:
            out.append((int(v, 16), int(m, 16) if m else None))
        except ValueError:
            pass
    return out


def class_value(dev):
    """(known_value, known_mask) of the 0xCCSSPP00 class code for this device."""
    c = dev.cls
    if len(c) >= 6:
        return int(c[:6], 16) << 8, 0xFFFFFF00
    if len(c) >= 4:
        return int(c[:4], 16) << 16, 0xFFFF0000
    return 0, 0


def eval_ids(tl, ident):
    return any((ident & (m if m is not None else ID_MASK)) == (v & (m if m is not None else ID_MASK)) for v, m in tl)


def match(dev, mt):
    """True / False / None (undecidable with the ids we have)."""
    results = []
    if "IOPCIMatch" in mt:
        tl = terms(mt["IOPCIMatch"])
        hit = eval_ids(tl, dev.primary) or (dev.subsys is not None and eval_ids(tl, dev.subsys))
        results.append(hit)
    if "IOPCIPrimaryMatch" in mt:
        results.append(eval_ids(terms(mt["IOPCIPrimaryMatch"]), dev.primary))
    if "IOPCISecondaryMatch" in mt:
        tl = terms(mt["IOPCISecondaryMatch"])
        results.append(None if dev.subsys is None else eval_ids(tl, dev.subsys))
    if "IOPCIClassMatch" in mt:
        tl = terms(mt["IOPCIClassMatch"])
        val, known = class_value(dev)
        r = False
        for v, m in tl:
            m = CLASS_MASK if m is None else m
            if (val & m & known) != (v & m & known):
                continue
            r = True if (m & ~known & 0xFFFFFF00) == 0 else (r or None)
            if r is True:
                break
        results.append(r)
    if not results:
        return False
    if any(r is False for r in results):
        return False
    return None if any(r is None for r in results) else True


def load(name):
    with open(os.path.join(DATA, name)) as f:
        return json.load(f)


def status_hits(dev, statuses):
    out = []
    for s in statuses:
        if "ids" in s and "%04x:%04x" % (dev.vendor, dev.device) in s["ids"]:
            out.append((s, True))
        elif s.get("classes") and dev.cls:
            for c in s["classes"]:
                if c.startswith(dev.cls) or dev.cls.startswith(c):
                    out.append((s, len(dev.cls) >= len(c)))
                    break
    return out


KC_TEXT = {
    "default": "in the default kernel collection",
    "net-optin": "only with the network opt-in (M27_NET=1)",
    "no": "kext exists in the KDK but is NOT in anathema's kernel collection",
}


def vendor_name(vendors, v):
    return vendors.get("%04x" % v, "")


def report(devs, pci, statuses, out, third=()):
    vendors = pci.get("vendors", {})
    ents = pci["entries"]
    partial = False
    for dev in devs:
        vn = vendor_name(vendors, dev.vendor)
        head = "%04x:%04x" % (dev.vendor, dev.device)
        out.write("%s  %s%s%s\n" % (head, dev.label.replace(head, "").strip() or "(no name)",
                                     "  [vendor: %s]" % vn if vn else "",
                                     "  class %s" % dev.cls if dev.cls else ""))
        if dev.attached is not None:
            out.write("  attached: %s\n" % dev.attached)
        yes, maybe = {}, {}
        for e in ents:
            r = match(dev, e["match"])
            if r is True:
                yes.setdefault(e["bundle"], e)
            elif r is None:
                maybe.setdefault(e["bundle"], e)
        def is_generic(e):
            # generic: nothing pins a device id (class only, or class plus a vendor-only mask)
            for k in ("IOPCIMatch", "IOPCIPrimaryMatch"):
                for _, m in terms(e["match"].get(k, "")):
                    if m is None or m & 0xFFFF0000:
                        return False
            return True
        for b, e in sorted(yes.items()):
            out.write("  matched: %s (%s%s) -> %s\n" % (b, e["personality"], ", class match only" if is_generic(e) else "", KC_TEXT[e["in_kc"]]))
        lines, generic_maybe = [], 0
        for b, e in sorted(maybe.items()):
            if b in yes:
                continue
            partial = True
            rest = {k: v for k, v in e["match"].items() if k != "IOPCIClassMatch"}
            if "IOPCIClassMatch" in e["match"] and rest and match(dev, rest) is True:
                why = "ids match, only the class prog-if byte is unknown"
            else:
                why = "needs the full class code" + (" or subsystem id" if "IOPCISecondaryMatch" in e["match"] else "")
            lines.append((is_generic(e), "  possible: %s (%s) -> %s; %s\n" % (b, e["personality"], KC_TEXT[e["in_kc"]], why)))
        # when something already pins this device's ids, class-only guesses are noise: count them instead
        pinned = any(not is_generic(e) for e in yes.values()) or any(not g for g, _ in lines)
        for g, line in lines:
            if pinned and g:
                generic_maybe += 1
            else:
                out.write(line)
        if generic_maybe:
            out.write("  (%d class-only match%s hidden: give the class code to check them)\n"
                      % (generic_maybe, "" if generic_maybe == 1 else "es"))
        if not yes and not maybe:
            out.write("  no Apple kext in either KDK matches this device\n")
        for t in third:
            if head in t["ids"]:
                where = ("on the stick with the network opt-in (M27_NET=1)" if t["stick"] == "net-optin"
                         else "experimental build only, not on any stick")
                out.write("  third-party: %s (%s, %s) -> %s\n    status: %s\n    source: %s\n"
                          % (t["name"], t["license"], t["author"], where, t["status"], t["source"]))
        specific = [e for e in yes.values() if not is_generic(e)]
        if specific:
            best = "default" if any(e["in_kc"] == "default" for e in specific) else \
                "net-optin" if any(e["in_kc"] == "net-optin" for e in specific) else "no"
            out.write("  verdict: a device-specific kext matches, %s (a match is not a working driver)\n" % KC_TEXT[best])
        elif yes:
            out.write("  verdict: only generic class matches, no device-specific Apple kext\n")
        for s, certain in status_hits(dev, statuses):
            out.write("  status: %s%s\n" % (s["title"], "" if certain else " (class only partly known, may not apply)"))
            for k in ("qemu", "hardware", "notes"):
                if s.get(k):
                    out.write("    %s: %s\n" % (k, s[k]))
            out.write("    (%s, %s)\n" % (s.get("date", "?"), s.get("source", "?")))
        out.write("\n")
    general = [s for s in statuses if s.get("general")]
    if general:
        out.write("general notes\n")
        for s in general:
            out.write("  %s: %s\n" % (s["title"], s.get("notes") or s.get("hardware") or ""))
    if partial:
        out.write("note: some class matches could not be decided. Use `lspci -nnv` (shows prog-if) or Windows ids with CC_xxxxxx.\n")
    out.write("note: subsystem ids are only used when given (`lspci -nnv`, Windows SUBSYS_). Real hardware is mostly untested.\n")


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("files", nargs="*", help="input files (default: stdin)")
    a = ap.parse_args(argv)
    text = "".join(open(f, errors="replace").read() + "\n" for f in a.files) if a.files else sys.stdin.read()
    devs = parse(text)
    if not devs:
        sys.stderr.write("no PCI devices recognised in the input\n")
        return 1
    statuses = load("status.json")["entries"]
    third = load("thirdparty.json")["drivers"] if os.path.exists(os.path.join(DATA, "thirdparty.json")) else []
    report(devs, load("pci.json"), statuses, sys.stdout, third)
    return 0


if __name__ == "__main__":
    sys.exit(main())
