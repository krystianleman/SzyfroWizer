// Okienko „Rozpakuj N archiwów” i wysyłanie zadań rozpakowania.
import { el, ikona, przycisk, archiwow, nazwaPliku, folderPliku, polacz, rdzenNazwy, toArchiwum, bezDalszychTomow, przypomnij, pamietaj, pozycji, dymek } from "./pomoc.js";
import { okienko, pole, poleSciezki, polaDostepu, segmenty, pustyDostep, noweIdPola } from "./okienka.js";
import { zlec } from "./zadania.js";
import { Silnik } from "./most.js";

const grupa = (tytul, ...tresc) => el("fieldset", { class: "grupa" }, el("legend", {}, tytul), ...tresc);
export function opcja(nazwa, wartosc, wybrana, tekst, pomoc, zmiana) {
  return el("label", { class: "wybor" }, el("input", { type: "radio", name: nazwa, value: wartosc, checked: wybrana, onchange: zmiana }), el("span", {}, tekst, pomoc && el("small", {}, pomoc)));
}

/** Cele rozpakowania; w jednym wspólnym folderze dwa archiwa nie trafią do tego samego podfolderu. */
export function cele(archiwa, { wspolny, folder, podfolder }) {
  const zajete = new Set();
  return archiwa.map((a) => {
    const baza = wspolny ? folder : folderPliku(a);
    if (!podfolder) return baza;
    const r = rdzenNazwy(a);
    let s = polacz(baza, r);
    for (let i = 2; zajete.has(s.toLowerCase()); i++) s = polacz(baza, `${r} (${i})`);
    zajete.add(s.toLowerCase());
    return s;
  });
}

export function wyslijRozpakowanie(archiwa, u, dostep = {}, { wybrane = null, rodzaj = "rozpakuj" } = {}) {
  archiwa = bezDalszychTomow(archiwa);
  const c = cele(archiwa, u);
  // razem upuszczone archiwa to jedna grupa: silnik ocenia ją jako całość i sam wybiera, ile naraz
  const grupaZadan = archiwa.length > 1 ? { grupa: Silnik.noweId("g"), grupa_ile: archiwa.length } : {};
  archiwa.forEach((a, i) => zlec({
    rodzaj, nazwa: nazwaPliku(a),
    uklad: { typ: "rozpakuj", archiwa: [a], u, wybrane },
    cmd: { cmd: "rozpakuj", archiwum: a, cel: c[i], wybrane, kolizja: u.kolizja, wewnetrzne: !wybrane && (u.wewnetrzne ?? przypomnij("rozpakuj", {}).wewnetrzne ?? true), po_sukcesie: u.usun && !wybrane ? "kosz" : "zostaw", ...grupaZadan, ...dostep },
  }));
}

let otwarteOkno = null;
/** Dokłada archiwa do otwartego okienka; false = nie ma takiego okienka. */
export function dolozArchiwa(pliki) {
  if (!otwarteOkno) return false;
  otwarteOkno(pliki);
  return true;
}

export function oknoRozpakuj(pliki, { wybrane = null, dostep = null, rodzaj = "rozpakuj", ustawienia = {} } = {}) {
  let archiwa = bezDalszychTomow([...new Set(pliki)]);
  const zap = przypomnij("rozpakuj", {});
  const u = { wspolny: false, folder: folderPliku(archiwa[0]), podfolder: true, kolizja: "nazwa", wewnetrzne: true, ...zap, ...ustawienia, usun: false };
  if (!u.folder) u.folder = folderPliku(archiwa[0]);
  const slowo = rodzaj === "odszyfruj" ? "Odszyfruj" : "Rozpakuj";

  const lista = el("ul", { class: "lista-plikow", "aria-label": "Archiwa" });
  const dostepPola = polaDostepu();
  const folder = poleSciezki({ rodzaj: "folder", tytul: "Folder docelowy" }, { value: u.folder, "aria-label": "Wspólny folder docelowy" });
  const blad = el("p", { class: "blad-pola", role: "alert" });
  const n1 = noweIdPola(), n2 = noweIdPola(), n3 = noweIdPola();
  const podfolder = el("input", { type: "checkbox", checked: u.podfolder, onchange: () => { u.podfolder = podfolder.checked; sprawdzRyzyko(); } });
  const glebiej = el("input", { type: "checkbox", checked: u.wewnetrzne, onchange: () => { u.wewnetrzne = glebiej.checked; } });
  const kolejka = el("p", { class: "pomoc" }, "Program sam sprawdzi, czy szybciej będzie równolegle, czy jedno po drugim, i pokaże wybór w panelu zadań.");
  const pokazFolder = () => (folder.el.hidden = !u.wspolny);
  const pytanieEl = el("legend", {});
  // wspólny folder + „Zastąp” + Kosz: z dwóch plików o tej samej nazwie zostałby jeden, bez archiwum do odzyskania
  const ryzyko = el("p", { class: "nota zla", role: "status" }, "Pliki o tych samych nazwach z różnych archiwów zastąpią się nawzajem, a archiwa trafią do Kosza. Bezpieczniej: osobne podfoldery albo „Zmień nazwę nowego”.");
  const sprawdzRyzyko = () => (ryzyko.hidden = !(u.usun && u.kolizja === "nadpisz" && !u.podfolder && archiwa.length > 1));
  const usuwanie = el("fieldset", { class: "grupa" }, pytanieEl,
    opcja(n3, "nie", true, "Nie, zostaw je", null, () => { u.usun = false; sprawdzRyzyko(); }),
    opcja(n3, "tak", false, "Tak, przenieś do Kosza", "Dopiero po pełnym rozpakowaniu ze zgodnymi sumami kontrolnymi. Przy błędzie, pominiętych plikach lub anulowaniu archiwum zostaje.", () => { u.usun = true; sprawdzRyzyko(); }));
  const miejsceEl = el("span", {});
  const legendaCelu = grupa("Dokąd",
    el("label", { class: "wybor" }, el("input", { type: "radio", name: n1, checked: !u.wspolny, onchange: () => { u.wspolny = false; pokazFolder(); } }), miejsceEl),
    opcja(n1, "wspolny", u.wspolny, "Do wskazanego folderu", null, () => { u.wspolny = true; pokazFolder(); folder.we.focus(); }),
    folder.el,
    el("label", { class: "wybor" }, podfolder, el("span", {}, "Każde do własnego podfolderu", el("small", {}, "Podfolder dostaje nazwę archiwum."))));
  const start = przycisk(slowo, () => {
    u.folder = folder.we.value.trim();
    if (u.wspolny && !/^([a-z]:\\|\\\\)/i.test(u.folder)) { blad.textContent = "Wskaż folder docelowy pełną ścieżką."; folder.we.focus(); return; }
    // o usuwaniu decyduje się za każdym razem od nowa
    pamietaj("rozpakuj", { wspolny: u.wspolny, podfolder: u.podfolder, kolizja: u.kolizja, wewnetrzne: u.wewnetrzne });
    const d1 = dostepPola.czytaj();
    const wybor = pustyDostep(d1) ? dostep || {} : d1;
    wyslijRozpakowanie(archiwa, u, wybor, { wybrane, rodzaj });
    d.zamknij();
  }, "glowny");

  const rysuj = () => {
    lista.replaceChildren(...archiwa.map((a) => el("li", {}, ikona("archiwum"), el("span", { title: a }, nazwaPliku(a)), el("small", {}, folderPliku(a)),
      archiwa.length > 1 && el("button", { type: "button", "aria-label": "Usuń z listy: " + nazwaPliku(a), title: "Usuń z listy", onclick: () => { archiwa = archiwa.filter((x) => x !== a); rysuj(); } }, ikona("zamknij")))));
    const wiele = archiwa.length > 1;
    d.ustawTytul(wybrane ? `${slowo} zaznaczone pliki` : wiele ? `${slowo} ${archiwow(archiwa.length)}` : `${slowo} archiwum`);
    kolejka.hidden = !wiele;
    miejsceEl.textContent = wiele ? "Obok każdego archiwum" : "Obok archiwum";
    podfolder.nextSibling.firstChild.textContent = wiele ? "Każde do własnego podfolderu" : "Do podfolderu z nazwą archiwum";
    podfolder.nextSibling.lastChild.hidden = !wiele;
    pytanieEl.textContent = wiele ? "Czy po rozpakowaniu usunąć archiwa?" : "Czy po rozpakowaniu usunąć archiwum?";
    sprawdzRyzyko();
  };
  const d = okienko({
    tytul: slowo,
    zawartosc: el("div", { class: "d-tresc" }, lista, wybrane && el("p", { class: "pomoc" }, `Wybrano ${pozycji(wybrane.length)} z archiwum.`),
      legendaCelu,
      grupa("Gdy plik już istnieje",
        segmenty("Gdy plik już istnieje", [["nazwa", "Zmień nazwę nowego"], ["pomin", "Pomiń"], ["nadpisz", "Zastąp"]], u.kolizja, (v) => { u.kolizja = v; sprawdzRyzyko(); }).el),
      !wybrane && grupa("Archiwum w archiwum",
        el("label", { class: "wybor" }, glebiej, el("span", {}, "Od razu rozpakuj archiwum z wnętrza", el("small", {}, "Gdy w środku jest tylko inne archiwum, ewentualnie z jednym plikiem .txt. W folderze zostaje jego zawartość, bez pliku tego archiwum.")))),
      // wybrane pliki to nie całe archiwum, więc nie ma czego usuwać
      !wybrane && usuwanie, ryzyko, kolejka,
      el("details", { open: rodzaj === "odszyfruj" && !dostep }, el("summary", {}, dostep && !pustyDostep(dostep) ? "Hasło (podane przy otwieraniu)" : "Hasło lub klucz"),
        el("p", { class: "pomoc" }, "Wspólne dla wszystkich. Zostaw puste, jeśli archiwa nie są zaszyfrowane."), dostepPola.el), blad),
    dol: el("div", { class: "d-dol" }, przycisk("Anuluj", () => d.zamknij()), start),
    przyZamknieciu: () => (otwarteOkno = null),
  });
  otwarteOkno = wybrane ? () => dymek("Dokończ najpierw to rozpakowanie.") : (nowe) => {
    const dobre = nowe.filter(toArchiwum);
    archiwa = bezDalszychTomow([...new Set([...archiwa, ...dobre])]);
    if (dobre.length < nowe.length) dymek("Dodano tylko archiwa.");
    rysuj();
  };
  pokazFolder();
  rysuj();
  start.focus();
}
