// Widżet na pasku zadań: skrót postępu, gdy okno jest zminimalizowane. Rysuje go program (widzet.rs), tu powstaje treść.
import { czas, odmiana, przypomnij, pamietaj, dymek } from "./pomoc.js";
import { Silnik, wywolaj, sluchaj } from "./most.js";
import { wszystkieZadania } from "./zadania.js";
import { odliczanie } from "./przerwa.js";

const NAJWIECEJ = 3;
const KOLEJNOSC = ["trwa", "stoi", "pauza", "czeka"];
let ust = { wlaczony: true, x: null, ...przypomnij("widzet", {}) };
let wyniki = []; // zakończone, odkąd użytkownik ostatnio widział okno
let wyslane = "", kiedy = 0;

function opis(z) {
  if (z.haslo) return ["podaj hasło", "stoi"];
  if (z.stan === "stoi") return ["przerwane", "stoi"];
  if (z.stan === "pauza") return ["wstrzymane", "stoi"];
  if (z.stan === "czeka") return ["czeka", "trwa"];
  return [z.zostalo === undefined ? "" : z.zostalo < 1 ? "chwila" : "ok. " + czas(z.zostalo), "trwa"];
}
export function paski() {
  const czynne = wszystkieZadania().filter((z) => KOLEJNOSC.includes(z.stan)).sort((a, b) => KOLEJNOSC.indexOf(a.stan) - KOLEJNOSC.indexOf(b.stan));
  const w = czynne.slice(0, NAJWIECEJ).map((z) => { const [o, stan] = opis(z); return { nazwa: z.nazwa, procent: z.procent ?? null, opis: o, stan }; });
  const s = odliczanie();
  if (s !== null) w.unshift({ nazwa: "Wyłączenie komputera", procent: Math.min(100, (s / 60) * 100), opis: `za ${s} s`, stan: "uwaga" });
  if (!w.length && wyniki.length) {
    const zle = wyniki.filter((x) => x.stan === "blad" || x.uwagi).length;
    w.push({ nazwa: wyniki.length === 1 ? wyniki[0].nazwa : odmiana(wyniki.length, "zadanie", "zadania", "zadań"), procent: 100, opis: zle ? "Sprawdź wynik" : "Gotowe", stan: zle ? "blad" : "ok" });
  }
  return { paski: w.slice(0, NAJWIECEJ), czynne: czynne.length > 0 };
}
/** Najwyżej dwa razy na sekundę; `zaraz` przy zmianie stanu zadania. Bez zegarów, bo w schowanym oknie przeglądarka je usypia. */
function wyslij(zaraz) {
  if (!zaraz && Date.now() - kiedy < 500) return;
  kiedy = Date.now();
  const t = paski(), j = JSON.stringify(t);
  if (j === wyslane) return;
  wyslane = j;
  wywolaj("widzet_stan", t).catch(() => {});
}
const zapisz = () => { pamietaj("widzet", ust); return wywolaj("widzet_ustaw", ust).catch((e) => dymek(String(e))); };

export const wlaczony = () => ust.wlaczony;
export function wlacz(tak) {
  ust.wlaczony = tak;
  return zapisz();
}
export const widac = (w) => { if (w) wyniki = []; };
export function zakonczone(z, m) {
  if (!m.anulowane) wyniki.push({ nazwa: z.nazwa, stan: z.stan, uwagi: z.uwagi });
}
export function start() {
  for (const t of ["postep", "czeka"]) Silnik.on(t, () => wyslij(false));
  for (const t of ["koniec", "przejete", "przerwane", "podjete", "zawieszone", "przerwa", "plan", "stop"]) Silnik.on(t, () => wyslij(true));
  sluchaj("widzet_miejsce", (x) => { ust.x = x; pamietaj("widzet", ust); });
  sluchaj("widzet_wylaczony", () => { ust.wlaczony = false; pamietaj("widzet", ust); });
  zapisz();
}
export const zmiana = () => wyslij(true);
