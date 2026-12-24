Pierwsze wydanie Sprzęciora: informacje o procesorze, płycie, pamięci i kartach graficznych, czujniki na żywo, stan dysków S.M.A.R.T. oraz menedżer urządzeń w jednym oknie.

## Jak uruchomić

1. Pobierz plik `.AppImage` z listy poniżej.
2. Nadaj mu prawo do uruchamiania: `chmod +x Sprzecior-*.AppImage`
3. Uruchom go dwuklikiem albo z terminala.

Pakiet powstał w formie [AnyLinux](https://github.com/pkgforge-dev/Anylinux-AppImages): zawiera wszystkie biblioteki, `smartctl` i bazy nazw urządzeń, więc nie wymaga konkretnej dystrybucji ani instalowania zależności.

## Dobrze wiedzieć

- Tylko dla komputerów x86_64.
- Stan dysków, szczegóły modułów RAM, pobór mocy procesora i wyłączanie urządzeń wymagają hasła administratora oraz programu `pkexec` (pakiet polkit), który ma większość dystrybucji.
- Przy drugim uruchomieniu pakiet zapyta, czy ma sprawdzać aktualizacje.
- To pierwsza wersja, sprawdzona na danych testowych i w maszynie wirtualnej. Jeśli coś się nie zgadza na Twoim sprzęcie, dołącz do [zgłoszenia](https://github.com/Jarogniew13k/Sprzecior/issues) wynik `./Sprzecior-*.AppImage --report`.
