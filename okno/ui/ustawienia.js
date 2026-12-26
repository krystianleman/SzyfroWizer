// Okno ustawień przed spakowaniem lub zaszyfrowaniem: Kompresja, Szyfrowanie, Ochrona, Cel.
import { el, ikona, przycisk, bajty, bajtyOdDo, czas, czasOdDo, plikow, pozycji, nazwaPliku, folderPliku, polacz, rdzenNazwy, bladNazwy, dymek, przypomnij, pamietaj } from "./pomoc.js";
import { Silnik, wywolaj } from "./most.js";
import { okienko, pole, poleHasla, poleSciezki, segmenty, zakladki, zapytajO, noweIdPola, FILTR_KLUCZE } from "./okienka.js";
import { ocenHaslo } from "./haslo.js";
import { zlec, niedokonczone } from "./zadania.js";
import { opcja } from "./rozpakuj.js";
import { nowaPara, stanKlucza } from "./klucze.js";
import { poleTerminu } from "./termin.js";

export const DOMYSLNE = {
  format: "szw", poziom: 6, duplikaty: true, wnetrze: true, filtry: true, turbo: false, slownik_mb: 0, watki: 0, ram_mb: 0,
  naprawa: 3, test_po: true, czesci_mb: 0,
  szyfr: "", kdf: "argon2id", sila: 1, ukryj_nazwy: true, zamykanie: "haslo", bez: "komputer",
};
const FORMATY = [
  ["szw", "SZW: najmocniejszy, z naprawą i szyfrowaniem", ".szw"], ["zip", "ZIP: otworzy każdy komputer", ".zip"], ["7z", "7z: mocny i popularny", ".7z"],
  ["tar", "TAR: bez kompresji", ".tar"], ["tar.gz", "TAR.GZ", ".tar.gz"], ["tar.xz", "TAR.XZ", ".tar.xz"], ["tar.zst", "TAR.ZST", ".tar.zst"],
];
const POZIOMY = ["Bez kompresji", "Najszybszy", "Szybki", "Szybki+", "Szybki++", "Mocny−", "Mocny", "Mocny+", "Mocny++", "Mocny+++", "Ekstremalny", "Ekstremalny+", "Ekstremalny++"];
/** Metoda stojąca za poziomem: SZW jak w rdzen/silniki.rs, reszta jak w obce. Pusty napis: dane bez kompresji. */
export function metoda(format, poziom) {
  if (format === "tar.xz") return "LZMA2"; // te dwa kompresują także na poziomie 0
  if (format === "tar.zst") return "Zstandard";
  if (format === "tar" || !poziom) return "";
  if (format === "szw") return poziom <= 4 ? "Zstandard" : poziom <= 9 ? "LZMA2" : "CM";
  return format === "7z" ? "LZMA2" : "Deflate";
}
const OPIS_CM = "mieszanie modeli";
function opiszPoziom(format, poziom) {
  if (format === "tar") return "TAR nie kompresuje, poziom nic nie zmienia";
  const m = metoda(format, poziom), stopien = m && !poziom ? POZIOMY[1] : POZIOMY[poziom];
  return `Poziom ${poziom}: ` + [stopien.replace(/[+−]+$/, "").toLowerCase(), m === "CM" ? `CM (${OPIS_CM})` : m, m === "CM" && "rozpakowanie trwa tyle co pakowanie"].filter(Boolean).join(", ");
}
const SZYFRY = [["xchacha20", "XChaCha20-Poly1305", [256]], ["chacha20", "ChaCha20-Poly1305", [256]], ["aes-gcm", "AES-GCM", [256, 192, 128]], ["aes-gcm-siv", "AES-GCM-SIV", [256, 128]], ["aes-ctr", "AES-CTR + HMAC", [256, 192, 128]],
  ["aegis", "AEGIS-256", [256]], ["ascon", "Ascon-AEAD128", [128]], ["serpent", "Serpent", [256, 192, 128]], ["twofish", "Twofish", [256, 192, 128]], ["camellia", "Camellia", [256, 192, 128]], ["aria", "ARIA", [256, 192, 128]]];
const PROSTE = [["", "Bez szyfrowania", "Każdy otworzy archiwum."], ["xchacha20", "Zalecane", "XChaCha20, bezpieczny i szybki."], ["aegis", "Najszybsze", "AEGIS-256, dla dużych zbiorów."], ["kaskada2", "Kaskada", "AES-256 i XChaCha20, dwa osobne klucze."]];
const GOTOWE = { kaskada2: ["aes-gcm", "xchacha20"], kaskada3: ["aes-ctr", "serpent", "twofish"] };

export const roz = (format) => FORMATY.find((f) => f[0] === format)?.[2] || ".szw";
export function nazwijSzyfr(s) {
  return (GOTOWE[s] || s.split("+")).map((w) => { const m = w.match(/^(.*?)(?:-(\d+))?$/); return (SZYFRY.find((x) => x[0] === m[1])?.[1] || w) + (m[2] ? " " + m[2] : ""); }).join(" + ");
}

/** Tryb odwrotny. Czas: najmocniejszy poziom, który się wyrobi. Rozmiar: najszybszy, który się zmieści.
    Zwraca {poziom, pewne} albo null, gdy nawet najlepszy wynik nie spełnia warunku. */
export function dobierz(poziomy, tryb, granica) {
  const p = [...poziomy].sort((a, b) => a.poziom - b.poziom);
  const najlepszy = (pasuje, wybierz) => { const l = p.filter(pasuje); return l.length ? wybierz(l) : null; };
  if (tryb === "czas") {
    const mniejszy = (l) => l.reduce((a, b) => (b.rozmiar_max + b.rozmiar_min < a.rozmiar_max + a.rozmiar_min ? b : a));
    const pewny = najlepszy((x) => x.czas_max <= granica, mniejszy);
    if (pewny) return { poziom: pewny.poziom, pewne: true };
    const moze = najlepszy((x) => x.czas_min <= granica, (l) => l.reduce((a, b) => (b.czas_max < a.czas_max ? b : a)));
    return moze && { poziom: moze.poziom, pewne: false };
  }
  const szybszy = (l) => l.reduce((a, b) => (b.czas_max < a.czas_max ? b : a));
  const pewny = najlepszy((x) => x.rozmiar_max <= granica, szybszy);
  if (pewny) return { poziom: pewny.poziom, pewne: true };
  const moze = najlepszy((x) => x.rozmiar_min <= granica, (l) => l.reduce((a, b) => (b.rozmiar_max < a.rozmiar_max ? b : a)));
  return moze && { poziom: moze.poziom, pewne: false };
}

const zaznacz = (wartosc, tekst, pomoc, zmiana) => {
  const p = el("input", { type: "checkbox", checked: wartosc, onchange: () => zmiana(p.checked) });
  return { p, el: el("label", { class: "wybor" }, p, el("span", {}, tekst, pomoc && el("small", {}, pomoc))) };
};
const lista = (opcje, wartosc, zmiana) => {
  const s = el("select", { onchange: () => zmiana(s.value) }, opcje.map(([v, t]) => el("option", { value: v }, t)));
  s.value = String(wartosc);
  return s;
};
const liczbowe = (wartosc, zmiana, max) => el("input", { type: "number", min: 0, max, step: 1, value: wartosc || "", placeholder: "automatycznie", oninput: (e) => zmiana(Math.min(max, Math.max(0, Math.floor(+e.target.value || 0)))) });

let otwarteOkno = null, naPostepPrognozy = null;
Silnik.on("prognoza", (m) => naPostepPrognozy?.(m));
export function dolozPliki(pliki) {
  if (!otwarteOkno) return false;
  otwarteOkno(pliki);
  return true;
}

export async function oknoPakowania(pliki, { rodzaj = "spakuj", ustawienia = null, cel = null, plan = null, poPlanie = null, tmp = null } = {}) {
  let wejscie = [...new Set(pliki)];
  const szyfrowanie = rodzaj === "zaszyfruj";
  const u = { ...DOMYSLNE, ...przypomnij("pakowanie", {}), ...ustawienia };
  if (!ustawienia) u.szyfr = "";
  if (szyfrowanie) Object.assign(u, { format: "szw", poziom: 0, turbo: false, szyfr: u.szyfr || "xchacha20" });
  // `plan`: to samo okno ustawia zadanie automatycznej archiwizacji zamiast pakować od razu
  const slowo = plan ? "Zapisz zadanie" : szyfrowanie ? "Zaszyfruj" : "Spakuj";
  const termin = plan && poleTerminu(plan);
  let prognoza = null, idPrognozy = null, tryb = "poziom", nazwaRuszona = !!cel;

  const obcy = () => u.format !== "szw";
  const maxPoziom = () => (obcy() ? 9 : 12);
  const zHaslem = () => !obcy() || u.format === "zip" || u.format === "7z";

  // ---------- kompresja ----------
  const suwak = el("input", { class: "suwak", type: "range", min: 0, max: 12, step: 1, "aria-label": "Poziom kompresji", oninput: () => { tryb = "poziom"; trybSeg.ustaw("poziom"); granicaEl.hidden = true; wybierzPoziom(+suwak.value); } });
  const opisPoziomu = el("p", { class: "etykieta" });
  const cialo = el("tbody", {});
  const notaPrognozy = el("p", { class: "pomoc", role: "status" });
  // pasek: spis plików nie ma znanego końca, potem próbki (do 15%) i pomiar poziomów
  const pasekP = el("i", {}), tasmaP = el("div", { class: "tasma", role: "progressbar", "aria-label": "Postęp prognozy", "aria-valuemin": 0, "aria-valuemax": 100 }, pasekP);
  const opisP = el("p", { class: "pomoc" }), postepPrognozy = el("div", { class: "postep-prognozy", hidden: true }, tasmaP, opisP);
  let poziomyOd = 0;
  function pokazPostep(m) {
    postepPrognozy.hidden = !m;
    if (!m) { poziomyOd = 0; return; }
    const f = m.wszystko > 0 ? Math.min(1, m.zrobione / m.wszystko) : 0, mierzy = m.etap === "Sprawdzam poziomy";
    const cale = mierzy ? 15 + 85 * f : m.etap === "Czytam próbki" ? 15 * f : null;
    tasmaP.classList.toggle("bez-konca", cale === null);
    pasekP.style.transform = cale === null ? "" : `translateX(${cale - 100}%)`;
    if (cale === null) tasmaP.removeAttribute("aria-valuenow"); else tasmaP.setAttribute("aria-valuenow", Math.round(cale));
    if (mierzy && !poziomyOd) poziomyOd = Date.now();
    const minelo = (Date.now() - poziomyOd) / 1000, zostalo = mierzy && f > .05 && minelo > 1 ? (minelo * (1 - f)) / f : null;
    opisP.textContent = [m.etap || "Zaczynam", m.etap === "Szukam plików" && m.zrobione > 0 && `znalezione: ${m.zrobione.toLocaleString("pl")}`, cale !== null && `${Math.round(cale)}%`, zostalo !== null && `zostało około ${czas(Math.max(1, zostalo))}`].filter(Boolean).join(", ");
  }
  naPostepPrognozy = (m) => { if (m.id === idPrognozy) pokazPostep(m); };
  const granica = el("input", { type: "number", min: 0.1, step: "any", value: 10, "aria-label": "Granica", oninput: () => dobierzPoziom() });
  const jednostka = el("select", { "aria-label": "Jednostka", onchange: () => dobierzPoziom() });
  const dobrane = el("p", { class: "pomoc", role: "status" });
  const granicaEl = el("div", { class: "rzad", hidden: true }, granica, jednostka, dobrane);
  const trybSeg = segmenty("Sposób wyboru poziomu", [["poziom", "Wybieram poziom"], ["czas", "Mam tyle czasu"], ["rozmiar", "Ma się zmieścić w"]], "poziom", (v) => {
    tryb = v;
    granicaEl.hidden = v === "poziom";
    if (v !== "poziom") {
      jednostka.replaceChildren(...(v === "czas" ? [["60", "minut"], ["3600", "godzin"]] : [["1073741824", "GB"], ["1048576", "MB"]]).map(([w, t]) => el("option", { value: w }, t)));
      if (v === "rozmiar" && prognoza) {
        // na start połowa danych, w czytelnej jednostce
        const p = prognoza.bajty / 2, mb = p < 1073741824;
        jednostka.value = mb ? "1048576" : "1073741824";
        granica.value = Math.max(1, Math.round((p / +jednostka.value) * 10) / 10);
      } else if (v === "czas") granica.value = 10;
      dobierzPoziom();
      granica.select();
      granica.focus();
    } else dobrane.textContent = "";
  });
  const zaawKompresja = el("details", {}, el("summary", {}, "Zaawansowane"),
    zaznacz(u.duplikaty, "Zapisuj powtórzone fragmenty tylko raz", null, (v) => (u.duplikaty = v)).el,
    zaznacz(u.wnetrze, "Kompresuj wnętrze plików DOCX, PDF, PNG i JPEG", "Mniejszy wynik, dłuższa praca. Pliki wracają co do bitu.", (v) => { u.wnetrze = v; odswiezPrognoze(); }).el,
    zaznacz(u.filtry, "Filtry dla programów i danych liczbowych", null, (v) => (u.filtry = v)).el,
    el("div", { class: "siatka" },
      pole("Słownik (MB)", liczbowe(u.slownik_mb, (v) => { u.slownik_mb = v; odswiezPrognoze(600); }, 4096)),
      pole("Wątki", liczbowe(u.watki, (v) => (u.watki = v), 256)),
      pole("Limit pamięci (MB)", liczbowe(u.ram_mb, (v) => (u.ram_mb = v), 1048576))));
  // ekstremalnie szybko: silnik sam wyłącza powtórki i wnętrze plików, tu znikają jeszcze dane naprawcze i test
  let przedTurbo = null;
  const turboW = zaznacz(u.turbo, "Ekstremalnie szybko", "Najkrótszy czas, większy plik. Wyłącza szukanie powtórek, dane naprawcze i test na końcu. Test wróci sam, gdy pliki źródłowe mają trafić do Kosza.", (v) => { ustawTurbo(v); odswiezPrognoze(); });
  function ustawTurbo(v) {
    if (v === u.turbo) return;
    u.turbo = v;
    if (v) {
      przedTurbo = { poziom: u.poziom, naprawa: u.naprawa, test_po: u.test_po };
      Object.assign(u, { poziom: 1, naprawa: 0, test_po: false });
      tryb = "poziom";
      trybSeg.ustaw("poziom");
      granicaEl.hidden = true;
    } else Object.assign(u, przedTurbo || { naprawa: DOMYSLNE.naprawa, test_po: DOMYSLNE.test_po });
    turboW.p.checked = v;
    for (const x of naprawaEl.querySelectorAll("input")) x.checked = +x.value === u.naprawa;
    testPoW.p.checked = zTestem();
    ustawPoziom(u.poziom);
  }
  /** Wybór innego poziomu wychodzi z trybu ekstremalnie szybkiego. */
  function wybierzPoziom(p) {
    if (u.turbo && p !== 1) { ustawTurbo(false); odswiezPrognoze(300); }
    ustawPoziom(p);
  }
  const tabela = el("table", { class: "prognoza" }, el("thead", {}, el("tr", {}, ["Poziom", "Metoda", "Rozmiar", "Pakowanie", "Rozpakowanie", "Pamięć"].map((t) => el("th", { scope: "col" }, t)))), cialo);
  const zKompresja = el("div", { class: "zakladka" }, trybSeg.el, granicaEl, el("div", {}, opisPoziomu, suwak), turboW.el, notaPrognozy, postepPrognozy, tabela, zaawKompresja);

  function ustawPoziom(p) {
    u.poziom = Math.min(maxPoziom(), Math.max(0, p));
    suwak.max = maxPoziom();
    suwak.value = u.poziom;
    opisPoziomu.textContent = u.turbo && !obcy() ? "Poziom 1: ekstremalnie szybko, Zstandard" : opiszPoziom(u.format, u.poziom);
    suwak.setAttribute("aria-valuetext", opisPoziomu.textContent);
    for (const tr of cialo.children) tr.classList.toggle("wybrany", tr._p === u.poziom);
    podsumuj();
  }
  function rysujTabele() {
    tabela.hidden = turboW.el.hidden = obcy();
    if (obcy()) { notaPrognozy.textContent = "Prognoza rozmiaru i czasu działa tylko dla archiwów SZW."; return; }
    const w = prognoza?.poziomy;
    if (!w) { cialo.replaceChildren(); return; }
    const caly = Math.max(1, prognoza.bajty);
    cialo.replaceChildren(...w.map((p) => {
      const s = el("i", {});
      s.style.width = Math.min(100, (p.rozmiar_max / caly) * 100) + "%";
      const tr = el("tr", { onclick: () => { tryb = "poziom"; trybSeg.ustaw("poziom"); granicaEl.hidden = true; wybierzPoziom(p.poziom); } },
        el("td", {}, `${p.poziom}  ${p.poziom === 1 && prognoza.turbo ? "Ekstr. szybki" : POZIOMY[p.poziom]?.replace(/[+−]+$/, "") || ""}`), el("td", { title: metoda("szw", p.poziom) === "CM" ? OPIS_CM : null }, metoda("szw", p.poziom) || "–"), el("td", {}, bajtyOdDo(p.rozmiar_min, p.rozmiar_max), el("span", { class: "slupek", "aria-hidden": "true" }, s)),
        el("td", {}, czasOdDo(p.czas_min, p.czas_max)), el("td", {}, czasOdDo(p.odczyt_min, p.odczyt_max)), el("td", {}, bajty(p.ram)));
      tr._p = p.poziom;
      return tr;
    }));
    zaznaczOdpadajace();
    ustawPoziom(u.poziom);
  }
  function granicaTeraz() { return Math.max(0, +String(granica.value).replace(",", ".") || 0) * +jednostka.value; }
  function zaznaczOdpadajace() {
    const g = tryb === "poziom" ? 0 : granicaTeraz();
    for (const tr of cialo.children) {
      const p = prognoza.poziomy.find((x) => x.poziom === tr._p);
      tr.classList.toggle("odpada", tryb === "czas" ? p.czas_min > g : tryb === "rozmiar" ? p.rozmiar_min > g : false);
    }
  }
  function dobierzPoziom() {
    if (tryb === "poziom") return;
    if (obcy()) { dobrane.textContent = "Ten wybór działa tylko dla formatu SZW."; return; }
    if (!prognoza) { dobrane.textContent = "Czekam na prognozę…"; return; }
    const w = dobierz(prognoza.poziomy, tryb, granicaTeraz());
    zaznaczOdpadajace();
    if (!w) {
      const p = prognoza.poziomy;
      dobrane.textContent = tryb === "czas" ? `Za mało czasu. Najkrócej potrwa to ${czas(Math.min(...p.map((x) => x.czas_max)))}.` : `Nie zmieści się. Najmniejszy możliwy rozmiar to około ${bajty(Math.min(...p.map((x) => x.rozmiar_min)))}. Możesz podzielić archiwum na części w zakładce Cel.`;
      return;
    }
    wybierzPoziom(w.poziom);
    dobrane.textContent = `Wybrany poziom ${w.poziom}.` + (w.pewne ? "" : tryb === "czas" ? " Może zabraknąć czasu." : " Może się nie zmieścić, to górna granica prognozy.");
  }

  let zwlokaP = 0, dyskPrognozy = "";
  /** Silnik mierzy dysk docelowy, więc prognoza zależy od litery dysku albo udziału sieciowego. */
  const dyskCelu = () => folder.we.value.trim().match(/^([a-z]:\\|\\\\[^\\]+\\[^\\]+\\)/i)?.[0].toLowerCase() || "";
  function odswiezPrognoze(od = 0) {
    clearTimeout(zwlokaP);
    zwlokaP = setTimeout(pobierzPrognoze, od);
  }
  async function pobierzPrognoze() {
    if (idPrognozy) Silnik.anuluj(idPrognozy);
    idPrognozy = null;
    pokazPostep(null);
    if (obcy()) { prognoza = null; rysujTabele(); podsumuj(); return; }
    notaPrognozy.textContent = "Liczę prognozę na próbkach plików…";
    pokazPostep({ etap: "", zrobione: 0, wszystko: 0 });
    dyskPrognozy = dyskCelu();
    const p = Silnik.zapytaj({ cmd: "prognoza", wejscie, cel: dyskPrognozy && sciezkaCelu(), naprawa: u.naprawa, szyfr: u.szyfr, wnetrze: u.wnetrze && !szyfrowanie, turbo: u.turbo, test_po: zTestem(), slownik_mb: u.slownik_mb,
      kdf: u.zamykanie === "haslo" || u.zamykanie === "oba" ? u.kdf : "", sila: u.sila });
    idPrognozy = p.id;
    const turbo = u.turbo;
    podsumuj();
    try {
      const w = await p;
      if (idPrognozy !== p.id) return;
      idPrognozy = null;
      pokazPostep(null);
      prognoza = Array.isArray(w.poziomy) ? { ...w, turbo } : null;
      notaPrognozy.textContent = prognoza ? `${plikow(w.plikow)}, ${bajty(w.bajty)}. Czasy to przedziały dla wolnego komputera; gdy używasz go do czegoś innego, praca potrwa dłużej.` : "Silnik nie podał prognozy.";
      rysujTabele();
      dobierzPoziom();
      podsumuj();
    } catch (e) {
      if (idPrognozy !== p.id) return;
      idPrognozy = null;
      pokazPostep(null);
      prognoza = null;
      if (!e.anulowane) notaPrognozy.textContent = "Nie udało się policzyć prognozy: " + e.tekst;
      rysujTabele();
      podsumuj();
    }
  }

  // ---------- szyfrowanie ----------
  const grupaSzyfru = noweIdPola();
  const kafle = el("div", { class: "trzy", role: "radiogroup", "aria-label": "Szyfrowanie" }, PROSTE.filter(([v]) => v || !szyfrowanie).map(([v, t, o]) =>
    el("label", { class: "kafel" }, el("input", { type: "radio", name: grupaSzyfru, value: v, onchange: () => { ustawSzyfr(v); } }), el("b", {}, t), el("small", {}, o))));
  const warstwy = el("div", { class: "zakladka" });
  const haslo = poleHasla({ "aria-describedby": "sila-hasla" }), haslo2 = poleHasla();
  const sila = el("div", { class: "sila", id: "sila-hasla", "data-ocena": 0, "aria-live": "polite" }, el("i", {}), el("i", {}), el("i", {}), el("i", {}), el("span", {}));
  haslo.we.addEventListener("input", () => { const o = ocenHaslo(haslo.we.value); sila.dataset.ocena = o.ocena; sila.lastChild.textContent = o.opis; });
  const plikKlucz = poleSciezki({ rodzaj: "plik", tytul: "Wskaż plik-klucz" });
  const klucz = poleSciezki({ rodzaj: "plik", tytul: "Wskaż klucz", filtry: FILTR_KLUCZE });
  const hasloKlucza = poleHasla();
  const poleHaslaKlucza = pole("Hasło klucza prywatnego", hasloKlucza.el, "Tylko jeśli ten klucz jest chroniony hasłem.");
  klucz.we.addEventListener("input", () => (poleHaslaKlucza.hidden = !/\.szwklucz$/i.test(klucz.we.value.trim())));
  poleHaslaKlucza.hidden = true;
  const czescHaslo = el("div", { class: "zakladka" }, el("div", { class: "rzad" }, pole("Hasło", haslo.el), pole("Powtórz hasło", haslo2.el)), sila);
  const czescPlik = pole("Plik-klucz (dodatkowo)", plikKlucz.el, "Dowolny plik wymagany razem z hasłem. Bez niego archiwum się nie otworzy.");
  const czescKlucz = el("div", { class: "zakladka" }, pole("Klucz", klucz.el, "Klucz prywatny (.szwklucz) otworzy archiwum bez hasła. Do samego zamknięcia wystarczy publiczny (.szwpub), także cudzy: wtedy otworzy je tylko właściciel klucza."), poleHaslaKlucza,
    el("div", {}, przycisk("Utwórz nowy zestaw kluczy…", () => nowaPara((p) => { klucz.we.value = p; klucz.we.dispatchEvent(new Event("input")); }), "maly")));
  if (plan) { plikKlucz.we.value = u.plik_klucz || ""; klucz.we.value = u.klucze?.[0] || ""; klucz.we.dispatchEvent(new Event("input")); }
  const zamykanie = segmenty("Czym zamknąć", [["haslo", "Hasłem"], ["klucz", "Kluczem"], ["oba", "Hasłem i kluczem"], ["bez", "Bez hasła"]], u.zamykanie, (v) => { u.zamykanie = v; pokazZamykanie(); odswiezPrognoze(300); });
  // bez hasła: klucz tego komputera albo zamek otwarty dla każdego
  const grupaBez = noweIdPola(), kluczTu = stanKlucza();
  const czescBez = el("div", { class: "zakladka" }, el("div", { role: "radiogroup", "aria-label": "Kto otworzy archiwum bez hasła" }, [
    ["komputer", "Tylko ten komputer", "Archiwum otworzy się samo na tym koncie Windows. Gdzie indziej potrzebna będzie kopia klucza."],
    ["otwarte", "Każdy, kto ma SzyfroWizera", "Wygodne, ale to nie jest ochrona: klucz leży w samym archiwum."],
  ].map(([v, t, o]) => el("label", { class: "wybor" }, el("input", { type: "radio", name: grupaBez, value: v, checked: u.bez === v, onchange: () => { u.bez = v; pokazZamykanie(); } }), el("span", {}, t, el("small", {}, o))))), kluczTu.el);
  const notaOba = el("p", { class: "pomoc" }, "Archiwum otworzy hasło albo klucz, wystarczy jedno z nich.");
  const notaPlanu = el("p", { class: "pomoc" }, "Najbezpieczniej wybrać klucz publiczny (.szwpub): program nie przechowuje wtedy żadnego hasła. „Bez hasła, tylko ten komputer” też go nie wymaga. Hasło program zapisze zaszyfrowane przez Windows, odczyta je tylko to konto na tym komputerze.", plan?.ma_haslo && " Puste pole hasła oznacza: bez zmian.");
  notaPlanu.hidden = !plan;
  const zaawSzyfr = el("details", {}, el("summary", {}, "Zaawansowane"), el("div", { class: "zakladka" }, warstwy,
    el("div", { class: "siatka" },
      pole("Zamiana hasła na klucz", lista([["argon2id", "Argon2id (zalecane)"], ["scrypt", "scrypt"], ["pbkdf2", "PBKDF2-SHA-512"]], u.kdf, (v) => { u.kdf = v; odswiezPrognoze(300); })),
      pole("Siła tej zamiany", lista([[0, "Szybka"], [1, "Normalna"], [2, "Mocna, wolniejsze otwieranie"]], u.sila, (v) => { u.sila = +v; odswiezPrognoze(300); }))),
    zaznacz(u.ukryj_nazwy, "Ukryj nazwy plików", "Bez hasła nie widać nawet spisu.", (v) => (u.ukryj_nazwy = v)).el));
  const notaObcy = el("p", { class: "pomoc" });
  const ostrzezenie = el("p", { class: "nota" }, "Zapomnianego hasła ani zgubionego klucza nie da się odzyskać. Zapisz je w bezpiecznym miejscu.");
  const doZamkniecia = el("div", { class: "zakladka" }, zamykanie.el, notaPlanu, notaOba, czescHaslo, czescPlik, czescKlucz, czescBez, ostrzezenie, zaawSzyfr);
  const zSzyfr = el("div", { class: "zakladka" }, kafle, notaObcy, doZamkniecia);

  function pokazZamykanie() {
    const o = obcy(), z = o ? "haslo" : u.zamykanie;
    zamykanie.el.hidden = zaawSzyfr.hidden = czescPlik.hidden = o;
    if (!o) czescPlik.hidden = z === "klucz" || z === "bez";
    notaOba.hidden = z !== "oba";
    czescHaslo.hidden = z === "klucz" || z === "bez";
    czescKlucz.hidden = z === "haslo" || z === "bez";
    czescBez.hidden = z !== "bez";
    const otwarte = z === "bez" && u.bez === "otwarte";
    kluczTu.el.hidden = otwarte;
    if (z === "bez" && !otwarte) kluczTu.wczytaj();
    ostrzezenie.textContent = otwarte ? "Nie używaj tego do poufnych plików. Archiwum otworzy każdy, komu je dasz albo kto je znajdzie."
      : z === "bez" ? "Bez kopii klucza awaria dysku lub ponowna instalacja Windows zamknie te archiwa na zawsze."
      : "Zapomnianego hasła ani zgubionego klucza nie da się odzyskać. Zapisz je w bezpiecznym miejscu.";
  }
  function ustawSzyfr(v, bezPrognozy) {
    u.szyfr = v;
    doZamkniecia.hidden = !v;
    kafle.querySelectorAll("input").forEach((i) => (i.checked = i.value === v || (obcy() && !!v && i.value === "xchacha20")));
    rysujWarstwy();
    pokazZamykanie();
    podsumuj();
    if (!bezPrognozy) odswiezPrognoze(300);
  }
  function rysujWarstwy() {
    const w = (GOTOWE[u.szyfr] || (u.szyfr ? u.szyfr.split("+") : [])).map((x) => { const m = x.match(/^(.*?)(?:-(\d+))?$/); return { s: m[1], b: +m[2] || SZYFRY.find((y) => y[0] === m[1])?.[2][0] || 256 }; });
    const zapisz = () => ustawSzyfr(w.map((x) => (SZYFRY.find((y) => y[0] === x.s)[2].length > 1 ? `${x.s}-${x.b}` : x.s)).join("+"));
    warstwy.replaceChildren(el("p", { class: "etykieta" }, w.length > 1 ? "Kaskada: szyfry w kolejności użycia" : "Szyfr"), ...w.map((x, i) => {
      const def = SZYFRY.find((y) => y[0] === x.s);
      const s = lista(SZYFRY.map(([v, t]) => [v, t]), x.s, (v) => { x.s = v; x.b = SZYFRY.find((y) => y[0] === v)[2][0]; zapisz(); });
      const b = lista(def[2].map((n) => [n, n + " bitów"]), x.b, (v) => { x.b = +v; zapisz(); });
      s.setAttribute("aria-label", `Szyfr, warstwa ${i + 1}`);
      b.setAttribute("aria-label", `Długość klucza, warstwa ${i + 1}`);
      b.disabled = def[2].length < 2;
      return el("div", { class: "rzad" }, s, b, w.length > 1 && przycisk("Usuń", () => { w.splice(i, 1); zapisz(); }, "maly"));
    }), ...(w.some((x) => x.s === "twofish") ? [el("p", { class: "nota" }, "Twofish jest wielokrotnie wolniejszy od pozostałych szyfrów. Przy dużych zbiorach to on wyznacza czas pakowania i rozpakowania.")] : []), ...(w.length >= 3 ? [] : [el("div", {}, przycisk("Dodaj warstwę", () => { w.push({ s: w.some((x) => x.s === "serpent") ? "twofish" : "serpent", b: 256 }); zapisz(); }, "maly"))]));
  }

  // ---------- ochrona ----------
  const grupaN = noweIdPola();
  const naprawaEl = el("fieldset", { class: "grupa" }, el("legend", {}, "Dane naprawcze"), [[0, "Bez danych naprawczych", "Uszkodzenie zostanie wykryte, ale nie da się go naprawić."], [3, "3% (zalecane)", "Naprawi drobne uszkodzenia dysku lub pendrive’a."], [10, "10%", "Dla ważnych kopii na starszych nośnikach."], [25, "25%", "Dla archiwum na lata. Plik będzie większy o ćwierć."]]
    .map(([v, t, o]) => opcja(grupaN, v, u.naprawa === v, t, o, () => { u.naprawa = v; odswiezPrognoze(200); })));
  const testPoW = zaznacz(u.test_po, "Po zakończeniu sprawdź, czy archiwum da się odczytać", "Trwa dłużej, ale daje pewność przed usunięciem oryginałów.", (v) => { u.test_po = v; odswiezPrognoze(200); }), testPo = testPoW.el;
  const notaOchrona = el("p", { class: "nota" }, "Dane naprawcze i szyfrowanie nazw ma tylko format SZW.");
  const zOchrona = el("div", { class: "zakladka" }, notaOchrona, naprawaEl, testPo, el("p", { class: "pomoc" }, "Dane naprawcze nie chronią przed utratą całego dysku. Druga kopia w innym miejscu nadal jest potrzebna."));

  // ---------- cel ----------
  const nazwa = el("input", { type: "text", spellcheck: false, autocomplete: "off", oninput: () => { nazwaRuszona = true; podsumuj(); } });
  const folder = poleSciezki({ rodzaj: "folder", tytul: "Folder na archiwum" });
  folder.we.addEventListener("input", () => { podsumuj(); if (dyskCelu() && dyskCelu() !== dyskPrognozy) odswiezPrognoze(600); });
  const formatEl = lista(FORMATY.map(([v, t]) => [v, t]), u.format, (v) => { u.format = v; zmianaFormatu(); });
  const CZESCI = [[0, "Bez podziału"], [100, "100 MB"], [700, "700 MB (płyta CD)"], [2000, "2000 MB"], [4000, "4000 MB (pendrive FAT32)"], [-1, "Inny rozmiar"]];
  const inny = el("input", { type: "number", min: 1, step: 1, "aria-label": "Rozmiar części w MB", placeholder: "MB", oninput: () => (u.czesci_mb = Math.max(0, Math.floor(+inny.value || 0))) });
  const czesciEl = lista(CZESCI, CZESCI.some((c) => c[0] === u.czesci_mb) ? u.czesci_mb : -1, (v) => { inny.hidden = v !== "-1"; u.czesci_mb = v === "-1" ? +inny.value || 0 : +v; });
  inny.hidden = czesciEl.value !== "-1";
  if (!inny.hidden) inny.value = u.czesci_mb;
  // za każdym razem od nowa zaznaczone: wybór nie trafia do profilu ani do zapamiętanych ustawień
  const OPIS_USUWANIA = "Program jeszcze o to zapyta. Trafią do Kosza, ale dopiero gdy archiwum przejdzie test odczytu. Przy błędzie, pominiętym pliku, zmianie w trakcie lub anulowaniu zostają na miejscu. Gdy nie mieszczą się w Koszu, Windows zapyta, czy usunąć je na zawsze.";
  let chceUsunac = !plan, bezKosza = new Set();
  const usunW = zaznacz(chceUsunac, "Usuń pliki źródłowe po archiwizacji", OPIS_USUWANIA, (v) => { chceUsunac = v; odswiezUsuwanie(); }), usunEl = usunW.el;
  /** Silnik i tak odmówi w tych przypadkach, więc nie ma o co pytać. */
  const przeszkoda = () => (wejscie.some((w) => /^[a-z]:\\*$/i.test(w)) ? "Całego dysku nie można przenieść do Kosza, więc pliki zostaną na miejscu."
    : wejscie.some((w) => !/^[a-z]:/i.test(w) || bezKosza.has(w[0].toLowerCase())) ? "Dysk z tymi plikami nie ma Kosza (pendrive albo sieć), więc zostaną na miejscu." : "");
  const usuwa = () => chceUsunac && !przeszkoda();
  const zTestem = () => u.test_po || usuwa();
  function odswiezUsuwanie() {
    const p = przeszkoda(), bylo = testPoW.p.checked;
    usunW.p.disabled = !!p;
    usunW.p.checked = usuwa();
    usunEl.querySelector("small").textContent = p || OPIS_USUWANIA;
    testPoW.p.checked = zTestem();
    testPoW.p.disabled = usuwa();
    if (testPoW.p.checked !== bylo) odswiezPrognoze(200);
  }
  // jedno ustawienie dla wszystkich zadań, więc poza profilami; automatyczna archiwizacja ma własne
  const tmpStary = tmp ?? (plan ? { wlaczony: !!u.tmp_folder, folder: u.tmp_folder || "" } : przypomnij("tmp", { wlaczony: false, folder: "" }));
  delete u.tmp_folder; // do profilu ani do zwykłego pakowania nie może przejść z harmonogramu
  const OPIS_TMP = "W trakcie pakowania wolny dysk tylko czyta, a gotowe archiwum program kopiuje na miejsce i tam je sprawdza. Może pomóc, gdy pliki i archiwum leżą na tym samym dysku talerzowym, ale zysk zależy od dysków. Wskaż folder na dysku SSD z miejscem na całe archiwum.";
  const tmpFolder = poleSciezki({ rodzaj: "folder", tytul: "Folder na plik tymczasowy" }, { value: tmpStary.folder, "aria-label": "Folder na plik tymczasowy" });
  const tmpUwaga = el("p", { class: "pomoc", role: "status" });
  const tmpW = zaznacz(tmpStary.wlaczony, "Twórz archiwum na innym dysku i przenieś gotowe", OPIS_TMP, () => odswiezTmp());
  const dyskZ = (s) => s.trim().match(/^([a-z]:|\\\\[^\\]+\\[^\\]+)/i)?.[0].toLowerCase() || "";
  function odswiezTmp() {
    tmpFolder.el.hidden = !tmpW.p.checked;
    const f = tmpFolder.we.value;
    tmpUwaga.textContent = tmpW.p.checked && dyskZ(f) && dyskZ(f) === dyskZ(folder.we.value) ? "Ten folder jest na tym samym dysku co archiwum, więc niczego to nie przyspieszy. Archiwum powstanie od razu na miejscu." : "";
    tmpUwaga.hidden = !tmpUwaga.textContent;
  }
  tmpFolder.we.addEventListener("input", odswiezTmp);
  folder.we.addEventListener("input", odswiezTmp);
  odswiezTmp();
  const tmpEl = el("div", { class: "zakladka" }, tmpW.el, tmpFolder.el, tmpUwaga);
  const pelna = el("p", { class: "pomoc sciezka-tekst" });
  const plikiEl = el("ul", { class: "lista-plikow", "aria-label": "Pliki do spakowania" });
  const poleFormatu = pole("Format", formatEl);
  poleFormatu.hidden = szyfrowanie;
  const zCel = el("div", { class: "zakladka" }, pole("Nazwa archiwum", nazwa), pole("Folder", folder.el), pelna, el("div", { class: "siatka" }, poleFormatu, el("div", { class: "pole" }, pole("Podział na części", czesciEl), inny)), tmpEl, usunEl,
    el("div", {}, el("p", { class: "etykieta" }, "Zawartość"), plikiEl));

  if (plan) { testPo.hidden = usunEl.hidden = true; czesciEl.parentElement.parentElement.hidden = true; }
  const sciezkaCelu = () => polacz(folder.we.value.trim(), nazwa.value.trim() + roz(u.format));
  function rysujPliki() {
    plikiEl.replaceChildren(...wejscie.slice(0, 300).map((p) => el("li", {}, ikona("plik"), el("span", { title: p }, nazwaPliku(p)), wejscie.length > 1 && el("button", { type: "button", "aria-label": "Usuń z listy: " + nazwaPliku(p), title: "Usuń z listy", onclick: () => { wejscie = wejscie.filter((x) => x !== p); rysujPliki(); odswiezPrognoze(300); } }, ikona("zamknij")))),
      ...(wejscie.length > 300 ? [el("li", {}, `i ${pozycji(wejscie.length - 300)} więcej`)] : []));
    odswiezUsuwanie();
    d?.ustawTytul(`${slowo}: ${wejscie.length === 1 ? nazwaPliku(wejscie[0]) : pozycji(wejscie.length)}`);
  }
  async function proponujNazwe() {
    const f = folderPliku(wejscie[0]);
    const n = wejscie.length === 1 ? nazwaPliku(wejscie[0]).replace(/(?<=.)\.[^.]{1,5}$/, "") : nazwaPliku(f).replace(/[:\\]/g, "") || "Archiwum";
    folder.we.value = folder.we.value || f;
    odswiezTmp();
    if (plan) { // stała nazwa: następne archiwum ma zastąpić poprzednie
      if (!nazwaRuszona) nazwa.value = n;
      termin.nazwij(n);
      return podsumuj();
    }
    const w = await wywolaj("wolna_nazwa", { folder: folder.we.value, nazwa: n, rozszerzenie: roz(u.format) });
    if (!nazwaRuszona) nazwa.value = nazwaPliku(w).slice(0, -roz(u.format).length);
    podsumuj();
  }
  function zmianaFormatu() {
    const o = obcy();
    if (!zHaslem() && u.szyfr) ustawSzyfr("", true);
    kafle.hidden = !zHaslem();
    // ZIP i 7z mają jeden szyfr, więc wybór zawęża się do „hasło albo nie”
    kafle.querySelectorAll(".kafel").forEach((k) => (k.hidden = o && !["", "xchacha20"].includes(k.firstChild.value)));
    const zal = kafle.querySelector('[value="xchacha20"]').parentElement;
    zal.children[1].textContent = o ? "Hasło" : PROSTE[1][1];
    zal.children[2].textContent = o ? "AES-256, otworzy je każdy program do tego formatu." : PROSTE[1][2];
    notaObcy.textContent = !zHaslem() ? "Format TAR nie ma szyfrowania. Wybierz SZW, ZIP albo 7z w zakładce Cel." : "";
    if (o && u.szyfr) u.szyfr = "xchacha20";
    naprawaEl.disabled = o;
    notaOchrona.hidden = !o;
    zaawKompresja.hidden = o;
    czesciEl.disabled = o;
    ustawSzyfr(u.szyfr, true);
    ustawPoziom(u.poziom);
    if (!nazwaRuszona) proponujNazwe();
    pobierzPrognoze();
  }

  // ---------- podsumowanie i start ----------
  const podsum = el("div", { class: "lewo podsumowanie", role: "status" });
  const blad = el("p", { class: "blad-pola", role: "alert" });
  function podsumuj() {
    pelna.textContent = nazwa.value.trim() ? "Powstanie: " + sciezkaCelu() : "";
    const p = prognoza?.poziomy?.find((x) => x.poziom === u.poziom);
    if (p) podsum.replaceChildren(el("div", {}, el("b", {}, bajtyOdDo(p.rozmiar_min, p.rozmiar_max)), el("span", {}, " z " + bajty(prognoza.bajty))), el("div", {}, el("b", {}, czasOdDo(p.czas_min, p.czas_max)), el("span", {}, ", odczyt " + czasOdDo(p.odczyt_min, p.odczyt_max))));
    else podsum.replaceChildren(el("span", {}, obcy() ? "Bez prognozy dla tego formatu" : idPrognozy ? "Liczę prognozę…" : "Bez prognozy"));
  }
  function zle(z, tekst, p) {
    blad.textContent = tekst;
    zak.pokaz(z);
    if (p) { p.setAttribute("aria-invalid", "true"); p.focus(); p.addEventListener("input", () => { p.removeAttribute("aria-invalid"); blad.textContent = ""; }, { once: true }); }
  }
  let startuje = false;
  /** Drugie kliknięcie w trakcie sprawdzania zleciłoby to samo archiwum dwa razy. */
  async function wykonaj() {
    if (startuje) return;
    startuje = true;
    try { await sprawdzIZlec(); } catch (e) { blad.textContent = e?.tekst || String(e); } finally { startuje = false; }
  }
  async function sprawdzIZlec() {
    blad.textContent = "";
    const o = obcy(), sposob = o ? "haslo" : u.zamykanie;
    const zostaje = plan?.ma_haslo && plan.ustawienia?.szyfr && plan.ustawienia.zamykanie === u.zamykanie;
    const zam = { haslo: "", plik_klucz: "", klucze: [], haslo_klucza: "", bez_hasla: "" };
    if (u.szyfr) {
      if (sposob === "bez") zam.bez_hasla = u.bez;
      if (sposob === "haslo" || sposob === "oba") {
        zam.plik_klucz = o ? "" : plikKlucz.we.value.trim();
        if (!haslo.we.value && !zam.plik_klucz && !zostaje) return zle("szyfr", "Wpisz hasło.", haslo.we);
        if (haslo.we.value !== haslo2.we.value) return zle("szyfr", "Hasła się różnią. Wpisz to samo hasło dwa razy.", haslo2.we);
        zam.haslo = haslo.we.value;
      }
      if (sposob === "klucz" || sposob === "oba") {
        const k = klucz.we.value.trim();
        if (!/\.szw(klucz|pub)$/i.test(k)) return zle("szyfr", "Wskaż plik klucza .szwklucz lub .szwpub.", klucz.we);
        zam.klucze = [k];
        zam.haslo_klucza = /\.szwklucz$/i.test(k) ? hasloKlucza.we.value : "";
      }
    }
    const bn = bladNazwy(nazwa.value.trim());
    if (bn) return zle("cel", bn, nazwa);
    if (!/^([a-z]:\\|\\\\)/i.test(folder.we.value.trim())) return zle("cel", "Wskaż folder pełną ścieżką.", folder.we);
    const tmp_folder = tmpW.p.checked ? tmpFolder.we.value.trim() : "";
    if (tmpW.p.checked && !/^([a-z]:\\|\\\\)/i.test(tmp_folder)) return zle("cel", "Wskaż pełną ścieżką folder na plik tymczasowy.", tmpFolder.we);
    const c = sciezkaCelu();
    // plik powstaje dopiero na końcu, więc pytanie o zastąpienie nie wykryje zadania w toku
    if (plan) return zapiszPlan(c, { ...zam, tmp_folder }, zostaje && !zam.haslo && !zam.haslo_klucza);
    const wToku = () => niedokonczone().some((z) => ["spakuj", "zaszyfruj", "napraw"].includes(z.rodzaj) && z.cmd.cel?.toLowerCase() === c.toLowerCase());
    const zajete = () => zle("cel", "Inne zadanie tworzy już to archiwum albo stoi przerwane. Wybierz inną nazwę lub najpierw dokończ albo anuluj tamto.", nazwa);
    if (wToku()) return zajete();
    const [jest, czesc, ...zrodla] = await wywolaj("informacje", { sciezki: [c, c + ".001", ...wejscie.slice(0, 2000)] });
    const brak = zrodla.find((z) => !z.istnieje);
    if (brak) return zle("cel", "Nie ma już pliku: " + brak.sciezka);
    if (wejscie.some((w) => w.toLowerCase() === c.toLowerCase())) return zle("cel", "Archiwum nie może nadpisać pliku, który pakujesz.", nazwa);
    if (!o && u.czesci_mb > 0 && czesc.istnieje) return zle("cel", "Istnieją już części archiwum o tej nazwie. Usuń je albo wybierz inną nazwę.", nazwa);
    if (usuwa()) {
      const wZrodle = (p) => wejscie.some((w) => (p.toLowerCase() + "\\").startsWith(w.toLowerCase().replace(/\\+$/, "") + "\\"));
      if (wZrodle(c)) return zle("cel", "Archiwum powstałoby w folderze, który ma zostać usunięty. Wybierz inny folder albo odznacz usuwanie plików źródłowych.", folder.we);
      if ([...zam.klucze, zam.plik_klucz].some((k) => k && wZrodle(k))) return zle("cel", "Wśród usuwanych plików jest klucz do tego archiwum. Przenieś go w inne miejsce albo odznacz usuwanie plików źródłowych.");
    }
    if (jest.istnieje) {
      if (jest.folder) return zle("cel", "Istnieje już folder o tej nazwie.", nazwa);
      if (!(await zapytajO("Zastąpić istniejący plik?", ["Ten plik już istnieje i zostanie zastąpiony:", el("p", { class: "sciezka-tekst" }, c)], [["Anuluj", false], ["Zastąp", true, "glowny"]]))) return;
    }
    const usun = usuwa() && (await pytanieOUsuniecie());
    if (usun === null) return;
    const uk = { ...u, test_po: zTestem() };
    delete uk.zamykanie;
    delete uk.bez;
    if (!u.szyfr) uk.ukryj_nazwy = false;
    if (o) uk.naprawa = 0;
    pamietaj("tmp", { wlaczony: tmpW.p.checked, folder: tmpFolder.we.value.trim() });
    if (!szyfrowanie) pamietaj("pakowanie", { ...u, szyfr: "" });
    zlec({ rodzaj, nazwa: nazwaPliku(c), uklad: { typ: rodzaj, wejscie, u: { ...u }, cel: c }, cmd: { cmd: rodzaj, wejscie, cel: c, ...uk, ...zam, ...(tmp_folder && { tmp_folder }), ...(usun && { po_sukcesie: "kosz" }) } });
    d.zamknij();
  }

  /** true: do Kosza, false: zostają, null: powrót do ustawień. */
  const pytanieOUsuniecie = () => zapytajO("Usunąć pliki po spakowaniu?", [
    "Gdy archiwum powstanie i przejdzie test odczytu, program przeniesie do Kosza:",
    el("p", { class: "sciezka-tekst" }, el("b", {}, wejscie.length === 1 ? wejscie[0] : `${pozycji(wejscie.length)} z folderu ${folderPliku(wejscie[0])}`)),
    ...(u.szyfr && !(u.zamykanie === "bez" && u.bez === "otwarte" && !obcy()) ? [el("p", { class: "nota" }, "Archiwum jest szyfrowane. Bez hasła lub klucza nie odzyskasz z niego tych plików.")] : []),
  ], [["Wróć", null], ["Zostaw pliki", false], ["Usuń po spakowaniu", true, "glowny"]]);

  async function zapiszPlan(c, zam, zachowaj) {
    const t = termin.czytaj();
    if (t.blad) return zle("termin", t.blad, t.pole);
    const pliki = [...wejscie, ...zam.klucze, ...(zam.plik_klucz ? [zam.plik_klucz] : [])];
    const [jest, ...i] = await wywolaj("informacje", { sciezki: [c, ...pliki] });
    const brak = i.find((x) => !x.istnieje);
    if (brak) return zle("cel", "Nie ma pliku: " + brak.sciezka);
    const mojeStare = plan.id && polacz(plan.cel, plan.plik).toLowerCase() === c.toLowerCase();
    if (jest.istnieje && !t.zostaw && !mojeStare && !(await zapytajO("Zastąpić istniejący plik?", ["Ten plik już istnieje. Pierwsza automatyczna archiwizacja go zastąpi:", el("p", { class: "sciezka-tekst" }, c)], [["Anuluj", false], ["Zastąp", true, "glowny"]]))) return;
    const { haslo: h, haslo_klucza, ...bezTajnych } = zam;
    const ustawienia = { ...u, ...bezTajnych, czesci_mb: 0, test_po: true, ukryj_nazwy: !!u.szyfr && u.ukryj_nazwy, naprawa: obcy() ? 0 : u.naprawa };
    const wpis = { id: plan.id || "", nazwa: t.nazwa, wejscie, cel: folder.we.value.trim(), plik: nazwa.value.trim() + roz(u.format), ustawienia, kiedy: t.kiedy, zostaw: t.zostaw, wlaczone: plan.wlaczone !== false };
    await Silnik.zapytaj({ cmd: "harmonogram_zapisz", wpis, haslo: h, haslo_klucza, zachowaj_haslo: !!zachowaj });
    dymek("Zapisano zadanie: " + t.nazwa);
    d.zamknij();
  }

  // ---------- profile: tylko ustawienia, nigdy hasła ani ścieżki kluczy ----------
  const profile = () => przypomnij("profile", {});
  const wybor = el("select", { "aria-label": "Profil ustawień", onchange: () => { const p = profile()[wybor.value]; usunP.hidden = !p; if (p) zastosuj({ ...DOMYSLNE, ...p }); } });
  const usunP = el("button", { class: "lacze", type: "button", onclick: () => { const p = profile(); delete p[wybor.value]; pamietaj("profile", p); rysujProfile(""); } }, "Usuń");
  function rysujProfile(w) { wybor.replaceChildren(el("option", { value: "" }, "Bez profilu"), ...Object.keys(profile()).sort().map((n) => el("option", { value: n }, n))); wybor.value = w; usunP.hidden = !w; }
  const profileEl = el("div", { class: "profile" }, wybor, usunP, przycisk("Zapisz profil", async () => {
    const n = el("input", { type: "text", maxLength: 40, value: wybor.value });
    const t = await zapytajO("Zapisz ustawienia jako profil", [pole("Nazwa profilu", n, "Hasła i klucze nie są zapisywane.")], [["Anuluj", false], ["Zapisz", true, "glowny"]]);
    const kl = n.value.trim();
    if (!t || !kl) return;
    pamietaj("profile", { ...profile(), [kl]: { ...u, klucze: [], plik_klucz: "" } });
    rysujProfile(kl);
  }, "maly"));
  function zastosuj(p) {
    // okno jest budowane od nowa z tymi samymi plikami i celem
    const c = nazwaRuszona && nazwa.value ? { folder: folder.we.value, nazwa: nazwa.value } : null;
    const n = wybor.value;
    // zmiana profilu nie może po drodze otworzyć listy harmonogramu
    const powrot = poPlanie;
    poPlanie = null;
    d.zamknij();
    oknoPakowania(wejscie, { rodzaj, ustawienia: p, cel: c, plan: plan && { ...plan, ...termin.szkic() }, poPlanie: powrot, tmp: { wlaczony: tmpW.p.checked, folder: tmpFolder.we.value } }).then((nowe) => nowe.profil(n));
  }

  const zak = zakladki([...(plan ? [["termin", "Termin", termin.el]] : []), ...(szyfrowanie ? [] : [["kompresja", "Kompresja", zKompresja]]), ["szyfr", "Szyfrowanie", zSzyfr], ["ochrona", "Ochrona", zOchrona], ["cel", "Cel", zCel]]);
  let d = null;
  d = okienko({
    tytul: plan ? "Zadanie" : slowo, dodatek: profileEl,
    zawartosc: [zak.pasek, el("div", { class: "d-tresc stala" }, termin && termin.el, zKompresja, zSzyfr, zOchrona, zCel)],
    dol: el("div", { class: "d-dol" }, el("div", { class: "lewo" }, podsum, blad), przycisk("Anuluj", () => d.zamknij()), przycisk(slowo, wykonaj, "glowny")),
    przyZamknieciu: () => { otwarteOkno = null; clearTimeout(zwlokaP); if (idPrognozy) Silnik.anuluj(idPrognozy); idPrognozy = null; poPlanie?.(); },
  });
  if (szyfrowanie) zKompresja.hidden = true;
  d.okno.addEventListener("keydown", (e) => { if (e.key === "Enter" && e.target.matches("input:not([type=radio],[type=checkbox])")) { e.preventDefault(); wykonaj(); } });
  // po pytaniu o usunięcie lista nie może już urosnąć
  otwarteOkno = (nowe) => { if (startuje) return dymek("Dokończ najpierw otwarte okienko."); wejscie = [...new Set([...wejscie, ...nowe])]; rysujPliki(); odswiezPrognoze(300); dymek("Dodano do listy: " + pozycji(nowe.length)); };
  if (cel) { folder.we.value = cel.folder; nazwa.value = cel.nazwa; odswiezTmp(); }
  rysujProfile("");
  rysujPliki();
  if (!plan) wywolaj("dyski").then((w) => { bezKosza = new Set(w.filter((x) => x.rodzaj !== "staly").map((x) => x.sciezka[0].toLowerCase())); odswiezUsuwanie(); }).catch(() => {});
  await proponujNazwe();
  zmianaFormatu();
  if (plan) termin.pierwsze.focus();
  else if (!szyfrowanie) suwak.focus(); else haslo.we.focus();
  return { profil: rysujProfile };
}
