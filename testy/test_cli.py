# Testy prawdziwego szw.exe: polecenia, serwer, grupy, Kosz (tylko pliki testowe), prognoza.
# Użycie: py -3.12 testy\test_cli.py [szw.exe] [nazwa_testu...]
import hashlib, json, os, queue, random, shutil, subprocess, sys, tempfile, threading, time, traceback
from pathlib import Path
import wersja

ARG = sys.argv[1:]
SZW = ARG.pop(0) if ARG and ARG[0].lower().endswith('.exe') else str(Path(__file__).parents[1] / 'target/release/szw.exe')
SIEDEM = os.environ.get('SZW_7ZIP') or r'C:\Program Files\7-Zip\7z.exe'
BAZA = Path(tempfile.gettempdir()) / 'szw_testy/cli' / str(os.getpid())
UKRYTE = 0x08000000
os.environ.setdefault('SZW_BEZ_USTEPOWANIA', '1')  # inne programy na komputerze nie mogą zamieniać testów w czekanie
os.environ['SZW_DANE'] = str(BAZA / 'dane_uzytkownika')  # klucz tego komputera nie trafia do prawdziwego profilu


def szw(*a, ok=True, wej=None):
    r = subprocess.run([SZW, *map(str, a)], capture_output=True, input=wej, creationflags=UKRYTE, timeout=300)
    wy, bl = r.stdout.decode('utf-8'), r.stderr.decode('utf-8')
    if ok is not None:
        assert (r.returncode == 0) == ok, f'kod {r.returncode}: {a}\n{wy}\n{bl}'
    return wy, bl


def js(*a, ok=True):
    wy, _ = szw(*a, '--json', ok=ok)
    return json.loads(wy.strip().splitlines()[-1])


def odcisk(f):
    f = Path(f)
    return {str(p.relative_to(f)): hashlib.sha256(p.read_bytes()).hexdigest() if p.is_file() else 'folder' for p in f.rglob('*')}


def dane(f, mb=1, ziarno=1):
    r = random.Random(ziarno)
    slowa = ['apteka', 'zażółć', 'lek', 'suma', 'gęślą', 'wiersz', 'kod', 'tabela']
    (f / 'pod folder/pusty').mkdir(parents=True)
    (f / 'zażółć.txt').write_text(' '.join(r.choice(slowa) + str(r.randrange(999)) for _ in range(int(mb * 100_000))), encoding='utf-8')
    (f / 'pod folder/los.bin').write_bytes(r.randbytes(200_000))
    (f / 'pod folder/zero.dat').write_bytes(b'')
    return f


class Serwer:
    def __init__(s, exe=None, **env):
        s.p = subprocess.Popen([exe or SZW, 'serwer'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, creationflags=UKRYTE, env={**os.environ, **env})
        s.wsz, s.k = [], queue.Queue()
        threading.Thread(target=s._czytaj, daemon=True).start()
        assert s.czekaj(lambda w: w['typ'] == 'gotowy')['wersja'] == wersja.NUMER

    def _czytaj(s):
        for w in s.p.stdout:
            w = json.loads(w.decode('utf-8'))
            s.wsz.append(w)
            s.k.put(w)

    def slij(s, *polecenia):
        s.p.stdin.write(''.join(json.dumps(x, ensure_ascii=False) + '\n' for x in polecenia).encode('utf-8'))
        s.p.stdin.flush()

    def czekaj(s, war, t=120):
        for w in list(s.wsz):
            if war(w):
                return w
        kon = time.time() + t
        while time.time() < kon:
            try:
                w = s.k.get(timeout=0.5)
            except queue.Empty:
                continue
            if war(w):
                return w
        raise AssertionError(f'nie doczekano; ostatnie: {s.wsz[-5:]}')

    def koniec(s, id, t=400):
        return s.czekaj(lambda w: w['typ'] == 'koniec' and w['id'] == id, t)

    def zrob(s, id, cmd, **p):
        s.slij({'cmd': cmd, 'id': id, **p})
        return s.koniec(id)

    def zamknij(s, t=120):
        if not s.p.stdin.closed:
            s.p.stdin.close()
        return s.p.wait(t)


def test_obieg_i_wybor(f):
    d = dane(f / 'dane')
    w = js('spakuj', f / 'a.szw', d)
    assert w['ok'] and w['wynik']['test'] == 'PASS' and w['wynik']['plikow'] == 3, w
    szw('rozpakuj', f / 'a.szw', f / 'wy')
    assert odcisk(f / 'wy/dane') == odcisk(d)
    l = js('lista', f / 'a.szw')['wynik']
    assert l['format'] == 'szw' and {'dane/zażółć.txt', 'dane/pod folder/pusty'} <= {x['n'] for x in l['wpisy']}
    szw('rozpakuj', f / 'a.szw', f / 'cz', 'dane/zażółć.txt')
    assert [p.name for p in (f / 'cz').rglob('*') if p.is_file()] == ['zażółć.txt']
    assert js('sprawdz', f / 'a.szw')['wynik']['stan'] == 'dobre'
    assert '100' in szw('prognoza', d)[0] or 'poziom' in szw('prognoza', d)[0]
    szw('rozpakuj', f / 'nie_ma.szw', f / 'x', ok=False)
    szw('bzdura', ok=False)
    szw('spakuj', f / 'b.szw', d, '--poziom', '13', ok=False)
    assert not (f / 'b.szw').exists()



def test_turbo_i_duze_pliki(f):
    d = f / 'dane'
    d.mkdir()
    r = random.Random(4)
    M = 1 << 20
    blok = r.randbytes(3 * M)
    # granice porcji odczytu (16 MB) i powtórki po obu ich stronach; pliki do 64 MB idą inną drogą
    (d / 'duzy.bin').write_bytes((blok + b'abc' * 700_000 + r.randbytes(5 * M + 7)) * 8 + blok)
    (d / 'rowno.bin').write_bytes(b'0123456789abcdef' * (5 * M))
    (d / 'maly.txt').write_text('mały plik ' * 5000, encoding='utf-8')
    wzor = odcisk(d)
    for nazwa, opcje in (('t', ['--turbo']), ('b', ['--poziom', '0', '--bez-duplikatow', '--bez-testu']), ('p', ['--poziom', '1'])):
        w = js('spakuj', f / f'{nazwa}.szw', d, *opcje)['wynik']
        assert w['duplikaty'] == 0 if nazwa != 'p' else w['duplikaty'] > 20 * M, w
        szw('rozpakuj', f / f'{nazwa}.szw', f / nazwa)
        assert odcisk(f / nazwa / 'dane') == wzor, nazwa
        shutil.rmtree(f / nazwa)
    s = Serwer()
    w = s.zrob('q', 'prognoza', wejscie=[str(d)], naprawa=0, turbo=True, test_po=False)['wynik']['poziomy'][1]
    po = (f / 't.szw').stat().st_size
    assert w['rozmiar_min'] * .9 <= po <= w['rozmiar_max'] * 1.1, (w, po)
    assert s.zamknij() == 0


def test_prognoza_ciezszych_poziomow(f):
    """Dane bardzo różnej ściśliwości z odległymi powtórkami: cięższy poziom nie może obiecywać gorszego wyniku niż szybki."""
    d = f / 'dane'
    d.mkdir()
    r = random.Random(9)
    M = 1 << 20
    baza = r.randbytes(20 * M)
    for i in range(12):
        (d / f'kopia{i:02}.dat').write_bytes(baza[i * M // 2:] + bytes([i]) * M)
        (d / f'log{i:02}.txt').write_text(f'wiersz {i} zdarzenie\n' * 200_000, encoding='utf-8')
        (d / f'szum{i:02}.dat').write_bytes(r.randbytes((i % 3) * M + 5))
    s = Serwer()
    s.slij({'cmd': 'prognoza', 'id': 'q', 'wejscie': [str(d)], 'naprawa': 3})
    w = s.koniec('q')['wynik']
    p = w['poziomy']
    for x in p[4:]:
        assert x['rozmiar_max'] <= p[3]['rozmiar_max'] * 1.03 and x['rozmiar_max'] <= w['bajty'] * 1.05, (x, p[3])
    kroki = [x for x in s.wsz if x['typ'] == 'prognoza']
    assert kroki and all(x['id'] == 'q' and x['zrobione'] <= max(x['wszystko'], 0) or x['etap'] == 'Szukam plików' for x in kroki), kroki
    assert s.zamknij() == 0


def test_wynik_ostatni(f):
    # wolny odbiorca: długi wynik czeka w potoku, a wątek postępu nie może dopisać wiersza po nim
    d = f / 'duzo'
    d.mkdir()
    for n in range(1500):
        (d / f'plik_{n:04}.txt').write_text(str(n))
    szw('spakuj', f / 'a.szw', d, '--poziom', 0)
    for _ in range(5):
        p = subprocess.Popen([SZW, 'lista', str(f / 'a.szw'), '--json'], stdout=subprocess.PIPE, creationflags=UKRYTE)
        time.sleep(0.7)
        typy = [json.loads(w)['typ'] for w in p.communicate(timeout=60)[0].decode('utf-8').splitlines()]
        assert p.returncode == 0 and typy[-1] == 'koniec' and typy.count('koniec') == 1, typy


def test_szyfry_i_klucze(f):
    d = dane(f / 'dane', 0.2)
    nazwy = 'xchacha20 chacha20 aes-gcm-128 aes-gcm-192 aes-gcm-256 aes-gcm-siv aes-ctr aegis ascon serpent-192 twofish camellia-256 aria-192 kaskada2 kaskada3 aes-gcm-256+serpent-128'.split()
    for i, s in enumerate(nazwy):
        a = f / f'{i}.szw'
        kdf = ['argon2id', 'scrypt', 'pbkdf2'][i % 3]
        szw('spakuj', a, d, '--szyfr', s, '--haslo', 'tajne', '--poziom', 1, '--kdf', kdf, '--sila', 0)
        szw('rozpakuj', a, f / f'wy{i}', '--haslo', 'tajne')
        assert odcisk(f / f'wy{i}/dane') == odcisk(d), s
        r = js('rozpakuj', a, f / 'zle', '--haslo', 'inne', ok=False)
        assert r['haslo'] is True and 'HASLO' not in r['blad'], r
        assert 'zażółć'.encode() not in a.read_bytes()
        assert not (f / 'zle').exists() or not any(p.is_file() for p in (f / 'zle').rglob('*'))
    # hasło z potoku, brak hasła
    szw('rozpakuj', f / '0.szw', f / 'potok', '--haslo', '-', wej='tajne\r\n'.encode())
    assert js('lista', f / '0.szw', ok=False)['haslo'] is True
    # klucze: prywatny z hasłem i bez, zamykanie samym publicznym
    k = js('klucz-nowy', f / 'ja.szwklucz')['wynik']
    assert len(k['odcisk']) > 8
    szw('klucz-nowy', f / 'ja.szwklucz', ok=False)
    szw('klucz-nowy', f / 'chr.szwklucz', '--haslo-klucza', 'kk')
    szw('spakuj', f / 'k.szw', d, '--klucz', f / 'ja.szwpub', '--klucz', f / 'chr.szwpub', '--poziom', 1)
    szw('rozpakuj', f / 'k.szw', f / 'k1', '--klucz', f / 'ja.szwklucz')
    szw('rozpakuj', f / 'k.szw', f / 'k2', '--klucz', f / 'chr.szwklucz', '--haslo-klucza', 'kk')
    assert odcisk(f / 'k1') == odcisk(f / 'k2') and odcisk(f / 'k1/dane') == odcisk(d)
    assert js('rozpakuj', f / 'k.szw', f / 'k3', '--klucz', f / 'chr.szwklucz', ok=False)['haslo'] is True
    # zamki
    i = js('info', f / 'k.szw')['wynik']
    assert i['zaszyfrowane'] and len(i['zamki']) == 2, i
    szw('zamek-dodaj', f / 'k.szw', '--nowe-haslo', 'h2', '--klucz', f / 'ja.szwklucz')
    szw('zmien-haslo', f / 'k.szw', '--nowe-haslo', 'h3', '--haslo', 'h2')
    szw('rozpakuj', f / 'k.szw', f / 'k4', '--haslo', 'h3')
    szw('rozpakuj', f / 'k.szw', f / 'k5', '--haslo', 'h2', ok=False)
    szw('zamek-usun', f / 'k.szw', 0, '--haslo', 'h3')
    assert len(js('info', f / 'k.szw')['wynik']['zamki']) == 2
    # plik-klucz, zaszyfrowanie bez kompresji
    (f / 'pk').write_bytes(b'losowe bajty')
    szw('zaszyfruj', f / 'z.szw', d, '--plik-klucz', f / 'pk')
    szw('odszyfruj', f / 'z.szw', f / 'zz', '--plik-klucz', f / 'pk')
    assert odcisk(f / 'zz/dane') == odcisk(d)


def test_naprawa(f):
    (f / 'd.bin').write_bytes(random.Random(5).randbytes(3_000_000))
    szw('spakuj', f / 'a.szw', f / 'd.bin', '--naprawa', 10)
    b = bytearray((f / 'a.szw').read_bytes())
    wzor = bytes(b)
    b[500_000:600_000] = bytes(100_000)
    (f / 'z.szw').write_bytes(b)
    wy, _ = szw('sprawdz', f / 'z.szw', ok=False)
    assert json.loads(wy)['stan'] == 'do_naprawy', wy
    szw('rozpakuj', f / 'z.szw', f / 'wy', ok=False)
    assert not (f / 'wy/d.bin').exists()
    szw('napraw', f / 'z.szw', f / 'n.szw')
    assert (f / 'n.szw').read_bytes() == wzor
    b[500_000:1_500_000] = bytes(1_000_000)
    (f / 'z.szw').write_bytes(b)
    szw('napraw', f / 'z.szw', f / 'n2.szw', ok=False)
    assert not (f / 'n2.szw').exists()


def test_obce_formaty_z_7z(f):
    d = dane(f / 'dane', 0.3)
    for r in ['zip', '7z', 'tar', 'tar.gz', 'tar.xz', 'tar.zst']:
        a = f / f'a.{r}'
        w = js('spakuj', a, d, '--format', r)
        assert w['wynik']['test'] == 'PASS', w
        szw('rozpakuj', a, f / f'my_{r}')
        assert odcisk(f / f'my_{r}/dane') == odcisk(d), r
        if not os.path.isfile(SIEDEM):
            continue
        wy = f / f's_{r}'
        subprocess.run([SIEDEM, 'x', '-y', f'-o{wy}', str(a)], check=True, capture_output=True, creationflags=UKRYTE)
        if r.startswith('tar.'):
            t = next(wy.iterdir())
            subprocess.run([SIEDEM, 'x', '-y', f'-o{wy}', str(t)], check=True, capture_output=True, creationflags=UKRYTE)
        assert odcisk(wy / 'dane') == odcisk(d), f'7z inaczej czyta {r}'
    if not os.path.isfile(SIEDEM):
        print('NOT_RUN porównanie z 7-Zipem: brak', SIEDEM)
        return
    for r in ['zip', '7z']:
        a = f / f'h.{r}'
        subprocess.run([SIEDEM, 'a', '-psekret', str(a), str(d)], check=True, capture_output=True, creationflags=UKRYTE)
        assert js('rozpakuj', a, f / f'x_{r}', ok=False)['haslo'] is True
        assert js('rozpakuj', a, f / f'x_{r}', '--haslo', 'zle', ok=False)['haslo'] is True
        szw('rozpakuj', a, f / f'y_{r}', '--haslo', 'sekret')
        assert odcisk(f / f'y_{r}/dane') == odcisk(d)


def test_zip_z_zerem_w_nazwie(f):
    # program aparatu dopisał do nazw końcowy bajt 0; WinRAR i Windows go pomijają, a my odrzucaliśmy całe archiwum
    import zipfile
    a = f / 'zdjecia.zip'
    with zipfile.ZipFile(a, 'w') as z:
        z.writestr('rok/', '')
        z.writestr('rok/zima#', 'A' * 5000)
        z.writestr('b.jpg###', 'B')
        z.writestr('c#d.jpg', 'zły')
    a.write_bytes(a.read_bytes().replace(b'#', b'\0'))
    assert {x['n'] for x in js('lista', a)['wynik']['wpisy']} >= {'rok', 'rok/zima', 'b.jpg'}
    assert js('sprawdz', a)['wynik']['stan'] == 'dobre'
    w = js('rozpakuj', a, f / 'wy')['wynik']
    assert w['plikow'] == 2 and len(w['pominiete']) == 1, w
    assert {str(p.relative_to(f / 'wy')) for p in (f / 'wy').rglob('*')} == {'rok', 'rok\\zima', 'b.jpg'}
    assert (f / 'wy/rok/zima').read_text() == 'A' * 5000


def test_archiwum_w_archiwum(f):
    """Samo archiwum w środku (ewentualnie z .txt) rozpakowuje się od razu; w każdym innym przypadku nic nie ginie."""
    import zipfile
    d = dane(f / 'dane', 0.2)
    wzor = odcisk(d)
    def zip_(cel, **pliki):
        with zipfile.ZipFile(cel, 'w') as z:
            for n, t in pliki.items():
                z.writestr(n.replace('__', '/'), t.read_bytes() if isinstance(t, Path) else t)
        return cel
    Z = lambda cel, pliki: zip_(cel, **pliki)
    bez_smieci = lambda: not [p for p in f.rglob('.szw_*')]
    roz = lambda a, cel, *o, **k: js('rozpakuj', a, cel, '--wewnetrzne', *o, **k)
    # każdy format w środku i na zewnątrz; w każdym obok jest .txt
    (f / 'Czytaj.TXT').write_text('opis', 'utf-8')
    for r in ('szw', 'zip', '7z', 'tar.gz', 'tar.zst'):
        szw('spakuj', f / f'w.{r}', d, '--format', r, '--poziom', 2)
        szw('spakuj', f / f'z_{r}.{r}', f / f'w.{r}', f / 'Czytaj.TXT', '--format', r, '--poziom', 2)
        w = roz(f / f'z_{r}.{r}', f / f'wy_{r}')
        o = odcisk(f / f'wy_{r}')
        assert o.pop('Czytaj.TXT') and o == {'dane': 'folder', **{f'dane\\{k}': v for k, v in wzor.items()}}, (r, o)
        assert w['wynik']['wewnetrzne'] == [f'w.{r}'] and w['wynik']['plikow'] == 4 and not w['wynik']['pominiete'] and not w['wynik']['uwaga'], w
        assert w['wynik']['bajtow'] == 4 + sum(p.stat().st_size for p in d.rglob('*') if p.is_file()), w
    # bez opcji i przy wybranych plikach: jak dawniej
    szw('rozpakuj', f / 'z_zip.zip', f / 'zwykle')
    assert set(odcisk(f / 'zwykle')) == {'w.zip', 'Czytaj.TXT'}
    roz(f / 'z_zip.zip', f / 'wybrane', 'w.zip')
    assert set(odcisk(f / 'wybrane')) == {'w.zip'}
    # coś więcej niż archiwum i jeden .txt, a także dokument, który sam jest ZIP-em
    for i, inne in enumerate(({'a.zip': f / 'w.zip', 'b.pdf': 'x'}, {'a.zip': f / 'w.zip', '1.txt': 'x', '2.txt': 'y'}, {'a.zip': f / 'w.zip', 'b.zip': f / 'w.zip'}, {'umowa.docx': f / 'w.zip'})):
        w = roz(Z(f / f'n{i}.zip', inne), f / f'nic{i}')
        assert set(odcisk(f / f'nic{i}')) == set(inne) and w['wynik']['wewnetrzne'] == [], w
    # archiwum w podfolderze i kilka poziomów; za głęboko: ostatnie zostaje plikiem
    Z(f / 'p1.zip', {'a.txt': 'dno'})
    for i in range(2, 9):
        Z(f / f'p{i}.zip', {f'f{i}__p{i - 1}.zip': f / f'p{i - 1}.zip'})
    assert roz(f / 'p4.zip', f / 'gleb')['wynik']['wewnetrzne'] == ['p3.zip', 'p2.zip', 'p1.zip'] and (f / 'gleb/f4/f3/f2/a.txt').read_text() == 'dno'
    assert len(roz(f / 'p8.zip', f / 'gleb8')['wynik']['wewnetrzne']) == 5 and (f / 'gleb8/f8/f7/f6/f5/f4/f3/p2.zip').is_file()
    # hasło: to samo co na zewnątrz, zewnętrzne bez wewnętrznego, nieznane
    szw('spakuj', f / 'h.szw', d, '--haslo', 'tajne', '--sila', 0)
    szw('spakuj', f / 'hh.szw', f / 'h.szw', '--haslo', 'tajne', '--sila', 0)
    szw('spakuj', f / 'hb.7z', f / 'w.zip', '--format', '7z', '--haslo', 'tajne')
    for n in ('hh.szw', 'hb.7z'):
        assert roz(f / n, f / f'wy_{n}', '--haslo', 'tajne')['wynik']['wewnetrzne'] and odcisk(f / f'wy_{n}/dane') == wzor
    for r in ('szw', 'zip', '7z'):
        szw('spakuj', f / f'obce.{r}', d, '--haslo', 'nieznane', '--sila', 0, '--format', r)
        a = Z(f / f'ho_{r}.zip', {f'obce.{r}': f / f'obce.{r}', 'o.txt': 'opis'})
        w = roz(a, f / f'wy_ho_{r}', '--do-kosza')['wynik']
        assert set(odcisk(f / f'wy_ho_{r}')) == {f'obce.{r}', 'o.txt'} and 'hasło' in w['uwaga'] and w['wewnetrzne'] == [] and not w['archiwum_usuniete'] and a.exists(), w
        assert (f / f'wy_ho_{r}/obce.{r}').read_bytes() == (f / f'obce.{r}').read_bytes()
    # uszkodzone w środku: plik zostaje, archiwum zewnętrzne nie idzie do Kosza
    psuj = bytearray((f / 'w.7z').read_bytes())
    psuj[len(psuj) // 2] ^= 255
    a = Z(f / 'zep.zip', {'w.7z': bytes(psuj)})
    w = roz(a, f / 'wy_zep', '--do-kosza')['wynik']
    assert (f / 'wy_zep/w.7z').read_bytes() == bytes(psuj) and w['uwaga'] and not w['archiwum_usuniete'] and a.exists(), w
    # kolizje: .txt z obu poziomów zostają, wnętrze nie zastąpi rozpakowywanego archiwum
    for kol in ('nazwa', 'nadpisz', 'pomin'):
        k = f / f'k_{kol}'
        k.mkdir()
        Z(f / 't.zip', {'x.zip': 'z wnętrza', 'o.txt': 'wewnętrzny'})
        a = Z(k / 'x.zip', {'t.zip': f / 't.zip', 'o.txt': 'zewnętrzny'})
        przed = a.read_bytes()
        w = roz(a, k, '--kolizja', kol)['wynik']
        assert a.read_bytes() == przed, 'archiwum zastąpione plikiem z wnętrza'
        assert (k / 'o.txt').read_text('utf-8') == 'wewnętrzny' and (k / 'o (2).txt').read_text('utf-8') == 'zewnętrzny', w
        assert (k / 'x (2).zip').exists() == (kol != 'pomin') and bool(w['pominiete']) == (kol == 'pomin'), w
    # do Kosza po pełnym powodzeniu
    a = Z(f / 'kosz.zip', {'w.zip': f / 'w.zip'})
    w = roz(a, f / 'wy_kosz', '--do-kosza')['wynik']
    assert w['archiwum_usuniete'] and not a.exists() and odcisk(f / 'wy_kosz/dane') == wzor, w
    assert bez_smieci(), 'został folder tymczasowy'


def test_serwer_zadania(f):
    d = dane(f / 'dane', 6)
    s = Serwer()
    pro = s.zrob('q', 'prognoza', wejscie=[str(d)], naprawa=3, szyfr='', wnetrze=True)['wynik']
    assert len(pro['poziomy']) == 13 and all(p['czas_min'] <= p['czas_max'] and p['rozmiar_min'] <= p['rozmiar_max'] for p in pro['poziomy'])
    # wiele naraz, polskie znaki, postęp i stan
    s.slij(*[{'cmd': 'spakuj', 'id': f'z{i}', 'wejscie': [str(d)], 'cel': str(f / f'ą{i}.szw'), 'poziom': 8} for i in range(5)])
    for i in range(5):
        w = s.koniec(f'z{i}')
        assert w['ok'], w
    assert any(w['typ'] == 'stan' and 0 <= w['bieg'] <= 4 for w in s.wsz)
    # mierniki: co sekundę, z dyskiem i bez wartości spoza zakresu
    s.czekaj(lambda w: w['typ'] == 'mierniki')
    mi = [w for w in s.wsz if w['typ'] == 'mierniki']
    assert all(0 <= w[k] <= 100 for w in mi for k in ('moc', 'cpu_my', 'cpu_inne')) and all(0 < w['ram_wolny'] < w['ram_calosc'] for w in mi), mi
    assert all(w['dysk']['procent'] <= 100 and w['dysk']['nazwa'] and (w['gpu'] is None or w['gpu'] <= 100) for w in mi), mi
    assert any(w['typ'] == 'postep' and w['etap'] == 'Kompresja' for w in s.wsz), 'brak postępu'
    assert any(w['typ'] == 'czeka' for w in s.wsz), 'brak informacji o kolejce'
    pos = [w for w in s.wsz if w['typ'] == 'postep']
    assert all(w['trwa'] >= 0 and w.get('zostalo', 0) >= 0 for w in pos) and any('zostalo' in w for w in pos), 'brak czasu do końca'
    # nieczytelny wiersz nie kładzie silnika
    s.p.stdin.write(b'to nie json\n\xff\xfe\n')
    s.p.stdin.flush()
    s.czekaj(lambda w: w['typ'] == 'blad')
    # pauza zatrzymuje, anulowanie sprząta
    s.slij({'cmd': 'spakuj', 'id': 'p', 'wejscie': [str(d)], 'cel': str(f / 'p.szw'), 'poziom': 12})
    s.czekaj(lambda w: w['typ'] == 'postep' and w['id'] == 'p' and w['zrobione'] > 0)
    s.slij({'cmd': 'pauza', 'id': 'p'})
    time.sleep(1.5)
    a = [w['zrobione'] for w in s.wsz if w.get('id') == 'p' and w['typ'] == 'postep'][-1]
    z = [w.get('zostalo') for w in s.wsz if w.get('id') == 'p' and w['typ'] == 'postep'][-1]
    time.sleep(1.5)
    b = [w['zrobione'] for w in s.wsz if w.get('id') == 'p' and w['typ'] == 'postep'][-1]
    assert a == b, 'pauza nie zatrzymuje'
    assert z == [w.get('zostalo') for w in s.wsz if w.get('id') == 'p' and w['typ'] == 'postep'][-1], 'w pauzie czas do końca stoi'
    s.slij({'cmd': 'wznow', 'id': 'p'})
    s.czekaj(lambda w: w['typ'] == 'postep' and w.get('id') == 'p' and w['zrobione'] > b)
    s.slij({'cmd': 'anuluj', 'id': 'p'})
    w = s.koniec('p')
    assert w['anulowane'] and not w['ok'], w
    assert not [p for p in f.iterdir() if p.name.startswith('p.szw')], 'śmieci po anulowaniu'
    # anulowanie w formacie obcym też jest anulowaniem, nie błędem
    s.slij({'cmd': 'spakuj', 'id': 'o', 'wejscie': [str(d)], 'cel': str(f / 'o.7z'), 'format': '7z', 'poziom': 9})
    s.czekaj(lambda w: w['typ'] == 'postep' and w['id'] == 'o')
    s.slij({'cmd': 'anuluj', 'id': 'o'})
    w = s.koniec('o')
    assert w['ok'] or w['anulowane'], w
    if not w['ok']:
        assert not [p for p in f.iterdir() if p.name.startswith('o.7z')]
    # zamknięcie wejścia: rozpoczęte zadanie kończy się samo
    s.slij({'cmd': 'spakuj', 'id': 'k', 'wejscie': [str(d)], 'cel': str(f / 'k.szw'), 'poziom': 9})
    assert s.zamknij() == 0
    assert s.koniec('k', 5)['ok'] and (f / 'k.szw').exists()


def grupa(s, g, archiwa, cel, **p):
    s.slij(*[{'cmd': 'rozpakuj', 'id': f'{g}-{i}', 'archiwum': str(a), 'cel': str(cel), 'grupa': g, 'grupa_ile': len(archiwa), **p} for i, a in enumerate(archiwa)])
    return [s.koniec(f'{g}-{i}') for i in range(len(archiwa))]


def test_grupy_i_kosz(f):
    arch = []
    for i in range(4):
        d = f / f'we{i}/wspolny'
        d.mkdir(parents=True)
        for n in range(40):
            (d / f'{n}.txt').write_text(f'archiwum {i} plik {n}')
        r = ['szw', 'zip', '7z', 'szw'][i]
        a = f / f'a{i}.{r}'
        szw('spakuj', a, d, '--format', r)
        arch.append(a)
    s = Serwer()
    w = grupa(s, 'g1', arch, f / 'cel', kolizja='nazwa', po_sukcesie='kosz')
    assert all(x['ok'] and x['wynik']['archiwum_usuniete'] for x in w), w
    tresci = {p.read_text() for p in (f / 'cel').rglob('*.txt')}
    assert len(tresci) == 160, f'zostało {len(tresci)} z 160 plików'
    assert not any(a.exists() for a in arch), 'archiwa miały trafić do Kosza'
    k = s.czekaj(lambda w: w['typ'] == 'kolejka' and w['grupa'] == 'g1')
    assert k['tryb'] in ('rownolegle', 'po_kolei') and k['powod'] and k['czas'] <= k['czas_drugi'] * 1.001 + 1e-6, k
    # archiwum zostaje: uszkodzone, z pominiętymi plikami, wybrane tylko niektóre
    dd = dane(f / 'dd', 0.2)
    dobre, zle = f / 'dobre.szw', f / 'zle.szw'
    szw('spakuj', dobre, dd, '--naprawa', 0)
    b = bytearray(dobre.read_bytes())
    b[len(b) // 2] ^= 1
    zle.write_bytes(b)
    w = grupa(s, 'g2', [dobre, zle], f / 'c2', kolizja='nazwa', po_sukcesie='kosz')
    assert w[0]['ok'] and not dobre.exists() and not w[1]['ok'] and zle.exists(), w
    szw('spakuj', dobre, dd)
    w = grupa(s, 'g3', [dobre], f / 'c2', kolizja='pomin', po_sukcesie='kosz')
    assert w[0]['ok'] and not w[0]['wynik']['archiwum_usuniete'] and dobre.exists() and w[0]['wynik']['uwaga'], w
    w = grupa(s, 'g4', [dobre], f / 'c4', wybrane=['dd/zażółć.txt'], po_sukcesie='kosz')
    assert w[0]['ok'] and dobre.exists(), w
    # części: do Kosza idą wszystkie
    (f / 'duzy.bin').write_bytes(random.Random(3).randbytes(2_500_000))
    szw('spakuj', f / 'cz.szw', f / 'duzy.bin', '--czesci-mb', 1)
    assert (f / 'cz.szw.003').exists()
    w = grupa(s, 'g5', [f / 'cz.szw.001'], f / 'c5', po_sukcesie='kosz')
    assert w[0]['ok'] and not list(f.glob('cz.szw*')), w
    # anulowanie w grupie nie blokuje reszty
    arch = [f / f'n{i}.szw' for i in range(3)]
    for a in arch:
        szw('spakuj', a, dd)
    s.slij({'cmd': 'rozpakuj', 'id': 'n0', 'archiwum': str(arch[0]), 'cel': str(f / 'c6'), 'grupa': 'g6', 'grupa_ile': 3},
           {'cmd': 'anuluj', 'id': 'n0'},
           {'cmd': 'rozpakuj', 'id': 'n1', 'archiwum': str(arch[1]), 'cel': str(f / 'c6'), 'grupa': 'g6', 'grupa_ile': 3},
           {'cmd': 'rozpakuj', 'id': 'n2', 'archiwum': str(arch[2]), 'cel': str(f / 'c6'), 'grupa': 'g6', 'grupa_ile': 3})
    assert s.koniec('n0')['anulowane'] and s.koniec('n1', 20)['ok'] and s.koniec('n2', 20)['ok']
    s.zamknij()


def test_zrodla_do_kosza(f):
    def zostaly(w, d, slowo):
        assert w['ok'] and w['wynik']['zrodla_usuniete'] is False and slowo in w['wynik']['uwaga'] and d.exists(), w
    # szw, zip, 7z: folder i osobny plik, w tym plik z folderu będącego na liście
    for r in ('szw', 'zip', '7z'):
        d, p = dane(f / f'd_{r}', 0.2), f / f'p_{r}.txt'
        p.write_text('osobny')
        o = odcisk(d)
        w = js('spakuj', f / f'a.{r}', d / 'zażółć.txt', d, p, '--format', r, '--do-kosza')
        assert w['wynik']['zrodla_usuniete'] is True and w['wynik']['uwaga'] is None and not d.exists() and not p.exists(), w
        szw('rozpakuj', f / f'a.{r}', f / f'wy_{r}')
        assert odcisk(f / f'wy_{r}/d_{r}') == o and (f / f'wy_{r}/p_{r}.txt').read_text() == 'osobny'
    d = dane(f / 'd', 0.2)
    # bez opcji nic nie znika
    assert 'zrodla_usuniete' not in js('spakuj', f / 'b0.szw', d)['wynik'] and d.exists()
    zostaly(js('spakuj', f / 'b1.szw', d, '--do-kosza', '--bez-testu'), d, 'testem odczytu')
    zostaly(js('spakuj', d / 'b2.szw', d, '--do-kosza'), d, 'w pakowanym folderze')
    (d / 'b2.szw').unlink()
    szw('klucz-nowy', d / 'k.szwklucz')
    zostaly(js('spakuj', f / 'b3.szw', d, '--do-kosza', '--klucz', d / 'k.szwklucz'), d, 'klucz')
    # plik zablokowany przez inny program: niepełne archiwum
    import ctypes
    k = ctypes.WinDLL('kernel32', use_last_error=True)
    k.CreateFileW.restype = ctypes.c_void_p
    h = k.CreateFileW(str(d / 'zażółć.txt'), 0x80000000, 0, None, 3, 0, None)
    try:
        zostaly(js('spakuj', f / 'b4.szw', d, '--do-kosza'), d, 'nie wszystkie')
    finally:
        k.CloseHandle(ctypes.c_void_p(h))
    # dopisany w trakcie plik zatrzymuje usunięcie; anulowanie też
    e = f / 'e'
    e.mkdir()
    (e / 'los.bin').write_bytes(random.Random(5).randbytes(60_000_000))
    s = Serwer()
    s.slij({'cmd': 'spakuj', 'id': 'z1', 'wejscie': [str(e)], 'cel': str(f / 'b5.szw'), 'poziom': 9, 'po_sukcesie': 'kosz'})
    s.czekaj(lambda w: w['typ'] == 'postep' and w['id'] == 'z1' and w['etap'] == 'Kompresja' and w['zrobione'] > 0)
    (e / 'nowy.txt').write_text('dopisany w trakcie')
    zostaly(s.koniec('z1'), e, 'zmieniło')
    s.slij({'cmd': 'spakuj', 'id': 'z2', 'wejscie': [str(e)], 'cel': str(f / 'b6.szw'), 'poziom': 9, 'po_sukcesie': 'kosz'})
    s.czekaj(lambda w: w['typ'] == 'postep' and w['id'] == 'z2')
    s.slij({'cmd': 'anuluj', 'id': 'z2'})
    assert s.koniec('z2')['anulowane'] and (e / 'los.bin').exists() and not (f / 'b6.szw').exists()
    s.zamknij()
    # części
    w = js('spakuj', f / 'cz.szw', e, '--poziom', 1, '--czesci-mb', 20, '--do-kosza')
    assert w['wynik']['zrodla_usuniete'] and not e.exists() and (f / 'cz.szw.002').exists(), w
    szw('harmonogram-dodaj', 'x', f, d, '--do-kosza', ok=False)


def test_brak_pamieci(f):
    # mały budżet RAM: zadania czekają, ale wszystkie się kończą
    d = dane(f / 'dane', 3)
    s = Serwer(SZW_RAM_MB='300')
    s.slij(*[{'cmd': 'spakuj', 'id': f'm{i}', 'wejscie': [str(d)], 'cel': str(f / f'm{i}.szw'), 'poziom': [7, 9, 10][i]} for i in range(3)])
    for i in range(3):
        assert s.koniec(f'm{i}', 280)['ok']
    s.zamknij()


def test_harmonogram_windows(f):
    # prawdziwe zadanie w Harmonogramie Windows, w osobnym folderze zadań; na końcu nic nie zostaje
    folder = f'SzyfroWizer_test_{os.getpid()}'
    prog, kopie, d = f / 'program', f / 'kopie', dane(f / 'dane')
    prog.mkdir(); kopie.mkdir()
    exe = prog / 'szw.exe'
    shutil.copy2(SZW, exe)
    okno = Path(SZW).with_name('SzyfroWizer.exe')  # w gotowym programie Windows uruchamia plik okna
    if okno.is_file():
        shutil.copy2(okno, prog)
        shutil.copy2(okno.with_name('WebView2Loader.dll'), prog)
    (prog / 'harmonogram.json').write_text(json.dumps({'folder_zadan': folder, 'wpisy': []}), encoding='utf-8')
    sch = lambda *a: subprocess.run(['schtasks', *a], capture_output=True, creationflags=UKRYTE)

    def h(cmd, ok=True, **p):
        s = Serwer(exe=exe)
        w = s.zrob('h', cmd, **p)
        s.zamknij()
        assert w['ok'] == ok, w
        return w.get('wynik') if ok else w['blad']

    def czekaj(ile, t):
        kon = time.time() + t
        # zadanie z Harmonogramu ma priorytet w tle: na zajętym komputerze już ruszyło, tylko liczy dłużej
        while time.time() < kon or (time.time() < kon + 400 and b'Running' in sch('/Query', '/TN', zad, '/V', '/FO', 'LIST').stdout):
            x = h('harmonogram_lista')['wpisy'][0]
            if len(x['historia']) >= ile:
                return x['historia'][-1]
            time.sleep(1)
        raise AssertionError('zadanie Windows nie zadziałało w czasie: ' + sch('/Query', '/TN', zad, '/V', '/FO', 'LIST').stdout.decode('cp852', 'replace'))

    haslo = 'Tajne-harm-żółć-7391'
    zad = None
    try:
        g = time.strftime('%H:%M', time.localtime(time.time() + (60 if time.localtime().tm_sec < 45 else 120)))
        wpis = {'nazwa': 'Test & <kopia>', 'wejscie': [str(d)], 'cel': str(kopie), 'plik': 'dane.szw', 'kiedy': {'co': 'codziennie', 'godzina': g},
                'ustawienia': {'poziom': 3, 'szyfr': 'xchacha20', 'sila': 0}}
        w = h('harmonogram_zapisz', wpis=wpis, haslo=haslo)
        zad = f"\\{folder}\\{w['id']}"
        assert w['ma_haslo'] and w['w_systemie'] and 'sekret' not in w and w['nastepny'][11:16] == g, w
        assert sch('/Query', '/TN', zad).returncode == 0
        x = sch('/Query', '/TN', zad, '/XML').stdout
        assert (b'SzyfroWizer.exe</Command>' in x) == okno.is_file()
        # 1. sam termin, bez pomocy
        o = czekaj(1, 200)
        assert o['stan'] == 'ok', o
        a = kopie / 'dane.szw'
        szw('rozpakuj', a, f / 'w1', '--haslo', haslo)
        assert odcisk(f / 'w1/dane') == odcisk(d)
        # 2. zmiana danych, drugie uruchomienie nadpisuje to samo archiwum
        (d / 'nowy.txt').write_text('po zmianie', encoding='utf-8')
        assert sch('/Run', '/TN', zad).returncode == 0
        assert czekaj(2, 60)['stan'] == 'ok'
        szw('rozpakuj', a, f / 'w2', '--haslo', haslo)
        assert odcisk(f / 'w2/dane') == odcisk(d) and [x.name for x in kopie.iterdir()] == ['dane.szw']
        # 3. błąd: źródło zniknęło, stare archiwum bez zmian
        przed = hashlib.sha256(a.read_bytes()).hexdigest()
        d.rename(f / 'schowane')
        assert sch('/Run', '/TN', zad).returncode == 0
        o = czekaj(3, 60)
        assert o['stan'] == 'blad' and o['opis'], o
        assert hashlib.sha256(a.read_bytes()).hexdigest() == przed and [x.name for x in kopie.iterdir()] == ['dane.szw']
        (f / 'schowane').rename(d)
        # 4. plik zablokowany przez inny program: niepełna kopia nie zastępuje pełnej
        import ctypes
        k = ctypes.WinDLL('kernel32')
        k.CreateFileW.restype = ctypes.c_void_p
        u = k.CreateFileW(str(d / 'nowy.txt'), 0x80000000, 0, None, 3, 0, None)
        try:
            o = h('harmonogram_uruchom', hid=w['id'])
        finally:
            k.CloseHandle(ctypes.c_void_p(u))
        assert o['stan'] == 'niepelne' and hashlib.sha256(a.read_bytes()).hexdigest() == przed, o
        assert (kopie / 'dane (niepełne).szw').is_file()
        # 5. zmiana bez hasła, trzymanie 2 ostatnich, wyłączenie
        x = h('harmonogram_zapisz', wpis={**wpis, 'id': w['id'], 'zostaw': 2, 'plik': 'seria.szw'}, zachowaj_haslo=True)
        assert x['ma_haslo'] and len(x['historia']) == 4
        assert h('harmonogram_uruchom', hid=w['id'])['stan'] == 'ok'
        seria = [p for p in kopie.iterdir() if p.name.startswith('seria ')]
        assert len(seria) == 1
        szw('sprawdz', seria[0], '--haslo', haslo)
        assert h('harmonogram_wlacz', hid=w['id'], wlacz=False)['nastepny'] is None
        # 6. hasła nie ma jawnie w żadnym pliku ani w zadaniu Windows
        opis = sch('/Query', '/TN', zad, '/XML').stdout
        for b in [opis] + [p.read_bytes() for p in prog.iterdir() if p.suffix != '.exe']:
            assert haslo.encode('utf-8') not in b and haslo.encode('utf-16-le') not in b and b'Tajne-harm' not in b
        # 7. usunięcie: zadania nie ma, archiwa zostają
        h('harmonogram_usun', hid=w['id'])
        assert sch('/Query', '/TN', zad).returncode != 0 and h('harmonogram_lista')['wpisy'] == [] and a.is_file()
        h('harmonogram_zapisz', ok=False, wpis={**wpis, 'cel': str(d / 'pod folder')})
    finally:
        if zad:
            sch('/Delete', '/TN', zad, '/F')
        import ctypes  # pusty folder zadań usuwa tylko usługa harmonogramu
        subprocess.run(['powershell', '-NoProfile', '-Command', f"$s=New-Object -ComObject Schedule.Service;$s.Connect();$s.GetFolder('\\').DeleteFolder('{folder}',0)"], capture_output=True, creationflags=UKRYTE)


def test_bez_hasla(f):
    d = dane(f / 'we')
    wzor = odcisk(d)
    def inny(nazwa):  # drugi komputer albo konto: osobny folder danych użytkownika
        return {**os.environ, 'SZW_DANE': str(f / nazwa)}
    def u(srodowisko, *a, ok=True):
        r = subprocess.run([SZW, *map(str, a), '--json'], capture_output=True, creationflags=UKRYTE, timeout=300, env=srodowisko)
        w = json.loads(r.stdout.decode('utf-8').strip().splitlines()[-1])
        assert w['ok'] == ok, (a, w)
        return w['wynik'] if ok else w
    a, b, c = inny('a'), inny('b'), inny('c')
    # 1. klucz komputera: powstaje sam, otwiera bez pytania, na innym komputerze trzeba klucza
    assert u(a, 'klucz-komputera') == {'jest': False, 'odcisk': None, 'kopia': False, 'ile': 0, 'inne': [], 'niepewny': False}
    k = f / 'komputer.szw'
    u(a, 'spakuj', k, d, '--bez-hasla', 'komputer', '--poziom', 1)
    s = u(a, 'klucz-komputera')
    assert s['jest'] and not s['kopia'] and s['ile'] == 1
    i = u(a, 'info', k)
    assert i['zaszyfrowane'] and not i['otwarte'] and i['nazwy_ukryte'] and i['zamki'] == ['Klucz prywatny ' + s['odcisk']], i
    u(a, 'rozpakuj', k, f / 'wy1')
    assert odcisk(f / 'wy1' / 'we') == wzor
    assert u(a, 'sprawdz', k)['pelny'] and u(a, 'lista', k)['wpisy']
    for cmd in (['rozpakuj', k, f / 'nic'], ['lista', k]):
        w = u(b, *cmd, ok=False)
        assert w['haslo'] and 'klucz' in w['blad'], w
    assert u(b, 'sprawdz', k)['pelny'] is False
    assert not u(b, 'klucz-komputera')['jest'], 'samo otwieranie nie tworzy klucza'
    # 2. klucz nie leży jawnie na dysku
    plik = f / 'a/klucze_komputera.json'
    assert b'SzyfroWizer - klucz' not in plik.read_bytes()
    # 3. kopia: działa jako zwykły klucz i po wczytaniu na innym komputerze, także obok jego własnego
    kop = f / 'kopia.szwklucz'
    assert u(a, 'klucz-komputera-kopia', kop, '--haslo-klucza', 'kop-1')['kopia'] and kop.is_file()
    u(a, 'klucz-komputera-kopia', kop, ok=False)  # istniejącej kopii nie nadpisuje
    u(b, 'rozpakuj', k, f / 'wy2', '--klucz', kop, '--haslo-klucza', 'kop-1')
    assert odcisk(f / 'wy2' / 'we') == wzor
    u(b, 'spakuj', f / 'b.szw', d, '--bez-hasla', 'komputer', '--poziom', 1)
    wlasny = u(b, 'klucz-komputera')['odcisk']
    assert u(b, 'klucz-komputera-wczytaj', kop, '--haslo-klucza', 'zle', ok=False)['haslo']
    s2 = u(b, 'klucz-komputera-wczytaj', kop, '--haslo-klucza', 'kop-1')
    assert s2['ile'] == 2 and s2['odcisk'] == wlasny
    u(b, 'rozpakuj', k, f / 'wy3')
    u(b, 'rozpakuj', f / 'b.szw', f / 'wy4')
    assert u(b, 'klucz-komputera-wczytaj', kop, '--haslo-klucza', 'kop-1')['ile'] == 2
    # 3a. komputer bez klucza: wczytana (może cudza) kopia tylko otwiera, nowe archiwa zamyka świeży własny klucz
    g, obcy = inny('g'), s['odcisk']
    s3 = u(g, 'klucz-komputera-wczytaj', kop, '--haslo-klucza', 'kop-1')
    assert s3['ile'] == 2 and s3['odcisk'] != obcy and s3['inne'] == [obcy] and not s3['kopia'], s3
    u(g, 'rozpakuj', k, f / 'wy3a')
    assert odcisk(f / 'wy3a' / 'we') == wzor
    u(g, 'spakuj', f / 'g1.szw', d, '--bez-hasla', 'komputer', '--poziom', 1)
    assert u(g, 'info', f / 'g1.szw')['zamki'] == ['Klucz prywatny ' + s3['odcisk']]
    assert u(a, 'lista', f / 'g1.szw', ok=False)['haslo'], 'właściciel kopii nie otwiera nowych archiwów'
    # przenosiny: dopiero wyraźny wybór zmienia klucz nowych archiwów, dotychczasowy zostaje
    przed = (f / 'g/klucze_komputera.json').read_bytes()
    u(g, 'klucz-komputera-uzywaj', '0000-0000-0000-0000', ok=False)
    assert (f / 'g/klucze_komputera.json').read_bytes() == przed
    s4 = u(g, 'klucz-komputera-uzywaj', obcy.lower())
    assert s4['odcisk'] == obcy and s4['inne'] == [s3['odcisk']] and s4['kopia'] and s4['ile'] == 2, s4
    u(g, 'spakuj', f / 'g2.szw', d, '--bez-hasla', 'komputer', '--poziom', 1)
    u(a, 'lista', f / 'g2.szw')
    for x in ('g1.szw', 'g2.szw'):
        u(g, 'lista', f / x)
    assert not s4['niepewny'], 'klucz wybrany wyraźnie'
    # 3b. plik kluczy sprzed 1.02: kopia wczytana na komputerze bez klucza zamykała nowe archiwa
    st = f / 'st/klucze_komputera.json'
    st.parent.mkdir()
    stary = [x for x in json.loads((f / 'g/klucze_komputera.json').read_bytes())['klucze'] if x['odcisk'] == obcy]
    def zapisz_stary(kopia):
        st.write_text(json.dumps({'klucze': [{'odcisk': x['odcisk'], 'klucz': x['klucz'], 'kopia': kopia} for x in stary]}), 'utf-8')
    zapisz_stary(False)
    assert not u(inny('st'), 'klucz-komputera')['niepewny'], 'bez kopii klucz na pewno powstał tutaj'
    assert not u(inny('st'), 'klucz-komputera-kopia', f / 'st1.szwklucz')['niepewny'], 'zapis kopii własnego klucza'
    zapisz_stary(True)
    z = u(inny('st'), 'klucz-komputera')
    assert z['niepewny'] and z['odcisk'] == obcy and z['ile'] == 1, z
    assert not u(inny('st'), 'klucz-komputera-uzywaj', obcy)['niepewny'], 'potwierdzony jako mój'
    zapisz_stary(True)
    n = u(inny('st'), 'klucz-komputera-nowy')
    assert n['odcisk'] != obcy and n['inne'] == [obcy] and not n['kopia'] and not n['niepewny'] and n['ile'] == 2, n
    u(inny('st'), 'lista', k)
    u(inny('st'), 'spakuj', f / 'st.szw', d, '--bez-hasla', 'komputer', '--poziom', 1)
    u(inny('st'), 'lista', f / 'st.szw')
    assert u(a, 'lista', f / 'st.szw', ok=False)['haslo'], 'właściciel starej kopii nie otwiera nowych archiwów'
    # wczytanie własnej kopii nie robi z własnego klucza cudzego
    u(inny('st'), 'klucz-komputera-kopia', f / 'st2.szwklucz')
    assert not u(inny('st'), 'klucz-komputera-wczytaj', f / 'st2.szwklucz')['niepewny']
    # zły plik kopii na czystym komputerze nie zostawia po sobie klucza
    u(inny('h'), 'klucz-komputera-wczytaj', kop, '--haslo-klucza', 'zle', ok=False)
    assert not u(inny('h'), 'klucz-komputera')['jest']
    # 4. uszkodzony plik kluczy: błąd zamiast nowego klucza, a hasła dalej działają
    dobry = plik.read_bytes()
    plik.write_bytes(dobry[:100])
    u(a, 'spakuj', f / 'x.szw', d, '--bez-hasla', 'komputer', ok=False)
    assert plik.read_bytes() == dobry[:100] and not (f / 'x.szw').exists()
    u(a, 'spakuj', f / 'h.szw', d, '--haslo', 'abc', '--sila', 0, '--poziom', 1)
    u(a, 'rozpakuj', f / 'h.szw', f / 'wy5', '--haslo', 'abc')
    assert 'hasło' in u(a, 'lista', f / 'h.szw', ok=False)['blad']
    plik.write_bytes(dobry)
    # 5. otwarte: każdy otworzy, dane w pliku są zaszyfrowane
    o = f / 'otwarte.szw'
    (d / 'znak.txt').write_text('ZNACZNIK-JAWNY' * 20, 'utf-8')
    u(a, 'zaszyfruj', o, d, '--bez-hasla', 'otwarte')
    assert u(c, 'info', o)['otwarte'] and b'ZNACZNIK-JAWNY' not in o.read_bytes() and b'znak.txt' not in o.read_bytes()
    u(c, 'rozpakuj', o, f / 'wy6')
    assert odcisk(f / 'wy6' / 'we') == odcisk(d) and u(c, 'sprawdz', o)['pelny']
    assert not (f / 'c').exists(), 'otwarte archiwum nie potrzebuje klucza komputera'
    # 6. pomyłki: hasło obok otwartego, zły sposób, obcy format; nic nie powstaje po cichu bez szyfrowania
    for arg in (['--bez-hasla', 'otwarte', '--haslo', 'x'], ['--bez-hasla', 'cokolwiek'], ['--bez-hasla', 'komputer', '--format', 'zip']):
        u(a, 'spakuj', f / 'zle.szw', d, *arg, ok=False)
        assert not (f / 'zle.szw').exists()
    # 7. hasło i klucz komputera razem: wystarczy jedno
    u(a, 'spakuj', f / 'oba.szw', d, '--bez-hasla', 'komputer', '--haslo', 'abc', '--sila', 0, '--poziom', 1)
    u(a, 'rozpakuj', f / 'oba.szw', f / 'wy7')
    u(c, 'rozpakuj', f / 'oba.szw', f / 'wy8', '--haslo', 'abc')
    # 8. równoległy pierwszy start daje jeden wspólny klucz
    e = inny('e')
    pr = [subprocess.Popen([SZW, 'spakuj', str(f / f'r{n}.szw'), str(d), '--bez-hasla', 'komputer', '--poziom', '0'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=UKRYTE, env=e) for n in range(4)]
    assert [p.wait(120) for p in pr] == [0] * 4
    assert u(e, 'klucz-komputera')['ile'] == 1
    for n in range(4):
        u(e, 'lista', f / f'r{n}.szw')


def test_hasla_domyslne(f):
    d = dane(f / 'we')
    wzor = odcisk(d)
    env = {**os.environ, 'SZW_DANE': str(f / 'konto')}
    def u(*a, ok=True):
        r = subprocess.run([SZW, *map(str, a), '--json'], capture_output=True, creationflags=UKRYTE, timeout=300, env=env)
        w = json.loads(r.stdout.decode('utf-8').strip().splitlines()[-1])
        assert w['ok'] == ok, (a, w)
        return w['wynik'] if ok else w
    hasla = {'szw': 'Zażółć 1', 'jawny': 'drugie 2', '7z': 'trzecie 3', 'zip': 'czwarte 4'}
    for n, dod in [('szw', []), ('jawny', ['--nazwy-jawne']), ('7z', ['--format', '7z']), ('zip', ['--format', 'zip'])]:
        u('spakuj', f / f'a_{n}', d, '--haslo', hasla[n], '--sila', 0, '--poziom', 1, *dod)
    # pusta pula: jak dotąd pytanie o hasło, a samo sprawdzanie nie tworzy plików w profilu
    assert u('hasla-lista') == {'hasla': []}
    assert u('rozpakuj', f / 'a_szw', f / 'nic', ok=False)['haslo']
    assert not (f / 'konto').exists() and not (f / 'nic').exists()
    # pula bez trafnego hasła: pytanie z wyjaśnieniem i nic w folderze docelowym
    u('hasla-dodaj', 'Inne', '--haslo', 'nie to')
    for n in hasla:
        w = u('rozpakuj', f / f'a_{n}', f / 'nic', ok=False)
        assert w['haslo'] and 'domyślnych' in w['blad'], w
    assert not (f / 'nic').exists()
    # dodawanie: nazwa własna albo nadana, bez pustych i powtórek
    for n, h in hasla.items():
        l = u('hasla-dodaj', *([n] if n != 'zip' else []), '--haslo', h)['hasla']
    assert [x['nazwa'] for x in l] == ['Inne', 'szw', 'jawny', '7z', 'Hasło 5'] and all(set(x) == {'id', 'nazwa'} for x in l), l
    u('hasla-dodaj', 'x', '--haslo', 'nie to', ok=False)
    u('hasla-dodaj', 'x', '--haslo', '', ok=False)
    # każdy format otwiera się sam, wynik mówi którym hasłem
    for n in hasla:
        a = f / f'a_{n}'
        w = u('rozpakuj', a, f / f'wy_{n}')
        assert odcisk(f / f'wy_{n}/we') == wzor and w['haslo_domyslne'] == ('Hasło 5' if n == 'zip' else n), w
        assert u('sprawdz', a)['haslo_domyslne'] and u('lista', a)['wpisy']
    # podane hasło jest używane dosłownie, pula nie zastępuje złego
    assert u('rozpakuj', f / 'a_szw', f / 'nic', '--haslo', 'zle', ok=False)['haslo']
    assert 'haslo_domyslne' not in u('rozpakuj', f / 'a_szw', f / 'wy2', '--haslo', hasla['szw'])
    # zwykłe archiwum nie rusza puli
    u('spakuj', f / 'b.szw', d, '--poziom', 1)
    assert 'haslo_domyslne' not in u('rozpakuj', f / 'b.szw', f / 'wy3')
    # archiwum na sam klucz: prośba o klucz jak dotąd, bez mowy o hasłach domyślnych
    u('klucz-nowy', f / 'para.szwklucz')
    u('spakuj', f / 'k.szw', d, '--poziom', 1, '--klucz', f / 'para.szwpub')
    w = u('rozpakuj', f / 'k.szw', f / 'nic', ok=False)
    assert w['haslo'] and 'domyślnych' not in w['blad'], w
    # hasła nie leżą jawnie na dysku i nie wychodzą w spisie
    for p in (f / 'konto').rglob('*'):
        b = p.read_bytes() if p.is_file() else b''
        assert not any(h.encode(k) in b for h in hasla.values() for k in ('utf-8', 'utf-16-le')), p
    # usunięte hasło przestaje działać
    u('hasla-usun', l[1]['id'])
    u('hasla-usun', l[1]['id'], ok=False)
    assert u('rozpakuj', f / 'a_szw', f / 'nic', ok=False)['haslo']
    # serwer: podgląd jednego hasła, próby z etapem i zadanie bez pytania
    s = Serwer(SZW_DANE=str(f / 'konto'))
    assert s.zrob('p', 'hasla_pokaz', hid=l[2]['id'])['wynik'] == {'haslo': hasla['jawny']}
    w = s.zrob('r', 'rozpakuj', archiwum=str(f / 'a_jawny'), cel=str(f / 'wy4'))
    assert w['ok'] and w['wynik']['haslo_domyslne'] == 'jawny' and odcisk(f / 'wy4/we') == wzor, w
    assert s.zamknij() == 0
    # nieczytelna pula: błąd przy zmianie zamiast nadpisania, otwieranie pyta jak zwykle
    p = f / 'konto/hasla_domyslne.dat'
    p.write_bytes(p.read_bytes()[:50])
    u('hasla-lista', ok=False)
    u('hasla-dodaj', 'y', '--haslo', 'y', ok=False)
    assert p.stat().st_size == 50 and u('lista', f / 'a_szw', ok=False)['haslo']


if __name__ == '__main__':
    zle = 0
    for n, t in list(globals().items()):
        if n.startswith('test_') and (not ARG or n in ARG):
            f = BAZA / n
            f.mkdir(parents=True)
            t0 = time.time()
            try:
                t(f)
                print(f'PASS {n} ({time.time() - t0:.1f} s)', flush=True)
                shutil.rmtree(f, ignore_errors=True)
            except Exception:
                zle += 1
                print(f'FAIL {n} (pliki: {f})\n{traceback.format_exc()[-1800:]}', flush=True)
    if not zle:
        shutil.rmtree(BAZA, ignore_errors=True)
    sys.exit(1 if zle else 0)
