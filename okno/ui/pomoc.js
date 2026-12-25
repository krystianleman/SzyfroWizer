// Drobne narzędzia: budowanie elementów, zapisy liczb, nazwy plików.
// Teksty z zewnątrz trafiają do strony wyłącznie jako węzły tekstowe.

export const $ = (id) => document.getElementById(id);

/** el("p", {class: "x", onclick: f}, "tekst", inny) */
export function el(znacznik, wlasciwosci, ...dzieci) {
  const e = document.createElement(znacznik);
  for (const [k, v] of Object.entries(wlasciwosci || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (k === "class") e.className = v;
    else if (k in e && !k.startsWith("aria") && k !== "list") e[k] = v;
    else e.setAttribute(k, v === true ? "" : v);
  }
  e.append(...dzieci.flat().filter((d) => d !== null && d !== undefined && d !== false));
  return e;
}

const SVG = "http://www.w3.org/2000/svg";
export function ikona(nazwa, klasa) {
  const s = document.createElementNS(SVG, "svg");
  const u = document.createElementNS(SVG, "use");
  u.setAttribute("href", "#i-" + nazwa);
  s.setAttribute("aria-hidden", "true");
  if (klasa) s.setAttribute("class", klasa);
  s.append(u);
  return s;
}
export const przycisk = (tekst, onclick, klasa = "", reszta = {}) => el("button", { type: "button", class: "przycisk " + klasa, onclick, ...reszta }, tekst);

const liczba = (n, m) => n.toLocaleString("pl-PL", { maximumFractionDigits: m });
const JEDN = ["B", "KB", "MB", "GB", "TB", "PB"];
function rozloz(b) {
  let i = 0;
  while (b >= 999.5 && i < JEDN.length - 1) { b /= 1024; i++; }
  return [liczba(b, i === 0 || b >= 99.95 ? 0 : 1), JEDN[i]];
}
export const bajty = (b) => (Number.isFinite(b) ? rozloz(Math.max(0, b)).join(" ") : "");
export function bajtyOdDo(a, b) {
  const [x, y] = [rozloz(a), rozloz(b)];
  if (x[1] !== y[1]) return x.join(" ") + "–" + y.join(" ");
  return x[0] === y[0] ? y.join(" ") : `${x[0]}–${y[0]} ${y[1]}`;
}
function rozlozCzas(s) {
  if (s < 1) return ["<1", "s"];
  if (s < 99.5) return [String(Math.round(s)), "s"];
  if (s < 5970) return [String(Math.round(s / 60)), "min"];
  if (s < 172800) return [liczba(s / 3600, s < 36000 ? 1 : 0), "godz."];
  return [String(Math.round(s / 86400)), "dni"];
}
export const czas = (s) => rozlozCzas(s).join(" ");
export function czasOdDo(a, b) {
  const [x, y] = [rozlozCzas(a), rozlozCzas(b)];
  if (a < 1 && b >= 1) return "do " + y.join(" ");
  if (x[1] !== y[1]) return x.join(" ") + "–" + y.join(" ");
  return x[0] === y[0] ? y.join(" ") : `${x[0]}–${y[0]} ${y[1]}`;
}
/** Godzina za `s` sekund: „ok. 18:42”, „jutro ok. 3:10” albo „27.12 ok. 3:10”. */
export function godzinaZa(s, teraz = new Date()) {
  const t = new Date(teraz.getTime() + s * 1000), dzien = (d, o = 0) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + o).getTime();
  const kiedy = dzien(t) === dzien(teraz) ? "" : dzien(t) === dzien(teraz, 1) ? "jutro " : `${t.getDate()}.${String(t.getMonth() + 1).padStart(2, "0")} `;
  return `${kiedy}ok. ${t.getHours()}:${String(t.getMinutes()).padStart(2, "0")}`;
}
const FORMAT_DATY = new Intl.DateTimeFormat("pl-PL", { year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });
export const data = (t) => (t ? FORMAT_DATY.format(t * 1000).replace(",", "") : "");
/** odmiana(5, "plik", "pliki", "plików") -> "5 plików" */
export function odmiana(n, jeden, kilka, wiele) {
  const d = n % 10, s = n % 100;
  return `${n.toLocaleString("pl-PL")} ${n === 1 ? jeden : d >= 2 && d <= 4 && (s < 12 || s > 14) ? kilka : wiele}`;
}
export const plikow = (n) => odmiana(n, "plik", "pliki", "plików");
export const pozycji = (n) => odmiana(n, "pozycja", "pozycje", "pozycji");
export const archiwow = (n) => odmiana(n, "archiwum", "archiwa", "archiwów");

export const nazwaPliku = (s) => s.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || s;
export function folderPliku(s) {
  const c = s.replace(/[\\/]+$/, "");
  const i = Math.max(c.lastIndexOf("\\"), c.lastIndexOf("/"));
  if (i < 0) return "";
  return i <= 2 && c[1] === ":" ? c.slice(0, 2) + "\\" : c.slice(0, i);
}
export const polacz = (f, n) => (/[\\/]$/.test(f) ? f + n : f + "\\" + n);

const ROZ_ARCH = /\.(szw|zip|7z|rar|tar\.(gz|xz|zst|bz2)|tar|tgz|txz|tzst|tbz2?|gz|xz|zst|bz2)$|\.(szw|zip|7z)\.\d{3}$/i;
export const toArchiwum = (n) => ROZ_ARCH.test(n);
export const toSzw = (n) => /\.szw(\.\d{3})?$/i.test(n);
/** Nazwa bez rozszerzenia archiwum: `kopia.tar.gz` -> `kopia`, `a.part1.rar` -> `a`. */
export function rdzenNazwy(n) {
  // z `...zip` zostałoby `..`, czyli folder wyżej; kropki i spacje na końcu Windows i tak ucina
  const r = nazwaPliku(n).replace(ROZ_ARCH, "").replace(/\.part\d+$/i, "").replace(/[. ]+$/, "") || "Archiwum";
  return /^(con|prn|aux|nul|com\d|lpt\d)(\..*)?$/i.test(r) ? "_" + r : r;
}
/** Z tomów `a.part1.rar, a.part2.rar` albo `a.7z.001, a.7z.002` zostaje pierwszy. */
export function bezDalszychTomow(pliki) {
  const zbior = new Set(pliki.map((p) => p.toLowerCase()));
  return pliki.filter((p) => {
    const m = p.toLowerCase().match(/^(.*\.)(part)?(\d+)(\.rar)?$/);
    if (!m || (!m[2] && m[4]) || (m[2] && !m[4]) || +m[3] <= 1) return true;
    // numery bywają bez zer z przodu: `part1` obok `part10`
    for (let c = 1; c <= m[3].length; c++) if (zbior.has(m[1] + (m[2] || "") + "1".padStart(c, "0") + (m[4] || ""))) return false;
    return true;
  });
}
/** Czy nazwa pliku jest dozwolona w Windows; zwraca opis błędu albo "". */
export function bladNazwy(n) {
  if (!n.trim()) return "Wpisz nazwę archiwum.";
  if (/[<>:"/\\|?*\x00-\x1f]/.test(n)) return 'Nazwa nie może zawierać znaków < > : " / \\ | ? *';
  if (/[. ]$/.test(n)) return "Nazwa nie może kończyć się kropką ani spacją.";
  if (/^(con|prn|aux|nul|com\d|lpt\d)(\..*)?$/i.test(n)) return "Ta nazwa jest zastrzeżona w Windows.";
  return "";
}

export function dymek(tekst, ms = 4500) {
  const d = el("div", { class: "dymek" }, tekst);
  $("dymki").append(d);
  setTimeout(() => d.remove(), ms);
}

// Ustawienia między uruchomieniami. Hasła i ścieżki kluczy nigdy tu nie trafiają.
export function pamietaj(klucz, wartosc) {
  try { localStorage.setItem("szw." + klucz, JSON.stringify(wartosc)); } catch { /* brak miejsca: trudno */ }
}
export function przypomnij(klucz, domyslna) {
  try { return JSON.parse(localStorage.getItem("szw." + klucz)) ?? domyslna; } catch { return domyslna; }
}
