//! Readers for `lspci -nn[v]`, Windows hardware ids, `ioreg -r -c IOPCIDevice -l -w0` and plain `vvvv:dddd` lists.

use crate::matching::Device;
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

struct Res {
    lspci_head: Regex,
    lspci_ids: Regex,
    lspci_class: Regex,
    lspci_n_class: Regex,
    progif: Regex,
    win_ven: Regex,
    win_sub: Regex,
    win_cc: Regex,
    ioreg_node: Regex,
    ioreg_data: Regex,
    plain: Regex,
    subsystem: Regex,
    label_tail: Regex,
}

fn res() -> &'static Res {
    static R: OnceLock<Res> = OnceLock::new();
    R.get_or_init(|| Res {
        lspci_head: Regex::new(r"^(?P<slot>(?:[0-9a-fA-F]{4}:)?[0-9a-fA-F]{2}:[0-9a-fA-F]{2}\.[0-7])\s+(?P<rest>.*)$").unwrap(),
        lspci_ids: Regex::new(r"\[([0-9a-fA-F]{4}):([0-9a-fA-F]{4})\]").unwrap(),
        lspci_class: Regex::new(r"\[([0-9a-fA-F]{4})\]:").unwrap(),
        lspci_n_class: Regex::new(r"^([0-9a-fA-F]{4}):\s+([0-9a-fA-F]{4}):([0-9a-fA-F]{4})").unwrap(),
        progif: Regex::new(r"prog-if\s+([0-9a-fA-F]{2})").unwrap(),
        win_ven: Regex::new(r"PCI\\VEN_([0-9A-Fa-f]{4})&DEV_([0-9A-Fa-f]{4})").unwrap(),
        win_sub: Regex::new(r"&SUBSYS_([0-9A-Fa-f]{8})").unwrap(),
        win_cc: Regex::new(r"&CC_([0-9A-Fa-f]{4,6})").unwrap(),
        ioreg_node: Regex::new(r"^(?P<prefix>[\s|]*)\+-o\s+(?P<name>.+?)\s+<class\s+(?P<cls>[^,>\s]+)").unwrap(),
        ioreg_data: Regex::new(r#"^[\s|]*"([^"]+)"\s*=\s*<([0-9a-fA-F]+)>\s*$"#).unwrap(),
        plain: Regex::new(r"^\s*([0-9a-fA-F]{4}):([0-9a-fA-F]{4})(?:\s+class[= ]([0-9a-fA-F]{4,6}))?\s*$").unwrap(),
        subsystem: Regex::new(r"^\s+Subsystem:.*\[([0-9a-fA-F]{4}):([0-9a-fA-F]{4})\]\s*$").unwrap(),
        label_tail: Regex::new(r"\s*\[[0-9a-fA-F]{4}:[0-9a-fA-F]{4}\].*$").unwrap(),
    })
}

/// ioreg data like `6b100000` is little-endian bytes. None if the hex is malformed.
fn le_value(hex: &str) -> Option<u64> {
    if hex.len() % 2 != 0 {
        return None;
    }
    let mut v: u64 = 0;
    for (i, chunk) in hex.as_bytes().chunks(2).enumerate() {
        let b = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
        if i < 8 {
            v |= (b as u64) << (8 * i);
        }
    }
    Some(v)
}

struct Node {
    depth: usize,
    name: String,
    cls: String,
    props: HashMap<String, String>,
}

fn parse_ioreg(text: &str) -> Vec<Device> {
    let r = res();
    let mut nodes: Vec<Node> = Vec::new();
    for line in text.lines() {
        if let Some(m) = r.ioreg_node.captures(line) {
            nodes.push(Node {
                depth: m["prefix"].chars().count(),
                name: m["name"].to_string(),
                cls: m["cls"].to_string(),
                props: HashMap::new(),
            });
            continue;
        }
        if let Some(m) = r.ioreg_data.captures(line) {
            if let Some(n) = nodes.last_mut() {
                n.props.insert(m[1].to_string(), m[2].to_string());
            }
        }
    }
    let mut devs = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        let p = &n.props;
        if n.cls != "IOPCIDevice" || !p.contains_key("vendor-id") || !p.contains_key("device-id") {
            continue;
        }
        let build = || -> Option<Device> {
            let mut dev = Device { label: n.name.clone(), ..Default::default() };
            dev.vendor = (le_value(&p["vendor-id"])? & 0xFFFF) as u32;
            dev.device = (le_value(&p["device-id"])? & 0xFFFF) as u32;
            if let Some(c) = p.get("class-code") {
                dev.cls = format!("{:06x}", le_value(c)? & 0xFF_FFFF);
            }
            if let (Some(sv), Some(sd)) = (p.get("subsystem-vendor-id"), p.get("subsystem-id")) {
                dev.subsys = Some((((le_value(sd)? & 0xFFFF) << 16) | (le_value(sv)? & 0xFFFF)) as u32);
            }
            if let Some(rv) = p.get("revision-id") {
                dev.rev = Some((le_value(rv)? & 0xFF) as u32);
            }
            Some(dev)
        };
        let Some(mut dev) = build() else { continue };
        dev.attached = Some("none".into());
        let mut child_depth: Option<usize> = None;
        for c in &nodes[i + 1..] {
            if c.depth <= n.depth {
                break;
            }
            let cd = *child_depth.get_or_insert(c.depth);
            if c.depth == cd && c.cls != "IOPCIDevice" {
                dev.attached = Some(if c.cls == "IOUserService" || c.cls == "IOService" { c.name.clone() } else { c.cls.clone() });
                break;
            }
        }
        devs.push(dev);
    }
    devs
}

pub fn parse(text: &str) -> Vec<Device> {
    if text.contains("<class IOPCIDevice") {
        return parse_ioreg(text);
    }
    let r = res();
    let mut devs: Vec<Device> = Vec::new();
    let mut cur: Option<usize> = None;
    let mut win: HashMap<(u32, u32), usize> = HashMap::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(m) = r.win_ven.captures(line) {
            let v = u32::from_str_radix(&m[1], 16).unwrap();
            let d = u32::from_str_radix(&m[2], 16).unwrap();
            let idx = *win.entry((v, d)).or_insert_with(|| {
                devs.push(Device { vendor: v, device: d, label: format!("PCI\\VEN_{v:04X}&DEV_{d:04X}"), ..Default::default() });
                devs.len() - 1
            });
            if let Some(s) = r.win_sub.captures(line) {
                devs[idx].subsys = u32::from_str_radix(&s[1], 16).ok();
            }
            if let Some(c) = r.win_cc.captures(line) {
                if c[1].len() > devs[idx].cls.len() {
                    devs[idx].cls = c[1].to_lowercase();
                }
            }
            cur = None;
            continue;
        }
        if line.starts_with([' ', '\t']) && cur.is_some() {
            if let Some(s) = r.subsystem.captures(line) {
                let sv = u32::from_str_radix(&s[1], 16).unwrap();
                let sd = u32::from_str_radix(&s[2], 16).unwrap();
                devs[cur.unwrap()].subsys = Some((sd << 16) | sv);
            }
            continue;
        }
        if let Some(m) = r.lspci_head.captures(line) {
            let rest = m.name("rest").unwrap().as_str();
            let slot = m.name("slot").unwrap().as_str();
            let mut dev = Device { label: slot.to_string(), ..Default::default() };
            if let Some(n) = r.lspci_n_class.captures(rest) {
                // lspci -n: "0200: 10ec:8168 (rev 15)"
                dev.cls = n[1].to_lowercase();
                dev.vendor = u32::from_str_radix(&n[2], 16).unwrap();
                dev.device = u32::from_str_radix(&n[3], 16).unwrap();
            } else {
                let ids: Vec<_> = r.lspci_ids.captures_iter(rest).collect();
                let Some(last) = ids.last() else {
                    cur = None;
                    continue;
                };
                dev.vendor = u32::from_str_radix(&last[1], 16).unwrap();
                dev.device = u32::from_str_radix(&last[2], 16).unwrap();
                if let Some(c) = r.lspci_class.captures(rest) {
                    dev.cls = c[1].to_lowercase();
                }
                let tail = rest.split_once("]: ").map(|x| x.1).unwrap_or(rest);
                dev.label = format!("{} {}", slot, r.label_tail.replace(tail, ""));
            }
            if let Some(p) = r.progif.captures(rest) {
                if dev.cls.len() == 4 {
                    dev.cls.push_str(&p[1].to_lowercase());
                }
            }
            devs.push(dev);
            cur = Some(devs.len() - 1);
            continue;
        }
        if let Some(m) = r.plain.captures(line) {
            let mut dev = Device { label: format!("{}:{}", m[1].to_lowercase(), m[2].to_lowercase()), ..Default::default() };
            dev.vendor = u32::from_str_radix(&m[1], 16).unwrap();
            dev.device = u32::from_str_radix(&m[2], 16).unwrap();
            if let Some(c) = m.get(3) {
                dev.cls = c.as_str().to_lowercase();
            }
            devs.push(dev);
            cur = Some(devs.len() - 1);
        }
    }
    devs
}
