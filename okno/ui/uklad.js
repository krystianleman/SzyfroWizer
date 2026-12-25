// Układ okna: trzy doki (lewy, prawy, dolny) i sekcje, które można między nimi przenosić. Lista plików zostaje pośrodku.
import { $, el, przypomnij, pamietaj, dymek } from "./pomoc.js";
import { pokazMenu } from "./eksplorator.js";

const DOKI = ["lewy", "prawy", "dolny"];
const OPIS = { lewy: "na lewo", prawy: "na prawo", dolny: "na dół" };
const DOMYSLNY = { lewy: ["foldery", "obciazenie"], prawy: [], dolny: ["zadania"] };
const WSZYSTKIE = Object.values(DOMYSLNY).flat();
/** Najmniejszy rozmiar doku w pikselach i największy jako część okna. */
const GRANICE = { lewy: [190, 0.42], prawy: [230, 0.42], dolny: [110, 0.7] };

const dok = (d) => $("dok-" + d);
const sekcja = (s) => document.querySelector(`.sekcja[data-sekcja="${s}"]`);
const wDoku = (d) => [...dok(d).children].filter((e) => e.dataset.sekcja);
const uchwyt = (s) => sekcja(s).querySelector(".uchwyt-sekcji");
const nazwa = (s) => uchwyt(s).textContent.trim();
let rozmiary = {}; // dok -> piksele; brak = rozmiar domyślny

function zapisz() {
  pamietaj("uklad", { doki: Object.fromEntries(DOKI.map((d) => [d, wDoku(d).map((e) => e.dataset.sekcja)])), rozmiary });
}
/** Pusty dok (albo z samymi ukrytymi zadaniami) nie zajmuje miejsca. */
export function przelicz() {
  const bezZadan = $("uklad").classList.contains("bez-zadan");
  for (const d of DOKI) {
    dok(d).hidden = !wDoku(d).some((e) => !(bezZadan && e.dataset.sekcja === "zadania"));
    const r = rozmiary[d];
    r ? $("uklad").style.setProperty("--" + d, r + "px") : $("uklad").style.removeProperty("--" + d);
    dok(d).classList.toggle("reczny", !!r);
  }
}
function przenies(s, d, przed = null) {
  dok(d).insertBefore(sekcja(s), przed || dok(d).querySelector(".przegroda"));
  przelicz();
}
/** Zapis mógł powstać w innej wersji programu: nieznane nazwy pomijam, brakujące sekcje wracają na swoje miejsce. */
function ustaw({ doki = {}, rozmiary: r = {} } = {}) {
  const byly = new Set();
  rozmiary = {};
  for (const d of DOKI) {
    for (const s of Array.isArray(doki[d]) ? doki[d] : []) if (WSZYSTKIE.includes(s) && !byly.has(s)) { byly.add(s); przenies(s, d); }
    if (Number.isFinite(r[d]) && r[d] >= GRANICE[d][0]) rozmiary[d] = r[d];
  }
  for (const d of DOKI) for (const s of DOMYSLNY[d]) if (!byly.has(s)) przenies(s, d);
  przelicz();
}
export function przywroc() {
  ustaw({ doki: DOMYSLNY });
  zapisz();
}

// ---------- przenoszenie ----------

/** Miejsce pod wskaźnikiem: istniejący dok albo brzeg okna. null = środek, czyli bez zmian. */
function miejsce(x, y, s) {
  const u = $("uklad").getBoundingClientRect();
  if (x < u.left || x > u.right || y < u.top || y > u.bottom) return null;
  let d = DOKI.find((d) => { const r = dok(d).getBoundingClientRect(); return !dok(d).hidden && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom; });
  d ||= x < u.left + u.width * 0.2 ? "lewy" : x > u.right - u.width * 0.2 ? "prawy" : y > u.top + u.height * 0.65 ? "dolny" : null;
  if (!d) return null;
  const inne = wDoku(d).filter((e) => e.dataset.sekcja !== s && e.offsetParent);
  const przed = inne.find((e) => { const r = e.getBoundingClientRect(); return d === "dolny" ? x < r.left + r.width / 2 : y < r.top + r.height / 2; }) || null;
  return { d, przed, inne };
}
/** Prostokąt, który pokazuje, gdzie sekcja wyląduje. */
function ramka({ d, przed, inne }) {
  const u = $("uklad").getBoundingClientRect(), sr = $("srodek").getBoundingClientRect(), k = dok(d).getBoundingClientRect();
  const poziomo = d === "dolny";
  if (!inne.length) {
    if (d === "dolny") return [sr.left, u.bottom - u.height * 0.3, sr.width, u.height * 0.3];
    return [d === "lewy" ? u.left : u.right - 280, u.top, 280, u.height];
  }
  const r = (przed || inne.at(-1)).getBoundingClientRect(), GR = 6;
  if (poziomo) return [(przed ? r.left : r.right) - GR / 2, k.top, GR, k.height];
  return [k.left, (przed ? r.top : r.bottom) - GR / 2, k.width, GR];
}

function przeciaganie(s) {
  const u = uchwyt(s);
  u.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || e.target.closest("button")) return;
    e.preventDefault(); // bez tego klik zabiera fokus z uchwytu
    u.focus();
    const { clientX: x0, clientY: y0 } = e;
    let cel = null, znak = null;
    u.setPointerCapture(e.pointerId);
    const ruch = (e) => {
      if (!znak) {
        if (Math.hypot(e.clientX - x0, e.clientY - y0) < 6) return;
        znak = el("div", { class: "cel-sekcji" });
        document.body.append(znak);
        sekcja(s).classList.add("niesiona");
      }
      cel = miejsce(e.clientX, e.clientY, s);
      znak.hidden = !cel;
      if (cel) ["left", "top", "width", "height"].forEach((w, i) => (znak.style[w] = ramka(cel)[i] + "px"));
    };
    const koniec = (przyjmij) => () => {
      u.removeEventListener("pointermove", ruch);
      u.removeEventListener("pointerup", pusc);
      u.removeEventListener("lostpointercapture", porzuc);
      removeEventListener("keydown", klawisz, true);
      znak?.remove();
      sekcja(s).classList.remove("niesiona");
      if (przyjmij && znak && cel) {
        przenies(s, cel.d, cel.przed);
        zapisz();
      }
    };
    const pusc = koniec(true), porzuc = koniec(false);
    const klawisz = (e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); porzuc(); } };
    u.addEventListener("pointermove", ruch);
    u.addEventListener("pointerup", pusc);
    u.addEventListener("lostpointercapture", porzuc);
    addEventListener("keydown", klawisz, true);
  });
  const naMiejsce = (d, przed) => { przenies(s, d, przed); zapisz(); u.focus(); };
  const gdzie = () => DOKI.find((d) => wDoku(d).includes(sekcja(s)));
  u.addEventListener("keydown", (e) => {
    if (e.target !== u) return;
    const d = gdzie(), l = wDoku(d), i = l.indexOf(sekcja(s));
    if (e.key === "ArrowLeft") d === "dolny" && i > 0 ? naMiejsce(d, l[i - 1]) : d !== "lewy" && naMiejsce("lewy");
    else if (e.key === "ArrowRight") d === "dolny" && i < l.length - 1 ? naMiejsce(d, l[i + 2]) : d !== "prawy" && naMiejsce("prawy");
    else if (e.key === "ArrowUp") { if (d !== "dolny" && i > 0) naMiejsce(d, l[i - 1]); }
    else if (e.key === "ArrowDown") d !== "dolny" && i < l.length - 1 ? naMiejsce(d, l[i + 2]) : d !== "dolny" && naMiejsce("dolny");
    else if (e.key === "Enter" || e.key === " " || e.key === "ContextMenu") { const r = u.getBoundingClientRect(); menu(r.left, r.bottom); }
    else return;
    e.preventDefault();
    e.stopPropagation();
  });
  const menu = (x, y) => pokazMenu(x, y, [
    ...DOKI.filter((d) => d !== gdzie()).map((d) => [{ lewy: "wstecz", prawy: "dalej", dolny: "panel" }[d], `Przenieś ${OPIS[d]}`, () => naMiejsce(d)]),
    ["odswiez", "Przywróć układ domyślny", () => { przywroc(); dymek("Układ okna przywrócony"); }],
  ], u);
  u.addEventListener("contextmenu", (e) => { e.preventDefault(); menu(e.clientX, e.clientY); });
}

// ---------- zmiana rozmiaru ----------

function przegroda(d) {
  const p = dok(d).querySelector(".przegroda"), poziomo = d === "dolny";
  const teraz = () => (poziomo ? dok(d).offsetHeight : dok(d).offsetWidth);
  const zmien = (n) => {
    const calosc = poziomo ? $("uklad").offsetHeight : $("uklad").offsetWidth, [min, ulamek] = GRANICE[d];
    rozmiary[d] = Math.round(Math.max(min, Math.min(calosc * ulamek, n)));
    przelicz();
    p.setAttribute("aria-valuenow", rozmiary[d]);
  };
  p.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    p.focus();
    p.setPointerCapture(e.pointerId);
    const start = teraz(), x0 = e.clientX, y0 = e.clientY;
    let ruszone = false;
    const ruch = (e) => { ruszone = true; zmien(start + (d === "lewy" ? e.clientX - x0 : d === "prawy" ? x0 - e.clientX : y0 - e.clientY)); };
    p.addEventListener("pointermove", ruch);
    p.addEventListener("lostpointercapture", () => { p.removeEventListener("pointermove", ruch); if (ruszone) zapisz(); }, { once: true });
  });
  p.addEventListener("dblclick", () => { delete rozmiary[d]; przelicz(); zapisz(); });
  p.addEventListener("keydown", (e) => {
    const k = { lewy: { ArrowRight: 1, ArrowLeft: -1 }, prawy: { ArrowLeft: 1, ArrowRight: -1 }, dolny: { ArrowUp: 1, ArrowDown: -1 } }[d][e.key];
    if (!k) return;
    e.preventDefault();
    zmien(teraz() + k * 16);
    zapisz();
  });
}

export function start() {
  WSZYSTKIE.forEach(przeciaganie);
  DOKI.forEach(przegroda);
  ustaw(przypomnij("uklad", undefined));
}
