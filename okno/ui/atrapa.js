// Udawany program i silnik do pokazu i testów w zwykłej przeglądarce. W oknie Tauri nie jest wczytywany.
const spij = (ms) => new Promise((r) => setTimeout(r, ms));
const GB = 1073741824, MB = 1048576;
const T0 = 1766500000;

const sluchacze = {};
export const sluchaj = async (n, f) => { (sluchacze[n] ||= []).push(f); return () => {}; };
let upuszczenie = () => {};
export const naUpuszczenie = async (f) => { upuszczenie = f; return () => {}; };
export const nowyKanal = () => ({ onmessage: null });
const emituj = (n, d) => (sluchacze[n] || []).forEach((f) => f(d));

// ---------- dysk ----------
const P = (n, r, dni = 0) => ({ n, r, t: T0 - dni * 86400, f: false, u: false });
const F = (n, dni = 0) => ({ n, r: 0, t: T0 - dni * 86400, f: true, u: false });
const FOLDERY = {
  "D:\\": [F("Projekty", 2), F("Zdjęcia", 40), F("Archiwa", 1), F("Wielki folder", 9), P("notatki.txt", 4211, 3)],
  "D:\\Projekty": [F("Strona", 5), F("Umowy", 30), P("Budżet 2026.xlsx", 184320, 1), P("plan pracy.docx", 48211, 2), P("prezentacja.pptx", 22 * MB, 6), P("raport 2.pdf", 2.4 * MB, 12), P("raport 10.pdf", 3.1 * MB, 11), P("<img src=x onerror=alert(1)>.txt", 12, 1), P("kopia.szw", 412 * MB, 4), P("nagranie.wav", 640 * MB, 8)],
  "D:\\Projekty\\Strona": [P("index.html", 8123), P("styl.css", 5210)],
  "D:\\Projekty\\Umowy": [P("umowa 1.pdf", 91000), P("umowa 2.pdf", 88000)],
  "D:\\Zdjęcia": Array.from({ length: 400 }, (_, i) => P(`IMG_${1000 + i}.jpg`, 3e6 + ((i * 7919) % 4e6), i)),
  "D:\\Archiwa": [P("kopia domowa.szw", 3.2 * GB, 2), P("faktury 2024.zip", 84 * MB, 300), P("projekt.7z", 211 * MB, 20), P("stare zdjęcia.rar", 1.4 * GB, 700), P("tajne.szw", 96 * MB, 1), P("uszkodzone.szw", 120 * MB, 90), P("serwer.tar.gz", 640 * MB, 14), P("opis.txt", 900, 3)],
  "D:\\Wielki folder": null,
  "E:\\": [F("Kopie", 3)], "E:\\Kopie": [],
  "C:\\Users\\Ola\\Desktop": [P("lista zakupów.txt", 300)], "C:\\Users\\Ola\\Downloads": [P("paczka.zip", 12 * MB)], "C:\\Users\\Ola\\Documents": [], "C:\\": [F("Users")], "C:\\Users": [F("Ola")], "C:\\Users\\Ola": [F("Desktop"), F("Downloads"), F("Documents")],
};
const wielki = () => (FOLDERY["D:\\Wielki folder"] ||= Array.from({ length: 100000 }, (_, i) => P(`plik ${(i * 48271) % 100000}.${["dat", "log", "jpg", "txt"][i % 4]}`, (i * 7919) % 9e6, i % 900)));
const lista = (s) => (s === "D:\\Wielki folder" ? wielki() : FOLDERY[s.length > 3 ? s.replace(/\\+$/, "") : s]);
const rozbij = (s) => { const i = s.lastIndexOf("\\"); return [i <= 2 ? s.slice(0, 3) : s.slice(0, i), s.slice(i + 1)]; };
const wpis = (s) => { const [f, n] = rozbij(s); return lista(f)?.find((w) => w.n === n); };
const jest = (s) => !!lista(s) || !!wpis(s);
let doWybrania = null;
/** Test: plik pojawia się na udawanym dysku. */
export const dopisz = (s) => { const [f, n] = rozbij(s); lista(f).push(P(n, MB)); };

const POLECENIA = {
  silnik_polacz: async ({ kanal: k }) => { kanal = k; startSilnika(); return false; },
  silnik_uruchom: async () => startSilnika(),
  silnik_wyslij: async ({ wiersz }) => { if (!zyje) throw "Silnik nie działa."; const m = JSON.parse(wiersz); Atrapa.polecenia.push(m); setTimeout(() => odbierz(m), 5); },
  dyski: async () => { Atrapa.pytaniaODyski++; return Atrapa.dyski; },
  miejsca: async () => [["Pulpit", "Desktop"], ["Pobrane", "Downloads"], ["Dokumenty", "Documents"]].map(([nazwa, f]) => ({ nazwa, sciezka: "C:\\Users\\Ola\\" + f })),
  folder: async ({ sciezka, tylkoFoldery }) => { const l = lista(sciezka); if (!l) throw "Nie ma takiego miejsca: " + sciezka; return l.filter((w) => w.f || !tylkoFoldery).map((w) => ({ ...w })); },
  szukaj: async ({ sciezka, fraza }) => {
    await spij(200);
    const w = [], f = fraza.toLowerCase();
    const id = (s, p) => { for (const x of lista(s) || []) { if (x.n.toLowerCase().includes(f)) w.push({ ...x, n: p + x.n }); if (x.f) id((s.length > 3 ? s + "\\" : s) + x.n, p + x.n + "\\"); } };
    id(sciezka, "");
    return { wpisy: w.slice(0, 20000), niepelne: w.length > 20000 };
  },
  przerwij_szukanie: async () => {},
  informacje: async ({ sciezki }) => sciezki.map((s) => ({ sciezka: s, istnieje: jest(s), folder: !!lista(s), rozmiar: wpis(s)?.r || 0 })),
  wolna_nazwa: async ({ folder, nazwa, rozszerzenie }) => { const b = folder.length > 3 ? folder + "\\" : folder; for (let i = 1; ; i++) { const s = b + nazwa + (i > 1 ? ` (${i})` : "") + rozszerzenie; if (!jest(s)) return s; } },
  pokaz_w_folderze: async ({ sciezka }) => { Atrapa.otwarte.push(sciezka); },
  otworz: async ({ sciezka }) => { Atrapa.otwarte.push(sciezka); },
  wybierz: async ({ wybor }) => { Atrapa.wybory.push(wybor); const w = doWybrania; doWybrania = null; return w || (wybor.rodzaj === "zapisz" ? [`D:\\Projekty\\${wybor.nazwa}`] : wybor.rodzaj === "folder" ? ["E:\\Kopie"] : []); },
  przeciagnij: async ({ sciezki }) => { Atrapa.przeciagniete.push(sciezki); return true; },
  pobierz_akcje: async () => Atrapa.akcje.splice(0),
  api_stan: async () => ({ zgody: { ...Atrapa.zgody }, polecenie: 'claude mcp add --scope user szyfrowizer -- "D:\\Programy\\szw.exe" mcp', wpis: '{\n  "mcpServers": {}\n}', bez_mcp: '"D:\\Programy\\szw.exe" api' }),
  api_ustaw: async ({ zgody }) => { Atrapa.zgody = zgody; },
  sciezka_programu: async () => "D:\\Programy\\SzyfroWizer.exe",
  dziennik_wpis: async ({ tekst }) => { Atrapa.dziennik.push(tekst); }, dziennik_otworz: async () => { Atrapa.otwarte.push("dziennik"); },
  widzet_ustaw: async (u) => { Atrapa.widzet.ustawienia = u; }, widzet_stan: async (s) => { Atrapa.widzet.stany.push(s); }, przywolaj_okno: async () => { Atrapa.widzet.przywolane++; },
  pokaz_okno: async () => {}, ile_zadan: async ({ ile }) => { Atrapa.ile = ile; }, zamknij: async () => { Atrapa.zamkniete = true; },
};
export async function wywolaj(n, a = {}) {
  if (!POLECENIA[n]) throw "atrapa nie zna polecenia " + n;
  return POLECENIA[n](a);
}

// ---------- silnik ----------
let kanal = null, zyje = false, zegar = 0, tik = 0;
let zad = [], przerwa = false, plan = null;
const grupy = {}; // grupa -> ile naraz
const plany = [];
const kluczTu = { jest: false, odcisk: null, kopia: false, ile: 0, inne: [], niepewny: false };
const nowyTu = () => { if (!kluczTu.jest) Object.assign(kluczTu, { jest: true, odcisk: "51C0-22AB-9E17-004D", ile: 1 }); };
const wyslij = (m) => zyje && kanal?.onmessage?.(JSON.parse(JSON.stringify(m)));
const koniec = (id, wynik) => wyslij({ typ: "koniec", id, ok: true, wynik });
const blad = (id, t, r = {}) => wyslij({ typ: "koniec", id, ok: false, blad: t, haslo: false, anulowane: false, ...r });

function startSilnika() {
  if (zyje) return;
  zyje = true;
  (zad = []), (przerwa = false), (plan = null);
  setTimeout(() => wyslij({ typ: "gotowy", wersja: "1.08 (atrapa)" }), 10);
  clearInterval(zegar);
  zegar = setInterval(krok, 250);
}
const pula = []; // hasła domyślne
const domyslne = (m) => /tajne/.test(m.archiwum || "") && !m.haslo && !m.klucz && pula.find((x) => x.haslo === "tajne123");
const zamkniete = (m) => /tajne/.test(m.archiwum || "") && !domyslne(m) && m.haslo !== "tajne123" && !m.klucz;
const zleHaslo = (m) => blad(m.id, "HASLO: " + (m.haslo ? "To hasło nie pasuje." : pula.length ? "żadne z haseł domyślnych nie pasuje do tego archiwum, podaj hasło" : "Archiwum jest zaszyfrowane."), { haslo: true });

function odbierz(m) {
  if (!zyje) return;
  const z = zad.find((x) => x.id === m.id);
  switch (m.cmd) {
    case "pauza": if (z) z.pauza = true; return;
    case "wznow": if (z) { z.pauza = false; if (z.stoi) { z.stoi = null; wyslij({ typ: "podjete", id: z.id }); } } return;
    case "przejmij": {
      const l = Atrapa.zapisane.splice(0);
      l.forEach((t, i) => Object.assign(t, { id: `w${tik}-${i}`, od_miejsca: true }));
      wyslij({ typ: "przejete", zadania: l });
      return void l.forEach((t) => zad.push({ zrobione: 300 * MB, wszystko: 700 * MB, od: Date.now(), ...t }));
    }
    case "przerwij_wszystko": przerwa = true; wyslij({ typ: "przerwa", trwa: true, powod: "reczna", wznow_o: 0 }); return void setTimeout(() => { zad.forEach((x) => wyslij({ typ: "zawieszone", id: x.id, od_miejsca: !x.format || x.format === "szw" })); wyslij({ typ: "zapisane" }); }, 300);
    case "wznow_wszystko": przerwa = false; return wyslij({ typ: "przerwa", trwa: false });
    case "plan": plan = { co: m.co, o: m.kiedy === "po_zadaniach" ? null : m.o_czasie || Math.floor(Date.now() / 1000), wznow_o: m.wznow_o || 0, zostalo: m.kiedy === "teraz" ? 10 : null, wylaczam: false }; return wyslij({ typ: "plan", plan });
    case "plan_anuluj": plan = null; return wyslij({ typ: "plan", plan });
    case "anuluj": zad = zad.filter((x) => x !== z); if (z) blad(m.id, "Anulowano", { anulowane: true }); return;
    case "kolejnosc": zad.sort((a, b) => m.ids.indexOf(a.id) - m.ids.indexOf(b.id)); return;
    case "lista": return zamkniete(m) ? zleHaslo(m) : setTimeout(() => koniec(m.id, { format: m.archiwum.split(".").pop(), wpisy: spis(m.archiwum), info: {} }), 150);
    case "info": return koniec(m.id, { zaszyfrowane: /tajne/.test(m.archiwum), szyfry: ["XChaCha20-Poly1305"], zamki: ["Hasło (Argon2id, 256 MB)", "Klucz 7F3A-91C2-0B4E"], naprawa: 3, nazwy_ukryte: true });
    case "zamek_dodaj": case "zamek_usun": case "zmien_haslo": return zamkniete(m) ? zleHaslo(m) : koniec(m.id, {});
    case "klucz_nowy": return setTimeout(() => koniec(m.id, { prywatny: m.prywatny, publiczny: m.prywatny.replace(/klucz$/, "pub"), odcisk: "7F3A-91C2-0B4E-D85A" }), 200);
    case "klucz_komputera": return koniec(m.id, kluczTu);
    case "klucz_komputera_kopia": nowyTu(); kluczTu.kopia = true; return koniec(m.id, { ...kluczTu, prywatny: m.prywatny });
    case "klucz_komputera_wczytaj": if (!m.haslo_klucza) return blad(m.id, "HASLO: plik klucza prywatnego jest chroniony hasłem", { haslo: true }); nowyTu(); if (!kluczTu.inne.length) { kluczTu.ile++; kluczTu.inne.push("A90D-3C77-E1F2-5B08"); } return koniec(m.id, kluczTu);
    case "klucz_komputera_uzywaj": kluczTu.inne = [kluczTu.odcisk, ...kluczTu.inne].filter((x) => x !== m.odcisk); kluczTu.odcisk = m.odcisk; kluczTu.niepewny = false; return koniec(m.id, kluczTu);
    case "klucz_komputera_nowy": if (kluczTu.jest) kluczTu.inne.unshift(kluczTu.odcisk); Object.assign(kluczTu, { jest: true, odcisk: "7E44-10BC-D2A9-6F31", kopia: false, ile: kluczTu.ile + 1, niepewny: false }); return koniec(m.id, kluczTu);
    case "hasla_dodaj": if (pula.some((x) => x.haslo === m.haslo)) return blad(m.id, "to hasło już jest na liście"); pula.push({ id: String(++tik), nazwa: m.nazwa || `Hasło ${pula.length + 1}`, haslo: m.haslo }); // dalej spis
    case "hasla_usun": if (m.hid) pula.splice(pula.findIndex((x) => x.id === m.hid), 1); // dalej spis
    case "hasla_lista": return koniec(m.id, { hasla: pula.map(({ id, nazwa }) => ({ id, nazwa })) });
    case "hasla_pokaz": return koniec(m.id, { haslo: pula.find((x) => x.id === m.hid).haslo });
    case "skojarzenia": return koniec(m.id, ["szw", "zip", "7z", "rar", "tar", "gz", "xz", "zst", "bz2"].map((r, i) => ({ rozszerzenie: r, nasze: i === 0, inny_program: i === 1 ? "Eksplorator Windows" : null })));
    case "harmonogram_lista": return koniec(m.id, { wpisy: plany });
    case "harmonogram_zapisz": {
      if (/błąd/.test(m.wpis.nazwa)) return blad(m.id, "Harmonogram zadań Windows: Odmowa dostępu.");
      const s = plany.find((x) => x.id === m.wpis.id);
      const w = { historia: [], ...s, ...m.wpis, id: m.wpis.id || "h" + (plany.length + 1), ma_haslo: !!(m.haslo || m.haslo_klucza || (m.zachowaj_haslo && s?.ma_haslo)), w_systemie: true, nastepny: "2026-12-25T18:00:00" };
      s ? Object.assign(s, w) : plany.push(w);
      return koniec(m.id, w);
    }
    case "harmonogram_usun": plany.splice(plany.findIndex((x) => x.id === m.hid), 1); return koniec(m.id, {});
    case "harmonogram_wlacz": Object.assign(plany.find((x) => x.id === m.hid), { wlaczone: m.wlacz }); return koniec(m.id, {});
    case "skojarz": case "odkojarz": case "menu": return koniec(m.id, {});
    case "prognoza": {
      if (!Atrapa.wolnaPrognoza) return setTimeout(() => koniec(m.id, prognoza(m)), 350);
      const etapy = [["Szukam plików", 1200, 0], ["Czytam próbki", 24, 48], ["Sprawdzam poziomy", 10, 100], ["Sprawdzam poziomy", 60, 100]];
      etapy.forEach(([etap, zrobione, wszystko], i) => setTimeout(() => wyslij({ typ: "prognoza", id: m.id, etap, zrobione, wszystko }), Atrapa.wolnaPrognoza * i));
      return setTimeout(() => koniec(m.id, prognoza(m)), Atrapa.wolnaPrognoza * etapy.length);
    }
    case "rozpakuj": case "sprawdz": if (zamkniete(m)) return zleHaslo(m); // dalej jak zwykłe zadanie
    case "spakuj": case "zaszyfruj": case "napraw": case "harmonogram_uruchom":
      if (m.bez_hasla === "komputer") nowyTu();
      if (m.grupa && !grupy[m.grupa]) grupy[m.grupa] = Atrapa.naraz;
      if (m.grupa && [...zad, m].filter((x) => x.grupa === m.grupa).length === m.grupa_ile) setTimeout(() => wyslij({ typ: "kolejka", grupa: m.grupa, tryb: Atrapa.naraz > 1 ? "rownolegle" : "po_kolei", naraz: Atrapa.naraz, czas: 40, czas_drugi: 95, powod: Atrapa.naraz > 1 ? "pojedyncze archiwum zajmuje jeden rdzeń" : "każde archiwum samo zajmuje cały procesor" }), 60);
      zad.push({ ...m, zrobione: 0, wszystko: Math.max(20 * MB, wpis(m.archiwum || m.wejscie?.[0] || "")?.r || 700 * MB), od: Date.now(), pauza: false });
      return;
    default: blad(m.id, "Nieznane polecenie: " + m.cmd);
  }
}
function spis(a) {
  if (/kopia domowa/.test(a)) return Array.from({ length: 100000 }, (_, i) => ({ n: `rok ${2000 + (i % 25)}/miesiąc ${1 + (i % 12)}/plik ${i}.dat`, r: 1000 + i, s: 300 + (i >> 2), t: T0 - i * 60, f: false, z: false }));
  const z = /tajne/.test(a);
  return [{ n: "dokumenty/", r: 0, s: 0, t: T0, f: true, z: false }, ...[["dokumenty/umowa.pdf", 91000], ["dokumenty/2024/faktura 1.pdf", 45000], ["dokumenty/2024/faktura 2.pdf", 47000], ["zdjęcia/lato.jpg", 4.1e6], ["czytaj.txt", 812], ["<b>gruby.txt", 5]].map(([n, r], i) => ({ n, r, s: Math.round(r * 0.7), t: T0 - i * 86400, f: false, z }))];
}
function prognoza(m) {
  const b = m.wejscie.reduce((s, p) => s + (wpis(p)?.r || 850 * MB), 0);
  const wsp = [1, .62, .56, .53, .5, .46, .43, .42, .415, .41, .36, .345, .335], mbs = [900, 480, 330, 190, 90, 32, 22, 15, 11, 8, 3.2, 2, 1.2];
  return { bajty: b, plikow: m.wejscie.length * 37, poziomy: wsp.map((w, i) => {
    const r = b * w * (1 + m.naprawa / 100), t = b / MB / mbs[i] + 1, o = i >= 10 ? t : b / MB / 420 + 1;
    return { poziom: i, rozmiar_min: r * .95, rozmiar_max: r * 1.06, czas_min: t * .85, czas_max: t * 1.35, odczyt_min: o * .85, odczyt_max: o * 1.3, ram: (i < 5 ? 120 : i < 10 ? 300 + i * 90 : 1200 + (i - 10) * 300) * MB, ram_odczyt: 200 * MB };
  }) };
}
function krok() {
  if (!zyje) return;
  tik++;
  let moze = zad.filter((z) => !z.pauza && !z.stoi && !przerwa && (!z.grupa || zad.filter((x) => x.grupa === z.grupa).indexOf(z) < grupy[z.grupa]));
  const czekajace = zad.filter((z) => !z.pauza && !z.stoi && !przerwa && !moze.includes(z)).concat(moze.slice(3));
  moze = moze.slice(0, 3);
  for (const z of czekajace) if (tik % 4 === 0 || !z.powiedziane) { z.powiedziane = true; wyslij({ typ: "czeka", id: z.id, powod: grupy[z.grupa] === 1 ? "czeka na poprzednie archiwum" : "czeka na wolną pamięć" }); }
  for (const z of moze) {
    const v = (Atrapa.predkosc * MB) / moze.length;
    z.zrobione = Math.min(z.wszystko, z.zrobione + v / 4);
    const p = z.zrobione / z.wszystko, zost = (z.wszystko - z.zrobione) / v;
    const etap = { rozpakuj: "Rozpakowanie", sprawdz: "Test", napraw: "Naprawa" }[z.cmd] || (p < .05 ? "Skanowanie" : p < .75 ? (z.cmd === "zaszyfruj" ? "Szyfrowanie" : "Kompresja") : p < .85 ? "Dane naprawcze" : "Test");
    if (z.zrobione < z.wszystko) wyslij({ typ: "postep", id: z.id, etap, zrobione: z.zrobione, wszystko: z.wszystko, szybkosc: v, trwa: (Date.now() - z.od) / 1000, zostalo: Atrapa.zostalo ?? zost, waskie: tik % 40 < 20 ? "CPU" : "dysk", plik: Atrapa.plik || `dokumenty/2024/plik ${tik}.pdf`, wynik_dotad: z.cmd === "spakuj" ? z.zrobione * .43 : 0 });
    else zakoncz(z);
  }
  if (tik % 2 === 0) {
    const b = Atrapa.bieg ?? (moze.length ? [2, 3, 4, 3][(tik >> 5) % 4] : 0);
    wyslij({ typ: "stan", bieg: b, procent: [0, 14, 41, 72, 100][b], powod: ["brak zadań", "gra na pełnym ekranie", "przeglądarka używa procesora", "oszczędzam pamięć dla innych programów", "komputer jest wolny, pełna moc"][b], cpu_inne: [6, 71, 38, 19, 5][b], cpu_my: [0, 12, 40, 70, 93][b], ram_wolny: 11 * GB, ram_calosc: 32 * GB, ram_budzet: 9 * GB, ram_zajety: moze.length * 1.1 * GB, watki_aktywne: b * 3, watki_max: 12, bateria: false });
    if (tik % 4 === 0) wyslij({ typ: "mierniki", moc: [0, 14, 41, 72, 100][b], cpu_inne: [6, 71, 38, 19, 5][b], cpu_my: [0, 12, 40, 70, 93][b], ram_wolny: 11 * GB, ram_calosc: 32 * GB, ram_zajety: moze.length * 1.1 * GB, gpu: 7, dysk: { nazwa: "D:", procent: [2, 18, 35, 52, 74][b], szybkosc: [0.4, 40, 95, 140, 210][b] * MB }, ...Atrapa.mierniki });
  }
}
function usunZrodla(wejscie) {
  if (Atrapa.zmienione) return { zrodla_usuniete: false, uwaga: "pliki źródłowe zostały, bo w trakcie pakowania coś się w nich zmieniło" };
  for (const s of wejscie) { const [f, n] = rozbij(s); FOLDERY[f] = lista(f).filter((x) => x.n !== n); }
  return { zrodla_usuniete: true, uwaga: null };
}
function zakoncz(z) {
  const dom = domyslne(z) && { haslo_domyslne: domyslne(z).nazwa };
  zad = zad.filter((x) => x !== z);
  const s = (Date.now() - z.od) / 1000;
  const dodaj = (sciezka, w) => { const [f, n] = rozbij(sciezka); const l = lista(f); if (l && !l.some((x) => x.n === n)) l.push(w(n)); };
  if (z.cmd === "spakuj" || z.cmd === "zaszyfruj") {
    dodaj(z.cel, (n) => P(n, z.wszystko * .43));
    koniec(z.id, { plik: z.cel, przed: z.wszystko, po: z.wszystko * (z.cmd === "spakuj" ? .43 : 1.03), sekundy: s, plikow: 37, duplikaty: 0, naprawa: z.naprawa, test: "PASS", ...(z.po_sukcesie === "kosz" && usunZrodla(z.wejscie)), ...(Atrapa.uwagaPakowania && { uwaga: Atrapa.uwagaPakowania }) });
  } else if (z.cmd === "rozpakuj") {
    const wada = /uszkodzone/.test(z.archiwum);
    if (wada) return blad(z.id, "Archiwum jest uszkodzone: nie zgadza się suma kontrolna pliku dokumenty/umowa.pdf. Użyj „Sprawdź i napraw”.");
    const kosz = z.po_sukcesie === "kosz" && !z.wybrane;
    dodaj(z.cel, F);
    FOLDERY[z.cel] ||= [P("umowa.pdf", 91000)];
    if (kosz) { const [f, n] = rozbij(z.archiwum); FOLDERY[f] = lista(f).filter((x) => x.n !== n); }
    koniec(z.id, { folder: z.cel, plikow: 128, bajtow: z.wszystko * 2, sekundy: s, pominiete: /faktury/.test(z.archiwum) && z.kolizja === "pomin" ? ["a.pdf", "b.pdf"] : [], archiwum_usuniete: kosz, wewnetrzne: z.wewnetrzne ? Atrapa.wewnetrzne : [], uwaga: Atrapa.uwagaWnetrza, ...dom });
  } else if (z.cmd === "sprawdz") koniec(z.id, /uszkodzone/.test(z.archiwum) ? { stan: Atrapa.uszkodzone, uszkodzone_fragmenty: 3, szczegoly: ["fragment 12", "fragment 13", "fragment 40"] } : { stan: "dobre", uszkodzone_fragmenty: 0, szczegoly: [] });
  else if (z.cmd === "harmonogram_uruchom") {
    const w = plany.find((x) => x.id === z.hid), p = { kiedy: Math.round(Date.now() / 1000), stan: "ok", rozmiar: 300 * MB, sekundy: s, plik: w.cel + "\\" + w.plik, opis: "" };
    w.historia.push(p);
    koniec(z.id, p);
  } else koniec(z.id, { plik: z.cel });
}

export const Atrapa = (window.Atrapa = {
  wewnetrzne: [], uwagaWnetrza: null, uwagaPakowania: null, pytaniaODyski: 0, mierniki: {}, // pola nadpisujące wysyłane pomiary
  dyski: [{ sciezka: "C:\\", nazwa: "System", rodzaj: "staly", wolne: 81 * GB, calosc: 476 * GB }, { sciezka: "D:\\", nazwa: "Dane", rodzaj: "staly", wolne: 640 * GB, calosc: 1863 * GB }, { sciezka: "E:\\", nazwa: "", rodzaj: "wymienny", wolne: 20 * GB, calosc: 58 * GB }],
  widzet: { ustawienia: null, stany: [], przywolane: 0 },
  zapisane: [], dziennik: [], // zadania po poprzednim silniku, wpisy dziennika błędów
  stoi: (id, powod, blad) => { zad.find((z) => z.id === id).stoi = true; wyslij({ typ: "przerwane", id, powod, blad, od_miejsca: true }); }, plan: (p) => wyslij({ typ: "plan", plan: (plan = p) }),
  przerwa: (wznow_o) => { przerwa = true; wyslij({ typ: "przerwa", trwa: true, powod: "plan", wznow_o }); },
  zgody: { okno: true, kosz: true, nadpisywanie: true, usuwanie: true, wylaczanie: false }, plany, polecenia: [], otwarte: [], wybory: [], przeciagniete: [], akcje: [], ile: 0, predkosc: 90, naraz: 3, bieg: undefined, plik: "", uszkodzone: "do_naprawy",
  upusc: (paths) => { upuszczenie({ type: "enter", paths, position: { x: 1, y: 1 } }); setTimeout(() => upuszczenie({ type: "drop", paths, position: { x: 1, y: 1 } }), 30); },
  nad: (paths) => upuszczenie({ type: "enter", paths }), poza: () => upuszczenie({ type: "leave" }),
  awaria: (kod = 101, szczegoly = "thread 'main' panicked") => { const k = kanal; Atrapa.zapisane = Atrapa.gubi ? [] : zad.map(({ cmd, archiwum, cel, wejscie, format, karta, zrobione, wszystko }) => ({ cmd, archiwum, cel, wejscie, format, karta, zrobione, wszystko })); zyje = false; k.onmessage({ typ: "silnik_koniec", kod, szczegoly }); },
  niepewnyKlucz: () => Object.assign(kluczTu, { jest: true, odcisk: "51C0-22AB-9E17-004D", ile: 1, kopia: true, niepewny: true }),
  akcja: (akcja, pliki) => { Atrapa.akcje.push({ akcja, pliki }); emituj("akcja"); },
  wybierz: (w) => (doWybrania = w), emituj,
});
