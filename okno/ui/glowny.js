// Spina całość: pasek akcji, upuszczanie, wywołania z Eksploratora, skróty, awarie silnika.
import { $, el, przycisk, dymek, toArchiwum, toSzw, folderPliku, nazwaPliku, bezDalszychTomow, pozycji, archiwow, odmiana, przypomnij, pamietaj } from "./pomoc.js";
import { Silnik, wywolaj, sluchaj, naUpuszczenie } from "./most.js";
import * as Eks from "./eksplorator.js";
import * as Zad from "./zadania.js";
import { oknoPakowania, dolozPliki } from "./ustawienia.js";
import { oknoRozpakuj, dolozArchiwa, wyslijRozpakowanie } from "./rozpakuj.js";
import { zapytajO, otwarte, FILTR_ARCHIWA } from "./okienka.js";
import { oknoKluczy } from "./klucze.js";
import { oknoProgramu } from "./program.js";
import { oknoHarmonogramu, uruchomTeraz, sprawdzNieudane } from "./harmonogram.js";
import * as Uklad from "./uklad.js";
import * as Przerwa from "./przerwa.js";
import * as Widzet from "./widzet.js";

// ---------- działania ----------

async function zaznaczoneAlboWybierz(filtr, wybor) {
  const s = Eks.sciezkiZaznaczone().filter(filtr);
  if (s.length) return s;
  const m = Eks.gdzie();
  return wywolaj("wybierz", { wybor: { folder: m.typ === "dysk" ? m.sciezka : "", nazwa: "", filtry: [], rodzaj: "pliki", ...wybor } });
}
const sprawdz = (pliki, dostep = {}) => bezDalszychTomow(pliki).forEach((a) => Zad.zlec({ rodzaj: "sprawdz", nazwa: nazwaPliku(a), uklad: { typ: "sprawdz", archiwum: a }, cmd: { cmd: "sprawdz", archiwum: a, ...dostep } }));

async function rozpakujAkcja(rodzaj) {
  const arch = Eks.otwarteArchiwum();
  if (Eks.gdzie().typ === "arch" && arch) {
    const w = Eks.wybraneWArchiwum();
    const z = Eks.zaznaczenie().length;
    if (z && !w.length) return dymek("Zaznaczony folder jest pusty.");
    return oknoRozpakuj([arch.plik], { wybrane: z ? w : null, dostep: arch.dostep, rodzaj });
  }
  const p = await zaznaczoneAlboWybierz(toArchiwum, { tytul: "Wybierz archiwa", filtry: FILTR_ARCHIWA });
  if (p.length) oknoRozpakuj(p, { rodzaj });
}
async function pakujAkcja(rodzaj) {
  if (Eks.gdzie().typ === "arch") return dymek("Wewnątrz archiwum nie można pakować. Przejdź do folderu na dysku.");
  const p = await zaznaczoneAlboWybierz(() => true, { tytul: rodzaj === "spakuj" ? "Wybierz pliki do spakowania" : "Wybierz pliki do zaszyfrowania" });
  if (p.length) oknoPakowania(p, { rodzaj });
}
const AKCJE = {
  spakuj: () => pakujAkcja("spakuj"),
  zaszyfruj: () => pakujAkcja("zaszyfruj"),
  rozpakuj: () => rozpakujAkcja("rozpakuj"),
  odszyfruj: () => rozpakujAkcja("odszyfruj"),
  sprawdz: async () => {
    const arch = Eks.otwarteArchiwum();
    if (arch) return sprawdz([arch.plik], arch.dostep);
    sprawdz(await zaznaczoneAlboWybierz(toArchiwum, { tytul: "Wybierz archiwa do sprawdzenia", filtry: FILTR_ARCHIWA }));
  },
  klucze: () => oknoKluczy(Eks.otwarteArchiwum()?.plik && toSzw(Eks.otwarteArchiwum().plik) ? Eks.otwarteArchiwum().plik : Eks.sciezkiZaznaczone().find(toSzw) || ""),
  harmonogram: oknoHarmonogramu,
  program: oknoProgramu,
};
document.querySelectorAll("[data-akcja]").forEach((b) => b.addEventListener("click", () => uruchom(b.dataset.akcja)));
function uruchom(a) {
  if (otwarte()) return;
  Promise.resolve(AKCJE[a]()).catch((e) => dymek(e?.tekst || String(e)));
}

/** Podświetla działania pasujące do zaznaczenia. */
function dopasujPasek() {
  const wArch = Eks.gdzie().typ === "arch";
  const s = Eks.sciezkiZaznaczone();
  const maArch = wArch || s.some(toArchiwum);
  const g = { spakuj: !wArch && s.length > 0 && !s.every(toArchiwum), zaszyfruj: false, rozpakuj: maArch, odszyfruj: wArch && Object.keys(Eks.otwarteArchiwum()?.dostep || {}).length > 0, sprawdz: false };
  for (const b of $("akcje").children) b.classList.toggle("gotowy", !!g[b.dataset.akcja]);
}
function menu() {
  const wArch = Eks.gdzie().typ === "arch";
  const s = Eks.sciezkiZaznaczone();
  const m = [["strzalka", "Otwórz", Eks.otworzZaznaczony]];
  if (Eks.gdzie().typ === "komputer") return m;
  if (wArch) return [...m, ["rozpakuj", "Rozpakuj zaznaczone…", AKCJE.rozpakuj]];
  if (s.some(toArchiwum)) m.push(["rozpakuj", "Rozpakuj…", AKCJE.rozpakuj], ["sprawdz", "Sprawdź i napraw", AKCJE.sprawdz]);
  m.push(["spakuj", "Spakuj…", AKCJE.spakuj], ["zaszyfruj", "Zaszyfruj…", AKCJE.zaszyfruj]);
  if (s.some(toSzw)) m.push(["klucze", "Zamki archiwum…", AKCJE.klucze]);
  m.push(["folder", "Pokaż w Eksploratorze", () => wywolaj("pokaz_w_folderze", { sciezka: s[0] }).catch((e) => dymek(String(e)))]);
  return m;
}

// ---------- upuszczanie ----------

let wlasne = false; // pliki przeciągane z naszej listy nie wracają do nas
async function przeciagnij(sciezki) {
  wlasne = true;
  try { await wywolaj("przeciagnij", { sciezki }); } catch (e) { dymek(String(e)); }
  setTimeout(() => (wlasne = false), 300);
}
const zaslona = (tekst) => { $("upuszczanie").hidden = !tekst; if (tekst) $("upuszczanie-tekst").textContent = tekst; };
function opisUpuszczenia(p) {
  const a = p.filter(toArchiwum).length;
  return a === p.length ? `Rozpakuj ${a === 1 ? "archiwum" : archiwow(a)}` : a === 0 ? `Spakuj ${pozycji(p.length)}` : `Upuść: ${archiwow(a)} i ${odmiana(p.length - a, "inny plik", "inne pliki", "innych plików")}`;
}
naUpuszczenie((z) => {
  if (z.type === "enter") zaslona(!wlasne && z.paths?.length ? opisUpuszczenia(z.paths) : "");
  else if (z.type === "leave") zaslona("");
  else if (z.type === "drop") {
    zaslona("");
    if (!wlasne && z.paths?.length) przyjmij(z.paths);
  }
});
async function przyjmij(pliki) {
  if (dolozArchiwa(pliki) || dolozPliki(pliki)) return;
  if (otwarte()) return dymek("Zamknij najpierw otwarte okienko.");
  // folder o nazwie „kopia.zip” nie jest archiwum
  const info = await wywolaj("informacje", { sciezki: pliki });
  const istn = info.filter((i) => i.istnieje);
  const arch = istn.filter((i) => !i.folder && toArchiwum(i.sciezka)).map((i) => i.sciezka);
  const reszta = istn.filter((i) => i.folder || !toArchiwum(i.sciezka)).map((i) => i.sciezka);
  if (!reszta.length && arch.length) return oknoRozpakuj(arch);
  if (reszta.length && !arch.length) return oknoPakowania(reszta);
  if (!arch.length) return dymek("Tych plików nie ma na dysku.");
  const co = await zapytajO("Co zrobić z upuszczonymi plikami?", `Są wśród nich ${archiwow(arch.length)} i ${odmiana(reszta.length, "inny element", "inne elementy", "innych elementów")}.`,
    [["Spakuj wszystko razem", "razem"], ["Tylko rozpakuj archiwa", "rozpakuj", "glowny"]]);
  if (co === "rozpakuj") oknoRozpakuj(arch);
  if (co === "razem") oknoPakowania([...arch, ...reszta]);
}
// strona nie może sama otworzyć upuszczonego pliku
for (const z of ["dragover", "drop"]) addEventListener(z, (e) => e.preventDefault());

// ---------- wywołania z Eksploratora ----------

let zebrane = [], zwloka = 0;
/** Eksplorator uruchamia program osobno dla każdego zaznaczonego pliku, więc zbieram je przez chwilę. */
async function odbierzAkcje() {
  zebrane.push(...(await wywolaj("pobierz_akcje")));
  if (!zebrane.length) return;
  clearTimeout(zwloka);
  zwloka = setTimeout(async () => {
    const grupy = new Map();
    for (const a of zebrane.splice(0)) grupy.set(a.akcja, [...(grupy.get(a.akcja) || []), ...a.pliki]);
    for (const [akcja, pliki] of grupy) await wykonajZEksploratora(akcja, [...new Set(pliki)]);
  }, 450);
}
async function wykonajZEksploratora(akcja, pliki) {
  const arch = pliki.filter(toArchiwum);
  if (akcja === "rozpakuj-tutaj") return wyslijRozpakowanie(arch, { wspolny: false, podfolder: false, kolizja: "nazwa", usun: false });
  if (akcja === "sprawdz") return sprawdz(arch);
  if (akcja === "") return Eks.otworzSciezke(pliki[0]);
  if (otwarte()) { if (!(akcja === "spakuj" ? dolozPliki(pliki) : akcja === "rozpakuj" && dolozArchiwa(pliki))) dymek("Dokończ najpierw otwarte okienko."); return; }
  if (akcja === "spakuj" || akcja === "zaszyfruj") return oknoPakowania(pliki, { rodzaj: akcja });
  if (arch.length) return oknoRozpakuj(arch, { rodzaj: akcja });
  dymek("To nie są archiwa, które umiem otworzyć.");
}

// ---------- ponawianie, awarie, zamykanie ----------

function ponow(z) {
  const u = z.uklad;
  if (otwarte()) return dymek("Dokończ najpierw otwarte okienko.");
  if (u.typ === "rozpakuj") return oknoRozpakuj(u.archiwa, { wybrane: u.wybrane, rodzaj: z.rodzaj, ustawienia: { wspolny: u.u.wspolny, folder: u.u.folder, podfolder: u.u.podfolder, kolizja: u.u.kolizja, ...("wewnetrzne" in u.u && { wewnetrzne: u.u.wewnetrzne }) } });
  if (u.typ === "harmonogram") return uruchomTeraz(u.wpis);
  if (u.typ === "sprawdz") return sprawdz([u.archiwum]);
  const roz = u.cel.slice(folderPliku(u.cel).length).replace(/^\\/, "").replace(/(\.tar)?\.[^.]+$/, "");
  oknoPakowania(u.wejscie, { rodzaj: u.typ, ustawienia: u.u, cel: { folder: folderPliku(u.cel), nazwa: roz } });
}

function baner(tekst, dzialanie) {
  const b = $("baner");
  b.hidden = !tekst;
  b.replaceChildren(...(tekst ? [el("span", {}, tekst), ...(dzialanie ? [dzialanie] : []), przycisk("Zamknij", () => baner(""), "maly")] : []));
}
Silnik.on("stop", async (m) => {
  // czytane od razu: przerwa.js zaraz wyzeruje ten stan
  const zamyka = Przerwa.zamykaSie();
  const n = Zad.osieroc();
  Zad.widocznosc(widac);
  const powod = m.szczegoly ? " Szczegóły: " + m.szczegoly.split("\n").pop().slice(0, 300) : "";
  const recznie = przycisk("Uruchom ponownie", () => { baner(""); Silnik.uruchom().catch((e) => baner(String(e), recznie)); }, "maly");
  if (m.nieRuszyl) return baner(m.szczegoly, recznie);
  if (zamyka) return baner("Silnik zatrzymał się, bo komputer się wyłącza. Postęp zadań jest zapisany.", recznie);
  if (m.samoczynnie) {
    try {
      await Silnik.uruchom();
      return baner(`Silnik przestał działać i został uruchomiony ponownie.${n ? " Wraca do przerwanych zadań." : ""}${powod}`);
    } catch (e) {
      return baner(String(e), recznie);
    }
  }
  baner(`Silnik przestał działać${m.kod !== null && m.kod !== undefined ? " (kod " + m.kod + ")" : ""}.${powod}`, recznie);
});

// zadania po poprzednim silniku: po awarii, wyłączeniu komputera albo przerwie
Silnik.on("gotowy", () => Silnik.wyslij({ cmd: "przejmij" }).catch(() => {}));
Silnik.on("blad", (m) => dymek(String(m.blad || "Silnik nie zrozumiał polecenia.")));

sluchaj("zamykanie", async () => {
  const n = Przerwa.zapisana() || !Silnik.dziala ? 0 : Zad.trwa().length;
  const wyl = Przerwa.wylaczenieWPlanie(), godzina = Zad.trwa().length ? Przerwa.godzinaWPlanie() : "";
  if (!n && !wyl && !godzina) return wywolaj("zamknij");
  if (!n && !wyl) return (await zapytajO("Zamknąć program przed czasem?", godzina, [["Zamknij program", true], ["Wróć", null, "glowny"]])) && wywolaj("zamknij");
  if (!n) return (await zapytajO("Komputer się nie wyłączy", "Zamknięcie okna odwołuje zaplanowane wyłączenie komputera.", [["Zamknij program", true], ["Wróć", null, "glowny"]])) && wywolaj("zamknij");
  // zadania bez hasła silnik już oddał, więc w tle nikt ich nie dokończy
  const h = Zad.trwa().filter((z) => z.haslo).length;
  const bezHasla = h ? ` ${odmiana(h, "zadanie czeka na hasło i nie zostanie wykonane", "zadania czekają na hasło i nie zostaną wykonane", "zadań czeka na hasło i nie zostanie wykonanych")}.` : "";
  const stoi = Zad.niedokonczone().length - Zad.trwa().length;
  const zPrzerwanymi = stoi ? ` „Anuluj zadania” obejmie też ${odmiana(stoi, "przerwane zadanie", "przerwane zadania", "przerwanych zadań")} z zapisanym postępem.` : "";
  const co = await zapytajO("Zadania jeszcze trwają", `${odmiana(n, "zadanie nie jest skończone", "zadania nie są skończone", "zadań nie jest skończonych")}. Po zamknięciu okna silnik może dokończyć je w tle, bez okna z postępem. Wstrzymane zadania zostaną wznowione. Możesz też przerwać pracę: program zapisze postęp i wróci do niej przy następnym uruchomieniu.${bezHasla}${zPrzerwanymi}${wyl ? " Zamknięcie okna odwołuje zaplanowane wyłączenie komputera." : godzina ? " " + godzina : ""}`,
    [["Wróć", null], ["Anuluj zadania i zamknij", "anuluj"], ["Przerwij, wznów później", "przerwij"], ["Dokończ w tle", "tlo", "glowny"]], "szersze");
  if (!co) return;
  if (co === "przerwij") {
    dymek("Zapisuję postęp zadań…", 8000);
    if (!(await Przerwa.przerwijIPoczekaj())) return dymek("Zadania jeszcze się nie zatrzymały. Spróbuj zamknąć program za chwilę.", 8000);
  } else if (co === "anuluj") await Zad.anulujWszystkie();
  // wstrzymane zadanie bez okna wisiałoby bez końca
  else for (const z of Zad.trwa()) if (z.stan === "pauza") await Silnik.wyslij({ cmd: "wznow", id: z.id }).catch(() => {});
  wywolaj("zamknij");
});

// ---------- widok ----------

let widac = true;
const zmianaWidoku = (w) => { widac = w; Zad.widocznosc(w); Widzet.widac(w); if (w) Eks.odswiezDyski(); };
sluchaj("widocznosc", (w) => zmianaWidoku(w && !document.hidden));
document.addEventListener("visibilitychange", () => zmianaWidoku(!document.hidden));

function pasekZadan(na) {
  const u = $("uklad");
  const pokaz = na ?? u.classList.contains("bez-zadan");
  u.classList.toggle("bez-zadan", !pokaz);
  $("przelacz-zadania").setAttribute("aria-expanded", String(pokaz));
  Uklad.przelicz();
}
$("przelacz-zadania").onclick = () => { pasekZadan(); pamietaj("zadania", !$("uklad").classList.contains("bez-zadan")); };

addEventListener("keydown", (e) => {
  const k = e.key.toLowerCase();
  // skróty przeglądarki, które w programie nie mają sensu
  if ((e.ctrlKey && ["r", "p", "f", "j", "g", "s", "u"].includes(k)) || k === "f5" || k === "f3" || k === "f7") e.preventDefault();
  if (otwarte()) return;
  if (e.ctrlKey && k === "p") uruchom("spakuj");
  else if (e.ctrlKey && k === "e") uruchom("rozpakuj");
  else if ((e.ctrlKey && k === "f") || k === "f3") { $("szukaj").focus(); $("szukaj").select(); }
  else if ((e.ctrlKey && k === "l") || (e.altKey && k === "d")) Eks.edytujSciezke();
  else if (e.ctrlKey && k === "j") $("przelacz-zadania").click();
  else if (k === "f5" || (e.ctrlKey && k === "r")) Eks.odswiez();
  else if (e.altKey && k === "arrowleft") Eks.wstecz();
  else if (e.altKey && k === "arrowright") Eks.dalej();
  else if (e.altKey && k === "arrowup") Eks.wyzej();
  else return;
  e.preventDefault();
});
// boczne przyciski myszy
addEventListener("mouseup", (e) => { if (otwarte()) return; if (e.button === 3) Eks.wstecz(); if (e.button === 4) Eks.dalej(); });
addEventListener("contextmenu", (e) => { if (!e.target.matches("input")) e.preventDefault(); });

// ---------- start ----------

Uklad.start();
pasekZadan(przypomnij("zadania", true));
Przerwa.start({ zapisuje: Zad.liczone, odPoczatku: Zad.odPoczatku, poZmianie: Zad.ile });
await Zad.start({
  // w przerwie postęp jest na dysku, a planowanego wyłączenia zamknięte okno by nie dopilnowało
  pilnuj: (n, przycisk) => (przycisk ? !Przerwa.trwaPrzerwa() && n : (Przerwa.zapisana() || !Silnik.dziala ? 0 : n) + (Przerwa.wylaczenieWPlanie() || !!Zad.trwa().length && !!Przerwa.godzinaWPlanie())),
  naKoniec: (z, m) => {
    if (!widac) Widzet.zakonczone(z, m);
    const w = m.wynik || {};
    if (m.ok) {
      Eks.odswiezGdy(z.rodzaj === "rozpakuj" || z.rodzaj === "odszyfruj" ? folderPliku(w.folder || z.cmd.cel) : folderPliku(w.plik || z.cmd.cel || ""));
      if (w.zrodla_usuniete) new Set(z.cmd.wejscie.map(folderPliku)).forEach(Eks.odswiezGdy);
      if (z.cmd.archiwum) Eks.odswiezGdy(w.archiwum_usuniete ? folderPliku(z.cmd.archiwum) : "");
    }
    Eks.odswiezDyski();
    if ($("uklad").classList.contains("bez-zadan")) dymek(m.ok ? `Gotowe: ${z.nazwa}` : m.anulowane ? `Anulowano: ${z.nazwa}` : `Błąd: ${z.nazwa}. Szczegóły w panelu zadań.`);
  },
  ponownie: ponow,
});
Widzet.start();
await Eks.start({ naZmiane: dopasujPasek, menuKontekstowe: menu, naPrzeciaganie: przeciagnij });
wywolaj("pokaz_okno");
setInterval(() => widac && Eks.odswiezDyski(), 5000);
await Silnik.polacz();
sluchaj("akcja", odbierzAkcje);
odbierzAkcje();
sprawdzNieudane((t) => baner(t, przycisk("Pokaż", () => { baner(""); uruchom("harmonogram"); }, "maly")));
