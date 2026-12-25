// Klucze: nowy zestaw (prywatny i publiczny), zamki istniejącego archiwum, zmiana hasła, hasła domyślne, klucz tego komputera.
import { el, ikona, przycisk, nazwaPliku, folderPliku, dymek, toSzw } from "./pomoc.js";
import { Silnik, wywolaj } from "./most.js";
import { okienko, pole, poleHasla, poleSciezki, polaDostepu, zakladki, zapytajO, FILTR_KLUCZE } from "./okienka.js";
import { ocenHaslo } from "./haslo.js";

const FILTR_SZW = [{ nazwa: "Archiwa SzyfroWizera", rozszerzenia: ["szw"] }];

function formularzPary(poUtworzeniu) {
  const gdzie = poleSciezki({ rodzaj: "folder", tytul: "Wybierz folder na klucze" });
  const nazwa = el("input", { type: "text", value: "moje klucze", maxlength: 100, spellcheck: false, autocomplete: "off" });
  const h1 = poleHasla(), h2 = poleHasla();
  const blad = el("p", { class: "blad-pola", role: "alert" });
  const powstana = el("p", { class: "pomoc" });
  const pliki = () => {
    const n = nazwa.value.trim().replace(/\.szw(klucz|pub)$/i, "");
    return n && `${gdzie.we.value.trim().replace(/[\\/]+$/, "")}\\${n}`;
  };
  const pokazPliki = () => {
    const n = nazwaPliku(pliki() || "");
    powstana.textContent = n ? `Powstaną dwa pliki: ${n}.szwklucz (prywatny) i ${n}.szwpub (publiczny).` : "";
  };
  nazwa.addEventListener("input", pokazPliki);
  pokazPliki();
  const kopia = el("input", { type: "checkbox", onchange: () => (blad.textContent = "") });
  const wynik = el("div", {});
  const ocena = el("p", { class: "pomoc" });
  h1.we.addEventListener("input", () => (ocena.textContent = h1.we.value ? "Hasło: " + ocenHaslo(h1.we.value).opis.toLowerCase() : ""));
  const b = przycisk("Utwórz zestaw kluczy", async () => {
    blad.textContent = "";
    if (!/^([a-z]:\\|\\\\)/i.test(gdzie.we.value.trim())) return (blad.textContent = "Wybierz folder na klucze.");
    if (!pliki()) return (blad.textContent = "Wpisz nazwę zestawu.");
    if (/[\\/:*?"<>|]/.test(nazwa.value)) return (blad.textContent = 'Nazwa nie może zawierać znaków \\ / : * ? " < > |');
    const p = pliki() + ".szwklucz";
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
    pole("Folder na klucze", gdzie.el), pole("Nazwa zestawu", nazwa), powstana, el("div", { class: "rzad" }, pole("Hasło klucza (nieobowiązkowe)", h1.el), pole("Powtórz hasło", h2.el)), ocena,
    el("p", { class: "nota" }, "Utrata klucza prywatnego oznacza utratę danych. Nie ma kopii u producenta ani innej drogi do środka."),
    el("label", { class: "wybor" }, kopia, el("span", {}, "Rozumiem i zrobię kopię klucza na innym nośniku")), blad, el("div", {}, b));
  return el("div", { class: "zakladka" }, formularz, wynik);
}

/** Samodzielne okienko nowego zestawu, otwierane z ustawień szyfrowania. */
export function nowaPara(poUtworzeniu) {
  const d = okienko({ tytul: "Nowy zestaw kluczy", zawartosc: el("div", { class: "d-tresc" }, formularzPary((p) => { d.zamknij(); poUtworzeniu(p); })), dol: null });
}

// ---------- klucz tego komputera ----------

const FILTR_KOPII = [{ nazwa: "Klucz prywatny", rozszerzenia: ["szwklucz"] }];

function oknoKopii(poZapisie) {
  const gdzie = poleSciezki({ rodzaj: "zapisz", tytul: "Zapisz kopię klucza", nazwa: "klucz tego komputera.szwklucz", filtry: FILTR_KOPII });
  const h1 = poleHasla(), h2 = poleHasla();
  const blad = el("p", { class: "blad-pola", role: "alert" });
  const zapisz = async () => {
    let p = gdzie.we.value.trim();
    blad.textContent = "";
    if (!/^([a-z]:\\|\\\\)/i.test(p)) return (blad.textContent = "Wybierz miejsce na kopię klucza.");
    if (!/\.szwklucz$/i.test(p)) p += ".szwklucz";
    if (h1.we.value !== h2.we.value) return (blad.textContent = "Hasła się różnią.");
    if ((await wywolaj("informacje", { sciezki: [p] }))[0].istnieje) return (blad.textContent = "Ten plik już istnieje. Wybierz inną nazwę.");
    b.disabled = true;
    try {
      await Silnik.zapytaj({ cmd: "klucz_komputera_kopia", prywatny: p, haslo_klucza: h1.we.value });
      d.zamknij();
      dymek("Kopia klucza zapisana: " + nazwaPliku(p));
      poZapisie();
    } catch (e) { blad.textContent = e.tekst; }
    b.disabled = false;
  };
  const b = przycisk("Zapisz kopię", zapisz, "glowny");
  const d = okienko({ tytul: "Kopia klucza tego komputera", klasa: "male",
    zawartosc: el("div", { class: "d-tresc" },
      el("p", {}, "Kto ma ten plik, otworzy archiwa zaszyfrowane bez hasła na tym komputerze. Trzymaj go na pendrivie lub innym dysku."),
      pole("Gdzie zapisać", gdzie.el), pole("Hasło kopii (nieobowiązkowe)", h1.el), pole("Powtórz hasło", h2.el), blad),
    dol: el("div", { class: "d-dol" }, przycisk("Anuluj", () => d.zamknij()), b) });
}

/** Stan klucza komputera z przyciskiem kopii. wczytaj() odświeża, poOdczycie dostaje świeży stan. */
export function stanKlucza(poOdczycie) {
  const w = el("div", { class: "zakladka", "aria-live": "polite" });
  const wczytaj = async () => {
    try {
      const s = await Silnik.zapytaj({ cmd: "klucz_komputera" });
      w.replaceChildren(
        el("p", { class: "pomoc" }, !s.jest ? "Klucz powstanie sam przy pierwszym takim archiwum." : s.kopia ? "Kopia klucza została zapisana." : "Klucz tego komputera nie ma jeszcze kopii.", s.jest && " Odcisk: ", s.jest && el("code", {}, s.odcisk)),
        s.niepewny ? el("p", { class: "nota" }, "Nie wiadomo, czy ten klucz powstał na tym komputerze, czy wczytano go z kopii w starszej wersji. Jeśli kopia była cudza, jej właściciel otworzy też nowe archiwa. Rozstrzygniesz to w oknie Klucze, zakładka „Ten komputer”.") : "",
        el("div", {}, przycisk(s.kopia ? "Zapisz kolejną kopię…" : "Zapisz kopię klucza…", () => oknoKopii(wczytaj), "maly")));
      poOdczycie?.(s);
    } catch (e) { w.replaceChildren(el("p", { class: "blad-pola" }, e.tekst || String(e))); }
  };
  return { el: w, wczytaj };
}

function tenKomputer() {
  const inne = el("div", {});
  const uzywaj = async (odcisk) => {
    blad.textContent = "";
    if (!await zapytajO("Używać tego klucza do nowych archiwów?", ["Nowe archiwa „Bez hasła, tylko ten komputer” otworzy każdy, kto ma kopię klucza " + odcisk + ". Zrób to tylko wtedy, gdy to Twój klucz, na przykład po przenosinach na ten komputer.", "Dotychczasowy klucz zostaje i nadal otwiera swoje archiwa."], [["Anuluj", false], ["Używaj tego klucza", true, "glowny"]])) return;
    try {
      await Silnik.zapytaj({ cmd: "klucz_komputera_uzywaj", odcisk });
      dymek("Nowe archiwa zamyka teraz klucz " + odcisk);
      stan.wczytaj();
    } catch (e) { blad.textContent = e.tekst; }
  };
  const nowy = async () => {
    blad.textContent = "";
    if (!await zapytajO("Utworzyć nowy własny klucz?", ["Nowe archiwa „Bez hasła, tylko ten komputer” zamknie nowy klucz. Zrób potem jego kopię: poprzednia ich nie otworzy.", "Dotychczasowe klucze zostają i nadal otwierają swoje archiwa. Archiwa już zamknięte się nie zmieniają."], [["Anuluj", false], ["Utwórz klucz", true, "glowny"]])) return;
    try {
      const s = await Silnik.zapytaj({ cmd: "klucz_komputera_nowy" });
      dymek("Nowe archiwa zamyka teraz klucz " + s.odcisk);
      stan.wczytaj();
    } catch (e) { blad.textContent = e.tekst; }
  };
  const stan = stanKlucza((s) => inne.replaceChildren(...(s.jest ? [el("div", { class: "rzad" },
    s.niepewny && przycisk("To mój klucz", () => uzywaj(s.odcisk), "maly"), przycisk("Utwórz nowy własny klucz…", nowy, "maly"))] : []), ...(s.inne?.length ? [
    el("p", { class: "etykieta" }, "Pozostałe klucze"), el("p", { class: "pomoc" }, "Tylko otwierają swoje archiwa. Nowych nie zamykają."),
    el("ul", { class: "lista-plikow" }, s.inne.map((o) => el("li", {}, ikona("klodka"), el("code", {}, o), el("span", {}), przycisk("Używaj do nowych archiwów", () => uzywaj(o), "maly"))))] : [])));
  const plik = poleSciezki({ rodzaj: "plik", tytul: "Wskaż kopię klucza", filtry: FILTR_KOPII }), h = poleHasla();
  const blad = el("p", { class: "blad-pola", role: "alert" });
  const b = przycisk("Wczytaj kopię", async () => {
    blad.textContent = "";
    if (!/\.szwklucz$/i.test(plik.we.value.trim())) return (blad.textContent = "Wskaż plik kopii .szwklucz.");
    b.disabled = true;
    try {
      await Silnik.zapytaj({ cmd: "klucz_komputera_wczytaj", prywatny: plik.we.value.trim(), haslo_klucza: h.we.value });
      h.we.value = "";
      dymek("Klucz wczytany. Archiwa zamknięte nim otworzą się teraz same. Nowe zamyka nadal klucz tego komputera.");
      stan.wczytaj();
    } catch (e) { blad.textContent = e.tekst; }
    b.disabled = false;
  });
  stan.wczytaj();
  return el("div", { class: "zakladka" },
    el("p", {}, "Tym kluczem program zamyka archiwa szyfrowane „Bez hasła, tylko ten komputer” i sam je potem otwiera. Klucz jest zabezpieczony przez Windows i odczyta go tylko to konto."),
    stan.el, inne,
    el("div", {}, el("p", { class: "etykieta" }, "Archiwa z innego komputera albo sprzed instalacji Windows"),
      el("div", { class: "rzad" }, pole("Kopia klucza (.szwklucz)", plik.el), pole("Hasło kopii, jeśli było", h.el)), blad, el("div", { class: "karta-dol" }, b)));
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
      i.otwarte ? el("p", { class: "nota" }, "To archiwum otworzy każdy. Żeby je zabezpieczyć, dodaj hasło albo klucz, a potem usuń zamek „Otwarty”. Kto ma już kopię tego pliku, nadal ją otworzy.") : "",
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

/** Pula haseł, które program próbuje sam, zanim zapyta. */
function haslaDomyslne() {
  const lista = el("div", { "aria-live": "polite" });
  const blad = el("p", { class: "blad-pola", role: "alert" });
  const nazwa = el("input", { type: "text", maxlength: 60, spellcheck: false, autocomplete: "off", placeholder: "np. Archiwa z pracy" }), h = poleHasla();
  const zrob = async (cmd) => {
    blad.textContent = "";
    try { rysuj(await Silnik.zapytaj(cmd)); return true; } catch (e) { blad.textContent = e.tekst || String(e); return false; }
  };
  const wiersz = (x) => {
    const tajne = el("input", { type: "text", readOnly: true, hidden: true, "data-sekret": true, "aria-label": "Hasło: " + x.nazwa });
    const oko = el("button", { type: "button", title: "Pokaż hasło", "aria-label": "Pokaż hasło: " + x.nazwa, "aria-pressed": "false", onclick: async () => {
      if (tajne.hidden) {
        try { tajne.value = (await Silnik.zapytaj({ cmd: "hasla_pokaz", hid: x.id })).haslo; } catch (e) { return (blad.textContent = e.tekst); }
      } else tajne.value = "";
      tajne.hidden = !tajne.hidden;
      oko.setAttribute("aria-pressed", String(!tajne.hidden));
    } }, ikona("oko"));
    return el("li", {}, ikona("klodka"), el("span", { title: x.nazwa }, x.nazwa), tajne, oko,
      el("button", { type: "button", title: "Usuń z listy", "aria-label": "Usuń z listy: " + x.nazwa, onclick: async () => {
        if (await zapytajO("Usunąć hasło z listy?", [x.nazwa, "Program przestanie go próbować. Archiwa się nie zmienią, ale jeśli nie masz tego hasła zapisanego gdzie indziej, już ich nie otworzysz."], [["Anuluj", false], ["Usuń hasło", true, "glowny"]])) zrob({ cmd: "hasla_usun", hid: x.id });
      } }, ikona("zamknij")));
  };
  const rysuj = ({ hasla }) => lista.replaceChildren(hasla.length ? el("ul", { class: "lista-plikow hasla", "aria-label": "Hasła domyślne" }, hasla.map(wiersz)) : el("p", { class: "pomoc" }, "Lista jest pusta, więc program od razu pyta o hasło."));
  const dodaj = async () => {
    if (!h.we.value) return (blad.textContent = "Wpisz hasło.");
    if (await zrob({ cmd: "hasla_dodaj", nazwa: nazwa.value.trim(), haslo: h.we.value })) { nazwa.value = h.we.value = ""; nazwa.focus(); }
  };
  zrob({ cmd: "hasla_lista" });
  return el("div", { class: "zakladka" },
    el("p", {}, "Gdy otwierasz zaszyfrowane archiwum, program najpierw sam próbuje tych haseł. Pyta dopiero wtedy, gdy żadne nie pasuje."),
    lista,
    el("form", { class: "zakladka", onsubmit: (e) => { e.preventDefault(); dodaj(); } },
      el("div", { class: "rzad" }, pole("Nazwa (nieobowiązkowa)", nazwa), pole("Nowe hasło", h.el)), blad, el("div", {}, el("button", { type: "submit", class: "przycisk glowny" }, "Dodaj hasło"))),
    el("p", { class: "nota" }, "Hasła szyfruje Windows i odczyta je tylko to konto. Kto korzysta z Twojego konta, otworzy te archiwa bez pytania i może podejrzeć hasła na tej liście."));
}

export function oknoKluczy(archiwum = "") {
  const a = formularzPary(null), b = zamki(archiwum), c = tenKomputer(), h = haslaDomyslne();
  const zak = zakladki([["para", "Nowy zestaw kluczy", a], ["zamki", "Zamki archiwum", b], ["hasla", "Hasła domyślne", h], ["komputer", "Ten komputer", c]], archiwum ? "zamki" : "para");
  okienko({ tytul: "Klucze", zawartosc: [zak.pasek, el("div", { class: "d-tresc stala" }, a, b, h, c)], dol: null });
}
