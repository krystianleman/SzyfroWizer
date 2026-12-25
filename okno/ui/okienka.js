// Wspólne okienka: pytanie, hasło, pola dostępu (hasło, plik-klucz, klucz prywatny).
import { el, ikona, przycisk, nazwaPliku } from "./pomoc.js";
import { wywolaj } from "./most.js";

let licznik = 0;
export const noweIdPola = () => "p" + ++licznik;

/** Otwiera okienko. `zawartosc` i `dol` to elementy. Zwraca {okno, zamknij, tytul}. */
export function okienko({ tytul, zawartosc, dol, klasa = "", przyZamknieciu, dodatek }) {
  const id = noweIdPola();
  const h1 = el("h1", { id }, tytul);
  const okno = el("dialog", { class: klasa, "aria-labelledby": id },
    el("div", { class: "d-gora" }, h1, dodatek, el("button", { class: "x", type: "button", "aria-label": "Zamknij okienko", onclick: () => okno.close() }, ikona("zamknij"))),
    zawartosc, dol);
  okno.addEventListener("close", () => {
    // hasła nie zostają w usuniętych polach
    okno.querySelectorAll("input[data-sekret]").forEach((p) => (p.value = ""));
    okno.remove();
    przyZamknieciu?.();
  });
  document.body.append(okno);
  okno.showModal();
  return { okno, zamknij: () => okno.close(), ustawTytul: (t) => (h1.textContent = t) };
}
export const otwarte = () => document.querySelector("dialog[open]") !== null;

/** Pytanie z kilkoma odpowiedziami; zwraca wartość wybranej albo null po zamknięciu. */
export function zapytajO(tytul, tresc, odpowiedzi, szerokosc = "") {
  return new Promise((ok) => {
    let wynik = null;
    const d = okienko({
      tytul, klasa: "male " + szerokosc,
      zawartosc: el("div", { class: "d-tresc" }, ...[tresc].flat().map((t) => (typeof t === "string" ? el("p", {}, t) : t))),
      dol: el("div", { class: "d-dol" }, odpowiedzi.map(([tekst, wartosc, klasa]) => przycisk(tekst, () => { wynik = wartosc; d.zamknij(); }, klasa || ""))),
      przyZamknieciu: () => ok(wynik),
    });
    (d.okno.querySelector(".glowny") || d.okno.querySelector(".d-dol button"))?.focus();
  });
}

export function pole(etykieta, wejscie, pomoc) {
  const kontrolka = wejscie.matches("input, select") ? wejscie : wejscie.querySelector("input, select");
  kontrolka.id ||= noweIdPola();
  return el("div", { class: "pole" }, el("label", { class: "etykieta", for: kontrolka.id }, etykieta), wejscie, pomoc && el("p", { class: "pomoc" }, pomoc));
}

/** Pole hasła z podglądem. */
export function poleHasla(wlasciwosci = {}) {
  const we = el("input", { type: "password", autocomplete: "off", spellcheck: false, "data-sekret": true, ...wlasciwosci });
  const b = el("button", { type: "button", class: "przycisk", "aria-label": "Pokaż hasło", "aria-pressed": "false", onclick: () => {
    const widac = we.type === "text";
    we.type = widac ? "password" : "text";
    b.setAttribute("aria-pressed", String(!widac));
  } }, ikona("oko"));
  return { el: el("div", { class: "z-przyciskiem" }, we, b), we };
}

/** Pole ze ścieżką i przyciskiem „Wybierz”. `wybor` jak w poleceniu `wybierz`. */
export function poleSciezki(wybor, wlasciwosci = {}) {
  const we = el("input", { type: "text", spellcheck: false, autocomplete: "off", ...wlasciwosci });
  const b = przycisk("Wybierz…", async () => {
    const w = await wywolaj("wybierz", { wybor: { folder: "", nazwa: "", filtry: [], ...wybor, ...(wybor.rodzaj === "folder" && we.value ? { folder: we.value } : {}) } });
    if (w[0]) {
      we.value = w[0];
      we.dispatchEvent(new Event("input", { bubbles: true }));
    }
  });
  return { el: el("div", { class: "z-przyciskiem" }, we, b), we };
}

const FILTR_PRYWATNY = [{ nazwa: "Klucz prywatny SzyfroWizera", rozszerzenia: ["szwklucz"] }];
export const FILTR_KLUCZE = [{ nazwa: "Klucze SzyfroWizera", rozszerzenia: ["szwklucz", "szwpub"] }];
export const FILTR_ARCHIWA = [{ nazwa: "Archiwa", rozszerzenia: ["szw", "zip", "7z", "rar", "tar", "gz", "xz", "zst", "bz2", "tgz", "txz", "tbz2", "001"] }, { nazwa: "Wszystkie pliki", rozszerzenia: ["*"] }];

/** Pola otwierające archiwum. czytaj() -> DOSTEP z protokołu. */
export function polaDostepu() {
  const haslo = poleHasla();
  const plik = poleSciezki({ rodzaj: "plik", tytul: "Wskaż plik-klucz" });
  const klucz = poleSciezki({ rodzaj: "plik", tytul: "Wskaż klucz prywatny", filtry: FILTR_PRYWATNY });
  const hasloKlucza = poleHasla();
  return {
    haslo: haslo.we,
    el: el("div", { class: "zakladka" },
      pole("Hasło", haslo.el),
      el("details", {}, el("summary", {}, "Plik-klucz albo klucz prywatny"),
        el("div", { class: "zakladka" },
          pole("Klucz prywatny (.szwklucz)", klucz.el, "Zastępuje hasło."),
          pole("Hasło klucza prywatnego", hasloKlucza.el, "Tylko jeśli sam klucz jest chroniony hasłem."),
          pole("Plik-klucz", plik.el, "Dowolny plik użyty razem z hasłem przy zamykaniu.")))),
    czytaj: () => ({ haslo: haslo.we.value, plik_klucz: plik.we.value.trim(), klucz: klucz.we.value.trim(), haslo_klucza: hasloKlucza.we.value }),
  };
}
export const pustyDostep = (d) => !d || !(d.haslo || d.plik_klucz || d.klucz);

/** Pyta o hasło do archiwum. Zwraca {dostep, wszystkie} albo null. */
export function zapytajOHaslo(archiwum, { blad = "", inne = 0 } = {}) {
  return new Promise((ok) => {
    let wynik = null;
    const pola = polaDostepu();
    const wszystkie = el("input", { type: "checkbox", checked: true });
    const komunikat = el("p", { class: "blad-pola", role: "alert" }, blad);
    const wyslij = () => {
      const dostep = pola.czytaj();
      if (pustyDostep(dostep)) {
        komunikat.textContent = "Wpisz hasło albo wskaż klucz.";
        return;
      }
      wynik = { dostep, wszystkie: inne > 0 && wszystkie.checked };
      d.zamknij();
    };
    const tresc = el("form", { class: "d-tresc", onsubmit: (e) => { e.preventDefault(); wyslij(); } },
      el("p", {}, "Archiwum ", el("b", {}, nazwaPliku(archiwum)), " jest zaszyfrowane."), komunikat, pola.el,
      inne > 0 && el("label", { class: "wybor" }, wszystkie, `Użyj też dla pozostałych czekających archiwów (${inne})`),
      el("button", { type: "submit", hidden: true }));
    const d = okienko({
      tytul: "Podaj hasło", klasa: "male", zawartosc: tresc,
      dol: el("div", { class: "d-dol" }, przycisk("Anuluj", () => d.zamknij()), przycisk("Otwórz", wyslij, "glowny")),
      przyZamknieciu: () => ok(wynik),
    });
    tresc.querySelector("[type=submit]").hidden = true;
    pola.haslo.focus();
  });
}

/** Grupa pól radio jako segmenty. */
export function segmenty(etykieta, opcje, wybrana, przyZmianie) {
  const nazwa = noweIdPola();
  const w = el("div", { class: "segmenty", role: "radiogroup", "aria-label": etykieta }, opcje.map(([v, t]) =>
    el("label", {}, el("input", { type: "radio", name: nazwa, value: v, checked: v === wybrana, onchange: () => przyZmianie(v) }), el("span", {}, t))));
  return { el: w, ustaw: (v) => w.querySelectorAll("input").forEach((i) => (i.checked = i.value === String(v))) };
}

/** Zakładki dostępne z klawiatury. `lista`: [id, nazwa, element]. */
export function zakladki(lista, poczatkowa) {
  const pasek = el("div", { class: "zakladki", role: "tablist" });
  const pokaz = (id) => {
    for (const [z, , e] of lista) {
      e.hidden = z !== id;
      const p = pasek.querySelector(`[data-z="${z}"]`);
      p.setAttribute("aria-selected", String(z === id));
      p.tabIndex = z === id ? 0 : -1;
    }
  };
  for (const [z, nazwa, e] of lista) {
    e.setAttribute("role", "tabpanel");
    e.id = noweIdPola();
    pasek.append(el("button", { type: "button", role: "tab", "data-z": z, "aria-controls": e.id, onclick: () => pokaz(z) }, nazwa));
  }
  pasek.addEventListener("keydown", (e) => {
    const k = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!k) return;
    const i = lista.findIndex(([z]) => z === document.activeElement?.dataset.z);
    const n = lista[(i + k + lista.length) % lista.length][0];
    pokaz(n);
    pasek.querySelector(`[data-z="${n}"]`).focus();
  });
  pokaz(poczatkowa || lista[0][0]);
  return { pasek, pokaz };
}
