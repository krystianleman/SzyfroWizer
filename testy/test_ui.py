"""Testy interfejsu na atrapie silnika: Edge bez okna (headless), z tym samym CSP co w Tauri.
Użycie: py -3.12 test_ui.py [--zrzuty FOLDER] [-k fragment_nazwy] [--tylko nazwa,nazwa]
"""
import functools, http.server, json, pathlib, re, sys, threading, time, traceback
from playwright.sync_api import sync_playwright
import wersja

OKNO = wersja.ZRODLA / "okno"
UI = OKNO / "ui"
CSP = "; ".join(f"{k} {v}" for k, v in json.loads((OKNO / "src-tauri/tauri.conf.json").read_text("utf-8"))["app"]["security"]["csp"].items())
ZRZUTY = pathlib.Path(sys.argv[sys.argv.index("--zrzuty") + 1]) if "--zrzuty" in sys.argv else None
FILTR = sys.argv[sys.argv.index("-k") + 1] if "-k" in sys.argv else ""
TYLKO = sys.argv[sys.argv.index("--tylko") + 1].split(",") if "--tylko" in sys.argv else None


class Serwer(http.server.SimpleHTTPRequestHandler):
    extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map, ".js": "text/javascript"}
    def end_headers(self):
        self.send_header("Content-Security-Policy", CSP)
        self.send_header("Cache-Control", "no-store")
        super().end_headers()
    def log_message(self, *a):
        pass


TESTY = []
def test(f):
    TESTY.append(f)
    return f


class Strona:
    """Strona z atrapą i skrótami; zbiera błędy konsoli i naruszenia CSP."""
    def __init__(self, przegladarka, adres, **kontekst):
        self.k = przegladarka.new_context(viewport={"width": 1240, "height": 780}, locale="pl-PL", **kontekst)
        self.p = self.k.new_page()
        self.bledy = []
        self.p.on("console", lambda m: m.type in ("error", "warning") and self.bledy.append(m.text))
        self.p.on("pageerror", lambda e: self.bledy.append(str(e)))
        self.p.goto(adres)
        self.czekaj("!!window.Atrapa && document.querySelectorAll('.wiersz:not([hidden])').length > 0", ms=45000)  # samo wczytanie: na zajętym komputerze trwa długo
    def folder(self, *kroki):
        for n in kroki:
            self.wiersz(n).dblclick()
            self.czekaj("n => [...document.querySelectorAll('#okruszki li:last-child')].some(x => x.textContent.includes(n))", arg=n.split(" (")[0].replace("Dane", "D:"))
    def wiersz(self, n):
        return self.p.locator(".wiersz:visible", has=self.p.locator(".nazwa span", has_text=re.compile("^" + re.escape(n))))
    def polecenia(self, cmd):
        return self.p.evaluate("c => Atrapa.polecenia.filter(x => x.cmd === c)", cmd)
    def upusc(self, *p):
        self.p.evaluate("p => Atrapa.upusc(p)", list(p))
    def pytanie(self, odpowiedz="Zostaw pliki"):
        """Pytanie o usunięcie źródeł: jest przy każdym pakowaniu z zaznaczoną opcją, czyli domyślnie."""
        self.p.get_by_role("heading", name="Usunąć pliki po spakowaniu?").wait_for()
        self.dialog().get_by_role("button", name=odpowiedz, exact=True).click()
    def dialog(self):
        return self.p.locator("dialog[open]").last
    def zrzut(self, n):
        if ZRZUTY:
            ZRZUTY.mkdir(parents=True, exist_ok=True)
            self.p.wait_for_timeout(250)
            self.p.screenshot(path=str(ZRZUTY / f"{n}.png"))
    def czekaj(self, js, arg=None, ms=8000):
        # wait_for_function używa eval, którego CSP słusznie zabrania
        koniec = time.time() + ms / 1000
        while not self.p.evaluate(js, arg):
            assert time.time() < koniec, "nie doczekałam się: " + js
            self.p.wait_for_timeout(20)


@test
def nazwy_jako_tekst(s):
    """Złośliwa nazwa pliku jest zwykłym tekstem, na dysku i w archiwum."""
    s.folder("Dane (D:)", "Projekty")
    s.zrzut("01_lista")
    assert s.p.locator("text=<img src=x onerror=alert(1)>.txt").count() == 1
    assert s.p.evaluate("document.querySelectorAll('.tresc img, .tresc b').length") == 0
    s.wiersz("kopia.szw").dblclick()
    s.p.locator("text=<b>gruby.txt").wait_for()
    assert s.p.evaluate("document.querySelectorAll('.tresc b').length") == 0


@test
def api_dla_ai(s):
    """Ekran „API dla AI”: zgody zapisują się od razu, a wyłączanie komputera jest na początku zabronione."""
    s.p.evaluate("import('./program.js').then((m) => { m.oknoProgramu(); })")
    s.p.get_by_role("button", name="Podłącz i ustaw zgody").click()
    s.p.locator("pre.do-kopiowania").first.wait_for()
    s.p.wait_for_timeout(500)  # koniec przejścia między okienkami
    s.zrzut("60_api")
    assert "szw.exe" in s.p.locator("pre.do-kopiowania").first.inner_text()
    p = s.p.get_by_label("Wyłączanie komputera")
    assert not p.is_checked()
    p.check()
    s.p.get_by_label("Nadpisywanie istniejących plików").uncheck()
    s.czekaj("Atrapa.zgody.wylaczanie && !Atrapa.zgody.nadpisywanie")
    assert s.p.evaluate("[...document.querySelectorAll('pre.do-kopiowania')].every((x) => x.getBoundingClientRect().right <= innerWidth)"), "wpis wystaje poza okno"


@test
def sortowanie_i_klawiatura(s):
    s.folder("Dane (D:)", "Projekty")
    nazwy = lambda: s.p.evaluate("[...document.querySelectorAll('.wiersz:not([hidden])')].sort((a,b)=>a.ariaRowIndex-b.ariaRowIndex).map(x=>x.querySelector('.nazwa span').textContent)")
    n = nazwy()
    assert n[:2] == ["Strona", "Umowy"] and n.index("raport 2.pdf") < n.index("raport 10.pdf"), n
    s.p.get_by_role("button", name="Rozmiar").click()
    assert nazwy()[2] == "nagranie.wav", nazwy()
    s.p.get_by_role("button", name="Nazwa", exact=True).click()
    s.p.locator("#lista").focus()
    s.p.keyboard.press("Home")
    s.p.keyboard.press("Shift+ArrowDown")
    assert "Zaznaczono 2 pozycje" in s.p.inner_text("#stan")
    s.p.keyboard.press("Control+a")
    assert "Zaznaczono 10 pozycji" in s.p.inner_text("#stan"), s.p.inner_text("#stan")
    s.p.keyboard.type("umo")
    s.p.keyboard.press("Enter")
    s.czekaj("document.querySelector('#okruszki li:last-child').textContent === 'Umowy'")
    s.p.keyboard.press("Backspace")
    s.czekaj("document.querySelector('.wiersz[aria-selected=true] .nazwa span')?.textContent === 'Umowy'")
    s.p.keyboard.press("Alt+ArrowLeft")
    s.czekaj("document.querySelector('#okruszki li:last-child').textContent === 'Umowy'")
    s.p.keyboard.press("Control+l")
    s.p.keyboard.type("D:\\Archiwa")
    s.p.keyboard.press("Enter")
    s.czekaj("document.querySelector('#okruszki li:last-child').textContent === 'Archiwa'")


@test
def sto_tysiecy_plikow(s):
    s.folder("Dane (D:)")
    t = time.time()
    s.folder("Wielki folder")
    s.czekaj("document.querySelector('#stan').textContent.replace(/\\s/g,'').includes('100000pozycji')")
    otwarcie = time.time() - t
    assert s.p.evaluate("document.querySelectorAll('.wiersz').length") < 90
    m = s.p.evaluate("""async () => {
      const l = document.getElementById('lista'), k = [];
      let t = performance.now();
      for (let i = 0; i < 90; i++) { l.scrollTop = (l.scrollHeight - l.clientHeight) * i / 89; await new Promise(requestAnimationFrame); const n = performance.now(); k.push(n - t); t = n; }
      await new Promise(requestAnimationFrame); await new Promise(requestAnimationFrame);
      const w = [...document.querySelectorAll('.wiersz:not([hidden])')].map(x => +x.ariaRowIndex);
      k.sort((a, b) => a - b);
      return { p95: k[85], max: k[89], ostatni: Math.max(...w), wysokosc: l.scrollHeight };
    }""")
    t = time.time()
    s.p.get_by_role("button", name="Rozmiar").click()
    sort = time.time() - t
    t = time.time()
    s.p.fill("#szukaj", "99999")
    s.czekaj("document.querySelectorAll('.wiersz:not([hidden])').length === 1")
    szuk = time.time() - t
    print(f"    otwarcie {otwarcie:.2f} s, klatka p95 {m['p95']:.0f} ms, max {m['max']:.0f} ms, sortowanie {sort:.2f} s, filtr {szuk:.2f} s")
    assert m["ostatni"] == 100001 and m["p95"] < 40 and otwarcie < 2.5 and sort < 1.5, m


@test
def archiwum_jak_folder(s):
    s.folder("Dane (D:)", "Archiwa")
    s.wiersz("tajne.szw").dblclick()
    d = s.dialog()
    d.get_by_label("Hasło", exact=True).fill("zle")
    d.get_by_role("button", name="Otwórz").click()
    s.p.get_by_text("To hasło nie pasuje.").wait_for()
    s.zrzut("02_haslo")
    s.dialog().get_by_label("Hasło", exact=True).fill("tajne123")
    s.p.keyboard.press("Enter")
    s.wiersz("dokumenty").wait_for()
    s.wiersz("dokumenty").dblclick()
    s.wiersz("2024").click()
    s.zrzut("03_wnetrze")
    s.p.click("[data-akcja=rozpakuj]")
    d = s.dialog()
    assert d.get_by_text("Czy po rozpakowaniu usunąć").count() == 0
    d.get_by_role("button", name="Rozpakuj", exact=True).click()
    r = s.polecenia("rozpakuj")[-1]
    assert sorted(r["wybrane"]) == ["dokumenty/2024/faktura 1.pdf", "dokumenty/2024/faktura 2.pdf"], r
    assert r["wewnetrzne"] is False   # wybrane pliki rozpakowują się dosłownie
    assert r["haslo"] == "tajne123" and r["po_sukcesie"] == "zostaw" and r["cel"] == "D:\\Archiwa\\tajne"


@test
def upuszczenie_kilku_archiwow(s):
    """Kilka archiwów, równolegle / po kolei, pytanie o usunięcie."""
    a = ["D:\\Archiwa\\faktury 2024.zip", "D:\\Archiwa\\projekt.7z", "D:\\Archiwa\\serwer.tar.gz"]
    s.p.evaluate("p => Atrapa.nad(p)", a)
    assert "Rozpakuj 3 archiwa" in s.p.inner_text("#upuszczanie")
    s.zrzut("04_upuszczanie")
    s.upusc(*a)
    s.p.get_by_role("heading", name="Rozpakuj 3 archiwa").wait_for()
    d = s.dialog()
    assert d.get_by_text("Czy po rozpakowaniu usunąć archiwa?").count() == 1
    assert d.get_by_label("Nie, zostaw je").is_checked()
    s.zrzut("05_rozpakuj_wiele")
    s.upusc("D:\\Archiwa\\kopia domowa.szw")
    s.p.get_by_role("heading", name="Rozpakuj 4 archiwa").wait_for()
    d.get_by_label("Usuń z listy: kopia domowa.szw").click()
    assert d.get_by_role("radio", name="Równolegle").count() == 0   # wybiera silnik, nie użytkownik
    s.p.evaluate("Atrapa.naraz = 1")
    d.get_by_label(re.compile("^Tak, przenieś do Kosza")).check()
    d.get_by_role("button", name="Rozpakuj", exact=True).click()
    r = s.polecenia("rozpakuj")
    assert [x["archiwum"] for x in r] == a and len({x["id"] for x in r}) == 3
    assert all(x["po_sukcesie"] == "kosz" and x["grupa"] == r[0]["grupa"] and x["grupa_ile"] == 3 and x["wybrane"] is None for x in r)
    assert [x["cel"] for x in r] == ["D:\\Archiwa\\faktury 2024", "D:\\Archiwa\\projekt", "D:\\Archiwa\\serwer"]
    s.p.get_by_text("Czeka na poprzednie archiwum").first.wait_for()
    s.p.locator("#grupy").get_by_text("każde archiwum samo").wait_for()
    assert "3 archiwa jedno po drugim, ok. 40 s (równolegle ok. 95 s): każde archiwum samo" in s.p.inner_text("#grupy"), s.p.inner_text("#grupy")
    s.zrzut("06_zadania_po_kolei")
    s.p.evaluate("Atrapa.predkosc = 5000")
    s.czekaj("document.querySelectorAll('#zakonczone .karta').length === 3")
    assert s.p.get_by_text("Archiwum przeniesione do Kosza.").count() == 3
    # wybór usuwania nie jest pamiętany
    s.upusc("D:\\Archiwa\\kopia domowa.szw", "D:\\Archiwa\\stare zdjęcia.rar")
    s.p.get_by_role("heading", name="Rozpakuj 2 archiwa").wait_for()
    assert s.dialog().get_by_label("Nie, zostaw je").is_checked()
    assert s.p.locator("#grupy p").count() == 0


@test
def archiwum_w_archiwum(s):
    """Opcja domyślnie włączona i zapamiętywana, także dla „Rozpakuj tutaj”; karta mówi, co rozpakowano z wnętrza."""
    s.p.evaluate("Atrapa.predkosc = 5000; Atrapa.wewnetrzne = ['środek.7z']")
    a, OPCJA = "D:\\Archiwa\\projekt.7z", "Od razu rozpakuj archiwum z wnętrza"
    s.upusc(a)
    d = s.dialog()
    assert d.get_by_label(OPCJA).is_checked()
    s.zrzut("05a_archiwum_w_archiwum")
    d.get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.get_by_text("Rozpakowano też archiwum z wnętrza: środek.7z.").wait_for()
    assert s.polecenia("rozpakuj")[-1]["wewnetrzne"] is True
    s.p.evaluate("Atrapa.wewnetrzne = []; Atrapa.uwagaWnetrza = 'archiwum z wnętrza „środek.7z” zostało nierozpakowane (potrzebne jest inne hasło lub klucz)'")
    s.p.evaluate("Atrapa.akcja('rozpakuj-tutaj', [%s])" % json.dumps(a))
    s.p.get_by_text("Archiwum z wnętrza „środek.7z” zostało nierozpakowane").wait_for()
    assert s.polecenia("rozpakuj")[-1]["wewnetrzne"] is True
    s.upusc(a)
    s.dialog().get_by_label(OPCJA).uncheck()
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.czekaj("Atrapa.polecenia.filter(x => x.cmd === 'rozpakuj').length === 3")
    s.p.evaluate("Atrapa.akcja('rozpakuj-tutaj', [%s])" % json.dumps(a))
    s.czekaj("Atrapa.polecenia.filter(x => x.cmd === 'rozpakuj').length === 4")
    assert [x["wewnetrzne"] for x in s.polecenia("rozpakuj")] == [True, True, False, False]


@test
def upuszczenie_mieszanki(s):
    s.upusc("D:\\Archiwa\\projekt.7z", "D:\\notatki.txt")
    s.p.get_by_role("heading", name="Co zrobić z upuszczonymi plikami?").wait_for()
    s.zrzut("07_mieszanka")
    s.dialog().get_by_role("button", name="Spakuj wszystko razem").click()
    s.p.get_by_role("heading", name="Spakuj: 2 pozycje").wait_for()
    s.p.keyboard.press("Escape")
    s.upusc("D:\\notatki.txt")
    s.p.get_by_role("heading", name="Spakuj: notatki.txt").wait_for()


@test
def pakowanie_prognoza_i_tryb_odwrotny(s):
    s.folder("Dane (D:)", "Projekty")
    s.wiersz("nagranie.wav").click()
    s.p.click("[data-akcja=spakuj]")
    d = s.dialog()
    d.locator(".prognoza tbody tr").nth(12).wait_for()
    s.zrzut("08_kompresja")
    assert d.locator(".prognoza tbody td:nth-child(2)").all_inner_texts() == ["–"] + ["Zstandard"] * 4 + ["LZMA2"] * 5 + ["CM"] * 3
    assert "Poziom 6: mocny, LZMA2" in d.inner_text()
    # zmiana dysku docelowego liczy prognozę od nowa, zmiana folderu na tym samym dysku nie
    def policzone(n):
        s.czekaj("n => Atrapa.polecenia.filter(x => x.cmd === 'prognoza').length === n", arg=n)
        s.p.wait_for_timeout(900)
        q = s.polecenia("prognoza")
        assert len(q) == n, len(q)
        return q[-1]["cel"]
    n = len(s.polecenia("prognoza"))
    d.get_by_role("tab", name="Cel").click()
    d.get_by_label("Folder", exact=True).fill("E:\\Kopie")
    assert policzone(n + 1).startswith("E:\\Kopie\\")
    d.get_by_label("Folder", exact=True).fill("E:\\")
    policzone(n + 1)
    d.get_by_label("Folder", exact=True).fill("D:\\Projekty")
    policzone(n + 2)
    d.get_by_role("tab", name="Kompresja").click()
    d.locator("input[type=range]").focus()
    s.p.keyboard.press("ArrowRight")
    assert "Poziom 7" in d.inner_text()
    d.get_by_text("Mam tyle czasu").click()
    d.get_by_label("Granica").fill("1")
    s.p.get_by_text("Wybrany poziom").wait_for()
    p = s.p.evaluate("+document.querySelector('.suwak').value")
    assert p == 7, p   # 640 MB: poziom 7 najwyżej ok. 59 s, poziom 8 już ponad minutę
    s.zrzut("09_mam_czas")
    d.get_by_label("Granica").fill("0.1")
    assert "Za mało czasu" not in d.inner_text()
    d.get_by_text("Ma się zmieścić w").click()
    d.get_by_label("Jednostka").select_option("1048576")
    d.get_by_label("Granica").fill("300")
    p = s.p.evaluate("+document.querySelector('.suwak').value")
    assert p == 7, p   # najszybszy poziom z górną granicą poniżej 300 MB
    d.get_by_label("Granica").fill("50")
    assert "Nie zmieści się" in d.inner_text()
    d.get_by_role("tab", name="Cel").click()
    s.zrzut("10_cel")
    d.get_by_role("button", name="Spakuj", exact=True).click()
    s.pytanie()
    s.czekaj("Atrapa.polecenia.some((x) => x.cmd === 'spakuj')")
    c = s.polecenia("spakuj")[-1]
    assert c["cel"] == "D:\\Projekty\\nagranie.szw" and c["poziom"] == 7 and c["szyfr"] == "" and c["naprawa"] == 3 and c["test_po"] is True, c
    pola = "wejscie cel format poziom duplikaty wnetrze filtry turbo naprawa szyfr kdf sila haslo plik_klucz klucze haslo_klucza bez_hasla ukryj_nazwy slownik_mb watki ram_mb test_po czesci_mb id cmd karta".split()
    assert set(c) == set(pola), set(c) ^ set(pola)


@test
def szyfrowanie_i_tajnosc_hasel(s):
    s.folder("Dane (D:)", "Projekty")
    s.wiersz("plan pracy.docx").click()
    s.p.click("[data-akcja=zaszyfruj]")
    d = s.dialog()
    s.zrzut("11_szyfrowanie")
    d.get_by_label("Hasło", exact=True).fill("Kasia2024")
    assert "Słabe" in d.locator(".sila").inner_text(), d.locator(".sila").inner_text()
    d.get_by_label("Hasło", exact=True).fill("SEKRET-most w chmurach pije herbatę")
    assert "Bardzo dobre" in d.locator(".sila").inner_text()
    d.get_by_label("Powtórz hasło").fill("inne")
    d.get_by_role("button", name="Zaszyfruj", exact=True).click()
    d.get_by_text("Hasła się różnią").wait_for()
    assert not s.polecenia("zaszyfruj")
    d.get_by_label("Powtórz hasło").fill("SEKRET-most w chmurach pije herbatę")
    d.get_by_text("Kaskada", exact=True).click()
    d.get_by_text("Zaawansowane").last.click()
    d.get_by_role("button", name="Dodaj warstwę").click()
    s.zrzut("12_zaawansowane")
    assert not re.search(r"\b(false|undefined|null|NaN)\b", d.inner_text()), d.inner_text()
    d.get_by_role("button", name="Zapisz profil").click()
    s.dialog().get_by_label("Nazwa profilu").fill("Sejf")
    s.dialog().get_by_role("button", name="Zapisz", exact=True).click()
    d = s.dialog()
    d.get_by_role("button", name="Zaszyfruj", exact=True).click()
    assert "Bez hasła lub klucza nie odzyskasz" in s.dialog().inner_text()
    s.pytanie()
    c = s.polecenia("zaszyfruj")[-1]
    assert c["szyfr"] == "aes-gcm-256+xchacha20+serpent-256" and c["poziom"] == 0 and c["haslo"].startswith("SEKRET"), c
    pamiec = s.p.evaluate("JSON.stringify(localStorage) + JSON.stringify(sessionStorage) + document.documentElement.outerHTML")
    assert "Sejf" in pamiec and "SEKRET" not in pamiec
    assert "SEKRET" not in s.p.evaluate("(async () => JSON.stringify((await import('./zadania.js')).wszystkieZadania().map(z => [z.cmd, z.uklad])))()")


@test
def zamykanie_kluczem(s):
    s.folder("Dane (D:)", "Projekty")
    s.wiersz("plan pracy.docx").click()
    s.p.click("[data-akcja=zaszyfruj]")
    d = s.dialog()
    d.get_by_text("Kluczem", exact=True).click()
    assert not d.get_by_label("Hasło", exact=True).is_visible()
    d.get_by_role("button", name="Utwórz nowy zestaw kluczy").click()
    n = s.dialog()
    b = n.get_by_role("button", name="Utwórz zestaw kluczy")
    b.click()
    n.get_by_text("Wybierz folder na klucze").wait_for()
    n.get_by_label("Folder na klucze").fill("E:\\Kopie\\")
    n.get_by_label("Nazwa zestawu").fill("a:b")
    b.click()
    n.get_by_text("Nazwa nie może zawierać").wait_for()
    n.get_by_label("Nazwa zestawu").fill("ja")
    n.get_by_text("ja.szwklucz (prywatny) i ja.szwpub (publiczny)").wait_for()
    b.click()
    n.get_by_text("Potwierdź, że zrobisz kopię").wait_for()
    n.get_by_label(re.compile("Rozumiem")).check()
    s.zrzut("13_nowa_para")
    b.click()
    n.get_by_text("7F3A-91C2").wait_for()
    n.get_by_role("button", name="Użyj tego klucza").click()
    s.zrzut("14_kluczem")
    s.dialog().get_by_role("button", name="Zaszyfruj", exact=True).click()
    s.pytanie()
    s.czekaj("Atrapa.polecenia.some(x => x.cmd === 'zaszyfruj')")
    c = s.polecenia("zaszyfruj")[-1]
    assert c["klucze"] == ["E:\\Kopie\\ja.szwklucz"] and c["haslo"] == "", c


@test
def bez_hasla(s):
    """Klucz tego komputera z kopią i archiwum otwarte dla każdego; pola haseł znikają i nic z nich nie wychodzi."""
    s.folder("Dane (D:)", "Projekty")
    s.wiersz("plan pracy.docx").click()
    s.p.click("[data-akcja=zaszyfruj]")
    d = s.dialog()
    d.get_by_label("Hasło", exact=True).fill("zostalo-w-polu")
    d.get_by_text("Bez hasła", exact=True).click()
    assert not d.get_by_label("Hasło", exact=True).is_visible()
    assert d.get_by_label("Tylko ten komputer").is_checked()
    d.get_by_text("Klucz powstanie sam").wait_for()
    assert "na zawsze" in d.inner_text()
    s.zrzut("14a_bez_hasla")
    d.get_by_role("button", name="Zapisz kopię klucza").click()
    n = s.dialog()
    n.get_by_label("Gdzie zapisać").fill("E:\\Kopie\\tu")
    n.get_by_role("button", name="Zapisz kopię", exact=True).click()
    d.get_by_text("Kopia klucza została zapisana").wait_for()
    assert s.polecenia("klucz_komputera_kopia")[-1]["prywatny"] == "E:\\Kopie\\tu.szwklucz"
    d.get_by_role("button", name="Zaszyfruj", exact=True).click()
    s.pytanie()
    s.czekaj("Atrapa.polecenia.some(x => x.cmd === 'zaszyfruj')")
    c = s.polecenia("zaszyfruj")[-1]
    assert c["bez_hasla"] == "komputer" and c["haslo"] == "" and c["klucze"] == [] and c["szyfr"] == "xchacha20" and "bez" not in c, c
    # otwarte dla każdego, z wyraźnym ostrzeżeniem
    s.wiersz("Umowy").click()
    s.p.click("[data-akcja=zaszyfruj]")
    d = s.dialog()
    d.get_by_text("Bez hasła", exact=True).click()
    d.get_by_label("Każdy, kto ma SzyfroWizera").check()
    assert "Nie używaj tego do poufnych plików" in d.inner_text() and not d.get_by_role("button", name="kopię").is_visible()
    s.zrzut("14b_otwarte")
    d.get_by_role("button", name="Zaszyfruj", exact=True).click()
    s.pytanie()
    s.czekaj("Atrapa.polecenia.filter(x => x.cmd === 'zaszyfruj').length === 2")
    assert s.polecenia("zaszyfruj")[-1]["bez_hasla"] == "otwarte"
    # powrót do hasła: znacznik „bez hasła” nie zostaje
    s.wiersz("Strona").click()
    s.p.click("[data-akcja=zaszyfruj]")
    d = s.dialog()
    d.get_by_text("Bez hasła", exact=True).click()
    d.get_by_text("Hasłem", exact=True).click()
    d.get_by_label("Hasło", exact=True).fill("abc")
    d.get_by_label("Powtórz hasło").fill("abc")
    d.get_by_role("button", name="Zaszyfruj", exact=True).click()
    s.pytanie()
    s.czekaj("Atrapa.polecenia.filter(x => x.cmd === 'zaszyfruj').length === 3")
    c = s.polecenia("zaszyfruj")[-1]
    assert c["bez_hasla"] == "" and c["haslo"] == "abc", c


@test
def wczytanie_kopii_klucza(s):
    s.p.click("[data-akcja=klucze]")
    d = s.dialog()
    d.get_by_role("tab", name="Ten komputer").click()
    d.get_by_role("button", name="Wczytaj kopię").click()
    d.get_by_text("Wskaż plik kopii").wait_for()
    d.get_by_label("Kopia klucza (.szwklucz)").fill("E:\\Kopie\\tu.szwklucz")
    d.get_by_role("button", name="Wczytaj kopię").click()
    d.get_by_text("chroniony hasłem").wait_for()
    d.get_by_label("Hasło kopii, jeśli było").fill("k1")
    s.zrzut("14c_ten_komputer")
    d.get_by_role("button", name="Wczytaj kopię").click()
    s.p.get_by_text("Klucz wczytany").wait_for()
    assert d.get_by_label("Hasło kopii, jeśli było").input_value() == ""
    # wczytany klucz tylko otwiera; do nowych archiwów trafia dopiero po przycisku i potwierdzeniu
    b = d.get_by_role("button", name="Używaj do nowych archiwów")
    b.wait_for()
    assert "51C0-22AB-9E17-004D" in d.inner_text() and "A90D-3C77-E1F2-5B08" in d.inner_text()
    s.zrzut("14d_wczytany_klucz")
    b.click()
    n = s.dialog()
    assert "każdy, kto ma kopię klucza A90D-3C77-E1F2-5B08" in n.inner_text()
    n.get_by_role("button", name="Anuluj").click()
    assert s.polecenia("klucz_komputera_uzywaj") == []
    b.click()
    s.dialog().get_by_role("button", name="Używaj tego klucza").click()
    s.p.get_by_text("Nowe archiwa zamyka teraz klucz").wait_for()
    assert [x["odcisk"] for x in s.polecenia("klucz_komputera_uzywaj")] == ["A90D-3C77-E1F2-5B08"]
    d.locator("li", has_text="51C0-22AB-9E17-004D").wait_for()


@test
def nowy_wlasny_klucz(s):
    s.p.evaluate("Atrapa.niepewnyKlucz()")
    s.p.click("[data-akcja=klucze]")
    d = s.dialog()
    d.get_by_role("tab", name="Ten komputer").click()
    d.get_by_text("Nie wiadomo, czy ten klucz powstał").wait_for()
    d.get_by_role("button", name="To mój klucz").wait_for()
    s.zrzut("14e_niepewny_klucz")
    b = d.get_by_role("button", name="Utwórz nowy własny klucz")
    b.click()
    s.dialog().get_by_role("button", name="Anuluj").click()
    assert s.polecenia("klucz_komputera_nowy") == []
    b.click()
    s.dialog().get_by_role("button", name="Utwórz klucz").click()
    s.p.get_by_text("Nowe archiwa zamyka teraz klucz 7E44").wait_for()
    d.locator("li", has_text="51C0-22AB-9E17-004D").wait_for()
    assert "Nie wiadomo, czy" not in d.inner_text()
    assert d.get_by_role("button", name="To mój klucz").count() == 0


@test
def formaty_obce(s):
    s.folder("Dane (D:)", "Projekty")
    s.wiersz("Umowy").click()
    s.p.click("[data-akcja=spakuj]")
    d = s.dialog()
    d.get_by_role("tab", name="Cel").click()
    d.get_by_label("Format").select_option("zip")
    d.get_by_role("tab", name="Szyfrowanie").click()
    d.get_by_text("AES-256, otworzy je każdy").click()
    s.zrzut("15_zip")
    d.get_by_label("Hasło", exact=True).fill("x1")
    d.get_by_label("Powtórz hasło").fill("x1")
    d.get_by_role("button", name="Spakuj", exact=True).click()
    s.pytanie()
    s.czekaj("Atrapa.polecenia.some(x => x.cmd === 'spakuj')")
    c = s.polecenia("spakuj")[-1]
    assert c["cel"].endswith("\\Umowy.zip") and c["format"] == "zip" and c["naprawa"] == 0 and c["haslo"] == "x1" and c["poziom"] <= 9, c


@test
def metoda_przy_poziomie(s):
    """Nazwa metody idzie za formatem i poziomem, a okno 640 px nie dostaje poziomego paska."""
    s.folder("Dane (D:)", "Projekty")
    s.wiersz("nagranie.wav").click()
    s.p.click("[data-akcja=spakuj]")
    d = s.dialog()
    d.locator(".prognoza tbody tr").nth(12).wait_for()
    napis, suwak = d.locator("p.etykieta", has_text="Poziom"), d.locator(".suwak")
    def poziom(n):
        suwak.evaluate("(e, n) => { e.value = n; e.dispatchEvent(new Event('input')); }", n)
        return d.locator(".zakladka:visible p.etykieta").first.inner_text()
    assert poziom(0) == "Poziom 0: bez kompresji"
    assert poziom(4) == "Poziom 4: szybki, Zstandard"
    assert poziom(9) == "Poziom 9: mocny, LZMA2"
    assert poziom(10) == "Poziom 10: ekstremalny, CM (mieszanie modeli), rozpakowanie trwa tyle co pakowanie"
    assert suwak.get_attribute("aria-valuetext") == napis.inner_text()
    s.p.set_viewport_size({"width": 640, "height": 480})
    m = d.evaluate("d => [...d.querySelectorAll('.d-tresc, .prognoza')].map(e => e.scrollWidth - e.clientWidth)")
    assert max(m) <= 0, m
    s.zrzut("08_kompresja_640")
    s.p.set_viewport_size({"width": 1240, "height": 780})
    for f, zero, szosty in [("zip", "bez kompresji", "mocny, Deflate"), ("7z", "bez kompresji", "mocny, LZMA2"), ("tar.gz", "bez kompresji", "mocny, Deflate"),
                            ("tar.xz", "najszybszy, LZMA2", "mocny, LZMA2"), ("tar.zst", "najszybszy, Zstandard", "mocny, Zstandard")]:
        d.get_by_role("tab", name="Cel").click()
        d.get_by_label("Format", exact=True).select_option(f)
        d.get_by_role("tab", name="Kompresja").click()
        assert (poziom(0), poziom(6)) == ("Poziom 0: " + zero, "Poziom 6: " + szosty), (f, poziom(0), poziom(6))
    d.get_by_role("tab", name="Cel").click()
    d.get_by_label("Format", exact=True).select_option("tar")
    d.get_by_role("tab", name="Kompresja").click()
    assert poziom(6) == "TAR nie kompresuje, poziom nic nie zmienia"


@test
def zadania_pauza_kolejnosc_anuluj(s):
    s.p.evaluate("Atrapa.predkosc = 15")
    s.upusc("D:\\Archiwa\\faktury 2024.zip", "D:\\Archiwa\\projekt.7z", "D:\\Archiwa\\serwer.tar.gz")
    s.p.get_by_role("heading", name="Rozpakuj 3 archiwa").wait_for()
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.get_by_text("koniec ok.").first.wait_for()
    s.p.wait_for_timeout(1500)
    s.zrzut("16_zadania")
    # dolny pasek: karty z równymi marginesami i nic nie wychodzi poza krawędź
    m = s.p.evaluate("""(() => { const z = document.getElementById('zadania').getBoundingClientRect(), k = document.querySelector('#trwajace .karta').getBoundingClientRect();
      return [z.width, k.left - z.left, z.right - k.right, [...document.querySelectorAll('#mierniki dd, .karta-etap, .bieg-nazwa')].every(e => e.scrollWidth <= e.clientWidth + 1)]; })()""")
    assert m[0] >= 380 and abs(m[1] - m[2]) <= 4 and m[3], m
    k = s.p.locator("#trwajace .karta")
    k.nth(0).get_by_role("button", name="Pauza").click()
    assert "Wstrzymane" in k.nth(0).inner_text() and "Wstrzymane" not in k.nth(1).inner_text()
    # przyciski mają widoczne podpisy, a krzyżyk „Usuń z listy” dopiero po zakończeniu
    assert "Wznów" in k.nth(0).inner_text() and "Anuluj" in k.nth(0).inner_text()
    assert not k.nth(0).get_by_role("button", name="Usuń z listy").is_visible()
    # w pauzie zostaje czas pracy, znika godzina końca
    assert re.search(r"Trwa \S+ (s|min), po wznowieniu ok\. ", k.nth(0).inner_text()) and "koniec" not in k.nth(0).inner_text(), k.nth(0).inner_text()
    assert re.search(r"Trwa \S+ (s|min), zostało ok\. .+, koniec (jutro )?ok\. \d+:\d\d", k.nth(1).inner_text()), k.nth(1).inner_text()
    s.zrzut("16a_wstrzymane")
    k.nth(0).get_by_role("button", name="Wznów").click()
    assert [x["cmd"] for x in s.p.evaluate("Atrapa.polecenia")][-2:] == ["pauza", "wznow"]
    ids = [x["id"] for x in s.polecenia("rozpakuj")]
    u, cel = k.nth(2).locator(".uchwyt").bounding_box(), k.nth(0).bounding_box()
    s.p.mouse.move(u["x"] + 8, u["y"] + 12)
    s.p.mouse.down()
    s.p.mouse.move(u["x"] + 8, u["y"] - 60, steps=6)
    s.p.mouse.move(u["x"] + 8, cel["y"] - 5, steps=12)
    s.zrzut("17_przeciaganie")
    s.p.mouse.up()
    assert s.polecenia("kolejnosc")[-1]["ids"] == [ids[2], ids[0], ids[1]], s.polecenia("kolejnosc")
    k.nth(0).locator(".uchwyt").focus()
    s.p.keyboard.press("ArrowDown")
    assert s.polecenia("kolejnosc")[-1]["ids"] == [ids[0], ids[2], ids[1]]
    k.nth(1).get_by_role("button", name="Anuluj").click()
    s.czekaj("document.querySelectorAll('#zakonczone .karta').length === 1")
    assert "anulowane" in s.p.inner_text("#zakonczone")
    assert s.p.evaluate("Atrapa.ile") == 2


@test
def uklad_dolny_pasek(s):
    """Zadania na dole: rosną do połowy, potem przewijanie w pionie; długa ścieżka nie rozpycha karty; obciążenie na dole lewego paska."""
    s.p.evaluate("Atrapa.predkosc = 1; Atrapa.plik = 'Wideo/Anime/' + 'bardzo długa nazwa pliku '.repeat(30) + '.mkv'")
    miary = """(() => { const r = q => document.querySelector(q).getBoundingClientRect(), z = r('#zadania'), b = r('.bok'), k = r('.srodek'), m = r('.silnik'), l = document.getElementById('karty');
      return { zad: z.height, cale: k.height, dol: Math.abs(z.bottom - innerHeight), lewo: z.left - b.right, prawo: innerWidth - k.right, silnik: Math.abs(m.bottom - innerHeight), silnikX: m.right - b.right, bok: b.width,
        poziomo: l.scrollWidth - l.clientWidth, pionowo: l.scrollHeight - l.clientHeight, strona: document.documentElement.scrollWidth - innerWidth }; })()"""
    pusty = s.p.evaluate(miary)
    assert pusty["zad"] < 60 and pusty["bok"] > 216, pusty
    def dodaj(ile, od):
        s.p.evaluate("([n, od]) => import('./zadania.js').then(z => { for (let i = 0; i < n; i++) z.zlec({ rodzaj: 'spakuj', nazwa: 'Wideo ' + (od + i) + '.szw', cmd: { cmd: 'spakuj', wejscie: [], cel: 'E:\\\\w' + (od + i) + '.szw' } }); })", [ile, od])
        s.p.wait_for_timeout(900)
        return s.p.evaluate(miary)
    jeden = dodaj(1, 0)
    s.zrzut("16b_jedno_zadanie")
    assert pusty["zad"] < jeden["zad"] < 150 and jeden["pionowo"] <= 0, jeden
    duzo = dodaj(8, 1)
    s.zrzut("16c_wiele_zadan")
    assert abs(duzo["zad"] - duzo["cale"] / 2) < 2 and duzo["pionowo"] > 0, duzo
    for szer, wys in ((1240, 780), (1000, 600), (800, 600), (640, 420)):
        s.p.set_viewport_size({"width": szer, "height": wys})
        s.p.wait_for_timeout(150)
        m = s.p.evaluate(miary)
        s.zrzut(f"16d_{szer}")
        # wiersz czasu widać cały, także w wąskim oknie
        cz = s.p.evaluate("(() => { const p = document.querySelector('.karta-opis p'); return [p.textContent, p.scrollWidth <= p.clientWidth + 1, p.getBoundingClientRect().height]; })()")
        assert "koniec" in cz[0] and cz[1] and cz[2] < 45, (szer, cz)
        assert m["poziomo"] <= 0 and m["strona"] <= 0 and m["prawo"] < 1 and m["silnik"] < 1 and m["zad"] <= m["cale"] / 2 + 1, (szer, m)
        assert (szer <= 760 or m["dol"] < 1 and abs(m["lewo"]) < 1), (szer, m)
        assert s.p.locator("#lista").bounding_box()["height"] > 60, szer
    s.p.keyboard.press("Control+j")
    assert not s.p.locator("#zadania").is_visible() and s.p.locator("#mierniki").is_visible()


@test
def usuwanie_zrodel(s):
    """Opcja jest domyślnie zaznaczona, niezapamiętywana, wymusza test odczytu i zawsze pyta przed pakowaniem."""
    s.p.evaluate("Atrapa.predkosc = 5000")
    s.folder("Dane (D:)", "Projekty")
    OPCJA = "Usuń pliki źródłowe po archiwizacji"
    def okno(n):
        s.wiersz(n).click()
        s.p.click("[data-akcja=spakuj]")
        d = s.dialog()
        d.get_by_role("tab", name="Ochrona").click()
        t = d.get_by_label("Po zakończeniu sprawdź")
        assert t.is_checked() and t.is_disabled()
        d.get_by_role("tab", name="Cel").click()
        o = d.get_by_label(OPCJA)
        assert o.is_checked() and o.is_enabled()
        return d, o
    pakuj = lambda d: d.get_by_role("button", name="Spakuj", exact=True).click()
    d, o = okno("Umowy")
    s.zrzut("10a_usun_zrodla")
    d.get_by_label("Folder", exact=True).fill("D:\\Projekty\\Umowy")
    pakuj(d)
    d.get_by_text("Archiwum powstałoby w folderze, który ma zostać usunięty").wait_for()
    assert not s.polecenia("spakuj")
    d.get_by_label("Folder", exact=True).fill("D:\\Projekty")
    # „Wróć” i Esc niczego nie zlecają, ustawienia zostają otwarte
    pakuj(d)
    s.p.get_by_role("heading", name="Usunąć pliki po spakowaniu?").wait_for()
    assert "D:\\Projekty\\Umowy" in s.dialog().inner_text() and "szyfrowane" not in s.dialog().inner_text()
    s.zrzut("10b_pytanie")
    # w trakcie pytania lista plików nie może urosnąć
    s.upusc("D:\\notatki.txt")
    s.p.get_by_text("Dokończ najpierw otwarte okienko").wait_for()
    s.pytanie("Wróć")
    pakuj(d)
    s.p.get_by_role("heading", name="Usunąć pliki po spakowaniu?").wait_for()
    s.p.keyboard.press("Escape")
    s.p.wait_for_timeout(100)
    assert not s.polecenia("spakuj") and d.get_by_label("Nazwa archiwum").is_visible()
    pakuj(d)
    s.pytanie("Usuń po spakowaniu")
    s.p.get_by_text("Pliki źródłowe przeniesione do Kosza.").wait_for()
    s.zrzut("16e_zrodla_usuniete")
    c = s.polecenia("spakuj")[-1]
    assert c["po_sukcesie"] == "kosz" and c["test_po"] is True and c["wejscie"] == ["D:\\Projekty\\Umowy"], c
    s.czekaj("![...document.querySelectorAll('.wiersz:not([hidden]) .nazwa span')].some(x => x.textContent === 'Umowy')")
    assert "po_sukcesie" not in s.p.evaluate("JSON.stringify(localStorage)")
    # silnik odmówił: karta mówi dlaczego
    s.p.evaluate("Atrapa.zmienione = true")
    d, o = okno("Strona")
    pakuj(d)
    s.pytanie("Usuń po spakowaniu")
    s.p.get_by_text("Pliki źródłowe zostały, bo w trakcie pakowania").wait_for()
    # „Zostaw pliki”: polecenie nie ma tego pola
    d, o = okno("nagranie.wav")
    pakuj(d)
    s.pytanie()
    s.czekaj("Atrapa.polecenia.filter(x => x.cmd === 'spakuj').length === 3")
    assert "po_sukcesie" not in s.polecenia("spakuj")[-1]
    # odznaczone: bez pytania, a test odczytu znowu można wyłączyć
    d, o = okno("prezentacja.pptx")
    o.uncheck()
    d.get_by_role("tab", name="Ochrona").click()
    d.get_by_label("Po zakończeniu sprawdź").uncheck()
    pakuj(d)
    s.czekaj("Atrapa.polecenia.filter(x => x.cmd === 'spakuj').length === 4")
    c = s.polecenia("spakuj")[-1]
    assert "po_sukcesie" not in c and c["test_po"] is False, c
    okno("nagranie.wav")   # następnym razem znowu zaznaczone, mimo zapamiętanego wyłączenia testu


@test
def usuwanie_niemozliwe(s):
    """Cały dysk, pendrive i sieć: opcja wyłączona z wyjaśnieniem i bez pytania, na które silnik i tak by odmówił."""
    for sciezka, opis in (("D:\\", "Całego dysku nie można"), ("E:\\Kopie", "nie ma Kosza"), ("\\\\nas\\dane\\x", "nie ma Kosza")):
        s.p.evaluate("p => { import('./ustawienia.js').then(m => m.oknoPakowania([p])); }", sciezka)
        d = s.p.locator("dialog[open]")
        d.get_by_role("tab", name="Cel").click()
        d.get_by_text(opis).wait_for()
        o = d.get_by_label("Usuń pliki źródłowe po archiwizacji")
        assert o.is_disabled() and not o.is_checked(), sciezka
        d.get_by_role("tab", name="Ochrona").click()
        assert d.get_by_label("Po zakończeniu sprawdź").is_enabled()
        if sciezka.startswith("E:"):
            d.get_by_role("button", name="Spakuj", exact=True).click()
            s.czekaj("Atrapa.polecenia.some(x => x.cmd === 'spakuj')")
            assert "po_sukcesie" not in s.polecenia("spakuj")[-1]
        else:
            s.p.keyboard.press("Escape")
        s.czekaj("!document.querySelector('dialog[open]')")


@test
def dyski_w_pasku(s):
    """Pasek boczny: wolne i zajęte miejsce, odświeżane bez zwijania folderów; dyski dołożone i odłączone."""
    GB = 1073741824
    w = lambda: [x.replace("\xa0", " ") for x in s.p.locator("#drzewo .pojemnosc:visible span").all_inner_texts()]
    assert w() == ["wolne 81 GB, zajęte 395 GB", "wolne 640 GB, zajęte 1,2 TB", "wolne 20 GB, zajęte 38 GB"], w()
    assert abs(s.p.evaluate("parseFloat(document.querySelector('.zajetosc i').style.width)") - 395 / 476 * 100) < .1
    assert s.p.evaluate("[...document.querySelectorAll('.pojemnosc span')].every(e => e.scrollWidth <= e.clientWidth)")
    s.zrzut("02_dyski")
    d = s.p.get_by_role("tree", name="Foldery")
    d.get_by_text("Dane (D:)").dblclick()
    d.get_by_text("Projekty").wait_for()
    # samo z siebie, w ciągu kilku sekund: mało miejsca, nowy dysk, odłączony dysk
    s.p.evaluate("""g => { Atrapa.dyski = [Atrapa.dyski[0], { ...Atrapa.dyski[1], wolne: 90 * g },
      { sciezka: 'G:\\\\', nazwa: '', rodzaj: 'sieciowy', wolne: 0, calosc: 0 }, { sciezka: 'H:\\\\', nazwa: 'Pendrive', rodzaj: 'wymienny', wolne: 5 * g, calosc: 8 * g }]; }""", GB)
    d.get_by_text("Pendrive (H:)").wait_for()
    assert w()[1:] == ["wolne 90 GB, zajęte 1,7 TB", "wolne 5 GB, zajęte 3 GB"], w()
    assert d.get_by_text("(E:)").count() == 0 and d.get_by_text("Dysk sieciowy (G:)").is_visible()
    assert s.p.evaluate("[...document.querySelectorAll('.pojemnosc')].map(e => e.classList.contains('malo'))") == [False, True, False, False]
    assert d.get_by_text("Projekty").is_visible(), "odświeżenie zwinęło folder"
    kol = s.p.evaluate("[...document.querySelectorAll('#drzewo > li')].filter(x => x._cel).slice(-4).map(x => x._cel.sciezka[0]).join('')")
    assert kol == "CDGH", kol
    # w tle nie pyta
    s.p.evaluate("Atrapa.emituj('widocznosc', false)")
    n = s.p.evaluate("Atrapa.pytaniaODyski")
    s.p.wait_for_timeout(5500)
    assert s.p.evaluate("Atrapa.pytaniaODyski") == n
    s.p.evaluate("Atrapa.emituj('widocznosc', true)")
    s.czekaj("n => Atrapa.pytaniaODyski > n", arg=n)


@test
def mierniki_cztery(s):
    """CPU, RAM, GPU i dysk; pasek płynie przez całą sekundę między próbkami; brak karty nie psuje reszty."""
    s.p.evaluate("Atrapa.bieg = 3")
    dl = lambda: s.p.inner_text("#mierniki").replace("\xa0", " ")
    s.czekaj("document.querySelector('#mierniki').textContent.includes('Dysk D:52%')")
    assert re.findall(r"CPU|RAM|GPU|Dysk", dl()) == ["CPU", "RAM", "GPU", "Dysk"] and "7%" in dl() and "140 MB/s" in dl(), dl()
    assert s.p.evaluate("getComputedStyle(document.querySelector('.miernik i')).transitionDuration") == "1s"
    s.zrzut("41_mierniki")
    s.p.evaluate("Atrapa.mierniki = { gpu: null, dysk: { nazwa: 'C: E: F:', procent: 100, szybkosc: 7.2e9 } }")
    s.czekaj("document.querySelector('#mierniki').textContent.includes('Dysk C: E: F:100%')")
    assert "brak danych" in dl()
    assert s.p.evaluate("[...document.querySelectorAll('#mierniki dd, #mierniki dt')].every(e => e.scrollWidth <= e.clientWidth + 1)")
    s.p.evaluate("Atrapa.mierniki = { gpu: 0, dysk: null }")
    s.czekaj("document.querySelector('#mierniki').textContent.endsWith('Dyskbrak danych')")
    assert "0%" in dl()


@test
def haslo_dla_zadania_i_dla_reszty(s):
    s.upusc("D:\\Archiwa\\tajne.szw", "D:\\Archiwa\\kopia domowa.szw")
    s.p.get_by_role("heading", name="Rozpakuj 2 archiwa").wait_for()
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.get_by_role("heading", name="Podaj hasło").wait_for()
    s.dialog().get_by_label("Hasło", exact=True).fill("tajne123")
    s.p.keyboard.press("Enter")
    s.czekaj("Atrapa.polecenia.filter(x => x.cmd === 'rozpakuj').length === 3")
    r = s.polecenia("rozpakuj")
    assert r[2]["haslo"] == "tajne123" and r[2]["id"] != r[0]["id"]


@test
def awaria_silnika(s):
    s.p.evaluate("Atrapa.predkosc = 5")
    s.upusc("D:\\Archiwa\\projekt.7z")
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.get_by_text("koniec ok.").first.wait_for()
    s.p.evaluate("Atrapa.awaria()")
    b = s.p.locator("#baner")
    b.get_by_role("button", name="Uruchom ponownie").wait_for()   # padł od razu po starcie: bez pętli wznowień
    assert "kod 101" in b.inner_text() and "Silnik nie działa" in s.p.inner_text("#trwajace")
    s.zrzut("18_awaria")
    # nowy silnik podejmuje zadanie: ta sama karta liczy dalej, od zapisanego miejsca
    b.get_by_role("button", name="Uruchom ponownie").click()
    s.p.locator("#trwajace").get_by_text("Zostało").first.wait_for()
    assert s.p.locator(".karta").count() == 1 and len(s.polecenia("rozpakuj")) == 1
    # zadania, którego silnik nie zapisał, nie da się podjąć: błąd i „Ponów”
    s.p.evaluate("Atrapa.gubi = true; Atrapa.awaria()")
    b.get_by_role("button", name="Uruchom ponownie").click()
    s.czekaj("document.querySelector('#zakonczone').textContent.includes('Silnik przerwał pracę')")
    s.p.evaluate("Atrapa.gubi = false")
    s.p.get_by_role("button", name="Ponów").click()
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.locator("#trwajace").get_by_text("Zostało").first.wait_for()
    s.p.wait_for_timeout(5200)
    s.p.evaluate("Atrapa.awaria()")
    s.p.get_by_text("został uruchomiony ponownie").wait_for()


DOKI = "['lewy','prawy','dolny'].map(d => [...document.querySelectorAll('#dok-' + d + ' > .sekcja')].map(e => e.dataset.sekcja))"


@test
def przenoszenie_sekcji(s):
    """Sekcje zmieniają doki myszą, klawiaturą i z menu; układ i rozmiary przeżywają ponowne uruchomienie; zepsuty zapis nie psuje okna."""
    assert s.p.evaluate(DOKI) == [["foldery", "obciazenie"], [], ["zadania"]]
    def ciagnij(n, x, y):
        u = s.p.locator(f".sekcja[data-sekcja={n}] .uchwyt-sekcji").bounding_box()
        s.p.mouse.move(u["x"] + 30, u["y"] + u["height"] / 2)
        s.p.mouse.down()
        s.p.mouse.move(x, y, steps=8)
    ciagnij("zadania", 1200, 400)
    assert s.p.locator(".cel-sekcji").is_visible()
    s.zrzut("40_przenoszenie")
    s.p.keyboard.press("Escape")
    s.p.mouse.up()
    assert s.p.evaluate(DOKI)[2] == ["zadania"] and not s.p.locator(".cel-sekcji").count()
    ciagnij("zadania", 1200, 400)
    s.p.mouse.up()
    assert s.p.evaluate(DOKI) == [["foldery", "obciazenie"], ["zadania"], []]
    s.p.evaluate("Atrapa.predkosc = 15")
    s.upusc("D:\\Archiwa\\faktury 2024.zip", "D:\\Archiwa\\projekt.7z")
    s.p.get_by_role("heading", name="Rozpakuj 2 archiwa").wait_for()
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.get_by_text("koniec ok.").first.wait_for()
    s.zrzut("41_zadania_z_prawej")
    miesci = "document.documentElement.scrollWidth <= innerWidth && ['karty', 'lista'].every(i => { const e = document.getElementById(i); return e.scrollWidth <= e.clientWidth; }) && document.getElementById('lista').offsetHeight > 100"
    assert s.p.evaluate(miesci)
    s.p.locator("[data-sekcja=obciazenie] .uchwyt-sekcji").focus()
    s.p.keyboard.press("ArrowDown")
    assert s.p.evaluate(DOKI) == [["foldery"], ["zadania"], ["obciazenie"]]
    s.zrzut("42_obciazenie_na_dole")
    assert s.p.evaluate(miesci)
    # szerokość doku myszą, a potem ponowne uruchomienie okna
    g = s.p.locator("#dok-lewy .przegroda").bounding_box()
    s.p.mouse.move(g["x"] + g["width"] / 2, 300)
    s.p.mouse.down()
    s.p.mouse.move(g["x"] + 80, 300, steps=4)
    s.p.mouse.up()
    szer = s.p.locator("#dok-lewy").bounding_box()["width"]
    assert szer > g["x"] + 60, szer
    s.p.reload()
    s.czekaj("!!window.Atrapa && document.querySelectorAll('.wiersz:not([hidden])').length > 0")
    assert s.p.evaluate(DOKI) == [["foldery"], ["zadania"], ["obciazenie"]] and abs(s.p.locator("#dok-lewy").bounding_box()["width"] - szer) < 2
    s.p.locator("[data-sekcja=zadania] .uchwyt-sekcji").focus()
    s.p.keyboard.press("Enter")
    s.zrzut("43_menu_sekcji")
    s.p.get_by_text("Przywróć układ domyślny").click()
    assert s.p.evaluate(DOKI) == [["foldery", "obciazenie"], [], ["zadania"]]
    k = s.p.evaluate("Object.keys(localStorage).find(k => localStorage[k].includes('doki'))")
    for zly in ('{"doki":{"lewy":["obce","zadania","zadania"],"prawy":7},"rozmiary":{"lewy":"x","dolny":-5}}', "[]", "null", "zepsute"):
        s.p.evaluate("([k, v]) => localStorage.setItem(k, v)", [k, zly])
        s.p.reload()
        s.czekaj("!!window.Atrapa && document.querySelectorAll('.wiersz:not([hidden])').length > 0")
        d = s.p.evaluate(DOKI)
        assert sorted(sum(d, [])) == ["foldery", "obciazenie", "zadania"], (zly, d)


@test
def przerwa_i_wylaczenie(s):
    """Włącznik w głównym oknie, odliczanie z odwołaniem, przerwanie wszystkiego i okno planu."""
    w = s.p.get_by_role("switch", name="Wyłącz komputer po zadaniach")
    w.check()
    s.czekaj("document.getElementById('przerwa').textContent.includes('wyłączę komputer')")
    assert s.polecenia("plan")[-1] == {"cmd": "plan", "co": "wylacz", "kiedy": "po_zadaniach"}
    s.zrzut("44_wylacz_po_zadaniach")
    # zamknięcie okna odwołałoby wyłączenie, więc program pyta
    s.p.evaluate("Atrapa.emituj('zamykanie')")
    s.p.get_by_role("heading", name="Komputer się nie wyłączy").wait_for()
    s.dialog().get_by_role("button", name="Wróć").click()
    assert not s.p.evaluate("!!Atrapa.zamkniete")
    s.p.evaluate("Atrapa.plan({ co: 'wylacz', o: null, wznow_o: 0, zostalo: 42, wylaczam: false })")
    s.czekaj("document.getElementById('przerwa').textContent.includes('za 42 s')")
    s.zrzut("45_odliczanie")
    s.p.locator("#przerwa").get_by_role("button", name="Nie wyłączaj").click()
    s.czekaj("document.getElementById('przerwa').hidden")
    assert not w.is_checked()
    # przerwanie wszystkiego i powrót do pracy
    s.p.evaluate("Atrapa.predkosc = 5")
    s.upusc("D:\\Archiwa\\projekt.7z")
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.get_by_text("koniec ok.").first.wait_for()
    s.p.get_by_role("button", name="Przerwij wszystko").click()
    s.czekaj("document.getElementById('przerwa').textContent.includes('postęp jest zapisany')")
    assert "Przerwane, postęp jest zapisany" in s.p.inner_text("#trwajace") and not s.p.locator("#przerwij").is_visible()
    assert "koniec" not in s.p.inner_text("#trwajace"), "przerwane zadanie nie ma godziny końca"
    s.zrzut("46_przerwane")
    s.p.evaluate("Atrapa.emituj('zamykanie')")
    s.czekaj("Atrapa.zamkniete === true")   # postęp jest na dysku, więc bez pytania
    s.p.locator("#przerwa").get_by_role("button", name="Wznów pracę").click()
    s.czekaj("document.getElementById('przerwa').hidden")
    s.p.locator("#trwajace").get_by_text("Zostało").first.wait_for()
    # plan o godzinie
    s.p.click("#okno-przerwy")
    s.p.get_by_role("heading", name="Przerwa w pracy").wait_for()
    s.dialog().get_by_text("Przerwij i wyłącz komputer").click()
    s.dialog().get_by_text("O godzinie").click()
    s.dialog().get_by_label("Godzina", exact=True).fill("23:30")
    s.zrzut("47_plan")
    s.dialog().get_by_role("button", name="Zaplanuj").click()
    s.czekaj("Atrapa.polecenia.filter(x => x.cmd === 'plan').length === 2")
    p = s.polecenia("plan")[-1]
    assert p["co"] == "wylacz" and p["kiedy"] == "godzina" and time.localtime(p["o_czasie"])[3:5] == (23, 30) and p["o_czasie"] > time.time(), p
    # plan o godzinie to nie to samo co włącznik
    assert not w.is_checked() and "23:30" in s.p.inner_text("#przerwa")


@test
def zadania_po_poprzednim_silniku(s):
    """Zadania przejęte po restarcie dostają karty; odłączony dysk i brak miejsca mają zrozumiały opis."""
    s.p.evaluate("""Atrapa.predkosc = 5; Atrapa.awaria(); Atrapa.zapisane = [
      { cmd: 'spakuj', cel: 'E:\\Kopie\\zdjęcia.szw', wejscie: ['D:\\Zdjęcia'], format: 'szw', karta: { nr: 'z-stare', rodzaj: 'spakuj', nazwa: 'zdjęcia.szw', cmd: { cmd: 'spakuj', wejscie: ['D:\\Zdjęcia'], cel: 'E:\\Kopie\\zdjęcia.szw' } } },
      { cmd: 'rozpakuj', archiwum: 'D:\\Archiwa\\projekt.7z', cel: 'D:\\Archiwa\\projekt', karta: null }]""")
    s.p.get_by_role("button", name="Uruchom ponownie").click()
    s.czekaj("document.querySelectorAll('#trwajace .karta').length === 2")
    s.p.get_by_text("Wracam do przerwanej pracy: 2 zadania").wait_for()
    k = s.p.locator("#trwajace .karta")
    assert "zdjęcia.szw" in k.nth(0).inner_text() and "projekt" in k.nth(1).inner_text()
    id = s.p.evaluate("import('./zadania.js').then(z => z.wszystkieZadania()[0].id)")
    s.p.evaluate("id => Atrapa.stoi(id, 'dysk', 'Urządzenie nie jest gotowe. (os error 21)')", id)
    k.nth(0).get_by_text("Dysk jest odłączony").wait_for()
    assert "Postęp jest zapisany" in k.nth(0).inner_text() and s.p.inner_text("#licznik") == "2"
    s.zrzut("48_dysk_odlaczony")
    k.nth(0).get_by_role("button", name="Wznów").click()
    s.czekaj("!document.querySelector('#trwajace .karta').textContent.includes('Dysk jest odłączony')")


@test
def przerwa_z_pauza_i_anulowanie_bez_silnika(s):
    """Wstrzymane zadanie nie blokuje przerwy, a anulowane przy niedziałającym silniku nie rusza po jego powrocie."""
    s.p.evaluate("Atrapa.predkosc = 5")
    s.upusc("D:\\Archiwa\\projekt.7z")
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.get_by_text("koniec ok.").first.wait_for()
    s.p.locator("#trwajace").get_by_role("button", name="Pauza").click()
    s.p.get_by_role("button", name="Przerwij wszystko").click()
    s.czekaj("document.getElementById('przerwa').textContent.includes('postęp jest zapisany')")
    s.p.locator("#przerwa").get_by_role("button", name="Wznów pracę").click()
    s.p.evaluate("Atrapa.awaria()")
    b = s.p.locator("#baner").get_by_role("button", name="Uruchom ponownie")
    b.wait_for()
    s.p.locator("#trwajace").get_by_role("button", name="Anuluj").click()
    s.czekaj("document.querySelector('#zakonczone').textContent.includes('anulowane')")
    # włącznik nie może obiecywać planu, którego silnik nie przyjął
    w = s.p.get_by_role("switch", name="Wyłącz komputer po zadaniach")
    w.click()
    s.czekaj("!document.getElementById('wylacz-po').checked")
    b.click()
    s.czekaj("!document.querySelector('#baner button')?.checkVisibility()")
    s.p.wait_for_timeout(800)
    assert s.p.locator("#trwajace .karta").count() == 0 and s.polecenia("anuluj"), s.p.inner_text("#trwajace")


@test
def widzet_na_pasku(s):
    """Treść widżetu: najwyżej trzy paski, liczące najpierw; po wszystkim wynik; ustawienia i wyłączenie z menu widżetu są pamiętane."""
    ost = lambda: s.p.evaluate("Atrapa.widzet.stany.at(-1)")
    assert s.p.evaluate("Atrapa.widzet.ustawienia") == {"wlaczony": True, "x": None}
    s.p.evaluate("Atrapa.predkosc = 30; Atrapa.naraz = 2")
    s.upusc("D:\\Archiwa\\faktury 2024.zip", "D:\\Archiwa\\projekt.7z", "D:\\Archiwa\\serwer.tar.gz", "D:\\Archiwa\\stare zdjęcia.rar")
    s.p.get_by_role("heading", name="Rozpakuj 4 archiwa").wait_for()
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.czekaj("Atrapa.widzet.stany.at(-1)?.paski.filter(p => p.procent > 0).length === 2")
    o = ost()
    assert o["czynne"] and len(o["paski"]) == 3 and [p["procent"] is None for p in o["paski"]] == [False, False, True] and o["paski"][0]["opis"].startswith("ok. "), o
    s.p.locator("#trwajace .karta").nth(0).get_by_role("button", name="Pauza").click()
    s.czekaj("Atrapa.widzet.stany.at(-1).paski.some(p => p.opis === 'wstrzymane' && p.stan === 'stoi')")
    s.p.locator("#trwajace .karta").nth(0).get_by_role("button", name="Wznów").click()
    # odliczanie przywołuje okno i jest pierwszym paskiem
    s.p.evaluate("Atrapa.plan({ co: 'wylacz', o: null, wznow_o: 0, zostalo: 42, wylaczam: false })")
    s.czekaj("Atrapa.widzet.przywolane === 1 && Atrapa.widzet.stany.at(-1).paski[0].opis === 'za 42 s'")
    s.p.evaluate("Atrapa.plan({ co: 'wylacz', o: null, wznow_o: 0, zostalo: 41, wylaczam: false })")
    s.p.evaluate("Atrapa.plan(null)")
    assert s.p.evaluate("Atrapa.widzet.przywolane") == 1
    # koniec przy schowanym oknie: wynik zostaje na widżecie
    s.p.evaluate("Atrapa.emituj('widocznosc', false); Atrapa.predkosc = 50000")
    s.czekaj("Atrapa.widzet.stany.at(-1).czynne === false")
    assert ost()["paski"] == [{"nazwa": "4 zadania", "procent": 100, "opis": "Gotowe", "stan": "ok"}], ost()
    s.p.evaluate("Atrapa.emituj('widocznosc', true); Atrapa.emituj('widzet_miejsce', 512.5); Atrapa.emituj('widzet_wylaczony')")
    s.p.reload()
    s.czekaj("!!window.Atrapa && !!Atrapa.widzet.ustawienia")
    assert s.p.evaluate("Atrapa.widzet.ustawienia") == {"wlaczony": False, "x": 512.5}
    s.p.click("[data-akcja=program]")
    pole = s.p.get_by_label("Minimalizuj okno do widżetu")
    pole.wait_for()
    assert not pole.is_checked()
    s.zrzut("49_ustawienia_widzetu")
    pole.check()
    s.czekaj("Atrapa.widzet.ustawienia.wlaczony === true")


@test
def dziennik_bledow(s):
    """Błąd interfejsu trafia do dziennika, ale bez treści, na której potknął się JSON."""
    s.p.evaluate("setTimeout(() => { throw new Error('próba dziennika'); }, 0); Promise.reject(new SyntaxError('TajneHaslo123')); 0")
    s.czekaj("Atrapa.dziennik.length === 2")
    d = "\n".join(s.p.evaluate("Atrapa.dziennik"))
    assert "próba dziennika" in d and "SyntaxError" in d and "Tajne" not in d, d
    s.bledy.clear()


@test
def sprawdz_i_napraw(s):
    s.p.evaluate("Atrapa.predkosc = 5000")
    s.folder("Dane (D:)", "Archiwa")
    s.wiersz("uszkodzone.szw").click()
    s.p.click("[data-akcja=sprawdz]")
    s.p.get_by_role("button", name="Napraw", exact=True).wait_for()
    s.zrzut("19_uszkodzone")
    s.p.evaluate("Atrapa.wybierz(['D:\\\\Archiwa\\\\uszkodzone (naprawione).szw'])")
    s.p.get_by_role("button", name="Napraw", exact=True).click()
    s.p.get_by_text("Naprawione archiwum zapisane").wait_for()


@test
def wywolania_z_eksploratora(s):
    s.p.evaluate("Atrapa.akcja('rozpakuj', ['D:\\\\Archiwa\\\\projekt.7z']); Atrapa.akcja('rozpakuj', ['D:\\\\Archiwa\\\\faktury 2024.zip'])")
    s.p.get_by_role("heading", name="Rozpakuj 2 archiwa").wait_for()
    s.p.keyboard.press("Escape")
    s.p.evaluate("Atrapa.akcja('rozpakuj-tutaj', ['D:\\\\Archiwa\\\\projekt.7z'])")
    s.czekaj("Atrapa.polecenia.some(x => x.cmd === 'rozpakuj')")
    r = s.polecenia("rozpakuj")[-1]
    assert r["cel"] == "D:\\Archiwa" and r["kolizja"] == "nazwa" and r["po_sukcesie"] == "zostaw"
    s.p.evaluate("Atrapa.akcja('', ['D:\\\\Projekty\\\\kopia.szw'])")
    s.czekaj("document.querySelector('#okruszki li:last-child').textContent === 'kopia.szw'")


@test
def zamykanie_okna(s):
    s.p.evaluate("Atrapa.emituj('zamykanie')")
    s.czekaj("Atrapa.zamkniete === true")
    s.p.evaluate("Atrapa.zamkniete = false; Atrapa.predkosc = 5")
    s.upusc("D:\\Archiwa\\projekt.7z")
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.evaluate("Atrapa.emituj('zamykanie')")
    s.p.get_by_role("heading", name="Zadania jeszcze trwają").wait_for()
    assert not s.p.evaluate("Atrapa.zamkniete")
    s.dialog().get_by_role("button", name="Dokończ w tle").click()
    s.czekaj("Atrapa.zamkniete === true")
    assert not s.polecenia("anuluj")


@test
def zamykanie_przed_godzina(s):
    """Godzina wznowienia i planowana przerwa działają tylko przy otwartym oknie, więc program o nich mówi."""
    s.p.evaluate("Atrapa.predkosc = 5")
    s.upusc("D:\\Archiwa\\projekt.7z")
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.locator("#trwajace").get_by_text("Zostało").first.wait_for()
    # przerwa z godziną końca: postęp jest zapisany, a mimo to program pyta
    s.p.locator("#przerwij").click()
    s.czekaj("document.getElementById('przerwa').textContent.includes('Możesz zamknąć program')")
    s.p.evaluate("Atrapa.emituj('zamykanie')")
    s.czekaj("Atrapa.zamkniete === true")
    s.p.evaluate("Atrapa.zamkniete = false; Atrapa.przerwa(Math.floor(Date.now() / 1000) + 7200)")
    s.czekaj("document.getElementById('przerwa').textContent.includes('Nie zamykaj do tego czasu')")
    assert s.p.evaluate("Atrapa.ile") > 0, "bez liczby zadań okno zamyka się bez pytania"
    s.p.evaluate("Atrapa.emituj('zamykanie')")
    s.p.get_by_role("heading", name="Zamknąć program przed czasem?").wait_for()
    s.zrzut("49_zamkniecie_przed_godzina")
    s.dialog().get_by_role("button", name="Wróć").click()
    assert not s.p.evaluate("Atrapa.zamkniete")
    s.p.locator("#przerwa").get_by_role("button", name="Wznów pracę").click()
    # zaplanowana przerwa w trakcie zadań
    s.p.evaluate("Atrapa.plan({ co: 'przerwa', o: Math.floor(Date.now() / 1000) + 3600, wznow_o: 0, zostalo: null, wylaczam: false })")
    s.p.evaluate("Atrapa.emituj('zamykanie')")
    s.p.get_by_text("Zamknięcie okna odwołuje przerwę zaplanowaną").wait_for()
    s.dialog().get_by_role("button", name="Wróć").click()


@test
def silnik_znika_przy_wylaczaniu(s):
    """Gdy Windows się zamyka, okno nie uruchamia silnika od nowa."""
    s.p.evaluate("Atrapa.plan({ co: 'wylacz', o: null, wznow_o: 0, zostalo: 0, wylaczam: true }); Atrapa.awaria()")
    s.p.get_by_text("bo komputer się wyłącza").wait_for()


@test
def uwaga_przy_usunietych_zrodlach(s):
    """Archiwum pod inną nazwą i źródła w Koszu: karta musi podać nową nazwę."""
    s.p.evaluate("Atrapa.predkosc = 5000; Atrapa.uwagaPakowania = 'archiwum zapisano jako „D:\\\\x (2).szw”'")
    s.folder("Dane (D:)", "Projekty")
    s.wiersz("plan pracy.docx").click()
    s.p.click("[data-akcja=spakuj]")
    s.dialog().get_by_role("button", name="Spakuj", exact=True).click()
    s.pytanie("Usuń po spakowaniu")
    s.p.locator("#zakonczone").get_by_text("Archiwum zapisano jako").wait_for()


@test
def postep_prognozy_i_tryb_ekstremalnie_szybki(s):
    s.p.evaluate("Atrapa.wolnaPrognoza = 900")
    s.folder("Dane (D:)", "Projekty")
    s.wiersz("plan pracy.docx").click()
    s.p.click("[data-akcja=spakuj]")
    d = s.dialog()
    pasek = d.get_by_role("progressbar", name="Postęp prognozy")
    d.get_by_text("Szukam plików, znalezione: 1200").wait_for()
    assert pasek.get_attribute("aria-valuenow") is None
    d.get_by_text("Czytam próbki, 8%").wait_for()
    assert pasek.get_attribute("aria-valuenow") == "8"
    d.get_by_text("Sprawdzam poziomy, 24%").wait_for()
    d.locator(".prognoza tbody tr").nth(12).wait_for()
    assert not pasek.is_visible()
    s.p.evaluate("Atrapa.wolnaPrognoza = 0")
    turbo = d.get_by_label("Ekstremalnie szybko")
    turbo.check()
    d.get_by_text("Poziom 1: ekstremalnie szybko, Zstandard").wait_for()
    d.locator(".prognoza tr.wybrany", has_text="Ekstr. szybki").wait_for()
    q = s.polecenia("prognoza")[-1]
    assert q["turbo"] and q["naprawa"] == 0, q
    # wybór innego poziomu przywraca ustawienia sprzed trybu
    d.locator(".prognoza tbody tr").nth(7).click()
    assert not turbo.is_checked()
    s.czekaj("() => { const q = Atrapa.polecenia.filter(x => x.cmd === 'prognoza').at(-1); return !q.turbo && q.naprawa === 3; }")
    turbo.check()
    d.get_by_role("button", name="Spakuj", exact=True).click()
    # pliki źródłowe mają trafić do Kosza, więc test odczytu zostaje
    s.dialog().get_by_role("button", name="Usuń po spakowaniu").click()
    s.czekaj("() => Atrapa.polecenia.some(x => x.cmd === 'spakuj')")
    q = s.polecenia("spakuj")[-1]
    assert q["turbo"] and q["poziom"] == 1 and q["test_po"] and q["naprawa"] == 0, q


@test
def hasla_domyslne(s):
    s.folder("Dane (D:)", "Archiwa")
    def okno():
        s.p.click("[data-akcja=klucze]")
        s.p.get_by_role("tab", name="Hasła domyślne").click()
        return s.dialog()
    def dodaj(d, nazwa, haslo):
        d.get_by_label("Nazwa (nieobowiązkowa)").fill(nazwa)
        d.get_by_label("Nowe hasło").last.fill(haslo)
        s.p.keyboard.press("Enter")
    d = okno()
    d.get_by_text("Lista jest pusta").wait_for()
    d.get_by_role("button", name="Dodaj hasło").click()
    d.get_by_text("Wpisz hasło.").wait_for()
    dodaj(d, "Stare", "nie-to-1")
    d.locator(".hasla").get_by_text("Stare").wait_for()
    assert d.get_by_label("Nowe hasło").last.input_value() == ""
    s.p.keyboard.press("Escape")
    # żadne nie pasuje: dopiero wtedy pytanie, z wyjaśnieniem
    s.wiersz("tajne.szw").dblclick()
    s.dialog().get_by_text("żadne z haseł domyślnych nie pasuje").wait_for()
    s.p.keyboard.press("Escape")
    s.czekaj("!document.querySelector('dialog[open]')")
    d = okno()
    d.locator(".hasla").get_by_text("Stare").wait_for()
    dodaj(d, "", "tajne123")
    d.get_by_text("Hasło 2").wait_for()
    dodaj(d, "powtórka", "tajne123")
    d.get_by_text("już jest na liście").wait_for()
    # podgląd na żądanie, w spisie samych haseł nie ma
    d.get_by_label("Pokaż hasło: Hasło 2").click()
    s.czekaj("[...document.querySelectorAll('.hasla input')].some(x => !x.hidden && x.value === 'tajne123')")
    s.zrzut("14f_hasla_domyslne")
    d.get_by_label("Pokaż hasło: Hasło 2").click()
    s.czekaj("[...document.querySelectorAll('.hasla input')].every(x => x.hidden && !x.value)")
    s.p.set_viewport_size({"width": 640, "height": 420})
    m = s.p.evaluate("(() => { const d = document.querySelector('dialog'), r = d.getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && d.querySelector('.zakladki').scrollWidth <= d.querySelector('.zakladki').clientWidth + 1; })()")
    s.zrzut("14g_hasla_waskie")
    assert m, "okno haseł nie mieści się w wąskim oknie"
    s.p.set_viewport_size({"width": 1240, "height": 780})
    s.p.keyboard.press("Escape")
    # pasujące: archiwum otwiera się i rozpakowuje bez pytania, karta mówi którym hasłem
    s.p.evaluate("Atrapa.predkosc = 400")
    s.wiersz("tajne.szw").dblclick()
    s.wiersz("dokumenty").wait_for()
    s.p.click("[data-akcja=rozpakuj]")
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.get_by_text("Otwarte hasłem domyślnym „Hasło 2”.").wait_for()
    assert not s.polecenia("rozpakuj")[-1].get("haslo") and "tajne123" not in s.p.evaluate("JSON.stringify(localStorage)")
    d = okno()
    d.get_by_label("Usuń z listy: Hasło 2").click()
    s.dialog().get_by_role("button", name="Usuń hasło").click()
    s.czekaj("document.querySelectorAll('.hasla li').length === 1")


@test
def drzewo_i_klucze(s):
    d = s.p.get_by_role("tree", name="Foldery")
    d.get_by_text("Dane (D:)").dblclick()
    d.get_by_text("Projekty").click()
    s.czekaj("document.querySelector('#okruszki li:last-child').textContent === 'Projekty'")
    s.folder("kopia.szw")
    s.p.click("[data-akcja=klucze]")
    s.p.get_by_text("nie jest zaszyfrowane").wait_for()
    s.dialog().get_by_label("Archiwum").fill("D:\\Archiwa\\tajne.szw")
    s.p.get_by_text("Klucz 7F3A-91C2-0B4E").wait_for()
    s.zrzut("20_zamki")
    s.p.keyboard.press("Escape")
    s.p.click("[data-akcja=program]")
    s.p.get_by_text("teraz: Eksplorator Windows").wait_for()
    s.zrzut("21_program")


@test
def przeciaganie_na_zewnatrz(s):
    s.folder("Dane (D:)", "Projekty")
    s.wiersz("raport 2.pdf").click()
    s.wiersz("raport 10.pdf").click(modifiers=["Control"])
    b = s.wiersz("raport 2.pdf").bounding_box()
    s.p.mouse.move(b["x"] + 60, b["y"] + 12)
    s.p.mouse.down()
    s.p.mouse.move(b["x"] + 100, b["y"] + 60, steps=5)
    s.p.mouse.up()
    assert s.p.evaluate("Atrapa.przeciagniete") == [["D:\\Projekty\\raport 2.pdf", "D:\\Projekty\\raport 10.pdf"]]


@test
def animacje_stoja_gdy_zasloniete(s):
    s.p.evaluate("Atrapa.bieg = 3")
    s.czekaj("document.querySelector('#bieg-nazwa').textContent === 'Sprint'")
    s.czekaj("document.querySelector('#bieg-procent').textContent === '72%'")
    # przy postaci tylko nazwa biegu i procent, bez opisu powodu
    assert s.p.inner_text(".bieg").strip() == "Sprint 72%", s.p.inner_text(".bieg")
    s.zrzut("40_bieg")
    ile = "document.getAnimations().filter(a => a.playState === 'running').length"
    assert s.p.evaluate(ile) > 0
    s.p.evaluate("Atrapa.emituj('widocznosc', false)")
    s.p.wait_for_timeout(600)
    assert s.p.evaluate(ile) == 0, s.p.evaluate(ile)
    s.p.evaluate("Atrapa.emituj('widocznosc', true)")
    s.p.wait_for_timeout(100)
    assert s.p.evaluate(ile) > 0


@test
def anulowanie_zadania_bez_hasla(s):
    """Silnik zakończył już to zadanie, więc na „anuluj” nie odpowie: kartę zamyka okno."""
    s.upusc("D:\\Archiwa\\tajne.szw")
    s.p.get_by_role("heading", name="Rozpakuj archiwum").wait_for()
    s.dialog().get_by_role("button", name="Rozpakuj", exact=True).click()
    s.p.get_by_role("heading", name="Podaj hasło").wait_for()
    s.p.keyboard.press("Escape")
    k = s.p.locator("#trwajace .karta")
    assert not k.get_by_role("button", name="Pauza").is_visible()
    s.p.evaluate("Atrapa.emituj('zamykanie')")
    s.p.get_by_text("1 zadanie czeka na hasło i nie zostanie wykonane").wait_for()
    s.dialog().get_by_role("button", name="Wróć").click()
    k.get_by_role("button", name="Anuluj").click()
    s.czekaj("document.querySelectorAll('#zakonczone .karta').length === 1", ms=2000)
    assert "anulowane" in s.p.inner_text("#zakonczone") and s.p.evaluate("Atrapa.ile") == 0


@test
def to_samo_archiwum_dwa_razy(s):
    """Podwójne kliknięcie i drugie zadanie o tym samym celu nie mogą po cichu zastąpić wyniku pierwszego."""
    s.p.evaluate("Atrapa.predkosc = 5")
    def okno():
        s.upusc("D:\\notatki.txt")
        s.p.get_by_role("heading", name="Spakuj: notatki.txt").wait_for()
        s.czekaj("document.querySelector('dialog .podsumowanie b') !== null")
    klik = "ile => { const b = [...document.querySelectorAll('dialog .d-dol button')].find(x => x.textContent === 'Spakuj'); for (let i = 0; i < ile; i++) b.click(); }"
    okno()
    s.p.evaluate(klik, 2)
    s.p.wait_for_timeout(100)
    assert s.p.get_by_role("heading", name="Usunąć pliki po spakowaniu?").count() == 1
    s.pytanie()
    s.czekaj("!document.querySelector('dialog[open]')")
    s.p.wait_for_timeout(200)
    assert len(s.polecenia("spakuj")) == 1, s.polecenia("spakuj")
    okno()
    s.p.evaluate(klik, 1)
    s.p.get_by_text("Inne zadanie tworzy już to archiwum").wait_for()
    assert len(s.polecenia("spakuj")) == 1
    s.dialog().get_by_label("Nazwa archiwum").fill("notatki druga")
    s.p.evaluate(klik, 1)
    s.pytanie()
    s.czekaj("Atrapa.polecenia.filter(x => x.cmd === 'spakuj').length === 2")


@test
def czesci_juz_istnieja(s):
    """Silnik odmawia nadpisania części dopiero po całym pakowaniu, więc okno sprawdza to przed startem."""
    s.p.evaluate("(async () => { const m = await import('./atrapa.js'); m.dopisz('D:\\\\notatki.szw.001'); })()")
    s.upusc("D:\\notatki.txt")
    s.p.get_by_role("heading", name="Spakuj: notatki.txt").wait_for()
    d = s.dialog()
    d.get_by_role("tab", name="Cel").click()
    d.get_by_label("Podział na części").select_option("100")
    d.get_by_role("button", name="Spakuj", exact=True).click()
    d.get_by_text("Istnieją już części archiwum o tej nazwie").wait_for()
    assert not s.polecenia("spakuj")


@test
def dysk_tymczasowy(s):
    """Folder na plik tymczasowy: wyłączony z początku, sprawdzany przed startem, zapamiętany i wysyłany do silnika."""
    def okno():
        s.upusc("D:\\notatki.txt")
        s.p.get_by_role("heading", name="Spakuj: notatki.txt").wait_for()
        s.dialog().get_by_role("tab", name="Cel").click()
        return s.dialog(), s.dialog().get_by_label("Twórz archiwum na innym dysku"), s.dialog().get_by_label("Folder na plik tymczasowy")
    d, wl, pole = okno()
    assert not wl.is_checked() and not pole.is_visible()
    wl.check()
    pole.fill("tmp")
    d.get_by_role("button", name="Spakuj", exact=True).click()
    d.get_by_text("Wskaż pełną ścieżką folder na plik tymczasowy.").wait_for()
    pole.fill("d:\\tmp")
    d.get_by_text("Ten folder jest na tym samym dysku co archiwum").wait_for()
    pole.fill("C:\\szybki")
    d.get_by_text("Ten folder jest na tym samym dysku co archiwum").wait_for(state="hidden")
    s.zrzut("28_dysk_tymczasowy")
    d.get_by_role("button", name="Spakuj", exact=True).click()
    s.pytanie()
    s.czekaj("Atrapa.polecenia.some(x => x.cmd === 'spakuj')")
    assert s.polecenia("spakuj")[0]["tmp_folder"] == "C:\\szybki"
    d, wl, pole = okno()
    assert wl.is_checked() and pole.input_value() == "C:\\szybki"
    wl.uncheck()
    d.get_by_label("Nazwa archiwum").fill("drugie")
    d.get_by_role("button", name="Spakuj", exact=True).click()
    s.pytanie()
    s.czekaj("Atrapa.polecenia.filter(x => x.cmd === 'spakuj').length === 2")
    assert "tmp_folder" not in s.polecenia("spakuj")[1]


@test
def tomy_z_eksploratora(s):
    """Zaznaczone wszystkie tomy to jedno archiwum, także przy „Rozpakuj tutaj” i „Sprawdź”."""
    t = ["D:\\Archiwa\\a.part1.rar", "D:\\Archiwa\\a.part2.rar", "D:\\Archiwa\\a.part10.rar"]
    for akcja, cmd in (("rozpakuj-tutaj", "rozpakuj"), ("sprawdz", "sprawdz")):
        s.p.evaluate("([a, p]) => Atrapa.akcja(a, p)", [akcja, t])
        s.czekaj("c => Atrapa.polecenia.some(x => x.cmd === c)", arg=cmd)
        assert [x["archiwum"] for x in s.polecenia(cmd)] == t[:1], s.polecenia(cmd)
        assert "grupa" not in s.polecenia(cmd)[0]


@test
def bez_obietnicy_naprawy(s):
    """Przy stanie „uszkodzone” polecenie `napraw` zawsze odmawia, więc nie ma takiego przycisku."""
    s.p.evaluate("Atrapa.predkosc = 5000; Atrapa.uszkodzone = 'uszkodzone'")
    s.folder("Dane (D:)", "Archiwa")
    s.wiersz("uszkodzone.szw").click()
    s.p.click("[data-akcja=sprawdz]")
    s.p.locator("#zakonczone").get_by_text("nieuszkodzone pliki").wait_for()
    assert s.p.locator("#zakonczone .karta-dol button:visible").count() == 0


@test
def cel_nie_ucieka_z_folderu(s):
    w = s.p.evaluate("""async () => {
      const r = await import('./rozpakuj.js');
      return r.cele(['D:\\\\a\\\\...zip', 'D:\\\\a\\\\..zip', 'D:\\\\a\\\\x .zip', 'D:\\\\a\\\\x.7z', 'D:\\\\a\\\\con.zip'], { wspolny: false, podfolder: true });
    }""")
    assert w == ["D:\\a\\Archiwum", "D:\\a\\Archiwum (2)", "D:\\a\\x", "D:\\a\\x (2)", "D:\\a\\_con"], w


@test
def harmonogram_nowe_zadanie(s):
    s.p.click('[data-akcja="harmonogram"]')
    d = s.dialog()
    d.get_by_text("Nie ma jeszcze żadnego zadania").wait_for()
    s.p.evaluate("Atrapa.wybierz(['D:\\\\Projekty\\\\Umowy'])")
    d.get_by_role("button", name="Nowe zadanie…").click()
    s.dialog().get_by_role("button", name="Folder…").click()
    d = s.dialog()
    d.get_by_label("Nazwa zadania").wait_for()
    s.czekaj("() => [...document.querySelectorAll('dialog input')].some(x => x.value === 'Umowy')")
    d.locator(".podsumowanie b").first.wait_for()
    s.zrzut("harmonogram_termin")
    d.get_by_text("Co miesiąc", exact=True).click()
    d.get_by_label("Dzień miesiąca").select_option("31")
    d.get_by_label("Godzina").fill("07:05")
    d.get_by_role("tab", name="Cel").click()
    assert d.get_by_label("Nazwa archiwum").input_value() == "Umowy"
    assert not d.get_by_label("Podział na części").is_visible()
    d.get_by_label("Folder", exact=True).fill("E:\\Kopie")
    d.get_by_role("tab", name="Szyfrowanie").click()
    d.get_by_text("Zalecane", exact=True).click()
    d.get_by_text("Hasłem", exact=True).click()
    d.get_by_label("Hasło", exact=True).fill("tajne-123")
    d.get_by_label("Powtórz hasło").fill("tajne-123")
    d.get_by_role("button", name="Zapisz zadanie").click()
    s.czekaj("() => Atrapa.plany.length === 1")
    m = s.polecenia("harmonogram_zapisz")[0]
    w = m["wpis"]
    assert w["kiedy"] == {"co": "co_miesiac", "godzina": "07:05", "dzien_tygodnia": 5, "dzien_miesiaca": 31} and w["zostaw"] == 0, w
    assert (w["cel"], w["plik"], w["wejscie"]) == ("E:\\Kopie", "Umowy.szw", ["D:\\Projekty\\Umowy"]), w
    assert m["haslo"] == "tajne-123" and "tajne-123" not in json.dumps(w), "hasło w opisie zadania"
    # po zapisie wraca lista z nowym zadaniem
    d = s.dialog()
    d.get_by_text("co miesiąc, dzień 31, o 07:05").wait_for()
    s.zrzut("harmonogram_lista")
    assert "tajne-123" not in s.p.evaluate("JSON.stringify(localStorage)")
    # zmiana bez podania hasła zostawia dotychczasowe
    d.get_by_role("button", name="Zmień…").click()
    d = s.dialog()
    assert d.get_by_label("Nazwa zadania").input_value() == "Umowy"
    s.czekaj("() => [...document.querySelectorAll('dialog input')].some(x => x.value === 'E:\\\\Kopie')")
    d.get_by_text("Trzymaj kilka ostatnich").click()
    d.get_by_label("Ile ostatnich archiwów trzymać").fill("7")
    d.get_by_role("button", name="Zapisz zadanie").click()
    s.czekaj("() => Atrapa.plany[0].zostaw === 7")
    m = s.polecenia("harmonogram_zapisz")[1]
    assert m["zachowaj_haslo"] is True and m["haslo"] == "" and m["wpis"]["id"] == "h1" and m["wpis"]["kiedy"]["dzien_miesiaca"] == 31, m
    d = s.dialog()
    d.get_by_role("button", name="Wyłącz").click()
    d.get_by_role("button", name="Włącz").click()
    s.p.evaluate("Atrapa.predkosc = 5000")
    d.get_by_role("button", name="Uruchom teraz").click()
    s.czekaj("() => document.querySelector('#zakonczone')?.textContent.includes('wszystko się zgadza')")
    s.p.click('[data-akcja="harmonogram"]')
    s.dialog().get_by_text("test odczytu udany").wait_for()
    s.dialog().get_by_role("button", name="Usuń").click()
    s.dialog().get_by_role("button", name="Usuń zadanie").click()
    s.czekaj("() => Atrapa.plany.length === 0")


@test
def harmonogram_bledy(s):
    s.p.click('[data-akcja="harmonogram"]')
    s.p.evaluate("Atrapa.wybierz(['D:\\\\Projekty\\\\Umowy'])")
    s.dialog().get_by_role("button", name="Nowe zadanie…").click()
    s.dialog().get_by_role("button", name="Folder…").click()
    d = s.dialog()
    s.czekaj("() => [...document.querySelectorAll('dialog input')].some(x => x.value === 'Umowy')")
    n = d.get_by_label("Nazwa zadania")
    n.fill("")
    d.get_by_role("button", name="Zapisz zadanie").click()
    d.get_by_text("Wpisz nazwę zadania.").wait_for()
    # odmowa Windows: okno zostaje, z powodem
    n.fill("błąd <b>")
    d.get_by_role("button", name="Zapisz zadanie").click()
    d.get_by_text("Odmowa dostępu").wait_for()
    assert s.p.evaluate("Atrapa.plany.length") == 0


@test
def funkcje_pomocnicze(s):
    w = s.p.evaluate("""async () => {
      const p = await import('./pomoc.js'), h = await import('./haslo.js'), r = await import('./rozpakuj.js'), u = await import('./ustawienia.js');
      return {
        od: [1, 2, 5, 12, 22, 112, 1000].map(n => p.odmiana(n, 'plik', 'pliki', 'plików')),
        cz: [p.czasOdDo(240, 360), p.czasOdDo(40, 65), p.czasOdDo(50, 200), p.czas(0.2), p.czasOdDo(7200, 9000), p.czasOdDo(0.4, 1)],
        ba: [p.bajty(0), p.bajty(1536), p.bajty(1023 * 1024), p.bajtyOdDo(1.2 * 2**30, 1.4 * 2**30)],
        tomy: p.bezDalszychTomow(['a.part1.rar', 'a.part2.rar', 'b.7z.001', 'b.7z.002', 'c.part2.rar', 'raport.2024', 'x 2.zip']),
        cele: r.cele(['D:\\\\a\\\\x.zip', 'D:\\\\b\\\\x.7z'], { wspolny: true, folder: 'E:\\\\', podfolder: true }),
        hasla: ['', 'haslo123', 'Qwerty12345!', 'aaaaaaaaaaaaaaaa', 'P@ssw0rd2024', 'k7#Vq9!xZr2$Lm5p', 'zielony rower tańczy nad stawem'].map(x => h.ocenHaslo(x).ocena),
        nazwy: ['', 'con', 'a:b', 'ok.', 'dobra nazwa'].map(x => !!p.bladNazwy(x)),
        kon: [[60, 14], [3600 * 11, 14], [3600 * 60, 14], [5, 9]].map(([n, g]) => p.godzinaZa(n, new Date(2026, 11, 25, g, 5))),
        szyfr: u.nazwijSzyfr('kaskada2'),
      };
    }""")
    n = lambda l: [x.replace("\xa0", " ").replace("\u202f", " ") for x in l]
    assert n(w["od"]) == ["1 plik", "2 pliki", "5 plików", "12 plików", "22 pliki", "112 plików", "1000 plików"], w["od"]
    assert w["cz"] == ["4–6 min", "40–65 s", "50 s–3 min", "<1 s", "2–2,5 godz.", "do 1 s"], w["cz"]
    assert w["kon"] == ["ok. 14:06", "jutro ok. 1:05", "28.12 ok. 2:05", "ok. 9:05"], w["kon"]
    assert w["ba"] == ["0 B", "1,5 KB", "1 MB", "1,2–1,4 GB"], w["ba"]
    assert w["tomy"] == ["a.part1.rar", "b.7z.001", "c.part2.rar", "raport.2024", "x 2.zip"], w["tomy"]
    assert w["cele"] == ["E:\\x", "E:\\x (2)"], w["cele"]
    assert w["hasla"][0] == 0 and max(w["hasla"][1:5]) <= 2 and min(w["hasla"][5:]) == 4, w["hasla"]
    assert w["nazwy"] == [True, True, True, True, False]


def wyglad(b, adres):
    """Zrzuty: ciemny motyw i odpowiedniki skalowania 150% i 200%."""
    for nazwa, sz, wy, skala, motyw in [("ciemny", 1240, 780, 1, "dark"), ("skala150", 1280, 720, 1.5, "light"), ("skala200", 960, 540, 2, "dark"), ("male", 640, 420, 1, "light")]:
        k = b.new_context(viewport={"width": sz, "height": wy}, device_scale_factor=skala, color_scheme=motyw, locale="pl-PL")
        p = k.new_page()
        p.goto(adres)
        p.locator(".wiersz:visible").first.wait_for()
        for f in ("Dane (D:)", "Projekty"):
            p.locator(".wiersz:visible", has_text=f).dblclick()
            p.wait_for_timeout(120)
        p.evaluate("Atrapa.predkosc = 60")
        p.locator(".wiersz:visible", has_text="nagranie.wav").click()
        p.click("[data-akcja=spakuj]")
        p.locator("dialog .prognoza tbody tr").nth(12).wait_for()
        p.screenshot(path=str(ZRZUTY / f"30_{nazwa}_okienko.png"))
        n = p.evaluate("(() => { const d = document.querySelector('dialog').getBoundingClientRect(); return d.left >= 0 && d.top >= 0 && d.right <= innerWidth && d.bottom <= innerHeight; })()")
        assert n, f"okienko wystaje: {nazwa}"
        p.locator("dialog").get_by_role("button", name="Spakuj", exact=True).click()
        p.get_by_role("button", name="Zostaw pliki").wait_for()
        p.screenshot(path=str(ZRZUTY / f"32_{nazwa}_pytanie.png"))
        p.get_by_role("button", name="Zostaw pliki").click()
        p.wait_for_timeout(2500)
        p.screenshot(path=str(ZRZUTY / f"31_{nazwa}.png"))
        assert p.evaluate("document.documentElement.scrollWidth <= innerWidth && document.getElementById('lista').scrollWidth <= document.getElementById('lista').clientWidth"), f"poziomy pasek: {nazwa}"
        k.close()


def main():
    serwer = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Serwer, directory=str(UI)))
    threading.Thread(target=serwer.serve_forever, daemon=True).start()
    adres = f"http://127.0.0.1:{serwer.server_port}/index.html"
    zle = 0
    with sync_playwright() as pw:
        b = pw.chromium.launch(channel="msedge", headless=True)
        try:
            wybrane = [t for t in TESTY if FILTR in t.__name__ and (TYLKO is None or t.__name__ in TYLKO)]
            for t in wybrane:
                s = None
                try:
                    s = Strona(b, adres)
                    s.p.set_default_timeout(6000)
                    t(s)
                    assert not s.bledy, f"błędy w konsoli: {s.bledy[:3]}"
                    print("PASS", t.__name__)
                except Exception as e:
                    zle += 1
                    linia = traceback.extract_tb(e.__traceback__)
                    linia = [x.lineno for x in linia if x.filename == __file__][-1]
                    print(f"FAIL {t.__name__} (wiersz {linia}): {str(e)[:700]}", s and s.bledy[:3])
                    s and s.zrzut("FAIL_" + t.__name__)
                finally:
                    s and s.k.close()
            if ZRZUTY and not FILTR:
                try:
                    wyglad(b, adres)
                    print("PASS wyglad")
                except Exception as e:
                    zle += 1
                    print("FAIL wyglad:", str(e)[:500])
            print(f"Razem: {len(wybrane)} testów, FAIL: {zle}")
        finally:
            b.close()
            serwer.shutdown()
    return 1 if zle else 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.exit(main())
