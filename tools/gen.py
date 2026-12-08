#!/usr/bin/env python3
"""Regenerate data/pci.json, data/pci.csv and data/usb.json from the KDKs.

Needs the Tahoe 25G342 and macOS 27.3 26C5056a Kernel Debug Kits on disk (not
included). Only ids, names and bundle ids are stored, no Apple files.

  python3 tools/gen.py [--kdk-root DIR] [--kc-tools DIR]
"""
import argparse
import csv
import json
import os
import plistlib

KDKS = {
    "25G342": "k_25G342/kdk_files/System/Library/Extensions",
    "26C5056a": "k_26C5056a/kdk_files/System/Library/Extensions",
}
# bundles anathema adds on top of kc-roots.txt
EXTRA_ROOTS = [
    "com.apple.iokit.IOSurface",
    "com.apple.iokit.IOAcceleratorFamily2",
    "com.apple.AppleGPUWrangler",
    "com.apple.AppleGraphicsDeviceControl",
]
NET_ROOTS = [
    "com.apple.iokit.IONetworkingFamily",
    "com.apple.driver.AppleVmxnet3Ethernet",
    "com.apple.driver.AppleEthernetRL",
    "com.apple.driver.usb.cdc.ecm",
    "com.apple.driver.usb.ethernet.asix",
    "com.apple.driver.AppleEthernetAquantiaAqtion",
    "com.apple.iokit.AppleBCM5701Ethernet",
    "com.apple.driver.AppleVirtIO",
]
PCI_KEYS = ("IOPCIMatch", "IOPCIPrimaryMatch", "IOPCISecondaryMatch", "IOPCIClassMatch")

VENDORS = {
    "1002": "AMD/ATI", "1022": "AMD", "10de": "NVIDIA", "10ec": "Realtek",
    "14e4": "Broadcom", "1b21": "ASMedia", "1b73": "Fresco Logic",
    "15ad": "VMware", "1af4": "Red Hat (virtio)", "1b36": "QEMU",
    "1d6a": "Aquantia", "144d": "Samsung", "15b7": "SanDisk/WD",
    "1987": "Phison", "126f": "Silicon Motion", "8086": "Intel",
    "1969": "Qualcomm Atheros", "168c": "Qualcomm Atheros", "10b5": "PLX/Broadcom",
    "1912": "Renesas", "1033": "NEC/Renesas", "1106": "VIA", "1b4b": "Marvell",
    "11ab": "Marvell", "1c5c": "SK hynix", "1e0f": "KIOXIA", "1cc1": "ADATA",
    "2646": "Kingston", "1344": "Micron", "c0a9": "Micron/Crucial",
    "1179": "Toshiba", "1e95": "Solid State Storage", "1d97": "YMTC",
    "10ee": "Xilinx", "1415": "Oxford/Asix", "1283": "ITE", "1b4c": "Kingston",
    "106b": "Apple", "14c3": "MediaTek", "10b7": "3Com", "1186": "D-Link",
    "1814": "Ralink", "11f6": "Compex", "1d1d": "CNEX Labs", "1bb1": "Seagate",
    "1b85": "OCZ", "15b3": "Mellanox", "19a2": "Emulex", "177d": "Cavium",
    "1077": "QLogic", "17cb": "Qualcomm", "1ae0": "Google", "1234": "QEMU/Bochs",
    "1b6f": "Etron", "1131": "Philips/NXP", "1c58": "HGST", "1bd4": "Inspur",
    "1dbe": "Memblaze", "1f40": "Netac", "1e49": "Yangtze Memory", "1cd2": "Maxio",
    "1e4b": "Maxio", "1e17": "Arch Memory", "10cf": "Fujitsu", "1002_": "",
}
VENDORS.pop("1002_")


def load_plist(p):
    try:
        with open(p, "rb") as f:
            return plistlib.load(f)
    except Exception:
        return None


def find_bundles(root):
    out = []
    for dp, dn, fn in os.walk(root):
        dn.sort()
        if not dp.endswith(".kext"):
            continue
        for p in (os.path.join(dp, "Contents", "Info.plist"), os.path.join(dp, "Info.plist")):
            if os.path.exists(p):
                info = load_plist(p)
                if info and info.get("CFBundleIdentifier"):
                    out.append(info)
                break
    return out


def personalities(info):
    """IOKitPersonalities merged with IOKitPersonalities_x86_64 (x86_64 wins by name)."""
    out = {}
    for key in ("IOKitPersonalities", "IOKitPersonalities_x86_64"):
        d = info.get(key)
        if isinstance(d, dict):
            for n, p in d.items():
                if isinstance(p, dict):
                    out[n] = p
    return out


def libs_of(info):
    libs = info.get("OSBundleLibraries_x86_64")
    if libs is None:
        libs = info.get("OSBundleLibraries")
    return list(libs or {})


def closure(roots, libs, pseudo):
    seen = set()

    def want(b):
        if b in seen or b not in libs:
            return
        seen.add(b)
        for l in libs[b]:
            want(l)
    for r in roots:
        want(r)
    for b in pseudo:
        want(b)
    return seen


def norm(v):
    if isinstance(v, (list, tuple)):
        return " ".join(str(x) for x in v)
    return str(v)


def hexid(v):
    return "%04x" % v


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--kdk-root", default=os.path.expanduser("~/aiyansclaude-work/kdk"))
    ap.add_argument("--kc-tools", default=os.path.expanduser("~/aiyansclaude-work/m27-273/tools"))
    ap.add_argument("--out", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "data"))
    a = ap.parse_args()

    roots = [l.strip() for l in open(os.path.join(a.kc_tools, "kc-roots.txt")) if l.strip() and not l.startswith("#")]
    roots += EXTRA_ROOTS

    libs, pseudo, pci, usb = {}, set(), {}, {}
    for kdk, rel in KDKS.items():
        for info in find_bundles(os.path.join(a.kdk_root, rel)):
            bid = info["CFBundleIdentifier"]
            ls = libs.setdefault(bid, [])
            for l in libs_of(info):
                if l not in ls:
                    ls.append(l)
            if info.get("OSKernelResource") is True:
                pseudo.add(bid)
            for name, p in personalities(info).items():
                prov = p.get("IOProviderClass")
                match = {k: norm(p[k]) for k in PCI_KEYS if k in p}
                if not match and prov == "IOPCIDevice":
                    # some PCI drivers (Aquantia, Broadcom 57xx) match on the IOPCIDevice name "pciVVVV,DDDD"
                    names = p.get("IONameMatch")
                    names = [names] if isinstance(names, str) else list(names or [])
                    ids = []
                    for n in names:
                        if isinstance(n, str) and n.startswith("pci") and "," in n:
                            try:
                                v, d = (int(x, 16) for x in n[3:].split(",", 1))
                            except ValueError:
                                continue
                            ids.append("0x%04x%04x" % (d, v))
                    if ids:
                        match = {"IOPCIPrimaryMatch": " ".join(ids)}
                if match:
                    ent = dict(
                        bundle=bid, personality=name, ioclass=p.get("IOClass"), provider=prov,
                        match=match,
                    )
                    key = json.dumps(ent, sort_keys=True)
                    pci.setdefault(key, (ent, set()))[1].add(kdk)
                if "idVendor" in p or "idProduct" in p or "idProductArray" in p:
                    ent = dict(bundle=bid, personality=name, ioclass=p.get("IOClass"), provider=prov)
                    for k in ("idVendor", "idProduct", "bcdDevice", "bDeviceClass", "bInterfaceClass",
                              "bInterfaceSubClass", "bInterfaceProtocol", "idProductMask"):
                        if k in p:
                            ent[k] = p[k]
                    if "idProductArray" in p:
                        ent["idProductArray"] = sorted(p["idProductArray"])
                    key = json.dumps(ent, sort_keys=True)
                    usb.setdefault(key, (ent, set()))[1].add(kdk)

    default = closure(roots, libs, pseudo)
    net = closure(NET_ROOTS, libs, set()) - default

    def in_kc(b):
        return "default" if b in default else "net-optin" if b in net else "no"

    pci_out = []
    for ent, ks in pci.values():
        ent["kdk"] = sorted(ks)
        ent["in_kc"] = in_kc(ent["bundle"])
        ids = []
        for k in ("IOPCIMatch", "IOPCIPrimaryMatch"):
            for t in ent["match"].get(k, "").split():
                v, _, m = t.partition("&")
                try:
                    vi = int(v, 16)
                    if not m or int(m, 16) == 0xFFFFFFFF:
                        ids.append("%04x:%04x" % (vi & 0xFFFF, vi >> 16))
                except ValueError:
                    pass
        ent["ids"] = sorted(set(ids))
        pci_out.append(ent)
    pci_out.sort(key=lambda e: (e["bundle"], e["personality"], json.dumps(e["match"], sort_keys=True), e["kdk"]))

    usb_out = []
    for ent, ks in usb.values():
        ent["kdk"] = sorted(ks)
        ent["in_kc"] = in_kc(ent["bundle"])
        usb_out.append(ent)
    usb_out.sort(key=lambda e: json.dumps(e, sort_keys=True))

    os.makedirs(a.out, exist_ok=True)
    meta = dict(
        kdks=sorted(KDKS),
        note="ids, names and bundle ids only. in_kc: default = in anathema's default kernel collection, "
             "net-optin = only with M27_NET=1, no = not included. A match does not mean it works.",
    )
    with open(os.path.join(a.out, "pci.json"), "w") as f:
        json.dump(dict(meta=meta, vendors=VENDORS, entries=pci_out), f, indent=1, sort_keys=True)
        f.write("\n")
    with open(os.path.join(a.out, "usb.json"), "w") as f:
        json.dump(dict(meta=meta, entries=usb_out), f, indent=1, sort_keys=True)
        f.write("\n")
    with open(os.path.join(a.out, "pci.csv"), "w", newline="") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["bundle", "personality", "ioclass", "in_kc", "kdk", "ids", *PCI_KEYS])
        for e in pci_out:
            w.writerow([e["bundle"], e["personality"], e["ioclass"], e["in_kc"], " ".join(e["kdk"]),
                        " ".join(e["ids"])] + [e["match"].get(k, "") for k in PCI_KEYS])
    print("pci entries: %d  usb entries: %d  default bundles: %d  net-optin bundles: %d"
          % (len(pci_out), len(usb_out), len(default), len(net)))


if __name__ == "__main__":
    main()
