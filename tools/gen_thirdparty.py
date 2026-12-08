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
        status="works on QEMU igb (82576) with our MSI patch: DHCP, 16 ms ping, HTTPS, ~16 MB/s; untested on real I210/I211/I350"),
    "com.insanelymac.AtherosE2200Ethernet": dict(
        name="AtherosE2200Ethernet", author="Laura Mueller (Mieze)", license="GPLv2",
        source="https://github.com/Mieze/AtherosE2200Ethernet", stick="experimental",
        status="builds and links into a 27.3 collection; untested (QEMU has no Atheros NIC)"),
    "com.zxystd.itlwm": dict(
        name="itlwm", author="OpenIntelWireless (zxystd)", license="GPLv2; firmware under Intel's iwlwifi license",
        source="https://github.com/OpenIntelWireless/itlwm", stick="experimental",
        status="builds and links into a 27.3 collection; untested (QEMU has no Wi-Fi). Joining a network needs WiFiConfig entries or a client app; none ship",
        # its plist matches every Intel device (0x00008086&0x0000ffff) and probe() filters by device id,
        # so the ids come from the iwx/iwm/iwn match tables at 53c51c2 instead of the plist
        ids=[
            "8086:0060", "8086:0064", "8086:0082", "8086:0083", "8086:0084", "8086:0085", "8086:0087", "8086:0089",
            "8086:008a", "8086:008b", "8086:0090", "8086:0091", "8086:00a0", "8086:00a4", "8086:0260", "8086:0264",
            "8086:02a0", "8086:02f0", "8086:06f0", "8086:0885", "8086:0886", "8086:0887", "8086:0888", "8086:088e",
            "8086:088f", "8086:0890", "8086:0891", "8086:0892", "8086:0893", "8086:0894", "8086:0895", "8086:0896",
            "8086:0897", "8086:08ae", "8086:08af", "8086:08b1", "8086:08b2", "8086:08b3", "8086:08b4", "8086:095a",
            "8086:095b", "8086:24f3", "8086:24f4", "8086:24fb", "8086:24fd", "8086:2526", "8086:271b", "8086:271c",
            "8086:2720", "8086:2723", "8086:2725", "8086:2726", "8086:2729", "8086:30dc", "8086:3165", "8086:3166",
            "8086:31dc", "8086:34f0", "8086:3df0", "8086:40a4", "8086:4229", "8086:422b", "8086:422c", "8086:4230",
            "8086:4232", "8086:4235", "8086:4236", "8086:4237", "8086:4238", "8086:4239", "8086:423a", "8086:423b",
            "8086:423c", "8086:423d", "8086:42a4", "8086:43f0", "8086:4df0", "8086:51f0", "8086:51f1", "8086:54f0",
            "8086:7a70", "8086:7af0", "8086:7e40", "8086:7f70", "8086:9df0", "8086:a0f0", "8086:a370",
        ]),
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
        info = dict(KNOWN[bid])
        all_ids = sorted(info.pop("ids", None) or {i for p in d.get("IOKitPersonalities", {}).values() for i in ids(p)})
        drivers.append(dict(bundle=bid, ids=all_ids, **info))
    missing = set(KNOWN) - {x["bundle"] for x in drivers}
    if missing:
        sys.exit("kexts missing from %s: %s (build with NET3P_EXPERIMENTAL=1)" % (sys.argv[1], ", ".join(sorted(missing))))
    with open(OUT, "w") as f:
        json.dump({"meta": {"note": "open-source drivers Anathema can build; see m27-273 tools/m27/kext/thirdparty-net"},
                   "drivers": drivers}, f, indent=2)
        f.write("\n")
    print("%d drivers, %d ids -> %s" % (len(drivers), sum(len(x["ids"]) for x in drivers), os.path.normpath(OUT)))


main()
