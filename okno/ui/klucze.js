// Klucze: nowa para, zamki istniejącego archiwum, zmiana hasła.
import { el, ikona, przycisk, nazwaPliku, folderPliku, dymek, toSzw } from "./pomoc.js";
import { Silnik, wywolaj } from "./most.js";
import { okienko, pole, poleHasla, poleSciezki, polaDostepu, zakladki, zapytajO, FILTR_KLUCZE } from "./okienka.js";
import { ocenHaslo } from "./haslo.js";

const FILTR_SZW = [{ nazwa: "Archiwa SzyfroWizera", rozszerzenia: ["szw"] }];

function formularzPary(poUtworzeniu) {
  const gdzie = poleSciezki({ rodzaj: "zapisz", tytul: "Zapisz klucz prywatny", nazwa: "moj.szwklucz", filtry: [{ nazwa: "Klucz prywatny", rozszerzenia: ["szwklucz"] }] });
  const h1 = poleHasla(), h2 = poleHasla();
  const blad = el("p", { class: "blad-pola", role: "alert" });
  const kopia = el("input", { type: "checkbox", onchange: () => (blad.textContent = "") });
  const wynik = el("div", {});
  const ocena = el("p", { class: "pomoc" });
  h1.we.addEventListener("input", () => (ocena.textContent = h1.we.value ? "Hasło: " + ocenHaslo(h1.we.value).opis.toLowerCase() : ""));
  const b = przycisk("Utwórz parę kluczy", async () => {
    let p = gdzie.we.value.trim();
    blad.textContent = "";
    if (!/^([a-z]:\\|\\\\)/i.test(p)) return (blad.textContent = "Wybierz miejsce na klucz prywatny.");
    if (!/\.szwklucz$/i.test(p)) p += ".szwklucz";
    if (h1.we.value !== h2.we.value) return (blad.textContent = "Hasła się różnią.");
    if (!kopia.checked) return (blad.textContent = "Potwierdź, że zrobisz kopię klucza.");
    const zajete = (await wywolaj("informacje", { sciezki: [p, p.replace(/klucz$/i, "pub")] })).find((x) => x.istnieje);
    // nadpisany klucz = na zawsze zamknięte archiwa, więc bez możliwości zastąpienia
    if (zajete) return (blad.textContent = `Plik ${nazwaPliku(zajete.sciezka)} już istnieje. Wybierz inną nazwę: zastąpienie klucza zamknęłoby na zawsze archiwa, które otwiera.`);
    b.disabled = true;
    try {
      const w = await Silnik.zapytaj({ cmd: "klucz_nowy", prywatny: p, haslo_klucza: h1.we.value });
      h1.we.value = h2.we.value = "";
      wynik.replaceChildren(el("div", { class: "zakladka" },
        el("p", { class: "nota" }, "Zrób teraz kopię klucza prywatnego na innym nośniku. Jeśli go stracisz, archiwów zamkniętych tylko nim nie otworzy nikt."),
        el("p", { class: "sciezka-tekst" }, el("b", {}, "Prywatny, tylko dla Ciebie: "), String(w.prywatny)),
        el("p", { class: "sciezka-tekst" }, el("b", {}, "Publiczny, możesz go rozdać: "), String(w.publiczny)),
        el("p", {}, el("b", {}, "Odcisk: "), el("code", {}, String(w.odcisk))),
        el("div", { class: "rzad" }, przycisk("Pokaż klucz w folderze", () => wywolaj("pokaz_w_folderze", { sciezka: w.prywatny }).catch((e) => dymek(String(e)))), poUtworzeniu && przycisk("Użyj tego klucza", () => poUtworzeniu(w.prywatny), "glowny"))));
      formularz.hidden = true;
    } catch (e) {
      blad.textContent = e.tekst;
    }
    b.disabled = false;
  }, "glowny");
  const formularz = el("div", { class: "zakladka" },
    el("p", {}, "Klucz prywatny zastępuje hasło: tym samym plikiem zamykasz i otwierasz archiwa. Klucz publiczny możesz dać innym, żeby pakowali dla Ciebie."),
    pole("Gdzie zapisać klucz prywatny", gdzie.el), el("div", { class: "rzad" }, pole("Hasło klucza (nieobowiązkowe)", h1.el), pole("Powtórz hasło", h2.el)), ocena,
    el("p", { class: "nota" }, "Utrata klucza prywatnego oznacza utratę danych. Nie ma kopii u producenta ani innej drogi do środka."),
    el("label", { class: "wybor" }, kopia, el("span", {}, "Rozumiem i zrobię kopię klucza na innym nośniku")), blad, el("div", {}, b));
  return el("div", { class: "zakladka" }, formularz, wynik);
}

/** Samodzielne okienko nowej pary, otwierane z ustawień szyfrowania. */
export function nowaPara(poUtworzeniu) {
  const d = okienko({ tytul: "Nowa para kluczy", zawartosc: el("div", { class: "d-tresc" }, formularzPary((p) => { d.zamknij(); poUtworzeniu(p); })), dol: null });
}

function zamki(poczatkowe) {
  const plik = poleSciezki({ rodzaj: "plik", tytul: "Wskaż archiwum", filtry: FILTR_SZW }, { value: poczatkowe });
  const tresc = el("div", { class: "zakladka" });
  let nr = 0;
  const wczytaj = async () => {
    const a = plik.we.value.trim(), n = ++nr;
    tresc.replaceChildren();
    if (!toSzw(a)) return tresc.append(el("p", { class: "pomoc" }, "Wskaż archiwum .szw, żeby zobaczyć, co je otwiera."));
    try {
      const i = await Silnik.zapytaj({ cmd: "info", archiwum: a });
      if (n === nr) rysuj(a, i);
    } catch (e) {
      if (n === nr) tresc.replaceChildren(el("p", { class: "blad-pola" }, e.tekst));
    }
  };
  const rysuj = (a, i) => {
    if (!i.zaszyfrowane) return tresc.replaceChildren(el("p", {}, "To archiwum nie jest zaszyfrowane, więc nie ma zamków."));
    const dostep = polaDostepu();
    const blad = el("p", { class: "blad-pola", role: "alert" });
    const wykonaj = async (cmd, udane) => {
      blad.textContent = "";
      try {
        await Silnik.zapytaj({ archiwum: a, ...dostep.czytaj(), ...cmd });
        dymek(udane);
        wczytaj();
      } catch (e) { blad.textContent = e.tekst; }
    };
    const n1 = poleHasla(), n2 = poleHasla(), nk = poleSciezki({ rodzaj: "plik", tytul: "Wskaż klucz", filtry: FILTR_KLUCZE });
    const nowe = () => {
      if (!n1.we.value || n1.we.value !== n2.we.value) { blad.textContent = n1.we.value ? "Nowe hasła się różnią." : "Wpisz nowe hasło."; return null; }
      return n1.we.value;
    };
    const z = i.zamki || [];
    tresc.replaceChildren(
      el("div", {}, el("p", { class: "etykieta" }, "Zamki tego archiwum"), el("p", { class: "pomoc" }, "Każdy z nich otwiera całe archiwum."),
        el("ul", { class: "lista-plikow" }, z.map((opis, k) => el("li", {}, ikona("klodka"), el("span", {}, String(opis)), z.length > 1 && przycisk("Usuń", async () => {
          if (await zapytajO("Usunąć ten zamek?", [String(opis), "Tym hasłem lub kluczem nie da się już otworzyć archiwum."], [["Anuluj", false], ["Usuń zamek", true, "glowny"]])) wykonaj({ cmd: "zamek_usun", nr: k }, "Zamek usunięty");
        }, "maly"))))),
      el("div", {}, el("p", { class: "etykieta" }, "Obecne hasło lub klucz"), dostep.el),
      el("div", {}, el("p", { class: "etykieta" }, "Nowe hasło"), el("div", { class: "rzad" }, pole("Hasło", n1.el), pole("Powtórz", n2.el)),
        el("div", { class: "karta-dol" }, przycisk("Zmień hasło", () => { const h = nowe(); if (h) wykonaj({ cmd: "zmien_haslo", nowe_haslo: h }, "Hasło zmienione"); }, "maly"), przycisk("Dodaj jako kolejny zamek", () => { const h = nowe(); if (h) wykonaj({ cmd: "zamek_dodaj", nowe_haslo: h, nowy_klucz: "" }, "Zamek dodany"); }, "maly"))),
      el("div", {}, pole("Nowy klucz", nk.el), el("div", { class: "karta-dol" }, przycisk("Dodaj klucz jako zamek", () => { const k = nk.we.value.trim(); if (!k) return (blad.textContent = "Wskaż plik klucza."); wykonaj({ cmd: "zamek_dodaj", nowe_haslo: "", nowy_klucz: k }, "Zamek dodany"); }, "maly"))),
      blad);
  };
  let zw = 0;
  plik.we.addEventListener("input", () => { clearTimeout(zw); zw = setTimeout(wczytaj, 300); });
  wczytaj();
  return el("div", { class: "zakladka" }, pole("Archiwum", plik.el), tresc);
}

export function oknoKluczy(archiwum = "") {
  const a = formularzPary(null), b = zamki(archiwum);
  const zak = zakladki([["para", "Nowa para kluczy", a], ["zamki", "Zamki archiwum", b]], archiwum ? "zamki" : "para");
  okienko({ tytul: "Klucze", zawartosc: [zak.pasek, el("div", { class: "d-tresc stala" }, a, b)], dol: null });
}
