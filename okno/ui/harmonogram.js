// Automatyczna archiwizacja: spis zadań, ostatnie wyniki, uruchamianie na żądanie.
import { el, przycisk, dymek, bajty, czas, data, nazwaPliku, polacz, pozycji, przypomnij, pamietaj } from "./pomoc.js";
import { Silnik, wywolaj } from "./most.js";
import { okienko, zapytajO } from "./okienka.js";
import { oknoPakowania, nazwijSzyfr } from "./ustawienia.js";
import { opisTerminu } from "./termin.js";
import { zlec, trwa } from "./zadania.js";

const wczytaj = async () => (await Silnik.zapytaj({ cmd: "harmonogram_lista" })).wpisy || [];
const terminu = (iso) => (iso ? iso.slice(8, 10) + "." + iso.slice(5, 7) + "." + iso.slice(0, 4) + " " + iso.slice(11, 16) : "");

export function uruchomTeraz(w) {
  if (trwa().some((z) => z.cmd.hid === w.id)) return dymek("To zadanie już trwa.");
  zlec({ rodzaj: "harmonogram", nazwa: w.nazwa, uklad: { typ: "harmonogram", wpis: { id: w.id, nazwa: w.nazwa } }, cmd: { cmd: "harmonogram_uruchom", hid: w.id } });
}

function opisWyniku(p) {
  if (!p) return el("p", { class: "pomoc" }, "Jeszcze nie działało.");
  const kiedy = data(p.kiedy);
  if (p.stan === "ok") return el("p", { class: "dobrze" }, `Ostatnio ${kiedy}: ${bajty(p.rozmiar)} w ${czas(p.sekundy)}, test odczytu udany.`);
  if (p.stan === "niepelne") return el("p", { class: "uwaga" }, `Ostatnio ${kiedy}: niepełne archiwum, ${p.opis}.`);
  if (p.stan === "anulowane") return el("p", { class: "uwaga" }, `Ostatnio ${kiedy}: anulowane, poprzednie archiwum zostało.`);
  return el("p", { class: "zle" }, `Ostatnio ${kiedy}: nie udało się. ${p.opis}`);
}

export async function oknoHarmonogramu() {
  const tresc = el("div", { class: "d-tresc" }, el("p", {}, "Czytam harmonogram…"));
  const nowe = przycisk("Nowe zadanie…", () => edytuj({}), "glowny");
  const d = okienko({ tytul: "Automatyczna archiwizacja", zawartosc: tresc, dol: el("div", { class: "d-dol" }, el("div", { class: "lewo" }), przycisk("Zamknij", () => d.zamknij()), nowe) });

  async function edytuj(w) {
    let pliki = w.wejscie;
    if (!pliki) {
      const co = await zapytajO("Co archiwizować?", "Możesz wskazać cały folder albo wybrane pliki. Kolejne da się dołożyć, upuszczając je na okno.", [["Pliki…", "pliki"], ["Folder…", "folder", "glowny"]]);
      if (!co) return;
      pliki = await wywolaj("wybierz", { wybor: { rodzaj: co, tytul: "Wybierz to, co ma być archiwizowane", folder: "", nazwa: "", filtry: [] } });
      if (!pliki.length) return;
    }
    d.zamknij();
    const roz = w.plik ? w.plik.slice(nazwaBez(w.plik).length) : "";
    oknoPakowania(pliki, { plan: w, ustawienia: w.ustawienia || { zamykanie: "klucz" }, cel: w.plik ? { folder: w.cel, nazwa: w.plik.slice(0, w.plik.length - roz.length) } : null, poPlanie: () => oknoHarmonogramu() }).catch((e) => dymek(e?.tekst || String(e)));
  }
  const wykonaj = async (cmd) => {
    try { await Silnik.zapytaj(cmd); } catch (e) { dymek(e.tekst); }
    odswiez();
  };
  async function usun(w) {
    if (await zapytajO("Usunąć zadanie?", `Zadanie „${w.nazwa}” przestanie się wykonywać. Gotowe archiwa zostaną na dysku.`, [["Anuluj", false], ["Usuń zadanie", true, "glowny"]])) wykonaj({ cmd: "harmonogram_usun", hid: w.id });
  }
  function karta(w) {
    const h = w.historia || [], szyfr = w.ustawienia?.szyfr;
    return el("li", { class: "plan" + (w.wlaczone ? "" : " wylaczony") },
      el("div", { class: "plan-gora" }, el("b", {}, w.nazwa), el("span", {}, w.wlaczone ? (w.nastepny ? "następnie " + terminu(w.nastepny) : "") : "wyłączone")),
      el("p", { class: "sciezka-tekst" }, w.wejscie.length === 1 ? w.wejscie[0] : `${nazwaPliku(w.wejscie[0])} i inne (${pozycji(w.wejscie.length)})`, " → ", polacz(w.cel, w.plik)),
      el("p", { class: "pomoc" }, [opisTerminu(w.kiedy), w.zostaw ? `trzyma ${w.zostaw} ostatnich` : "nadpisuje poprzednie", "poziom " + (w.ustawienia?.poziom ?? 6), szyfr ? nazwijSzyfr(szyfr) : "bez szyfrowania"].join(", ")),
      !w.w_systemie && el("p", { class: "nota zla" }, "Tego zadania nie ma w Harmonogramie Windows, więc samo się nie uruchomi. Wyłącz je i włącz ponownie."),
      opisWyniku(h.at(-1)),
      h.length > 1 && el("details", {}, el("summary", {}, "Wcześniejsze uruchomienia"), el("ul", {}, h.slice(0, -1).reverse().map((p) => el("li", {}, `${data(p.kiedy)}: ${{ ok: "udane, " + bajty(p.rozmiar), niepelne: "niepełne", anulowane: "anulowane" }[p.stan] || "błąd, " + p.opis}`)))),
      el("div", { class: "karta-dol" }, przycisk("Uruchom teraz", () => { uruchomTeraz(w); d.zamknij(); }, "maly"), przycisk("Zmień…", () => edytuj(w), "maly"),
        przycisk(w.wlaczone ? "Wyłącz" : "Włącz", () => wykonaj({ cmd: "harmonogram_wlacz", hid: w.id, wlacz: !w.wlaczone }), "maly"), przycisk("Usuń", () => usun(w), "maly")));
  }
  async function odswiez() {
    try {
      const l = await wczytaj();
      tresc.replaceChildren(l.length ? el("ul", { class: "plany" }, l.map(karta)) : el("p", {}, "Program może sam archiwizować wybrane pliki codziennie, co tydzień albo co miesiąc. Nie ma jeszcze żadnego zadania."));
    } catch (e) {
      tresc.replaceChildren(el("p", { class: "blad-pola" }, "Nie udało się odczytać harmonogramu: " + (e.tekst || e)));
    }
  }
  await odswiez();
  if (d.okno.isConnected && !document.querySelector("dialog[open] .d-dol :focus")) nowe.focus();
}
const nazwaBez = (n) => n.replace(/(\.tar)?\.[^.]+$/, "");

/** Przy starcie: nieudana kopia w tle nie może przejść niezauważona. Każde niepowodzenie zgłaszane raz. */
export async function sprawdzNieudane(pokaz) {
  const l = await wczytaj().catch(() => []);
  const widziane = przypomnij("harmonogram", 0);
  const zle = l.filter((w) => w.wlaczone && (!w.w_systemie || (["blad", "niepelne"].includes(w.historia?.at(-1)?.stan) && w.historia.at(-1).kiedy > widziane)));
  if (!zle.length) return;
  pamietaj("harmonogram", Math.max(widziane, ...zle.map((w) => w.historia?.at(-1)?.kiedy || 0)));
  pokaz(zle.length === 1 ? `Automatyczna archiwizacja „${zle[0].nazwa}” wymaga uwagi.` : `Zadania automatycznej archiwizacji, które wymagają uwagi: ${zle.length}.`);
}
