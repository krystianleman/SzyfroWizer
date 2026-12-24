// Orientacyjna ocena hasła: rozmiar przestrzeni pomniejszony za słowa, ciągi i powtórki.
// To nie jest gwarancja; ma odradzić hasła, które padają pierwsze.
const CZESTE = ("haslo hasło password qwerty qwertz zxcvbn asdfgh admin letmein welcome iloveyou dragon monkey master polska kocham misiek myszka kasia ania " +
  "bartek krystian tomek marcin mateusz agnieszka karolina natalia michal michał piotrek legia lechia wisla samsung komputer matrix sloneczko słoneczko kwiatek " +
  "zaq12wsx 1qaz2wsx abc123 test start secret football").split(" ");
const CIAGI = ["abcdefghijklmnopqrstuvwxyz", "01234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"];

export function ocenHaslo(h) {
  if (!h) return { bity: 0, ocena: 0, opis: "" };
  let zbior = 0;
  if (/[a-zà-ÿąćęłńóśźż]/.test(h)) zbior += 26;
  if (/[A-ZĄĆĘŁŃÓŚŹŻ]/.test(h)) zbior += 26;
  if (/\d/.test(h)) zbior += 10;
  if (/[^\p{L}\d]/u.test(h)) zbior += 30;
  if (/[ąćęłńóśźż]/i.test(h)) zbior += 9;
  const naZnak = Math.log2(Math.max(zbior, 2));

  let m = h.toLowerCase().replace(/0/g, "o").replace(/[1!]/g, "i").replace(/3/g, "e").replace(/[4@]/g, "a").replace(/[5$]/g, "s");
  const zwykle = h.toLowerCase();
  let znaki = h.length, dodatek = 0, slowo = false, wzor = false;
  for (const c of CZESTE) {
    const d = m.includes(c) ? m : zwykle.includes(c) ? zwykle : null;
    if (d) {
      znaki -= c.length;
      dodatek += 8; // jedno z kilkuset popularnych słów z odmianą zapisu
      slowo = true;
      m = m.replace(c, " ");
      break;
    }
  }
  for (const ciag of CIAGI) {
    const wstecz = [...ciag].reverse().join("");
    for (let dl = Math.min(ciag.length, zwykle.length); dl >= 4; dl--) {
      let jest = false;
      for (let i = 0; i + dl <= zwykle.length && !jest; i++) {
        const f = zwykle.slice(i, i + dl);
        jest = ciag.includes(f) || wstecz.includes(f);
      }
      if (jest) { znaki -= dl - 1; wzor = true; break; }
    }
  }
  if (/(19|20)\d\d/.test(h)) { znaki -= 3; wzor = true; }
  // powtórki: `aaaa`, `abcabc`
  const powt = zwykle.match(/(.+?)\1{1,}/g);
  if (powt) for (const p of powt) if (p.length >= 4) { znaki -= p.length / 2; wzor = true; }
  const bity = Math.max(0, Math.round(Math.max(znaki, 1) * naZnak + dodatek));

  const ocena = bity < 40 ? 1 : bity < 60 ? 2 : bity < 80 ? 3 : 4;
  const rada = slowo ? "Zawiera popularne słowo." : wzor ? "Zawiera przewidywalny ciąg, rok lub powtórkę." : h.length < 12 ? "Dłuższe hasło pomoże najbardziej." : "";
  return { bity, ocena, opis: ["", "Słabe", "Średnie", "Dobre", "Bardzo dobre"][ocena] + ". " + (ocena < 3 ? rada || "Dodaj kilka słów." : "") };
}
