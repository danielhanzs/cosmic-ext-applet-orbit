// SPDX-License-Identifier: GPL-3.0-only

//! How busy the machine is: the processor, the memory, the network, read
//! from /proc. Counters come as totals; the rates are two reads apart.

use std::{
    path::{Path, PathBuf},
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub at: Instant,
    /// Processor time busy, and in all, since boot.
    cpu: (u64, u64),
    /// Memory in use and in all, in kB.
    pub memory: (u64, u64),
    /// Swap in use and in all, in kB (None if no swap).
    pub swap: Option<(u64, u64)>,
    /// System uptime in seconds, from /proc/uptime.
    pub uptime_secs: Option<u64>,
    /// 1, 5 and 15 minute load averages, from /proc/loadavg.
    pub load_avg: Option<(f32, f32, f32)>,
    /// Bytes received and sent, since boot, on the real interfaces.
    network: (u64, u64),
}

/// What changed between two samples.
#[derive(Debug, Clone, Copy, Default)]
pub struct Load {
    /// 0..1
    pub cpu: f32,
    /// Bytes a second, down and up.
    pub down: f64,
    pub up: f64,
}

pub async fn sample() -> Option<Sample> {
    let stat = tokio::fs::read_to_string("/proc/stat").await.ok()?;
    let meminfo = tokio::fs::read_to_string("/proc/meminfo").await.ok()?;
    let uptime_text = tokio::fs::read_to_string("/proc/uptime").await.ok();
    let loadavg_text = tokio::fs::read_to_string("/proc/loadavg").await.ok();
    // Outside a sandbox read /proc/net/dev directly; in Flatpak ask the host.
    let net_text = if crate::host::in_flatpak() {
        let out = crate::host::command("cat").arg("/proc/net/dev").kill_on_drop(true).output().await.ok()?;
        String::from_utf8_lossy(&out.stdout).into_owned()
    } else {
        tokio::fs::read_to_string("/proc/net/dev").await.ok()?
    };
    Some(Sample {
        at: Instant::now(),
        cpu: cpu(&stat)?,
        memory: memory(&meminfo)?,
        swap: swap(&meminfo),
        uptime_secs: uptime_text.as_deref().and_then(uptime),
        load_avg: loadavg_text.as_deref().and_then(load_avg),
        network: network(&net_text),
    })
}

impl Sample {
    pub fn since(&self, before: &Sample) -> Load {
        let (busy, all) = (self.cpu.0.saturating_sub(before.cpu.0), self.cpu.1.saturating_sub(before.cpu.1));
        let secs = self.at.duration_since(before.at).as_secs_f64().max(0.1);
        Load {
            cpu: if all == 0 { 0.0 } else { busy as f32 / all as f32 },
            down: self.network.0.saturating_sub(before.network.0) as f64 / secs,
            up: self.network.1.saturating_sub(before.network.1) as f64 / secs,
        }
    }
}

/// "cpu  user nice system idle iowait irq softirq steal …"
fn cpu(stat: &str) -> Option<(u64, u64)> {
    let fields: Vec<u64> = stat.lines().next()?.split_whitespace().skip(1).filter_map(|f| f.parse().ok()).collect();
    let all: u64 = fields.iter().take(8).sum();
    let idle = fields.get(3)? + fields.get(4).unwrap_or(&0);
    Some((all - idle, all))
}

fn meminfo_field(meminfo: &str, name: &str) -> Option<u64> {
    meminfo.lines().find_map(|l| l.strip_prefix(name)?.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
}

fn memory(meminfo: &str) -> Option<(u64, u64)> {
    let total = meminfo_field(meminfo, "MemTotal:")?;
    Some((total.saturating_sub(meminfo_field(meminfo, "MemAvailable:")?), total))
}

fn swap(meminfo: &str) -> Option<(u64, u64)> {
    let total = meminfo_field(meminfo, "SwapTotal:")?;
    if total == 0 {
        return None;
    }
    let free = meminfo_field(meminfo, "SwapFree:")?;
    Some((total.saturating_sub(free), total))
}

/// Parses whole uptime seconds from `/proc/uptime` ("12345.67 98765.43").
fn uptime(text: &str) -> Option<u64> {
    let secs: f64 = text.split_whitespace().next()?.parse().ok()?;
    (secs.is_finite() && secs >= 0.0).then(|| secs as u64)
}

/// Parses 1, 5, and 15 minute load averages from `/proc/loadavg`.
fn load_avg(text: &str) -> Option<(f32, f32, f32)> {
    let mut f = text.split_whitespace();
    let (a, b, c) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?, f.next()?.parse().ok()?);
    Some((a, b, c))
}

/// "2d 4h", "3h 15m", "42m"
pub fn format_uptime(secs: u64) -> String {
    let mins = secs / 60;
    let days = mins / (24 * 60);
    let hours = (mins / 60) % 24;
    let rem_mins = mins % 60;
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {rem_mins}m")
    } else {
        format!("{rem_mins}m")
    }
}

/// Summed over the interfaces, but loopback and the virtual ones that
/// would count the same bytes twice.
fn network(dev: &str) -> (u64, u64) {
    dev.lines()
        .skip(2)
        .filter_map(|line| {
            let (name, counters) = line.split_once(':')?;
            let name = name.trim();
            if name == "lo" || ["veth", "docker", "br-", "virbr", "tun", "tap", "wg"].iter().any(|p| name.starts_with(p)) {
                return None;
            }
            let fields: Vec<u64> = counters.split_whitespace().filter_map(|f| f.parse().ok()).collect();
            Some((*fields.first()?, *fields.get(8)?))
        })
        .fold((0, 0), |(rx, tx), (r, t)| (rx + r, tx + t))
}

/// The network's counters alone (bytes received and sent since boot), and
/// when they were read: for the panel's speed, read all the while, so
/// without starting a program for it outside a sandbox.
pub type Traffic = (Instant, (u64, u64));

pub async fn traffic() -> Option<Traffic> {
    let dev = if crate::host::in_flatpak() {
        let out = crate::host::command("cat").arg("/proc/net/dev").output().await.ok()?;
        String::from_utf8_lossy(&out.stdout).into_owned()
    } else {
        tokio::fs::read_to_string("/proc/net/dev").await.ok()?
    };
    Some((Instant::now(), network(&dev)))
}

/// Bytes a second, down and up, between two such reads.
pub fn speed((before, (was_down, was_up)): Traffic, (at, (down, up)): Traffic) -> (f64, f64) {
    let secs = at.duration_since(before).as_secs_f64().max(0.1);
    (down.saturating_sub(was_down) as f64 / secs, up.saturating_sub(was_up) as f64 / secs)
}

/// Temperatures in °C and how busy the graphics cards are, where the
/// machine tells.
#[derive(Debug, Clone, Default)]
pub struct Sensors {
    pub cpu_temp: Option<f32>,
    /// Each card with something to tell, in the order the system numbers them.
    pub gpus: Vec<Gpu>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gpu {
    /// Its maker: "AMD", "NVIDIA", "Intel".
    pub name: &'static str,
    pub temp: Option<f32>,
    /// 0..1
    pub busy: Option<f32>,
    /// Powered down by the system (a laptop's discrete card at rest): not
    /// read, as reading would wake it.
    pub asleep: bool,
}

/// Where the readings are, looked for once: the hwmon numbers stay put
/// until the next boot.
#[derive(Default)]
struct Places {
    cpu: Option<PathBuf>,
    cards: Vec<Card>,
}

struct Card {
    name: &'static str,
    /// Its PCI address, "0000:01:00.0": what nvidia-smi names it by.
    pci: String,
    temp: Option<PathBuf>,
    busy: Option<PathBuf>,
    /// Its power state: "suspended" while asleep.
    status: PathBuf,
    /// NVIDIA's own driver tells sysfs nothing: asked through nvidia-smi.
    smi: bool,
}

static PLACES: LazyLock<Places> = LazyLock::new(places);
/// Set once nvidia-smi fails: not asked again.
static NO_SMI: AtomicBool = AtomicBool::new(false);

fn places() -> Places {
    let mut found = Places::default();
    let dirs = |at: &Path| std::fs::read_dir(at).into_iter().flatten().flatten().map(|e| e.path());
    for dir in dirs(Path::new("/sys/class/hwmon")) {
        match std::fs::read_to_string(dir.join("name")).unwrap_or_default().trim() {
            "coretemp" | "k10temp" | "zenpower" if found.cpu.is_none() => found.cpu = labelled(&dir, &["Package id 0", "Tdie", "Tctl"]),
            _ => {}
        }
    }
    if found.cpu.is_none() {
        found.cpu = dirs(Path::new("/sys/class/thermal"))
            .find(|z| std::fs::read_to_string(z.join("type")).is_ok_and(|t| t.trim() == "x86_pkg_temp"))
            .map(|z| z.join("temp"));
    }
    // card0, card1: not their outputs (card1-eDP-1).
    let card = |c: &PathBuf| c.file_name().is_some_and(|n| n.to_string_lossy().starts_with("card") && !n.to_string_lossy().contains('-'));
    let mut cards: Vec<PathBuf> = dirs(Path::new("/sys/class/drm")).filter(card).collect();
    cards.sort_by_key(|c| c.file_name().and_then(|n| n.to_str()?.strip_prefix("card")?.parse::<u32>().ok()));
    for card in cards {
        let device = card.join("device");
        let vendor = std::fs::read_to_string(device.join("vendor")).unwrap_or_default();
        let temp = dirs(&device.join("hwmon")).find_map(|h| labelled(&h, &["edge", "junction"]).or_else(|| Some(h.join("temp1_input")).filter(|t| t.exists())));
        let busy = Some(device.join("gpu_busy_percent")).filter(|b| b.exists());
        let smi = vendor.trim() == "0x10de" && temp.is_none() && busy.is_none();
        if temp.is_none() && busy.is_none() && !smi {
            continue;
        }
        found.cards.push(Card {
            name: match vendor.trim() {
                "0x1002" => "AMD",
                "0x10de" => "NVIDIA",
                "0x8086" => "Intel",
                _ => "GPU",
            },
            pci: std::fs::canonicalize(&device).ok().and_then(|d| Some(d.file_name()?.to_string_lossy().into_owned())).unwrap_or_default(),
            temp,
            busy,
            status: device.join("power/runtime_status"),
            smi,
        });
    }
    found
}

/// The first of `labels` a hwmon has: its reading's file.
fn labelled(dir: &Path, labels: &[&str]) -> Option<PathBuf> {
    let named: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().into_string().ok()?;
            let input = file.strip_suffix("_label")?.to_string() + "_input";
            Some((std::fs::read_to_string(e.path()).ok()?.trim().to_string(), dir.join(input)))
        })
        .collect();
    labels.iter().find_map(|l| named.iter().find(|(n, _)| n == l).map(|(_, p)| p.clone()))
}

pub async fn sensors() -> Sensors {
    // Sysfs reads can block briefly in kernel drivers: run off SingleThreadExecutor.
    let (mut s, ask_nvidia) = tokio::task::spawn_blocking(|| {
        let p = &*PLACES;
        let read = |path: &Option<PathBuf>| path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()?.trim().parse::<f32>().ok());
        let mut ask_nvidia = false;
        let gpus = p
            .cards
            .iter()
            .map(|c| {
                // Asking a sleeping card would wake it, and spend the battery.
                let asleep = std::fs::read_to_string(&c.status).is_ok_and(|st| st.trim() == "suspended");
                ask_nvidia |= c.smi && !asleep;
                let (temp, busy) = if asleep { (None, None) } else { (read(&c.temp).map(|t| t / 1000.0), read(&c.busy).map(|b| b / 100.0)) };
                Gpu { name: c.name, temp, busy, asleep }
            })
            .collect();
        (Sensors { cpu_temp: read(&p.cpu).map(|t| t / 1000.0), gpus }, ask_nvidia && !NO_SMI.load(Ordering::Relaxed))
    })
    .await
    .unwrap_or_default();
    if ask_nvidia {
        let args = ["--query-gpu=pci.bus_id,temperature.gpu,utilization.gpu", "--format=csv,noheader,nounits"];
        let read = crate::host::output("nvidia-smi", &args, 2).await.ok().map(|out| nvidia(&out)).unwrap_or_default();
        if read.is_empty() {
            // ponytail: one failure (or timeout) stops asking until a restart.
            NO_SMI.store(true, Ordering::Relaxed);
        }
        for (gpu, card) in s.gpus.iter_mut().zip(&PLACES.cards).filter(|(g, c)| c.smi && !g.asleep) {
            if let Some(&(_, temp, busy)) = read.iter().find(|(bus, ..)| same_bus(bus, &card.pci)) {
                (gpu.temp, gpu.busy) = (Some(temp), Some(busy));
            }
        }
    }
    s
}

/// "00000000:01:00.0, 59, 7" a line: each card's PCI address, °C and
/// percent busy.
fn nvidia(out: &str) -> Vec<(String, f32, f32)> {
    out.lines()
        .filter_map(|line| {
            let mut parts = line.split(',').map(str::trim);
            let (bus, temp, busy) = (parts.next()?, parts.next()?, parts.next()?);
            Some((bus.to_string(), temp.parse().ok()?, busy.parse::<f32>().ok()? / 100.0))
        })
        .collect()
}

/// Whether two PCI addresses are the same card: nvidia-smi writes the
/// domain with eight digits and in capitals, sysfs with four.
fn same_bus(a: &str, b: &str) -> bool {
    let split = |s: &str| s.split_once(':').and_then(|(domain, rest)| Some((u32::from_str_radix(domain, 16).ok()?, rest.to_ascii_lowercase())));
    split(a).is_some_and(|a| split(b) == Some(a))
}

/// "66 °C", or °F where the region reads that.
pub fn degrees(celsius: f32, fahrenheit: bool) -> String {
    if fahrenheit { format!("{:.0} °F", celsius * 9.0 / 5.0 + 32.0) } else { format!("{celsius:.0} °C") }
}

/// A filesystem: where it's mounted, kB used and in all.
#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    pub mount: String,
    pub used: u64,
    pub total: u64,
}

impl Disk {
    /// True when usage is at or above 90%.
    pub fn high(&self) -> bool {
        self.total > 0 && (self.used as f64 / self.total as f64) >= 0.90
    }
}

/// The root's, and the home's if it's another filesystem. From the host's
/// df: a sandbox's / is its own.
pub async fn disks() -> Vec<Disk> {
    crate::host::output("env", &["LC_ALL=C", "df", "-P", "-k", "/", "/home"], 3)
        .await
        .map(|out| df(&out))
        .unwrap_or_default()
}

/// "Filesystem 1024-blocks Used Available Capacity Mounted on", then a
/// line each; one per filesystem.
fn df(out: &str) -> Vec<Disk> {
    let mut seen = Vec::new();
    let mut disks = Vec::new();
    for line in out.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let (Some(source), Some(used), Some(free), Some(mount)) = (f.first(), f.get(2), f.get(3), f.get(5)) else { continue };
        let (Ok(used), Ok(free)) = (used.parse::<u64>(), free.parse::<u64>()) else { continue };
        // Btrfs subvolumes share one device, and its space.
        if seen.contains(source) {
            continue;
        }
        seen.push(*source);
        // As df's own percent: the part reserved for root left out.
        disks.push(Disk { mount: mount.to_string(), used, total: used + free });
    }
    disks
}

/// "1.2 MB/s", "340 kB/s"
pub fn rate(bytes: f64) -> String {
    match bytes {
        b if b >= 1e6 => format!("{:.1} MB/s", b / 1e6),
        b if b >= 1e3 => format!("{:.0} kB/s", b / 1e3),
        b => format!("{b:.0} B/s"),
    }
}

/// "1.2M", "85K", "0B": bytes a second in four characters at most, for the
/// panel. A decimal only under ten; never "1000K" or "10.0K".
pub fn short_rate(bytes: f64) -> String {
    // NaN and what's below nothing: nothing.
    let mut value = bytes.max(0.0);
    let mut unit = 0;
    while value >= 999.5 && unit < 4 {
        value /= 1000.0;
        unit += 1;
    }
    let letter = ["B", "K", "M", "G", "T"][unit];
    if unit > 0 && value < 9.95 { format!("{value:.1}{letter}") } else { format!("{value:.0}{letter}") }
}

/// "5.2 / 15.6 GiB" (from kB)
pub fn gigabytes((used, total): (u64, u64)) -> String {
    format!("{:.1} / {:.1} GiB", used as f64 / 1048576.0, total as f64 / 1048576.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_proc() {
        assert_eq!(cpu("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3"), Some((150, 1000)));
        assert_eq!(memory("MemTotal:       16000000 kB\nMemFree: 1 kB\nMemAvailable:   10000000 kB\n"), Some((6000000, 16000000)));
        let dev = "Inter-|   Receive\n face |bytes\n    lo: 500 1 0 0 0 0 0 0 500 1 0 0 0 0 0 0\n\
                   wlp2s0: 1000 10 0 0 0 0 0 0 200 5 0 0 0 0 0 0\n docker0: 9 9 0 0 0 0 0 0 9 9 0 0 0 0 0 0\n";
        assert_eq!(network(dev), (1000, 200));
        assert_eq!(rate(1_234_567.0), "1.2 MB/s");
        assert_eq!(rate(340_000.0), "340 kB/s");
    }

    #[test]
    fn short_rates_stay_four_characters() {
        let shown: Vec<String> = [0.0, 999.0, 1000.0, 12_345.0, 1_234_567.0, 123_456_789.0].into_iter().map(short_rate).collect();
        assert_eq!(shown, ["0B", "999B", "1.0K", "12K", "1.2M", "123M"]);
        // Where rounding would add a character: the next step instead.
        assert_eq!((short_rate(999.7), short_rate(9_960.0), short_rate(999_600.0)), ("1.0K".into(), "10K".into(), "1.0M".into()));
        assert_eq!((short_rate(f64::NAN), short_rate(-5.0)), ("0B".into(), "0B".into()));
        let start = Instant::now();
        let later = start + std::time::Duration::from_secs(2);
        assert_eq!(speed((start, (1000, 500)), (later, (5000, 500))), (2000.0, 0.0));
        // An interface gone, its bytes with it: nothing, not a negative speed.
        assert_eq!(speed((start, (1000, 500)), (later, (10, 0))), (0.0, 0.0));
    }

    #[test]
    fn reads_sensors_and_disks() {
        assert_eq!(nvidia("00000000:01:00.0, 59, 7\n"), vec![("00000000:01:00.0".into(), 59.0, 0.07)]);
        assert_eq!(nvidia("00000000:01:00.0, [N/A], [N/A]"), vec![]);
        assert!(same_bus("00000000:01:00.0", "0000:01:00.0"));
        assert!(same_bus("00000000:0A:00.0", "0000:0a:00.0"));
        assert!(!same_bus("00000000:02:00.0", "0000:01:00.0"));
        assert!(!same_bus("", ""));
        assert_eq!(degrees(20.0, true), "68 °F");
        let out = "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
                   /dev/nvme0n1p3 1000 600 300 67% /\n/dev/nvme0n1p3 1000 600 300 67% /\n/dev/sda1 50 10 40 20% /home\n";
        assert_eq!(df(out), vec![Disk { mount: "/".into(), used: 600, total: 900 }, Disk { mount: "/home".into(), used: 10, total: 50 }]);
        assert!(Disk { mount: "/".into(), used: 90, total: 100 }.high());
        assert!(!Disk { mount: "/".into(), used: 89, total: 100 }.high());
        assert!(!Disk { mount: "/".into(), used: 0, total: 0 }.high());
    }

    #[test]
    fn reads_swap_uptime_and_loadavg() {
        let mem = "MemTotal: 16000000 kB\nMemAvailable: 10000000 kB\nSwapTotal: 8000000 kB\nSwapFree: 6000000 kB\n";
        assert_eq!(swap(mem), Some((2000000, 8000000)));
        assert_eq!(swap("SwapTotal: 0 kB\nSwapFree: 0 kB\n"), None);
        assert_eq!(uptime("7325.45 14000.00\n"), Some(7325));
        assert_eq!(uptime("bad"), None);
        assert_eq!(load_avg("0.42 0.38 0.31 2/512 12345\n"), Some((0.42, 0.38, 0.31)));
        assert_eq!(load_avg(""), None);
        assert_eq!(format_uptime(42 * 60), "42m");
        assert_eq!(format_uptime(3 * 3600 + 15 * 60), "3h 15m");
        assert_eq!(format_uptime(2 * 86400 + 4 * 3600), "2d 4h");
    }
}
