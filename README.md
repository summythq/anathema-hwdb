# anathema-hwdb

rift was here

A hardware compatibility database for [Anathema](https://github.com/summythq/anathema), which boots macOS 27.3 on regular x86_64 PCs with its own UEFI loader.

It answers one narrow question: does any Intel-era Apple kext claim this PCI device, and is that kext in Anathema's kernel collection (KC)?

**A kext matching a device does not mean the device works.** Matching only says the driver would be offered the device. Whether it starts, attaches and behaves is a separate question, and almost all of it is untested on real hardware. Treat the data as a starting point, not a promise.

## What is in here

```
data/pci.json       every PCI personality in the 27.3 KDK and in our own kexts: match keys, kext, IOClass, in_kc
data/pci.csv        the same, flat
data/usb.json       USB personalities (idVendor / idProduct)
data/status.json    human-curated test results that annotate the generated data
data/thirdparty.json  open-source drivers Anathema can build
data/cpu.json       hand-written cpu family/model notes
data/compat.json    compact per-device verdicts for installers (generated)
data/kc-roots.txt   copy of core's tools/kc-roots.txt, the roots of the default kernel collection
crates/anathema-hwdb  the library: types, IOKit matching, parsers, verdicts, issue URLs
crates/hwdb           the `hwdb` tool: gen, check, compat
```

The data is built from the Apple Kernel Debug Kit for macOS 27.3 (26C5056a) only, plus the Info.plists of Anathema's own kexts. Nothing from Tahoe (macOS 26) is used. No Apple files are stored, only ids, names and bundle ids.

## Legend

`in_kc` says where a kext sits:

- `default`: in Anathema's default kernel collection. That is what `anathema-core` links (crates/anathema-core/src/kc.rs): the roots in `kc-roots.txt`, IOSurface, IOAcceleratorFamily2, AppleGPUWrangler, AppleGraphicsDeviceControl, our own kexts (Accel, ACPIPlatform, USBMap, GbE, HDA, FB), IOAudioFamily, and everything they depend on.
- `net-optin`: only included with the network opt-in (`M27_NET=1`: IONetworkingFamily, USB CDC-ECM, AppleVirtIO and what they depend on).
- `no`: the kext exists in the KDK (or in our tree) but Anathema does not include it.

Entries with `kdk: ["anathema"]` and `own: true` are our own kexts, read from `tools/m27/kext/*/Info.plist` in the Anathema repo.

`status.json` records what was actually tried. "works" means observed working in that environment, "untested" means nobody has tried, "no Apple driver" means no personality matches the device. Each entry carries a date and a source. An entry may carry `result` (`works`, `partial`, `fails`): the outcome on real hardware, which is what `compat.json` verdicts follow.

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

Rust (stable). From a checkout:

```
cargo run -p hwdb -- check devices.txt
lspci -nnv | cargo run -p hwdb -- check
cargo run -p hwdb -- check --verdicts --issue devices.txt
```

For each device it prints the kext matches (and whether each is in the default KC, net opt-in or not included), undecidable class matches, and any status notes. `--verdicts` adds the per-part verdict, `--issue` prints a prefilled "add my hardware" issue URL. The data is compiled into the binary; `--data DIR` reads another copy.

Matching follows IOKit as best understood:

- `IOPCIMatch`: space-separated `0xDDDDVVVV[&0xMASK]` terms, compared with the primary id (device in the high 16 bits, vendor in the low 16) or the subsystem id. No mask means all bits.
- `IOPCIPrimaryMatch`: the same, primary id only. `IOPCISecondaryMatch`: subsystem id only.
- `IOPCIClassMatch`: `0xCCSSPP00[&0xMASK]` against the class code. No mask is treated as `0xffffff00`.
- When a personality has several of these keys, all of them have to match.

The mask-less default for class matches is an assumption. Subsystem ids are only used when you supply them.

## Verdicts and compat.json

`data/compat.json` is what installers fetch (`https://raw.githubusercontent.com/summythq/anathema-hwdb/main/data/compat.json`). Each device gets one of:

- `supported`: verified working on real hardware (a hand-entered `result: "works"` in status.json). Nothing earns this from a kext match alone.
- `partial`: works with caveats, for example only with the network opt-in.
- `untested`: a driver is in the kernel collection but nothing is verified on hardware.
- `unsupported`: nothing in the collection drives it, or only an experimental build does.

The file has `pci` (`vvvv:dddd`), `usb` (`vid:pid`), `classes` (generic PCI class rules, most specific first) and `cpu` rules. A kext matching does not mean it works, and the verdicts say so: almost everything is `untested` until someone reports.

In Rust (the library builds for Windows msvc and gnu, no unix-only dependencies):

```rust
use anathema_hwdb::{compat, Compat, Db, Detected, MachineInfo};

let c = compat::build(&Db::embedded());              // or Compat::from_json(&fetched_compat_json)
let parts = c.verdicts(&[
    Detected::Cpu { vendor: "GenuineIntel".into(), family: 6, model: 0x3c, name: None },
    Detected::Pci { vendor: 0x8086, device: 0x15b8, subsys: None, class: Some("020000".into()), name: None },
    Detected::Usb { vid: 0x0bda, pid: 0x8153, name: None },
]);
let url = compat::issue_url(compat::REPO_URL, &MachineInfo::default(), &parts);
```

`issue_url` opens the "Hardware report" issue template with the machine, CPU and device-id fields filled in. The result, what you tested and the logs are left for the person to write.

## Report a result

Open an issue with the "Hardware report" template: machine, board, CPU, the device and its ids, what you tested, the result, and logs. Say what you actually observed. "Detected" and "works" are different results, and so are "works in the installer" and "works for a week".

## Regenerate the data

You need the macOS 27.3 26C5056a KDK extensions on disk (not included, they come from Apple) and a checkout of the Anathema repo for our own kexts:

```
cargo run -p hwdb -- gen --kdk-root ~/path/to/kdk --own ~/path/to/anathema/tools/m27/kext
```

`--kdk-root` must contain `k_26C5056a/kdk_files/System/Library/Extensions` (or pass `--ext DIR` for the extensions directory itself). Only that kit is read. `data/kc-roots.txt` is a copy of core's `tools/kc-roots.txt`; update it together with `EXTRA_ROOTS`, `OWN_ROOTS` and `NET_ROOTS` at the top of `crates/hwdb/src/gen.rs` when core's kernel collection changes. Output is sorted and deterministic, so a diff shows only real changes. Dependencies are resolved over `OSBundleLibraries` (the `_x86_64` variant when present).

`gen` also rebuilds `compat.json`; `hwdb compat` rebuilds only that. `hwdb gen --thirdparty KEXT_DIR` refreshes the ids in thirdparty.json from the built third-party kexts first.

Tests:

```
cargo test
```

## License

MIT, see `LICENSE`.
