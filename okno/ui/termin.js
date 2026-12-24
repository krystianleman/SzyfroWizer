// Zakładka „Termin” zadania automatycznej archiwizacji.
import { el } from "./pomoc.js";
import { pole, segmenty } from "./okienka.js";

export const DNI = ["poniedziałek", "wtorek", "środa", "czwartek", "piątek", "sobota", "niedziela"];
const W_DZIEN = ["w poniedziałek", "we wtorek", "w środę", "w czwartek", "w piątek", "w sobotę", "w niedzielę"];

export function opisTerminu(k) {
  if (k.co === "co_tydzien") return `co tydzień ${W_DZIEN[k.dzien_tygodnia - 1]} o ${k.godzina}`;
  if (k.co === "co_miesiac") return `co miesiąc, dzień ${k.dzien_miesiaca}, o ${k.godzina}`;
  return "codziennie o " + k.godzina;
}

/** Pola terminu. `plan` to zapisany wpis albo {} dla nowego. */
export function poleTerminu(plan) {
  const k = { co: "codziennie", godzina: "18:00", dzien_tygodnia: 5, dzien_miesiaca: 1, ...plan.kiedy };
  let ruszona = !!plan.nazwa, tryb = plan.zostaw ? "zostaw" : "nadpisz";
  const nazwa = el("input", { type: "text", maxLength: 80, value: plan.nazwa || "", oninput: () => (ruszona = true) });
  const godzina = el("input", { type: "time", required: true, value: k.godzina });
  const lista = (w, wartosc) => { const s = el("select", {}, w.map(([v, t]) => el("option", { value: v }, t))); s.value = String(wartosc); return s; };
  const dzienT = lista(DNI.map((d, i) => [i + 1, d]), k.dzien_tygodnia);
  const dzienM = lista(Array.from({ length: 31 }, (_, i) => [i + 1, i + 1]), k.dzien_miesiaca);
  const poleT = pole("Dzień tygodnia", dzienT);
  const poleM = pole("Dzień miesiąca", dzienM, "W krótszym miesiącu: ostatni dzień.");
  const ile = el("input", { type: "number", min: 2, max: 365, step: 1, value: plan.zostaw || 5 });
  const poleIle = pole("Ile ostatnich archiwów trzymać", ile, "Każde ma datę w nazwie. Starsze program usuwa, ale tylko te, które sam utworzył.");
  const pokaz = () => { poleT.hidden = k.co !== "co_tydzien"; poleM.hidden = k.co !== "co_miesiac"; poleIle.hidden = tryb !== "zostaw"; };
  const czesto = segmenty("Jak często", [["codziennie", "Codziennie"], ["co_tydzien", "Co tydzień"], ["co_miesiac", "Co miesiąc"]], k.co, (v) => { k.co = v; pokaz(); });
  const stare = segmenty("Poprzednie archiwum", [["nadpisz", "Nadpisuj poprzednie"], ["zostaw", "Trzymaj kilka ostatnich"]], tryb, (v) => { tryb = v; pokaz(); });
  pokaz();
  const czytaj = () => {
    const ok = /^\d\d:\d\d$/.test(godzina.value.slice(0, 5)), n = Math.floor(+ile.value);
    if (!nazwa.value.trim()) return { blad: "Wpisz nazwę zadania.", pole: nazwa };
    if (!ok) return { blad: "Wpisz godzinę, na przykład 18:00.", pole: godzina };
    if (tryb === "zostaw" && !(n >= 2 && n <= 365)) return { blad: "Liczba archiwów: od 2 do 365.", pole: ile };
    return { nazwa: nazwa.value.trim(), zostaw: tryb === "zostaw" ? n : 0, kiedy: { co: k.co, godzina: godzina.value.slice(0, 5), dzien_tygodnia: +dzienT.value, dzien_miesiaca: +dzienM.value } };
  };
  return {
    pierwsze: nazwa, czytaj,
    szkic: () => { const t = czytaj(); return t.blad ? {} : t; },
    nazwij: (n) => { if (!ruszona) nazwa.value = n; },
    el: el("div", { class: "zakladka" }, pole("Nazwa zadania", nazwa),
      el("div", {}, el("p", { class: "etykieta" }, "Jak często"), czesto.el), el("div", { class: "siatka" }, pole("Godzina", godzina), poleT, poleM),
      el("div", {}, el("p", { class: "etykieta" }, "Poprzednie archiwum"), stare.el), poleIle,
      el("p", { class: "pomoc" }, "Zadanie uruchamia Windows, także przy zamkniętym oknie programu. Musisz być zalogowany; przegapiony termin zostanie nadrobiony. Nowe archiwum zastępuje poprzednie dopiero po udanym teście odczytu.")),
  };
}
