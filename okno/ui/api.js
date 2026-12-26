// API dla Claude i innych programów AI: gotowe wpisy do podłączenia i zgody użytkownika.
import { el, przycisk, dymek } from "./pomoc.js";
import { wywolaj } from "./most.js";
import { okienko } from "./okienka.js";

const ZGODY = [
  ["okno", "Sterowanie tym oknem", "Zadania zlecone przez AI pojawiają się na liście obok twoich."],
  ["kosz", "Przenoszenie plików źródłowych do Kosza", "Po udanej pracy i sprawdzeniu archiwum."],
  ["nadpisywanie", "Nadpisywanie istniejących plików", null],
  ["usuwanie", "Usuwanie zamków, haseł i harmonogramów", "Także zmiana hasła archiwum i klucza tego komputera."],
  ["wylaczanie", "Wyłączanie komputera", null],
];

export async function oknoApi() {
  const s = await wywolaj("api_stan");
  const zgody = { ...s.zgody };
  const kopiuj = async (tekst) => {
    try { await navigator.clipboard.writeText(tekst); dymek("Skopiowano"); } catch { dymek("Nie udało się skopiować. Zaznacz tekst i użyj Ctrl+C."); }
  };
  const wpis = (tytul, opis, tekst) => el("div", {}, el("p", { class: "etykieta" }, tytul), opis && el("p", { class: "pomoc" }, opis),
    el("pre", { class: "do-kopiowania", tabindex: 0 }, tekst), el("div", { class: "karta-dol" }, przycisk("Kopiuj", () => kopiuj(tekst), "maly")));
  const zgoda = ([k, tekst, pomoc]) => {
    const p = el("input", { type: "checkbox", checked: !!zgody[k], onchange: async () => {
      zgody[k] = p.checked;
      try { await wywolaj("api_ustaw", { zgody: { ...zgody } }); } catch (e) { zgody[k] = p.checked = !p.checked; dymek(String(e)); }
    } });
    return el("label", { class: "wybor" }, p, el("span", {}, tekst, pomoc && el("small", {}, pomoc)));
  };
  okienko({ tytul: "API dla AI", klasa: "", dol: null, zawartosc: el("div", { class: "d-tresc" },
    el("div", {}, el("p", { class: "etykieta" }, "Na co pozwalasz"), ZGODY.map(zgoda),
      el("p", { class: "pomoc" }, "Przy rzeczach nieodwracalnych AI musi i tak zapytać cię o zgodę za każdym razem. Zapisanych haseł nigdy nie odczyta, zobaczy tylko ich nazwy.")),
    wpis("Claude Code", "Wklej w terminalu:", s.polecenie),
    wpis("Claude Desktop i inne programy z MCP", "Dopisz do pliku ustawień MCP tego programu:", s.wpis),
    wpis("Program bez MCP", "To polecenie wypisuje pełny opis narzędzi dla AI:", s.bez_mcp)) });
}
