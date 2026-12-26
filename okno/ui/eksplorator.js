// Widok jak Eksplorator: foldery, dyski i wnętrze archiwów na jednej liście.
// Na ekranie istnieje tylko kilkadziesiąt wierszy, niezależnie od liczby plików.
import { $, el, ikona, bajty, data, pozycji, plikow, nazwaPliku, folderPliku, polacz, toArchiwum, toSzw, przycisk, dymek, przypomnij, pamietaj } from "./pomoc.js";
import { wywolaj, Silnik } from "./most.js";
import { zapytajOHaslo, otwarte } from "./okienka.js";

const WYS = 30, NAGL = 32, ZAPAS = 8;
const por = new Intl.Collator("pl", { numeric: true, sensitivity: "base" });
const KOMPUTER = { typ: "komputer", sciezka: "" };

let miejsce = KOMPUTER;
let wszystkie = [], widoczne = [];
let zaznaczone = new Set();
let kursor = -1, kotwica = -1;
let sort = przypomnij("sort", { pole: "n", malejaco: false });
let historia = [], przyszlosc = [];
let archiwum = null; // {plik, format, drzewo: Map, wpisy, dostep, info}
let wyniki = null; // wyniki szukania w podfolderach
let wczytywanie = 0;
let naZmiane = () => {};
let menuKontekstowe = () => [];
let naPrzeciaganie = async () => {};

const lista = $("lista"), tresc = $("tresc"), pusto = $("pusto"), poleSzukaj = $("szukaj");

// ---------- stan dla reszty programu ----------

export const zaznaczenie = () => [...zaznaczone].sort((a, b) => a.poz - b.poz);
export const gdzie = () => miejsce;
export const otwarteArchiwum = () => archiwum;
/** Pełne ścieżki zaznaczonych plików z dysku (pusto wewnątrz archiwum). */
export const sciezkiZaznaczone = () => (miejsce.typ === "dysk" ? zaznaczenie().map((w) => polacz(miejsce.sciezka, w.n)) : miejsce.typ === "komputer" ? zaznaczenie().map((w) => w.n) : []);
/** Nazwy w archiwum dla zaznaczonych pozycji, foldery razem z całą zawartością. */
export function wybraneWArchiwum() {
  const w = [];
  const zbierz = (p) => {
    if (p.org) w.push(p.org);
    if (p.f) for (const d of archiwum.drzewo.get(p.pelna)?.values() || []) zbierz(d);
  };
  zaznaczenie().forEach(zbierz);
  return w;
}

// ---------- wczytywanie ----------

const TYPY = { komputer: "Dysk", folder: "Folder" };
function typ(w) {
  if (w._t !== undefined) return w._t;
  if (w.dysk) return (w._t = TYPY.komputer);
  if (w.f) return (w._t = TYPY.folder);
  const i = w.n.lastIndexOf(".");
  const r = i > 0 ? w.n.slice(i + 1).toUpperCase() : "";
  return (w._t = toArchiwum(w.n) ? "Archiwum " + r : r && r.length < 9 ? "Plik " + r : "Plik");
}

export async function idz(cel, { bezHistorii = false, wybierz = null, przewin = 0 } = {}) {
  const nr = ++wczytywanie;
  if (cel.typ === "dysk") cel = { ...cel, sciezka: cel.sciezka.replace(/\//g, "\\") };
  try {
    let nowe;
    if (cel.typ === "komputer") {
      nowe = (await wywolaj("dyski")).map((d) => ({ n: d.sciezka, r: d.calosc, w: d.wolne, f: true, dysk: d }));
    } else if (cel.typ === "dysk") {
      nowe = await wywolaj("folder", { sciezka: cel.sciezka, tylkoFoldery: false });
    } else {
      if (archiwum?.plik !== cel.plik && !(await otworzArchiwum(cel.plik, nr))) return false;
      if (nr !== wczytywanie) return false;
      const m = archiwum.drzewo.get(cel.wewn);
      if (!m) throw "Nie ma takiego folderu w archiwum.";
      nowe = [...m.values()];
    }
    if (nr !== wczytywanie) return false;
    if (cel.typ !== "arch") archiwum = null; // razem z hasłem do otwartego archiwum
    if (!bezHistorii && !toSamo(cel, miejsce)) {
      historia.push(miejsce);
      if (historia.length > 100) historia.shift();
      przyszlosc = [];
    }
    if (!toSamo(cel, miejsce)) { poleSzukaj.value = ""; }
    miejsce = cel;
    wyniki = null;
    wszystkie = nowe;
    przelicz({ wybierz, przewin });
    rysujSciezke();
    zaznaczWDrzewie();
    return true;
  } catch (e) {
    if (nr === wczytywanie) dymek(tekstBledu(e));
    return false;
  }
}
const tekstBledu = (e) => (typeof e === "string" ? e : e?.tekst || String(e));
const toSamo = (a, b) => a.typ === b.typ && a.sciezka === b.sciezka && a.plik === b.plik && a.wewn === b.wewn;

async function otworzArchiwum(plik, nr) {
  let dostep = {}, blad = "";
  podpowiedz(el("span", {}, "Czytam spis archiwum ", el("b", {}, nazwaPliku(plik)), "…"));
  try {
    for (;;) {
      try {
        const w = await Silnik.zapytaj({ cmd: "lista", archiwum: plik, ...dostep });
        if (nr !== wczytywanie) return false;
        archiwum = { plik, format: nazwaPliku(plik).replace(/\.\d{3}$/, "").match(/(\.tar)?\.[^.]+$/)?.[0].slice(1) || String(w.format || ""), info: w.info || {}, dostep, ...zbudujDrzewo(w.wpisy || []) };
        return true;
      } catch (e) {
        if (!e.haslo) throw e;
        const p = await zapytajOHaslo(plik, { blad: dostep.haslo || dostep.klucz || /domyślnych/.test(e.tekst) ? e.tekst : "" });
        if (!p) return false;
        dostep = p.dostep;
      }
    }
  } finally {
    podpowiedz(null);
  }
}

/** Płaski spis -> Map(folder -> Map(nazwa -> wpis)). Brakujące foldery pośrednie są dopisywane. */
export function zbudujDrzewo(wpisy) {
  const drzewo = new Map([["", new Map()]]);
  const folder = (s) => {
    let m = drzewo.get(s);
    if (m) return m;
    m = new Map();
    drzewo.set(s, m);
    const i = s.lastIndexOf("/");
    const [r, n] = i < 0 ? ["", s] : [s.slice(0, i), s.slice(i + 1)];
    const rodzic = folder(r);
    if (!rodzic.get(n)?.f) rodzic.set(n, { n, f: true, r: 0, pelna: s, org: "" });
    return m;
  };
  let plikowRazem = 0, bajtowRazem = 0;
  for (const w of wpisy) {
    const pelna = String(w.n).replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");
    if (!pelna) continue;
    const i = pelna.lastIndexOf("/");
    const n = pelna.slice(i + 1);
    const rodzic = folder(i < 0 ? "" : pelna.slice(0, i));
    if (w.f) {
      folder(pelna);
      Object.assign(rodzic.get(n), { t: w.t, org: w.n });
    } else {
      plikowRazem++;
      bajtowRazem += w.r || 0;
      rodzic.set(n, { n, f: false, r: w.r, s: w.s, t: w.t, z: w.z, k: w.k, pelna, org: w.n });
    }
  }
  return { drzewo, plikowRazem, bajtowRazem };
}

// ---------- sortowanie, filtr, zaznaczenie ----------

// `k`: miejsce nazwy policzone w Ruście. Mają je wszystkie pliki; foldery w archiwum mogą istnieć tylko w ścieżkach, wtedy porównuję nazwy
const poNazwie = (a, b) => (a.k !== undefined && b.k !== undefined && a.f === b.f ? a.k - b.k : por.compare(a.n, b.n));
let kolejnoscTypow = new Map();

function porownaj(a, b) {
  if (a.f !== b.f) return a.f ? -1 : 1;
  const k = sort.malejaco ? -1 : 1;
  if (sort.pole === "typ") { const c = kolejnoscTypow.get(typ(a)) - kolejnoscTypow.get(typ(b)); if (c) return c * k; }
  else if (sort.pole !== "n") { const c = (a[sort.pole] || 0) - (b[sort.pole] || 0); if (c) return c * k; }
  return poNazwie(a, b) * (sort.pole === "n" ? k : 1);
}

function przelicz({ wybierz = null, przewin = null } = {}) {
  const fraza = poleSzukaj.value.trim().toLowerCase();
  let zrodlo = wyniki || wszystkie;
  if (fraza && !wyniki) {
    if (miejsce.typ === "arch") {
      // w archiwum spis jest już w pamięci, więc szukam od razu wszędzie poniżej
      zrodlo = [];
      const zbierz = (f) => { for (const w of archiwum.drzewo.get(f)?.values() || []) { if (w.n.toLowerCase().includes(fraza)) zrodlo.push(w); if (w.f) zbierz(w.pelna); } };
      zbierz(miejsce.wewn);
    } else zrodlo = wszystkie.filter((w) => (w.n + (w.dysk?.nazwa || "")).toLowerCase().includes(fraza));
  }
  widoczne = zrodlo === wszystkie ? wszystkie.slice() : zrodlo;
  if (sort.pole === "typ") kolejnoscTypow = new Map([...new Set(widoczne.map(typ))].sort(por.compare).map((t, i) => [t, i]));
  widoczne.sort(porownaj);
  const stare = wybierz ? new Set(wybierz) : null;
  zaznaczone = new Set();
  kursor = kotwica = -1;
  widoczne.forEach((w, i) => {
    w.poz = i;
    if (stare?.has(w.n)) { zaznaczone.add(w); if (kursor < 0) kursor = kotwica = i; }
  });
  tresc.style.height = widoczne.length * WYS + "px";
  lista.setAttribute("aria-rowcount", widoczne.length + 1);
  lista.className = "lista " + miejsce.typ;
  if (przewin !== null) lista.scrollTop = przewin;
  rysujNaglowki();
  pokazPusto(fraza);
  if (!wyniki) podpowiedzSzukania(fraza);
  rysuj(true);
  zmiana();
}

function pokazPusto(fraza) {
  pusto.hidden = widoczne.length > 0;
  if (widoczne.length) return;
  pusto.replaceChildren(el("p", {}, fraza ? "Nic nie pasuje do „" + poleSzukaj.value.trim() + "”." : miejsce.typ === "arch" ? "Ten folder w archiwum jest pusty." : "Ten folder jest pusty. Upuść tu pliki, żeby je spakować."));
}

function zmiana() {
  const ile = zaznaczone.size;
  let r = 0;
  for (const w of zaznaczone) if (!w.dysk) r += w.r || 0;
  const lewy = ile ? `Zaznaczono ${pozycji(ile)}${r ? ", " + bajty(r) : ""}` : pozycji(widoczne.length);
  const prawy = archiwum && miejsce.typ === "arch" ? `${archiwum.format.toUpperCase() || "Archiwum"}: ${plikow(archiwum.plikowRazem)}, ${bajty(archiwum.bajtowRazem)} po rozpakowaniu` : "";
  $("stan").replaceChildren(el("span", {}, lewy), el("span", {}, prawy));
  naZmiane();
}

function zaznacz(i, { dodaj = false, zakres = false } = {}) {
  if (i < 0 || i >= widoczne.length) return;
  const w = widoczne[i];
  if (zakres && kotwica >= 0) {
    if (!dodaj) zaznaczone.clear();
    for (let k = Math.min(i, kotwica); k <= Math.max(i, kotwica); k++) zaznaczone.add(widoczne[k]);
  } else if (dodaj) {
    if (!zaznaczone.delete(w)) zaznaczone.add(w);
    kotwica = i;
  } else {
    zaznaczone.clear();
    zaznaczone.add(w);
    kotwica = i;
  }
  kursor = i;
  pokazWiersz(i);
  rysuj(true);
  zmiana();
}
export function zaznaczWszystko() {
  zaznaczone = new Set(widoczne);
  rysuj(true);
  zmiana();
}
function pokazWiersz(i) {
  const y = i * WYS, h = lista.clientHeight - NAGL;
  if (y < lista.scrollTop) lista.scrollTop = y;
  else if (y + WYS > lista.scrollTop + h) lista.scrollTop = y + WYS - h;
}

// ---------- rysowanie ----------

const KOLUMNY = {
  dysk: [["n", "Nazwa"], ["r", "Rozmiar", "liczba"], ["t", "Zmieniono"], ["typ", "Typ", "waska"]],
  arch: [["n", "Nazwa"], ["r", "Rozmiar", "liczba"], ["s", "Spakowany", "liczba waska"], ["t", "Zmieniono"], ["typ", "Typ", "waska"]],
  komputer: [["n", "Nazwa"], ["r", "Pojemność", "liczba"], ["w", "Wolne", "liczba"], ["typ", "Rodzaj", "waska"]],
};
const RODZAJE = { wymienny: "Dysk wymienny", sieciowy: "Dysk sieciowy", optyczny: "Napęd optyczny", staly: "Dysk lokalny" };
const KOMORKA = {
  r: (w) => (w.f && !w.dysk ? "" : bajty(w.r)),
  s: (w) => (w.f || w.s === null || w.s === undefined ? "" : bajty(w.s)),
  w: (w) => bajty(w.w),
  t: (w) => data(w.t),
  typ: (w) => (w.dysk ? RODZAJE[w.dysk.rodzaj] || "Dysk" : typ(w)),
};

function rysujNaglowki() {
  $("naglowki").replaceChildren(...KOLUMNY[miejsce.typ].map(([pole, nazwa, klasa]) =>
    el("div", { role: "columnheader", class: klasa || "", "aria-sort": sort.pole === pole ? (sort.malejaco ? "descending" : "ascending") : "none" },
      el("button", { type: "button", tabindex: "-1", onclick: () => {
        sort = { pole, malejaco: sort.pole === pole ? !sort.malejaco : ["r", "s", "t"].includes(pole) };
        pamietaj("sort", sort);
        przelicz({ wybierz: zaznaczenie().map((w) => w.n) });
      } }, nazwa))));
}

const pula = []; // elementy wierszy używane na nowo
let rysowanyTyp = "";
let klatka = 0;
function rysuj(wymus = false) {
  if (rysowanyTyp !== miejsce.typ) {
    pula.splice(0).forEach((p) => p.el.remove());
    rysowanyTyp = miejsce.typ;
  }
  const od = Math.max(0, Math.floor(lista.scrollTop / WYS) - ZAPAS);
  const doo = Math.min(widoczne.length, Math.ceil((lista.scrollTop + lista.clientHeight) / WYS) + ZAPAS);
  const ile = Math.max(0, doo - od);
  while (pula.length < ile) pula.push(nowyWiersz());
  pula.forEach((p) => (p.uzyty = false));
  for (let i = od; i < doo; i++) {
    const p = pula[i % pula.length];
    p.uzyty = true;
    if (p.nr !== i || wymus) wypelnij(p, i);
  }
  for (const p of pula) if (p.el.hidden === p.uzyty) p.el.hidden = !p.uzyty;
  if (kursor >= od && kursor < doo) lista.setAttribute("aria-activedescendant", "w" + (kursor % pula.length));
  else lista.removeAttribute("aria-activedescendant");
}
function nowyWiersz() {
  const kol = KOLUMNY[miejsce.typ];
  const uzyj = ikona("plik");
  const tekst = el("span", {});
  const zamek = ikona("klodka", "zamek");
  const nazwa = el("div", { class: "nazwa", role: "gridcell" }, uzyj, tekst, zamek);
  const kom = kol.slice(1).map(([, , klasa]) => el("div", { class: klasa || "", role: "gridcell" }));
  const w = el("div", { class: "wiersz", role: "row", id: "w" + pula.length }, nazwa, kom);
  tresc.append(w);
  return { el: w, ik: uzyj.firstChild, tekst, zamek, kom, kol, nr: -1, uzyty: false };
}
function wypelnij(p, i) {
  const w = widoczne[i];
  p.nr = i;
  p.el.style.transform = `translateY(${i * WYS}px)`;
  p.el.classList.toggle("kursor", i === kursor);
  p.el.classList.toggle("ukryty", !!w.u);
  p.el.setAttribute("aria-selected", String(zaznaczone.has(w)));
  p.el.setAttribute("aria-rowindex", i + 2);
  p.ik.setAttribute("href", "#i-" + (w.dysk ? "dysk" : w.f ? "folder" : toArchiwum(w.n) ? "archiwum" : "plik"));
  const szukaneWArch = miejsce.typ === "arch" && poleSzukaj.value.trim();
  const n = w.dysk ? nazwaDysku(w.dysk) : szukaneWArch ? w.pelna.slice(miejsce.wewn ? miejsce.wewn.length + 1 : 0) : w.n;
  p.tekst.textContent = n;
  p.el.title = n.length > 40 ? n : "";
  p.zamek.style.display = w.z ? "" : "none";
  p.kom.forEach((k, j) => (k.textContent = KOMORKA[p.kol[j + 1][0]](w)));
}
lista.addEventListener("scroll", () => { klatka ||= requestAnimationFrame(() => { klatka = 0; rysuj(); }); }, { passive: true });
new ResizeObserver(() => rysuj()).observe(lista);

function podpowiedz(zawartosc) {
  const p = $("podpowiedz");
  p.hidden = !zawartosc;
  p.replaceChildren(...(zawartosc ? [zawartosc].flat() : []));
}

// ---------- ścieżka ----------

function rysujSciezke() {
  const cz = [["Ten komputer", "komputer", KOMPUTER]];
  const dysk = miejsce.typ === "arch" ? folderPliku(miejsce.plik) : miejsce.sciezka;
  if (miejsce.typ !== "komputer") {
    const sieciowa = dysk.startsWith("\\\\");
    let s = sieciowa ? "\\\\" : "";
    dysk.split("\\").filter(Boolean).forEach((k, i) => {
      s = !s ? k + "\\" : sieciowa && i === 0 ? s + k : polacz(s, k);
      if (!(sieciowa && i === 0)) cz.push([k, i === 0 ? "dysk" : "folder", { typ: "dysk", sciezka: s }]);
    });
  }
  if (miejsce.typ === "arch") {
    cz.push([nazwaPliku(miejsce.plik), "archiwum", { typ: "arch", plik: miejsce.plik, wewn: "" }]);
    let s = "";
    for (const k of miejsce.wewn.split("/").filter(Boolean)) {
      s = s ? s + "/" + k : k;
      cz.push([k, "", { typ: "arch", plik: miejsce.plik, wewn: s }]);
    }
  }
  $("okruszki").replaceChildren(...cz.map(([nazwa, ik, cel], i) =>
    el("li", {}, el("button", { type: "button", title: nazwa, "aria-current": i === cz.length - 1 ? "location" : null, onclick: () => idz(cel) },
      (ik === "komputer" || ik === "archiwum") && ikona(ik), el("span", {}, nazwa)))));
  $("wstecz").disabled = !historia.length;
  $("dalej").disabled = !przyszlosc.length;
  $("wyzej").disabled = miejsce.typ === "komputer";
}
export const tekstSciezki = () => (miejsce.typ === "arch" ? miejsce.plik + (miejsce.wewn ? "\\" + miejsce.wewn.replace(/\//g, "\\") : "") : miejsce.sciezka);
export function edytujSciezke() {
  const p = $("pole-sciezki");
  p.value = tekstSciezki();
  p.hidden = false;
  $("okruszki").hidden = true;
  p.focus();
  p.select();
}
function koniecEdycji() {
  $("pole-sciezki").hidden = true;
  $("okruszki").hidden = false;
}
$("okruszki").addEventListener("click", (e) => e.target === e.currentTarget && edytujSciezke());
$("pole-sciezki").addEventListener("blur", koniecEdycji);
$("pole-sciezki").addEventListener("keydown", async (e) => {
  e.stopPropagation();
  if (e.key === "Escape") { koniecEdycji(); lista.focus(); }
  if (e.key !== "Enter") return;
  const s = e.target.value.trim().replace(/^"|"$/g, "");
  koniecEdycji();
  lista.focus();
  if (s) await otworzSciezke(s);
  else await idz(KOMPUTER);
});
/** Folder: wchodzi. Archiwum: otwiera. Inny plik: pokazuje go w jego folderze. */
export async function otworzSciezke(s) {
  if (/^[a-z]:$/i.test(s)) s += "\\";
  const [i] = await wywolaj("informacje", { sciezki: [s] });
  if (!i.istnieje) return dymek("Nie ma takiego miejsca: " + s), false;
  if (i.folder) return idz({ typ: "dysk", sciezka: s.length > 3 ? s.replace(/[\\/]+$/, "") : s });
  if (toArchiwum(s)) return idz({ typ: "arch", plik: s, wewn: "" });
  return idz({ typ: "dysk", sciezka: folderPliku(s) }, { wybierz: [nazwaPliku(s)] });
}

export async function wyzej() {
  if (miejsce.typ === "komputer") return;
  if (miejsce.typ === "arch") {
    if (!miejsce.wewn) return idz({ typ: "dysk", sciezka: folderPliku(miejsce.plik) }, { wybierz: [nazwaPliku(miejsce.plik)] }).then(pokazKursor);
    const i = miejsce.wewn.lastIndexOf("/");
    return idz({ ...miejsce, wewn: i < 0 ? "" : miejsce.wewn.slice(0, i) }, { wybierz: [miejsce.wewn.slice(i + 1)] }).then(pokazKursor);
  }
  const s = miejsce.sciezka;
  if (/^[a-z]:\\?$/i.test(s) || /^\\\\[^\\]+\\[^\\]+\\?$/.test(s)) return idz(KOMPUTER, { wybierz: [s] });
  return idz({ typ: "dysk", sciezka: folderPliku(s) }, { wybierz: [nazwaPliku(s)] }).then(pokazKursor);
}
const pokazKursor = () => kursor >= 0 && (pokazWiersz(kursor), rysuj());
export async function wstecz() {
  const c = historia.pop();
  if (!c) return;
  const teraz = miejsce;
  if (await idz(c, { bezHistorii: true })) przyszlosc.push(teraz);
  rysujSciezke();
}
export async function dalej() {
  const c = przyszlosc.pop();
  if (!c) return;
  const teraz = miejsce;
  if (await idz(c, { bezHistorii: true })) historia.push(teraz);
  rysujSciezke();
}
export function odswiez() {
  odswiezDyski();
  if (wyniki) return szukajGleboko();
  if (miejsce.typ === "arch") return Promise.resolve();
  return idz(miejsce, { bezHistorii: true, wybierz: zaznaczenie().map((w) => w.n), przewin: lista.scrollTop });
}
/** Po skończonym zadaniu: odświeża, gdy wynik trafił do oglądanego folderu. */
export function odswiezGdy(folder) {
  if (miejsce.typ === "dysk" && !wyniki && folder && folder.replace(/\\+$/, "").toLowerCase() === miejsce.sciezka.replace(/\\+$/, "").toLowerCase()) odswiez();
}

// ---------- otwieranie ----------

async function otworzWpis(w) {
  if (w.dysk) return idz({ typ: "dysk", sciezka: w.n });
  if (miejsce.typ === "arch") {
    if (w.f) return idz({ typ: "arch", plik: miejsce.plik, wewn: w.pelna });
    return dymek("Żeby otworzyć ten plik, najpierw go rozpakuj.");
  }
  const s = polacz(miejsce.sciezka, w.n);
  if (w.f) return idz({ typ: "dysk", sciezka: s });
  if (toArchiwum(w.n)) return idz({ typ: "arch", plik: s, wewn: "" });
  return wywolaj("otworz", { sciezka: s }).catch((e) => dymek(String(e)));
}

// ---------- szukanie ----------

let zwloka = 0;
poleSzukaj.addEventListener("input", () => {
  clearTimeout(zwloka);
  zwloka = setTimeout(() => { wywolaj("przerwij_szukanie"); wyniki = null; przelicz({ przewin: 0 }); }, wszystkie.length > 20000 ? 180 : 40);
});
poleSzukaj.addEventListener("keydown", (e) => {
  if (e.key === "Enter") { clearTimeout(zwloka); if (miejsce.typ === "dysk") szukajGleboko(); }
  else if (e.key === "Escape") { poleSzukaj.value = ""; wywolaj("przerwij_szukanie"); wyniki = null; przelicz({ przewin: 0 }); lista.focus(); }
  else if (e.key === "ArrowDown") { lista.focus(); zaznacz(0); }
  else return;
  e.preventDefault();
  e.stopPropagation();
});
function podpowiedzSzukania(fraza) {
  if (!fraza || miejsce.typ !== "dysk") return podpowiedz(null);
  podpowiedz([el("span", {}, "Pokazuję pasujące pliki z tego folderu."), el("button", { class: "lacze", type: "button", onclick: szukajGleboko }, "Szukaj też w podfolderach (Enter)")]);
}
async function szukajGleboko() {
  const fraza = poleSzukaj.value.trim();
  if (!fraza || miejsce.typ !== "dysk") return;
  const m = miejsce;
  podpowiedz([el("span", {}, "Szukam w podfolderach…"), el("button", { class: "lacze", type: "button", onclick: () => wywolaj("przerwij_szukanie") }, "Zatrzymaj")]);
  try {
    const z = await wywolaj("szukaj", { sciezka: m.sciezka, fraza });
    if (!toSamo(m, miejsce) || poleSzukaj.value.trim() !== fraza) return;
    wyniki = z.wpisy;
    przelicz({ przewin: 0 });
    podpowiedz(el("span", {}, `Znaleziono ${pozycji(z.wpisy.length)} w tym folderze i podfolderach.` + (z.niepelne ? " Lista jest niepełna: szukanie zostało przerwane albo trafiło na limit." : "")));
  } catch (e) {
    podpowiedz(null);
    dymek(tekstBledu(e));
  }
}

// ---------- mysz i klawiatura ----------

const nrWiersza = (e) => {
  const w = e.target.closest?.(".wiersz");
  return w ? pula.find((p) => p.el === w)?.nr ?? -1 : -1;
};
let nacisk = null;
lista.addEventListener("pointerdown", (e) => {
  if (e.target.closest(".naglowki")) return;
  zamknijMenu();
  const i = nrWiersza(e);
  if (i < 0) {
    // puste miejsce czyści zaznaczenie, suwak przewijania nie
    if (e.offsetX < lista.clientWidth && e.button === 0) { zaznaczone.clear(); rysuj(true); zmiana(); }
    return;
  }
  const byl = zaznaczone.has(widoczne[i]);
  if (e.button === 2) { if (!byl) zaznacz(i); return; }
  if (e.button !== 0) return;
  const dodaj = e.ctrlKey, zakres = e.shiftKey;
  // zaznaczonego nie odznaczam od razu: może zaczynać się przeciąganie całej grupy
  const odloz = byl && !dodaj && !zakres && zaznaczone.size > 1;
  if (!odloz) zaznacz(i, { dodaj, zakres });
  nacisk = { x: e.clientX, y: e.clientY, i, odloz };
});
lista.addEventListener("pointermove", (e) => {
  if (!nacisk || !(e.buttons & 1) || miejsce.typ !== "dysk") return;
  if (Math.hypot(e.clientX - nacisk.x, e.clientY - nacisk.y) < 7) return;
  nacisk = null;
  const s = sciezkiZaznaczone();
  if (s.length) naPrzeciaganie(s);
});
addEventListener("pointerup", () => { if (nacisk?.odloz) zaznacz(nacisk.i); nacisk = null; });
lista.addEventListener("dblclick", (e) => { const i = nrWiersza(e); if (i >= 0 && e.button === 0) otworzWpis(widoczne[i]); });

let menu = null;
function zamknijMenu() { menu?.remove(); menu = null; }
/** Menu z podanych pozycji; po Esc fokus wraca do `powrot`. */
export function pokazMenu(x, y, poz = menuKontekstowe(), powrot = lista) {
  zamknijMenu();
  if (!poz.length) return;
  menu = el("div", { class: "menu", role: "menu" }, poz.map(([ik, tekst, f]) => el("button", { type: "button", role: "menuitem", onclick: () => { zamknijMenu(); f(); } }, ikona(ik), tekst)));
  document.body.append(menu);
  menu.style.left = Math.min(x, innerWidth - menu.offsetWidth - 8) + "px";
  menu.style.top = Math.min(y, innerHeight - menu.offsetHeight - 8) + "px";
  menu.firstChild.focus();
  menu.addEventListener("keydown", (e) => {
    e.stopPropagation();
    const b = [...menu.children], i = b.indexOf(document.activeElement);
    if (e.key === "ArrowDown") b[(i + 1) % b.length].focus();
    else if (e.key === "ArrowUp") b[(i - 1 + b.length) % b.length].focus();
    else if (e.key === "Escape" || e.key === "Tab") { zamknijMenu(); powrot.focus(); e.preventDefault(); }
  });
}
lista.addEventListener("contextmenu", (e) => { e.preventDefault(); if (nrWiersza(e) >= 0) pokazMenu(e.clientX, e.clientY); });
addEventListener("pointerdown", (e) => menu && !menu.contains(e.target) && zamknijMenu(), true);
addEventListener("blur", zamknijMenu);
export const otworzZaznaczony = () => kursor >= 0 && widoczne[kursor] && otworzWpis(widoczne[kursor]);

let pisane = "", pisaneO = 0;
lista.addEventListener("keydown", (e) => {
  if (e.altKey) return;
  const strona = Math.max(1, Math.floor((lista.clientHeight - NAGL) / WYS) - 1);
  const ruch = { ArrowDown: 1, ArrowUp: -1, PageDown: strona, PageUp: -strona, Home: -Infinity, End: Infinity }[e.key];
  if (ruch !== undefined) {
    const cel = Math.min(widoczne.length - 1, Math.max(0, (kursor < 0 && Math.abs(ruch) === 1 ? -1 : kursor) + ruch));
    if (e.ctrlKey && !e.shiftKey) { kursor = cel; pokazWiersz(cel); rysuj(true); }
    else zaznacz(cel, { zakres: e.shiftKey });
  } else if (e.key === "Enter") otworzZaznaczony();
  else if (e.key === "Backspace") wyzej();
  else if (e.key === " " && Date.now() - pisaneO > 900) zaznacz(Math.max(kursor, 0), { dodaj: e.ctrlKey });
  else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
    const r = pula.find((p) => p.nr === kursor)?.el.getBoundingClientRect();
    if (r && zaznaczone.size) pokazMenu(r.left + 60, r.bottom);
  } else if (e.ctrlKey && e.key.toLowerCase() === "a") zaznaczWszystko();
  else if (e.key.length === 1 && !e.ctrlKey) {
    // pisanie skacze do pliku o tej nazwie
    pisane = Date.now() - pisaneO > 900 ? e.key : pisane + e.key;
    pisaneO = Date.now();
    const f = pisane.toLowerCase();
    const od = pisane.length === 1 ? kursor + 1 : Math.max(kursor, 0);
    for (let k = 0; k < widoczne.length; k++) {
      const i = (od + k) % widoczne.length;
      if (widoczne[i].n.toLowerCase().startsWith(f)) { zaznacz(i); break; }
    }
  } else return;
  e.preventDefault();
});

// ---------- drzewo folderów ----------

const drzewo = $("drzewo");
function wezel(nazwa, ik, cel, { lisc = false } = {}) {
  const li = el("li", { role: "treeitem", tabindex: "-1", "aria-selected": "false", class: lisc ? "lisc" : "" },
    el("div", { class: "wezel" }, el("span", { class: "strz" }, ikona("strzalka")), ikona(ik), el("span", {}, nazwa)));
  if (!lisc) li.setAttribute("aria-expanded", "false");
  li._cel = cel;
  return li;
}

/** Dyski z paskiem zajętości. Odświeżane w miejscu, żeby nie zwijać otwartych folderów. */
const nazwaDysku = (d) => `${d.nazwa || RODZAJE[d.rodzaj] || "Dysk"} (${d.sciezka.slice(0, 2)})`;
const MALO = 0.1; // poniżej tylu wolnego pasek ostrzega
function wezelDysku(d) {
  const li = wezel(nazwaDysku(d), "dysk", { typ: "dysk", sciezka: d.sciezka });
  li._pasek = el("i", {});
  li._ile = el("span", {});
  li._miejsce = el("div", { class: "pojemnosc" }, el("div", { class: "zajetosc", "aria-hidden": "true" }, li._pasek), li._ile);
  li.append(li._miejsce);
  return li;
}
function wpiszMiejsce(li, d) {
  const nazwa = li.querySelector(".wezel > span:last-child"), n = nazwaDysku(d);
  if (nazwa.textContent !== n) nazwa.textContent = n;
  // pusty czytnik kart i dysk sieciowy, który nie odpowiedział, nie mają pojemności
  li._miejsce.hidden = !d.calosc;
  if (!d.calosc) return;
  const zajete = d.calosc - d.wolne, t = `wolne ${bajty(d.wolne)}, zajęte ${bajty(zajete)}`;
  li._pasek.style.width = (zajete / d.calosc) * 100 + "%";
  li._miejsce.classList.toggle("malo", d.wolne < d.calosc * MALO);
  if (li._ile.textContent !== t) li._ile.textContent = t;
  li._miejsce.title = `Pojemność ${bajty(d.calosc)}, ${t}`;
}
function rysujDyski(dyski) {
  const stare = new Map([...drzewo.children].filter((li) => li._miejsce).map((li) => [li._cel.sciezka, li]));
  let po = $("po-miejscach"), zmiana = false;
  for (const d of dyski) {
    let li = stare.get(d.sciezka);
    stare.delete(d.sciezka);
    if (!li) { li = wezelDysku(d); po.after(li); zmiana = true; }
    wpiszMiejsce(li, d);
    po = li;
  }
  for (const li of stare.values()) { li.remove(); zmiana = true; }
  return zmiana;
}
let pytamODyski = false;
/** Wolne miejsce, dołożone i odłączone dyski. Zawieszony dysk nie zbiera kolejnych pytań. */
export async function odswiezDyski() {
  if (pytamODyski) return;
  pytamODyski = true;
  try {
    const dyski = await wywolaj("dyski");
    const zmiana = rysujDyski(dyski);
    if (zmiana) zaznaczWDrzewie();
    if (miejsce.typ !== "komputer") return;
    if (zmiana) return void odswiez();
    // ta sama lista w głównym widoku ma pokazywać te same liczby
    for (const w of wszystkie) { const d = dyski.find((x) => x.sciezka === w.n); if (d) [w.r, w.w, w.dysk] = [d.calosc, d.wolne, d]; }
    rysuj(true);
  } catch { /* następna próba za chwilę */ } finally { pytamODyski = false; }
}
async function rozwin(li, na) {
  if (li.classList.contains("lisc")) return;
  li.setAttribute("aria-expanded", String(na));
  let ul = li.querySelector(":scope > ul");
  if (!na) { if (ul) ul.hidden = true; return; }
  if (ul) { ul.hidden = false; return; }
  ul = el("ul", { role: "group" });
  li.append(ul);
  try {
    const w = (await wywolaj("folder", { sciezka: li._cel.sciezka, tylkoFoldery: true })).sort(poNazwie);
    if (!w.length) { li.classList.add("lisc"); li.removeAttribute("aria-expanded"); ul.remove(); return; }
    ul.append(...w.slice(0, 1500).map((f) => wezel(f.n, "folder", { typ: "dysk", sciezka: polacz(li._cel.sciezka, f.n) })));
    zaznaczWDrzewie();
  } catch (e) {
    ul.remove();
    li.setAttribute("aria-expanded", "false");
    dymek(tekstBledu(e));
  }
}
function zaznaczWDrzewie() {
  const s = (miejsce.typ === "arch" ? folderPliku(miejsce.plik) : miejsce.sciezka).toLowerCase();
  let znaleziony = null;
  for (const li of drzewo.querySelectorAll("[role=treeitem]")) {
    const jest = (li._cel.sciezka || "").toLowerCase() === s && !li._skrot;
    li.setAttribute("aria-selected", String(jest));
    if (jest) znaleziony = li;
  }
  if (!drzewo.contains(document.activeElement)) {
    drzewo.querySelectorAll('[tabindex="0"]').forEach((x) => (x.tabIndex = -1));
    (znaleziony || drzewo.querySelector("[role=treeitem]")).tabIndex = 0;
  }
}
drzewo.addEventListener("click", (e) => {
  const li = e.target.closest("[role=treeitem]");
  if (!li) return;
  if (e.target.closest(".strz")) return rozwin(li, li.getAttribute("aria-expanded") !== "true");
  idz(li._cel);
});
drzewo.addEventListener("dblclick", (e) => { const li = e.target.closest("[role=treeitem]"); if (li && !e.target.closest(".strz")) rozwin(li, li.getAttribute("aria-expanded") !== "true"); });
drzewo.addEventListener("keydown", (e) => {
  const li = e.target.closest("[role=treeitem]");
  if (!li || e.altKey || e.ctrlKey) return;
  const wid = [...drzewo.querySelectorAll("[role=treeitem]")].filter((x) => x.offsetParent);
  const i = wid.indexOf(li);
  const na = (x) => { if (x) { li.tabIndex = -1; x.tabIndex = 0; x.focus(); } };
  const otw = li.getAttribute("aria-expanded");
  if (e.key === "ArrowDown") na(wid[i + 1]);
  else if (e.key === "ArrowUp") na(wid[i - 1]);
  else if (e.key === "ArrowRight") otw === "false" ? rozwin(li, true) : otw === "true" && na(wid[i + 1]);
  else if (e.key === "ArrowLeft") otw === "true" ? rozwin(li, false) : na(li.parentElement.closest("[role=treeitem]"));
  else if (e.key === "Enter" || e.key === " ") idz(li._cel);
  else return;
  e.preventDefault();
});

// ---------- start ----------

export async function start(opcje) {
  ({ naZmiane, menuKontekstowe, naPrzeciaganie } = opcje);
  $("wstecz").onclick = wstecz;
  $("dalej").onclick = dalej;
  $("wyzej").onclick = wyzej;
  $("odswiez").onclick = odswiez;
  const [dyski, miejsca] = await Promise.all([wywolaj("dyski"), wywolaj("miejsca")]);
  drzewo.replaceChildren(
    wezel("Ten komputer", "komputer", KOMPUTER, { lisc: true }),
    ...miejsca.map((m) => { const w = wezel(m.nazwa, "miejsce", { typ: "dysk", sciezka: m.sciezka }, { lisc: true }); w._skrot = true; return w; }),
    el("li", { role: "none", class: "przerwa", id: "po-miejscach" }));
  rysujDyski(dyski);
  await idz(KOMPUTER, { bezHistorii: true });
}
