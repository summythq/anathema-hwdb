# anathema-hwdb

rift was here

A hardware compatibility database for [Anathema](https://github.com/summythq/anathema), which boots macOS 27.3 on regular x86_64 PCs with its own UEFI loader.

It answers one narrow question: does any Intel-era Apple kext claim this PCI device, and is that kext in Anathema's kernel collection (KC)?

**A kext matching a device does not mean the device works.** Matching only says the driver would be offered the device. Whether it starts, attaches and behaves is a separate question, and almost all of it is untested on real hardware. Treat the data as a starting point, not a promise.

## What is in here

```
data/pci.json     every PCI personality in the KDKs: match keys, kext, IOClass, KDK(s), in_kc
data/pci.csv      the same, flat
data/usb.json     USB personalities (idVendor / idProduct)
data/status.json  human-curated test results that annotate the generated data
tools/gen.py      regenerates data/ from the KDKs
tools/check.py    checks your hardware ids against the data
tools/test_check.py
```

The data is built from the Apple Kernel Debug Kits for Tahoe 25G342 and macOS 27.3 26C5056a. No Apple files are stored, only ids, names and bundle ids.

## Legend

`in_kc` says where a kext sits:

- `default`: in Anathema's default kernel collection (the roots in `kc-roots.txt` plus IOSurface, IOAcceleratorFamily2, AppleGPUWrangler and AppleGraphicsDeviceControl, and everything they depend on).
- `net-optin`: only included with the network opt-in (`M27_NET=1`: IONetworkingFamily, AppleVmxnet3Ethernet, AppleEthernetRL).
- `no`: the kext exists in a KDK but Anathema does not include it.

`status.json` records what was actually tried. "works" means observed working in that environment, "untested" means nobody has tried, "no Apple driver" means no personality matches the device. Each entry carries a date and a source.

## Get your ids

Linux:

```
lspci -nnv > devices.txt
```

`lspci -nn` is enough for most devices, but it shows only the class and subclass (for example `[0c03]`). Some Apple personalities match on the full class code (xHCI is `0c0330`, AHCI is `010601`, NVMe is `010802`). `-v` adds the `prog-if` byte, and the `Subsystem:` line gives the subsystem id. Without them, `check.py` reports those matches as "possible" and says what is missing.

macOS (a booted Anathema or real Mac):

```
ioreg -r -c IOPCIDevice -l -w0 > devices.txt
```

Besides the ids, this shows which driver actually attached to each device, and `check.py` prints it as an `attached:` line next to the match report.

Windows: Device Manager, open the device, Details tab, property "Hardware Ids". Or in a terminal:

```
pnputil /enum-devices /connected
```

Lines like `PCI\VEN_10EC&DEV_8168&SUBSYS_...` and `PCI\VEN_8086&DEV_A36D&CC_0C0330` both work. `CC_` gives the full class code.

A plain list of `vvvv:dddd` (optionally `vvvv:dddd class=0c0330`) also works.

## Run the checker

Python 3.9 or newer, no dependencies:

```
python3 tools/check.py devices.txt
lspci -nnv | python3 tools/check.py
```

For each device it prints the kext matches (and whether each is in the default KC, net opt-in or not included), undecidable class matches, and any status notes.

Matching follows IOKit as best understood:

- `IOPCIMatch`: space-separated `0xDDDDVVVV[&0xMASK]` terms, compared with the primary id (device in the high 16 bits, vendor in the low 16) or the subsystem id. No mask means all bits.
- `IOPCIPrimaryMatch`: the same, primary id only. `IOPCISecondaryMatch`: subsystem id only.
- `IOPCIClassMatch`: `0xCCSSPP00[&0xMASK]` against the class code. No mask is treated as `0xffffff00`.
- When a personality has several of these keys, all of them have to match.

The mask-less default for class matches is an assumption. Subsystem ids are only used when you supply them.

## Report a result

Open an issue with the "Hardware report" template: machine, board, CPU, the device and its ids, what you tested, the result, and logs. Say what you actually observed. "Detected" and "works" are different results, and so are "works in the installer" and "works for a week".

## Regenerate the data

You need both KDKs on disk (not included, they come from Apple) and a checkout of the Anathema tools for `kc-roots.txt`:

```
python3 tools/gen.py --kdk-root ~/path/to/kdk --kc-tools ~/path/to/m27/tools
```

`--kdk-root` must contain `k_25G342/kdk_files/System/Library/Extensions` and `k_26C5056a/kdk_files/System/Library/Extensions`. Output is sorted and deterministic, so a diff shows only real changes. Dependencies are resolved over `OSBundleLibraries` (the `_x86_64` variant when present), taken as the union of both KDKs.

Tests:

```
python3 -m unittest discover -s tools
```

## License

MIT, see `LICENSE`.
