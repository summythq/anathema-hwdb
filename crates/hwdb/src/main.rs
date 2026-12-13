//! hwdb: `gen` rebuilds data/ from the 27.3 KDK, `check` reads your hardware ids against it.

mod gen;

use anathema_hwdb::compat::{self, Detected, MachineInfo};
use anathema_hwdb::{parse, report, Db};
use std::io::Read;
use std::path::PathBuf;

const USAGE: &str = "usage:
  hwdb check [--data DIR] [--verdicts] [--issue] [FILE...]    read lspci/Windows/ioreg/plain ids (stdin if no FILE)
  hwdb gen --kdk-root DIR | --ext DIR  [--own DIR] [--kc-roots FILE] [--out DIR] [--thirdparty KEXT_DIR]
  hwdb compat [--out DIR]                                      rebuild data/compat.json from the other data files

check prints the matches per device. --verdicts adds the per-part verdict installers show, --issue prints a prefilled
'add my hardware' issue URL. gen needs the macOS 27.3 26C5056a KDK (not included) and reads only that kit.
A kext matching a device does not mean it works.";

fn arg_val(args: &mut Vec<String>, name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.remove(i);
    if i < args.len() { Some(args.remove(i)) } else { None }
}

fn flag(args: &mut Vec<String>, name: &str) -> bool {
    match args.iter().position(|a| a == name) {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        println!("{USAGE}");
        return;
    }
    let cmd = args.remove(0);
    let code = match cmd.as_str() {
        "check" => check(args),
        "gen" => gen_cmd(args),
        "compat" => {
            let out = PathBuf::from(arg_val(&mut args, "--out").unwrap_or_else(|| "data".into()));
            gen::compat_only(&out).map(|_| 0)
        }
        _ => Err(format!("unknown command {cmd}\n{USAGE}")),
    };
    match code {
        Ok(c) => std::process::exit(c),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    }
}

fn gen_cmd(mut args: Vec<String>) -> Result<i32, String> {
    let out = PathBuf::from(arg_val(&mut args, "--out").unwrap_or_else(|| "data".into()));
    let third = arg_val(&mut args, "--thirdparty").map(PathBuf::from);
    if let Some(t) = &third {
        gen::thirdparty(&out, t)?;
    }
    let o = gen::Opts {
        kdk_root: arg_val(&mut args, "--kdk-root").map(PathBuf::from),
        ext: arg_val(&mut args, "--ext").map(PathBuf::from),
        own: arg_val(&mut args, "--own").map(PathBuf::from),
        kc_roots: PathBuf::from(arg_val(&mut args, "--kc-roots").unwrap_or_else(|| "data/kc-roots.txt".into())),
        out,
    };
    if !args.is_empty() {
        return Err(format!("unexpected arguments: {}\n{USAGE}", args.join(" ")));
    }
    gen::run(&o)?;
    Ok(0)
}

fn check(mut args: Vec<String>) -> Result<i32, String> {
    let data = arg_val(&mut args, "--data");
    let verdicts = flag(&mut args, "--verdicts");
    let issue = flag(&mut args, "--issue");
    let db = match data {
        Some(d) => gen::read_db(&PathBuf::from(d))?,
        None => Db::embedded(),
    };
    let text = if args.is_empty() {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).map_err(|e| e.to_string())?;
        s
    } else {
        let mut s = String::new();
        for f in &args {
            let b = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
            s.push_str(&String::from_utf8_lossy(&b));
            s.push('\n');
        }
        s
    };
    let devs = parse::parse(&text);
    if devs.is_empty() {
        eprintln!("no PCI devices recognised in the input");
        return Ok(1);
    }
    print!("{}", report::report(&devs, &db));
    if verdicts || issue {
        let c = compat::build(&db);
        let det: Vec<Detected> = devs
            .iter()
            .map(|d| Detected::Pci { vendor: d.vendor as u16, device: d.device as u16, subsys: d.subsys, class: if d.cls.is_empty() { None } else { Some(d.cls.clone()) }, name: Some(d.label.replace(&d.key(), "").trim().to_string()) })
            .collect();
        let pv = c.verdicts(&det);
        if verdicts {
            println!("verdicts");
            for p in &pv {
                println!("  {}  {}  {}{}", p.id, p.verdict.as_str(), p.note, p.kext.as_ref().map(|k| format!(" [{k}]")).unwrap_or_default());
            }
        }
        if issue {
            println!("\nadd my hardware: {}", compat::issue_url(compat::REPO_URL, &MachineInfo::default(), &pv));
        }
    }
    Ok(0)
}
