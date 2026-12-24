//! Pomocnik z uprawnieniami administratora.
//!
//! Interfejs działa zawsze jako zwykły użytkownik. Gdy potrzeba danych SMART,
//! tablicy DMI albo wyłączenia urządzenia, uruchamiamy ten sam program przez
//! `pkexec … --helper`. Pomocnik nie dotyka GTK, przyjmuje po jednym żądaniu JSON
//! w wierszu i wykonuje wyłącznie operacje z zamkniętej listy [`Request`].
//! Kończy się razem z oknem, bo zamyka się jego standardowe wejście.

use crate::sys::{self, devices, smbios, Root};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
pub enum Request {
    Smart { disk: String },
    Dmi,
    Rapl,
    PciEnable { addr: String },
    PciDisable { addr: String },
    Usb { dev: String, on: bool },
    Rescan,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Reply {
    Ok(Value),
    Err(String),
}

type Res = Result<Value, String>;

/// Powitanie wysyłane po uruchomieniu pomocnika.
const READY: &str = "ready";

// ---------------------------------------------------------------- strona root

fn valid_pci(a: &str) -> bool {
    let b = a.as_bytes();
    b.len() == 12
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b':',
            10 => *c == b'.',
            _ => c.is_ascii_hexdigit(),
        })
}

fn valid_usb(a: &str) -> bool {
    a.len() < 32
        && a.contains('-')
        && a.starts_with(|c: char| c.is_ascii_digit())
        && a.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | '.'))
        && !a.contains("..")
}

fn valid_disk(a: &str) -> bool {
    !a.is_empty()
        && a.len() < 32
        && a.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

fn write(p: impl AsRef<Path>, v: &str) -> Result<(), String> {
    fs::write(&p, v).map_err(|e| format!("{}: {e}", p.as_ref().display()))
}

/// `smartctl` dołączony obok programu, a w dalszej kolejności systemowy.
/// Zmiennej PATH celowo nie używamy, bo działamy tu jako root.
fn find_smartctl() -> Option<PathBuf> {
    let own = std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join("smartctl")));
    let system = [
        "/usr/sbin/smartctl",
        "/usr/bin/smartctl",
        "/sbin/smartctl",
        "/usr/local/sbin/smartctl",
        "/run/current-system/sw/bin/smartctl",
    ];
    own.into_iter()
        .chain(system.iter().map(PathBuf::from))
        .find(|p| p.exists())
}

fn smartctl(disk: &str, extra: &[&str]) -> Result<Value, String> {
    let bin = find_smartctl().ok_or("Brak programu smartctl. Zainstaluj pakiet smartmontools.")?;
    let out = Command::new(bin)
        .args(["-j", "-x"])
        .args(extra)
        .arg(format!("/dev/{disk}"))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    // Kod wyjścia smartctl koduje też stan dysku, więc liczy się sam JSON.
    serde_json::from_slice(&out.stdout).map_err(|_| "smartctl nie zwrócił danych".into())
}

/// Wykonuje żądanie. `root` jest parametrem wyłącznie na potrzeby testów.
pub fn handle(req: &Request, root: &Root) -> Res {
    match req {
        Request::Smart { disk } => {
            if !valid_disk(disk) || !root.path(&format!("/sys/block/{disk}")).exists() {
                return Err("Nieznany dysk".into());
            }
            if root.is_test() {
                let s = fs::read(root.path(&format!("/smart/{disk}.json")))
                    .map_err(|_| "Dysk nie udostępnia danych S.M.A.R.T.")?;
                return serde_json::from_slice(&s).map_err(|e| e.to_string());
            }
            let v = smartctl(disk, &[])?;
            // Część obudów USB wymaga jawnego trybu SAT.
            let empty = v.get("model_name").is_none() && v.get("scsi_model_name").is_none();
            if empty && disk.starts_with("sd") {
                if let Ok(s) = smartctl(disk, &["-d", "sat"]) {
                    if s.get("model_name").is_some() {
                        return Ok(s);
                    }
                }
            }
            Ok(v)
        }
        Request::Dmi => {
            let b = fs::read(root.path("/sys/firmware/dmi/tables/DMI"))
                .map_err(|_| "Ten komputer nie udostępnia tablic SMBIOS")?;
            Ok(json!(smbios::parse(&b)))
        }
        Request::Rapl => {
            let z: Vec<(String, f64)> = root
                .list("/sys/class/powercap")
                .iter()
                .filter(|p| sys::file_name(p).starts_with("intel-rapl:"))
                .filter_map(|p| Some((sys::file_name(p), sys::num(p.join("energy_uj"))?)))
                .collect();
            Ok(json!(z))
        }
        Request::PciDisable { addr } => {
            if !valid_pci(addr) {
                return Err("Nieprawidłowy adres PCI".into());
            }
            let dev = root.path(&format!("/sys/bus/pci/devices/{addr}"));
            let class = sys::hex(dev.join("class")).ok_or("Nie ma takiego urządzenia")?;
            // Ponowna kontrola po stronie uprzywilejowanej.
            if let devices::Toggle::Blocked(why) = devices::pci_toggle(class, addr) {
                return Err(why.into());
            }
            write(dev.join("driver/unbind"), addr)?;
            Ok(Value::Null)
        }
        Request::PciEnable { addr } => {
            if !valid_pci(addr) {
                return Err("Nieprawidłowy adres PCI".into());
            }
            let dev = root.path(&format!("/sys/bus/pci/devices/{addr}"));
            if !dev.exists() {
                return Err("Nie ma takiego urządzenia".into());
            }
            if let (Some(alias), false) = (sys::read(dev.join("modalias")), root.is_test()) {
                // „-b” respektuje czarną listę modułów ustawioną przez użytkownika.
                for bin in ["/usr/sbin/modprobe", "/sbin/modprobe", "/usr/bin/modprobe"] {
                    if Path::new(bin).exists() {
                        let _ = Command::new(bin).args(["-q", "-b", "--", &alias]).status();
                        break;
                    }
                }
            }
            write(root.path("/sys/bus/pci/drivers_probe"), addr)?;
            if !dev.join("driver").exists() {
                return Err("żaden dostępny sterownik nie przyjął urządzenia".into());
            }
            Ok(Value::Null)
        }
        Request::Usb { dev, on } => {
            if !valid_usb(dev) {
                return Err("Nieprawidłowy adres USB".into());
            }
            let p = root.path(&format!("/sys/bus/usb/devices/{dev}"));
            if !p.exists() {
                return Err("Nie ma takiego urządzenia".into());
            }
            if !on {
                if let devices::Toggle::Blocked(why) = devices::usb_toggle(&p, dev) {
                    return Err(why.into());
                }
            }
            write(p.join("authorized"), if *on { "1" } else { "0" })?;
            Ok(Value::Null)
        }
        Request::Rescan => {
            write(root.path("/sys/bus/pci/rescan"), "1")?;
            Ok(Value::Null)
        }
    }
}

/// Główna pętla pomocnika.
pub fn main() -> i32 {
    let root = Root::real();
    let mut out = std::io::stdout().lock();
    let mut say = |r: Reply| {
        serde_json::to_string(&r)
            .map_err(std::io::Error::other)
            .and_then(|s| writeln!(out, "{s}"))
            .and_then(|_| out.flush())
            .is_ok()
    };
    if !say(Reply::Ok(json!(READY))) {
        return 1;
    }
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let res = match serde_json::from_str::<Request>(&line) {
            Ok(r) => handle(&r, &root),
            Err(e) => Err(format!("Nieprawidłowe żądanie: {e}")),
        };
        let reply = match res {
            Ok(v) => Reply::Ok(v),
            Err(e) => Reply::Err(e),
        };
        if !say(reply) {
            break;
        }
    }
    0
}

// ---------------------------------------------------------- strona interfejsu

struct Conn {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Conn {
    fn read(&mut self) -> Res {
        let mut l = String::new();
        match self.stdout.read_line(&mut l) {
            Ok(n) if n > 0 => match serde_json::from_str(&l) {
                Ok(Reply::Ok(v)) => Ok(v),
                Ok(Reply::Err(e)) => Err(e),
                Err(e) => Err(e.to_string()),
            },
            _ => Err("Pomocnik zakończył działanie".into()),
        }
    }

    /// Czeka na powitanie, pomijając to, co wcześniej wypisze program startowy.
    fn wait_ready(&mut self) -> Result<(), String> {
        for _ in 0..200 {
            let mut l = String::new();
            match self.stdout.read_line(&mut l) {
                Ok(n) if n > 0 => {
                    if matches!(serde_json::from_str(&l), Ok(Reply::Ok(v)) if v == READY) {
                        return Ok(());
                    }
                }
                _ => break,
            }
        }
        Err("Nie udało się uruchomić pomocnika".into())
    }

    fn request(&mut self, r: &Request) -> Res {
        let s = serde_json::to_string(r).map_err(|e| e.to_string())?;
        writeln!(self.stdin, "{s}")
            .and_then(|_| self.stdin.flush())
            .map_err(|_| "Pomocnik zakończył działanie")?;
        self.read()
    }
}

enum State {
    Locked,
    Process(Conn),
    /// Dane testowe lub program uruchomiony od razu jako root.
    InProcess,
}

/// Program uruchamiany przez `pkexec`, zwykle on sam.
///
/// Pakiety montowane w przestrzeni użytkownika (FUSE) są niewidoczne dla
/// roota, więc mogą wskazać w `SPRZECIOR_HELPER` plik, który root otworzy.
fn helper_program() -> Result<PathBuf, String> {
    match std::env::var_os("SPRZECIOR_HELPER").map(PathBuf::from) {
        Some(p) if p.is_absolute() => Ok(p),
        _ => std::env::current_exe().map_err(|e| e.to_string()),
    }
}

/// Połączenie z pomocnikiem, bezpieczne do użycia z wielu wątków.
pub struct Client {
    root: Root,
    state: Mutex<State>,
    /// Osobno od blokady, bo okno z hasłem trzyma ją aż do odpowiedzi.
    unlocked: AtomicBool,
}

impl Client {
    pub fn new(root: Root) -> Self {
        Self {
            root,
            state: Mutex::new(State::Locked),
            unlocked: false.into(),
        }
    }

    pub fn unlocked(&self) -> bool {
        self.unlocked.load(Ordering::Relaxed)
    }

    /// Prosi o hasło i uruchamia pomocnika. Blokuje do odpowiedzi użytkownika.
    pub fn unlock(&self) -> Result<(), String> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(*st, State::Locked) {
            return Ok(());
        }
        let is_root = fs::metadata("/proc/self")
            .map(|m| std::os::unix::fs::MetadataExt::uid(&m) == 0)
            .unwrap_or(false);
        if self.root.is_test() || is_root {
            *st = State::InProcess;
            self.unlocked.store(true, Ordering::Relaxed);
            return Ok(());
        }
        let exe = helper_program()?;
        let mut child = Command::new("pkexec")
            .arg(exe)
            .arg("--helper")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| "Brak programu pkexec. Zainstaluj pakiet polkit.")?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("Nie udało się połączyć z pomocnikiem".into());
        };
        let mut c = Conn {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        };
        match c.wait_ready() {
            Ok(_) => {
                *st = State::Process(c);
                self.unlocked.store(true, Ordering::Relaxed);
                Ok(())
            }
            Err(e) => Err(match c.child.wait().ok().and_then(|s| s.code()) {
                Some(126) => "Anulowano uwierzytelnianie".into(),
                Some(127) => "Brak zgody administratora".into(),
                _ => e,
            }),
        }
    }

    fn run(&self, st: &mut State, r: &Request) -> Res {
        let res = match st {
            State::Locked => return Err("Wymagane uprawnienia administratora".into()),
            State::InProcess => return handle(r, &self.root),
            State::Process(c) => {
                let res = c.request(r);
                if res.is_err() && matches!(c.child.try_wait(), Ok(Some(_))) {
                    None
                } else {
                    Some(res)
                }
            }
        };
        res.unwrap_or_else(|| {
            *st = State::Locked;
            self.unlocked.store(false, Ordering::Relaxed);
            Err("Pomocnik zakończył działanie. Odblokuj dostęp ponownie.".into())
        })
    }

    pub fn request(&self, r: &Request) -> Res {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.run(&mut st, r)
    }

    /// Wersja dla wątku pomiarowego: nie czeka, gdy trwa odczyt SMART.
    pub fn try_request(&self, r: &Request) -> Option<Value> {
        let mut st = self.state.try_lock().ok()?;
        self.run(&mut st, r).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_names() {
        assert!(valid_pci("0000:03:00.0"));
        assert!(!valid_pci("0000:03:00.0/../x"));
        assert!(!valid_pci("../../../etc"));
        assert!(valid_usb("1-2.3"));
        assert!(!valid_usb("usb1") && !valid_usb("1-2/..") && !valid_usb("1-..2"));
        assert!(valid_disk("nvme0n1") && valid_disk("sda"));
        assert!(!valid_disk("../sda") && !valid_disk("-h") && !valid_disk(""));
    }

    #[test]
    fn protocol_round_trip() {
        let r = Request::Usb {
            dev: "1-2".into(),
            on: false,
        };
        let s = serde_json::to_string(&r).unwrap();
        assert_eq!(s, r#"{"cmd":"usb","dev":"1-2","on":false}"#);
        assert_eq!(serde_json::from_str::<Request>(&s).unwrap(), r);
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"exec","x":1}"#).is_err());
    }

    #[test]
    fn unknown_targets_are_refused() {
        let root = Root::real();
        for r in [
            Request::Smart {
                disk: "nosuch0".into(),
            },
            Request::PciDisable {
                addr: "ffff:ff:1f.7".into(),
            },
            Request::Usb {
                dev: "99-99".into(),
                on: false,
            },
        ] {
            assert!(handle(&r, &root).is_err());
        }
    }
}
