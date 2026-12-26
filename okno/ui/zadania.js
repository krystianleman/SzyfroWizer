// Dolny pasek zadań: karty, kolejność, obciążenie komputera.
import { $, el, ikona, przycisk, bajty, czas, godzinaZa, plikow, archiwow, toSzw, nazwaPliku, folderPliku, dymek, odmiana } from "./pomoc.js";
import { Silnik, wywolaj, bezZnacznika } from "./most.js";
import { zapytajOHaslo, otwarte } from "./okienka.js";

const zadania = new Map(); // id -> zadanie
let naKoniec = () => {};
let ponownie = () => {};
const NAZWY = { spakuj: "Pakowanie", zaszyfruj: "Szyfrowanie", rozpakuj: "Rozpakowanie", odszyfruj: "Odszyfrowanie", sprawdz: "Sprawdzanie", napraw: "Naprawa", harmonogram: "Archiwizacja" };
/** `stoi`: silnik przerwał zadanie i czeka na dysk albo na decyzję. Ma zapisany postęp, więc zamknięcie okna mu nie szkodzi. */
const CZYNNE = ["czeka", "trwa", "pauza", "stoi"];
const czynna = (z) => CZYNNE.includes(z.stan);

export const trwa = () => [...zadania.values()].filter((z) => czynna(z) && z.stan !== "stoi");
/** Czy coś się jeszcze liczy (w przerwie: zanim ostatnie zadanie zapisze postęp). */
export const liczone = () => trwa().some((z) => z.stan === "trwa" || z.stan === "pauza" && z.procent !== undefined && !z.zawieszone);
/** Zadania, do których silnik jeszcze wróci, razem z przerwanymi: ich pliki docelowe są zajęte. */
export const niedokonczone = () => [...zadania.values()].filter(czynna);
/** Czy w przerwie stoi zadanie, które po wznowieniu zacznie się od początku. */
export const odPoczatku = () => trwa().some((z) => z.odPoczatku);
const anulowaneBezSilnika = new Set();
export const wszystkieZadania = () => [...zadania.values()];

const bezHasel = ({ haslo, haslo_klucza, ...reszta }) => reszta;

/** Zleca zadanie silnikowi. `cmd` z hasłami idzie od razu dalej, w karcie zostaje bez nich. */
export function zlec({ rodzaj, nazwa, cmd, uklad }) {
  const id = Silnik.noweId();
  const z = { id, nr: id, rodzaj, nazwa, cmd: bezHasel(cmd), uklad, stan: "czeka", el: null, cz: {} };
  zadania.set(z.id, z);
  rysujKarte(z);
  $("trwajace").append(z.el);
  wyslij(z, cmd);
  ile();
  return z;
}
/** Zadanie zlecone oknu przez API (Claude albo inny program): karta jak każda inna, polecenie wysłało już okno. */
function zlecone({ id, karta: k }) {
  const z = { id, nr: id, api: k.api, rodzaj: k.rodzaj, nazwa: k.nazwa, cmd: k.cmd, uklad: k.uklad || undefined, stan: "czeka", el: null, cz: {} };
  zadania.set(id, z);
  rysujKarte(z);
  $("trwajace").append(z.el);
  ile();
}
/** Pauza i wznowienie z zewnątrz: karta ma pokazywać to samo co po kliknięciu. */
function sterowane({ id, cmd }) {
  const z = zadania.get(id);
  if (!z || !czynna(z) || z.stan === "stoi") return;
  z.stan = cmd === "pauza" ? "pauza" : z.procent === undefined ? "czeka" : "trwa";
  z.cz.p1.textContent = opisCzasu(z);
  stanKarty(z);
  if (z.stan === "trwa") z.cz.etap.textContent = NAZWY[z.rodzaj];
}
function wyslij(z, cmd) {
  // opis karty wraca od silnika, gdy zadanie przetrwa ponowne uruchomienie programu
  const karta = { nr: z.id, api: z.api, rodzaj: z.rodzaj, nazwa: z.nazwa, uklad: z.uklad, cmd: z.cmd };
  Silnik.wyslij({ ...cmd, id: z.id, karta }).catch((e) => zakoncz(z, { ok: false, blad: String(e) }));
}

function rysujKarte(z) {
  const c = z.cz;
  c.uchwyt = el("button", { class: "uchwyt", type: "button", "aria-label": "Zmień kolejność: przeciągnij albo użyj strzałek", title: "Przeciągnij, żeby zmienić kolejność" }, ikona("uchwyt"));
  c.pauza = przycisk("", () => pauza(z), "maly");
  c.anuluj = przycisk("", () => anuluj(z), "maly");
  c.anuluj.append(ikona("zamknij"), "Anuluj");
  c.ster = el("div", { class: "karta-dol ster" }, c.pauza, c.anuluj);
  c.x = el("button", { type: "button", title: "Usuń z listy", "aria-label": "Usuń z listy", onclick: () => usun(z) }, ikona("zamknij"));
  c.tasma = el("i", {});
  c.pasek = el("div", { class: "tasma", role: "progressbar", "aria-valuemin": 0, "aria-valuemax": 100, "aria-label": NAZWY[z.rodzaj] + " " + z.nazwa }, c.tasma);
  c.etap = el("span", {});
  c.procent = el("span", {});
  c.opis = el("div", { class: "karta-opis" });
  c.p1 = el("p", {});
  c.p2 = el("p", {});
  c.p3 = el("p", { class: "plik-teraz" });
  c.opis.append(c.p1, c.p2, c.p3);
  c.dol = el("div", { class: "karta-dol" });
  z.el = el("li", { class: "karta" },
    el("div", { class: "karta-gora" }, c.uchwyt, ikona(z.rodzaj === "napraw" ? "sprawdz" : z.rodzaj), el("div", { class: "karta-nazwa" }, el("b", { title: z.nazwa }, z.nazwa)), c.x),
    (c.wEtapie = el("div", { class: "karta-etap" }, c.etap, c.procent)), c.pasek, c.opis, c.dol, c.ster);
  z.el._z = z;
  przeciaganieKarty(z);
  stanKarty(z);
}

function stanKarty(z) {
  const c = z.cz, czynne = czynna(z);
  z.el.classList.toggle("stoi", czynne && z.stan !== "trwa");
  z.el.classList.toggle("blad", z.stan === "blad");
  c.uchwyt.hidden = !czynne;
  c.ster.hidden = !czynne;
  c.x.hidden = czynne;
  c.pauza.hidden = !!z.haslo; // silnik nie ma już tego zadania
  c.pasek.hidden = c.wEtapie.hidden = !czynne;
  const p = z.stan === "pauza" || z.stan === "stoi";
  c.pauza.replaceChildren(ikona(p ? "wznow" : "pauza"), p ? "Wznów" : "Pauza");
  c.pauza.title = p ? "Wznów to zadanie" : "Wstrzymaj tylko to zadanie";
  if (z.stan === "czeka") c.etap.textContent = z.powod || "Czeka na swoją kolej";
  if (p) c.etap.textContent = z.stan === "stoi" ? "Przerwane" : "Wstrzymane";
}

const POWODY = { dysk: "Dysk jest odłączony. Zadanie ruszy samo, gdy wróci.", miejsce: "Zabrakło miejsca na dysku. Zwolnij miejsce i wznów zadanie.", awarie: "Program kilka razy zakończył się w trakcie tego zadania." };
/** Silnik zatrzymał zadanie i trzyma je na dysku. */
function stanelo(z, m) {
  if (!czynna(z)) return;
  z.stan = "stoi";
  z.cz.anuluj.disabled = z.cz.pauza.disabled = false;
  naTekst(z.cz.p1, POWODY[m.powod] || duza(bezZnacznika(m.blad)));
  naTekst(z.cz.p2, m.od_miejsca ? "Postęp jest zapisany." : "Po wznowieniu zacznie się od początku.");
  naTekst(z.cz.p3, POWODY[m.powod] ? bezZnacznika(m.blad) : "");
  z.cz.p3.title = z.cz.p3.textContent;
  stanKarty(z);
  ile();
}
function przestaw(z, id) {
  zadania.delete(z.id);
  z.id = id;
  zadania.set(id, z);
}
/** Zadania po silniku, który już nie działa: moje karty dostają nowy numer, a zadania z poprzedniego uruchomienia nowe karty. */
function przejete(m) {
  let nowe = 0;
  for (const t of m.zadania) {
    const k = t.karta || {};
    // anulowane, gdy silnik nie działał: na liście zadań jeszcze jest
    if (anulowaneBezSilnika.delete(k.nr)) { Silnik.wyslij({ cmd: "anuluj", id: t.id }).catch(() => {}); continue; }
    let z = [...zadania.values()].find((x) => czynna(x) && x.sierota && x.nr === k.nr);
    if (z) przestaw(z, t.id);
    else {
      const { cmd, archiwum, cel, wejscie, format } = t;
      const plik = archiwum || cel || wejscie?.[0] || "";
      z = { id: t.id, nr: k.nr || t.id, api: k.api, rodzaj: NAZWY[k.rodzaj] ? k.rodzaj : NAZWY[cmd] ? cmd : "spakuj", nazwa: String(k.nazwa || nazwaPliku(plik)), cmd: k.cmd || { cmd, archiwum, cel, wejscie, format }, uklad: k.uklad, stan: "czeka", el: null, cz: {} };
      zadania.set(z.id, z);
      rysujKarte(z);
      $("trwajace").append(z.el);
      nowe++;
    }
    z.sierota = z.haslo = false;
    // w przerwie silnik już o tym nie powie, a pierwszy postęp i tak to wyzeruje
    z.zawieszone = true;
    z.odPoczatku = !t.od_miejsca;
    z.stan = t.pauza ? "pauza" : "czeka";
    z.powod = t.od_miejsca ? "Wracam do przerwanej pracy" : "Zaczynam przerwane zadanie od początku";
    z.cz.anuluj.disabled = z.cz.pauza.disabled = false;
    stanKarty(z);
    if (t.stoi) stanelo(z, t.stoi);
  }
  // krótkich zadań i archiwizacji z harmonogramu silnik nie zapisuje
  for (const z of [...zadania.values()].filter((x) => x.sierota)) zakoncz(z, { ok: false, blad: PRZERWAL });
  ile();
  if (nowe) dymek(`Wracam do przerwanej pracy: ${odmiana(nowe, "zadanie", "zadania", "zadań")}.`, 7000);
}
const PRZERWAL = "Silnik przerwał pracę, zanim zadanie się skończyło.";

/** Jeden wiersz o czasie. W pauzie nie ma godziny końca, bo zależy od chwili wznowienia. */
function opisCzasu(z) {
  if (z.trwa === undefined) return "";
  const t = "Trwa " + czas(z.trwa), stoi = z.stan !== "trwa";
  if (z.zostalo === undefined) return stoi ? t : t + ", szacuję czas do końca…";
  const ile = z.zostalo < 1 ? "chwila" : "ok. " + czas(z.zostalo);
  return stoi ? `${t}, po wznowieniu ${ile}` : `${t}, ${z.zostalo < 1 ? "zostaje" : "zostało"} ${ile}, koniec ${godzinaZa(z.zostalo)}`;
}

const duza = (t) => t && t[0].toUpperCase() + t.slice(1);
const naTekst = (e, t) => { if (e.textContent !== t) e.textContent = t; };
function postep(m) {
  const z = zadania.get(m.id);
  if (!z || !czynna(z) || z.stan === "stoi") return;
  if (z.stan === "czeka") { z.stan = "trwa"; stanKarty(z); }
  z.zawieszone = z.odPoczatku = false;
  const c = z.cz;
  const p = m.wszystko > 0 ? Math.min(100, (m.zrobione / m.wszystko) * 100) : 0;
  z.procent = p;
  c.tasma.style.transform = `translateX(${p - 100}%)`;
  c.pasek.setAttribute("aria-valuenow", Math.round(p));
  if (z.stan !== "pauza") naTekst(c.etap, m.etap || NAZWY[z.rodzaj]);
  naTekst(c.procent, m.wszystko > 0 ? Math.floor(p) + "%" : "");
  (z.trwa = m.trwa), (z.zostalo = m.zostalo);
  naTekst(c.p1, opisCzasu(z));
  naTekst(c.p2, [m.szybkosc > 0 && z.stan !== "pauza" ? bajty(m.szybkosc) + "/s" : "", m.wszystko > 0 ? `${bajty(m.zrobione)} z ${bajty(m.wszystko)}` : "", m.wynik_dotad > 0 ? `wynik ${bajty(m.wynik_dotad)}` : "", m.waskie ? `ogranicza: ${m.waskie}` : ""].filter(Boolean).join(", "));
  naTekst(c.p3, m.plik || "");
  c.p3.title = m.plik || "";
}

function czeka(m) {
  const z = zadania.get(m.id);
  if (!z || !czynna(z) || z.stan === "stoi") return;
  z.powod = m.powod ? m.powod[0].toUpperCase() + m.powod.slice(1) : "";
  if (z.stan !== "pauza") z.stan = "czeka";
  stanKarty(z);
  if (!z.haslo) naTekst(z.cz.p1, opisCzasu(z));
}

function pauza(z) {
  if (!Silnik.dziala) return;
  if (z.stan === "stoi") return void Silnik.wyslij({ cmd: "wznow", id: z.id }).catch((e) => dymek(String(e)));
  const stop = z.stan !== "pauza";
  Silnik.wyslij({ cmd: stop ? "pauza" : "wznow", id: z.id }).catch((e) => dymek(String(e)));
  z.stan = stop ? "pauza" : z.procent === undefined ? "czeka" : "trwa";
  z.cz.p1.textContent = opisCzasu(z);
  stanKarty(z);
  if (!stop && z.stan === "trwa") z.cz.etap.textContent = NAZWY[z.rodzaj];
}
async function anuluj(z) {
  // po błędzie hasła silnik zakończył to zadanie i na „anuluj” nie odpowie
  if (z.haslo) return zakoncz(z, { ok: false, anulowane: true });
  // nowy silnik zna to zadanie pod innym numerem: anuluje je `przejete`
  if (z.sierota) { anulowaneBezSilnika.add(z.nr); return zakoncz(z, { ok: false, anulowane: true }); }
  z.cz.anuluj.disabled = z.cz.pauza.disabled = true;
  z.cz.etap.textContent = "Anuluję…";
  await Silnik.wyslij({ cmd: "anuluj", id: z.id }).catch(() => { zakoncz(z, { ok: false, anulowane: true }); });
}
export const anulujWszystkie = () => Promise.all(niedokonczone().map(anuluj));
function usun(z) {
  zadania.delete(z.id);
  z.el.remove();
  pustki();
}

// ---------- zakończenie ----------

function zakoncz(z, m) {
  if (!czynna(z)) return;
  z.haslo = z.sierota = false;
  if (!m.ok && m.haslo && Silnik.dziala) return potrzebneHaslo(z, m);
  z.stan = m.ok ? "ok" : m.anulowane ? "anulowane" : "blad";
  z.cz.anuluj.disabled = z.cz.pauza.disabled = false;
  z.cz.opis.replaceChildren();
  z.cz.dol.replaceChildren();
  $("zakonczone").prepend(z.el);
  const pisz = (klasa, ...t) => z.cz.opis.append(el("p", { class: klasa }, ...t));
  if (z.stan === "ok") wynik(z, m.wynik || {}, pisz);
  else if (z.stan === "anulowane") pisz("", NAZWY[z.rodzaj] + " anulowane.");
  else pisz("zle", bezZnacznika(m.blad));
  if (m.wynik?.haslo_domyslne) pisz("", `Otwarte hasłem domyślnym „${m.wynik.haslo_domyslne}”.`);
  if (z.stan !== "ok" && z.uklad) z.cz.dol.append(przycisk("Ponów", () => { usun(z); ponownie(z); }, "maly"));
  stanKarty(z);
  // udane karty nie rosną bez końca, błędy zostają do zamknięcia
  const udane = [...$("zakonczone").children].filter((k) => k._z.stan === "ok" && !k._z.uwagi);
  udane.slice(40).forEach((k) => usun(k._z));
  ile();
  naKoniec(z, m);
}

function wynik(z, w, pisz) {
  if (w.wznowione > 0) pisz("", `Wznowione po przerwie, ${bajty(w.wznowione)} wzięte z zapisanego postępu.`);
  const pokaz = (s, tekst = "Pokaż w folderze") => s && z.cz.dol.append(przycisk(tekst, () => wywolaj("pokaz_w_folderze", { sciezka: s }).catch((e) => dymek(String(e))), "maly"));
  const wCzasie = w.sekundy >= 0 ? " w " + czas(w.sekundy) : "";
  if (z.rodzaj === "spakuj" || z.rodzaj === "zaszyfruj") {
    const proc = w.przed > 0 ? Math.round((w.po / w.przed) * 100) : 100;
    pisz("", el("strong", {}, bajty(w.po)), z.rodzaj === "zaszyfruj" ? ` zaszyfrowane${wCzasie}` : ` z ${bajty(w.przed)} (${proc}%)${wCzasie}`);
    pisz("", [plikow(w.plikow || 0), w.duplikaty > 0 ? `powtórzenia pominięte: ${bajty(w.duplikaty)}` : ""].filter(Boolean).join(", "));
    if (w.test === "PASS") pisz("dobrze", "Test odczytu: wszystko się zgadza.");
    else if (w.test && w.test !== "NOT_RUN") { z.uwagi = true; pisz("zle", "Test odczytu nie przeszedł: " + w.test + ". Nie usuwaj oryginałów."); }
    else pisz("uwaga", "Bez testu odczytu.");
    if (w.zrodla_usuniete) pisz("dobrze", "Pliki źródłowe przeniesione do Kosza.");
    // także przy usuniętych źródłach: archiwum mogło dostać inną nazwę
    if (w.uwaga || (z.cmd.po_sukcesie === "kosz" && !w.zrodla_usuniete)) { z.uwagi = true; pisz("uwaga", w.uwaga ? duza(w.uwaga) + "." : "Pliki źródłowe zostały na miejscu."); }
    listaUwag(z, w.pominiete, (n) => `Nie spakowano ${plikow(n)}`);
    pokaz(w.plik || z.cmd.cel);
  } else if (z.rodzaj === "rozpakuj" || z.rodzaj === "odszyfruj") {
    pisz("", el("strong", {}, plikow(w.plikow || 0)), `, ${bajty(w.bajtow || 0)}${wCzasie}`);
    if (w.wewnetrzne?.length) pisz("", `Rozpakowano też archiwum z wnętrza: ${w.wewnetrzne.join(", ")}.`);
    if (w.archiwum_usuniete) pisz("dobrze", "Archiwum przeniesione do Kosza.");
    if (w.uwaga || (z.cmd.po_sukcesie === "kosz" && !w.archiwum_usuniete)) { z.uwagi = true; pisz("uwaga", w.uwaga ? duza(w.uwaga) + "." : "Archiwum zostało na miejscu."); }
    listaUwag(z, w.pominiete, (n) => `Pominięto ${plikow(n)}`);
    pokaz(w.folder || z.cmd.cel, "Otwórz folder");
  } else if (z.rodzaj === "sprawdz") {
    const ile = w.uszkodzone_fragmenty || 0, fr = odmiana(ile, "fragment", "fragmenty", "fragmentów");
    if (w.stan === "dobre") w.pelny === false ? pisz("dobrze", "Zapis archiwum jest cały. Zawartości bez hasła nie da się sprawdzić.") : pisz("dobrze", "Archiwum jest całe.");
    else {
      z.uwagi = true;
      pisz("zle", w.stan === "do_naprawy" ? `Uszkodzone, ale da się naprawić (${fr}).` : ile ? `Uszkodzone: ${fr}, naprawa się nie uda.` : "Archiwum jest uszkodzone, a naprawa się nie uda.");
      // dane naprawcze ma tylko format .szw
      if (w.stan !== "do_naprawy") pisz("", "Rozpakuj je, żeby odzyskać nieuszkodzone pliki.");
      else if (toSzw(z.cmd.archiwum)) z.cz.dol.append(przycisk("Napraw", () => napraw(z.cmd.archiwum), "maly glowny"));
    }
    listaUwag(z, w.szczegoly, () => "Szczegóły", false);
  } else if (z.rodzaj === "harmonogram") {
    pisz("", el("strong", {}, bajty(w.rozmiar || 0)), wCzasie);
    if (w.stan === "ok") pisz("dobrze", "Test odczytu: wszystko się zgadza.");
    else { z.uwagi = true; pisz("uwaga", "Archiwum jest niepełne: " + w.opis + "."); }
    pokaz(w.plik);
  } else if (z.rodzaj === "napraw") {
    pisz("dobrze", "Naprawione archiwum zapisane jako osobny plik.");
    listaUwag(z, w.szczegoly, () => "Szczegóły", false);
    pokaz(w.plik || z.cmd.cel);
  }
}
function listaUwag(z, lista, tytul, uwaga = true) {
  if (!Array.isArray(lista) || !lista.length) return;
  if (uwaga) z.uwagi = true;
  z.cz.opis.append(el("details", {}, el("summary", { class: uwaga ? "uwaga" : "" }, tytul(lista.length)),
    el("ul", {}, lista.slice(0, 200).map((t) => el("li", {}, String(t))), lista.length > 200 && el("li", {}, `i ${lista.length - 200} więcej`))));
}

export async function napraw(archiwum) {
  const roz = archiwum.match(/\.[^.\\]+$/)?.[0] || "";
  const proponowana = await wywolaj("wolna_nazwa", { folder: folderPliku(archiwum), nazwa: nazwaPliku(archiwum).slice(0, roz ? -roz.length : undefined) + " (naprawione)", rozszerzenie: roz });
  const [cel] = await wywolaj("wybierz", { wybor: { rodzaj: "zapisz", tytul: "Zapisz naprawione archiwum", folder: folderPliku(proponowana), nazwa: nazwaPliku(proponowana), filtry: [] } });
  if (!cel) return;
  if (cel.toLowerCase() === archiwum.toLowerCase()) return dymek("Zapisz naprawione archiwum pod inną nazwą. Uszkodzony plik zostaje, dopóki nie sprawdzisz wyniku.");
  zlec({ rodzaj: "napraw", nazwa: nazwaPliku(archiwum), cmd: { cmd: "napraw", archiwum, cel } });
}

function potrzebneHaslo(z, m) {
  z.haslo = true;
  z.stan = "czeka";
  z.powod = "Potrzebne hasło";
  z.cz.opis.replaceChildren(z.cz.p1, z.cz.p2, z.cz.p3);
  z.cz.p1.textContent = bezZnacznika(m.blad);
  z.cz.p2.textContent = z.cz.p3.textContent = "";
  const podaj = async () => {
    const inne = trwa().filter((x) => x.haslo && x !== z);
    const o = await zapytajOHaslo(z.cmd.archiwum, { inne: inne.length, blad: /domyślnych/.test(m.blad) ? bezZnacznika(m.blad) : "" });
    if (!o) return;
    for (const x of [z, ...(o.wszystkie ? inne : [])]) if (x.haslo) zHaslem(x, o.dostep);
  };
  z.cz.dol.replaceChildren(przycisk("Podaj hasło", podaj, "maly glowny"));
  stanKarty(z);
  if (!otwarte() && trwa().filter((x) => x.haslo).length === 1) podaj();
}
function zHaslem(z, dostep) {
  z.haslo = false;
  z.powod = "";
  z.trwa = z.zostalo = z.procent = undefined;
  z.cz.dol.replaceChildren();
  z.cz.p1.textContent = "";
  // silnik zakończył poprzednie zadanie, więc powtórka dostaje nowe id
  przestaw(z, Silnik.noweId());
  z.nr = z.id;
  stanKarty(z);
  wyslij(z, { ...z.cmd, ...dostep });
}

// ---------- grupy archiwów ----------

/** Silnik wybrał, czy grupa idzie równolegle, czy po kolei: jeden wiersz nad kartami. */
function kolejkaGrupy(m) {
  const n = trwa().filter((z) => z.cmd.grupa === m.grupa).length;
  if (!n) return;
  document.getElementById("g-" + m.grupa)?.remove();
  const razem = m.tryb === "rownolegle";
  const ok = m.czas >= 1 ? `, ok. ${czas(m.czas)}` : "";
  const inaczej = m.czas_drugi > m.czas && m.czas >= 1 ? ` (${razem ? "po kolei" : "równolegle"} ok. ${czas(m.czas_drugi)})` : "";
  $("grupy").append(el("p", { id: "g-" + m.grupa }, el("b", {}, `${archiwow(n)} ${razem ? "równolegle" : "jedno po drugim"}`),
    `${razem && m.naraz < n ? `, po ${m.naraz} naraz` : ""}${ok}${inaczej}${m.powod ? ": " + m.powod : ""}.`));
}
function porzadekGrup() {
  const zywe = new Set(trwa().map((z) => "g-" + z.cmd.grupa));
  for (const p of [...$("grupy").children]) if (!zywe.has(p.id)) p.remove();
}

// ---------- kolejność ----------

function wyslijKolejnosc() {
  const ids = [...$("trwajace").children].map((k) => k._z.id);
  if (ids.length > 1) Silnik.wyslij({ cmd: "kolejnosc", ids }).catch(() => {});
}
function przeciaganieKarty(z) {
  const u = z.cz.uchwyt, ol = $("trwajace");
  u.addEventListener("keydown", (e) => {
    const s = e.key === "ArrowUp" ? z.el.previousElementSibling : e.key === "ArrowDown" ? z.el.nextElementSibling : null;
    if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    e.preventDefault();
    if (!s) return;
    e.key === "ArrowUp" ? s.before(z.el) : s.after(z.el);
    u.focus();
    wyslijKolejnosc();
  });
  u.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    u.focus();
    u.setPointerCapture(e.pointerId);
    let baza = e.clientY, zmieniono = false;
    z.el.classList.add("niesiona");
    const ruch = (e) => {
      // przestawiam sąsiada, nie niesioną kartę: wyjęcie jej ze strony zerwałoby przeciąganie
      const { previousElementSibling: p, nextElementSibling: n } = z.el;
      const przed = z.el.offsetTop;
      let dy = e.clientY - baza;
      if (p && dy < -(p.offsetHeight / 2 + 10)) { z.el.after(p); zmieniono = true; }
      else if (n && dy > n.offsetHeight / 2 + 10) { z.el.before(n); zmieniono = true; }
      baza += z.el.offsetTop - przed; // karta zmieniła miejsce, wskaźnik nie
      z.el.style.transform = `translateY(${e.clientY - baza}px)`;
    };
    const koniec = () => {
      u.removeEventListener("pointermove", ruch);
      z.el.classList.remove("niesiona");
      z.el.style.transform = "";
      if (zmieniono) wyslijKolejnosc();
    };
    u.addEventListener("pointermove", ruch);
    u.addEventListener("lostpointercapture", koniec, { once: true });
  });
}

// ---------- pasek i licznik ----------

function pustki() {
  const zak = $("zakonczone").children.length;
  $("karty-pusto").hidden = zadania.size > 0;
  $("karty").classList.toggle("puste", !zadania.size);
  $("zakonczone-pasek").hidden = !zak;
}
/** Licznik i to, o co program pyta przed zamknięciem. `pilnuj` poprawia drugą liczbę: przerwa, planowane wyłączenie. */
let pilnuj = (n) => n;
export function ile() {
  const n = trwa().length, stoja = [...zadania.values()].filter((z) => z.stan === "stoi").length;
  pustki();
  porzadekGrup();
  $("licznik").hidden = !(n + stoja);
  $("licznik").textContent = n + stoja;
  $("przerwij").hidden = !pilnuj(n, true);
  wywolaj("ile_zadan", { ile: pilnuj(n, false) }).catch(() => {});
}

// ---------- obciążenie ----------

const BIEGI = ["Drzemka", "Ślimak", "Spacer", "Sprint", "Rakieta"];
let maskotka = { bieg() {}, stop() {}, start() {} };
let mier = null;

function zastepnik(miejsce) {
  // bez paczek.js zostaje sam numer biegu
  const n = el("strong", {}, "0");
  miejsce.append(ikona("archiwum"), n);
  return { bieg: (b) => (n.textContent = b), stop() {}, start() {} };
}
function miernik(nazwa, opis) {
  const moje = el("i", { class: "moje" }), inne = el("i", { class: "inne" }), tekst = el("dd", {}), dt = el("dt", {}, nazwa);
  return { el: el("div", { title: opis }, dt, el("dd", { class: "miernik", "aria-hidden": "true" }, moje, inne), tekst), moje, inne, tekst, dt };
}
/** Bieg od razu, bo to stan. Liczby daje `mierniki`: próbka co sekundę, średnia z pięciu. */
let bieg = 0;
function stan(m) {
  bieg = Math.max(0, Math.min(4, m.bieg | 0));
  maskotka.bieg(bieg);
  naTekst($("bieg-nazwa"), BIEGI[bieg]);
  if (!bieg) naTekst($("bieg-procent"), "");
}
function mierniki(m) {
  if (bieg) naTekst($("bieg-procent"), (m.moc | 0) + "%");
  const szer = (e, p) => (e.style.width = Math.max(0, Math.min(100, p)) + "%");
  const { cpu, ram, gpu, dysk } = mier;
  szer(cpu.moje, m.cpu_my);
  szer(cpu.inne, m.cpu_inne);
  naTekst(cpu.tekst, `${m.cpu_my | 0}%, inne ${m.cpu_inne | 0}%`);
  const c = m.ram_calosc || 1;
  szer(ram.moje, (m.ram_zajety / c) * 100);
  szer(ram.inne, ((c - m.ram_wolny - m.ram_zajety) / c) * 100);
  naTekst(ram.tekst, `${bajty(m.ram_zajety)}, wolne ${bajty(m.ram_wolny)}`);
  const jest = (x) => x !== null && x !== undefined;
  szer(gpu.inne, m.gpu ?? 0);
  naTekst(gpu.tekst, jest(m.gpu) ? m.gpu + "%" : "brak danych");
  szer(dysk.inne, m.dysk?.procent ?? 0);
  naTekst(dysk.dt, m.dysk ? "Dysk " + m.dysk.nazwa : "Dysk");
  naTekst(dysk.tekst, m.dysk ? `${m.dysk.procent}%, ${bajty(m.dysk.szybkosc)}/s` : "brak danych");
}

export function widocznosc(widac) {
  document.documentElement.classList.toggle("pk-ukryte", !widac);
  widac ? maskotka.start() : maskotka.stop();
}

/** Awaria silnika: karty czekają, aż następny silnik poda, które zadania podejmuje. Pozostałe kończą się błędem. */
export function osieroc() {
  const t = [...zadania.values()].filter(czynna);
  for (const z of t) {
    if (z.haslo) { zakoncz(z, { ok: false, blad: PRZERWAL }); continue; }
    z.sierota = true;
    z.stan = "czeka";
    z.powod = "Silnik nie działa";
    z.cz.p1.textContent = z.cz.p2.textContent = z.cz.p3.textContent = "";
    stanKarty(z);
  }
  ile();
  return t.length;
}

export async function start(opcje) {
  ({ naKoniec, ponownie, pilnuj } = opcje);
  const srednia = " Średnia z 5 sekund.";
  mier = {
    cpu: miernik("CPU", "SzyfroWizer i pozostałe programy." + srednia),
    ram: miernik("RAM", "Pamięć zajęta przez zadania i wolna w komputerze." + srednia),
    gpu: miernik("GPU", "Karta graficzna, razem wszystkie programy. SzyfroWizer z niej nie korzysta." + srednia),
    dysk: miernik("Dysk", "Najbardziej zajęty dysk: ile czasu pracuje oraz odczyt i zapis razem, wszystkie programy." + srednia),
  };
  $("mierniki").replaceChildren(...Object.values(mier).map((m) => m.el));
  $("wyczysc").onclick = () => [...$("zakonczone").children].forEach((k) => usun(k._z));
  Silnik.on("postep", postep);
  Silnik.on("zlecone", zlecone);
  Silnik.on("sterowane", sterowane);
  Silnik.on("czeka", czeka);
  Silnik.on("kolejka", kolejkaGrupy);
  Silnik.on("przejete", przejete);
  Silnik.on("przerwane", (m) => zadania.has(m.id) && stanelo(zadania.get(m.id), m));
  Silnik.on("podjete", (m) => { const z = zadania.get(m.id); if (z?.stan === "stoi") { z.stan = m.pauza ? "pauza" : "czeka"; z.powod = ""; z.cz.p1.textContent = z.cz.p2.textContent = z.cz.p3.textContent = ""; stanKarty(z); ile(); } });
  Silnik.on("zawieszone", (m) => { const z = zadania.get(m.id); if (!z || !czynna(z)) return; z.zawieszone = true; z.odPoczatku = !m.od_miejsca; if (z.stan !== "pauza") { z.stan = "czeka"; z.powod = m.od_miejsca ? "Przerwane, postęp jest zapisany" : "Przerwane, po wznowieniu zacznie się od początku"; naTekst(z.cz.p1, opisCzasu(z)); naTekst(z.cz.p2, ""); stanKarty(z); } });
  Silnik.on("stan", stan);
  Silnik.on("mierniki", mierniki);
  Silnik.on("koniec", (m) => zadania.has(m.id) && zakoncz(zadania.get(m.id), m));
  await new Promise((ok) => {
    const s = el("script", { src: "paczek.js" });
    s.onload = s.onerror = ok;
    document.head.append(s);
  });
  try {
    maskotka = window.Paczek ? window.Paczek.wstaw($("paczek")) : zastepnik($("paczek"));
  } catch (e) {
    console.error("Paczek:", e);
    $("paczek").replaceChildren();
    maskotka = zastepnik($("paczek"));
  }
  maskotka.bieg(0);
  ile();
}
