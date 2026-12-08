#!/usr/bin/env python3
"""Write data/thirdparty.json: PCI ids claimed by the open-source drivers Anathema can build.

usage: gen_thirdparty.py KEXT_DIR

KEXT_DIR holds the kexts built by m27-273 tools/m27/kext/thirdparty-net/build.sh
(NET3P_EXPERIMENTAL=1 to include the experimental ones). Only the Info.plist match keys are read.
"""
import json, os, plistlib, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "data", "thirdparty.json")

# bundle id -> facts that do not come from the plist. stick: "net-optin" (in an M27_NET=1 stick) or
# "experimental" (NET3P_EXPERIMENTAL=1 build only, not on any stick)
KNOWN = {
    "com.insanelymac.RealtekRTL8111": dict(
        name="RealtekRTL8111", author="Laura Mueller (Mieze)", license="GPLv2",
        source="https://github.com/Mieze/RTL8111_driver_for_OS_X", stick="net-optin",
        status="builds and links into the 27.3 kext collection; untested on hardware (QEMU has no RTL8168)"),
    "com.insanelymac.IntelMausiEthernet": dict(
        name="IntelMausiEthernet", author="Laura Mueller (Mieze)", license="GPLv2",
        source="https://github.com/Mieze/IntelMausiEthernet", stick="net-optin",
        status="builds and links into the 27.3 kext collection; untested on hardware (QEMU cannot emulate I21x PCH LAN)"),
    "com.sxx.AppleIGC": dict(
        name="AppleIGC", author="SongXiaoXi", license="GPLv2",
        source="https://github.com/SongXiaoXi/AppleIGC", stick="experimental",
        status="builds and links; untested (QEMU has no I225/I226)"),
    "com.amdosx.driver.AppleIGB": dict(
        name="AppleIGB", author="ayushere (fork of donatengit, from Shaneee)", license="GPLv2",
        source="https://github.com/ayushere/AppleIGB", stick="experimental",
        status="the earlier donatengit build hung the guest on QEMU igb after link up; now built from the ayushere fork (bounded IPv6 walk, TX race fix), not boot-tested yet"),
}


def ids(personality):
    out = []
    for k in ("IOPCIMatch", "IOPCIPrimaryMatch"):
        for tok in str(personality.get(k, "")).split():
            m = re.fullmatch(r"0x([0-9a-fA-F]{4})([0-9a-fA-F]{4})", tok)
            if m:
                out.append("%s:%s" % (m.group(2).lower(), m.group(1).lower()))
    return out


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    drivers = []
    for name in sorted(os.listdir(sys.argv[1])):
        ip = os.path.join(sys.argv[1], name, "Contents", "Info.plist")
        if not name.endswith(".kext") or not os.path.exists(ip):
            continue
        d = plistlib.load(open(ip, "rb"))
        bid = d["CFBundleIdentifier"]
        if bid not in KNOWN:
            sys.exit("unknown third-party kext %s: add it to KNOWN" % bid)
        all_ids = sorted({i for p in d.get("IOKitPersonalities", {}).values() for i in ids(p)})
        drivers.append(dict(bundle=bid, ids=all_ids, **KNOWN[bid]))
    missing = set(KNOWN) - {x["bundle"] for x in drivers}
    if missing:
        sys.exit("kexts missing from %s: %s (build with NET3P_EXPERIMENTAL=1)" % (sys.argv[1], ", ".join(sorted(missing))))
    with open(OUT, "w") as f:
        json.dump({"meta": {"note": "open-source drivers Anathema can build; see m27-273 tools/m27/kext/thirdparty-net"},
                   "drivers": drivers}, f, indent=2)
        f.write("\n")
    print("%d drivers, %d ids -> %s" % (len(drivers), sum(len(x["ids"]) for x in drivers), os.path.normpath(OUT)))


main()
