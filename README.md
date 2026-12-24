# Sprzęcior

Natywna aplikacja dla GNOME (Rust, GTK 4, libadwaita), która w jednym oknie łączy funkcje kilku programów z Windows:

| Strona w programie | Odpowiednik | Co pokazuje |
| --- | --- | --- |
| Przegląd | | wykresy na żywo i lista rzeczy wymagających uwagi |
| Procesor | CPU-Z | nazwa kodowa, taktowanie każdego rdzenia, mnożnik, cache, instrukcje, luki |
| Płyta i pamięć | CPU-Z | płyta, BIOS, gniazda i moduły RAM, opóźnienia z SPD |
| Grafika | GPU-Z | układ, jednostki, VRAM, łącze PCIe, Resizable BAR, czujniki, monitory |
| Dyski | CrystalDiskInfo | ocena stanu, żywotność, atrybuty S.M.A.R.T., partycje |
| Czujniki | HWiNFO | wartość bieżąca, minimum, maksimum, średnia, wykresy, zapis do CSV |
| Urządzenia | Menedżer urządzeń | drzewo według typu lub połączenia, sterowniki, zasoby, włączanie i wyłączanie |

![Przegląd](docs/przeglad.png)

| | |
| --- | --- |
| ![Procesor](docs/procesor.png) | ![Grafika](docs/grafika.png) |
| ![Dyski](docs/dyski.png) | ![Urządzenia](docs/urzadzenia.png) |

Zrzuty pokazują dane testowe z `make demo`, a nie prawdziwy komputer.

## Stan projektu

Wersja 0.1.0 przeszła testy na danych testowych i w maszynie wirtualnej. Na fizycznym sprzęcie nie była jeszcze sprawdzana. Jeśli coś się nie zgadza, załącz do zgłoszenia wynik `sprzecior --report`.

## Pobieranie

Najprościej pobrać [AppImage z ostatniego wydania](https://github.com/Jarogniew13k/Sprzecior/releases/latest), nadać mu prawo do uruchamiania i otworzyć:

```sh
chmod +x Sprzecior-*.AppImage
./Sprzecior-*.AppImage
```

Plik zawiera wszystkie zależności i działa niezależnie od dystrybucji (x86_64). Reszta tego dokumentu dotyczy kompilacji ze źródeł.

## Wymagania

- Linux z GTK 4.12+ i libadwaita 1.5+ (Ubuntu 24.04, Debian 13, Fedora 40 lub nowsze, Arch)
- Rust 1.85+ do kompilacji

Pakiety:

```sh
# Fedora
sudo dnf install cargo gtk4-devel libadwaita-devel smartmontools hwdata

# Arch
sudo pacman -S --needed rust gtk4 libadwaita smartmontools hwdata

# Debian 13
sudo apt install cargo libgtk-4-dev libadwaita-1-dev librsvg2-common smartmontools hwdata pkexec

# Ubuntu 24.04 (domyślny Rust jest za stary, stąd cargo-1.89)
sudo apt install cargo-1.89 rustc-1.89 libgtk-4-dev libadwaita-1-dev librsvg2-common smartmontools hwdata pkexec
```

Opcjonalnie: `vulkaninfo` i `glxinfo` (pakiety `vulkan-tools` oraz `mesa-utils` lub `glx-utils`) dodają wersje Vulkana i OpenGL.

## Kompilacja i instalacja

```sh
git clone https://github.com/Jarogniew13k/Sprzecior.git
cd Sprzecior
make
sudo make install          # domyślnie do /usr/local
sudo make uninstall
```

Na Ubuntu 24.04 zamiast `make` użyj:

```sh
RUSTC=rustc-1.89 cargo-1.89 build --release
```

Bez instalacji: `cargo run --release`.

Podgląd na zmyślonych danych, bez dostępu do sprzętu: `make demo`.
Sam raport w terminalu: `sprzecior --report`.

## Uprawnienia

Okno działa zawsze jako zwykły użytkownik. Hasła administratora wymagają tylko:

- S.M.A.R.T. (przez `smartctl`),
- tablica SMBIOS z modułami RAM,
- licznik poboru mocy procesora (RAPL),
- włączanie i wyłączanie urządzeń.

Po kliknięciu „Odblokuj” program uruchamia przez `pkexec` drugi proces (`sprzecior --helper`). Wykonuje on tylko operacje z zamkniętej listy w `src/helper.rs` i kończy się razem z oknem. Hasło podaje się raz na uruchomienie.

Kontrolerów dysków, kart graficznych, mostków, koncentratorów USB, klawiatur i myszy celowo nie da się wyłączyć. Wyłączenie innego urządzenia działa do restartu.

## Skąd biorą się czujniki

Program pokazuje to, co udostępnia jądro. Gdy czegoś brakuje:

- wentylatory i napięcia płyty: uruchom `sudo sensors-detect` z pakietu `lm_sensors` (`lm-sensors`),
- temperatura dysków SATA: `sudo modprobe drivetemp`,
- NVIDIA: potrzebny jest zamknięty sterownik, bo dane idą przez NVML,
- obciążenie układów Intel to przybliżenie: czas, w którym układ nie był uśpiony (RC6).

## Budowa kodu

- `src/sys/`: odczyt sprzętu, bez zależności od GTK
- `src/helper.rs`: pomocnik z uprawnieniami i protokół JSON
- `src/ui/`: strony i widżety
- `src/report.rs`: raport tekstowy
- `tools/demo-sysroot.py`: generator danych testowych
- `packaging/appimage/`: budowanie AppImage w formie [AnyLinux](https://github.com/pkgforge-dev/Anylinux-AppImages); wydanie publikuje przycisk „Run workflow” w zakładce Actions

Testy: `cargo test`.

## Licencja

GPL-3.0-or-later.
