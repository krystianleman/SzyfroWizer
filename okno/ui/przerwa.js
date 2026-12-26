// Przerwa w całej pracy i planowane wyłączenie komputera: okienko, pasek stanu i odliczanie.
import { $, el, przycisk, dymek } from "./pomoc.js";
import { Silnik, wywolaj } from "./most.js";
import { okienko, pole, segmenty } from "./okienka.js";

let przerwa = null; // {powod, wznow_o}
let plan = null; // {co, o, wznow_o, zostalo, wylaczam}
let zapisuje = () => false; // czy jakieś zadanie jeszcze się nie zatrzymało
let odPoczatku = () => false; // czy któreś zadanie nie umie wrócić do miejsca, w którym stanęło
let poZmianie = () => {};

/** Postęp jest już na dysku, więc zamknięcie okna niczego nie przerywa. */
export const zapisana = () => !!przerwa && !zapisuje();
export const trwaPrzerwa = () => !!przerwa;
/** Ile sekund do wyłączenia komputera; null = nie odlicza. */
export const odliczanie = () => (plan?.co === "wylacz" && !plan.wylaczam ? plan.zostalo : null);
export const wylaczenieWPlanie = () => plan?.co === "wylacz";
/** Co przepadnie razem z oknem: godzina, o której praca sama się przerwie albo ruszy. "" = nic. */
export const godzinaWPlanie = () => (plan?.co === "przerwa" ? `Zamknięcie okna odwołuje przerwę zaplanowaną ${kiedy(plan.o)}.` : przerwa?.wznow_o ? `Praca miała ruszyć ${kiedy(przerwa.wznow_o)}, ale sama ruszy tylko przy otwartym programie. Postęp zadań zostaje na dysku.` : "");
/** Komputer się właśnie wyłącza, więc silnik zniknął nie przez awarię. */
export const zamykaSie = () => przerwa?.powod === "windows" || przerwa?.powod === "wylaczenie" || !!plan?.wylaczam;
const NIE_ZAMYKAJ = " Nie zamykaj do tego czasu okna programu.";

/** Plan, który odpowiada włącznikowi nad zadaniami. */
const poZadaniach = () => plan?.co === "wylacz" && !plan.o;
async function przelacz() {
  const wlacz = $("wylacz-po").checked;
  await wyslij(wlacz ? { cmd: "plan", co: "wylacz", kiedy: "po_zadaniach" } : { cmd: "plan_anuluj" });
}

// po błędzie włącznik wraca do tego, co naprawdę jest zaplanowane
const wyslij = (cmd) => Silnik.wyslij(cmd).catch((e) => { dymek(String(e)); rysuj(); });
export const przerwij = () => wyslij({ cmd: "przerwij_wszystko" });

/** „o 23:30” albo „jutro o 7:00”. */
function kiedy(unix) {
  const t = new Date(unix * 1000), jutro = new Date();
  jutro.setDate(jutro.getDate() + 1);
  return `${t.toDateString() === jutro.toDateString() ? "jutro " : ""}o ${t.getHours()}:${String(t.getMinutes()).padStart(2, "0")}`;
}
const duza = (t) => t[0].toUpperCase() + t.slice(1);

function tresc() {
  const odwolaj = (t) => przycisk(t, () => wyslij({ cmd: "plan_anuluj" }), "maly");
  if (plan?.wylaczam) return ["pilne", "Zapisuję postęp zadań i wyłączam komputer…", odwolaj("Nie wyłączaj")];
  if (plan && plan.zostalo !== null) return ["pilne", `Komputer wyłączy się za ${plan.zostalo} s. Postęp zadań zostanie zapisany.`, odwolaj("Nie wyłączaj")];
  if (przerwa) {
    if (przerwa.powod === "windows") return ["", "Windows się zamyka. Zapisuję postęp zadań."];
    const co = zapisuje() ? "Zatrzymuję zadania i zapisuję postęp…" : odPoczatku() ? "Praca przerwana. Pakowanie do ZIP, 7z i TAR, sprawdzanie i naprawa zaczną się od początku, reszta ma zapisany postęp." : "Praca przerwana, postęp jest zapisany.";
    const dalej = przerwa.wznow_o ? ` Wznowię ją ${kiedy(przerwa.wznow_o)}.${NIE_ZAMYKAJ}` : zapisuje() ? "" : " Możesz zamknąć program albo wyłączyć komputer.";
    return ["", co + dalej, przycisk("Wznów pracę", () => wyslij({ cmd: "wznow_wszystko" }), "maly glowny")];
  }
  if (!plan) return null;
  if (plan.co === "wylacz") return ["", plan.o ? `${duza(kiedy(plan.o))} zapiszę postęp zadań i wyłączę komputer.` : "Gdy skończą się zadania, wyłączę komputer." + NIE_ZAMYKAJ, odwolaj("Odwołaj")];
  return ["", `${duza(kiedy(plan.o))} przerwę pracę${plan.wznow_o ? ` i wznowię ją ${kiedy(plan.wznow_o)}` : ""}.${NIE_ZAMYKAJ}`, odwolaj("Odwołaj")];
}
export function rysuj() {
  const p = $("przerwa"), t = tresc();
  $("wylacz-po").checked = poZadaniach();
  p.hidden = !t;
  if (!t) return p.replaceChildren();
  p.className = "pas-przerwy " + t[0];
  // przy odliczaniu zmienia się tylko tekst: przebudowany przycisk zgubiłby kliknięcie i fokus
  if (p.dataset.przycisk === (t[2]?.textContent || "") && p.firstChild) {
    if (p.firstChild.textContent !== t[1]) p.firstChild.textContent = t[1];
    return;
  }
  p.dataset.przycisk = t[2]?.textContent || "";
  p.replaceChildren(el("span", {}, t[1]), ...(t[2] ? [t[2]] : []));
}

/** Najbliższa chwila o podanej godzinie, licząc od `od` (sekundy unix). */
function najblizsza(godzina, od) {
  const [g, m] = godzina.split(":").map(Number), t = new Date(od * 1000);
  t.setHours(g, m, 0, 0);
  if (t.getTime() / 1000 <= od) t.setDate(t.getDate() + 1);
  return Math.floor(t.getTime() / 1000);
}
const teraz = () => Math.floor(Date.now() / 1000);
const poleGodziny = (v, oninput) => el("input", { type: "time", required: true, value: v, oninput });

export function oknoPrzerwy() {
  const u = { co: "przerwa", kiedy: "teraz" };
  const komunikat = el("p", { class: "blad-pola", role: "alert" });
  const opis = el("p", { class: "pomoc" });
  const poczatek = poleGodziny("23:00", () => pokaz()), koniec = poleGodziny("7:00".padStart(5, "0"), () => pokaz());
  const poleO = pole("Godzina", poczatek);
  const wznow = el("input", { type: "checkbox", onchange: () => pokaz() });
  const wierszWznow = el("div", { class: "rzad srodkiem" }, el("label", { class: "wybor" }, wznow, "Wznów samo o"), koniec);
  koniec.setAttribute("aria-label", "Godzina wznowienia");
  const co = segmenty("Co zrobić", [["przerwa", "Przerwij pracę"], ["wylacz", "Przerwij i wyłącz komputer"]], u.co, (v) => { u.co = v; if (v === "przerwa" && u.kiedy === "po_zadaniach") { u.kiedy = "teraz"; kiedyPole.ustaw("teraz"); } pokaz(); });
  const kiedyPole = segmenty("Kiedy", [["teraz", "Teraz"], ["godzina", "O godzinie"], ["po_zadaniach", "Po zadaniach"]], u.kiedy, (v) => { u.kiedy = v; pokaz(); });
  const poZadaniach = kiedyPole.el.querySelector('[value="po_zadaniach"]').parentElement;
  const zatwierdz = przycisk("", () => wykonaj(), "glowny");
  const czytaj = () => {
    if (u.kiedy === "godzina" && !poczatek.value) return { blad: "Wpisz godzinę, na przykład 23:00." };
    const w = { cmd: "plan", co: u.co, kiedy: u.kiedy };
    if (u.kiedy === "godzina") w.o_czasie = najblizsza(poczatek.value, teraz());
    if (u.co === "przerwa" && wznow.checked) {
      if (!koniec.value) return { blad: "Wpisz godzinę wznowienia, na przykład 7:00." };
      w.wznow_o = najblizsza(koniec.value, w.o_czasie || teraz());
    }
    return w;
  };
  function pokaz() {
    const wyl = u.co === "wylacz";
    poZadaniach.hidden = !wyl;
    poleO.hidden = u.kiedy !== "godzina";
    wierszWznow.hidden = wyl;
    koniec.disabled = !wznow.checked;
    komunikat.textContent = "";
    zatwierdz.textContent = u.kiedy !== "teraz" ? "Zaplanuj" : wyl ? "Wyłącz komputer" : "Przerwij";
    const w = czytaj();
    const pora = w.o_czasie ? `${duza(kiedy(w.o_czasie))} zadania` : u.kiedy === "teraz" ? "Zadania" : "";
    opis.textContent = w.blad ? "" : wyl
      ? `${pora ? `${pora} zatrzymają się, a ich postęp zostanie zapisany. ` : "Komputer wyłączy się, gdy wszystkie zadania się skończą. "}Przed wyłączeniem zobaczysz odliczanie i możesz je odwołać. Przerwane zadania ruszą dalej po zalogowaniu do Windows. Do tego czasu nie zamykaj okna programu, bo to odwoła wyłączenie.`
      : `${pora} zatrzymają się z zapisanym postępem i ruszą dalej ${w.wznow_o ? kiedy(w.wznow_o) : "po kliknięciu „Wznów pracę” albo po ponownym uruchomieniu programu"}.${w.wznow_o || w.o_czasie ? NIE_ZAMYKAJ : ""}`;
  }
  async function wykonaj() {
    const w = czytaj();
    if (w.blad) return (komunikat.textContent = w.blad);
    d.zamknij();
    await (w.co === "przerwa" && w.kiedy === "teraz" && !w.wznow_o ? przerwij() : wyslij(w));
  }
  const d = okienko({
    tytul: "Przerwa w pracy", klasa: "male szersze",
    zawartosc: el("form", { class: "d-tresc", onsubmit: (e) => { e.preventDefault(); wykonaj(); } },
      el("div", {}, el("p", { class: "etykieta" }, "Co zrobić"), co.el), el("div", {}, el("p", { class: "etykieta" }, "Kiedy"), kiedyPole.el), poleO, wierszWznow, opis, komunikat),
    dol: el("div", { class: "d-dol" }, przycisk("Anuluj", () => d.zamknij()), zatwierdz),
  });
  pokaz();
}

/** Zatrzymuje całą pracę i czeka, aż postęp będzie na dysku. false = nie zdążył w minutę. */
export function przerwijIPoczekaj() {
  return new Promise((ok) => {
    czekajacy = ok;
    setTimeout(() => ok(false), 60000);
    przerwij();
  });
}
let czekajacy = null;

export function start(opcje) {
  ({ zapisuje, odPoczatku, poZmianie } = opcje);
  $("okno-przerwy").onclick = () => { if (!document.querySelector("dialog[open]")) oknoPrzerwy(); };
  $("przerwij").onclick = przerwij;
  $("wylacz-po").onchange = przelacz;
  Silnik.on("przerwa", (m) => { przerwa = m.trwa ? { powod: m.powod, wznow_o: m.wznow_o || 0 } : null; rysuj(); poZmianie(); });
  Silnik.on("plan", (m) => {
    const bylo = !!plan, odliczal = odliczanie() !== null;
    plan = m.plan;
    // przy schowanym oknie nikt nie zauważyłby, że komputer zaraz się wyłączy
    if (!odliczal && odliczanie() !== null) wywolaj("przywolaj_okno").catch(() => {});
    if (m.uwaga) dymek(duza(m.uwaga) + ".", 9000);
    rysuj();
    if (bylo !== !!plan) poZmianie();
  });
  Silnik.on("zapisane", () => { rysuj(); czekajacy?.(true); czekajacy = null; });
  // nowy silnik nie zna planu poprzedniego, a o przerwie sam powie
  let poAwarii = null;
  Silnik.on("stop", () => { poAwarii = plan && !plan.wylaczam ? plan : poAwarii; przerwa = plan = null; czekajacy?.(false); czekajacy = null; rysuj(); poZmianie(); });
  Silnik.on("gotowy", () => {
    const p = poAwarii;
    poAwarii = null;
    if (p && !(p.o && p.o <= teraz())) wyslij({ cmd: "plan", co: p.co, kiedy: p.o ? "godzina" : "po_zadaniach", o_czasie: p.o || 0, wznow_o: p.wznow_o || 0 });
  });
}
