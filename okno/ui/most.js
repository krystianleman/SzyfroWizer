// Łączność z programem: polecenia okna (Rust) i silnik `szw.exe serwer`.
// Poza Tauri (podgląd w przeglądarce, testy) wchodzi atrapa.js.
const T = window.__TAURI__;
const tyl = T ? null : await import("./atrapa.js");

export const wTauri = !!T;
const polecenie = T ? T.core.invoke : tyl.wywolaj;
export async function wywolaj(nazwa, dane) {
  try {
    return await polecenie(nazwa, dane);
  } catch (e) {
    if (nazwa !== "dziennik_wpis") doDziennika(`polecenie ${nazwa}`, e);
    throw e;
  }
}
let wpisy = 0;
/** Błędy interfejsu trafiają do dziennika programu. Bez treści, na której potknął się JSON: mogłaby w niej być część hasła. */
function doDziennika(gdzie, e) {
  if (++wpisy > 100) return;
  const tresc = e instanceof SyntaxError ? "SyntaxError" : String(e?.message ?? e?.tekst ?? e).slice(0, 500);
  const slad = e instanceof Error && !(e instanceof SyntaxError) ? "\n" + String(e.stack || "").split("\n").slice(0, 6).join("\n") : "";
  polecenie("dziennik_wpis", { tekst: `okno, ${gdzie}: ${tresc}${slad}` }).catch(() => {});
}
addEventListener("error", (z) => doDziennika(`${String(z.filename || "").split("/").pop()}:${z.lineno}`, z.error || z.message));
// odrzucone zapytania do silnika ({tekst}) silnik zapisał już sam
addEventListener("unhandledrejection", (z) => z.reason?.tekst || doDziennika("obietnica", z.reason));
export const sluchaj = T ? (nazwa, f) => T.event.listen(nazwa, (z) => f(z.payload)) : tyl.sluchaj;
export const naUpuszczenie = T ? (f) => T.webview.getCurrentWebview().onDragDropEvent((z) => f(z.payload)) : tyl.naUpuszczenie;

const sluchacze = new Map(); // typ -> [f]
const pytania = new Map(); // id -> {ok, zle}
const SESJA = Date.now().toString(36);
let numer = 0;
let start = 0;

export const Silnik = {
  dziala: false,
  wersja: "",
  noweId: (litera = "z") => `${litera}${SESJA}-${++numer}`,
  on(typ, f) {
    sluchacze.set(typ, [...(sluchacze.get(typ) || []), f]);
  },
  async polacz() {
    const kanal = T ? new T.core.Channel() : tyl.nowyKanal();
    kanal.onmessage = odbierz;
    start = Date.now();
    try {
      await wywolaj("silnik_polacz", { kanal });
      this.dziala = true;
    } catch (e) {
      glos("stop", { samoczynnie: false, szczegoly: String(e), nieRuszyl: true });
    }
  },
  async uruchom() {
    start = Date.now();
    await wywolaj("silnik_uruchom");
    this.dziala = true;
  },
  /** Wysyła polecenie. `cmd` może mieć hasła: obiekt nie jest nigdzie zapamiętywany. */
  wyslij(cmd) {
    return wywolaj("silnik_wyslij", { wiersz: JSON.stringify(cmd) });
  },
  /** Polecenie z jedną odpowiedzią `koniec`. Odrzucenie niesie {tekst, haslo, anulowane}. */
  zapytaj(cmd) {
    const id = cmd.id || this.noweId("q");
    const wynik = new Promise((ok, zle) => pytania.set(id, { ok, zle }));
    this.wyslij({ ...cmd, id }).catch((e) => odrzuc(id, { tekst: String(e) }));
    wynik.id = id;
    return wynik;
  },
  anuluj(id) {
    if (this.dziala) this.wyslij({ cmd: "anuluj", id }).catch(() => {});
  },
};

function odrzuc(id, blad) {
  const p = pytania.get(id);
  pytania.delete(id);
  p?.zle(blad);
}
const glos = (typ, m) => (sluchacze.get(typ) || []).forEach((f) => f(m));

function odbierz(m) {
  if (!m || typeof m !== "object") return;
  if (m.typ === "silnik_koniec") {
    Silnik.dziala = false;
    for (const id of [...pytania.keys()]) odrzuc(id, { tekst: "Silnik przerwał pracę.", silnik: true });
    // silnik, który pada zaraz po starcie, nie jest wznawiany w kółko
    glos("stop", { samoczynnie: Date.now() - start > 5000, kod: m.kod, szczegoly: m.szczegoly || "" });
    return;
  }
  if (m.typ === "gotowy") {
    Silnik.dziala = true;
    Silnik.wersja = String(m.wersja ?? "");
  }
  if (m.typ === "koniec" && pytania.has(m.id)) {
    const p = pytania.get(m.id);
    pytania.delete(m.id);
    if (m.ok) p.ok(m.wynik || {});
    else p.zle({ tekst: bezZnacznika(m.blad), haslo: !!m.haslo, anulowane: !!m.anulowane });
    return;
  }
  glos(m.typ, m);
}
/** Silnik oznacza błędy dostępu przedrostkiem `HASLO:`; użytkownikowi go nie pokazuję. */
export const bezZnacznika = (t) => String(t || "Nieznany błąd").replace(/^HASLO:\s*/, "");
