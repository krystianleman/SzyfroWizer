/* Paczek – maskotka SzyfroWizera i wskaźnik biegu regulatora.
   window.Paczek.wstaw(element) -> { bieg(n), stop(), start() }
   Sceny: 0 drzemka, 1 ślimak, 2 spacer, 3 sprint, 4 rakieta.
   Światło pada z prawej góry, Paczek zawsze porusza się w prawo.
   Pozy spoczynkowe są w atrybutach transform, ruch w paczek.css. */
(function () {
  "use strict";

  const OPISY = [
    "Paczek drzemie", "Paczek pełznie jak ślimak", "Paczek spaceruje",
    "Paczek biegnie", "Paczek leci na rakiecie",
  ];
  const OBRYS = "#43202f";
  let licznik = 0;

  /* ---------- wspólne definicje (id z przedrostkiem instancji) ---------- */

  function gradient(id, x1, y1, x2, y2, ...kolory) {
    const stopy = kolory.map((k, i) => {
      const [barwa, gdzie, krycie] = Array.isArray(k) ? k : [k, i / (kolory.length - 1)];
      return `<stop offset="${gdzie}" stop-color="${barwa}"${krycie === undefined ? "" : ` stop-opacity="${krycie}"`}/>`;
    }).join("");
    return `<linearGradient id="${id}" gradientUnits="userSpaceOnUse" x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}">${stopy}</linearGradient>`;
  }

  function definicje(p) {
    return `<defs>
      <clipPath id="${p}kolo"><circle cx="160" cy="166" r="130"/></clipPath>
      ${gradient(p + "przod", 50, -36, -30, 58, "#f9c98b", "#eaad68", "#d58f4c")}
      ${gradient(p + "bok", -66, -50, -36, 56, "#b9763f", "#94562f")}
      ${gradient(p + "gora", 50, -40, -60, -48, "#ffe9c4", "#f8d29a")}
      ${gradient(p + "klapaP", 58, -40, 72, -86, "#d79a5b", "#f6cb90")}
      ${gradient(p + "klapaL", -46, -36, -74, -80, "#c78647", "#f0be80")}
      ${gradient(p + "tasma", 20, -52, 0, -10, "#5fe0cd", "#1fb5a5")}
      ${gradient(p + "peleryna", -40, -60, -80, 10, "#4fdac7", "#1aa898", "#0c7f78")}
      ${gradient(p + "but", 0, -5, 0, 13, "#ff8a63", "#e64b35")}
      ${gradient(p + "n0", 160, 36, 160, 296, "#1d2356", "#3b3f86", "#6d63ad")}
      ${gradient(p + "n1", 160, 36, 160, 296, "#bfe8dd", "#e4f5d9")}
      ${gradient(p + "n2", 160, 36, 160, 296, "#8fd3f2", "#d9f1f7")}
      ${gradient(p + "n3", 160, 36, 160, 296, "#ff9d6b", "#ffc979", "#ffe7ae")}
      ${gradient(p + "n4", 235, 50, 85, 285, "#14123f", "#33206f", ["#7a3796", 0.72], ["#e0607f", 1])}
      ${gradient(p + "kadlub", 0, -34, 0, 34, ["#e6dff2", 0], ["#ffffff", 0.2], ["#f4eef8", 0.45], ["#c3b5da", 0.78], ["#8f7db4", 1])}
      ${gradient(p + "nos", 0, -26, 0, 26, ["#ff8f6a", 0], ["#ffb08d", 0.22], ["#f2543d", 0.5], ["#b52b3b", 1])}
      ${gradient(p + "statecznik", -50, -50, -90, 50, "#ff7d58", "#e2452f", "#a82638")}
      ${gradient(p + "dysza", 0, -20, 0, 20, "#8d86a8", "#c9c3dc", "#5a5279", "#352c52")}
      ${gradient(p + "szklo", 50, -14, 36, 14, "#a8f3ff", "#3fb4d8", "#1b5c94")}
      ${gradient(p + "pl1", -92, 0, -190, 0, ["#ff5a4a", 0], ["#ff3d6e", 0.55], ["#c62f9b", 1, 0])}
      ${gradient(p + "pl2", -92, 0, -165, 0, ["#ffb02e", 0], ["#ff7a2c", 0.7], ["#ff5a3c", 1, 0.2])}
      ${gradient(p + "pl3", -92, 0, -140, 0, "#fff3a6", "#ffc83a")}
      ${gradient(p + "cialo", 240, 150, 200, 262, "#ffe6bf", "#f5c78e", "#d99a5c")}
    </defs>`;
  }

  /* ---------- części postaci ---------- */

  // Kończyna z dwóch odcinków i zakończenia. Obrys i wypełnienie to dwie zsynchronizowane
  // warstwy, dzięki temu na zgięciu nie widać szwu.
  function konczyna(k) {
    const { x, y, a, b, katA, katB, katC = 0, koniec, klasa = "", grub = 10, barwa = "#e0a05c" } = k;
    const warstwa = (stroke, w, zKoncem) => `
      <g transform="translate(${x} ${y})"><g class="pk-a ${klasa}" transform="rotate(${katA})">
        <path d="M0 0V${a}" stroke="${stroke}" stroke-width="${w}"/>
        <g transform="translate(0 ${a})"><g class="pk-b ${klasa}" transform="rotate(${katB})">
          <path d="M0 0V${b}" stroke="${stroke}" stroke-width="${w}"/>
          ${zKoncem ? `<g transform="translate(0 ${b})"><g class="pk-c ${klasa}" transform="rotate(${katC})">${koniec}</g></g>` : ""}
        </g></g>
      </g></g>`;
    return `<g fill="none" stroke-linecap="round">${warstwa(OBRYS, grub + 7, false)}${warstwa(barwa, grub, true)}</g>`;
  }

  function but(p) {
    return `<g stroke="${OBRYS}" stroke-width="3.5" stroke-linejoin="round">
      <path d="M-9 -5Q-12 4 -11 11H21Q23 2 12 -1Q7 -3 6 -7Q-2 -10 -9 -5Z" fill="url(#${p}but)"/>
      <path d="M-12 9.5H21.500Q23.500 15 19 15H-9Q-13 15 -12 9.5Z" fill="#fff3df"/></g>
      <path d="M3 -3L8 -5M6 0L11 -2" stroke="#fff3df" stroke-width="2.2" stroke-linecap="round"/>`;
  }

  // Zwinięta dłoń z kciukiem, środek w (0,5).
  function dlon() {
    return `<g stroke="${OBRYS}" stroke-width="3.5" stroke-linejoin="round" fill="#f6c587">
      <path d="M-9 4Q-9 -5 0 -5Q9 -5 10 3Q10 14 0 14.5Q-9 14 -9 4Z"/><path d="M8 1Q2 3 3 8" fill="none" stroke-width="2.8" stroke-linecap="round"/></g>`;
  }

  const MINY = {
    sen: `
      <g fill="none" stroke="${OBRYS}" stroke-width="4" stroke-linecap="round">
        <path d="M-15 7Q-7 15 1 7M27 6Q35 14 43 6"/></g>
      <ellipse class="pk-usta-sen" cx="14" cy="26" rx="5" ry="5.5" fill="#6d2437" stroke="${OBRYS}" stroke-width="2.5"/>`,
    spokoj: `
      <g class="pk-mrug" fill="${OBRYS}"><ellipse cx="-6" cy="6" rx="7.5" ry="10.5"/><ellipse cx="36" cy="5" rx="7.5" ry="10.5"/>
        <g fill="#fff"><circle cx="-3" cy="1.5" r="3.2"/><circle cx="39" cy="0.5" r="3.2"/><circle cx="-8" cy="11" r="1.5"/><circle cx="34" cy="10" r="1.5"/></g></g>
      <g fill="none" stroke="${OBRYS}" stroke-width="3.5" stroke-linecap="round">
        <path d="M-14 -11Q-7 -15 0 -12M30 -13Q37 -16 43 -12"/><path d="M4 23Q15 34 26 22" stroke-width="4"/></g>`,
    zapal: `
      <g fill="${OBRYS}"><ellipse cx="-5" cy="7" rx="7.5" ry="10"/><ellipse cx="37" cy="6" rx="7.5" ry="10"/>
        <g fill="#fff"><circle cx="-1.5" cy="3.5" r="3"/><circle cx="40.5" cy="2.5" r="3"/></g></g>
      <path d="M-16 -9L4 -5M29 -6L47 -11" stroke="${OBRYS}" stroke-width="4.5" stroke-linecap="round"/>
      <path d="M1 23Q16 27 31 21Q30 40 16 40Q3 40 1 23Z" fill="#7c2338" stroke="${OBRYS}" stroke-width="3.5" stroke-linejoin="round"/>
      <path d="M8 36Q16 29 24 35Q20 38.5 16 38.5Q11 38.5 8 36Z" fill="#ff7d6e"/>
      <path d="M4 25.5Q16 28.5 28.5 24L27.500 28Q16 32 5 29Z" fill="#fff"/>`,
    zaciety: `
      <g fill="${OBRYS}"><path d="M-15 0L4 6Q5 19 -4 19Q-15 18 -15 0Z"/><path d="M47 -2L28 5Q27 18 37 18Q47 17 47 -2Z"/>
        <g fill="#fff"><circle cx="-2.5" cy="9" r="2.9"/><circle cx="40" cy="7" r="2.9"/></g></g>
      <path d="M-19 -9L6 0M51 -11L26 -1" stroke="${OBRYS}" stroke-width="6" stroke-linecap="round"/>
      <path d="M-4 25Q16 31 38 22Q39 45 18 46Q-2 46 -4 25Z" fill="#7c2338" stroke="${OBRYS}" stroke-width="3.8" stroke-linejoin="round"/>
      <path d="M6 41Q17 32 29 39Q25 43.8 18 43.8Q10 44 6 41Z" fill="#ff7d6e"/>
      <path d="M-1.5 27.8Q17 33 35.7 25L35 30.5Q17 37.5 -0.5 32.5Z" fill="#fff"/>`,
  };

  // Karton: przód zwrócony lekko w prawo, bok w cieniu po lewej, klapki jak uszy.
  function karton(p, o) {
    const { mina, katL = 0, katP = 0, spirala = false } = o;
    const rys = `stroke="${OBRYS}" stroke-width="4" stroke-linejoin="round"`;
    const fala = (x1, y1, x2, y2, n) => { // karby tektury na krawędzi klapki
      let d = "";
      for (let i = 1; i < n; i++) {
        const t = i / n, x = x1 + (x2 - x1) * t, y = y1 + (y2 - y1) * t;
        d += `M${x.toFixed(1)} ${y.toFixed(1)}l1.500 4`;
      }
      return `<path d="${d}" stroke="#a5673a" stroke-width="1.6" stroke-linecap="round"/>`;
    };
    return `
      <g transform="translate(-52 -41)"><g class="pk-klapaL" transform="rotate(${katL})"><g transform="translate(52 41)">
        <path d="M-38 -32L-66 -50L-88 -83L-57 -70Z" fill="url(#${p}klapaL)" ${rys}/>
        <path d="M-88 -83L-57 -70L-56 -64L-85 -77Z" fill="#ffe3b8"/>
        ${fala(-87, -82, -57, -70, 5)}
      </g></g></g>
      <g transform="translate(42 -45)"><g class="pk-klapaP" transform="rotate(${katP})"><g transform="translate(-42 45)">
        <path d="M58 -36L26 -54L53 -87L88 -67Z" fill="url(#${p}klapaP)" ${rys}/>
        <path d="M53 -87L88 -67L85 -62L51 -82Z" fill="#fff0d2"/>
        ${fala(53, -87, 88, -67, 6)}
      </g></g></g>
      <path d="M-38 -32L-66 -50L-62 34L-36 56Z" fill="url(#${p}bok)" ${rys}/>
      <path d="M58 -36L26 -54L-66 -50L-38 -32Z" fill="url(#${p}gora)" ${rys}/>
      <path d="M42 -45L-52 -41" stroke="#c98d50" stroke-width="2.5"/>
      <path d="M58 -36L-38 -32L-36 56L52 58Z" fill="url(#${p}przod)" ${rys}/>
      <path d="M54 -32.5L-34 -29" stroke="#ffe6bd" stroke-width="3" stroke-linecap="round" opacity=".85"/>
      <path d="M-34 38Q8 50 53 34L49.500 55.5L-34 53.5Z" fill="#a85f2e" opacity=".2"/>
      <path d="M-55 -8L-46 -1V9L-55 2Z" fill="#4a2430" stroke="#4a2430" stroke-width="3" stroke-linejoin="round"/>
      <path d="M-56 18V28M-59 20L-56 16L-53 24M-47 25V36M-50 28L-47 24L-44 32" stroke="#6b3a24" stroke-width="2.2" fill="none" stroke-linecap="round" stroke-linejoin="round" opacity=".75"/>
      ${spirala ? "" : `
      <path d="M-8 -51.8L-32 -50.8L-2 -34L22 -35Z" fill="#7feadb"/>
      <g transform="translate(10 -34)"><g class="pk-grzywka"><g transform="translate(-10 34)">
        <path d="M-2 -34L22 -35L22 -16L17 -20L13.500 -14.5L9 -19L5 -13.5L1 -18L-2 -14Z" fill="url(#${p}tasma)"/>
        <path d="M17 -34.5V-21" stroke="#c9fff4" stroke-width="2.5" opacity=".7"/>
      </g></g></g>
      <path d="M-8 -51.8L-32 -50.8L-2 -34L22 -35Z" fill="none" stroke="#138d83" stroke-width="1.5" opacity=".5"/>
      <g fill="#ff7a5c" opacity=".5"><ellipse cx="-22" cy="22" rx="7.5" ry="5"/><ellipse cx="47" cy="20" rx="5" ry="5"/></g>`}
      ${mina ? MINY[mina] : ""}`;
  }

  /* ---------- sceny ---------- */

  const chmura = (x, y, s, klasa, barwa = "#fff", krycie = 0.9) =>
    `<g transform="translate(${x} ${y}) scale(${s})"><path class="${klasa}" d="M-34 12Q-46 12 -44 1Q-42 -8 -31 -7Q-27 -22 -11 -20Q-3 -31 11 -24Q21 -20 21 -10Q36 -12 39 -1Q41 12 28 12Z" fill="${barwa}" opacity="${krycie}"/></g>`;
  const gwiazda = (x, y, r, klasa = "") =>
    `<g transform="translate(${x} ${y}) scale(${r})"><path class="pk-gwiazda ${klasa}" d="M0 -5Q.6 -.6 5 0Q.6 .6 0 5Q-.6 .6 -5 0Q-.6 -.6 0 -5Z" fill="#fff6d0"/></g>`;
  const kolo = (p, n, wnetrze) =>
    `<g clip-path="url(#${p}kolo)"><rect x="28" y="34" width="264" height="264" fill="url(#${p}n${n})"/>${wnetrze}</g>`;

  function drzemka(p) {
    const podeszwa = (x, kat) => `<g transform="translate(${x} 247) rotate(${kat})" stroke="${OBRYS}" stroke-width="4">
      <path d="M-14 6Q-17 -20 1 -20Q18 -19 15 6Q13 17 0 17Q-12 17 -14 6Z" fill="url(#${p}but)"/>
      <path d="M-8.5 5Q-11 -14 1 -14Q12 -13 9.5 5Q8 11.5 0 11.5Q-7.5 11.5 -8.5 5Z" fill="#fff3df" stroke="none"/>
      <path d="M-5 -5H6M-6 1H6" stroke="#e2bf98" stroke-width="2.5" stroke-linecap="round"/></g>`;
    return kolo(p, 0, `
        <circle cx="236" cy="92" r="40" fill="#fff1c2" opacity=".12"/>
        <path d="M242 62A28 28 0 1 0 264 102A23 23 0 0 1 242 62Z" fill="#ffeab0"/>
        ${gwiazda(84, 88, 1.5)}${gwiazda(118, 62, 1, "pk-g2")}${gwiazda(56, 150, 1, "pk-g3")}${gwiazda(272, 158, 1.2, "pk-g2")}
        <path d="M20 246Q90 226 170 236T310 236V310H20Z" fill="#4b4590"/>
        <path d="M20 262Q120 248 310 262V310H20Z" fill="#38336f"/>`) + `
      <ellipse cx="158" cy="257" rx="88" ry="11" fill="#17143c" opacity=".45"/>
      <g transform="translate(158 252)"><g class="pk-oddech"><g transform="translate(-4 -62) scale(1.14)">
        ${karton(p, { mina: "sen", katL: -46, katP: 40 })}
      </g></g></g>
      ${konczyna({ x: 104, y: 220, a: 13, b: 19, katA: 4, katB: -72, katC: 0, koniec: dlon(), klasa: "pk-stoi" })}
      ${konczyna({ x: 211, y: 220, a: 13, b: 17, katA: -4, katB: 72, katC: 0, koniec: `<g transform="scale(-1 1)">${dlon()}</g>`, klasa: "pk-stoi" })}
      ${podeszwa(126, -14)}${podeszwa(196, 14)}
      <g fill="none" stroke="#fff6d0" stroke-linecap="round" stroke-linejoin="round">
        <g transform="translate(150 100)"><path class="pk-zet" d="M0 0H12L0 14H12" stroke-width="5"/></g>
        <g transform="translate(172 64)"><path class="pk-zet pk-zet2" d="M0 0H17L0 20H17" stroke-width="6"/></g>
      </g>`;
  }

  function slimak(p) {
    return kolo(p, 1, `
        <circle cx="86" cy="92" r="20" fill="#fff6cf"/>
        ${chmura(214, 84, 0.8, "pk-dryf")}
        <path d="M20 214Q90 176 170 208T310 196V310H20Z" fill="#a5d98f"/>
        <path d="M20 252Q150 240 310 250V310H20Z" fill="#6fbf77"/>
        <g stroke="#3f9a62" stroke-width="5" stroke-linecap="round" fill="none"><path d="M112 283Q110 276 104 273M117 283Q118 275 124 271M208 285Q206 278 200 275M213 285Q214 276 220 273"/></g>
        <ellipse cx="164" cy="261" rx="112" ry="8" fill="#2c6b4c" opacity=".35"/>`) + `
      <g transform="translate(60 260)"><g class="pk-pelz"><g transform="translate(-60 -260)">
        <path d="M46 257Q70 238 98 226H198Q214 226 215 204Q214 164 240 160Q274 158 274 192Q274 208 268 222Q258 260 226 260H56Q42 262 46 257Z" fill="url(#${p}cialo)" stroke="${OBRYS}" stroke-width="4.5" stroke-linejoin="round"/>
        <path d="M60 254Q140 248 222 252Q248 250 258 226" stroke="#b9743f" stroke-width="5" fill="none" stroke-linecap="round" opacity=".45"/>
        <g class="pk-czulki">
          <g fill="none" stroke-linecap="round"><path d="M232 168Q226 150 224 136M260 166Q266 148 270 134" stroke="${OBRYS}" stroke-width="14"/><path d="M232 170Q226 150 224 136M260 168Q266 148 270 134" stroke="#fbd6a3" stroke-width="6.5"/></g>
          <g stroke="${OBRYS}" stroke-width="3.5"><circle cx="223" cy="128" r="14.5" fill="#fff"/><circle cx="271" cy="126" r="14.5" fill="#fff"/></g>
          <g fill="${OBRYS}"><circle cx="227" cy="131" r="6.5"/><circle cx="275" cy="129" r="6.5"/></g>
          <g fill="#fff"><circle cx="229.5" cy="128.5" r="2.2"/><circle cx="277.5" cy="126.5" r="2.2"/></g>
          <g fill="#eebd80" stroke="${OBRYS}" stroke-width="3.5" stroke-linejoin="round"><path d="M208.500 127A14.500 14.5 0 0 1 237.5 127Z"/><path d="M256.500 125A14.500 14.5 0 0 1 285.5 125Z"/></g>
        </g>
        <path d="M242 202Q252 210 263 201" stroke="${OBRYS}" stroke-width="4" fill="none" stroke-linecap="round"/>
        <g fill="#ff7a5c" opacity=".55"><ellipse cx="232" cy="198" rx="6.5" ry="4.5"/><ellipse cx="268" cy="194" rx="4" ry="4.5"/></g>
        <g transform="translate(132 172) rotate(-9)"><g class="pk-skorupa"><g transform="scale(1.08)">
          ${karton(p, { spirala: true, katL: -8, katP: 10 })}
          <g fill="none" stroke-linecap="round" transform="translate(10 13)">
            <path d="M0 0C5 -5 11 2 5 8C-3 15 -15 7 -13 -5C-11 -19 9 -24 20 -12C32 3 22 25 2 28C-13 30 -25 24 -30 14" stroke="#0f7f78" stroke-width="11.5"/>
            <path d="M0 0C5 -5 11 2 5 8C-3 15 -15 7 -13 -5C-11 -19 9 -24 20 -12C32 3 22 25 2 28C-13 30 -25 24 -30 14" stroke="#2cc4b2" stroke-width="7.5"/>
            <path d="M-8 -11C-2 -20 10 -20 18 -10" stroke="#a9f5e9" stroke-width="2.5"/>
          </g>
        </g></g></g>
      </g></g></g>`;
  }

  // Wspólny układ dla spaceru i sprintu: dalsza ręka i noga za kartonem, bliższe przed nim.
  function piechur(p, o) {
    const { klasa, mina, katL, katP, noga, dalszaNoga, reka, dalszaReka } = o;
    const B = "#c4824a"; // dalsze kończyny ciemniejsze
    return `
      ${konczyna({ x: 26, y: 48, a: 27, b: 27, ...dalszaNoga, koniec: but(p), klasa: klasa + "-noga pk-dalsza", barwa: B })}
      ${konczyna({ x: 57, y: 18, a: 20, b: 19, ...dalszaReka, koniec: dlon(), klasa: klasa + "-reka pk-blizsza", grub: 9, barwa: B })}
      ${konczyna({ x: -14, y: 50, a: 28, b: 28, ...noga, koniec: but(p), klasa: klasa + "-noga pk-blizsza" })}
      ${karton(p, { mina, katL, katP })}
      ${konczyna({ x: -46, y: 22, a: 20, b: 19, ...reka, koniec: dlon(), klasa: klasa + "-reka pk-dalsza", grub: 9 })}`;
  }

  function spacer(p) {
    return kolo(p, 2, `
        <circle cx="238" cy="88" r="21" fill="#ffe07a"/><circle cx="238" cy="88" r="31" fill="#ffe07a" opacity=".3"/>
        ${chmura(92, 96, 0.75, "pk-dryf")}
        <path d="M20 222Q80 184 150 212T310 202V310H20Z" fill="#b4e0a0"/>
        <g class="pk-tlo-spacer">${[0, 288].map((dx) => `<g transform="translate(${dx} 0)">
          <path d="M44 254Q42 230 60 230Q66 216 80 224Q96 222 94 254Z" fill="#7cc583"/><path d="M226 254Q226 236 240 236Q252 226 262 238Q274 240 272 254Z" fill="#7cc583"/></g>`).join("")}</g>
        <rect x="20" y="252" width="290" height="60" fill="#f1d7a6"/><path d="M20 253H310" stroke="#d9b67c" stroke-width="4"/>
        <g class="pk-tlo-spacer" stroke="#d9b67c" stroke-width="5" stroke-linecap="round">${[0, 288].map((dx) => `<path transform="translate(${dx} 0)" d="M60 281H84M150 275H164M226 284H252"/>`).join("")}</g>`) + `
      <ellipse class="pk-cien-spacer" cx="156" cy="264" rx="60" ry="7" fill="#8a5a34" opacity=".35"/>
      <g transform="translate(156 138)"><g class="pk-podskok">
        <g transform="scale(1.05)">${piechur(p, {
      klasa: "pk-idz", mina: "spokoj", katL: 0, katP: 0,
      noga: { katA: 24, katB: 18, katC: -20 }, dalszaNoga: { katA: -28, katB: 4, katC: 10 },
      reka: { katA: -26, katB: -34 }, dalszaReka: { katA: 10, katB: -30 },
    })}</g></g></g>`;
  }

  function sprint(p) {
    const kurz = (x, y, r, k) => `<g transform="translate(${x} ${y})"><circle class="pk-kurz ${k}" r="${r}" fill="#fff4dc"/></g>`;
    return kolo(p, 3, `
        <circle cx="222" cy="150" r="62" fill="#fff0b8" opacity=".55"/><circle cx="222" cy="150" r="42" fill="#fff6d2" opacity=".8"/>
        <path d="M20 226Q70 190 120 216T220 208T310 216V310H20Z" fill="#e8805a"/>
        <rect x="20" y="254" width="290" height="60" fill="#c95b4c"/><path d="M20 255H310" stroke="#a9434a" stroke-width="4"/>
        <g class="pk-tlo-sprint" stroke="#ffd9a0" stroke-width="6" stroke-linecap="round">${[0, 288].map((dx) => `<path transform="translate(${dx} 0)" d="M40 280H98M158 280H216M270 280H290"/>`).join("")}</g>
        <g class="pk-smugi" stroke="#fff" stroke-width="5" stroke-linecap="round" opacity=".85"><path d="M40 118H96"/><path class="pk-s2" d="M30 160H74"/><path class="pk-s3" d="M44 204H84"/><path class="pk-s2" d="M150 62H206"/></g>
        ${kurz(98, 256, 12, "")}${kurz(80, 250, 15, "pk-s2")}${kurz(66, 260, 10, "pk-s3")}`) + `
      <ellipse class="pk-cien-sprint" cx="160" cy="266" rx="58" ry="7" fill="#6e2436" opacity=".4"/>
      <g transform="translate(166 134)"><g class="pk-sus"><g transform="rotate(13) scale(1.02)">
        ${piechur(p, {
      klasa: "pk-biegnij", mina: "zapal", katL: -30, katP: -30,
      noga: { katA: 46, katB: 42, katC: -14 }, dalszaNoga: { katA: -72, katB: 48, katC: 4 },
      reka: { katA: -40, katB: -88 }, dalszaReka: { katA: -46, katB: -70 },
    })}</g></g></g>`;
  }

  function rakieta(p) {
    const rys = `stroke="${OBRYS}" stroke-width="4" stroke-linejoin="round"`;
    const dym = (x, y, r, k) => `<g transform="translate(${x} ${y})"><circle class="pk-dym ${k}" r="${r}"/></g>`;
    return kolo(p, 4, `
        ${gwiazda(150, 62, 1.5)}${gwiazda(262, 206, 1.6, "pk-g2")}${gwiazda(206, 58, 0.9, "pk-g3")}${gwiazda(246, 82, 1.1)}${gwiazda(52, 176, 1.1, "pk-g2")}${gwiazda(226, 258, 1, "pk-g3")}
        <g transform="translate(160 166) rotate(-38)"><g stroke="#fff" stroke-linecap="round" stroke-width="4">
          <path class="pk-ped" d="M20 82H86" opacity=".55"/><path class="pk-ped pk-s2" d="M-60 104H-8" opacity=".4"/><path class="pk-ped pk-s3" d="M36 -108H92" opacity=".5"/></g></g>
        ${chmura(238, 292, 1.25, "pk-mija", "#f58ca0", 0.9)}${chmura(150, 298, 1.3, "pk-mija pk-s2", "#ffb3a6", 0.95)}
        <path d="M150 214L20 250V330H96L176 238Z" fill="#ff9e8a" opacity=".28"/>
        <g fill="#ffc2b8">${dym(92, 262, 24, "")}${dym(70, 236, 17, "pk-s2")}${dym(122, 276, 20, "pk-s3")}</g>`) + `
      <g class="pk-lot"><g transform="translate(184 194) rotate(-38) scale(1.03)">
        <g fill="#ffc83a"><g transform="translate(-138 -27)"><circle class="pk-iskra" r="3.6"/></g><g transform="translate(-126 30)"><circle class="pk-iskra pk-s2" r="3"/></g><g transform="translate(-160 24)"><circle class="pk-iskra pk-s3" r="2.4" fill="#ff7a5c"/></g></g>
        <g transform="translate(-92 0)"><g class="pk-pl1"><path transform="translate(92 0)" d="M-90 -19C-118 -34 -140 -14 -192 -3C-160 0 -176 8 -184 13C-142 18 -118 32 -90 19Z" fill="url(#${p}pl1)"/></g>
          <g class="pk-pl2"><path transform="translate(92 0)" d="M-90 -15C-114 -25 -132 -10 -168 0C-134 10 -114 25 -90 15Z" fill="url(#${p}pl2)"/></g>
          <g class="pk-pl3"><path transform="translate(92 0)" d="M-90 -10C-108 -16 -122 -5 -142 0C-122 6 -108 16 -90 10Z" fill="url(#${p}pl3)"/></g>
          <g class="pk-pl4"><path transform="translate(92 0)" d="M-90 -5.5C-102 -8 -110 -2 -118 0C-110 2 -102 8 -90 5.5Z" fill="#fff"/></g></g>
        <path d="M-40 -22C-62 -34 -72 -54 -100 -56C-96 -40 -92 -24 -80 -12Z" fill="url(#${p}statecznik)" ${rys}/>
        <path d="M-78 -15L-94 -20V20L-78 15Z" fill="url(#${p}dysza)" ${rys}/>
        <path d="M-40 22C-60 36 -74 56 -104 58C-98 40 -92 24 -80 12Z" fill="url(#${p}statecznik)" ${rys}/>
        ${konczyna({ x: 2, y: 8, a: 14, b: 27, katA: 0, katB: 4, katC: 26, koniec: but(p), klasa: "pk-stoi", barwa: "#c4824a" })}
        <path d="M-80 -17C-50 -34 10 -38 66 -25L66 25C10 38 -50 34 -80 17Q-84 0 -80 -17Z" fill="url(#${p}kadlub)" ${rys}/>
        <path d="M-70 -14C-40 -26 10 -29 60 -19" fill="none" stroke="#fff" stroke-width="5" stroke-linecap="round"/>
        <path d="M-66 16C-36 27 14 29 56 20" fill="none" stroke="#ff9ec0" stroke-width="3" stroke-linecap="round" opacity=".75"/>
        <path d="M66 -25C90 -19 108 -10 118 -3Q121 0 118 3C108 10 90 19 66 25Q71 0 66 -25Z" fill="url(#${p}nos)" ${rys}/>
        <path d="M59 -26.5L66 -25Q71 0 66 25L59 26.5Q64 0 59 -26.5Z" fill="#2cc4b2" ${rys}/>
        <path d="M78 -15Q93 -10 103 -4" stroke="#ffe0cf" stroke-width="4.5" stroke-linecap="round" fill="none"/>
        <path d="M-58 -26Q-64 0 -58 26" fill="none" stroke="#8d7cb0" stroke-width="2.5"/>
        <g fill="#8d7cb0"><circle cx="-50" cy="-19" r="1.7"/><circle cx="-52" cy="-7" r="1.7"/><circle cx="-52" cy="7" r="1.7"/><circle cx="-50" cy="19" r="1.7"/></g>
        <path d="M-50 3Q-78 -5 -106 3Q-80 14 -50 10Z" fill="#f2583f" ${rys}/>
        <circle cx="42" cy="4" r="16" fill="#ffc94f" ${rys}/><circle cx="42" cy="4" r="10" fill="url(#${p}szklo)" stroke="${OBRYS}" stroke-width="3"/>
        <path d="M37 1Q40 -4 46 -3" stroke="#fff" stroke-width="2.8" stroke-linecap="round" fill="none"/>
        <g transform="translate(-14 -72) rotate(15)"><g class="pk-jezdziec"><g transform="scale(.8)">
          <g transform="translate(-30 -40) scale(.89 .96)"><g class="pk-peleryna"><g transform="translate(30 40)">
            <path d="M-20 -52C-62 -92 -94 -46 -142 -80L-137 -66L-151 -62L-142 -50L-156 -42L-146 -31L-158 -20L-147 -12L-153 1C-118 16 -98 -20 -48 34Z" fill="url(#${p}peleryna)" ${rys}/>
            <path d="M-48 -63C-78 -72 -100 -52 -130 -65" stroke="#b5fff2" stroke-width="4.5" fill="none" stroke-linecap="round"/>
            <path d="M-60 -34C-88 -54 -108 -26 -136 -40M-54 6C-76 -22 -100 -6 -130 -8" stroke="#0a6b68" stroke-width="4" fill="none" stroke-linecap="round" opacity=".7"/>
          </g></g></g>
          ${konczyna({ x: 52, y: 14, a: 28, b: 27, katA: -104, katB: -34, koniec: dlon(), klasa: "pk-piesc", barwa: "#c4824a" })}
          ${karton(p, { mina: "zaciety", katL: 26, katP: -26 })}
        </g></g></g>
        ${konczyna({ x: -46, y: -56, a: 19, b: 19, katA: 34, katB: -58, koniec: dlon(), klasa: "pk-stoi", grub: 9 })}
        ${konczyna({ x: -26, y: -28, a: 27, b: 24, katA: -46, katB: 84, katC: -40, koniec: but(p), klasa: "pk-stoi" })}
      </g></g>`;
  }

  /* ---------- API ---------- */

  function wstaw(element) {
    const p = `pk${++licznik}-`;
    const sceny = [drzemka, slimak, spacer, sprint, rakieta];
    const svg = `<svg class="paczek" viewBox="0 0 320 320" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="${OPISY[0]}">
      ${definicje(p)}${sceny.map((s, i) => `<g class="pk-scena pk-scena${i}${i ? "" : " pk-aktywna"}">${s(p)}</g>`).join("")}</svg>`;
    element.innerHTML = svg;
    const korzen = element.querySelector("svg.paczek");
    const grupy = korzen.querySelectorAll(".pk-scena");
    let obecny = 0;
    return {
      bieg(n) {
        n = Math.max(0, Math.min(4, Math.round(Number(n)) || 0));
        if (n === obecny) return;
        grupy[obecny].classList.remove("pk-aktywna");
        grupy[n].classList.add("pk-aktywna");
        korzen.setAttribute("aria-label", OPISY[n]);
        obecny = n;
      },
      stop() { korzen.classList.add("pk-stop"); },
      start() { korzen.classList.remove("pk-stop"); },
    };
  }

  // Zasłonięte lub zminimalizowane okno: wszystkie animacje stoją.
  const widocznosc = () => document.documentElement.classList.toggle("pk-ukryte", document.hidden);
  document.addEventListener("visibilitychange", widocznosc);
  widocznosc();

  window.Paczek = { wstaw };
})();
