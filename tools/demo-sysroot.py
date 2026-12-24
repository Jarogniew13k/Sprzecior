#!/usr/bin/env python3
"""Buduje katalog udający /sys i /proc przykładowego komputera.

Służy do testowania programu bez dostępu do danego sprzętu:

    tools/demo-sysroot.py /tmp/demo --live &
    SPRZECIOR_SYSROOT=/tmp/demo cargo run

Wszystkie wartości są zmyślone. Z --live skrypt zmienia je co 0,2 s.
"""
import json, math, os, random, shutil, struct, sys, time
from pathlib import Path

R = Path(sys.argv[1] if len(sys.argv) > 1 else "/tmp/demo")


def w(path, data=""):
    p = R / path
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(data if isinstance(data, bytes) else (str(data) + "\n").encode())


def many(base, **kv):
    for k, v in kv.items():
        w(f"{base}/{k}", v)


def link(path, target):
    """Dowiązanie względne, tak jak w prawdziwym sysfs."""
    p = R / path
    p.parent.mkdir(parents=True, exist_ok=True)
    if p.is_symlink():
        p.unlink()
    p.symlink_to(os.path.relpath(R / target, p.parent))


THREADS = 16
GIB = 1 << 30


def cpu():
    flags = (
        "fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 ht "
        "syscall nx mmxext fxsr_opt pdpe1gb rdtscp lm constant_tsc rep_good nopl pni pclmulqdq ssse3 fma cx16 "
        "sse4_1 sse4_2 x2apic movbe popcnt aes xsave avx f16c rdrand lahf_lm cmp_legacy svm abm sse4a bmi1 avx2 "
        "smep bmi2 erms avx512f avx512dq rdseed adx smap avx512ifma clflushopt clwb avx512cd sha_ni avx512bw "
        "avx512vl avx512_bf16 avx512vbmi avx512_vbmi2 gfni vaes vpclmulqdq avx512_vnni avx512_bitalg"
    )
    block = (
        "processor\t: {i}\nvendor_id\t: AuthenticAMD\ncpu family\t: 25\nmodel\t\t: 97\n"
        "model name\t: AMD Ryzen 7 7800X3D 8-Core Processor\nstepping\t: 2\nmicrocode\t: 0xa60120c\n"
        "cpu MHz\t\t: 4200.000\nflags\t\t: " + flags + "\naddress sizes\t: 48 bits physical, 48 bits virtual\n"
    )
    w("proc/cpuinfo", "\n".join(block.format(i=i) for i in range(THREADS)))
    b = "sys/devices/system/cpu"
    w(f"{b}/modalias", "cpu:type:x86,ven0002fam0019mod0061")
    for i in range(THREADS):
        c, sib = f"{b}/cpu{i}", f"{i % 8},{i % 8 + 8}"
        many(f"{c}/topology", thread_siblings_list=sib, physical_package_id=0, core_id=i % 8)
        many(
            f"{c}/cpufreq",
            scaling_cur_freq=4200000, cpuinfo_max_freq=5050000, cpuinfo_min_freq=400000,
            scaling_driver="amd-pstate-epp", scaling_governor="powersave",
            energy_performance_preference="balance_performance",
        )
        w(f"{c}/acpi_cppc/nominal_freq", 4200)
        for n, (lvl, t, size, ways, sh) in enumerate(
            [(1, "Data", "32K", 8, sib), (1, "Instruction", "32K", 8, sib),
             (2, "Unified", "1024K", 8, sib), (3, "Unified", "98304K", 16, "0-15")]
        ):
            many(f"{c}/cache/index{n}", level=lvl, type=t, size=size, ways_of_associativity=ways,
                 coherency_line_size=64, shared_cpu_list=sh)
    for k, v in {
        "gather_data_sampling": "Not affected", "meltdown": "Not affected", "l1tf": "Not affected",
        "mds": "Not affected", "retbleed": "Not affected", "srbds": "Not affected",
        "spec_rstack_overflow": "Mitigation: Safe RET",
        "spec_store_bypass": "Mitigation: Speculative Store Bypass disabled via prctl",
        "spectre_v1": "Mitigation: usercopy/swapgs barriers and __user pointer sanitization",
        "spectre_v2": "Mitigation: Enhanced / Automatic IBRS; IBPB: conditional; STIBP: always-on",
    }.items():
        w(f"{b}/vulnerabilities/{k}", v)
    many("sys/class/powercap/intel-rapl:0", name="package-0", energy_uj=10**9,
         constraint_0_power_limit_uw=120000000)
    many("sys/class/powercap/intel-rapl:0:0", name="core", energy_uj=10**9)


def smbios():
    def rec(kind, body, strings):
        s = b"".join(x.encode() + b"\0" for x in strings) or b"\0"
        return bytes([kind, len(body) + 4, 0, 0]) + body + s + b"\0"

    def dimm(size, loc, bank):
        b = bytearray(0x5C - 4)
        def put(o, fmt, *v): struct.pack_into("<" + fmt, b, o - 4, *v)
        put(0x10, "BB", 1, 2)
        if size:
            put(0x08, "HHH", 64, 64, size)
            put(0x0E, "B", 9)
            put(0x12, "B", 0x22)
            put(0x15, "H", 6000)
            put(0x17, "BBBBB", 3, 0, 0, 4, 1)
            put(0x20, "H", 6000)
            put(0x26, "H", 1350)
        return rec(17, bytes(b), [loc, bank, "G.Skill International", "F5-6000J3038F16G"])

    cpu_b = bytearray(0x30 - 4)
    cpu_b[0] = 1
    struct.pack_into("<H", cpu_b, 0x12 - 4, 100)
    t = rec(4, bytes(cpu_b), ["AM5"])
    t += rec(16, struct.pack("<BBBIHH", 3, 3, 3, 192 << 20, 0, 4), [])
    for n, used in [("PCI_E1", 4), ("M2_1", 4), ("M2_2", 3), ("PCI_E2", 4), ("PCI_E3", 3)]:
        t += rec(9, bytes([1, 0, 0, used, 0, 0, 0, 0, 0]), [n])
    for loc, bank, size in [("DIMMA1", "CHANNEL A", 0), ("DIMMA2", "CHANNEL A", 16384),
                            ("DIMMB1", "CHANNEL B", 0), ("DIMMB2", "CHANNEL B", 16384)]:
        t += dimm(size, loc, bank)
    w("sys/firmware/dmi/tables/DMI", t + rec(127, b"", []))

    spd = bytearray(1024)
    spd[2] = 0x12
    for o, v in [(20, 416), (30, 16640), (32, 16640), (34, 16640), (36, 32000)]:
        struct.pack_into("<H", spd, o, v)
    spd[515], spd[516] = 0x23, 0x41
    spd[521:551] = b"F5-6000J3038F16G".ljust(30)
    for a in ("0-0051", "0-0053"):
        w(f"sys/devices/i2c-0/{a}/eeprom", bytes(spd))
        link(f"sys/bus/i2c/drivers/spd5118/{a}", f"sys/devices/i2c-0/{a}")


def board():
    many("sys/class/dmi/id", sys_vendor="Micro-Star International Co., Ltd.", product_name="MS-7D75",
         board_vendor="Micro-Star International Co., Ltd.", board_name="MAG B650 TOMAHAWK WIFI (MS-7D75)",
         board_version="1.0", bios_vendor="American Megatrends International, LLC.",
         bios_version="1.G3", bios_date="11/14/2025", chassis_type=3)
    w("sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c", b"\6\0\0\0\1")
    w("sys/class/tpm/tpm0/tpm_version_major", 2)
    w("proc/sys/kernel/hostname", "demo")
    w("proc/sys/kernel/osrelease", "6.17.9-300.fc43.x86_64")
    w("proc/uptime", "19420.11 250000.00")
    w("etc/os-release", 'PRETTY_NAME="Fedora Linux 43 (Workstation Edition)"')
    w("lib/modules/6.17.9-300.fc43.x86_64/modules.alias",
      "alias pci:v000014E4d000043A0sv*sd*bc*sc*i* wl\nalias pci:v000014E4d*sv*sd*bc02sc80i* brcm80211_dummy")


PCI = "sys/devices/pci0000:00"


def pci(path, ven, dev, cls, drv=None, sub=(0x1462, 0x7D75), rev=0, res=(), link_=None, irq=0, extra=None):
    full, addr = f"{PCI}/{path}", path.split("/")[-1]
    many(full, vendor=f"0x{ven:04x}", device=f"0x{dev:04x}", **{"class": f"0x{cls:06x}"},
         subsystem_vendor=f"0x{sub[0]:04x}", subsystem_device=f"0x{sub[1]:04x}", revision=f"0x{rev:02x}",
         irq=irq, enable=1,
         modalias=f"pci:v{ven:08X}d{dev:08X}sv{sub[0]:08X}sd{sub[1]:08X}bc{cls >> 16:02X}sc{cls >> 8 & 255:02X}i{cls & 255:02X}")
    rows = [f"0x{a:016x} 0x{a + s - 1:016x} 0x{f:016x}" for a, s, f in res]
    w(f"{full}/resource", "\n".join(rows + ["0x0 0x0 0x0"] * (7 - len(rows))))
    w(f"{full}/power/runtime_status", "active")
    if link_:
        many(full, current_link_speed=link_[0], current_link_width=link_[1],
             max_link_speed=link_[2], max_link_width=link_[3])
    if drv:
        w(f"sys/bus/pci/drivers/{drv}/bind")
        link(f"{full}/driver", f"sys/bus/pci/drivers/{drv}")
        w(f"sys/module/{drv}/refcnt", 1)
        link(f"sys/bus/pci/drivers/{drv}/module", f"sys/module/{drv}")
        for n in range(irq and 4):
            w(f"{full}/msi_irqs/{irq + n}")
    for k, v in (extra or {}).items():
        w(f"{full}/{k}", v)
    link(f"sys/bus/pci/devices/{addr}", full)
    return full


def edid(code, name, serial, mm, clock, h, hb, v, vb, year):
    b = bytearray(128)
    b[:8] = b"\0\xff\xff\xff\xff\xff\xff\0"
    a, c, d = (ord(x) - 64 for x in code)
    struct.pack_into(">H", b, 8, a << 10 | c << 5 | d)
    struct.pack_into("<HI", b, 10, 0x5B9F, 1)
    b[16:24] = bytes([12, year - 1990, 1, 4, 0xB5, mm[0] // 10, mm[1] // 10, 120])
    dt = bytearray(18)
    struct.pack_into("<H", dt, 0, clock // 10000)
    dt[2:8] = bytes([h & 255, hb & 255, (h >> 8) << 4 | hb >> 8, v & 255, vb & 255, (v >> 8) << 4 | vb >> 8])
    dt[12:15] = bytes([mm[0] & 255, mm[1] & 255, (mm[0] >> 8) << 4 | mm[1] >> 8])
    b[54:72] = dt
    b[72:90] = b"\0\0\0\xfc\0" + (name + "\n").ljust(13).encode()
    b[90:108] = b"\0\0\0\xff\0" + (serial + "\n").ljust(13).encode()
    return bytes(b)


def gpus():
    G4, G5 = "16.0 GT/s PCIe", "32.0 GT/s PCIe"
    pci("0000:00:01.1", 0x1022, 0x14DB, 0x060400, "pcieport", link_=(G4, 16, G5, 16), irq=27)
    pci("0000:00:01.1/0000:01:00.0", 0x1002, 0x1478, 0x060400, "pcieport", link_=(G4, 16, G4, 16))
    pci("0000:00:01.1/0000:01:00.0/0000:02:00.0", 0x1002, 0x1479, 0x060400, "pcieport", link_=(G4, 16, G4, 16))
    base = "0000:00:01.1/0000:01:00.0/0000:02:00.0"
    g = pci(f"{base}/0000:03:00.0", 0x1002, 0x744C, 0x030000, "amdgpu", (0x1EAE, 0x7905), 0xCC,
            [(0xF800000000, 32 * GIB, 0x14220C), (0xF6F0000000, 256 << 20, 0x14220C), (0xE000, 256, 0x40101),
             (0xFC900000, 1 << 20, 0x40200)], (G4, 16, G4, 16), 144)
    many(g, boot_vga=1, vbios_version="113-31XTMHBS1-L02", gpu_busy_percent=37, mem_busy_percent=12,
         mem_info_vram_total=20 * GIB - (16 << 20), mem_info_vram_used=4 * GIB, mem_info_vram_vendor="samsung",
         pp_dpm_sclk="0: 500Mhz \n1: 1500Mhz *\n2: 2525Mhz ", pp_dpm_mclk="0: 96Mhz \n1: 772Mhz \n2: 1250Mhz *")
    hw = f"{g}/hwmon/hwmon3"
    many(hw, name="amdgpu", temp1_input=52000, temp1_label="edge", temp1_crit=100000, temp2_input=64000,
         temp2_label="junction", temp2_crit=110000, temp3_input=66000, temp3_label="mem", temp3_crit=108000,
         fan1_input=780, power1_average=92000000, power1_label="PPT", power1_cap=300000000,
         in0_input=812, in0_label="vddgfx", freq1_input=1500000000, freq1_label="sclk",
         freq2_input=1250000000, freq2_label="mclk")
    link(f"{hw}/device", g)
    link("sys/class/hwmon/hwmon3", hw)
    pci(f"{base}/0000:03:00.1", 0x1002, 0xAB30, 0x040300, "snd_hda_intel", (0x1002, 0xAB30), irq=150)
    i = pci("0000:00:08.1/0000:0e:00.0", 0x1002, 0x164E, 0x030000, "amdgpu", rev=0xC8,
            res=[(0xFC00000000, 256 << 20, 0x14220C)], link_=(G4, 16, G4, 16), irq=160)
    many(i, boot_vga=0, vbios_version="102-RAPHAEL-008", gpu_busy_percent=0,
         mem_info_vram_total=512 << 20, mem_info_vram_used=18 << 20)
    hw = f"{i}/hwmon/hwmon4"
    many(hw, name="amdgpu", temp1_input=44000, temp1_label="edge", in0_input=1246, in0_label="vddgfx",
         power1_average=21000000, power1_label="PPT", freq1_input=400000000, freq1_label="sclk")
    link(f"{hw}/device", i)
    link("sys/class/hwmon/hwmon4", hw)

    for card, dev, rd, outs in [
        ("card1", g, "renderD128", [("DP-1", edid("GSM", "LG ULTRAGEAR+", "312NTAB1C234", (697, 392), 613000000,
                                                 2560, 160, 1440, 125, 2023)),
                                    ("DP-2", edid("DEL", "DELL U2722D", "8XK2M73", (597, 336), 241500000,
                                                  2560, 160, 1440, 41, 2022)), ("HDMI-A-1", None)]),
        ("card0", i, "renderD129", [("HDMI-A-2", None), ("DP-3", None)]),
    ]:
        w(f"{dev}/drm/{card}/dev")
        w(f"{dev}/drm/{rd}/dev")
        for n in (card, rd):
            link(f"{dev}/drm/{n}/device", dev)
            link(f"sys/class/drm/{n}", f"{dev}/drm/{n}")
        for o, e in outs:
            d = f"{dev}/drm/{card}/{card}-{o}"
            w(f"{d}/status", "connected" if e else "disconnected")
            w(f"{d}/edid", e or b"")
            link(f"sys/class/drm/{card}-{o}", d)
    n = "sys/class/kfd/kfd/topology/nodes"
    w(f"{n}/0/properties", "simd_count 0")
    w(f"{n}/1/properties", "simd_count 168\nsimd_per_cu 2\nlocation_id 768\ndomain 0")
    w(f"{n}/1/mem_banks/0/properties", "heap_type 1\nwidth 320\nmem_clk_max 1250")


def other_pci():
    for f, d, n in [("00.0", 0x14D8, None), ("18.3", 0x14E3, "k10temp"), ("08.1", 0x14DD, "pcieport"),
                    ("02.1", 0x14DB, "pcieport")]:
        pci(f"0000:00:{f}", 0x1022, d, 0x060400 if n == "pcieport" else 0x060000, n)
    pci("0000:00:14.0", 0x1022, 0x790B, 0x0C0500, "piix4_smbus", rev=0x71)
    pci("0000:00:14.3", 0x1022, 0x790E, 0x060100, rev=0x51)
    pci("0000:00:08.1/0000:0e:00.2", 0x1022, 0x1649, 0x108000, "ccp", irq=90)
    pci("0000:00:08.1/0000:0e:00.6", 0x1022, 0x15E3, 0x040300, "snd_hda_intel", irq=151)
    up = "0000:00:02.1/0000:05:00.0"
    pci(up, 0x1022, 0x43F4, 0x060400, "pcieport")
    pci(f"{up}/0000:0a:00.0", 0x10EC, 0x8125, 0x020000, "r8169", rev=5, irq=100,
        res=[(0xFC500000, 65536, 0x140204)], link_=("5.0 GT/s PCIe", 1, "5.0 GT/s PCIe", 1))
    pci(f"{up}/0000:0b:00.0", 0x8086, 0x2725, 0x028000, "iwlwifi", (0x8086, 0x24), 0x1A, irq=110,
        res=[(0xFC400000, 16384, 0x140204)], link_=("5.0 GT/s PCIe", 1, "5.0 GT/s PCIe", 1))
    pci(f"{up}/0000:0c:00.0", 0x14E4, 0x43A0, 0x028000, None, (0x106B, 0x111), 3,
        res=[(0xFC200000, 32768, 0x140204)], link_=("2.5 GT/s PCIe", 1, "2.5 GT/s PCIe", 1))
    pci(f"{up}/0000:0d:00.0", 0x1022, 0x43F7, 0x0C0330, "xhci_hcd", irq=70)
    pci(f"{up}/0000:0d:00.1", 0x1022, 0x43F6, 0x010601, "ahci", irq=80)
    pci("0000:00:02.1/0000:04:00.0", 0x144D, 0xA80C, 0x010802, "nvme", (0x144D, 0xA801), irq=55,
        res=[(0xFC800000, 16384, 0x140204)], link_=("16.0 GT/s PCIe", 4, "16.0 GT/s PCIe", 4))
    for n, a, wifi, up_ in [("enp10s0", "0a", 0, "up"), ("wlp11s0", "0b", 1, "down")]:
        dev = f"{PCI}/{up}/0000:{a}:00.0"
        d = f"{dev}/net/{n}"
        many(d, operstate=up_)
        many(f"{d}/statistics", rx_bytes=10**9, tx_bytes=10**8)
        if wifi:
            w(f"{d}/wireless/x")
        link(f"{d}/device", dev)
        link(f"sys/class/net/{n}", d)
    w("sys/devices/virtual/net/lo/operstate", "unknown")
    link("sys/class/net/lo", "sys/devices/virtual/net/lo")
    codec = f"{PCI}/0000:00:08.1/0000:0e:00.6/hdaudioC1D0"
    many(codec, vendor_name="Realtek", chip_name="ALC4080")
    w(f"{codec}/sound/hwC1D0/dev")
    link(f"{codec}/sound/hwC1D0/device", codec)
    link("sys/class/sound/hwC1D0", f"{codec}/sound/hwC1D0")


def usb():
    hc = f"{PCI}/0000:00:02.1/0000:05:00.0/0000:0d:00.0"

    def dev(path, vid, pid, product, maker, cls, speed, ver, ifs, power="500mA", serial=None):
        n = path.split("/")[-1]
        d = f"{hc}/{path}"
        many(d, idVendor=f"{vid:04x}", idProduct=f"{pid:04x}", bcdDevice="0100", bDeviceClass=f"{cls:02x}",
             speed=speed, version=f" {ver}", bMaxPower=power, authorized=1, bConfigurationValue=1)
        if product:
            w(f"{d}/product", product)
        if maker:
            w(f"{d}/manufacturer", maker)
        if serial:
            w(f"{d}/serial", serial)
        for k, (c, s, p, drv) in enumerate(ifs):
            i = f"{d}/{n if not n.startswith('usb') else n[3:] + '-0'}:1.{k}"
            many(i, bInterfaceClass=f"{c:02x}", bInterfaceSubClass=f"{s:02x}", bInterfaceProtocol=f"{p:02x}",
                 modalias=f"usb:v{vid:04X}p{pid:04X}d0100dc{cls:02X}ic{c:02X}isc{s:02X}ip{p:02X}in{k:02X}")
            if drv:
                w(f"sys/bus/usb/drivers/{drv}/bind")
                w(f"sys/module/{drv.replace('-', '_')}/refcnt", 1)
                link(f"sys/bus/usb/drivers/{drv}/module", f"sys/module/{drv.replace('-', '_')}")
                link(f"{i}/driver", f"sys/bus/usb/drivers/{drv}")
        link(f"sys/bus/usb/devices/{n}", d)
        return d

    dev("usb1", 0x1D6B, 2, "xHCI Host Controller", "Linux", 9, 480, "2.00", [(9, 0, 0, "hub")], "0mA")
    dev("usb1/1-3", 0x05E3, 0x0610, "USB2.1 Hub", "GenesysLogic", 9, 480, "2.10", [(9, 0, 1, "hub")], "100mA")
    mouse = dev("usb1/1-3/1-3.1", 0x046D, 0xC08B, "G502 HERO Gaming Mouse", "Logitech", 0, 12, "2.00",
                [(3, 1, 2, "usbhid"), (3, 0, 0, "usbhid")], "300mA", "0B7336933439")
    kbd = dev("usb1/1-3/1-3.2", 0x3434, 0x0321, "Keychron V3", "Keychron", 0, 12, "2.00",
              [(3, 1, 1, "usbhid"), (3, 0, 0, "usbhid")])
    dev("usb1/1-5", 0x046D, 0x085C, "C922 Pro Stream Webcam", "Logitech", 0xEF, 480, "2.00",
        [(0x0E, 1, 0, "uvcvideo"), (0x0E, 2, 0, "uvcvideo"), (1, 1, 0, "snd-usb-audio")], "500mA", "D3F17EAF")
    dev("usb1/1-7", 0x1235, 0x8211, "Scarlett Solo USB", "Focusrite", 0xEF, 480, "2.00",
        [(1, 1, 0x20, "snd-usb-audio"), (0xFF, 1, 0, None)], "500mA")
    dev("usb1/1-9", 0x8087, 0x0032, None, None, 0xE0, 12, "2.01", [(0xE0, 1, 1, "btusb")] * 2, "100mA")
    dev("usb2", 0x1D6B, 3, "xHCI Host Controller", "Linux", 9, 10000, "3.10", [(9, 0, 0, "hub")], "0mA")

    q = "10000 0 0 0 0"
    keys = "1000000000007 ff9f207ac14057ff febeffdfffefffff fffffffffffffffe"
    for k, (n, d, v, p, key, rel) in enumerate([
        ("Logitech G502 HERO Gaming Mouse", f"{mouse}/1-3.1:1.0", "046d", "c08b", q, "1943"),
        ("Keychron V3", f"{kbd}/1-3.2:1.0", "3434", "0321", keys, "0"),
        ("Power Button", "sys/devices/LNXSYSTM:00/LNXPWRBN:00", "0000", "0001", "10000000000000 0", "0"),
    ]):
        i = f"{d}/input/input{k}"
        many(i, name=n, phys="usb")
        many(f"{i}/id", bustype="0003" if v != "0000" else "0019", vendor=v, product=p)
        many(f"{i}/capabilities", key=key, rel=rel, abs="0")
        w(f"{i}/event{k}/dev")
        link(f"{i}/device", d)
        link(f"sys/class/input/input{k}", i)
    for hid, path in [("PNP0C09", "\\_SB_.PCI0.SBRG.EC0_"), ("PNP0B00", "\\_SB_.PCI0.SBRG.RTC0"),
                      ("MSFT0101", "\\_SB_.TPM_"), ("AMDI0030", "\\_SB_.GPIO"), ("PNP0103", "\\_SB_.PCI0.SBRG.HPET")]:
        d = f"sys/devices/LNXSYSTM:00/LNXSYBUS:00/{hid}:00"
        many(d, hid=hid, path=path, status=15, modalias=f"acpi:{hid}:")
        link(f"sys/bus/acpi/devices/{hid}:00", d)


def hwmon():
    k = "sys/devices/pci0000:00/0000:00:18.3"
    many(f"{k}/hwmon/hwmon2", name="k10temp", temp1_input=54000, temp1_label="Tctl",
         temp3_input=50000, temp3_label="Tccd1")
    link(f"{k}/hwmon/hwmon2/device", k)
    link("sys/class/hwmon/hwmon2", f"{k}/hwmon/hwmon2")
    n = "sys/devices/platform/nct6775.2592/hwmon/hwmon5"
    many(n, name="nct6687", fan1_input=1120, fan1_label="CPU Fan", fan2_input=0, fan2_label="Pump Fan",
         fan3_input=842, fan3_label="System Fan #1", fan4_input=830, fan4_label="System Fan #2",
         in0_input=12096, in0_label="+12V", in1_input=5040, in1_label="+5V", in2_input=3320, in2_label="+3.3V",
         in3_input=1118, in3_label="CPU Vcore", in4_input=1350, in4_label="DRAM",
         temp1_input=54000, temp1_label="CPU", temp2_input=38000, temp2_label="System", temp3_input=47000,
         temp3_label="VRM MOS", temp4_input=-62000, temp4_label="T Sensor")
    link("sys/class/hwmon/hwmon5", n)
    for i, a in enumerate(("0-0051", "0-0053")):
        d = f"sys/devices/i2c-0/{a}"
        many(f"{d}/hwmon/hwmon{6 + i}", name="spd5118", temp1_input=41500 + i * 1000, temp1_max=55000, temp1_crit=85000)
        link(f"{d}/hwmon/hwmon{6 + i}/device", d)
        link(f"sys/class/hwmon/hwmon{6 + i}", f"{d}/hwmon/hwmon{6 + i}")


def disks():
    sata = f"{PCI}/0000:00:02.1/0000:05:00.0/0000:0d:00.1"
    nv = f"{PCI}/0000:00:02.1/0000:04:00.0/nvme/nvme0"
    many(nv, model="Samsung SSD 990 PRO 2TB", serial="S7DNNJ0X100001A", firmware_rev="4B2QJXD7")
    link(f"{nv}/device", f"{PCI}/0000:00:02.1/0000:04:00.0")
    link("sys/class/nvme/nvme0", nv)
    many(f"{nv}/hwmon1", name="nvme", temp1_input=43000, temp1_label="Composite", temp1_crit=84850,
         temp2_input=43000, temp2_label="Sensor 1", temp3_input=51000, temp3_label="Sensor 2")
    link(f"{nv}/hwmon1/device", nv)
    link("sys/class/hwmon/hwmon1", f"{nv}/hwmon1")

    def blk(name, d, dev, size, rot, parts, phys=512, sched="[none] mq-deadline"):
        many(d, size=size // 512, dev=dev, removable=0, stat="1000 0 900000 100 1000 0 900000 100 0 500 200")
        many(f"{d}/queue", rotational=rot, logical_block_size=512, physical_block_size=phys, scheduler=sched)
        for i, s in enumerate(parts, 1):
            pn = f"{name}{'p' if name[-1].isdigit() else ''}{i}"
            many(f"{d}/{pn}", partition=i, size=s // 512, dev=f"259:{i}")
        link(f"sys/block/{name}", d)

    TB, GB = 10**12, 10**9
    blk("nvme0n1", f"{nv}/nvme0n1", "259:0", 2000398934016, 0, [630 * 10**6, GB, 1998 * GB])
    link(f"{nv}/nvme0n1/device", nv)
    luks = "sys/devices/virtual/block/dm-0"
    many(luks, size=1998 * GB // 512)
    w(f"{luks}/dm/name", "luks-root")
    link("sys/block/dm-0", luks)
    link(f"{nv}/nvme0n1/nvme0n1p3/holders/dm-0", luks)
    for k, (n, model, ser, rev, size, rot, parts, hw) in enumerate([
        ("sda", "Samsung_SSD_870_EVO_1TB", "S6PUNX0T200002B", "SVT02B6Q", 1000204886016, 0, [TB], 8),
        ("sdb", "WDC_WD40EZRZ-00GXCB0", "WD-WCC7K0000003", "80.00A80", 4000787030016, 1, [4 * TB], 9),
    ]):
        t = f"{sata}/ata{k + 1}/host{k}/target{k}:0:0/{k}:0:0:0"
        blk(n, f"{t}/block/{n}", f"8:{k * 16}", size, rot, parts, 512 if not rot else 4096, "[mq-deadline] none")
        many(t, model=model.replace("_", " ")[:16], vendor="ATA", rev=rev[:4])
        link(f"{t}/block/{n}/device", t)
        w("sys/bus/scsi/drivers/sd/bind")
        link(f"{t}/driver", "sys/bus/scsi/drivers/sd")
        w(f"run/udev/data/b8:{k * 16}", f"E:ID_MODEL={model}\nE:ID_SERIAL_SHORT={ser}\nE:ID_REVISION={rev}")
        w(f"sys/class/ata_link/link{k + 1}/sata_spd", "6.0 Gbps")
        many(f"{t}/hwmon/hwmon{hw}", name="drivetemp", temp1_input=(33 + 5 * k) * 1000, temp1_crit=(70 - 10 * k) * 1000)
        link(f"{t}/hwmon/hwmon{hw}/device", t)
        link(f"sys/class/hwmon/hwmon{hw}", f"{t}/hwmon/hwmon{hw}")
    w("proc/self/mounts", "/dev/mapper/luks-root / btrfs rw 0 0\n/dev/mapper/luks-root /home btrfs rw 0 0\n"
      "/dev/nvme0n1p2 /boot ext4 rw 0 0\n/dev/nvme0n1p1 /boot/efi vfat rw 0 0\n/dev/sda1 /mnt/gry ext4 rw 0 0\n"
      "/dev/sdb1 /mnt/archiwum ext4 rw 0 0")

    def attr(i, name, val, thr, raw, pre=False, s=None):
        return {"id": i, "name": name, "value": val, "worst": val, "thresh": thr, "when_failed": "",
                "flags": {"value": 0, "string": "", "prefailure": pre}, "raw": {"value": raw, "string": s or str(raw)}}

    w("smart/nvme0n1.json", json.dumps({
        "model_name": "Samsung SSD 990 PRO 2TB", "serial_number": "S7DNNJ0X100001A", "firmware_version": "4B2QJXD7",
        "nvme_version": {"string": "2.0"}, "smart_support": {"available": True, "enabled": True},
        "smart_status": {"passed": True}, "temperature": {"current": 43},
        "nvme_smart_health_information_log": {
            "critical_warning": 0, "temperature": 43, "available_spare": 100, "available_spare_threshold": 10,
            "percentage_used": 3, "data_units_read": 61250301, "data_units_written": 48811200,
            "host_reads": 812345678, "host_writes": 1023456789, "controller_busy_time": 2310, "power_cycles": 912,
            "power_on_hours": 6240, "unsafe_shutdowns": 21, "media_errors": 0, "num_err_log_entries": 0,
            "warning_temp_time": 0, "critical_comp_time": 0}}))
    ata = lambda model, ser, fw, t, h, c, table, **kw: json.dumps({
        "model_name": model, "serial_number": ser, "firmware_version": fw, "logical_block_size": 512,
        "ata_version": {"string": "ACS-4 T13/BSR INCITS 529 revision 5"},
        "interface_speed": {"max": {"string": "6.0 Gb/s"}, "current": {"string": "6.0 Gb/s"}},
        "smart_support": {"available": True, "enabled": True}, "smart_status": {"passed": True},
        "temperature": {"current": t}, "power_on_time": {"hours": h}, "power_cycle_count": c,
        "ata_smart_attributes": {"table": table}, "write_cache": {"enabled": True},
        "read_lookahead": {"enabled": True}, **kw})
    w("smart/sda.json", ata("Samsung SSD 870 EVO 1TB", "S6PUNX0T200002B", "SVT02B6Q", 33, 11874, 1520, [
        attr(5, "Reallocated_Sector_Ct", 100, 10, 0, True), attr(9, "Power_On_Hours", 97, 0, 11874),
        attr(12, "Power_Cycle_Count", 98, 0, 1520), attr(177, "Wear_Leveling_Count", 94, 0, 121, True),
        attr(179, "Used_Rsvd_Blk_Cnt_Tot", 100, 10, 0, True), attr(181, "Program_Fail_Cnt_Total", 100, 10, 0),
        attr(182, "Erase_Fail_Count_Total", 100, 10, 0), attr(183, "Runtime_Bad_Block", 100, 10, 0, True),
        attr(187, "Reported_Uncorrect", 100, 0, 0), attr(190, "Airflow_Temperature_Cel", 67, 0, 33),
        attr(195, "Hardware_ECC_Recovered", 200, 0, 0), attr(199, "UDMA_CRC_Error_Count", 100, 0, 0),
        attr(235, "Unknown_Attribute", 99, 0, 74), attr(241, "Total_LBAs_Written", 99, 0, 98_812_345_678)],
        rotation_rate=0, form_factor={"name": "2.5 inches"}, trim={"supported": True}))
    w("smart/sdb.json", ata("WDC WD40EZRZ-00GXCB0", "WD-WCC7K0000003", "80.00A80", 38, 41327, 2841, [
        attr(1, "Raw_Read_Error_Rate", 200, 51, 0, True), attr(3, "Spin_Up_Time", 178, 21, 6083, True),
        attr(4, "Start_Stop_Count", 96, 0, 4412), attr(5, "Reallocated_Sector_Ct", 200, 140, 0, True),
        attr(7, "Seek_Error_Rate", 200, 0, 0), attr(9, "Power_On_Hours", 44, 0, 41327),
        attr(10, "Spin_Retry_Count", 100, 0, 0), attr(12, "Power_Cycle_Count", 98, 0, 2841),
        attr(192, "Power-Off_Retract_Count", 200, 0, 164), attr(193, "Load_Cycle_Count", 12, 0, 566218),
        attr(194, "Temperature_Celsius", 112, 0, 38), attr(196, "Reallocated_Event_Count", 200, 0, 0),
        attr(197, "Current_Pending_Sector", 200, 0, 8), attr(198, "Offline_Uncorrectable", 200, 0, 0),
        attr(199, "UDMA_CRC_Error_Count", 200, 0, 0), attr(200, "Multi_Zone_Error_Rate", 200, 0, 1)],
        rotation_rate=5400, form_factor={"name": "3.5 inches"}))


class Live:
    """Gładkie, pseudolosowe przebiegi wszystkich czujników."""

    def __init__(self):
        self.t = 0
        self.cpu = [[1000.0, 1000.0] for _ in range(THREADS)]
        self.c = dict(e=1e9, ec=1e9, rx=1e9, tx=1e8, r=9e5, w=9e5, io=500.0)
        self.walk = [random.random() for _ in range(THREADS)]

    def step(self, dt):
        self.t += dt
        t, c = self.t, self.c
        wave = lambda a, p=0: 0.5 + 0.5 * math.sin(t / a + p)
        base = 0.12 + 0.35 * wave(9) * wave(4, 1)
        tot = 0
        for i in range(THREADS):
            self.walk[i] = min(1, max(0, self.walk[i] + random.uniform(-0.22, 0.22)))
            l = min(1, base * 0.7 + self.walk[i] ** 3 * 0.75 * (1 if i < 8 else 0.45))
            tot += l
            self.cpu[i][0] += l * dt * 1000
            self.cpu[i][1] += (1 - l) * dt * 1000
            w(f"sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq", int(3.0e6 + 2.05e6 * min(1, l * 1.7)))
        tot /= THREADS
        row = lambda n, a, b: f"cpu{n} {int(a)} 0 0 {int(b)} 0 0 0 0 0 0"
        w("proc/stat", "\n".join(
            [row(" ", sum(x[0] for x in self.cpu), sum(x[1] for x in self.cpu))]
            + [row(i, *x) for i, x in enumerate(self.cpu)]))
        c["e"] += (24 + 75 * tot) * dt * 1e6
        c["ec"] += (6 + 66 * tot) * dt * 1e6
        w("sys/class/powercap/intel-rapl:0/energy_uj", int(c["e"]))
        w("sys/class/powercap/intel-rapl:0:0/energy_uj", int(c["ec"]))
        temp = 44 + 34 * tot + random.uniform(-0.6, 0.6)
        w("sys/class/hwmon/hwmon2/temp1_input", int(temp * 1000))
        w("sys/class/hwmon/hwmon2/temp3_input", int(temp * 1000 - 3200))
        many("sys/class/hwmon/hwmon5", temp1_input=int(temp * 1000), fan1_input=int(700 + temp * 9),
             fan3_input=int(835 + 9 * wave(5)), in3_input=int(1080 + 60 * tot), in0_input=12096 + random.choice([0, 0, 24]))
        g = min(1, max(0, 0.25 + 0.6 * wave(11, 2) * wave(5) + random.uniform(-0.05, 0.05)))
        dev = "sys/bus/pci/devices/0000:03:00.0"
        many(dev, gpu_busy_percent=int(g * 100), mem_busy_percent=int(g * 38), mem_info_vram_used=int((3.4 + 3 * g) * GIB))
        many("sys/class/hwmon/hwmon3", temp1_input=int((45 + 17 * g) * 1000), temp2_input=int((52 + 27 * g) * 1000),
             temp3_input=int((58 + 18 * g) * 1000), power1_average=int((38 + 210 * g) * 1e6), fan1_input=int(max(0, g - 0.2) * 1700),
             in0_input=int(720 + 330 * g), freq1_input=int((600 + 1900 * g) * 1e6))
        used = 11.2 + 1.6 * wave(23)
        w("proc/meminfo", f"MemTotal: {int(30.94 * 2**20)} kB\nMemFree: 9000000 kB\nMemAvailable: {int((30.94 - used) * 2**20)} kB\n"
          f"SwapTotal: 8388604 kB\nSwapFree: 8120000 kB")
        burst = max(0, wave(3, 1) - 0.6) * 2.5
        c["r"] += burst * 900e6 / 512 * dt
        c["w"] += (4e6 + max(0, wave(7) - 0.8) * 1.5e9) / 512 * dt
        c["io"] += min(0.97, burst * 0.6 + 0.02) * dt * 1000
        w("sys/block/nvme0n1/stat", f"1 0 {int(c['r'])} 1 1 0 {int(c['w'])} 1 0 {int(c['io'])} 1")
        c["rx"] += (2e5 + 34e6 * wave(6) * wave(13, 3)) * dt
        c["tx"] += (8e4 + 3e6 * wave(8, 1)) * dt
        many("sys/class/net/enp10s0/statistics", rx_bytes=int(c["rx"]), tx_bytes=int(c["tx"]))


if __name__ == "__main__":
    if R.exists() and not (R / ".sprzecior-demo").exists() and any(R.iterdir()):
        sys.exit(f"{R} istnieje i nie jest katalogiem demonstracyjnym")
    shutil.rmtree(R, ignore_errors=True)
    w(".sprzecior-demo")
    for f in (cpu, smbios, board, gpus, other_pci, usb, hwmon, disks):
        f()
    live = Live()
    live.step(1)
    print(f"Gotowe: {R}", flush=True)
    while "--live" in sys.argv:
        time.sleep(0.2)
        live.step(0.2)
