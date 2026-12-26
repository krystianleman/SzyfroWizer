// Ustawienia programu: skojarzenia plików i menu Eksploratora.
import { el, przycisk, dymek } from "./pomoc.js";
import { Silnik, wywolaj } from "./most.js";
import { okienko } from "./okienka.js";
import { oknoApi } from "./api.js";
import { przywroc } from "./uklad.js";
import * as Widzet from "./widzet.js";

export async function oknoProgramu() {
  const tresc = el("div", { class: "d-tresc" }, el("p", {}, "Czytam ustawienia Windows…"));
  okienko({ tytul: "Ustawienia programu", klasa: "", zawartosc: tresc, dol: null });
  const okno_exe = await wywolaj("sciezka_programu");
  const wczytaj = async () => {
    try {
      const w = await Silnik.zapytaj({ cmd: "skojarzenia" });
      rysuj(Array.isArray(w) ? w : w.skojarzenia || w.lista || [], w.menu);
    } catch (e) {
      tresc.replaceChildren(el("p", { class: "blad-pola" }, "Nie udało się odczytać skojarzeń: " + e.tekst));
    }
  };
  const wykonaj = async (cmd, udane) => {
    try { await Silnik.zapytaj(cmd); dymek(udane); } catch (e) { dymek(e.tekst); }
    wczytaj();
  };
  const rysuj = (lista, menu) => {
    const pola = lista.map((s) => {
      const p = el("input", { type: "checkbox", checked: !!s.nasze, value: s.rozszerzenie });
      return [p, el("label", { class: "wybor" }, p, el("span", {}, "." + String(s.rozszerzenie).replace(/^\./, ""), s.inny_program && !s.nasze && el("small", {}, "teraz: " + s.inny_program)))];
    });
    tresc.replaceChildren(
      el("div", {}, el("p", { class: "etykieta" }, "Otwieraj podwójnym kliknięciem w SzyfroWizerze"), el("div", { class: "siatka" }, pola.map((p) => p[1])),
        el("p", { class: "pomoc" }, "Jeśli rozszerzenie ma już inny program domyślny, Windows może poprosić o potwierdzenie przy pierwszym otwarciu pliku.")),
      el("div", { class: "karta-dol" }, przycisk("Zapisz skojarzenia", () => wykonaj({ cmd: "skojarz", okno_exe, rozszerzenia: pola.filter((p) => p[0].checked).map((p) => p[0].value) }, "Skojarzenia zapisane"), "glowny")),
      el("div", {}, el("p", { class: "etykieta" }, "Menu prawego przycisku w Eksploratorze"),
        el("p", { class: "pomoc" }, "Spakuj, Rozpakuj tutaj, Rozpakuj do folderu, Zaszyfruj, Odszyfruj, Sprawdź i napraw." + (menu === true ? " Teraz włączone." : menu === false ? " Teraz wyłączone." : "")),
        el("div", { class: "karta-dol" }, przycisk("Włącz menu", () => wykonaj({ cmd: "menu", okno_exe, wlacz: true }, "Menu włączone")), przycisk("Wyłącz menu", () => wykonaj({ cmd: "menu", okno_exe, wlacz: false }, "Menu wyłączone")))),
      el("div", {}, el("p", { class: "etykieta" }, "Cofnij wszystko"), el("p", { class: "pomoc" }, "Usuwa wszystkie wpisy programu w Windows i przywraca poprzednie programy."),
        el("div", { class: "karta-dol" }, przycisk("Przywróć poprzednie", () => wykonaj({ cmd: "odkojarz" }, "Poprzednie ustawienia przywrócone")))),
      el("div", {}, el("p", { class: "etykieta" }, "Widżet na pasku zadań"),
        el("label", { class: "wybor" }, el("input", { type: "checkbox", checked: Widzet.wlaczony(), onchange: (e) => Widzet.wlacz(e.target.checked) }), el("span", {}, "Minimalizuj okno do widżetu z postępem, gdy trwają zadania")),
        el("p", { class: "pomoc" }, "Widżet staje na wolnym miejscu paska zadań Windows. Możesz go przeciągnąć w lewo lub w prawo. Kliknięcie otwiera okno programu.")),
      el("div", {}, el("p", { class: "etykieta" }, "Układ okna"), el("p", { class: "pomoc" }, "Sekcje Foldery, Obciążenie i Zadania przeciągniesz za ich nagłówki na lewo, na prawo albo na dół. Granice między nimi też można przesuwać."),
        el("div", { class: "karta-dol" }, przycisk("Przywróć układ", () => { przywroc(); dymek("Układ okna przywrócony"); }))),
      el("div", {}, el("p", { class: "etykieta" }, "API dla AI"), el("p", { class: "pomoc" }, "Claude i inne programy AI mogą pakować, rozpakowywać i sprawdzać archiwa przez SzyfroWizera, bez okna albo w tym oknie."),
        el("div", { class: "karta-dol" }, przycisk("Podłącz i ustaw zgody", oknoApi))),
      el("div", {}, el("p", { class: "etykieta" }, "Dziennik błędów"), el("p", { class: "pomoc" }, "Program zapisuje w nim każdy błąd, awarię i pominięty plik. Są tam nazwy plików, nie ma haseł ani kluczy."),
        el("div", { class: "karta-dol" }, przycisk("Otwórz dziennik", () => wywolaj("dziennik_otworz").catch((e) => dymek(String(e)))))),
      el("p", { class: "pomoc" }, "SzyfroWizer " + (Silnik.wersja || "")));
  };
  wczytaj();
}
