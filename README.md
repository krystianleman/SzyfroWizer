<p align="center"><img src="obrazy/ikona.png" width="112" alt="Ikona SzyfroWizera"></p>
<h1 align="center">SzyfroWizer</h1>
<p align="center">Pakuje, szyfruje i pilnuje kopii Twoich plików. Program dla Windows, po polsku.</p>
<p align="center"><a href="../../releases/latest"><b>Pobierz najnowszą wersję</b></a></p>

![Zadania w toku i wskaźnik obciążenia](obrazy/zadania.png)

SzyfroWizer to archiwizer w stylu 7-Zipa, który oprócz pakowania porządnie szyfruje, potrafi naprawić uszkodzone archiwum i sam robi kopie według harmonogramu. Działa w całości na Twoim komputerze: bez konta, bez chmury i bez reklam.

## Co potrafi

**Pakowanie.** 13 poziomów, od „bez kompresji” do „ekstremalny”. Przy każdym widać metodę: Zstandard, LZMA2 albo CM (mieszanie modeli). Program wykrywa powtarzające się pliki i zagląda do środka JPG, PNG, DOCX czy PDF, żeby zmniejszyć także to, co zwykle uchodzi za już spakowane.

**Szyfrowanie.** 11 szyfrów, m.in. XChaCha20-Poly1305, AES-256-GCM, AEGIS-256 i Serpent, pojedynczo albo w kaskadzie. Archiwum zamykasz hasłem, dodatkowym plikiem-kluczem lub kluczem publicznym. Nazwy plików też są ukryte.

**Szyfrowanie bez hasła.** Do wyboru są dwa sposoby:

- *Tylko ten komputer*: program sam tworzy klucz i trzyma go pod ochroną Windows. Archiwa otwierają się bez pytania na Twoim koncie, a na innym komputerze potrzebna jest kopia klucza. Zapisz ją od razu (Klucze → Ten komputer), bo bez niej awaria dysku zamknie te archiwa na zawsze. Wczytana kopia tylko otwiera archiwa; po przenosinach wybierz przy niej „Używaj do nowych archiwów”. W każdej chwili możesz utworzyć nowy własny klucz, a stare zostaną i nadal będą otwierać swoje archiwa.
- *Każdy, kto ma SzyfroWizera*: wygoda, a nie ochrona. Klucz leży w samym archiwum, więc nie używaj tego do poufnych plików.

**Hasła domyślne.** Dodaj hasła, których używasz najczęściej (Klucze → Hasła domyślne), a program sam wypróbuje je przy otwieraniu archiwów SZW, ZIP, 7z i RAR. Pyta o hasło dopiero wtedy, gdy żadne nie pasuje. Listę szyfruje Windows i odczyta ją tylko Twoje konto, ale każdy, kto z tego konta korzysta, otworzy te archiwa bez pytania i może podejrzeć hasła.

**Naprawa.** Do archiwum można dołożyć dane naprawcze (3, 10 lub 25%). Gdy dysk lub pendrive uszkodzi część pliku, program odtworzy ją z zapasu.

**Automatyczne kopie.** Codziennie, co tydzień albo co miesiąc, także przy zamkniętym oknie. Nowe archiwum zastępuje stare dopiero wtedy, gdy przejdzie test odczytu. Może też trzymać kilka ostatnich wersji.

**Wiele archiwów naraz.** Upuść na okno kilka archiwów, a program sam sprawdzi, czy szybciej będzie równolegle, czy po kolei. Na koniec może przenieść je do Kosza, ale tylko po pełnym rozpakowaniu ze zgodnymi sumami kontrolnymi.

**Porządek po pakowaniu.** Po kliknięciu „Spakuj” program pyta, czy po utworzeniu archiwum przenieść pliki źródłowe do Kosza. Robi to dopiero po udanym teście odczytu i tylko wtedy, gdy w archiwum jest dokładnie to, co leży na dysku. Nie chcesz usuwać ani odpowiadać na pytanie? Odznacz opcję w zakładce Cel. Pliki z pendrive’a i dysku sieciowego zostają na miejscu, bo te dyski nie mają Kosza. Wiersz poleceń i harmonogram niczego nie usuwają same.

**Zadania pod kontrolą.** Zadania są na dole okna. Każde zadanie ma własne przyciski Pauza i Anuluj. Wstrzymane oddaje procesor pozostałym, a anulowane nie zostawia po sobie niedokończonych plików.

**Czas do końca.** Na karcie widać, ile zadanie już trwa, ile zostało i o której się skończy. Program liczy wszystkie etapy, także dane naprawcze, test odczytu i podział na części, a przed pakowaniem krótko mierzy dysk docelowy. Dzięki temu uwzględnia wolny dysk USB, a pauza nie psuje rachunku.

**Przerwa i wznowienie.** Pracę możesz przerwać w dowolnej chwili, od razu z wyłączeniem komputera, i wrócić do niej po ponownym uruchomieniu. Pakowanie do SZW rusza od gotowych bloków, a nie od początku. Tak samo po zaniku prądu, awarii programu, odłączeniu dysku i przy zwykłym zamykaniu Windows, które program na chwilę wstrzymuje, żeby zapisać postęp. Pakowanie do innych formatów zaczyna się wtedy od nowa.

**Wyłącz, gdy skończysz.** Włącznik nad listą zadań wyłączy komputer po ostatnim zadaniu. Przerwę albo wyłączenie możesz też zaplanować na wybraną godzinę. Przed wyłączeniem jest odliczanie, które da się odwołać.

**Widżet na pasku zadań.** Podczas pracy okno minimalizuje się do małego widżetu na wolnym miejscu paska zadań Windows: najwyżej trzy paski z procentami. Przeciągniesz go w inne miejsce, a kliknięcie otwiera program.

**Okno po swojemu.** Sekcje Foldery, Obciążenie i Zadania przeciągniesz na lewo, na prawo albo na dół. Program zapamięta układ.

**Spokój dla dysku.** Gdy pliki i archiwum są na tym samym dysku talerzowym, program czyta i zapisuje na zmianę, dużymi porcjami. W próbie na dysku USB (500 plików, 2,4 GB) skróciło to pakowanie z ok. 10 minut do ok. 70 sekund. Archiwum może też powstawać na innym dysku, który wskażesz (zakładka Cel).

**Dziennik błędów.** Każdy błąd trafia do dziennika na Twoim komputerze (Ustawienia programu → Otwórz dziennik). Są w nim nazwy plików, nie ma haseł ani kluczy.

**Spokój dla komputera.** Regulator pilnuje procesora i pamięci. Wolny komputer SzyfroWizer wykorzystuje prawie w całości, a gdy inne programy potrzebują więcej, ustępuje im. W oknie widać obciążenie procesora, pamięci, karty graficznej i najbardziej zajętego dysku, jako średnią z ostatnich 5 sekund. Sam program z karty graficznej nie korzysta.

**Archiwum w archiwum.** Gdy w archiwum jest tylko inne archiwum, ewentualnie z jednym plikiem .txt, program od razu rozpakowuje także je. Jeśli wewnętrzne ma inne hasło albo jest uszkodzone, zostaje w folderze jako plik. Opcję wyłączysz w oknie rozpakowania, a w wierszu poleceń włącza ją `--wewnetrzne`.

**Miejsce na dyskach.** Pod każdym dyskiem w bocznym pasku jest pasek zajętości oraz wolne i zajęte miejsce, odświeżane na bieżąco. Gdy zostaje mniej niż 10%, pasek zmienia kolor.

| Format | Tworzenie | Rozpakowanie |
|---|:---:|:---:|
| SZW (własny, wszystkie funkcje) | ✔ | ✔ |
| ZIP, 7z | ✔ | ✔ |
| TAR, GZ, XZ, ZST | ✔ | ✔ |
| RAR | – | ✔ |

Archiwum `.szw` otworzy tylko SzyfroWizer. Do wysłania komuś innemu wybierz ZIP albo 7z.

## Poznaj Paczka

![Pięć biegów Paczka](obrazy/paczek.png)

Paczek pokazuje, ile mocy program właśnie dostaje: drzemka, ślimak, spacer, sprint i rakieta.

## Jak wygląda

| Wybór poziomu z prognozą | Szyfrowanie |
|---|---|
| ![Okno kompresji](obrazy/kompresja.png) | ![Okno szyfrowania](obrazy/szyfrowanie.png) |
| **Automatyczna archiwizacja** | **Motyw ciemny** |
| ![Harmonogram](obrazy/harmonogram.png) | ![Motyw ciemny](obrazy/ciemny.png) |

Zrzuty pokazują interfejs z przykładowymi danymi.

## Instalacja

Na stronie [wydań](../../releases/latest) są dwie wersje tego samego programu:

- **Instalator** `SzyfroWizer_1.08_instalator.exe`. Instaluje program dla bieżącego użytkownika, bez uprawnień administratora. W trakcie wybierasz, które archiwa mają się otwierać w SzyfroWizerze (SZW, ZIP, 7z, RAR, TAR i pokrewne) i czy dodać polecenia do menu prawego przycisku. Odinstalowanie przywraca poprzednie programy. Aktualizacja zapisuje trwające zadania i wznawia je w nowej wersji.
- **Wersja przenośna** `SzyfroWizer_1.08.zip`. Rozpakuj cały folder w miejsce, w którym możesz zapisywać, na przykład `D:\SzyfroWizer`, i uruchom `SzyfroWizer.exe`. Skojarzenia i menu włączysz w ustawieniach programu.

Jeśli dane rozszerzenie ma już wybrany program, Windows poprosi o potwierdzenie zmiany przy otwieraniu pliku albo w Ustawieniach. Żaden program nie może tego zrobić za Ciebie.

Potrzebny jest 64-bitowy Windows 10 lub 11 ze składnikiem Microsoft Edge WebView2 (w Windows 11 jest od razu). Program nie ma płatnego certyfikatu wydawcy, więc przy pierwszym uruchomieniu Windows może pokazać ostrzeżenie SmartScreen. Czy pobrany plik jest oryginalny, sprawdzisz [podpisem](#podpis-paczki).

Po przeniesieniu folderu wersji przenośnej w inne miejsce zadania harmonogramu trzeba wyłączyć i włączyć ponownie.

## Podpis paczki

Każde wydanie jest podpisane kluczem Ed25519 autora. Obok paczki leży `SzyfroWizer_podpis.txt`, a obok instalatora `SzyfroWizer_instalator_podpis.txt`. W środku są: wersja, adres wydań, suma SHA-256 i podpis. Klucz publiczny:

```text
nTX0iWYyMRj+GNrhadB+L5FgKtO6PBmP0bq6WKvO4SY=
```

Najprostsza kontrola to porównanie sumy z trzecim wierszem tego pliku (PowerShell):

```powershell
Get-FileHash SzyfroWizer_1.08_instalator.exe -Algorithm SHA256
```

Pełne sprawdzenie podpisu (Python z biblioteką `cryptography`, oba pliki w jednym folderze; dla wersji przenośnej wpisz nazwy zip i `SzyfroWizer_podpis.txt`):

```python
import base64, hashlib
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

plik, podpis_pliku = "SzyfroWizer_1.08_instalator.exe", "SzyfroWizer_instalator_podpis.txt"
klucz = "nTX0iWYyMRj+GNrhadB+L5FgKtO6PBmP0bq6WKvO4SY="
wersja, _, suma, podpis = open(podpis_pliku, encoding="utf-8").read().split()
sha = hashlib.sha256(open(plik, "rb").read()).hexdigest()
assert suma == "sha256:" + sha, "inna suma"
Ed25519PublicKey.from_public_bytes(base64.b64decode(klucz)).verify(
    base64.b64decode(podpis.removeprefix("ed25519:")), f"SzyfroWizer|{wersja}|{sha}".encode())
print("Podpis prawidłowy")
```

## Wyniki

Rozmiary i szybkość zmierzone na wersji 0.01, procesor Ryzen 5 220, bez danych naprawczych:

| Dane | 7z -mx9 | Poziom 10 | Poziom 12 | Szybkość poziomu 12 |
|---|---:|---:|---:|---:|
| Tekst, 27,1 MB | 3,91 MB | 3,34 MB | **3,26 MB** | 1,2 MB/s |
| Kod źródłowy, 48,0 MB | 5,13 MB | 4,70 MB | **4,54 MB** | 1,1 MB/s |
| Programy, 42,7 MB | 8,68 MB | 8,93 MB | **8,44 MB** | 0,7 MB/s |
| Mieszane, 51,0 MB | 11,97 MB | 11,49 MB | **10,99 MB** | 0,8 MB/s |

Poziomy 10–12 są powolne także przy rozpakowywaniu i sięgają po 1–2 GB pamięci. Do codziennej pracy lepsze są poziomy 3–6. Na tekście, kodzie i programach poziomy 6 i 9 dają pliki o 1–8% większe niż 7z -mx9. Z RAR-em program nie był porównywany.

## Zanim zaczniesz

Program jest młody, więc ważne pliki trzymaj też poza archiwum.

- **Prognoza to przedział, nie obietnica.** W 168 próbach rozmiar mieścił się w podanym przedziale w 94%. Czas sprawdzaliśmy we wcześniejszej wersji, w 96 próbach: pakowania mieścił się w 92%, rozpakowania w 98%. Te same zestawy oglądaliśmy, wybierając sposób liczenia, więc na innych danych trafność może być nieco niższa. Najczęściej myli się przy zdjęciach i grafice: archiwum bywa mniejsze, niż zapowiada program. Pomiar na jednym komputerze.
- **Zapomnianego hasła nie da się odzyskać.** Nie ma tylnej furtki.
- Archiwów zaszyfrowanych „Każdy, kto ma SzyfroWizera” nie otworzy wersja 0.01. Pozostałe archiwa działają w obu wersjach.
- Szyfry pochodzą ze sprawdzonych bibliotek, ale całość nie przeszła niezależnego audytu bezpieczeństwa.
- Twofish, także w potrójnej kaskadzie, jest wielokrotnie wolniejszy od pozostałych szyfrów.

## Wiersz poleceń

`szw.exe` robi to samo bez okna:

```text
szw spakuj kopia.szw D:\Dokumenty --poziom 6 --szyfr xchacha20 --haslo -
szw spakuj kopia.szw D:\Dokumenty --bez-hasla komputer
szw spakuj kopia.szw D:\Stare --do-kosza
szw rozpakuj kopia.szw D:\Odzyskane
szw sprawdz kopia.szw
szw napraw uszkodzona.szw naprawiona.szw
```

Hasła domyślne działają także tutaj: `szw hasla-dodaj "Archiwa z pracy" --haslo -`, `szw hasla-lista`, `szw hasla-usun NR`.

`--haslo -` pyta o hasło, zamiast zostawiać je w historii poleceń. Pełna lista: `szw --help`.

## API dla AI

Claude i inne programy AI mogą używać SzyfroWizera przez MCP, bez okna albo w otwartym oknie. Gotowe wpisy i zgody są w Ustawieniach programu, w „API dla AI”. Na przykład dla Claude Code:

```text
claude mcp add --scope user szyfrowizer -- "C:\...\SzyfroWizer\szw.exe" mcp
```

Bez MCP to samo robi `szw api`. Narzędzia, zgody i zasady bezpieczeństwa opisuje [API.md](API.md).

## Budowanie ze źródeł

Potrzebny jest Rust z zestawem `x86_64-pc-windows-gnu` i MinGW-w64 (GCC).

```text
cargo build --release -p szw
cd okno\src-tauri
cargo build --release
```

Skopiuj `szw.exe` obok `SzyfroWizer.exe` i `WebView2Loader.dll`. Instalator składa Inno Setup 6: `ISCC /DWersja=1.08 /DProgram=FOLDER_PROGRAMU instalator\instalator.iss`. Testy silnika: `cargo test --release`. Porównania z 7-Zipem szukają go w `C:\Program Files\7-Zip`; inne miejsce poda zmienna `SZW_7ZIP`, a gdy programu nie ma, testy je pomijają.

| Folder | Co zawiera |
|---|---|
| `rdzen` | format SZW, pakowanie, naprawa, prognoza |
| `cm` | kompresor poziomów 10–12 |
| `szyfry` | szyfry, klucze i hasła |
| `obce` | ZIP, 7z, TAR, RAR i pozostałe formaty |
| `regulator` | podział procesora i pamięci |
| `harmonogram` | zadania w Harmonogramie Windows |
| `dziennik` | dziennik błędów bez haseł |
| `nazwy` | kolejność nazw na listach plików |
| `skojarzenia` | wpisy w Eksploratorze |
| `lacze` | połączenie konsoli z oknem i zgody dla AI |
| `cli` | `szw.exe`: wiersz poleceń i silnik okna |
| `okno` | okno programu (Tauri 2, HTML, CSS, JavaScript) |
| `instalator` | skrypt instalatora (Inno Setup 6) |

## Licencje

Kod SzyfroWizera nie ma jeszcze wybranej licencji. Możesz go czytać i używać gotowego programu; w sprawie innego wykorzystania napisz w [Issues](../../issues).

Użyte biblioteki zachowują własne licencje, zebrane w [LICENCJE_BIBLIOTEK.txt](LICENCJE_BIBLIOTEK.txt). Biblioteka `cabac` jest na licencji LGPL-3.0: możesz podmienić ją na zmienioną wersję i zbudować program z tych źródeł. Rozpakowywanie RAR korzysta z kodu UnRAR, którego nie wolno użyć do odtworzenia kompresora RAR ([warunki](LICENCJA_UnRAR.txt)).

Program powstał z pomocą Claude (Anthropic).

---

**In English:** SzyfroWizer is a Windows archiver with a Polish interface: strong compression, authenticated encryption, repairable archives and scheduled backups. It creates SZW, ZIP, 7z and TAR archives and extracts RAR as well. The current version is 1.08.
